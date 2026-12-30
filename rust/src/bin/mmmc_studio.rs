#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use crossbeam_channel::{unbounded, Sender};
use mmmc_core::config::AppConfig;
use mmmc_core::engine::{EngineCallbacks, EngineEvent, ProfileEngine, UiSharedState};
use mmmc_core::hidpp::{start_hidpp_daemon_with_resync, HidppStatus};
use mmmc_core::hooks::HookController;
use mmmc_core::injector::HybridInjector;
use mmmc_core::osd::{OsdHandle, OsdWindow};
use mmmc_core::tray::{
    is_startup_enabled, set_startup_enabled, wide, TrayIcon, TrayStateSnapshot, WM_TRAY_ICON,
};
use mmmc_core::ui::{StudioApp, StudioSharedHandles};
use mmmc_core::window_monitor::{get_focused_process_info, MonitorConfigSnapshot, WindowMonitor};
use parking_lot::RwLock;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Media::{timeBeginPeriod, timeEndPeriod};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{
    CreateMutexW, GetCurrentProcess, GetCurrentThreadId, SetPriorityClass, SetProcessInformation,
    ProcessPowerThrottling, HIGH_PRIORITY_CLASS, PROCESS_POWER_THROTTLING_CURRENT_VERSION,
    PROCESS_POWER_THROTTLING_EXECUTION_SPEED, PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION,
    PROCESS_POWER_THROTTLING_STATE,
};
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, SetThreadDpiAwarenessContext,
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, FindWindowW, GetMessageW,
    PostMessageW, PostQuitMessage, PostThreadMessageW, RegisterClassW, SetForegroundWindow,
    ShowWindow, TranslateMessage, MSG, SW_RESTORE, SW_SHOW, WINDOW_EX_STYLE, WINDOW_STYLE,
    WM_DESTROY, WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_POWERBROADCAST, WM_QUIT, WM_RBUTTONUP,
    WNDCLASSW,
};

const PBT_APMRESUMESUSPEND: usize = 0x0007;
const PBT_APMRESUMEAUTOMATIC: usize = 0x0012;

struct TrayThreadCtx {
    tray: TrayIcon,
    tray_state: Arc<RwLock<TrayStateSnapshot>>,
    tx: Sender<EngineEvent>,
    pending_show: Arc<AtomicBool>,
    pending_exit: Arc<AtomicBool>,
    egui_ctx: Arc<RwLock<Option<egui::Context>>>,
    hidpp_resync: Arc<AtomicBool>,
}

thread_local! {
    static TRAY_CTX: RefCell<Option<TrayThreadCtx>> = const { RefCell::new(None) };
}

struct StudioCallbacks {
    osd: OsdHandle,
    tx: Sender<EngineEvent>,
    pending_show: Arc<AtomicBool>,
    pending_toggle_visible: Arc<AtomicBool>,
    studio_visible: Arc<AtomicBool>,
    egui_ctx: Arc<RwLock<Option<egui::Context>>>,
    ui_state: Arc<RwLock<UiSharedState>>,
    asset_root: Option<PathBuf>,
}

fn resolve_profile_icon_path(
    profile_name: &str,
    ui_state: &Arc<RwLock<UiSharedState>>,
    asset_root: Option<&Path>,
) -> Option<PathBuf> {
    let root = asset_root?;
    let icons_dir = root.join("web").join("icons");
    if !icons_dir.is_dir() {
        return None;
    }
    let mut candidates = Vec::new();
    {
        let s = ui_state.read();
        if let Some(meta) = s.config.profile_metadata.get(profile_name) {
            for part in meta.target_exe.split(',') {
                let exe = part.trim();
                if !exe.is_empty() {
                    let stem = exe
                        .strip_suffix(".exe")
                        .or_else(|| exe.strip_suffix(".EXE"))
                        .unwrap_or(exe)
                        .to_ascii_lowercase();
                    candidates.push(stem);
                }
            }
        }
    }
    candidates.push(profile_name.trim().to_ascii_lowercase());

    let entries = std::fs::read_dir(&icons_dir).ok()?;
    for entry in entries.flatten() {
        let p = entry.path();
        let is_png = p
            .extension()
            .and_then(|s| s.to_str())
            .map(|s| s.eq_ignore_ascii_case("png"))
            .unwrap_or(false);
        if !is_png {
            continue;
        }
        let stem = p
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if candidates.iter().any(|c| c == &stem) {
            return Some(p);
        }
    }
    None
}

