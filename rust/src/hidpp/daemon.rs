use crate::engine::EngineEvent;
use crate::hidpp::{
    diff_spy_mask, get_active_onboard_profile, get_device_name, get_feature_index,
    get_onboard_mode, get_sensor_dpi, get_unified_battery, ping_device, read_onboard_directory,
    read_onboard_profile, set_active_onboard_profile, set_mouse_button_spy, set_onboard_mode,
    set_sensor_dpi, write_onboard_profile_sector, OnboardDirectoryEntry, OnboardProfileSnapshot,
    FEAT_ADJUSTABLE_DPI, FEAT_DEVICE_NAME, FEAT_MOUSE_BUTTON_SPY, FEAT_ONBOARD_PROFILES,
    FEAT_UNIFIED_BATTERY, HIDPP_USAGE_PAGE, LOGITECH_VID, REPORT_ID_LONG, REPORT_ID_SHORT,
};
use crossbeam_channel::{unbounded, Sender};
use hidapi::{HidApi, HidDevice};
use parking_lot::RwLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime};

pub const ONBOARD_MODE_ONBOARD: u8 = 1;
pub const ONBOARD_MODE_HOST: u8 = 2;

const BATTERY_POLL_INTERVAL: Duration = Duration::from_secs(30);
const RECONNECT_INTERVAL: Duration = Duration::from_millis(1000);
const MODE_VERIFY_INTERVAL: Duration = Duration::from_secs(4);
const RESYNC_RETRY_INTERVAL: Duration = Duration::from_secs(1);
const WAKE_GAP_THRESHOLD: Duration = Duration::from_secs(5);
const WAKE_BURST_DURATION: Duration = Duration::from_secs(30);

#[derive(Debug, Clone)]
pub enum HidppCommand {
    RefreshOnboard { slot: Option<u8> },
    WriteOnboardProfile { profile: OnboardProfileSnapshot },
    /// Immediately apply a DPI value via `0x2201 ADJUSTABLE_DPI` (RAM-only).
    SetDpi { dpi: u16, stage_idx: Option<u8> },
    /// Step through onboard profile DPI stages in Host Mode (`+1` next, `-1` prev, `0` cycle).
    StepDpi { delta: i8 },
    /// Temporarily switch to the onboard profile's Shift DPI stage while held.
    SetDpiShift { active: bool },
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HidppStatus {
    pub connected: bool,
    pub device_name: String,
    pub pid: u16,
    pub battery_pct: Option<u8>,
    pub battery_status: u8,
    pub spy_active: bool,
    pub has_onboard_profiles: bool,
    pub has_adjustable_dpi: bool,
    pub host_mode: bool,
    pub current_dpi: Option<u16>,
    pub active_dpi_idx: Option<u8>,
    pub onboard_directory: Vec<OnboardDirectoryEntry>,
    pub onboard_profile: Option<OnboardProfileSnapshot>,
    pub onboard_message: Option<String>,
}

impl HidppStatus {
    pub fn pill_label(&self) -> String {
        if !self.connected {
            return "Hardware Offline".to_string();
        }
        let mut label = if self.device_name.is_empty() {
            "Logitech HID++".to_string()
        } else {
            self.device_name.clone()
        };
        if let Some(pct) = self.battery_pct {
            label.push_str(&format!("  {pct}%"));
        }
        if self.host_mode {
            label.push_str("  NATIVE");
        }
        label
    }
}

pub struct HidppDaemonHandle {
    stop: Arc<AtomicBool>,
    host_mode_requested: Arc<AtomicBool>,
    resync_requested: Arc<AtomicBool>,
    status: Arc<RwLock<HidppStatus>>,
    cmd_tx: Sender<HidppCommand>,
    thread: Option<JoinHandle<()>>,
}

impl HidppDaemonHandle {
    pub fn status(&self) -> HidppStatus {
        self.status.read().clone()
    }

    pub fn set_host_mode(&self, enabled: bool) {
        self.host_mode_requested.store(enabled, Ordering::Release);
    }

    pub fn is_host_mode_requested(&self) -> bool {
        self.host_mode_requested.load(Ordering::Acquire)
    }

    pub fn host_mode_flag(&self) -> Arc<AtomicBool> {
        self.host_mode_requested.clone()
    }

    pub fn request_resync(&self) {
        self.resync_requested.store(true, Ordering::Release);
    }

    pub fn resync_flag(&self) -> Arc<AtomicBool> {
        self.resync_requested.clone()
    }

    pub fn command_sender(&self) -> Sender<HidppCommand> {
        self.cmd_tx.clone()
    }

