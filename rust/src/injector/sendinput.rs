use super::{InputInjector, ENGINE_EXTRA_INFO_MAGIC};
use crate::keys::{KeyTarget, MouseButton, WheelDir};
use windows::Win32::System::Diagnostics::Debug::Beep;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetKeyState, MapVirtualKeyW, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD,
    INPUT_MOUSE, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, KEYEVENTF_SCANCODE,
    KEYEVENTF_UNICODE, MAPVK_VK_TO_VSC, MOUSEEVENTF_HWHEEL, MOUSEEVENTF_LEFTDOWN,
    MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_RIGHTDOWN,
    MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_WHEEL, MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, MOUSEINPUT,
    VIRTUAL_KEY,
};

const WHEEL_DELTA: i32 = 120;
const XBUTTON1_DATA: u32 = 1;
const XBUTTON2_DATA: u32 = 2;

#[derive(Debug, Default, Clone, Copy)]
pub struct SendInputInjector;

impl SendInputInjector {
    pub fn new() -> Self {
        Self
    }

    fn send_keyboard_event(vk: u16, scan: u16, extended: bool, is_up: bool) {
        let resolved_scan = if scan != 0 {
            scan
        } else {
            unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC) as u16 }
        };

        let mut flags = KEYEVENTF_SCANCODE;
        if extended {
            flags |= KEYEVENTF_EXTENDEDKEY;
        }
        if is_up {
            flags |= KEYEVENTF_KEYUP;
        }

        // Media/volume keys use VK directly (no hardware scan code).
        if matches!(vk, 0xAD..=0xB3) {
            flags = if is_up {
                KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP
            } else {
                KEYEVENTF_EXTENDEDKEY
            };
        }

        let input = INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(vk),
                    wScan: resolved_scan,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: ENGINE_EXTRA_INFO_MAGIC,
                },
            },
        };
        unsafe {
            SendInput(&[input], std::mem::size_of::<INPUT>() as i32);
        }
    }

    fn send_mouse_button(btn: MouseButton, is_up: bool) {
        let (dw_flags, mouse_data) = match (btn, is_up) {
            (MouseButton::Left, false) => (MOUSEEVENTF_LEFTDOWN, 0),
            (MouseButton::Left, true) => (MOUSEEVENTF_LEFTUP, 0),
            (MouseButton::Right, false) => (MOUSEEVENTF_RIGHTDOWN, 0),
            (MouseButton::Right, true) => (MOUSEEVENTF_RIGHTUP, 0),
            (MouseButton::Middle, false) => (MOUSEEVENTF_MIDDLEDOWN, 0),
            (MouseButton::Middle, true) => (MOUSEEVENTF_MIDDLEUP, 0),
            (MouseButton::X1, false) => (MOUSEEVENTF_XDOWN, XBUTTON1_DATA),
            (MouseButton::X1, true) => (MOUSEEVENTF_XUP, XBUTTON1_DATA),
            (MouseButton::X2, false) => (MOUSEEVENTF_XDOWN, XBUTTON2_DATA),
            (MouseButton::X2, true) => (MOUSEEVENTF_XUP, XBUTTON2_DATA),
        };

        let input = INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx: 0,
                    dy: 0,
                    mouseData: mouse_data,
                    dwFlags: dw_flags,
                    time: 0,
                    dwExtraInfo: ENGINE_EXTRA_INFO_MAGIC,
                },
            },
        };
        unsafe {
            SendInput(&[input], std::mem::size_of::<INPUT>() as i32);
        }
    }

    fn target_to_vk(target: KeyTarget) -> Option<i32> {
        match target {
            KeyTarget::Keyboard(k) => Some(k.vk as i32),
            KeyTarget::Mouse(MouseButton::Left) => Some(0x01),
            KeyTarget::Mouse(MouseButton::Right) => Some(0x02),
            KeyTarget::Mouse(MouseButton::Middle) => Some(0x04),
            KeyTarget::Mouse(MouseButton::X1) => Some(0x05),
            KeyTarget::Mouse(MouseButton::X2) => Some(0x06),
            KeyTarget::Wheel(_) => None,
        }
    }
}

impl InputInjector for SendInputInjector {
    fn key_down(&self, target: KeyTarget) {
        match target {
            KeyTarget::Keyboard(k) => Self::send_keyboard_event(k.vk, k.scan, k.extended, false),
            KeyTarget::Mouse(b) => Self::send_mouse_button(b, false),
            KeyTarget::Wheel(d) => self.wheel(d),
        }
    }

    fn key_up(&self, target: KeyTarget) {
        match target {
            KeyTarget::Keyboard(k) => Self::send_keyboard_event(k.vk, k.scan, k.extended, true),
            KeyTarget::Mouse(b) => Self::send_mouse_button(b, true),
            KeyTarget::Wheel(_) => {}
        }
    }

    fn wheel(&self, dir: WheelDir) {
        let (dw_flags, delta) = match dir {
            WheelDir::Up => (MOUSEEVENTF_WHEEL, WHEEL_DELTA as u32),
            WheelDir::Down => (MOUSEEVENTF_WHEEL, (-WHEEL_DELTA) as u32),
            WheelDir::Right => (MOUSEEVENTF_HWHEEL, WHEEL_DELTA as u32),
            WheelDir::Left => (MOUSEEVENTF_HWHEEL, (-WHEEL_DELTA) as u32),
        };
        let input = INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx: 0,
                    dy: 0,
                    mouseData: delta,
                    dwFlags: dw_flags,
                    time: 0,
                    dwExtraInfo: ENGINE_EXTRA_INFO_MAGIC,
                },
            },
        };
        unsafe {
            SendInput(&[input], std::mem::size_of::<INPUT>() as i32);
        }
    }

    fn send_text(&self, text: &str) {
        let mut inputs = Vec::with_capacity(text.len() * 2);
        for unit in text.encode_utf16() {
            inputs.push(INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VIRTUAL_KEY(0),
                        wScan: unit,
                        dwFlags: KEYEVENTF_UNICODE,
                        time: 0,
                        dwExtraInfo: ENGINE_EXTRA_INFO_MAGIC,
                    },
                },
            });
            inputs.push(INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VIRTUAL_KEY(0),
                        wScan: unit,
                        dwFlags: KEYEVENTF_UNICODE | KEYEVENTF_KEYUP,
                        time: 0,
                        dwExtraInfo: ENGINE_EXTRA_INFO_MAGIC,
                    },
                },
            });
        }
        if !inputs.is_empty() {
            unsafe {
                SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
            }
        }
    }

    fn is_key_physically_down(&self, target: KeyTarget) -> bool {
        if let Some(vk) = Self::target_to_vk(target) {
            unsafe { (GetAsyncKeyState(vk) as u16 & 0x8000) != 0 }
        } else {
            false
        }
    }

    fn is_key_logically_down(&self, target: KeyTarget) -> bool {
        if let Some(vk) = Self::target_to_vk(target) {
            unsafe { (GetKeyState(vk) as u16 & 0x8000) != 0 }
        } else {
            false
        }
    }

    fn beep(&self, freq_hz: u32, duration_ms: u32) {
        unsafe {
            let _ = Beep(freq_hz, duration_ms);
        }
    }
}
