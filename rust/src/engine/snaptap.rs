use crate::config::SnapTapMode;
use crate::injector::InputInjector;
use crate::keys::{parse_key_name, KeyTarget};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnapKey {
    A,
    D,
}

impl SnapKey {
    pub fn key_target(self) -> KeyTarget {
        match self {
            SnapKey::A => parse_key_name("a").unwrap(),
            SnapKey::D => parse_key_name("d").unwrap(),
        }
    }
}

/// SOCD / Snap Tap directional counter-strafe cleaner.
/// Exact port of lib/SnapTap.ahk:
/// - Tracks active master key (`active_key`)
/// - On overlap, releases the previously active key (last-input priority)
/// - When releasing the suppressed key, does NOT emit a duplicate down
/// - When releasing the active key, only resumes opposing key if still physically held
///   AND held longer than `min_dwell_ms` (distinguishes typing rollover from strafing).
pub struct SnapTap {
    pub enabled: bool,
    pub mode: SnapTapMode,
    pub min_dwell: Duration,

    active_key: Option<SnapKey>,
    phys_a: bool,
    phys_d: bool,
    a_down_at: Option<Instant>,
    d_down_at: Option<Instant>,
}

impl SnapTap {
    pub fn new(enabled: bool, mode: SnapTapMode, min_dwell_ms: u64) -> Self {
        Self {
            enabled,
            mode,
            min_dwell: Duration::from_millis(min_dwell_ms),
            active_key: None,
            phys_a: false,
            phys_d: false,
            a_down_at: None,
            d_down_at: None,
        }
    }

    pub fn is_active(&self, current_profile: &str, profile_has_target_exe: bool) -> bool {
        if !self.enabled {
            return false;
        }
        match self.mode {
            SnapTapMode::All => true,
            SnapTapMode::Games => {
                (!current_profile.is_empty() && !current_profile.eq_ignore_ascii_case("Desktop"))
                    || profile_has_target_exe
            }
        }
    }

    pub fn reset(&mut self) {
        self.active_key = None;
        self.phys_a = false;
        self.phys_d = false;
        self.a_down_at = None;
        self.d_down_at = None;
    }

    pub fn on_key_event(&mut self, key: SnapKey, is_down: bool, injector: &dyn InputInjector) {
        self.on_key_event_at(key, is_down, Instant::now(), injector);
    }

    pub fn on_key_event_at(
        &mut self,
        key: SnapKey,
        is_down: bool,
        now: Instant,
        injector: &dyn InputInjector,
    ) {
        match (key, is_down) {
            (SnapKey::A, true) => {
                if self.phys_a {
                    return; // Ignore OS auto-repeat
                }
                self.phys_a = true;
                self.a_down_at = Some(now);
                if self.active_key == Some(SnapKey::D) {
                    injector.key_up(SnapKey::D.key_target());
                }
                self.active_key = Some(SnapKey::A);
            }
            (SnapKey::A, false) => {
                self.phys_a = false;
                self.a_down_at = None;
                if self.active_key == Some(SnapKey::A) {
                    self.active_key = None;
                    if let Some(d_down) = self.d_down_at {
                        if injector.is_key_physically_down(SnapKey::D.key_target())
                            && now.saturating_duration_since(d_down) >= self.min_dwell
                        {
                            injector.key_down(SnapKey::D.key_target());
                            self.active_key = Some(SnapKey::D);
                        }
                    }
                }
            }
            (SnapKey::D, true) => {
                if self.phys_d {
                    return; // Ignore OS auto-repeat
                }
                self.phys_d = true;
                self.d_down_at = Some(now);
                if self.active_key == Some(SnapKey::A) {
                    injector.key_up(SnapKey::A.key_target());
                }
                self.active_key = Some(SnapKey::D);
            }
            (SnapKey::D, false) => {
                self.phys_d = false;
                self.d_down_at = None;
                if self.active_key == Some(SnapKey::D) {
                    self.active_key = None;
                    if let Some(a_down) = self.a_down_at {
                        if injector.is_key_physically_down(SnapKey::A.key_target())
                            && now.saturating_duration_since(a_down) >= self.min_dwell
                        {
                            injector.key_down(SnapKey::A.key_target());
                            self.active_key = Some(SnapKey::A);
                        }
                    }
                }
            }
        }
    }

    pub fn active_key(&self) -> Option<SnapKey> {
        self.active_key
    }
}
