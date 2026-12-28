use crate::engine::EngineEvent;
use crate::hidpp::{
    diff_spy_mask, get_active_onboard_profile, get_device_name, get_feature_index,
    get_onboard_mode, get_unified_battery, ping_device, read_onboard_directory,
    read_onboard_profile, set_mouse_button_spy, set_onboard_mode, write_onboard_profile_sector,
    OnboardDirectoryEntry, OnboardProfileSnapshot, FEAT_DEVICE_NAME, FEAT_MOUSE_BUTTON_SPY,
    FEAT_ONBOARD_PROFILES, FEAT_UNIFIED_BATTERY, HIDPP_USAGE_PAGE, LOGITECH_VID, REPORT_ID_LONG,
    REPORT_ID_SHORT,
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
const RECONNECT_INTERVAL: Duration = Duration::from_millis(1200);
const MODE_VERIFY_INTERVAL: Duration = Duration::from_secs(10);
const RESYNC_RETRY_INTERVAL: Duration = Duration::from_secs(2);
const WAKE_GAP_THRESHOLD: Duration = Duration::from_secs(5);
const WAKE_BURST_DURATION: Duration = Duration::from_secs(20);

#[derive(Debug, Clone)]
pub enum HidppCommand {
    RefreshOnboard { slot: Option<u8> },
    WriteOnboardProfile { profile: OnboardProfileSnapshot },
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
    pub host_mode: bool,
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
                let mut wake_resync_burst_until: Option<Instant> = None;
                let mut prev_mask: u16 = 0;

                // Read onboard directory & default profile once (strictly read-only).
                let mut onboard_directory: Vec<OnboardDirectoryEntry> = mouse
                    .onboard_idx
                    .map(|oi| read_onboard_directory(&mouse.dev, mouse.dev_idx, oi))
                    .unwrap_or_default();
                let mut onboard_profile: Option<OnboardProfileSnapshot> =
                    mouse.onboard_idx.and_then(|oi| {
                        let active_sec = get_active_onboard_profile(&mouse.dev, mouse.dev_idx, oi)
                            .map(|(hi, lo)| u16::from_be_bytes([hi, lo]))
                            .unwrap_or(0);
                        let entry = onboard_directory
                            .iter()
                            .find(|e| e.sector == active_sec)
                            .or_else(|| onboard_directory.iter().find(|e| e.enabled))
                            .or_else(|| onboard_directory.first())?;
                        read_onboard_profile(&mouse.dev, mouse.dev_idx, oi, entry)
                    });
                let mut onboard_message: Option<String> = None;

                // Apply initial host mode preference (RAM-only, never writes flash).
                if req_bg.load(Ordering::Acquire) && !mouse.host_mode {
                    if let Some(oi) = mouse.onboard_idx {
                        if set_onboard_mode(&mouse.dev, mouse.dev_idx, oi, ONBOARD_MODE_HOST) {
                            mouse.host_mode = true;
                        }
                    }
                }

                push_status(
                    &status_bg,
                    &tx,
                    HidppStatus {
                        connected: true,
                        device_name: mouse.device_name.clone(),
                        pid: mouse.pid,
                        battery_pct: battery.map(|b| b.0),
                        battery_status: battery.map(|b| b.1).unwrap_or(0),
                        spy_active: mouse.spy_active,
                        has_onboard_profiles: mouse.onboard_idx.is_some(),
                        host_mode: mouse.host_mode,
                        onboard_directory: onboard_directory.clone(),
                        onboard_profile: onboard_profile.clone(),
                        onboard_message: onboard_message.clone(),
                    },
                );

                log::info!(
                    "HID++ connected: {} (PID=0x{:04X}, spy={}, host_mode={})",
                    mouse.device_name,
                    mouse.pid,
                    mouse.spy_active,
                    mouse.host_mode
                );

                while !stop_bg.load(Ordering::Acquire) {
                    // Detect wake from sleep/hibernate via OS power event or clock jump.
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
                            "HID++ wake/resync detected (power_event={}, wall_gap={:?}, mono_gap={:?}); verifying device.",
                            power_resync,
                            wall_gap,
                            mono_gap
                        );
                        wake_resync_burst_until = Some(now_mono + WAKE_BURST_DURATION);
                        last_mode_check = now_mono
                            .checked_sub(MODE_VERIFY_INTERVAL)
                            .unwrap_or(now_mono);
                        last_batt_poll = now_mono
                            .checked_sub(BATTERY_POLL_INTERVAL)
                            .unwrap_or(now_mono);
                        prev_mask = 0;

                        if ping_device(&mouse.dev, mouse.dev_idx).is_none() {
                            log::warn!(
                                "HID++ handle unresponsive after wake/resync; forcing reconnect."
                            );
                            break;
                        }
                        if let Some(si) = mouse.spy_idx {
                            mouse.spy_active =
                                set_mouse_button_spy(&mouse.dev, mouse.dev_idx, si, true);
                        }
                    }

                    // Process pending onboard read/write commands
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
                                        onboard_profile =
                                            read_onboard_profile(&mouse.dev, mouse.dev_idx, oi, e);
                                        onboard_message = Some(format!(
                                            "Loaded Profile {} from mouse flash.",
                                            e.slot
                                        ));
                                    }
                                    push_status(
                                        &status_bg,
                                        &tx,
                                        HidppStatus {
                                            connected: true,
                                            device_name: mouse.device_name.clone(),
                                            pid: mouse.pid,
                                            battery_pct: battery.map(|b| b.0),
                                            battery_status: battery.map(|b| b.1).unwrap_or(0),
                                            spy_active: mouse.spy_active,
                                            has_onboard_profiles: true,
                                            host_mode: mouse.host_mode,
                                            onboard_directory: onboard_directory.clone(),
                                            onboard_profile: onboard_profile.clone(),
                                            onboard_message: onboard_message.clone(),
                                        },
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
                                            onboard_profile = Some(OnboardProfileSnapshot::from_raw(
                                                profile.slot,
                                                profile.sector,
                                                profile.enabled,
                                                bytes,
                                            ));
                                            onboard_message = Some(format!(
                                                "Saved Profile {} to mouse onboard memory!",
                                                profile.slot
                                            ));
                                        }
                                        Err(e) => {
                                            onboard_message = Some(format!("Save failed: {e}"));
                                        }
                                    }
                                    push_status(
                                        &status_bg,
                                        &tx,
                                        HidppStatus {
                                            connected: true,
                                            device_name: mouse.device_name.clone(),
                                            pid: mouse.pid,
                                            battery_pct: battery.map(|b| b.0),
                                            battery_status: battery.map(|b| b.1).unwrap_or(0),
                                            spy_active: mouse.spy_active,
                                            has_onboard_profiles: true,
                                            host_mode: mouse.host_mode,
                                            onboard_directory: onboard_directory.clone(),
                                            onboard_profile: onboard_profile.clone(),
                                            onboard_message: onboard_message.clone(),
                                        },
                                    );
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
                                if !want_host {
                                    // Refresh onboard profile when switching to Onboard Mode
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
                                        onboard_profile =
                                            read_onboard_profile(&mouse.dev, mouse.dev_idx, oi, e);
                                    }
                                }
                                log::info!(
                                    "HID++ mode switched (RAM-only) -> {}",
                                    if want_host { "Host/Native" } else { "Onboard" }
                                );
                                push_status(
                                    &status_bg,
                                    &tx,
                                    HidppStatus {
                                        connected: true,
                                        device_name: mouse.device_name.clone(),
                                        pid: mouse.pid,
                                        battery_pct: battery.map(|b| b.0),
                                        battery_status: battery.map(|b| b.1).unwrap_or(0),
                                        spy_active: mouse.spy_active,
                                        has_onboard_profiles: mouse.onboard_idx.is_some(),
                                        host_mode: mouse.host_mode,
                                        onboard_directory: onboard_directory.clone(),
                                        onboard_profile: onboard_profile.clone(),
                                        onboard_message: onboard_message.clone(),
                                    },
                                );
                            }
                        }
                    }

                    // Periodically verify actual mouse mode in case firmware reset to onboard
                    // after hibernate, sleep, or wireless idle wake.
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
                                    if want_host != actual_host {
                                        let target_mode = if want_host {
                                            ONBOARD_MODE_HOST
                                        } else {
                                            ONBOARD_MODE_ONBOARD
                                        };
                                        if set_onboard_mode(
                                            &mouse.dev,
                                            mouse.dev_idx,
                                            oi,
                                            target_mode,
                                        ) {
                                            log::info!(
                                                "HID++ mode drifted (actual={}, desired={}); re-applied RAM mode.",
                                                if actual_host { "Host/Native" } else { "Onboard" },
                                                if want_host { "Host/Native" } else { "Onboard" }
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
                                            prev_mask = 0;
                                            push_status(
                                                &status_bg,
                                                &tx,
                                                HidppStatus {
                                                    connected: true,
                                                    device_name: mouse.device_name.clone(),
                                                    pid: mouse.pid,
                                                    battery_pct: battery.map(|b| b.0),
                                                    battery_status: battery
                                                        .map(|b| b.1)
                                                        .unwrap_or(0),
                                                    spy_active: mouse.spy_active,
                                                    has_onboard_profiles: true,
                                                    host_mode: mouse.host_mode,
                                                    onboard_directory: onboard_directory.clone(),
                                                    onboard_profile: onboard_profile.clone(),
                                                    onboard_message: onboard_message.clone(),
                                                },
                                            );
                                        } else {
                                            log::warn!(
                                                "HID++ failed to re-apply mode; forcing reconnect."
                                            );
                                            break;
                                        }
                                    } else {
                                        mouse.host_mode = actual_host;
                                    }
                                }
                                None => {
                                    if in_wake_burst
                                        || ping_device(&mouse.dev, mouse.dev_idx).is_none()
                                    {
                                        log::warn!(
                                            "HID++ device unresponsive during mode check; reconnecting."
                                        );
                                        break;
                                    }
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
                                    HidppStatus {
                                        connected: true,
                                        device_name: mouse.device_name.clone(),
                                        pid: mouse.pid,
                                        battery_pct: Some(next_b.0),
                                        battery_status: next_b.1,
                                        spy_active: mouse.spy_active,
                                        has_onboard_profiles: mouse.onboard_idx.is_some(),
                                        host_mode: mouse.host_mode,
                                        onboard_directory: onboard_directory.clone(),
                                        onboard_profile: onboard_profile.clone(),
                                        onboard_message: onboard_message.clone(),
                                    },
                                );
                            }
                        }
                    }

                    // Read live HID++ notifications
                    match mouse.dev.read_timeout(&mut buf, 40) {
                        Ok(n) if n >= 6 => {
                            let rid = buf[0];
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

                // Always restore onboard mode & disable spy cleanly on exit or disconnect.
                mouse.restore_onboard_and_stop_spy();
                push_status(&status_bg, &tx, HidppStatus::default());
                if !stop_bg.load(Ordering::Acquire) {
                    sleep_with_stop(&stop_bg, RECONNECT_INTERVAL);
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
