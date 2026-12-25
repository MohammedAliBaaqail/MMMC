pub mod interception;
pub mod sendinput;

use crate::keys::{KeyTarget, WheelDir};
use interception::InterceptionBackend;
use sendinput::SendInputInjector;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

/// Magic `dwExtraInfo` value stamped on every synthetic event emitted by this engine
/// so our low-level hooks pass them straight through without feedback loops.
pub const ENGINE_EXTRA_INFO_MAGIC: usize = 0x4D4D_4352; // "MMCR"

pub trait InputInjector: Send + Sync {
    fn key_down(&self, target: KeyTarget);
    fn key_up(&self, target: KeyTarget);
    fn key_tap(&self, target: KeyTarget, hold_ms: u64) {
        self.key_down(target);
        if hold_ms > 0 {
            thread::sleep(Duration::from_millis(hold_ms));
        }
        self.key_up(target);
    }
    fn wheel(&self, dir: WheelDir);
    fn send_text(&self, text: &str);
    fn is_key_physically_down(&self, target: KeyTarget) -> bool;
    fn is_key_logically_down(&self, target: KeyTarget) -> bool;
    fn beep(&self, freq_hz: u32, duration_ms: u32);
    fn speak(&self, _text: &str) {}
}

pub struct HybridInjector {
    send_input: SendInputInjector,
    interception: Option<InterceptionBackend>,
    interception_enabled: AtomicBool,
}

impl HybridInjector {
    pub fn new(enable_interception: bool) -> Self {
        let interception = InterceptionBackend::try_load();
        if enable_interception {
            if let Some(ref ic) = interception {
                log::info!(
                    "Interception kernel driver active (mouse_id={}, kb_id={})",
                    ic.mouse_id(),
                    ic.keyboard_id()
                );
            } else {
                log::warn!("Interception driver requested but unavailable; using SendInput");
            }
        }
        Self {
            send_input: SendInputInjector::new(),
            interception,
            interception_enabled: AtomicBool::new(enable_interception),
        }
    }

    pub fn is_interception_available(&self) -> bool {
        self.interception.is_some()
    }

    pub fn is_interception_enabled(&self) -> bool {
        self.interception_enabled.load(Ordering::Relaxed)
    }

    pub fn set_interception_enabled(&self, enabled: bool) {
        self.interception_enabled.store(enabled, Ordering::Relaxed);
    }
}

impl InputInjector for HybridInjector {
    fn key_down(&self, target: KeyTarget) {
        if self.is_interception_enabled() {
            if let Some(ref ic) = self.interception {
                if ic.send_down(target) {
                    return;
                }
            }
        }
        self.send_input.key_down(target);
    }

    fn key_up(&self, target: KeyTarget) {
        if self.is_interception_enabled() {
            if let Some(ref ic) = self.interception {
                if ic.send_up(target) {
                    return;
                }
            }
        }
        self.send_input.key_up(target);
    }

    fn wheel(&self, dir: WheelDir) {
        if self.is_interception_enabled() {
            if let Some(ref ic) = self.interception {
                if ic.send_wheel(dir) {
                    return;
                }
            }
        }
        self.send_input.wheel(dir);
    }

    fn send_text(&self, text: &str) {
        self.send_input.send_text(text);
    }

    fn is_key_physically_down(&self, target: KeyTarget) -> bool {
        self.send_input.is_key_physically_down(target)
    }

    fn is_key_logically_down(&self, target: KeyTarget) -> bool {
        self.send_input.is_key_logically_down(target)
    }

    fn beep(&self, freq_hz: u32, duration_ms: u32) {
        self.send_input.beep(freq_hz, duration_ms);
    }

    fn speak(&self, text: &str) {
        crate::voice::speak(text);
    }
}