impl EngineCallbacks for StudioCallbacks {
    fn show_osd(&self, title: &str, subtitle: &str, duration_ms: u32) {
        let icon_path = if let Some(prof) = title.strip_prefix("Profile: ") {
            resolve_profile_icon_path(prof.trim(), &self.ui_state, self.asset_root.as_deref())
        } else {
            None
        };
        self.osd
            .show_with_icon(title, subtitle, icon_path, duration_ms);
    }

    fn on_state_changed(&self) {
        if self.studio_visible.load(Ordering::Acquire) {
            if let Some(ref ctx) = *self.egui_ctx.read() {
                ctx.request_repaint();
            }
        }
    }

    fn on_toggle_studio(&self) {
        let currently_visible = self.studio_visible.load(Ordering::Acquire);
        if currently_visible {
            mmmc_core::voice::speak("Studio hidden");
            self.pending_toggle_visible.store(true, Ordering::Release);
            if let Some(ref ctx) = *self.egui_ctx.read() {
                ctx.request_repaint();
            }
        } else {
            mmmc_core::voice::speak("Studio opened");
            self.pending_show.store(true, Ordering::Release);
            self.studio_visible.store(true, Ordering::Release);
            wake_studio_window_win32();
            if let Some(ref ctx) = *self.egui_ctx.read() {
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                ctx.request_repaint();
            }
        }
    }

    fn on_request_create_profile(&self) {
        if let Some((proc_name, exe_path)) = get_focused_process_info() {
            let _ = self.tx.send(EngineEvent::CreateProfileFromFocusedWindow {
                proc_name,
                exe_path,
            });
        }
    }

    fn on_toggle_startup(&self) {
        let next = !is_startup_enabled();
        let _ = set_startup_enabled(next);
        self.osd.show(
            "Windows Startup",
            if next {
                "Enabled (Runs at Login)"
            } else {
                "Disabled"
            },
            2500,
        );
    }
}

fn find_asset_root() -> Option<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            for ancestor in dir.ancestors().take(5) {
                dirs.push(ancestor.to_path_buf());
            }
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        for ancestor in cwd.ancestors().take(5) {
            dirs.push(ancestor.to_path_buf());
        }
    }
    for d in &dirs {
        if d.join("settings.ini").exists() || d.join("assets").is_dir() {
            return Some(d.clone());
        }
    }
    None
}

fn find_config_path(override_path: Option<PathBuf>, asset_root: Option<&Path>) -> PathBuf {
    if let Some(p) = override_path {
        return p;
    }
    if let Some(root) = asset_root {
        let candidate = root.join("settings.ini");
        if candidate.exists() {
            return candidate;
        }
        let default_candidate = root.join("settings.default.ini");
        if default_candidate.exists() {
            let _ = std::fs::copy(&default_candidate, &candidate);
            if candidate.exists() {
                return candidate;
            }
            return default_candidate;
        }
    }
    PathBuf::from("settings.ini")
}

fn load_window_icon(asset_root: Option<&Path>) -> Option<Arc<egui::IconData>> {
    let root = asset_root?;
    let path = root.join("assets").join("app.png");
    let bytes = std::fs::read(path).ok()?;
    let img = image::load_from_memory(&bytes).ok()?.to_rgba8();
    Some(Arc::new(egui::IconData {
        width: img.width(),
        height: img.height(),
        rgba: img.into_raw(),
    }))
}

fn apply_process_hardening() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = timeBeginPeriod(1);
        let hproc = GetCurrentProcess();
        let _ = SetPriorityClass(hproc, HIGH_PRIORITY_CLASS);

        let throttling = PROCESS_POWER_THROTTLING_STATE {
            Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
            ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED
                | PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION,
            StateMask: 0,
        };
        let _ = SetProcessInformation(
            hproc,
            ProcessPowerThrottling,
            &throttling as *const _ as *const _,
            std::mem::size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
        );
    }
}

