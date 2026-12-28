use crossbeam_channel::{unbounded, Sender};
use mmmc_core::config::{AppConfig, GlobalShortcutsConfig};
use mmmc_core::engine::{EngineCallbacks, EngineEvent, ProfileEngine};
use mmmc_core::hidpp::{start_hidpp_daemon, HidppStatus};
use mmmc_core::hooks::HookController;
use mmmc_core::injector::HybridInjector;
use mmmc_core::osd::{OsdHandle, OsdWindow};
use mmmc_core::tray::{
    is_startup_enabled, set_startup_enabled, wide, TrayIcon, TrayStateSnapshot, WM_TRAY_ICON,
};
use mmmc_core::window_monitor::{get_focused_process_info, MonitorConfigSnapshot, WindowMonitor};
use parking_lot::RwLock;
use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::Arc;
use std::thread;
use std::time::Duration;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Media::{timeBeginPeriod, timeEndPeriod};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{
    CreateMutexW, GetCurrentProcess, SetPriorityClass, SetProcessInformation,
    ProcessPowerThrottling, HIGH_PRIORITY_CLASS, PROCESS_POWER_THROTTLING_CURRENT_VERSION,
    PROCESS_POWER_THROTTLING_EXECUTION_SPEED, PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION,
    PROCESS_POWER_THROTTLING_STATE,
};
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
    PostQuitMessage, RegisterClassW, TranslateMessage, MSG, WINDOW_EX_STYLE, WINDOW_STYLE,
    WM_DESTROY, WM_RBUTTONUP, WNDCLASSW,
};

struct UiContext {
    tray: TrayIcon,
    tray_state: Arc<RwLock<TrayStateSnapshot>>,
    tx: Sender<EngineEvent>,
}

thread_local! {
    static UI_CTX: RefCell<Option<UiContext>> = const { RefCell::new(None) };
}

struct RuntimeCallbacks {
    osd: OsdHandle,
    tx: Sender<EngineEvent>,
}

impl EngineCallbacks for RuntimeCallbacks {
    fn show_osd(&self, title: &str, subtitle: &str, duration_ms: u32) {
        self.osd.show(title, subtitle, duration_ms);
    }

    fn on_state_changed(&self) {}

    fn on_toggle_studio(&self) {
        self.osd.show(
            "My Mouse My Choice (Rust Engine)",
            "Phase 1 headless engine active (Phase 2 egui Studio coming next)",
            2800,
        );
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

fn find_config_path(override_path: Option<PathBuf>) -> PathBuf {
    if let Some(p) = override_path {
        return p;
    }

    let mut search_dirs = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            for ancestor in dir.ancestors().take(5) {
                search_dirs.push(ancestor.to_path_buf());
            }
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        for ancestor in cwd.ancestors().take(5) {
            search_dirs.push(ancestor.to_path_buf());
        }
    }

    for dir in &search_dirs {
        let candidate = dir.join("settings.ini");
        if candidate.exists() {
            return candidate;
        }
    }
    for dir in &search_dirs {
        let default_candidate = dir.join("settings.default.ini");
        if default_candidate.exists() {
            let target = dir.join("settings.ini");
            let _ = std::fs::copy(&default_candidate, &target);
            if target.exists() {
                return target;
            }
            return default_candidate;
        }
    }
    PathBuf::from("settings.ini")
}

fn find_icon_path() -> Option<PathBuf> {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            for ancestor in dir.ancestors().take(5) {
                let candidate = ancestor.join("assets").join("app.ico");
                if candidate.exists() {
                    return Some(candidate);
                }
            }
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        for ancestor in cwd.ancestors().take(5) {
            let candidate = ancestor.join("assets").join("app.ico");
            if candidate.exists() {
                return Some(candidate);
            }
        }
    }
    None
}

