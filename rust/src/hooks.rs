use crate::config::ShortcutId;
use crate::engine::quick_remap::QuickRemapMode;
use crate::engine::snaptap::SnapKey;
use crate::engine::{EngineEvent, HookSnapshot, StudioRecordedKey};
use crate::injector::ENGINE_EXTRA_INFO_MAGIC;
use crate::keys::{ParsedShortcut, WheelDir};
use crossbeam_channel::Sender;
use parking_lot::{Mutex, RwLock};
use std::collections::VecDeque;
use std::io::Write;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::Instant;
use windows::Win32::Foundation::{GetLastError, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{
    GetCurrentProcessId, GetCurrentThread, GetCurrentThreadId, SetThreadPriority,
    THREAD_PRIORITY_HIGHEST,
};
use windows::Win32::UI::Input::{
    GetRawInputData, GetRegisteredRawInputDevices, RegisterRawInputDevices, HRAWINPUT, RAWINPUT,
    RAWINPUTDEVICE, RAWINPUTDEVICE_FLAGS, RAWINPUTHEADER, RIDEV_NOHOTKEYS, RIDEV_REMOVE,
    RID_INPUT, RIM_TYPEKEYBOARD,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetActiveWindow, GetAsyncKeyState};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, CallWindowProcW, DispatchMessageW, GetForegroundWindow, GetMessageW,
    GetWindowThreadProcessId, PeekMessageW, PostThreadMessageW, SetWindowLongPtrW,
    SetWindowsHookExW, TranslateMessage, UnhookWindowsHookEx, GWLP_WNDPROC, HHOOK,
    KBDLLHOOKSTRUCT, MSG, MSLLHOOKSTRUCT, PM_NOREMOVE, RI_KEY_BREAK, SC_KEYMENU, WH_KEYBOARD_LL,
    WH_MOUSE_LL, WM_APP, WM_CHAR, WM_INPUT, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEHWHEEL, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_QUIT,
    WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SYSCHAR, WM_SYSCOMMAND, WM_SYSKEYDOWN, WM_SYSKEYUP,
    WM_XBUTTONDOWN, WM_XBUTTONUP, WNDPROC,
};

const WM_REINSTALL_HOOKS: u32 = WM_APP + 1;
const WM_REINSTALL_KB_HOOK: u32 = WM_APP + 2;

struct HookState {
    snapshot: Arc<RwLock<HookSnapshot>>,
    tx: Sender<EngineEvent>,
}

static HOOK_STATE: OnceLock<HookState> = OnceLock::new();
static HOOK_THREAD_ID: AtomicU32 = AtomicU32::new(0);
static STUDIO_RECORDING: AtomicBool = AtomicBool::new(false);
static QUICK_REMAP_WAIT_KEY: AtomicBool = AtomicBool::new(false);
static SWALLOWED_VK: [AtomicBool; 256] = [const { AtomicBool::new(false) }; 256];
static KB_HOOK_INSTALLED: AtomicBool = AtomicBool::new(false);
static KB_HOOK_LAST_ERR: AtomicU32 = AtomicU32::new(0);
static KB_HOOK_EVENTS_SEEN: AtomicU64 = AtomicU64::new(0);
static STUDIO_RECORDED_QUEUE: OnceLock<Mutex<VecDeque<StudioRecordedKey>>> = OnceLock::new();
static STUDIO_HWND: AtomicIsize = AtomicIsize::new(0);
static STUDIO_ORIG_WNDPROC: AtomicIsize = AtomicIsize::new(0);
static STUDIO_RAW_ACTIVE: AtomicBool = AtomicBool::new(false);
static STUDIO_SAVED_KB_RID: OnceLock<Mutex<Option<(u32, isize)>>> = OnceLock::new();
static STUDIO_RAW_DOWN: [AtomicBool; 256] = [const { AtomicBool::new(false) }; 256];
static STUDIO_EGUI_CTX: OnceLock<RwLock<Option<egui::Context>>> = OnceLock::new();