fn wake_studio_window_win32() {
    unsafe {
        let title = wide("My Mouse My Choice");
        if let Ok(hwnd) = FindWindowW(PCWSTR::null(), PCWSTR(title.as_ptr())) {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = ShowWindow(hwnd, SW_RESTORE);
            let _ = SetForegroundWindow(hwnd);
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut config_override: Option<PathBuf> = None;
    let mut minimized = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--config" => {
                if let Some(val) = args.get(i + 1) {
                    config_override = Some(PathBuf::from(val));
                    i += 1;
                }
            }
            "--minimized" | "/minimized" | "/startup" | "-minimized" | "-startup" => {
                minimized = true;
            }
            _ => {}
        }
        i += 1;
    }

    // Single-instance mutex (shared name with headless engine).
    // If Studio is already running (e.g. hidden in the tray), wake & focus it directly via Win32!
    let mutex_name = wide("Local\\MyMouseMyChoice_Rust_Engine");
    let _mutex = unsafe {
        let h = CreateMutexW(None, false, PCWSTR(mutex_name.as_ptr()));
        if GetLastError() == ERROR_ALREADY_EXISTS {
            wake_studio_window_win32();
            let tray_class = wide("MMMC_Studio_Tray_Host");
            if let Ok(hwnd) = FindWindowW(PCWSTR(tray_class.as_ptr()), PCWSTR::null()) {
                let _ = PostMessageW(
                    hwnd,
                    WM_TRAY_ICON,
                    WPARAM(0),
                    LPARAM(WM_LBUTTONDBLCLK as isize),
                );
            }
            return;
        }
        h
    };

    apply_process_hardening();

    let asset_root = find_asset_root();
    let config_path = find_config_path(config_override, asset_root.as_deref());
    let config = match AppConfig::load_from_file(&config_path) {
        Ok(c) => c,
        Err(err) => {
            eprintln!("Failed to load config '{}': {err}", config_path.display());
            std::process::exit(1);
        }
    };

    let (tx, rx) = unbounded::<EngineEvent>();
    let pending_show = Arc::new(AtomicBool::new(false));
    let pending_toggle_visible = Arc::new(AtomicBool::new(false));
    let pending_exit = Arc::new(AtomicBool::new(false));
    let studio_visible = Arc::new(AtomicBool::new(!minimized));
    let egui_ctx_holder: Arc<RwLock<Option<egui::Context>>> = Arc::new(RwLock::new(None));

    let injector = Arc::new(HybridInjector::new(config.general.use_interception_driver));
    let interception_available = injector.is_interception_available();

    let ui_state = Arc::new(RwLock::new(UiSharedState::new(
        config.clone(),
        config.default_profile_name().to_string(),
        interception_available,
    )));
    let tray_state = Arc::new(RwLock::new(TrayStateSnapshot {
        is_suspended: false,
        auto_switch_enabled: config.auto_switch_enabled,
        snap_tap_enabled: config.settings.snap_tap_enabled,
        current_profile: config.default_profile_name().to_string(),
        profiles: config.profiles.clone(),
        shortcuts: config.shortcuts.clone(),
    }));
    let osd_handle_slot: Arc<RwLock<OsdHandle>> = Arc::new(RwLock::new(OsdHandle::noop()));

    // Spawn dedicated Win32 Tray + OSD thread
    let hidpp_resync = Arc::new(AtomicBool::new(false));
    let hidpp_resync_tray = hidpp_resync.clone();
    let tray_tid = Arc::new(AtomicU32::new(0));
    let osd_ready = Arc::new(AtomicBool::new(false));
    let tray_tid_bg = tray_tid.clone();
    let osd_ready_bg = osd_ready.clone();
    let tray_icon_path = asset_root
        .as_ref()
        .map(|r| r.join("assets").join("app.ico"))
        .filter(|p| p.exists());
    let tray_state_bg = tray_state.clone();
    let tx_tray = tx.clone();
    let pending_show_tray = pending_show.clone();
    let pending_exit_tray = pending_exit.clone();
    let egui_ctx_tray = egui_ctx_holder.clone();
    let osd_slot_bg = osd_handle_slot.clone();
    let notif_mode = config.settings.notification_mode;

    let tray_join = thread::Builder::new()
        .name("mmmc-tray".to_string())
        .spawn(move || unsafe {
            let _ = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            tray_tid_bg.store(GetCurrentThreadId(), Ordering::Release);
            let _osd_win = OsdWindow::create(notif_mode);
            if let Some(ref w) = _osd_win {
                *osd_slot_bg.write() = w.handle();
            }
            osd_ready_bg.store(true, Ordering::Release);
            if let Some(tray_hwnd) = create_tray_host_window() {
                let tray = TrayIcon::create(tray_hwnd, tray_icon_path.as_deref());
                TRAY_CTX.with(|cell| {
                    *cell.borrow_mut() = Some(TrayThreadCtx {
                        tray,
                        tray_state: tray_state_bg,
                        tx: tx_tray,
                        pending_show: pending_show_tray,
                        pending_exit: pending_exit_tray,
                        egui_ctx: egui_ctx_tray,
                        hidpp_resync: hidpp_resync_tray,
                    });
                });

                let mut msg = MSG::default();
                while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }

                TRAY_CTX.with(|cell| {
                    let _ = cell.borrow_mut().take();
                });
                let _ = DestroyWindow(tray_hwnd);
            }
        })
        .expect("failed to spawn tray thread");

    // Wait until OSD window handle is actually initialized (never grab noop!)
    for _ in 0..100 {
        if osd_ready.load(Ordering::Acquire) {
            break;
        }
        thread::sleep(Duration::from_millis(5));
    }
    let osd_handle = osd_handle_slot.read().clone();

    let callbacks = Arc::new(StudioCallbacks {
        osd: osd_handle.clone(),
        tx: tx.clone(),
        pending_show: pending_show.clone(),
        pending_toggle_visible: pending_toggle_visible.clone(),
        studio_visible: studio_visible.clone(),
        egui_ctx: egui_ctx_holder.clone(),
        ui_state: ui_state.clone(),
        asset_root: asset_root.clone(),
    });

    let hidpp_status = Arc::new(RwLock::new(HidppStatus::default()));
    let mut hidpp = start_hidpp_daemon_with_resync(tx.clone(), hidpp_status, true, hidpp_resync);
    let hidpp_host_mode = hidpp.host_mode_flag();
    let hidpp_cmd_tx = hidpp.command_sender();

    let mut engine = ProfileEngine::new(config.clone(), injector.clone(), callbacks);
    engine.set_hidpp_cmd_tx(hidpp_cmd_tx.clone());
    let hook_snapshot = Arc::new(RwLock::new(engine.build_hook_snapshot()));
    let mon_snapshot = Arc::new(RwLock::new(MonitorConfigSnapshot {
        auto_switch_enabled: engine.config.auto_switch_enabled,
        locked_profile: engine.config.locked_profile.clone(),
        has_any_hover_profile: engine.config.has_any_hover_profile(),
        current_profile: engine.current_profile.clone(),
        focus_mode: engine.config.general.focus_on_hover_mode,
        focus_delay_ms: engine.config.general.focus_on_hover_delay_ms,
        config: engine.config.clone(),
    }));

    // Dedicated engine thread
    let hook_snap_eng = hook_snapshot.clone();
    let mon_snap_eng = mon_snapshot.clone();
    let tray_state_eng = tray_state.clone();
    let ui_state_eng = ui_state.clone();
    let osd_slot_eng = osd_handle_slot.clone();
    let injector_eng = injector.clone();
    let studio_visible_eng = studio_visible.clone();
    let egui_ctx_eng = egui_ctx_holder.clone();

    let engine_join = thread::Builder::new()
        .name("mmmc-engine".to_string())
        .spawn(move || {
            let mut engine = engine;
            let mut last_cfg_ptr = engine.config.profiles.len();
            loop {
                match rx.recv_timeout(Duration::from_millis(50)) {
                    Ok(ev) => {
                        let config_mutated = matches!(
                            ev,
                            EngineEvent::SaveButtonLayer { .. }
                                | EngineEvent::ResetButtonMapping { .. }
                                | EngineEvent::UpdateButtonConfig { .. }
                                | EngineEvent::ResetHardwareKeysToDefaults
                                | EngineEvent::SaveDiagramPoints(_)
                                | EngineEvent::AddProfile { .. }
                                | EngineEvent::DeleteProfile(_)
                                | EngineEvent::RenameProfile { .. }
                                | EngineEvent::UpdateProfileMeta { .. }
                                | EngineEvent::SetLockedProfile(_)
                                | EngineEvent::UpdateGeneralSettings { .. }
                                | EngineEvent::UpdateAppSettings { .. }
                                | EngineEvent::UpdateShortcuts(_)
                                | EngineEvent::SaveActionPreset(_)
                                | EngineEvent::DeleteActionPreset(_)
                                | EngineEvent::ImportConfigBackup(_)
                                | EngineEvent::UpdateGameKeyDelay(_)
                                | EngineEvent::SetSwitchOnHoverAll(_)
                                | EngineEvent::ReloadConfig
                                | EngineEvent::ToggleAutoSwitch
                                | EngineEvent::ToggleSnapTap
                                | EngineEvent::ToggleInterception
                                | EngineEvent::CreateProfileFromFocusedWindow { .. }
                                | EngineEvent::QuickRemapKey { .. }
                                | EngineEvent::QuickRemapMouseButton { .. }
                        );
                        let keep_running = engine.handle_event(ev);
                        let new_len = engine.config.profiles.len();
                        let cfg_changed = config_mutated || new_len != last_cfg_ptr;
                        last_cfg_ptr = new_len;

                        sync_all(
                            &mut engine,
                            cfg_changed,
                            &hook_snap_eng,
                            &mon_snap_eng,
                            &tray_state_eng,
                            &ui_state_eng,
                            &osd_slot_eng,
                            &injector_eng,
                        );
                        if studio_visible_eng.load(Ordering::Acquire) {
                            if let Some(ref ctx) = *egui_ctx_eng.read() {
                                ctx.request_repaint();
                            }
                        }
                        if !keep_running {
                            break;
                        }
                    }
                    Err(crossbeam_channel::RecvTimeoutError::Timeout) => {
                        if engine.tick(std::time::Instant::now()) {
                            sync_all(
                                &mut engine,
                                true,
                                &hook_snap_eng,
                                &mon_snap_eng,
                                &tray_state_eng,
                                &ui_state_eng,
                                &osd_slot_eng,
                                &injector_eng,
                            );
                        }
                    }
                    Err(crossbeam_channel::RecvTimeoutError::Disconnected) => break,
                }
            }
            engine.stop_all_running_macros(true);
        })
        .expect("failed to spawn engine thread");

    mmmc_core::hooks::diag_log_reset();
    let hooks = HookController::start(hook_snapshot, tx.clone());
    let winmon = WindowMonitor::start(mon_snapshot, tx.clone());

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("My Mouse My Choice")
        .with_inner_size([1380.0, 860.0])
        .with_min_inner_size([1040.0, 680.0])
        .with_visible(!minimized);
    if let Some(icon) = load_window_icon(asset_root.as_deref()) {
        viewport = viewport.with_icon(icon);
    }

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    let shared = StudioSharedHandles {
        ui_state,
        tx: tx.clone(),
        asset_root,
        pending_show,
        pending_toggle_visible,
        pending_exit,
        studio_visible,
        egui_ctx: egui_ctx_holder,
        hidpp_host_mode,
        hidpp_cmd_tx,
    };

    let _ = eframe::run_native(
        "My Mouse My Choice",
        options,
        Box::new(move |cc| Ok(Box::new(StudioApp::new(cc, shared)))),
    );

    // Clean shutdown of all background threads
    hidpp.shutdown();
    hooks.stop();
    winmon.stop();
    let _ = tx.send(EngineEvent::Shutdown);
    let _ = engine_join.join();
    let tid = tray_tid.load(Ordering::Acquire);
    if tid != 0 {
        unsafe {
            let _ = PostThreadMessageW(tid, WM_QUIT, WPARAM(0), LPARAM(0));
        }
    }
    let _ = tray_join.join();
    unsafe {
        let _ = timeEndPeriod(1);
    }
}