fn print_config_summary(cfg: &AppConfig) {
    println!("Config path: {}", cfg.config_path.display());
    println!(
        "Default profile: {} | AutoSwitch: {} | GameKeyDelay: {}ms | Interception: {}",
        cfg.default_profile_name(),
        cfg.auto_switch_enabled,
        cfg.general.game_key_delay_ms,
        cfg.general.use_interception_driver
    );
    println!(
        "SnapTap: enabled={} mode={:?} dwell={}ms | NotificationMode: {:?}",
        cfg.settings.snap_tap_enabled,
        cfg.settings.snap_tap_mode,
        cfg.settings.snap_tap_dwell_ms,
        cfg.settings.notification_mode
    );
    println!("Profiles ({}): {}", cfg.profiles.len(), cfg.profiles.join(", "));
    let mut hw_pairs: Vec<(&String, &String)> = cfg.button_to_hw_key.iter().collect();
    hw_pairs.sort_by_key(|(k, _)| *k);
    let hw_summary: Vec<String> = hw_pairs
        .into_iter()
        .map(|(btn, key)| format!("{btn}={key}"))
        .collect();
    println!("Hardware keys: {}", hw_summary.join(", "));
    println!(
        "Shortcuts: QuickRemap={} | CreateProfile={} | ToggleStudio={} | Killswitch={} | BShift={}",
        GlobalShortcutsConfig::format_display(&cfg.shortcuts.quick_remap),
        GlobalShortcutsConfig::format_display(&cfg.shortcuts.create_profile),
        GlobalShortcutsConfig::format_display(&cfg.shortcuts.toggle_studio),
        GlobalShortcutsConfig::format_display(&cfg.shortcuts.master_killswitch),
        GlobalShortcutsConfig::format_display(&cfg.shortcuts.quick_remap_bshift),
    );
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

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut config_override: Option<PathBuf> = None;
    let mut check_config = false;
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
            "--check-config" => check_config = true,
            "--minimized" | "/minimized" | "/startup" | "-minimized" | "-startup" => {
                minimized = true;
            }
            _ => {}
        }
        i += 1;
    }

    let config_path = find_config_path(config_override);
    let config = match AppConfig::load_from_file(&config_path) {
        Ok(c) => c,
        Err(err) => {
            eprintln!("Failed to load config '{}': {err}", config_path.display());
            std::process::exit(1);
        }
    };

    if check_config {
        print_config_summary(&config);
        return;
    }

    // Single-instance mutex
    let mutex_name = wide("Local\\MyMouseMyChoice_Rust_Engine");
    let _mutex = unsafe {
        let h = CreateMutexW(None, false, PCWSTR(mutex_name.as_ptr()));
        if GetLastError() == ERROR_ALREADY_EXISTS {
            eprintln!("My Mouse My Choice Rust Engine is already running.");
            return;
        }
        h
    };

    apply_process_hardening();

    let (tx, rx) = unbounded::<EngineEvent>();
    let osd_window = OsdWindow::create(config.settings.notification_mode);
    let osd_handle = osd_window
        .as_ref()
        .map(|w| w.handle())
        .unwrap_or_else(OsdHandle::noop);

    let injector = Arc::new(HybridInjector::new(config.general.use_interception_driver));
    let callbacks = Arc::new(RuntimeCallbacks {
        osd: osd_handle.clone(),
        tx: tx.clone(),
    });

    let hidpp_status = Arc::new(RwLock::new(HidppStatus::default()));
    let mut hidpp = start_hidpp_daemon(tx.clone(), hidpp_status, true);

    let mut engine = ProfileEngine::new(config.clone(), injector.clone(), callbacks);
    engine.set_hidpp_cmd_tx(hidpp.command_sender());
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
    let tray_state = Arc::new(RwLock::new(TrayStateSnapshot {
        is_suspended: engine.is_master_suspended,
        auto_switch_enabled: engine.config.auto_switch_enabled,
        snap_tap_enabled: engine.snap_tap.enabled,
        current_profile: engine.current_profile.clone(),
        profiles: engine.config.profiles.clone(),
        shortcuts: engine.config.shortcuts.clone(),
    }));

    // Dedicated engine thread
    let hook_snap_eng = hook_snapshot.clone();
    let mon_snap_eng = mon_snapshot.clone();
    let tray_state_eng = tray_state.clone();
    let osd_eng = osd_handle.clone();
    let injector_eng = injector.clone();
    let engine_join = thread::Builder::new()
        .name("mmmc-engine".to_string())
        .spawn(move || {
            let mut engine = engine;
            loop {
                match rx.recv_timeout(Duration::from_millis(50)) {
                    Ok(ev) => {
                        let keep_running = engine.handle_event(ev);
                        sync_snapshots(
                            &engine,
                            &hook_snap_eng,
                            &mon_snap_eng,
                            &tray_state_eng,
                            &osd_eng,
                            &injector_eng,
                        );
                        if !keep_running {
                            break;
                        }
                    }
                    Err(crossbeam_channel::RecvTimeoutError::Timeout) => {
                        if engine.tick(std::time::Instant::now()) {
                            sync_snapshots(
                                &engine,
                                &hook_snap_eng,
                                &mon_snap_eng,
                                &tray_state_eng,
                                &osd_eng,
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

    // Start dedicated low-level input hooks & event-driven window monitor
    let hooks = HookController::start(hook_snapshot, tx.clone());
    let winmon = WindowMonitor::start(mon_snapshot, tx.clone());

    // Hidden message window hosting the system tray icon
    let tray_hwnd = create_tray_host_window().expect("failed to create tray window");
    let icon_path = find_icon_path();
    let tray = TrayIcon::create(tray_hwnd, icon_path.as_deref());
    UI_CTX.with(|cell| {
        *cell.borrow_mut() = Some(UiContext {
            tray,
            tray_state,
            tx: tx.clone(),
        });
    });

    println!(
        "My Mouse My Choice (Rust Engine) running — Config: {} | Profile: {} | Right-click system tray icon to manage or Exit",
        config.config_path.display(),
        config.default_profile_name()
    );

    if !minimized {
        osd_handle.show(
            "My Mouse My Choice Active (Rust)",
            &format!("Profile: {} (Ready)", config.default_profile_name()),
            2800,
        );
    }

    // Main thread Win32 message loop for Tray + OSD
    unsafe {
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    // Clean shutdown
    UI_CTX.with(|cell| {
        let _ = cell.borrow_mut().take();
    });
    hidpp.shutdown();
    hooks.stop();
    winmon.stop();
    let _ = tx.send(EngineEvent::Shutdown);
    let _ = engine_join.join();
    unsafe {
        let _ = DestroyWindow(tray_hwnd);
        let _ = timeEndPeriod(1);
    }
}

fn sync_snapshots(
    engine: &ProfileEngine,
    hook_snap: &Arc<RwLock<mmmc_core::engine::HookSnapshot>>,
    mon_snap: &Arc<RwLock<MonitorConfigSnapshot>>,
    tray_state: &Arc<RwLock<TrayStateSnapshot>>,
    osd: &OsdHandle,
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
        ms.config = engine.config.clone();
    }
    {
        let mut ts = tray_state.write();
        ts.is_suspended = engine.is_master_suspended;
        ts.auto_switch_enabled = engine.config.auto_switch_enabled;
        ts.snap_tap_enabled = engine.snap_tap.enabled;
        ts.current_profile = engine.current_profile.clone();
        ts.profiles = engine.config.profiles.clone();
        ts.shortcuts = engine.config.shortcuts.clone();
    }
    osd.set_mode(engine.config.settings.notification_mode);
    injector.set_interception_enabled(engine.config.general.use_interception_driver);
}

fn create_tray_host_window() -> Option<HWND> {
    let hinstance = unsafe { GetModuleHandleW(None).ok()? };
    let class_name = wide("MMMC_Tray_Host");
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
            if lparam.0 as u32 == WM_RBUTTONUP {
                let exit_requested = UI_CTX.with(|cell| {
                    if let Some(ref ctx) = *cell.borrow() {
                        ctx.tray.show_menu(&ctx.tray_state, &ctx.tx)
                    } else {
                        false
                    }
                });
                if exit_requested {
                    PostQuitMessage(0);
                }
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