    pub fn shutdown(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for HidppDaemonHandle {
    fn drop(&mut self) {
        self.shutdown();
    }
}

struct ConnectedMouse {
    dev: HidDevice,
    dev_idx: u8,
    pid: u16,
    device_name: String,
    batt_idx: Option<u8>,
    spy_idx: Option<u8>,
    onboard_idx: Option<u8>,
    dpi_idx: Option<u8>,
    spy_active: bool,
    host_mode: bool,
}

impl ConnectedMouse {
    fn restore_onboard_and_stop_spy(&mut self) {
        if self.host_mode {
            if let Some(idx) = self.onboard_idx {
                let _ = set_onboard_mode(&self.dev, self.dev_idx, idx, ONBOARD_MODE_ONBOARD);
            }
            self.host_mode = false;
        }
        if self.spy_active {
            if let Some(idx) = self.spy_idx {
                let _ = set_mouse_button_spy(&self.dev, self.dev_idx, idx, false);
            }
            self.spy_active = false;
        }
    }
}

fn try_connect() -> Option<ConnectedMouse> {
    let api = HidApi::new().ok()?;
    for info in api.device_list() {
        if info.vendor_id() != LOGITECH_VID
            || info.usage_page() != HIDPP_USAGE_PAGE
            || info.usage() != 0x0002
        {
            continue;
        }
        let Ok(dev) = api.open_path(info.path()) else {
            continue;
        };
        for dev_idx in [0xFFu8, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06] {
            if ping_device(&dev, dev_idx).is_none() {
                continue;
            }
            let spy_idx = get_feature_index(&dev, dev_idx, FEAT_MOUSE_BUTTON_SPY);
            let onboard_idx = get_feature_index(&dev, dev_idx, FEAT_ONBOARD_PROFILES);
            // Prefer devices exposing MOUSE_BUTTON_SPY or ONBOARD_PROFILES
            if spy_idx.is_none() && onboard_idx.is_none() {
                continue;
            }
            let name_idx = get_feature_index(&dev, dev_idx, FEAT_DEVICE_NAME);
            let batt_idx = get_feature_index(&dev, dev_idx, FEAT_UNIFIED_BATTERY);
            let dpi_idx = get_feature_index(&dev, dev_idx, FEAT_ADJUSTABLE_DPI);
            let device_name = name_idx
                .and_then(|fi| get_device_name(&dev, dev_idx, fi))
                .unwrap_or_else(|| info.product_string().unwrap_or("Logitech Mouse").to_string());

            let spy_active = spy_idx
                .map(|fi| set_mouse_button_spy(&dev, dev_idx, fi, true))
                .unwrap_or(false);

            let initial_mode = onboard_idx.and_then(|fi| get_onboard_mode(&dev, dev_idx, fi));
            let host_mode = initial_mode == Some(ONBOARD_MODE_HOST);

            return Some(ConnectedMouse {
                dev,
                dev_idx,
                pid: info.product_id(),
                device_name,
                batt_idx,
                spy_idx,
                onboard_idx,
                dpi_idx,
                spy_active,
                host_mode,
            });
        }
    }
    None
}

fn push_status(
    status_slot: &Arc<RwLock<HidppStatus>>,
    tx: &Sender<EngineEvent>,
    next: HidppStatus,
) {
    let mut changed = false;
    {
        let mut guard = status_slot.write();
        if *guard != next {
            *guard = next.clone();
            changed = true;
        }
    }
    if changed {
        let _ = tx.send(EngineEvent::HidppStatusUpdated(next));
    }
}

/// Emit synthetic `is_down: false` events for any buttons still marked held in `prev_mask`
/// before resetting `prev_mask` to `0`, preventing stuck G-Shift or Left/Right click intercepts.
fn release_all_spy_buttons(
    prev_mask: &mut u16,
    host_mode: bool,
    tx: &Sender<EngineEvent>,
) {
    if *prev_mask == 0 {
        return;
    }
    let releases = diff_spy_mask(*prev_mask, 0);
    *prev_mask = 0;
    for (btn_id, is_down) in releases {
        if host_mode {
            let _ = tx.send(EngineEvent::DirectButton {
                btn_id: btn_id.to_string(),
                is_down,
            });
        } else {
            let _ = tx.send(EngineEvent::VisualButton {
                hw_key: btn_id.to_string(),
                is_down,
            });
        }
    }
}

/// Find the closest matching stage index (`0..5`) in `dpi_stages` for a live sensor DPI.
fn match_dpi_stage(stages: &[u16; 5], dpi: u16) -> Option<u8> {
    stages.iter().position(|&d| d == dpi).map(|i| i as u8)
}

/// Apply `dpi` to sensor 0 via `0x2201 ADJUSTABLE_DPI` (clamped & snapped to 50 DPI steps).
fn apply_sensor_dpi(mouse: &ConnectedMouse, dpi: u16) -> Option<u16> {
    let di = mouse.dpi_idx?;
    let snapped = ((dpi.saturating_add(25)) / 50 * 50).clamp(100, 25600);
    if set_sensor_dpi(&mouse.dev, mouse.dev_idx, di, 0, snapped) {
        Some(snapped)
    } else {
        None
    }
}

/// Apply the chosen (or default) DPI stage from the loaded onboard profile via `0x2201`.
fn sync_dpi_from_onboard(
    mouse: &ConnectedMouse,
    onboard_profile: Option<&OnboardProfileSnapshot>,
    active_dpi_idx: &mut Option<u8>,
    current_dpi: &mut Option<u16>,
) {
    if mouse.dpi_idx.is_none() {
        return;
    }
    if let Some(prof) = onboard_profile {
        let idx = active_dpi_idx.unwrap_or(prof.default_dpi_idx).min(4);
        let target = prof.dpi_stages[idx as usize];
        if target >= 100 {
            if let Some(applied) = apply_sensor_dpi(mouse, target) {
                *current_dpi = Some(applied);
                *active_dpi_idx = Some(idx);
                log::info!(
                    "HID++ synced sensor DPI -> {} (Profile {} stage {})",
                    applied,
                    prof.slot,
                    idx + 1
                );
                return;
            }
        }
    }
    if let Some(di) = mouse.dpi_idx {
        if let Some((cur, _)) = get_sensor_dpi(&mouse.dev, mouse.dev_idx, di, 0) {
            *current_dpi = Some(cur);
            if let Some(prof) = onboard_profile {
                *active_dpi_idx = match_dpi_stage(&prof.dpi_stages, cur);
            }
        }
    }
}

pub fn start_hidpp_daemon(
    tx: Sender<EngineEvent>,
    status_slot: Arc<RwLock<HidppStatus>>,
    initial_host_mode: bool,
) -> HidppDaemonHandle {
    start_hidpp_daemon_with_resync(
        tx,
        status_slot,
        initial_host_mode,
        Arc::new(AtomicBool::new(false)),
    )
}

pub fn start_hidpp_daemon_with_resync(
    tx: Sender<EngineEvent>,
    status_slot: Arc<RwLock<HidppStatus>>,
    initial_host_mode: bool,
    resync_requested: Arc<AtomicBool>,
) -> HidppDaemonHandle {
    let stop = Arc::new(AtomicBool::new(false));
    let host_mode_requested = Arc::new(AtomicBool::new(initial_host_mode));
    let (cmd_tx, cmd_rx) = unbounded::<HidppCommand>();

    let stop_bg = stop.clone();
    let req_bg = host_mode_requested.clone();
    let resync_bg = resync_requested.clone();
    let status_bg = status_slot.clone();

    let handle = thread::Builder::new()
        .name("mmmc-hidpp".to_string())
        .spawn(move || {
            let mut buf = [0u8; 64];
            // Persist across reconnects / hibernate wakes so the chosen profile & DPI stay intact.
            let mut remembered_sector: Option<u16> = None;
            let mut remembered_dpi_idx: Option<u8> = None;
            let mut remembered_custom_dpi: Option<u16> = None;
            let mut wake_resync_burst_until: Option<Instant> = None;

            while !stop_bg.load(Ordering::Acquire) {
                let Some(mut mouse) = try_connect() else {
                    push_status(&status_bg, &tx, HidppStatus::default());
                    sleep_with_stop(&stop_bg, RECONNECT_INTERVAL);
                    continue;
                };

                let mut battery = mouse
                    .batt_idx
                    .and_then(|fi| get_unified_battery(&mouse.dev, mouse.dev_idx, fi));
                let mut last_batt_poll = Instant::now();
                let mut last_mode_check = Instant::now();
                let mut last_wall = SystemTime::now();
                let mut last_mono = Instant::now();
                let mut prev_mask: u16 = 0;
                let mut current_dpi: Option<u16> = mouse
                    .dpi_idx
                    .and_then(|di| get_sensor_dpi(&mouse.dev, mouse.dev_idx, di, 0))
                    .map(|(cur, _)| cur);
                let mut active_dpi_idx: Option<u8> = remembered_dpi_idx;
                let mut pre_shift_dpi: Option<(u16, Option<u8>)> = None;

                // Read onboard directory & active profile once (strictly read-only).
                let mut onboard_directory: Vec<OnboardDirectoryEntry> = mouse
                    .onboard_idx
                    .map(|oi| read_onboard_directory(&mouse.dev, mouse.dev_idx, oi))
                    .unwrap_or_default();
                let mut onboard_profile: Option<OnboardProfileSnapshot> =
                    mouse.onboard_idx.and_then(|oi| {
                        let active_sec = get_active_onboard_profile(&mouse.dev, mouse.dev_idx, oi)
                            .map(|(hi, lo)| u16::from_be_bytes([hi, lo]))
                            .unwrap_or(0);
                        if active_sec != 0 {
                            remembered_sector = Some(active_sec);
                        }
                        let desired_sec = if active_sec != 0 {
                            active_sec
                        } else {
                            remembered_sector.unwrap_or(0)
                        };
                        let entry = onboard_directory
                            .iter()
                            .find(|e| e.sector == desired_sec)
                            .or_else(|| onboard_directory.iter().find(|e| e.enabled))
                            .or_else(|| onboard_directory.first())?;
                        remembered_sector = Some(entry.sector);
                        read_onboard_profile(&mouse.dev, mouse.dev_idx, oi, entry)
                    });
                let mut onboard_message: Option<String> = None;

                // Apply initial host mode preference (RAM-only, never writes flash).
                if req_bg.load(Ordering::Acquire) {
                    if !mouse.host_mode {
                        if let Some(oi) = mouse.onboard_idx {
                            if set_onboard_mode(&mouse.dev, mouse.dev_idx, oi, ONBOARD_MODE_HOST) {
                                mouse.host_mode = true;
                            }
                        }
                    }
                    // In Host Mode, Logitech firmware detaches from onboard profile DPI stages.
                    // Explicitly apply the onboard profile's active/default DPI via 0x2201!
                    if mouse.host_mode {
                        if let Some(custom_dpi) = remembered_custom_dpi {
                            if let Some(applied) = apply_sensor_dpi(&mouse, custom_dpi) {
                                current_dpi = Some(applied);
                                active_dpi_idx = onboard_profile
                                    .as_ref()
                                    .and_then(|p| match_dpi_stage(&p.dpi_stages, applied));
                            }
                        } else {
                            sync_dpi_from_onboard(
                                &mouse,
                                onboard_profile.as_ref(),
                                &mut active_dpi_idx,
                                &mut current_dpi,
                            );
                        }
                    }
                } else if let (Some(cur), Some(ref prof)) = (current_dpi, &onboard_profile) {
                    active_dpi_idx = match_dpi_stage(&prof.dpi_stages, cur);
                }
                remembered_dpi_idx = active_dpi_idx;

                let build_status = |mouse: &ConnectedMouse,
                                    battery: Option<(u8, u8)>,
                                    current_dpi: Option<u16>,
                                    active_dpi_idx: Option<u8>,
                                    onboard_directory: &[OnboardDirectoryEntry],
                                    onboard_profile: &Option<OnboardProfileSnapshot>,
                                    onboard_message: &Option<String>| {
                    HidppStatus {
                        connected: true,
                        device_name: mouse.device_name.clone(),
                        pid: mouse.pid,
                        battery_pct: battery.map(|b| b.0),
                        battery_status: battery.map(|b| b.1).unwrap_or(0),
                        spy_active: mouse.spy_active,
                        has_onboard_profiles: mouse.onboard_idx.is_some(),
                        has_adjustable_dpi: mouse.dpi_idx.is_some(),
                        host_mode: mouse.host_mode,
                        current_dpi,
                        active_dpi_idx,
                        onboard_directory: onboard_directory.to_vec(),
                        onboard_profile: onboard_profile.clone(),
                        onboard_message: onboard_message.clone(),
                    }
                };

                push_status(
                    &status_bg,
                    &tx,
                    build_status(
                        &mouse,
                        battery,
                        current_dpi,
                        active_dpi_idx,
                        &onboard_directory,
                        &onboard_profile,
                        &onboard_message,
                    ),
                );

                log::info!(
                    "HID++ connected: {} (PID=0x{:04X}, spy={}, host_mode={}, dpi={:?})",
                    mouse.device_name,
                    mouse.pid,
                    mouse.spy_active,
                    mouse.host_mode,
                    current_dpi
                );

                while !stop_bg.load(Ordering::Acquire) {
                    // Detect wake from sleep/hibernate via OS WM_POWERBROADCAST or clock jump.
                    let now_wall = SystemTime::now();
                    let now_mono = Instant::now();
                    let wall_gap = now_wall.duration_since(last_wall).unwrap_or_default();
                    let mono_gap = now_mono.saturating_duration_since(last_mono);
                    last_wall = now_wall;
                    last_mono = now_mono;

                    let power_resync = resync_bg.swap(false, Ordering::AcqRel);
                    if power_resync
                        || wall_gap >= WAKE_GAP_THRESHOLD
                        || mono_gap >= WAKE_GAP_THRESHOLD
                    {
                        log::info!(
                            "HID++ wake/resync detected (power_event={}, wall_gap={:?}, mono_gap={:?}); reopening fresh HID handle.",
                            power_resync,
                            wall_gap,
                            mono_gap
                        );
                        wake_resync_burst_until = Some(now_mono + WAKE_BURST_DURATION);
                        // Force a clean reopen of the Win32 HID device handle after sleep/hibernate
                        // instead of trusting a potentially stale pre-hibernate USB handle.
                        break;
                    }

                    // Process pending onboard & DPI commands
                    while let Ok(cmd) = cmd_rx.try_recv() {
                        match cmd {
                            HidppCommand::RefreshOnboard { slot } => {
                                if let Some(oi) = mouse.onboard_idx {
                                    onboard_directory =
                                        read_onboard_directory(&mouse.dev, mouse.dev_idx, oi);
                                    let entry = slot
                                        .and_then(|s| onboard_directory.iter().find(|e| e.slot == s))
                                        .or_else(|| {
                                            onboard_profile.as_ref().and_then(|p| {
                                                onboard_directory
                                                    .iter()
                                                    .find(|e| e.slot == p.slot)
                                            })
                                        })
                                        .or_else(|| onboard_directory.iter().find(|e| e.enabled))
                                        .or_else(|| onboard_directory.first());
                                    if let Some(e) = entry {
                                        remembered_sector = Some(e.sector);
                                        if !mouse.host_mode {
                                            let _ = set_active_onboard_profile(
                                                &mouse.dev,
                                                mouse.dev_idx,
                                                oi,
                                                e.sector,
                                            );
                                        }
                                        onboard_profile =
                                            read_onboard_profile(&mouse.dev, mouse.dev_idx, oi, e);
                                        if let Some(ref prof) = onboard_profile {
                                            active_dpi_idx = Some(prof.default_dpi_idx);
                                            remembered_dpi_idx = active_dpi_idx;
                                            remembered_custom_dpi = None;
                                            if mouse.host_mode {
                                                sync_dpi_from_onboard(
                                                    &mouse,
                                                    Some(prof),
                                                    &mut active_dpi_idx,
                                                    &mut current_dpi,
                                                );
                                            } else if let Some(di) = mouse.dpi_idx {
                                                current_dpi = get_sensor_dpi(
                                                    &mouse.dev,
                                                    mouse.dev_idx,
                                                    di,
                                                    0,
                                                )
                                                .map(|(c, _)| c);
                                            }
                                        }
                                        onboard_message = Some(format!(
                                            "Loaded Profile {} from mouse flash.",
                                            e.slot
                                        ));
                                    }
                                    push_status(
                                        &status_bg,
                                        &tx,
                                        build_status(
                                            &mouse,
                                            battery,
                                            current_dpi,
                                            active_dpi_idx,
                                            &onboard_directory,
                                            &onboard_profile,
                                            &onboard_message,
                                        ),
                                    );
                                }
                            }
                            HidppCommand::WriteOnboardProfile { profile } => {
                                if let Some(oi) = mouse.onboard_idx {
                                    let bytes = profile.to_sector_bytes();
                                    match write_onboard_profile_sector(
                                        &mouse.dev,
                                        mouse.dev_idx,
                                        oi,
                                        profile.sector,
                                        &bytes,
                                    ) {
                                        Ok(()) => {
                                            remembered_sector = Some(profile.sector);
                                            // Reload active onboard profile from flash so changes take effect right away
                                            let _ = set_active_onboard_profile(
                                                &mouse.dev,
                                                mouse.dev_idx,
                                                oi,
                                                profile.sector,
                                            );
                                            let parsed = OnboardProfileSnapshot::from_raw(
                                                profile.slot,
                                                profile.sector,
                                                profile.enabled,
                                                bytes,
                                            );
                                            let def_idx = parsed.default_dpi_idx.min(4);
                                            let def_dpi = parsed.dpi_stages[def_idx as usize];
                                            active_dpi_idx = Some(def_idx);
                                            remembered_dpi_idx = active_dpi_idx;
                                            remembered_custom_dpi = None;
                                            if let Some(applied) = apply_sensor_dpi(&mouse, def_dpi)
                                            {
                                                current_dpi = Some(applied);
                                            }
                                            onboard_profile = Some(parsed);
                                            onboard_message = Some(format!(
                                                "Saved Profile {} to mouse onboard memory (DPI: {} active)!",
                                                profile.slot,
                                                current_dpi.unwrap_or(def_dpi)
                                            ));
                                        }
                                        Err(e) => {
                                            onboard_message = Some(format!("Save failed: {e}"));
                                        }
                                    }
                                    push_status(
                                        &status_bg,
                                        &tx,
                                        build_status(
                                            &mouse,
                                            battery,
                                            current_dpi,
                                            active_dpi_idx,
                                            &onboard_directory,
                                            &onboard_profile,
                                            &onboard_message,
                                        ),
                                    );
                                }
                            }
                            HidppCommand::SetDpi { dpi, stage_idx } => {
                                if let Some(applied) = apply_sensor_dpi(&mouse, dpi) {
                                    current_dpi = Some(applied);
                                    pre_shift_dpi = None;
                                    if let Some(idx) = stage_idx {
                                        active_dpi_idx = Some(idx.min(4));
                                        remembered_dpi_idx = active_dpi_idx;
                                        remembered_custom_dpi = Some(applied);
                                    } else {
                                        active_dpi_idx = onboard_profile
                                            .as_ref()
                                            .and_then(|p| match_dpi_stage(&p.dpi_stages, applied));
                                        remembered_dpi_idx = active_dpi_idx;
                                        remembered_custom_dpi = Some(applied);
                                    }
                                    push_status(
                                        &status_bg,
                                        &tx,
                                        build_status(
                                            &mouse,
                                            battery,
                                            current_dpi,
                                            active_dpi_idx,
                                            &onboard_directory,
                                            &onboard_profile,
                                            &onboard_message,
                                        ),
                                    );
                                }
                            }
                            HidppCommand::StepDpi { delta } => {
                                if let Some(ref prof) = onboard_profile {
                                    let valid_indices: Vec<u8> = prof
                                        .dpi_stages
                                        .iter()
                                        .enumerate()
                                        .filter(|(_, &d)| d >= 100)
                                        .map(|(i, _)| i as u8)
                                        .collect();
                                    if !valid_indices.is_empty() {
                                        let cur_idx = active_dpi_idx
                                            .or_else(|| {
                                                current_dpi.and_then(|d| {
                                                    match_dpi_stage(&prof.dpi_stages, d)
                                                })
                                            })
                                            .unwrap_or(prof.default_dpi_idx);
                                        let pos = valid_indices
                                            .iter()
                                            .position(|&i| i == cur_idx)
                                            .unwrap_or(0);
                                        let next_pos = if delta > 0 {
                                            (pos + 1).min(valid_indices.len() - 1)
                                        } else if delta < 0 {
                                            pos.saturating_sub(1)
                                        } else {
                                            (pos + 1) % valid_indices.len()
                                        };
                                        let next_idx = valid_indices[next_pos];
                                        let target_dpi = prof.dpi_stages[next_idx as usize];
                                        if let Some(applied) = apply_sensor_dpi(&mouse, target_dpi)
                                        {
                                            current_dpi = Some(applied);
                                            active_dpi_idx = Some(next_idx);
                                            remembered_dpi_idx = active_dpi_idx;
                                            remembered_custom_dpi = Some(applied);
                                            pre_shift_dpi = None;
                                            push_status(
                                                &status_bg,
                                                &tx,
                                                build_status(
                                                    &mouse,
                                                    battery,
                                                    current_dpi,
                                                    active_dpi_idx,
                                                    &onboard_directory,
                                                    &onboard_profile,
                                                    &onboard_message,
                                                ),
                                            );
                                        }
                                    }
                                }
                            }
                            HidppCommand::SetDpiShift { active } => {
                                if let Some(ref prof) = onboard_profile {
                                    if active {
                                        if pre_shift_dpi.is_none() {
                                            let saved_dpi = current_dpi.unwrap_or(
                                                prof.dpi_stages[prof.default_dpi_idx as usize],
                                            );
                                            pre_shift_dpi = Some((saved_dpi, active_dpi_idx));
                                        }
                                        let s_idx = prof.shift_dpi_idx.min(4);
                                        let target_dpi = prof.dpi_stages[s_idx as usize];
                                        if let Some(applied) = apply_sensor_dpi(&mouse, target_dpi)
                                        {
                                            current_dpi = Some(applied);
                                            active_dpi_idx = Some(s_idx);
                                            push_status(
                                                &status_bg,
                                                &tx,
                                                build_status(
                                                    &mouse,
                                                    battery,
                                                    current_dpi,
                                                    active_dpi_idx,
                                                    &onboard_directory,
                                                    &onboard_profile,
                                                    &onboard_message,
                                                ),
                                            );
                                        }
                                    } else if let Some((saved_dpi, saved_idx)) =
                                        pre_shift_dpi.take()
                                    {
                                        if let Some(applied) = apply_sensor_dpi(&mouse, saved_dpi) {
                                            current_dpi = Some(applied);
                                            active_dpi_idx = saved_idx;
                                            push_status(
                                                &status_bg,
                                                &tx,
                                                build_status(
                                                    &mouse,
                                                    battery,
                                                    current_dpi,
                                                    active_dpi_idx,
                                                    &onboard_directory,
                                                    &onboard_profile,
                                                    &onboard_message,
                                                ),
                                            );
                                        }
                                    }
                                }
                            }
                        }
                    }

                    // Handle dynamic Host <-> Onboard mode switching
                    let want_host = req_bg.load(Ordering::Acquire);
                    if want_host != mouse.host_mode {
                        if let Some(oi) = mouse.onboard_idx {
                            let target_mode = if want_host {
                                ONBOARD_MODE_HOST
                            } else {
                                ONBOARD_MODE_ONBOARD
                            };
                            if set_onboard_mode(&mouse.dev, mouse.dev_idx, oi, target_mode) {
                                mouse.host_mode = want_host;
                                if want_host {
                                    // Entering Host Mode: apply the onboard profile's chosen/default DPI!
                                    if let Some(custom_dpi) = remembered_custom_dpi {
                                        if let Some(applied) = apply_sensor_dpi(&mouse, custom_dpi)
                                        {
                                            current_dpi = Some(applied);
                                            active_dpi_idx = onboard_profile
                                                .as_ref()
                                                .and_then(|p| match_dpi_stage(&p.dpi_stages, applied));
                                        }
                                    } else {
                                        sync_dpi_from_onboard(
                                            &mouse,
                                            onboard_profile.as_ref(),
                                            &mut active_dpi_idx,
                                            &mut current_dpi,
                                        );
                                    }
                                } else {
                                    // Switching to Onboard Mode: reload active onboard profile & live sensor DPI
                                    onboard_directory =
                                        read_onboard_directory(&mouse.dev, mouse.dev_idx, oi);
                                    if let Some(e) = onboard_directory
                                        .iter()
                                        .find(|e| {
                                            onboard_profile
                                                .as_ref()
                                                .map(|p| p.slot == e.slot)
                                                .unwrap_or(false)
                                        })
                                        .or_else(|| onboard_directory.iter().find(|e| e.enabled))
                                        .or_else(|| onboard_directory.first())
                                    {
                                        remembered_sector = Some(e.sector);
                                        onboard_profile =
                                            read_onboard_profile(&mouse.dev, mouse.dev_idx, oi, e);
                                    }
                                    if let Some(di) = mouse.dpi_idx {
                                        current_dpi =
                                            get_sensor_dpi(&mouse.dev, mouse.dev_idx, di, 0)
                                                .map(|(c, _)| c);
                                        if let (Some(c), Some(ref prof)) =
                                            (current_dpi, &onboard_profile)
                                        {
                                            active_dpi_idx = match_dpi_stage(&prof.dpi_stages, c);
                                        }
                                    }
                                }
                                log::info!(
                                    "HID++ mode switched (RAM-only) -> {} (dpi={:?})",
                                    if want_host { "Host/Native" } else { "Onboard" },
                                    current_dpi
                                );
                                push_status(
                                    &status_bg,
                                    &tx,
                                    build_status(
                                        &mouse,
                                        battery,
                                        current_dpi,
                                        active_dpi_idx,
                                        &onboard_directory,
                                        &onboard_profile,
                                        &onboard_message,
                                    ),
                                );
                            }
                        }
                    }

                    // Periodically verify actual mouse mode & spy state in case firmware reset to
                    // onboard after hibernate, sleep, or wireless idle wake.
                    let in_wake_burst = wake_resync_burst_until
                        .map(|until| now_mono < until)
                        .unwrap_or(false);
                    if wake_resync_burst_until.is_some() && !in_wake_burst {
                        wake_resync_burst_until = None;
                    }
                    let verify_interval = if in_wake_burst {
                        RESYNC_RETRY_INTERVAL
                    } else {
                        MODE_VERIFY_INTERVAL
                    };
                    if last_mode_check.elapsed() >= verify_interval {
                        last_mode_check = Instant::now();
                        let want_host = req_bg.load(Ordering::Acquire);
                        if let Some(oi) = mouse.onboard_idx {
                            match get_onboard_mode(&mouse.dev, mouse.dev_idx, oi) {
                                Some(actual_mode) => {
                                    let actual_host = actual_mode == ONBOARD_MODE_HOST;
                                    let spy_needs_enable = mouse.spy_idx.is_some() && !mouse.spy_active;
                                    if want_host != actual_host || spy_needs_enable {
                                        let target_mode = if want_host {
                                            ONBOARD_MODE_HOST
                                        } else {
                                            ONBOARD_MODE_ONBOARD
                                        };
                                        let mode_ok = if want_host != actual_host {
                                            set_onboard_mode(
                                                &mouse.dev,
                                                mouse.dev_idx,
                                                oi,
                                                target_mode,
                                            )
                                        } else {
                                            true
                                        };
                                        if mode_ok {
                                            log::info!(
                                                "HID++ state drifted (actual_host={}, desired_host={}, spy_was={}); re-applied RAM mode + spy + DPI.",
                                                actual_host,
                                                want_host,
                                                mouse.spy_active
                                            );
                                            mouse.host_mode = want_host;
                                            if let Some(si) = mouse.spy_idx {
                                                mouse.spy_active = set_mouse_button_spy(
                                                    &mouse.dev,
                                                    mouse.dev_idx,
                                                    si,
                                                    true,
                                                );
                                            }
                                            if want_host {
                                                if let Some(custom_dpi) = remembered_custom_dpi {
                                                    if let Some(applied) =
                                                        apply_sensor_dpi(&mouse, custom_dpi)
                                                    {
                                                        current_dpi = Some(applied);
                                                    }
                                                } else {
                                                    sync_dpi_from_onboard(
                                                        &mouse,
                                                        onboard_profile.as_ref(),
                                                        &mut active_dpi_idx,
                                                        &mut current_dpi,
                                                    );
                                                }
                                            }
                                            release_all_spy_buttons(
                                                &mut prev_mask,
                                                mouse.host_mode,
                                                &tx,
                                            );
                                            push_status(
                                                &status_bg,
                                                &tx,
                                                build_status(
                                                    &mouse,
                                                    battery,
                                                    current_dpi,
                                                    active_dpi_idx,
                                                    &onboard_directory,
                                                    &onboard_profile,
                                                    &onboard_message,
                                                ),
                                            );
                                        } else {
                                            log::warn!(
                                                "HID++ failed to re-apply mode; forcing reconnect."
                                            );
                                            break;
                                        }
                                    } else {
                                        mouse.host_mode = actual_host;
                                        // In Onboard Mode, reflect live DPI changes made by hardware buttons
                                        if !actual_host {
                                            if let Some(di) = mouse.dpi_idx {
                                                if let Some((cur, _)) = get_sensor_dpi(
                                                    &mouse.dev,
                                                    mouse.dev_idx,
                                                    di,
                                                    0,
                                                ) {
                                                    if current_dpi != Some(cur) {
                                                        current_dpi = Some(cur);
                                                        active_dpi_idx = onboard_profile
                                                            .as_ref()
                                                            .and_then(|p| {
                                                                match_dpi_stage(&p.dpi_stages, cur)
                                                            });
                                                        push_status(
                                                            &status_bg,
                                                            &tx,
                                                            build_status(
                                                                &mouse,
                                                                battery,
                                                                current_dpi,
                                                                active_dpi_idx,
                                                                &onboard_directory,
                                                                &onboard_profile,
                                                                &onboard_message,
                                                            ),
                                                        );
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                                None => {
                                    log::warn!(
                                        "HID++ device unresponsive during mode check; forcing fresh reconnect."
                                    );
                                    break;
                                }
                            }
                        }
                    }

                    // Periodic battery poll
                    if last_batt_poll.elapsed() >= BATTERY_POLL_INTERVAL {
                        last_batt_poll = Instant::now();
                        if let Some(bi) = mouse.batt_idx {
                            if let Some(next_b) = get_unified_battery(&mouse.dev, mouse.dev_idx, bi)
                            {
                                battery = Some(next_b);
                                push_status(
                                    &status_bg,
                                    &tx,
                                    build_status(
                                        &mouse,
                                        battery,
                                        current_dpi,
                                        active_dpi_idx,
                                        &onboard_directory,
                                        &onboard_profile,
                                        &onboard_message,
                                    ),
                                );
                            }
                        }
                    }

                    // Read live HID++ notifications
                    match mouse.dev.read_timeout(&mut buf, 40) {
                        Ok(n) if n >= 6 => {
                            let rid = buf[0];
                            // Handle Logitech LIGHTSPEED / Unifying wireless reconnect event (HID++ 1.0 0x41)
                            // When the wireless mouse wakes from deep sleep or power-cycles after hibernate,
                            // its firmware resets RAM-only 0x8100 Host Mode & 0x8110 Spy back to defaults!
                            if rid == REPORT_ID_SHORT
                                && buf[1] == mouse.dev_idx
                                && buf[2] == 0x41
                            {
                                let link_disconnected = (buf[4] & 0x40) != 0;
                                release_all_spy_buttons(
                                    &mut prev_mask,
                                    mouse.host_mode,
                                    &tx,
                                );
                                if !link_disconnected {
                                    log::info!(
                                        "HID++ wireless device reconnected (0x41); restoring Host Mode + Spy + DPI."
                                    );
                                    let want_host = req_bg.load(Ordering::Acquire);
                                    if let Some(si) = mouse.spy_idx {
                                        mouse.spy_active = set_mouse_button_spy(
                                            &mouse.dev,
                                            mouse.dev_idx,
                                            si,
                                            true,
                                        );
                                    }
                                    if want_host {
                                        if let Some(oi) = mouse.onboard_idx {
                                            if set_onboard_mode(
                                                &mouse.dev,
                                                mouse.dev_idx,
                                                oi,
                                                ONBOARD_MODE_HOST,
                                            ) {
                                                mouse.host_mode = true;
                                            }
                                        }
                                        if let Some(custom_dpi) = remembered_custom_dpi {
                                            if let Some(applied) =
                                                apply_sensor_dpi(&mouse, custom_dpi)
                                            {
                                                current_dpi = Some(applied);
                                            }
                                        } else {
                                            sync_dpi_from_onboard(
                                                &mouse,
                                                onboard_profile.as_ref(),
                                                &mut active_dpi_idx,
                                                &mut current_dpi,
                                            );
                                        }
                                    }
                                    push_status(
                                        &status_bg,
                                        &tx,
                                        build_status(
                                            &mouse,
                                            battery,
                                            current_dpi,
                                            active_dpi_idx,
                                            &onboard_directory,
                                            &onboard_profile,
                                            &onboard_message,
                                        ),
                                    );
                                }
                                continue;
                            }

                            if let Some(si) = mouse.spy_idx {
                                if (rid == REPORT_ID_LONG || rid == REPORT_ID_SHORT)
                                    && buf[1] == mouse.dev_idx
                                    && buf[2] == si
                                    && (buf[3] >> 4) == 0x00
                                {
                                    let mask = u16::from_be_bytes([buf[4], buf[5]]);
                                    let transitions = diff_spy_mask(prev_mask, mask);
                                    prev_mask = mask;
                                    for (btn_id, is_down) in transitions {
                                        if mouse.host_mode {
                                            let _ = tx.send(EngineEvent::DirectButton {
                                                btn_id: btn_id.to_string(),
                                                is_down,
                                            });
                                        } else {
                                            let _ = tx.send(EngineEvent::VisualButton {
                                                hw_key: btn_id.to_string(),
                                                is_down,
                                            });
                                        }
                                    }
                                }
                            }
                        }
                        Ok(_) => {}
                        Err(_) => {
                            log::warn!("HID++ device disconnected; will reconnect.");
                            break;
                        }
                    }
                }

                // Ensure no held button/G-Shift state can stay stuck across disconnect/wake.
                release_all_spy_buttons(&mut prev_mask, mouse.host_mode, &tx);

                // Restore onboard mode & stop spy ONLY when the application is shutting down.
                // Never actively revert the mouse to onboard mode during wake/reconnect recovery!
                if stop_bg.load(Ordering::Acquire) {
                    mouse.restore_onboard_and_stop_spy();
                    push_status(&status_bg, &tx, HidppStatus::default());
                } else {
                    push_status(&status_bg, &tx, HidppStatus::default());
                    // Shorter delay during wake recovery so HID++ returns immediately after USB resumes
                    let delay = if wake_resync_burst_until
                        .map(|u| Instant::now() < u)
                        .unwrap_or(false)
                    {
                        Duration::from_millis(350)
                    } else {
                        RECONNECT_INTERVAL
                    };
                    sleep_with_stop(&stop_bg, delay);
                }
            }
        })
        .expect("failed to spawn mmmc-hidpp thread");

    HidppDaemonHandle {
        stop,
        host_mode_requested,
        resync_requested,
        status: status_slot,
        cmd_tx,
        thread: Some(handle),
    }
}

fn sleep_with_stop(stop: &AtomicBool, total: Duration) {
    let deadline = Instant::now() + total;
    while !stop.load(Ordering::Acquire) && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(50));
    }
}
