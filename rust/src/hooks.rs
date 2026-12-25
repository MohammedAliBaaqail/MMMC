use crate::config::ShortcutId;
use crate::engine::quick_remap::QuickRemapMode;
use crate::engine::snaptap::SnapKey;
use crate::engine::{EngineEvent, HookSnapshot};
use crate::injector::ENGINE_EXTRA_INFO_MAGIC;
use crate::keys::{ParsedShortcut, WheelDir};
use crossbeam_channel::Sender;
use parking_lot::RwLock;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, OnceLock};
use std::thread::{self, JoinHandle};
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{
    GetCurrentThread, GetCurrentThreadId, SetThreadPriority, THREAD_PRIORITY_HIGHEST,
};
use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetMessageW, PostThreadMessageW, SetWindowsHookExW,
    TranslateMessage, UnhookWindowsHookEx, HHOOK, KBDLLHOOKSTRUCT, MSG, MSLLHOOKSTRUCT,
    WH_KEYBOARD_LL, WH_MOUSE_LL, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEHWHEEL, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_QUIT,
    WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SYSKEYDOWN, WM_SYSKEYUP, WM_XBUTTONDOWN, WM_XBUTTONUP,
};

struct HookState {
    snapshot: Arc<RwLock<HookSnapshot>>,
    tx: Sender<EngineEvent>,
}

static HOOK_STATE: OnceLock<HookState> = OnceLock::new();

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
                tid_bg.store(GetCurrentThreadId(), Ordering::Release);

                let hmod: windows::Win32::Foundation::HINSTANCE =
                    GetModuleHandleW(None).ok().map(Into::into).unwrap_or_default();
                let kb_hook: HHOOK =
                    SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_hook_proc), hmod, 0)
                        .unwrap_or_default();
                let mouse_hook: HHOOK =
                    SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook_proc), hmod, 0)
                        .unwrap_or_default();

                if kb_hook.is_invalid() {
                    log::error!("Failed to install WH_KEYBOARD_LL hook");
                }
                if mouse_hook.is_invalid() {
                    log::error!("Failed to install WH_MOUSE_LL hook");
                }

                let mut msg = MSG::default();
                while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }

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

    let vk = kb.vkCode as u16;
    let Some(snap) = state.snapshot.try_read() else {
        return CallNextHookEx(None, ncode, wparam, lparam);
    };

    // 1. Studio Action Editor live recording captures & suppresses all keyboard keys
    if snap.is_studio_recording {
        let _ = state.tx.send(EngineEvent::StudioKeyCaptured { vk, is_down });
        return LRESULT(1);
    }

    // 2. Quick Remap Step 3 captures & suppresses all keyboard keys
    let qr_mode = snap.quick_remap_mode();
    if qr_mode == QuickRemapMode::WaitKey {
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