fn saved_kb_rid() -> &'static Mutex<Option<(u32, isize)>> {
    STUDIO_SAVED_KB_RID.get_or_init(|| Mutex::new(None))
}

fn egui_ctx_slot() -> &'static RwLock<Option<egui::Context>> {
    STUDIO_EGUI_CTX.get_or_init(|| RwLock::new(None))
}

/// Called from the Studio UI thread so our subclassed `WndProc` and Raw Input (`RIDEV_NOHOTKEYS`)
/// can capture & suppress Windows keys (`Win`, `Win+*`, `Alt+F4`, etc.) even when `WH_KEYBOARD_LL`
/// does not fire for the focused Studio window.
pub fn attach_studio_window_for_recording(ctx: &egui::Context) {
    {
        let mut slot = egui_ctx_slot().write();
        if slot.is_none() {
            *slot = Some(ctx.clone());
        }
    }
    if STUDIO_ORIG_WNDPROC.load(Ordering::Acquire) != 0 {
        return;
    }
    unsafe {
        let my_pid = GetCurrentProcessId();
        let candidates = [GetActiveWindow(), GetForegroundWindow()];
        for hwnd in candidates {
            if hwnd.0.is_null() {
                continue;
            }
            let mut win_pid: u32 = 0;
            GetWindowThreadProcessId(hwnd, Some(&mut win_pid));
            if win_pid == my_pid {
                let prev = SetWindowLongPtrW(
                    hwnd,
                    GWLP_WNDPROC,
                    studio_recording_wnd_proc as usize as isize,
                );
                if prev != 0 {
                    STUDIO_HWND.store(hwnd.0 as isize, Ordering::Release);
                    STUDIO_ORIG_WNDPROC.store(prev, Ordering::Release);
                    diag_log(&format!(
                        "attach_studio_window_for_recording: subclassed hwnd={:?}",
                        hwnd.0
                    ));
                }
                break;
            }
        }
    }
}

/// Enable or disable `RIDEV_NOHOTKEYS` Raw Input keyboard capture on the Studio window.
/// Must be called from the Studio UI thread when recording toggles on/off.
pub fn sync_studio_raw_input(recording: bool) {
    let hwnd_raw = STUDIO_HWND.load(Ordering::Acquire);
    if hwnd_raw == 0 {
        return;
    }
    let was_active = STUDIO_RAW_ACTIVE.load(Ordering::Acquire);
    if recording == was_active {
        return;
    }
    let hwnd = HWND(hwnd_raw as *mut core::ffi::c_void);
    unsafe {
        if recording {
            // Save any existing keyboard Raw Input registration (e.g. winit's) so we can restore it.
            let mut count: u32 = 0;
            let sz = core::mem::size_of::<RAWINPUTDEVICE>() as u32;
            let _ = GetRegisteredRawInputDevices(None, &mut count, sz);
            if count > 0 {
                let mut list = vec![RAWINPUTDEVICE::default(); count as usize];
                if GetRegisteredRawInputDevices(Some(list.as_mut_ptr()), &mut count, sz)
                    != u32::MAX
                {
                    let existing = list
                        .into_iter()
                        .take(count as usize)
                        .find(|d| d.usUsagePage == 0x01 && d.usUsage == 0x06)
                        .map(|d| (d.dwFlags.0, d.hwndTarget.0 as isize));
                    *saved_kb_rid().lock() = existing;
                }
            }
            for slot in &STUDIO_RAW_DOWN {
                slot.store(false, Ordering::Release);
            }
            let rid = RAWINPUTDEVICE {
                usUsagePage: 0x01,
                usUsage: 0x06,
                dwFlags: RIDEV_NOHOTKEYS,
                hwndTarget: hwnd,
            };
            match RegisterRawInputDevices(&[rid], sz) {
                Ok(()) => {
                    STUDIO_RAW_ACTIVE.store(true, Ordering::Release);
                    diag_log("sync_studio_raw_input: RIDEV_NOHOTKEYS enabled OK");
                }
                Err(e) => {
                    diag_log(&format!("sync_studio_raw_input: enable FAILED: {e:?}"));
                }
            }
        } else {
            let sz = core::mem::size_of::<RAWINPUTDEVICE>() as u32;
            let saved = saved_kb_rid().lock().take();
            let restore = saved
                .map(|(flags, target)| RAWINPUTDEVICE {
                    usUsagePage: 0x01,
                    usUsage: 0x06,
                    dwFlags: RAWINPUTDEVICE_FLAGS(flags),
                    hwndTarget: HWND(target as *mut core::ffi::c_void),
                })
                .unwrap_or(RAWINPUTDEVICE {
                    usUsagePage: 0x01,
                    usUsage: 0x06,
                    dwFlags: RIDEV_REMOVE,
                    hwndTarget: HWND::default(),
                });
            let _ = RegisterRawInputDevices(&[restore], sz);
            STUDIO_RAW_ACTIVE.store(false, Ordering::Release);
            for slot in &STUDIO_RAW_DOWN {
                slot.store(false, Ordering::Release);
            }
            diag_log("sync_studio_raw_input: RIDEV_NOHOTKEYS disabled");
        }
    }
}