#[allow(clippy::too_many_arguments)]
fn sync_all(
    engine: &mut ProfileEngine,
    config_changed: bool,
    hook_snap: &Arc<RwLock<mmmc_core::engine::HookSnapshot>>,
    mon_snap: &Arc<RwLock<MonitorConfigSnapshot>>,
    tray_state: &Arc<RwLock<TrayStateSnapshot>>,
    ui_state: &Arc<RwLock<UiSharedState>>,
    osd_slot: &Arc<RwLock<OsdHandle>>,
    injector: &HybridInjector,
) {
    *hook_snap.write() = engine.build_hook_snapshot();
    {
        let mut ms = mon_snap.write();
        ms.auto_switch_enabled = engine.config.auto_switch_enabled;
        ms.locked_profile = engine.config.locked_profile.clone();
        ms.has_any_hover_profile = engine.config.has_any_hover_profile();
        ms.current_profile = engine.current_profile.clone();
        ms.focus_mode = engine.config.general.focus_on_hover_mode;
        ms.focus_delay_ms = engine.config.general.focus_on_hover_delay_ms;
        ms.config.general.switch_on_hover_all = engine.config.general.switch_on_hover_all;
        if config_changed {
            ms.config = engine.config.clone();
        }
    }
    {
        let mut ts = tray_state.write();
        ts.is_suspended = engine.is_master_suspended;
        ts.auto_switch_enabled = engine.config.auto_switch_enabled;
        ts.snap_tap_enabled = engine.snap_tap.enabled;
        ts.current_profile = engine.current_profile.clone();
        if config_changed {
            ts.profiles = engine.config.profiles.clone();
            ts.shortcuts = engine.config.shortcuts.clone();
        }
    }
    engine.sync_ui_state(&mut ui_state.write(), config_changed);
    osd_slot.read().set_mode(engine.config.settings.notification_mode);
    injector.set_interception_enabled(engine.config.general.use_interception_driver);
}

