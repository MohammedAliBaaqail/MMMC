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
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, POINT, WPARAM};
use windows::Win32::System::Threading::{
    GetCurrentThreadId, OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_FORMAT,
    PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetAncestor, GetClassNameW, GetCursorPos, GetForegroundWindow, GetMessageW,
    GetWindowThreadProcessId, IsWindow, KillTimer, PostThreadMessageW, SetForegroundWindow,
    SetTimer, TranslateMessage, WindowFromPoint, EVENT_SYSTEM_FOREGROUND, GA_ROOT, MSG,
    WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WM_QUIT, WM_TIMER,
};

const HOVER_TIMER_ID: usize = 1;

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
                tid_bg.store(GetCurrentThreadId(), Ordering::Release);

                // Event-driven foreground window tracking (zero idle CPU)
                let hook: HWINEVENTHOOK = SetWinEventHook(
                    EVENT_SYSTEM_FOREGROUND,
                    EVENT_SYSTEM_FOREGROUND,
                    None,
                    Some(win_event_proc),
                    0,
                    0,
                    WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
                );

                // Check initial foreground window once
                let fg = GetForegroundWindow();
                if !fg.0.is_null() {
                    evaluate_foreground(fg);
                }

                // Lightweight hover timer for SwitchOnHover & FocusFollowsMouse
                let _ = SetTimer(None, HOVER_TIMER_ID, 100, None);

                let mut last_hover_hwnd: isize = 0;
                let mut hover_start: Option<Instant> = None;

                let mut msg = MSG::default();
                while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                    if msg.message == WM_TIMER && msg.wParam.0 == HOVER_TIMER_ID {
                        evaluate_hover(&mut last_hover_hwnd, &mut hover_start);
                        continue;
                    }
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }

                let _ = KillTimer(None, HOVER_TIMER_ID);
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
        evaluate_foreground(hwnd);
    }
}

fn evaluate_foreground(hwnd: HWND) {
    let Some(state) = MONITOR_STATE.get() else {
        return;
    };
    let Some(snap) = state.snapshot.try_read() else {
        return;
    };
    if !snap.auto_switch_enabled || !snap.locked_profile.is_empty() {
        return;
    }

    let Some((proc_name, win_class)) = query_window_info(hwnd) else {
        return;
    };
    if is_ignored_shell_window(&proc_name, &win_class) {
        return;
    }

    let matched = snap
        .config
        .find_profile_for_process(&proc_name, false)
        .unwrap_or_else(|| snap.config.default_profile_name().to_string());

    if matched != snap.current_profile {
        let _ = state.tx.send(EngineEvent::AutoSwitchRequest {
            profile: matched,
            reason: format!("{proc_name} (focus)"),
        });
    }
}

fn evaluate_hover(last_hover_hwnd: &mut isize, hover_start: &mut Option<Instant>) {
    let Some(state) = MONITOR_STATE.get() else {
        return;
    };
    let Some(snap) = state.snapshot.try_read() else {
        return;
    };

    let need_switch_hover = snap.auto_switch_enabled
        && snap.locked_profile.is_empty()
        && snap.has_any_hover_profile;
    let need_focus_hover = snap.focus_mode != FocusOnHoverMode::Off;

    if !need_switch_hover && !need_focus_hover {
        *last_hover_hwnd = 0;
        *hover_start = None;
        return;
    }

    let mut pt = POINT::default();
    if unsafe { GetCursorPos(&mut pt) }.is_err() {
        return;
    }
    let hwnd = unsafe { WindowFromPoint(pt) };
    if hwnd.0.is_null() {
        *last_hover_hwnd = 0;
        *hover_start = None;
        return;
    }
    let root = unsafe {
        let r = GetAncestor(hwnd, GA_ROOT);
        if r.0.is_null() {
            hwnd
        } else {
            r
        }
    };

    let Some((proc_name, win_class)) = query_window_info(root) else {
        return;
    };
    if is_ignored_shell_window(&proc_name, &win_class) {
        *last_hover_hwnd = 0;
        *hover_start = None;
        return;
    }

    // 1. SwitchOnHover profile switching
    if need_switch_hover {
        let hover_prof = snap.config.find_profile_for_process(&proc_name, true);
        let matched = if let Some(p) = hover_prof {
            Some((p, format!("{proc_name} (hover)")))
        } else {
            let def_name = snap.config.default_profile_name();
            let def_hover = snap
                .config
                .profile_metadata
                .get(def_name)
                .map(|m| m.switch_on_hover)
                .unwrap_or(false);
            if def_hover && snap.config.find_profile_for_process(&proc_name, false).is_none() {
                Some((def_name.to_string(), format!("{proc_name} (default hover)")))
            } else {
                None
            }
        };

        if let Some((prof, reason)) = matched {
            if prof != snap.current_profile {
                let _ = state
                    .tx
                    .send(EngineEvent::AutoSwitchRequest { profile: prof, reason });
            }
        }
    }

    // 2. FocusFollowsMouse hover dwell activation
    if !need_focus_hover {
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
    let p_lc = proc_name.to_ascii_lowercase();
    if matches!(
        p_lc.as_str(),
        "mmmc-engine.exe"
            | "mmmc-studio.exe"
            | "autohotkey64.exe"
            | "msedgewebview2.exe"
            | "searchhost.exe"
            | "startmenuexperiencehost.exe"
            | "shellexperiencehost.exe"
            | "multitaskingview.exe"
            | "dwm.exe"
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