unsafe extern "system" fn studio_recording_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if STUDIO_RECORDING.load(Ordering::Acquire) {
        match msg {
            WM_INPUT => {
                let mut raw = RAWINPUT::default();
                let mut size = core::mem::size_of::<RAWINPUT>() as u32;
                let hdr_size = core::mem::size_of::<RAWINPUTHEADER>() as u32;
                let got = GetRawInputData(
                    HRAWINPUT(lparam.0 as *mut core::ffi::c_void),
                    RID_INPUT,
                    Some(&mut raw as *mut RAWINPUT as *mut core::ffi::c_void),
                    &mut size,
                    hdr_size,
                );
                if got != u32::MAX && raw.header.dwType == RIM_TYPEKEYBOARD.0 {
                    let kb = raw.data.keyboard;
                    let vk = kb.VKey;
                    if vk != 0 && vk != 0xFF {
                        let is_up = (kb.Flags & RI_KEY_BREAK as u16) != 0;
                        let is_down = !is_up;
                        let idx = (vk as usize).min(255);
                        let should_emit = if is_down {
                            !STUDIO_RAW_DOWN[idx].swap(true, Ordering::AcqRel)
                        } else {
                            STUDIO_RAW_DOWN[idx].store(false, Ordering::Release);
                            true
                        };
                        if should_emit {
                            recorded_queue().lock().push_back(StudioRecordedKey {
                                vk,
                                is_down,
                                at: Instant::now(),
                            });
                            if let Some(ref ctx) = *egui_ctx_slot().read() {
                                ctx.request_repaint();
                            }
                        }
                    }
                    return LRESULT(0);
                }
            }
            WM_KEYDOWN | WM_KEYUP | WM_SYSKEYDOWN | WM_SYSKEYUP | WM_CHAR | WM_SYSCHAR => {
                return LRESULT(0);
            }
            WM_SYSCOMMAND => {
                if (wparam.0 & 0xFFF0) == SC_KEYMENU as usize {
                    return LRESULT(0);
                }
            }
            _ => {}
        }
    }

    let orig = STUDIO_ORIG_WNDPROC.load(Ordering::Acquire);
    if orig != 0 {
        let proc_fn: WNDPROC = core::mem::transmute(orig);
        CallWindowProcW(proc_fn, hwnd, msg, wparam, lparam)
    } else {
        LRESULT(0)
    }
}

fn recorded_queue() -> &'static Mutex<VecDeque<StudioRecordedKey>> {
    STUDIO_RECORDED_QUEUE.get_or_init(|| Mutex::new(VecDeque::with_capacity(64)))
}

pub fn drain_studio_recorded_keys() -> Vec<StudioRecordedKey> {
    let mut q = recorded_queue().lock();
    q.drain(..).collect()
}

