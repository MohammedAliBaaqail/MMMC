use crate::config::{AppConfig, FocusOnHoverMode};
use crate::engine::EngineEvent;
use crossbeam_channel::Sender;
use parking_lot::RwLock;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use windows::core::PWSTR;
use windows::Win32::Foundation::{BOOL, CloseHandle, HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS,
};
use windows::Win32::Foundation::{BOOL, CloseHandle, HWND, LPARAM, POINT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::System::Threading::{
    GetCurrentThreadId, OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_FORMAT,
    PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::HiDpi::{
    SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, EnumChildWindows, GetClassNameW, GetCursorPos, GetForegroundWindow,
    GetLayeredWindowAttributes, GetMessageW, GetTopWindow, GetWindow, GetWindowLongW,
    GetWindowRect, GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible, KillTimer,
    PostThreadMessageW, SetForegroundWindow, SetTimer, TranslateMessage, EVENT_SYSTEM_FOREGROUND,
    GWL_EXSTYLE, GW_HWNDNEXT, LAYERED_WINDOW_ATTRIBUTES_FLAGS, LWA_ALPHA, MSG,
    WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WM_QUIT, WM_TIMER, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
    DispatchMessageW, EnumChildWindows, GetAncestor, GetClassNameW, GetCursorPos,
    GetForegroundWindow, GetMessageW, GetWindowThreadProcessId, IsWindow, IsWindowVisible,
    KillTimer, PostThreadMessageW, SetForegroundWindow, SetTimer, TranslateMessage,
    WindowFromPoint, EVENT_SYSTEM_FOREGROUND, GA_ROOT, MSG, WINEVENT_OUTOFCONTEXT,
    WINEVENT_SKIPOWNPROCESS, WM_QUIT, WM_TIMER,
};

const HOVER_CHECK_MS: u32 = 80;

#[derive(Debug, Clone)]
pub struct MonitorConfigSnapshot {
    pub auto_switch_enabled: bool,
    pub locked_profile: String,
    pub has_any_hover_profile: bool,
    pub current_profile: String,
    pub focus_mode: FocusOnHoverMode,
    pub focus_delay_ms: u64,
    pub config: AppConfig,
}

struct MonitorState {
    snapshot: Arc<RwLock<MonitorConfigSnapshot>>,
    tx: Sender<EngineEvent>,
}

static MONITOR_STATE: OnceLock<MonitorState> = OnceLock::new();

pub struct WindowMonitor {
    thread_id: Arc<AtomicU32>,
    join: Option<JoinHandle<()>>,
}

impl WindowMonitor {
    pub fn start(
        snapshot: Arc<RwLock<MonitorConfigSnapshot>>,
        tx: Sender<EngineEvent>,
    ) -> Self {
        let _ = MONITOR_STATE.set(MonitorState { snapshot, tx });

        let thread_id = Arc::new(AtomicU32::new(0));
        let tid_bg = thread_id.clone();

        let join = thread::Builder::new()
            .name("mmmc-winmon".to_string())
            .spawn(move || unsafe {
                // CRITICAL: Ensure GetCursorPos, GetWindowRect, and DWMWA_EXTENDED_FRAME_BOUNDS
                // all use identical physical pixel coordinates on mixed-DPI multi-monitor setups!
                // CRITICAL: Per-Monitor V2 DPI awareness so GetCursorPos & WindowFromPoint
                // operate in true physical coordinates across mixed-DPI multi-monitor setups!
                let _ = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
                tid_bg.store(GetCurrentThreadId(), Ordering::Release);

                // Event-driven foreground window tracking
                let hook: HWINEVENTHOOK = SetWinEventHook(
                    EVENT_SYSTEM_FOREGROUND,
                    EVENT_SYSTEM_FOREGROUND,
                    None,
                    Some(win_event_proc),
                    0,
                    0,
                    WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
                );

                // Initial evaluation
                let mut last_hover_hwnd: isize = 0;
                let mut hover_start: Option<Instant> = None;
                evaluate_window_state(&mut last_hover_hwnd, &mut hover_start);

                // Capture OS-assigned timer ID (SetTimer(None, ...) ignores requested nIDEvent!)
                let timer_id = SetTimer(None, 0, HOVER_CHECK_MS, None);

                let mut msg = MSG::default();
                while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                    if timer_id != 0 && msg.message == WM_TIMER && msg.wParam.0 == timer_id {
                        evaluate_window_state(&mut last_hover_hwnd, &mut hover_start);
                        continue;
                    }
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }

                if timer_id != 0 {
                    let _ = KillTimer(None, timer_id);
                }
                if !hook.0.is_null() {
                    let _ = UnhookWinEvent(hook);
                }
            })
            .expect("failed to spawn window monitor thread");

        Self {
            thread_id,
            join: Some(join),
        }
    }

    pub fn stop(mut self) {
        let tid = self.thread_id.load(Ordering::Acquire);
        if tid != 0 {
            unsafe {
                let _ = PostThreadMessageW(tid, WM_QUIT, WPARAM(0), LPARAM(0));
            }
        }
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

unsafe extern "system" fn win_event_proc(
    _hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    _id_object: i32,
    _id_child: i32,
    _thread: u32,
    _time: u32,
) {
    if event == EVENT_SYSTEM_FOREGROUND && !hwnd.0.is_null() {
        let mut dummy_hwnd = 0isize;
        let mut dummy_start = None;
        evaluate_window_state(&mut dummy_hwnd, &mut dummy_start);
    }
}

/// Returns `true` if `hwnd` is cloaked by DWM (hidden UWP app / other virtual desktop).
unsafe fn is_window_cloaked(hwnd: HWND) -> bool {
    let mut cloaked: u32 = 0;
    let res = DwmGetWindowAttribute(
        hwnd,
        DWMWA_CLOAKED,
        &mut cloaked as *mut _ as *mut _,
        std::mem::size_of::<u32>() as u32,
    );
    res.is_ok() && cloaked != 0
}

/// Returns the true visible frame rectangle (excluding Windows 10/11 invisible shadow margins).
unsafe fn visible_window_rect(hwnd: HWND) -> Option<RECT> {
    let mut rect = RECT::default();
    let ok = DwmGetWindowAttribute(
        hwnd,
        DWMWA_EXTENDED_FRAME_BOUNDS,
        &mut rect as *mut _ as *mut _,
        std::mem::size_of::<RECT>() as u32,
    )
    .is_ok();
    if !ok && GetWindowRect(hwnd, &mut rect).is_err() {
        return None;
    }
    if rect.right <= rect.left || rect.bottom <= rect.top {
        return None;
    }
    Some(rect)
}

/// For UWP apps hosted inside `ApplicationFrameHost.exe`, find the real child process name.
fn resolve_uwp_child_proc(parent: HWND, parent_pid: u32) -> Option<String> {
    struct Ctx {
        parent_pid: u32,
        found_proc: Option<String>,
    }
    unsafe extern "system" fn child_proc(child: HWND, lparam: LPARAM) -> BOOL {
        let ctx = &mut *(lparam.0 as *mut Ctx);
        let mut cpid: u32 = 0;
        GetWindowThreadProcessId(child, Some(&mut cpid));
        if cpid != 0 && cpid != ctx.parent_pid {
            if let Some(path) = query_process_exe_path(child) {
                if let Some(name) = path.file_name().and_then(|s| s.to_str()) {
                    if !name.eq_ignore_ascii_case("ApplicationFrameHost.exe") {
                        ctx.found_proc = Some(name.to_string());
                        return BOOL(0); // stop
                        return BOOL(0);
                    }
                }
            }
        }
        BOOL(1)
    }

    let mut ctx = Ctx {
        parent_pid,
        found_proc: None,
    };
    unsafe {
        let _ = EnumChildWindows(
            parent,
            Some(child_proc),
            LPARAM(&mut ctx as *mut _ as isize),
        );
    }
    ctx.found_proc
}

fn is_overlay_process(proc_name: &str) -> bool {
/// Exact AutoHotkey `MouseGetPos(&mX, &mY, &mHwnd)` hit-test using Windows' kernel
/// `WindowFromPoint` (which natively handles per-pixel alpha `UpdateLayeredWindow`,
/// `WM_NCHITTEST` `HTTRANSPARENT`, `SetWindowRgn`, and cloaked windows!) + `GetAncestor(GA_ROOT)`.
fn find_window_under_cursor(pt: POINT) -> Option<(HWND, String, String)> {
    unsafe {
        let raw = WindowFromPoint(pt);
        if raw.0.is_null() {
            return None;
        }
        let root = {
            let r = GetAncestor(raw, GA_ROOT);
            if r.0.is_null() {
                raw
            } else {
                r
            }
        };
        let (mut proc_name, win_class) = query_window_info(root)?;
        if proc_name.eq_ignore_ascii_case("ApplicationFrameHost.exe") {
            let mut pid = 0u32;
            GetWindowThreadProcessId(root, Some(&mut pid));
            if let Some(real) = resolve_uwp_child_proc(root, pid) {
                proc_name = real;
            }
        }
        Some((root, proc_name, win_class))
    }
}

fn is_own_studio_process(proc_name: &str) -> bool {
    let p_lc = proc_name.to_ascii_lowercase();
    matches!(
        p_lc.as_str(),
        "nvidia overlay.exe"
            | "nvidia share.exe"
            | "nvcontainer.exe"
            | "gameoverlayui.exe"
            | "rtss.exe"
            | "rtsshooksloader64.exe"
            | "powertoys.quickaccess.exe"
            | "powertoys.colorpickerui.exe"
            | "powertoys.alwaysontop.exe"
            | "gamebar.exe"
            | "textinputhost.exe"
            | "dwm.exe"
        "mmmc-engine.exe" | "mmmc-studio.exe" | "autohotkey64.exe" | "msedgewebview2.exe"
    )
}

/// Walk top-level visible windows in exact front-to-back Z-order to find the real window under `pt`.
/// Completely ignores transparent overlays (NVIDIA Overlay, Discord, OSD, PowerToys) & cloaked windows.
fn find_real_window_at(pt: POINT) -> Option<(HWND, String, String)> {
    unsafe {
        let mut curr = GetTopWindow(None).ok()?;
        let mut steps = 0usize;
        while !curr.0.is_null() && steps < 512 {
            steps += 1;
            let next = GetWindow(curr, GW_HWNDNEXT).unwrap_or(HWND(std::ptr::null_mut()));

            if IsWindowVisible(curr).as_bool()
                && !IsIconic(curr).as_bool()
                && !is_window_cloaked(curr)
            {
                let ex = GetWindowLongW(curr, GWL_EXSTYLE) as u32;
                let is_clickthrough = (ex & WS_EX_TRANSPARENT.0) != 0;
                let is_floating_tool =
                    (ex & WS_EX_TOOLWINDOW.0) != 0 && (ex & WS_EX_NOACTIVATE.0) != 0;
                let is_zero_alpha = if (ex & WS_EX_LAYERED.0) != 0 {
                    let mut alpha: u8 = 255;
                    let mut flags = LAYERED_WINDOW_ATTRIBUTES_FLAGS(0);
                    GetLayeredWindowAttributes(curr, None, Some(&mut alpha), Some(&mut flags))
                        .is_ok()
                        && (flags.0 & LWA_ALPHA.0) != 0
                        && alpha == 0
                } else {
                    false
                };

                if !is_clickthrough && !is_floating_tool && !is_zero_alpha {
                    if let Some(rect) = visible_window_rect(curr) {
                        if pt.x >= rect.left
                            && pt.x < rect.right
                            && pt.y >= rect.top
                            && pt.y < rect.bottom
                        {
                            if let Some((mut proc_name, win_class)) = query_window_info(curr) {
                                // Unwrap UWP ApplicationFrameHost -> real app exe
                                if proc_name.eq_ignore_ascii_case("ApplicationFrameHost.exe") {
                                    let mut pid = 0u32;
                                    GetWindowThreadProcessId(curr, Some(&mut pid));
                                    if let Some(real) = resolve_uwp_child_proc(curr, pid) {
                                        proc_name = real;
                                    }
                                }
                                // Skip transparent/game overlays so we hit the real window underneath!
                                if !is_overlay_process(&proc_name) {
                                    return Some((curr, proc_name, win_class));
                                }
                            }
                        }
                    }
                }
            }

            curr = next;
        }
fn is_taskbar_or_desktop(proc_name: &str, win_class: &str) -> bool {
    if matches!(
        win_class,
        "Shell_TrayWnd"
            | "Shell_SecondaryTrayWnd"
            | "Progman"
            | "WorkerW"
            | "NotifyIconOverflowWindow"
            | "TopLevelWindowForOverflowXamlIsland"
    ) {
        return true;
    }
    None
    let p_lc = proc_name.to_ascii_lowercase();
    p_lc == "explorer.exe" && win_class != "CabinetWClass"
}

/// Unified window monitor matching the original AHK `CheckActiveWindow()` state machine:
/// 1. When `switch_on_hover_all` is ON: cursor hover forcefully overrides all profiles (or falls back to Desktop).
/// 2. When `switch_on_hover_all` is OFF: checks hover-enabled profiles first; if cursor leaves them, falls back
///    to the active focused window so you never get stuck on a hovered profile!
/// 3. Handles Focus-Follows-Mouse dwell activation independently.
/// Unified window monitor matching AutoHotkey's `CheckActiveWindow()` behavior:
/// 1. Uses native `WindowFromPoint` + `GetAncestor(GA_ROOT)` (identical to AHK `MouseGetPos`).
/// 2. Hovering over our own Studio window keeps the current profile stable.
/// 3. Hovering over the Taskbar or Desktop wallpaper switches to the `Desktop` profile!
/// 4. When `switch_on_hover_all` is ON: cursor hover forcefully overrides ALL profiles.
/// 5. When `switch_on_hover_all` is OFF: checks per-profile `switch_on_hover` under cursor first,
///    and falls back to the focused foreground window whenever cursor leaves a hover-enabled app.
fn evaluate_window_state(last_hover_hwnd: &mut isize, hover_start: &mut Option<Instant>) {
    let Some(state) = MONITOR_STATE.get() else {
        return;
    };
    let snap = state.snapshot.read();

    let force_hover_all = snap.config.general.switch_on_hover_all;
    let need_switch_hover = snap.auto_switch_enabled
        && snap.locked_profile.is_empty()
        && (force_hover_all || snap.has_any_hover_profile);
    let need_focus_hover = snap.focus_mode != FocusOnHoverMode::Off;

    let mut pt = POINT::default();
    let hovered = if (need_switch_hover || need_focus_hover) && unsafe { GetCursorPos(&mut pt) }.is_ok()
    let hovered = if (need_switch_hover || need_focus_hover)
        && unsafe { GetCursorPos(&mut pt) }.is_ok()
    {
        find_real_window_at(pt)
        find_window_under_cursor(pt)
    } else {
        None
    };

    // ── 1. Profile Auto-Switching (Unified Hover + Focused Fallback) ──
    if snap.auto_switch_enabled && snap.locked_profile.is_empty() {
        let mut matched: Option<(String, String)> = None;
        let mut skip_switch = false;
        let mut hovering_own_studio = false;

        if need_switch_hover {
            if let Some((_, ref hover_proc, ref hover_class)) = hovered {
                if is_ignored_shell_window(hover_proc, hover_class) {
                    // Hovering over Studio itself, Taskbar, or Start Menu -> keep current profile stable!
                    skip_switch = true;
                if is_own_studio_process(hover_proc) {
                    // Keep active profile stable while interacting with Studio UI
                    hovering_own_studio = true;
                } else if is_taskbar_or_desktop(hover_proc, hover_class) {
                    // Hovering Taskbar or Desktop wallpaper -> switch to Desktop profile!
                    let def_name = snap.config.default_profile_name();
                    let allow_desktop_hover = force_hover_all
                        || snap
                            .config
                            .profile_metadata
                            .get(def_name)
                            .map(|m| m.switch_on_hover)
                            .unwrap_or(false);
                    if allow_desktop_hover {
                        matched = Some((
                            def_name.to_string(),
                            format!("{hover_class} (taskbar/desktop hover)"),
                        ));
                    }
                } else if force_hover_all {
                    // Force Override ALL Profiles: cursor position is 100% authoritative!
                    let prof = snap
                        .config
                        .find_profile_for_process(hover_proc, false)
                        .unwrap_or_else(|| snap.config.default_profile_name().to_string());
                    matched = Some((prof, format!("{hover_proc} (global hover)")));
                } else {
                    // Per-profile hover mode
                    if let Some(p) = snap.config.find_profile_for_process(hover_proc, true) {
                        matched = Some((p, format!("{hover_proc} (hover)")));
                    } else {
                        let def_name = snap.config.default_profile_name();
                        let def_hover = snap
                            .config
                            .profile_metadata
                            .get(def_name)
                            .map(|m| m.switch_on_hover)
                            .unwrap_or(false);
                        if def_hover
                            && snap.config.find_profile_for_process(hover_proc, false).is_none()
                        {
                            matched = Some((
                                def_name.to_string(),
                                format!("{hover_proc} (default hover)"),
                            ));
                        }
                    }
                }
            } else if force_hover_all {
                // Cursor over empty desktop/unmatched area -> Desktop
                matched = Some((
                    snap.config.default_profile_name().to_string(),
                    "Desktop (global hover)".to_string(),
                ));
            }
        }

        // If NOT in force-hover-all mode and cursor isn't over a hover-enabled profile,
        // evaluate the focused foreground window (so moving OFF a hovered window switches back cleanly!).
        if !skip_switch && matched.is_none() && !force_hover_all {
        // If NOT in force-hover-all mode and cursor isn't over a hover-enabled profile (or Studio),
        // fall back to the focused foreground window (identical to AHK CheckActiveWindow).
        if !hovering_own_studio && matched.is_none() && !force_hover_all {
            let fg = unsafe { GetForegroundWindow() };
            if !fg.0.is_null() {
                if let Some((mut fg_proc, fg_class)) = query_window_info(fg) {
                    if fg_proc.eq_ignore_ascii_case("ApplicationFrameHost.exe") {
                        let mut pid = 0u32;
                        unsafe {
                            GetWindowThreadProcessId(fg, Some(&mut pid));
                        }
                        if let Some(real) = resolve_uwp_child_proc(fg, pid) {
                            fg_proc = real;
                        }
                    }
                    if !is_ignored_shell_window(&fg_proc, &fg_class) {
                    if !is_ignored_focus_window(&fg_proc, &fg_class) {
                        let prof = snap
                            .config
                            .find_profile_for_process(&fg_proc, false)
                            .unwrap_or_else(|| snap.config.default_profile_name().to_string());
                        matched = Some((prof, format!("{fg_proc} (focus)")));
                    }
                }
            }
        }

        if let Some((prof, reason)) = matched {
            if prof != snap.current_profile {
                let _ = state
                    .tx
                    .send(EngineEvent::AutoSwitchRequest { profile: prof, reason });
            }
        }
    }

    // ── 2. Focus-Follows-Mouse Hover Dwell Activation ──
    if !need_focus_hover {
        *last_hover_hwnd = 0;
        *hover_start = None;
        return;
    }

    let Some((root, proc_name, win_class)) = hovered else {
        *last_hover_hwnd = 0;
        *hover_start = None;
        return;
    };
    if is_ignored_shell_window(&proc_name, &win_class) {
    if is_ignored_focus_window(&proc_name, &win_class) {
        *last_hover_hwnd = 0;
        *hover_start = None;
        return;
    }

    // Never steal focus while a mouse button is physically held down
    let any_mouse_down = [0x01, 0x02, 0x04, 0x05, 0x06]
        .iter()
        .any(|vk| unsafe { (GetAsyncKeyState(*vk) as u16 & 0x8000) != 0 });
    if any_mouse_down {
        *last_hover_hwnd = 0;
        *hover_start = None;
        return;
    }

    let fg = unsafe { GetForegroundWindow() };
    if root.0 == fg.0 {
        *last_hover_hwnd = root.0 as isize;
        *hover_start = None;
        return;
    }

    if snap.focus_mode == FocusOnHoverMode::Profile {
        let target_allows = snap
            .config
            .find_profile_for_process(&proc_name, false)
            .and_then(|p| snap.config.profile_metadata.get(&p))
            .map(|m| m.focus_on_hover)
            .unwrap_or(false);
        let curr_allows = snap
            .config
            .profile_metadata
            .get(&snap.current_profile)
            .map(|m| m.focus_on_hover)
            .unwrap_or(false);
        if !target_allows && !curr_allows {
            *last_hover_hwnd = 0;
            *hover_start = None;
            return;
        }
    }

    let raw_id = root.0 as isize;
    if *last_hover_hwnd != raw_id {
        *last_hover_hwnd = raw_id;
        *hover_start = Some(Instant::now());
        return;
    }

    if let Some(started) = *hover_start {
        if started.elapsed() >= Duration::from_millis(snap.focus_delay_ms) {
            *hover_start = None;
            unsafe {
                if IsWindow(root).as_bool() {
                    let _ = SetForegroundWindow(root);
                }
            }
        }
    }
}

pub fn list_running_windows() -> Vec<(String, String, PathBuf)> {
    use std::collections::HashSet;
    use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindowTextW};

    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        if !IsWindowVisible(hwnd).as_bool() || is_window_cloaked(hwnd) {
            return BOOL(1);
        }
        let mut title_buf = [0u16; 256];
        let tlen = GetWindowTextW(hwnd, &mut title_buf);
        if tlen <= 0 {
            return BOOL(1);
        }
        let title = String::from_utf16_lossy(&title_buf[..tlen as usize])
            .trim()
            .to_string();
        if title.is_empty() || title == "Program Manager" {
            return BOOL(1);
        }
        let Some((mut exe_name, win_class)) = query_window_info(hwnd) else {
            return BOOL(1);
        };
        if exe_name.eq_ignore_ascii_case("ApplicationFrameHost.exe") {
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if let Some(real) = resolve_uwp_child_proc(hwnd, pid) {
                exe_name = real;
            }
        }
        if is_ignored_shell_window(&exe_name, &win_class) || is_overlay_process(&exe_name) {
        if is_ignored_focus_window(&exe_name, &win_class) {
            return BOOL(1);
        }
        let exe_path = query_process_exe_path(hwnd).unwrap_or_else(|| PathBuf::from(&exe_name));
        let out = &mut *(lparam.0 as *mut Vec<(String, String, PathBuf)>);
        out.push((exe_name, title, exe_path));
        BOOL(1)
    }

    let mut raw: Vec<(String, String, PathBuf)> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(enum_proc), LPARAM(&mut raw as *mut _ as isize));
    }
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for (exe, title, path) in raw {
        let key = exe.to_ascii_lowercase();
        if seen.insert(key) {
            out.push((exe, title, path));
        }
    }
    out.sort_by(|a, b| a.0.to_ascii_lowercase().cmp(&b.0.to_ascii_lowercase()));
    out
}

pub fn get_focused_process_info() -> Option<(String, PathBuf)> {
    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd.0.is_null() {
        return None;
    }
    let path = query_process_exe_path(hwnd)?;
    let proc_name = path.file_name()?.to_string_lossy().into_owned();
    Some((proc_name, path))
}

fn query_window_info(hwnd: HWND) -> Option<(String, String)> {
    let path = query_process_exe_path(hwnd)?;
    let proc_name = path.file_name()?.to_string_lossy().into_owned();
    let mut class_buf = [0u16; 128];
    let len = unsafe { GetClassNameW(hwnd, &mut class_buf) };
    let win_class = if len > 0 {
        String::from_utf16_lossy(&class_buf[..len as usize])
    } else {
        String::new()
    };
    Some((proc_name, win_class))
}

fn query_process_exe_path(hwnd: HWND) -> Option<PathBuf> {
    let mut pid: u32 = 0;
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
    }
    if pid == 0 {
        return None;
    }
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()? };
    let mut buf = [0u16; 1024];
    let mut size = buf.len() as u32;
    let ok = unsafe {
        QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_FORMAT(0),
            PWSTR(buf.as_mut_ptr()),
            &mut size,
        )
        .is_ok()
    };
    unsafe {
        let _ = CloseHandle(handle);
    }
    if !ok || size == 0 {
        return None;
    }
    Some(PathBuf::from(String::from_utf16_lossy(&buf[..size as usize])))
}

fn is_ignored_shell_window(proc_name: &str, win_class: &str) -> bool {
fn is_ignored_focus_window(proc_name: &str, win_class: &str) -> bool {
    if is_own_studio_process(proc_name) {
        return true;
    }
    let p_lc = proc_name.to_ascii_lowercase();
    if matches!(
        p_lc.as_str(),
        "mmmc-engine.exe"
            | "mmmc-studio.exe"
            | "autohotkey64.exe"
            | "msedgewebview2.exe"
            | "searchhost.exe"
        "searchhost.exe"
            | "startmenuexperiencehost.exe"
            | "shellexperiencehost.exe"
            | "multitaskingview.exe"
            | "dwm.exe"
            | "nvidia overlay.exe"
            | "nvidia share.exe"
    ) {
        return true;
    }
    if matches!(
        win_class,
        "Shell_TrayWnd"
            | "Shell_SecondaryTrayWnd"
            | "Windows.UI.Core.CoreWindow"
            | "XamlExplorerHostIslandWindow"
            | "#32768"
            | "DV2ControlHost"
    ) {
        return true;
    }
    if p_lc == "explorer.exe"
        && !matches!(win_class, "Progman" | "WorkerW" | "CabinetWClass")
    {
        return true;
    }
    false
}
