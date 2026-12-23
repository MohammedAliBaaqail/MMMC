use crate::keys::{KeyTarget, MouseButton, VirtualKey, WheelDir};
use libloading::{Library, Symbol};
use std::ffi::c_void;
use std::path::PathBuf;
use windows::Win32::UI::Input::KeyboardAndMouse::{MapVirtualKeyW, MAPVK_VK_TO_VSC};

type InterceptionContext = *mut c_void;
type InterceptionDevice = i32;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct InterceptionKeyStroke {
    pub code: u16,
    pub state: u16,
    pub information: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct InterceptionMouseStroke {
    pub state: u16,
    pub flags: u16,
    pub rolling: i16,
    pub x: i32,
    pub y: i32,
    pub information: u32,
}

// Verify ABI sizes match interception.h
const _: () = assert!(std::mem::size_of::<InterceptionKeyStroke>() == 8);
const _: () = assert!(std::mem::size_of::<InterceptionMouseStroke>() == 20);

const INTERCEPTION_KEY_DOWN: u16 = 0x00;
const INTERCEPTION_KEY_UP: u16 = 0x01;
const INTERCEPTION_KEY_E0: u16 = 0x02;

const INTERCEPTION_MOUSE_LEFT_BUTTON_DOWN: u16 = 0x001;
const INTERCEPTION_MOUSE_LEFT_BUTTON_UP: u16 = 0x002;
const INTERCEPTION_MOUSE_RIGHT_BUTTON_DOWN: u16 = 0x004;
const INTERCEPTION_MOUSE_RIGHT_BUTTON_UP: u16 = 0x008;
const INTERCEPTION_MOUSE_MIDDLE_BUTTON_DOWN: u16 = 0x010;
const INTERCEPTION_MOUSE_MIDDLE_BUTTON_UP: u16 = 0x020;
const INTERCEPTION_MOUSE_BUTTON_4_DOWN: u16 = 0x040;
const INTERCEPTION_MOUSE_BUTTON_4_UP: u16 = 0x080;
const INTERCEPTION_MOUSE_BUTTON_5_DOWN: u16 = 0x100;
const INTERCEPTION_MOUSE_BUTTON_5_UP: u16 = 0x200;
const INTERCEPTION_MOUSE_WHEEL: u16 = 0x400;
const INTERCEPTION_MOUSE_HWHEEL: u16 = 0x800;

type CreateContextFn = unsafe extern "C" fn() -> InterceptionContext;
type DestroyContextFn = unsafe extern "C" fn(InterceptionContext);
type SendFn = unsafe extern "C" fn(InterceptionContext, InterceptionDevice, *const c_void, u32) -> i32;
type GetHardwareIdFn =
    unsafe extern "C" fn(InterceptionContext, InterceptionDevice, *mut c_void, u32) -> u32;
type IsInvalidFn = unsafe extern "C" fn(InterceptionDevice) -> i32;

pub struct InterceptionBackend {
    _lib: Library,
    ctx: InterceptionContext,
    destroy_ctx: DestroyContextFn,
    send: SendFn,
    mouse_id: InterceptionDevice,
    keyboard_id: InterceptionDevice,
}

// Safety: interception.dll context handles are thread-safe for interception_send calls
// when used sequentially from our engine / worker threads; destroy runs only on Drop.
unsafe impl Send for InterceptionBackend {}
unsafe impl Sync for InterceptionBackend {}

impl InterceptionBackend {
    pub fn try_load() -> Option<Self> {
        let candidates = candidate_dll_paths();
        let lib = candidates
            .into_iter()
            .find_map(|p| unsafe { Library::new(p).ok() })?;

        let (create_ctx, destroy_ctx, send, get_hwid, is_invalid) = unsafe {
            let create_ctx: Symbol<CreateContextFn> = lib.get(b"interception_create_context").ok()?;
            let destroy_ctx: Symbol<DestroyContextFn> =
                lib.get(b"interception_destroy_context").ok()?;
            let send: Symbol<SendFn> = lib.get(b"interception_send").ok()?;
            let get_hwid: Symbol<GetHardwareIdFn> =
                lib.get(b"interception_get_hardware_id").ok()?;
            let is_invalid: Symbol<IsInvalidFn> = lib.get(b"interception_is_invalid").ok()?;
            (*create_ctx, *destroy_ctx, *send, *get_hwid, *is_invalid)
        };

        let ctx = unsafe { create_ctx() };
        if ctx.is_null() {
            return None;
        }

        let mut primary_kb: Option<InterceptionDevice> = None;
        let mut fallback_kb: Option<InterceptionDevice> = None;
        let mut primary_mouse: Option<InterceptionDevice> = None;
        let mut fallback_mouse: Option<InterceptionDevice> = None;

        let mut hwid_buf = [0u16; 256];
        for dev in 1..=20 {
            if unsafe { is_invalid(dev) } != 0 {
                continue;
            }
            let bytes = unsafe {
                get_hwid(
                    ctx,
                    dev,
                    hwid_buf.as_mut_ptr() as *mut c_void,
                    (hwid_buf.len() * 2) as u32,
                )
            };
            if bytes == 0 {
                continue;
            }
            let u16_len = (bytes as usize / 2).min(hwid_buf.len());
            let hwid = String::from_utf16_lossy(&hwid_buf[..u16_len]).to_ascii_uppercase();
            let is_logitech = hwid.contains("VID_046D");

            if dev <= 10 {
                if fallback_kb.is_none() {
                    fallback_kb = Some(dev);
                }
                if is_logitech && primary_kb.is_none() {
                    primary_kb = Some(dev);
                }
            } else {
                if fallback_mouse.is_none() {
                    fallback_mouse = Some(dev);
                }
                if is_logitech && primary_mouse.is_none() {
                    primary_mouse = Some(dev);
                }
            }
        }

        Some(Self {
            _lib: lib,
            ctx,
            destroy_ctx,
            send,
            mouse_id: primary_mouse.or(fallback_mouse).unwrap_or(11),
            keyboard_id: primary_kb.or(fallback_kb).unwrap_or(1),
        })
    }

    pub fn mouse_id(&self) -> i32 {
        self.mouse_id
    }

    pub fn keyboard_id(&self) -> i32 {
        self.keyboard_id
    }

    pub fn send_down(&self, target: KeyTarget) -> bool {
        match target {
            KeyTarget::Keyboard(k) => self.send_key(k, false),
            KeyTarget::Mouse(b) => self.send_mouse_btn(b, false),
            KeyTarget::Wheel(d) => self.send_wheel(d),
        }
    }

    pub fn send_up(&self, target: KeyTarget) -> bool {
        match target {
            KeyTarget::Keyboard(k) => self.send_key(k, true),
            KeyTarget::Mouse(b) => self.send_mouse_btn(b, true),
            KeyTarget::Wheel(_) => true,
        }
    }

    fn send_key(&self, k: VirtualKey, is_up: bool) -> bool {
        let scan = if k.scan != 0 {
            k.scan
        } else {
            unsafe { MapVirtualKeyW(k.vk as u32, MAPVK_VK_TO_VSC) as u16 }
        };
        if scan == 0 {
            return false;
        }
        let mut state = if is_up {
            INTERCEPTION_KEY_UP
        } else {
            INTERCEPTION_KEY_DOWN
        };
        if k.extended {
            state |= INTERCEPTION_KEY_E0;
        }
        let stroke = InterceptionKeyStroke {
            code: scan,
            state,
            information: 0,
        };
        unsafe {
            (self.send)(
                self.ctx,
                self.keyboard_id,
                &stroke as *const _ as *const c_void,
                1,
            ) > 0
        }
    }

    fn send_mouse_btn(&self, btn: MouseButton, is_up: bool) -> bool {
        let state = match (btn, is_up) {
            (MouseButton::Left, false) => INTERCEPTION_MOUSE_LEFT_BUTTON_DOWN,
            (MouseButton::Left, true) => INTERCEPTION_MOUSE_LEFT_BUTTON_UP,
            (MouseButton::Right, false) => INTERCEPTION_MOUSE_RIGHT_BUTTON_DOWN,
            (MouseButton::Right, true) => INTERCEPTION_MOUSE_RIGHT_BUTTON_UP,
            (MouseButton::Middle, false) => INTERCEPTION_MOUSE_MIDDLE_BUTTON_DOWN,
            (MouseButton::Middle, true) => INTERCEPTION_MOUSE_MIDDLE_BUTTON_UP,
            (MouseButton::X1, false) => INTERCEPTION_MOUSE_BUTTON_4_DOWN,
            (MouseButton::X1, true) => INTERCEPTION_MOUSE_BUTTON_4_UP,
            (MouseButton::X2, false) => INTERCEPTION_MOUSE_BUTTON_5_DOWN,
            (MouseButton::X2, true) => INTERCEPTION_MOUSE_BUTTON_5_UP,
        };
        let stroke = InterceptionMouseStroke {
            state,
            flags: 0,
            rolling: 0,
            x: 0,
            y: 0,
            information: 0,
        };
        unsafe {
            (self.send)(
                self.ctx,
                self.mouse_id,
                &stroke as *const _ as *const c_void,
                1,
            ) > 0
        }
    }

    pub fn send_wheel(&self, dir: WheelDir) -> bool {
        let (state, rolling) = match dir {
            WheelDir::Up => (INTERCEPTION_MOUSE_WHEEL, 120i16),
            WheelDir::Down => (INTERCEPTION_MOUSE_WHEEL, -120i16),
            WheelDir::Right => (INTERCEPTION_MOUSE_HWHEEL, 120i16),
            WheelDir::Left => (INTERCEPTION_MOUSE_HWHEEL, -120i16),
        };
        let stroke = InterceptionMouseStroke {
            state,
            flags: 0,
            rolling,
            x: 0,
            y: 0,
            information: 0,
        };
        unsafe {
            (self.send)(
                self.ctx,
                self.mouse_id,
                &stroke as *const _ as *const c_void,
                1,
            ) > 0
        }
    }
}

impl Drop for InterceptionBackend {
    fn drop(&mut self) {
        if !self.ctx.is_null() {
            unsafe {
                (self.destroy_ctx)(self.ctx);
            }
            self.ctx = std::ptr::null_mut();
        }
    }
}

fn candidate_dll_paths() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            for ancestor in dir.ancestors().take(5) {
                paths.push(ancestor.join("interception.dll"));
                paths.push(ancestor.join("lib").join("x64").join("interception.dll"));
                paths.push(ancestor.join("lib").join("interception.dll"));
            }
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        for ancestor in cwd.ancestors().take(5) {
            paths.push(ancestor.join("interception.dll"));
            paths.push(ancestor.join("lib").join("x64").join("interception.dll"));
            paths.push(ancestor.join("lib").join("interception.dll"));
        }
    }
    paths
}