pub fn diag_log(msg: &str) {
    let path = std::env::temp_dir().join("mmmc_rec_diag.log");
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = writeln!(f, "{msg}");
    }
}

pub fn diag_log_reset() {
    let path = std::env::temp_dir().join("mmmc_rec_diag.log");
    let _ = std::fs::write(path, "=== mmmc-studio rec_diag start ===\n");
}

pub fn is_studio_recording() -> bool {
    STUDIO_RECORDING.load(Ordering::Acquire)
}

pub fn is_kb_hook_installed() -> bool {
    KB_HOOK_INSTALLED.load(Ordering::Acquire)
}

pub fn kb_hook_diag() -> (bool, u32, u64) {
    (
        KB_HOOK_INSTALLED.load(Ordering::Acquire),
        KB_HOOK_LAST_ERR.load(Ordering::Acquire),
        KB_HOOK_EVENTS_SEEN.load(Ordering::Acquire),
    )
}

/// Toggle Studio key/macro recording suppression immediately on the hook thread,
/// eliminating lock-contention and engine-roundtrip windows where keys like `Win`
/// or `Alt+Tab` could leak to Windows. When turning ON, also refreshes `WH_KEYBOARD_LL`
/// so it is guaranteed active and at the head of the Windows hook chain.
pub fn set_studio_recording_immediate(recording: bool) {
    let prev = STUDIO_RECORDING.swap(recording, Ordering::AcqRel);
    if prev != recording {
        diag_log(&format!(
            "set_studio_recording_immediate: {prev} -> {recording} (kb_installed={}, err={}, seen={})",
            KB_HOOK_INSTALLED.load(Ordering::Acquire),
            KB_HOOK_LAST_ERR.load(Ordering::Acquire),
            KB_HOOK_EVENTS_SEEN.load(Ordering::Acquire),
        ));
    }
    if recording && !prev {
        recorded_queue().lock().clear();
        reinstall_keyboard_hook();
    }
}

pub fn set_quick_remap_wait_key(waiting: bool) {
    let prev = QUICK_REMAP_WAIT_KEY.swap(waiting, Ordering::AcqRel);
    if waiting && !prev {
        reinstall_keyboard_hook();
    }
}

/// Ask the hook thread to unhook and cleanly reinstall `WH_KEYBOARD_LL` at the head of the
/// global hook chain (recovers immediately if Windows silently evicted it on LowLevelHooksTimeout).
pub fn reinstall_keyboard_hook() {
    let tid = HOOK_THREAD_ID.load(Ordering::Acquire);
    if tid != 0 {
        unsafe {
            let _ = PostThreadMessageW(tid, WM_REINSTALL_KB_HOOK, WPARAM(0), LPARAM(0));
        }
    }
}

/// Ask the hook thread to cleanly reinstall both keyboard and mouse low-level hooks
/// (e.g. after sleep/hibernate wake).
pub fn reinstall_hooks() {
    let tid = HOOK_THREAD_ID.load(Ordering::Acquire);
    if tid != 0 {
        unsafe {
            let _ = PostThreadMessageW(tid, WM_REINSTALL_HOOKS, WPARAM(0), LPARAM(0));
        }
    }
}

unsafe fn install_kb_hook(hmod: HINSTANCE) -> HHOOK {
    let h = SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_hook_proc), hmod, 0)
        .or_else(|_| SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_hook_proc), None, 0));
    match h {
        Ok(hook) if !hook.is_invalid() => {
            KB_HOOK_INSTALLED.store(true, Ordering::Release);
            KB_HOOK_LAST_ERR.store(0, Ordering::Release);
            diag_log("install_kb_hook: OK");
            hook
        }
        _ => {
            let err = GetLastError().0;
            KB_HOOK_INSTALLED.store(false, Ordering::Release);
            KB_HOOK_LAST_ERR.store(err, Ordering::Release);
            diag_log(&format!("install_kb_hook: FAILED err={err}"));
            log::error!("Failed to install WH_KEYBOARD_LL hook (err={err})");
            HHOOK::default()
        }
    }
}