fn create_tray_host_window() -> Option<HWND> {
    let hinstance = unsafe { GetModuleHandleW(None).ok()? };
    let class_name = wide("MMMC_Studio_Tray_Host");
    let wc = WNDCLASSW {
        lpfnWndProc: Some(tray_wnd_proc),
        hInstance: hinstance.into(),
        lpszClassName: PCWSTR(class_name.as_ptr()),
        ..Default::default()
    };
    unsafe {
        RegisterClassW(&wc);
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PCWSTR(class_name.as_ptr()),
            PCWSTR(class_name.as_ptr()),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            None,
            None,
            hinstance,
            None,
        )
        .ok()
    }
}

unsafe extern "system" fn tray_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_TRAY_ICON => {
            let ev = lparam.0 as u32;
            if ev == WM_RBUTTONUP {
                let exit_req = TRAY_CTX.with(|cell| {
                    if let Some(ref ctx) = *cell.borrow() {
                        ctx.tray.show_menu(&ctx.tray_state, &ctx.tx)
                    } else {
                        false
                    }
                });
                if exit_req {
                    TRAY_CTX.with(|cell| {
                        if let Some(ref ctx) = *cell.borrow() {
                            ctx.pending_exit.store(true, Ordering::Release);
                            if let Some(ref ectx) = *ctx.egui_ctx.read() {
                                ectx.send_viewport_cmd(egui::ViewportCommand::Close);
                                ectx.request_repaint();
                            }
                        }
                    });
                    PostQuitMessage(0);
                }
            } else if ev == WM_LBUTTONUP || ev == WM_LBUTTONDBLCLK {
                wake_studio_window_win32();
                TRAY_CTX.with(|cell| {
                    if let Some(ref ctx) = *cell.borrow() {
                        ctx.pending_show.store(true, Ordering::Release);
                        if let Some(ref ectx) = *ctx.egui_ctx.read() {
                            ectx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                            ectx.send_viewport_cmd(egui::ViewportCommand::Focus);
                            ectx.request_repaint();
                        }
                    }
                });
            }
            LRESULT(0)
        }
        WM_POWERBROADCAST => {
            if wparam.0 == PBT_APMRESUMEAUTOMATIC || wparam.0 == PBT_APMRESUMESUSPEND {
                mmmc_core::hooks::reinstall_hooks();
                TRAY_CTX.with(|cell| {
                    if let Some(ref ctx) = *cell.borrow() {
                        ctx.hidpp_resync.store(true, Ordering::Release);
                    }
                });
            }
            LRESULT(1)
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