unsafe fn install_mouse_hook(hmod: HINSTANCE) -> HHOOK {
    let h = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook_proc), hmod, 0)
        .or_else(|_| SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook_proc), None, 0));
    match h {
        Ok(hook) if !hook.is_invalid() => hook,
        _ => {
            let err = GetLastError().0;
            log::error!("Failed to install WH_MOUSE_LL hook (err={err})");
            HHOOK::default()
        }
    }
}

pub struct HookController {
    thread_id: Arc<AtomicU32>,
    join: Option<JoinHandle<()>>,
}

impl HookController {
    pub fn start(snapshot: Arc<RwLock<HookSnapshot>>, tx: Sender<EngineEvent>) -> Self {
        let _ = HOOK_STATE.set(HookState { snapshot, tx });

        let thread_id = Arc::new(AtomicU32::new(0));
        let tid_bg = thread_id.clone();

        let join = thread::Builder::new()
            .name("mmmc-hooks".to_string())
            .spawn(move || unsafe {
                let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
                // Force creation of the thread message queue before publishing thread_id
                let mut init_msg = MSG::default();
                let _ = PeekMessageW(&mut init_msg, None, 0, 0, PM_NOREMOVE);

                let tid = GetCurrentThreadId();
                tid_bg.store(tid, Ordering::Release);
                HOOK_THREAD_ID.store(tid, Ordering::Release);

                let hmod: HINSTANCE =
                    GetModuleHandleW(None).ok().map(Into::into).unwrap_or_default();
                let mut kb_hook: HHOOK = install_kb_hook(hmod);
                let mut mouse_hook: HHOOK = install_mouse_hook(hmod);

                let mut msg = MSG::default();
                while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                    if msg.message == WM_REINSTALL_KB_HOOK {
                        if !kb_hook.is_invalid() {
                            let _ = UnhookWindowsHookEx(kb_hook);
                        }
                        kb_hook = install_kb_hook(hmod);
                        continue;
                    }
                    if msg.message == WM_REINSTALL_HOOKS {
                        if !kb_hook.is_invalid() {
                            let _ = UnhookWindowsHookEx(kb_hook);
                        }
                        if !mouse_hook.is_invalid() {
                            let _ = UnhookWindowsHookEx(mouse_hook);
                        }
                        kb_hook = install_kb_hook(hmod);
                        mouse_hook = install_mouse_hook(hmod);
                        continue;
                    }
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }

                HOOK_THREAD_ID.store(0, Ordering::Release);
                KB_HOOK_INSTALLED.store(false, Ordering::Release);
                if !kb_hook.is_invalid() {
                    let _ = UnhookWindowsHookEx(kb_hook);
                }
                if !mouse_hook.is_invalid() {
                    let _ = UnhookWindowsHookEx(mouse_hook);
                }
            })
            .expect("failed to spawn hook thread");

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

fn modifier_down(vk: i32) -> bool {
    unsafe { (GetAsyncKeyState(vk) as u16 & 0x8000) != 0 }
}

fn current_modifiers() -> (bool, bool, bool, bool) {
    let ctrl = modifier_down(0xA2) || modifier_down(0xA3) || modifier_down(0x11);
    let alt = modifier_down(0xA4) || modifier_down(0xA5) || modifier_down(0x12);
    let shift = modifier_down(0xA0) || modifier_down(0xA1) || modifier_down(0x10);
    let win = modifier_down(0x5B) || modifier_down(0x5C);
    (ctrl, alt, shift, win)
}

unsafe extern "system" fn keyboard_hook_proc(
    ncode: i32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if ncode < 0 {
        return CallNextHookEx(None, ncode, wparam, lparam);
    }

    let kb = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
    if kb.dwExtraInfo == ENGINE_EXTRA_INFO_MAGIC {
        return CallNextHookEx(None, ncode, wparam, lparam);
    }

    let Some(state) = HOOK_STATE.get() else {
        return CallNextHookEx(None, ncode, wparam, lparam);
    };

    let msg = wparam.0 as u32;
    let is_down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
    let is_up = msg == WM_KEYUP || msg == WM_SYSKEYUP;
    if !is_down && !is_up {
        return CallNextHookEx(None, ncode, wparam, lparam);
    }

    KB_HOOK_EVENTS_SEEN.fetch_add(1, Ordering::Relaxed);
    let vk = kb.vkCode as u16;
    let vk_idx = (vk as usize).min(255);

    // 1. Studio Action Editor live recording — lock-free check BEFORE `try_read()` so Windows
    //    system keys (`Win`, `Win+*`, `Alt+Tab`, `Alt+F4`, etc.) can NEVER leak to the shell.
    if STUDIO_RECORDING.load(Ordering::Acquire) {
        if is_down {
            SWALLOWED_VK[vk_idx].store(true, Ordering::Release);
        } else {
            SWALLOWED_VK[vk_idx].store(false, Ordering::Release);
        }
        recorded_queue().lock().push_back(StudioRecordedKey {
            vk,
            is_down,
            at: Instant::now(),
        });
        let _ = state.tx.send(EngineEvent::StudioKeyCaptured { vk, is_down });
        return LRESULT(1);
    }

    // 2. Quick Remap WaitKey — lock-free check BEFORE `try_read()` so `Win` / `Alt+Tab` never leak.
    if QUICK_REMAP_WAIT_KEY.load(Ordering::Acquire) {
        if is_down {
            SWALLOWED_VK[vk_idx].store(true, Ordering::Release);
        } else {
            SWALLOWED_VK[vk_idx].store(false, Ordering::Release);
        }
        let _ = state.tx.send(EngineEvent::QuickRemapKey { vk, is_down });
        return LRESULT(1);
    }

    // Swallow trailing key-up for any key whose key-down was captured during recording
    // (prevents a stray `LWin`/`RWin`/`Alt` release from opening the Start menu).
    if is_up && SWALLOWED_VK[vk_idx].swap(false, Ordering::AcqRel) {
        return LRESULT(1);
    }

    let Some(snap) = state.snapshot.try_read() else {
        return CallNextHookEx(None, ncode, wparam, lparam);
    };

    // Fallback in case engine snapshot marked recording before immediate flag flipped.
    if snap.is_studio_recording {
        if is_down {
            SWALLOWED_VK[vk_idx].store(true, Ordering::Release);
        }
        let _ = state.tx.send(EngineEvent::StudioKeyCaptured { vk, is_down });
        return LRESULT(1);
    }

    // 2. Quick Remap Step 3 captures & suppresses all keyboard keys
    let qr_mode = snap.quick_remap_mode();
    if qr_mode == QuickRemapMode::WaitKey {
        if is_down {
            SWALLOWED_VK[vk_idx].store(true, Ordering::Release);
        }
        let _ = state.tx.send(EngineEvent::QuickRemapKey { vk, is_down });
        return LRESULT(1);
    }
    if qr_mode == QuickRemapMode::WaitButton && vk == 0x1B && is_down {
        let _ = state.tx.send(EngineEvent::QuickRemapKey { vk, is_down: true });
        return LRESULT(1);
    }

    // 2. Global shortcuts (ToggleStudio & MasterKillswitch are suspend-exempt)
    if is_down && !matches!(vk, 0x10..=0x12 | 0x5B | 0x5C | 0xA0..=0xA5) {
        let (ctrl, alt, shift, win) = current_modifiers();
        let sc_ids: &[(ShortcutId, bool)] = &[
            (ShortcutId::MasterKillswitch, true),
            (ShortcutId::ToggleStudio, true),
            (ShortcutId::QuickRemap, false),
            (ShortcutId::CreateProfile, false),
        ];
        for &(id, suspend_exempt) in sc_ids {
            if snap.is_suspended && !suspend_exempt {
                continue;
            }
            if let Some(parsed) = ParsedShortcut::parse(snap.shortcuts.get(id)) {
                if parsed.matches(ctrl, alt, shift, win, vk) {
                    let _ = state.tx.send(EngineEvent::GlobalShortcut(id));
                    return LRESULT(1);
                }
            }
        }
    }

    if snap.is_suspended {
        return CallNextHookEx(None, ncode, wparam, lparam);
    }

    // 3. Hardware Virtual F-Keys (F13..=F24) -> VK 0x7C..=0x87
    if (0x7C..=0x87).contains(&vk) {
        let hw_key = format!("F{}", vk - 0x6F);
        if qr_mode == QuickRemapMode::WaitButton {
            if !snap.hidpp_host_mode {
                let _ = state.tx.send(EngineEvent::QuickRemapMouseButton {
                    btn: hw_key,
                    is_down,
                });
            }
            return LRESULT(1);
        }
        let _ = state.tx.send(EngineEvent::HardwareKey { hw_key, is_down });
        return LRESULT(1);
    }

    // 4. Snap Tap (A/D) observation — never consumes physical keystrokes
    if snap.snap_tap_active {
        if vk == 0x41 {
            let _ = state.tx.send(EngineEvent::SnapTapKey {
                key: SnapKey::A,
                is_down,
            });
        } else if vk == 0x44 {
            let _ = state.tx.send(EngineEvent::SnapTapKey {
                key: SnapKey::D,
                is_down,
            });
        }
    }

    CallNextHookEx(None, ncode, wparam, lparam)
}

unsafe extern "system" fn mouse_hook_proc(
    ncode: i32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let msg = wparam.0 as u32;

    // FAST PATH: Never touch any lock or channel on cursor movement!
    if ncode < 0 || msg == WM_MOUSEMOVE {
        return CallNextHookEx(None, ncode, wparam, lparam);
    }

    let ms = &*(lparam.0 as *const MSLLHOOKSTRUCT);
    if ms.dwExtraInfo == ENGINE_EXTRA_INFO_MAGIC {
        return CallNextHookEx(None, ncode, wparam, lparam);
    }

    let Some(state) = HOOK_STATE.get() else {
        return CallNextHookEx(None, ncode, wparam, lparam);
    };
    let Some(snap) = state.snapshot.try_read() else {
        return CallNextHookEx(None, ncode, wparam, lparam);
    };

    if snap.is_suspended {
        return CallNextHookEx(None, ncode, wparam, lparam);
    }

    let x_btn_hi = (ms.mouseData >> 16) as u16;
    let wheel_delta = (ms.mouseData >> 16) as u16 as i16;

    // 1. Quick Remap capture
    let qr_mode = snap.quick_remap_mode();
    if qr_mode != QuickRemapMode::Idle {
        let (btn, is_down) = match msg {
            WM_LBUTTONDOWN => (Some("LeftClick"), true),
            WM_LBUTTONUP => (Some("LeftClick"), false),
            WM_RBUTTONDOWN => (Some("RightClick"), true),
            WM_RBUTTONUP => (Some("RightClick"), false),
            WM_MBUTTONDOWN => (Some("MButton"), true),
            WM_MBUTTONUP => (Some("MButton"), false),
            WM_XBUTTONDOWN => (
                match x_btn_hi {
                    1 => Some("XButton1"),
                    2 => Some("XButton2"),
                    _ => None,
                },
                true,
            ),
            WM_XBUTTONUP => (
                match x_btn_hi {
                    1 => Some("XButton1"),
                    2 => Some("XButton2"),
                    _ => None,
                },
                false,
            ),
            WM_MOUSEWHEEL if qr_mode == QuickRemapMode::WaitButton => (
                if wheel_delta > 0 {
                    Some("WheelUp")
                } else {
                    Some("WheelDown")
                },
                true,
            ),
            _ => (None, false),
        };
        if let Some(btn_name) = btn {
            let is_wheel = matches!(btn_name, "WheelUp" | "WheelDown");
            if !snap.hidpp_host_mode || is_wheel {
                let _ = state.tx.send(EngineEvent::QuickRemapMouseButton {
                    btn: btn_name.to_string(),
                    is_down,
                });
            }
            return LRESULT(1);
        }
        return CallNextHookEx(None, ncode, wparam, lparam);
    }

    // 2. Native mouse buttons & wheel interception (plus non-blocking live indicator feed)
    match msg {
        WM_MBUTTONDOWN | WM_MBUTTONUP => {
            if snap.hidpp_host_mode {
                return LRESULT(1);
            }
            let is_down = msg == WM_MBUTTONDOWN;
            if snap.mapped_hw_keys.contains("mbutton") {
                let _ = state.tx.send(EngineEvent::HardwareKey {
                    hw_key: "MButton".to_string(),
                    is_down,
                });
                return LRESULT(1);
            }
            let _ = state.tx.send(EngineEvent::VisualButton {
                hw_key: "MButton".to_string(),
                is_down,
            });
        }
        WM_XBUTTONDOWN | WM_XBUTTONUP => {
            if snap.hidpp_host_mode {
                return LRESULT(1);
            }
            let is_down = msg == WM_XBUTTONDOWN;
            let hw_key = match x_btn_hi {
                1 => "XButton1",
                2 => "XButton2",
                _ => return CallNextHookEx(None, ncode, wparam, lparam),
            };
            if snap.mapped_hw_keys.contains(&hw_key.to_ascii_lowercase()) {
                let _ = state.tx.send(EngineEvent::HardwareKey {
                    hw_key: hw_key.to_string(),
                    is_down,
                });
                return LRESULT(1);
            }
            let _ = state.tx.send(EngineEvent::VisualButton {
                hw_key: hw_key.to_string(),
                is_down,
            });
        }
        WM_MOUSEHWHEEL => {
            if snap.hidpp_host_mode {
                return LRESULT(1);
            }
            let (hw_key, dir) = if wheel_delta > 0 {
                ("WheelRight", WheelDir::Right)
            } else {
                ("WheelLeft", WheelDir::Left)
            };
            if snap.mapped_hw_keys.contains(&hw_key.to_ascii_lowercase()) {
                let _ = state.tx.send(EngineEvent::HardwareKey {
                    hw_key: hw_key.to_string(),
                    is_down: true,
                });
                return LRESULT(1);
            }
            let _ = state.tx.send(EngineEvent::VisualWheel { dir });
        }
        WM_MOUSEWHEEL => {
            let dir = if wheel_delta > 0 {
                WheelDir::Up
            } else {
                WheelDir::Down
            };
            if snap.needs_wheel_intercept {
                let _ = state.tx.send(EngineEvent::Wheel { dir });
                return LRESULT(1);
            }
            let _ = state.tx.send(EngineEvent::VisualWheel { dir });
        }
        WM_LBUTTONDOWN | WM_LBUTTONUP => {
            let is_down = msg == WM_LBUTTONDOWN;
            if snap.needs_left_click_intercept || snap.rapid_fire_enabled {
                if !snap.hidpp_host_mode {
                    let _ = state.tx.send(EngineEvent::HardwareKey {
                        hw_key: "LeftClick".to_string(),
                        is_down,
                    });
                }
                return LRESULT(1);
            }
            if !snap.hidpp_host_mode {
                let _ = state.tx.send(EngineEvent::VisualButton {
                    hw_key: "LeftClick".to_string(),
                    is_down,
                });
            }
        }
        WM_RBUTTONDOWN | WM_RBUTTONUP => {
            let is_down = msg == WM_RBUTTONDOWN;
            if snap.needs_right_click_intercept {
                if !snap.hidpp_host_mode {
                    let _ = state.tx.send(EngineEvent::HardwareKey {
                        hw_key: "RightClick".to_string(),
                        is_down,
                    });
                }
                return LRESULT(1);
            }
            if !snap.hidpp_host_mode {
                let _ = state.tx.send(EngineEvent::VisualButton {
                    hw_key: "RightClick".to_string(),
                    is_down,
                });
            }
        }
        _ => {}
    }

    CallNextHookEx(None, ncode, wparam, lparam)
}
