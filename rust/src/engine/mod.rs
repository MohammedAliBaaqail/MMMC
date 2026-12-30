pub mod quick_remap;
pub mod snaptap;

use crate::config::{
    ActionDef, ActionPreset, ActionType, AppConfig, FocusOnHoverMode, GlobalShortcutsConfig, Layer,
    MacroStep, NotificationMode, PlayType, ProfileMeta, ShortcutId, SnapTapMode, StepAction,
};
use crate::hidpp::{HidppCommand, HidppStatus};
use crossbeam_channel::Sender;
use crate::injector::InputInjector;
use crate::keys::{
    alt_key, ctrl_key, is_custom_click_action, lwin_key, parse_ahk_command, parse_key_name,
    shift_key, KeyAction, KeyTarget, MouseButton, ParsedCommand, WheelDir,
};
use quick_remap::{QuickRemap, QuickRemapMode, QuickRemapOutcome};
use snaptap::{SnapKey, SnapTap};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
pub struct ActivityEntry {
    pub timestamp: String,
    pub category: String,
    pub title: String,
    pub detail: String,
}

#[derive(Debug, Clone, Copy)]
pub struct StudioRecordedKey {
    pub vk: u16,
    pub is_down: bool,
    pub at: Instant,
}

#[derive(Debug, Clone)]
pub struct UiSharedState {
    pub config_revision: u64,
    pub config: AppConfig,
    pub current_profile: String,
    pub current_layer: Layer,
    pub is_suspended: bool,
    pub rapid_fire_enabled: bool,
    pub quick_remap_mode: QuickRemapMode,
    pub interception_available: bool,
    pub hidpp_status: HidppStatus,
    pub pressed_buttons: HashSet<String>,
    pub button_flash_at: HashMap<String, Instant>,
    pub last_wheel_flash: Option<(String, Instant)>,
    pub last_toast: Option<(String, String, Instant)>,
    pub activity_log: VecDeque<ActivityEntry>,
    pub recorded_keys: VecDeque<StudioRecordedKey>,
}

impl UiSharedState {
    pub fn new(config: AppConfig, current_profile: String, interception_available: bool) -> Self {
        Self {
            config_revision: 1,
            config,
            current_profile,
            current_layer: Layer::Normal,
            is_suspended: false,
            rapid_fire_enabled: false,
            quick_remap_mode: QuickRemapMode::Idle,
            interception_available,
            hidpp_status: HidppStatus::default(),
            pressed_buttons: HashSet::new(),
            button_flash_at: HashMap::new(),
            last_wheel_flash: None,
            last_toast: None,
            activity_log: VecDeque::with_capacity(200),
            recorded_keys: VecDeque::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub enum EngineEvent {
    HardwareKey { hw_key: String, is_down: bool },
    DirectButton { btn_id: String, is_down: bool },
    VisualButton { hw_key: String, is_down: bool },
    HidppStatusUpdated(HidppStatus),
    VisualWheel { dir: WheelDir },
    Wheel { dir: WheelDir },
    SnapTapKey { key: SnapKey, is_down: bool },
    GlobalShortcut(ShortcutId),
    QuickRemapKey { vk: u16, is_down: bool },
    QuickRemapMouseButton { btn: String, is_down: bool },
    QuickRemapTick,
    AutoSwitchRequest { profile: String, reason: String },
    SelectProfile(String),
    ToggleMasterSuspension,
    ToggleAutoSwitch,
    ToggleSnapTap,
    ToggleInterception,
    ToggleRunAtStartup,
    EmergencyUnstick,
    ReloadConfig,
    CreateProfileFromFocusedWindow { proc_name: String, exe_path: PathBuf },
    SaveButtonLayer { profile: String, btn_id: String, layer: Layer, action: ActionDef },
    ResetButtonMapping { profile: String, btn_id: String },
    UpdateButtonConfig { btn_id: String, name: String, tag: String, side: String, hw_key: String },
    ResetHardwareKeysToDefaults,
    SaveDiagramPoints(HashMap<String, (f32, f32)>),
    AddProfile { name: String, target_exe: String },
    DeleteProfile(String),
    RenameProfile { old_name: String, new_name: String },
    UpdateProfileMeta { name: String, meta: ProfileMeta },
    SetLockedProfile(String),
    UpdateGeneralSettings {
        game_key_delay_ms: u64,
        use_interception: bool,
        focus_mode: FocusOnHoverMode,
        focus_delay_ms: u64,
        mouse_image: String,
    },
    UpdateAppSettings {
        notification_mode: NotificationMode,
        mute_when_focused: bool,
        pause_gpu_when_unfocused: bool,
        snap_tap_enabled: bool,
        snap_tap_mode: SnapTapMode,
        snap_tap_dwell_ms: u64,
    },
    UpdateShortcuts(GlobalShortcutsConfig),
    SaveActionPreset(ActionPreset),
    DeleteActionPreset(String),
    ExportConfigBackup(PathBuf),
    ImportConfigBackup(PathBuf),
    InjectVirtualKeyDelayed { hw_key: String, delay_secs: u64 },
    UpdateGameKeyDelay(u64),
    SetSwitchOnHoverAll(bool),
    SetStudioFocused(bool),
    SetStudioRecording(bool),
    StudioKeyCaptured { vk: u16, is_down: bool },
    ClearActivityLog,
    Shutdown,
}

#[derive(Debug, Clone, Default)]
pub struct HookSnapshot {
    pub is_suspended: bool,
    pub is_studio_recording: bool,
    pub quick_remap_state: Option<QuickRemapMode>,
    pub snap_tap_active: bool,
    pub rapid_fire_enabled: bool,
    pub hidpp_host_mode: bool,
    pub mapped_hw_keys: HashSet<String>,
    pub needs_wheel_intercept: bool,
    pub needs_left_click_intercept: bool,
    pub needs_right_click_intercept: bool,
    pub shortcuts: GlobalShortcutsConfig,
}

impl HookSnapshot {
    pub fn quick_remap_mode(&self) -> QuickRemapMode {
        self.quick_remap_state.unwrap_or(QuickRemapMode::Idle)
    }
}

pub trait EngineCallbacks: Send + Sync {
    fn show_osd(&self, title: &str, subtitle: &str, duration_ms: u32);
    fn on_state_changed(&self);
    fn on_toggle_studio(&self);
    fn on_request_create_profile(&self);
    fn on_toggle_startup(&self);
}

#[derive(Default)]
pub struct NoopCallbacks;

impl EngineCallbacks for NoopCallbacks {
    fn show_osd(&self, _title: &str, _subtitle: &str, _duration_ms: u32) {}
    fn on_state_changed(&self) {}
    fn on_toggle_studio(&self) {}
    fn on_request_create_profile(&self) {}
    fn on_toggle_startup(&self) {}
}

struct HeldButtonState {
    release_targets: Vec<KeyTarget>,
    pressed_at: Instant,
    repeat_cancel: Option<Arc<AtomicBool>>,
}

struct RepeatWorker {
    cancel: Arc<AtomicBool>,
}

struct SequenceWorker {
    token: u64,
    token_ref: Arc<AtomicU64>,
    action: ActionDef,
}

/// Core Profile & Macro Execution Engine.
/// Owns all mutable state on a single dedicated engine thread — hooks and UI never block.
pub struct ProfileEngine {
    pub config: AppConfig,
    pub current_profile: String,
    pub is_master_suspended: bool,

    is_gshift1_active: bool,
    is_gshift2_active: bool,
    shift_holders: HashMap<String, Layer>,
    button_dispatched_layer: HashMap<String, Layer>,
    deactivated_while_held: HashMap<String, Layer>,
    physical_button_states: HashSet<String>,
    visual_pressed_buttons: HashSet<String>,
    button_flash_at: HashMap<String, Instant>,

    active_held_buttons: HashMap<String, HeldButtonState>,
    active_hold_workers: HashMap<String, RepeatWorker>,
    active_toggle_workers: HashMap<String, RepeatWorker>,
    active_sequences: HashMap<String, SequenceWorker>,
    sequence_tokens: HashMap<String, Arc<AtomicU64>>,
    next_seq_token: u64,

    wheel_hold_states: HashMap<String, (String, Instant)>,

    pub rapid_fire_enabled: bool,
    rapid_fire_interval_ms: u64,
    rapid_fire_cancel: Option<Arc<AtomicBool>>,

    pub snap_tap: SnapTap,
    pub quick_remap: QuickRemap,
    pub hidpp_status: HidppStatus,
    hidpp_cmd_tx: Option<Sender<HidppCommand>>,
    dpi_shift_holders: HashSet<String>,
    pub is_studio_focused: bool,
    pub is_studio_recording: bool,

    started_at: Instant,
    activity_log: VecDeque<ActivityEntry>,
    pending_recorded_keys: VecDeque<StudioRecordedKey>,
    last_wheel_flash: Option<(String, Instant)>,
    last_toast: Option<(String, String, Instant)>,

    typematic_initial_delay: Duration,
    typematic_repeat_interval: Duration,

    injector: Arc<dyn InputInjector>,
    callbacks: Arc<dyn EngineCallbacks>,
}

impl ProfileEngine {
    pub const WHEEL_TILT_RELEASE_MS: u64 = 200;
    const MAX_ACTIVITY_LOG: usize = 200;

    pub fn new(
        config: AppConfig,
        injector: Arc<dyn InputInjector>,
        callbacks: Arc<dyn EngineCallbacks>,
    ) -> Self {
        let initial_profile = config.default_profile_name().to_string();
        let snap_tap = SnapTap::new(
            config.settings.snap_tap_enabled,
            config.settings.snap_tap_mode,
            config.settings.snap_tap_dwell_ms,
        );
        Self {
            config,
            current_profile: initial_profile,
            is_master_suspended: false,
            is_gshift1_active: false,
            is_gshift2_active: false,
            shift_holders: HashMap::new(),
            button_dispatched_layer: HashMap::new(),
            deactivated_while_held: HashMap::new(),
            physical_button_states: HashSet::new(),
            visual_pressed_buttons: HashSet::new(),
            button_flash_at: HashMap::new(),
            active_held_buttons: HashMap::new(),
            active_hold_workers: HashMap::new(),
            active_toggle_workers: HashMap::new(),
            active_sequences: HashMap::new(),
            sequence_tokens: HashMap::new(),
            next_seq_token: 0,
            wheel_hold_states: HashMap::new(),
            rapid_fire_enabled: false,
            rapid_fire_interval_ms: 50,
            rapid_fire_cancel: None,
            snap_tap,
            quick_remap: QuickRemap::new(),
            hidpp_status: HidppStatus::default(),
            hidpp_cmd_tx: None,
            dpi_shift_holders: HashSet::new(),
            is_studio_focused: false,
            is_studio_recording: false,
            started_at: Instant::now(),
            activity_log: VecDeque::with_capacity(Self::MAX_ACTIVITY_LOG),
            pending_recorded_keys: VecDeque::new(),
            last_wheel_flash: None,
            last_toast: None,
            typematic_initial_delay: Duration::from_millis(400),
            typematic_repeat_interval: Duration::from_millis(35),
            injector,
            callbacks,
        }
    }

    pub fn set_hidpp_cmd_tx(&mut self, tx: Sender<HidppCommand>) {
        self.hidpp_cmd_tx = Some(tx);
    }

    pub fn notify_osd(&mut self, title: &str, subtitle: &str, duration_ms: u32) {
        self.last_toast = Some((title.to_string(), subtitle.to_string(), Instant::now()));
        self.callbacks.show_osd(title, subtitle, duration_ms);
    }

    pub fn push_activity(&mut self, category: &str, title: impl Into<String>, detail: impl Into<String>) {
        let secs = self.started_at.elapsed().as_secs();
        let mins = (secs / 60) % 60;
        let hrs = secs / 3600;
        let rem = secs % 60;
        let ms = self.started_at.elapsed().subsec_millis();
        let entry = ActivityEntry {
            timestamp: format!("{hrs:02}:{mins:02}:{rem:02}.{ms:03}"),
            category: category.to_string(),
            title: title.into(),
            detail: detail.into(),
        };
        if self.activity_log.len() >= Self::MAX_ACTIVITY_LOG {
            self.activity_log.pop_front();
        }
        self.activity_log.push_back(entry);
    }

    pub fn sync_ui_state(&mut self, ui: &mut UiSharedState, config_changed: bool) {
        if config_changed {
            ui.config = self.config.clone();
            ui.config_revision = ui.config_revision.wrapping_add(1);
        }
        ui.current_profile = self.current_profile.clone();
        ui.current_layer = self.current_layer();
        ui.is_suspended = self.is_master_suspended;
        ui.rapid_fire_enabled = self.rapid_fire_enabled;
        ui.quick_remap_mode = self.quick_remap.mode();
        ui.hidpp_status = self.hidpp_status.clone();
        ui.pressed_buttons = self.physical_button_states.clone();
        ui.pressed_buttons.extend(self.visual_pressed_buttons.iter().cloned());
        let now = Instant::now();
        self.button_flash_at
            .retain(|_, at| now.saturating_duration_since(*at) < Duration::from_millis(500));
        ui.button_flash_at = self.button_flash_at.clone();
        ui.last_wheel_flash = self.last_wheel_flash.clone();
        ui.last_toast = self.last_toast.clone();
        ui.activity_log = self.activity_log.clone();
        while let Some(rk) = self.pending_recorded_keys.pop_front() {
            ui.recorded_keys.push_back(rk);
        }
    }

    pub fn is_button_pressed(&self, btn_id: &str) -> bool {
        self.physical_button_states.contains(btn_id)
    }

    pub fn activity_log(&self) -> &VecDeque<ActivityEntry> {
        &self.activity_log
    }

    pub fn set_typematic_timings(&mut self, initial_delay: Duration, repeat_interval: Duration) {
        self.typematic_initial_delay = initial_delay;
        self.typematic_repeat_interval = repeat_interval;
    }

    pub fn current_layer(&self) -> Layer {
        if self.is_gshift2_active {
            Layer::GShift2
        } else if self.is_gshift1_active {
            Layer::GShift
        } else {
            Layer::Normal
        }
    }

    pub fn is_gshift_active(&self) -> bool {
        self.is_gshift1_active || self.is_gshift2_active
    }

    pub fn active_held_count(&self) -> usize {
        self.active_held_buttons.len()
    }

    pub fn has_active_toggle(&self, btn_id: &str) -> bool {
        self.active_toggle_workers.contains_key(btn_id)
    }

    pub fn has_active_sequence(&self, btn_id: &str) -> bool {
        self.active_sequences.contains_key(btn_id)
    }

    pub fn has_active_hold(&self, btn_id: &str) -> bool {
        self.active_hold_workers.contains_key(btn_id)
    }

    pub fn is_deactivated_while_held(&self, btn_id: &str) -> bool {
        self.deactivated_while_held.contains_key(btn_id)
    }

    pub fn build_hook_snapshot(&self) -> HookSnapshot {
        let mut mapped_hw_keys: HashSet<String> = self
            .config
            .hw_key_to_button
            .keys()
            .map(|k| k.to_ascii_lowercase())
            .collect();
        // Always track standard aliases for configured hardware keys
        for k in self.config.hw_key_to_button.keys() {
            let lower = k.to_ascii_lowercase();
            if lower == "middle" || lower == "mbutton" {
                mapped_hw_keys.insert("mbutton".to_string());
            } else if lower == "back" || lower == "xbutton1" {
                mapped_hw_keys.insert("xbutton1".to_string());
            } else if lower == "forward" || lower == "xbutton2" {
                mapped_hw_keys.insert("xbutton2".to_string());
            } else if lower == "tiltleft" || lower == "wheelleft" {
                mapped_hw_keys.insert("wheelleft".to_string());
            } else if lower == "tiltright" || lower == "wheelright" {
                mapped_hw_keys.insert("wheelright".to_string());
            }
        }

        let needs_wheel_intercept = self.needs_wheel_intercept();
        let needs_left_click_intercept = self.needs_left_click_intercept();
        let needs_right_click_intercept = self.needs_right_click_intercept();
        let snap_tap_active = !self.is_master_suspended
            && !self.quick_remap.is_active()
            && self.snap_tap.is_active(
                &self.current_profile,
                self.config.profile_has_target_exe(&self.current_profile),
            );

        crate::hooks::set_quick_remap_wait_key(
            self.quick_remap.mode() == QuickRemapMode::WaitKey,
        );
        HookSnapshot {
            is_suspended: self.is_master_suspended,
            is_studio_recording: self.is_studio_recording,
            quick_remap_state: Some(self.quick_remap.mode()),
            snap_tap_active,
            rapid_fire_enabled: self.rapid_fire_enabled && !self.is_master_suspended,
            hidpp_host_mode: !self.is_master_suspended
                && self.hidpp_status.connected
                && self.hidpp_status.host_mode
                && self.hidpp_status.spy_active,
            mapped_hw_keys,
            needs_wheel_intercept,
            needs_left_click_intercept,
            needs_right_click_intercept,
            shortcuts: self.config.shortcuts.clone(),
        }
    }

    pub fn needs_wheel_intercept(&self) -> bool {
        if self.is_master_suspended {
            return false;
        }
        let layer = self.current_layer();
        for btn_id in ["WheelUp", "WheelDown"] {
            let mapping = self.config.get_button_mapping(&self.current_profile, btn_id);
            let act = mapping.for_layer(layer);
            if !act.cmd.is_empty()
                && !matches!(
                    act.action_type,
                    ActionType::Default
                )
            {
                let braced = format!("{{{btn_id}}}");
                if !act.cmd.eq_ignore_ascii_case(&braced) {
                    return true;
                }
            }
        }
        false
    }

    pub fn needs_left_click_intercept(&self) -> bool {
        if self.is_master_suspended {
            return false;
        }
        if self.button_dispatched_layer.contains_key("LeftClick")
            || self.deactivated_while_held.contains_key("LeftClick")
            || self.active_sequences.contains_key("LeftClick")
        {
            return true;
        }
        if !self.is_gshift_active() {
            return false;
        }
        let mapping = self
            .config
            .get_button_mapping(&self.current_profile, "LeftClick");
        let act = if self.is_gshift2_active {
            &mapping.gshift2
        } else {
            &mapping.gshift
        };
        is_custom_click_action(&act.cmd, act.action_type, "LButton")
    }

    pub fn needs_right_click_intercept(&self) -> bool {
        if self.is_master_suspended {
            return false;
        }
        if self.button_dispatched_layer.contains_key("RightClick")
            || self.deactivated_while_held.contains_key("RightClick")
            || self.active_sequences.contains_key("RightClick")
        {
            return true;
        }
        if !self.is_gshift_active() {
            return false;
        }
        let mapping = self
            .config
            .get_button_mapping(&self.current_profile, "RightClick");
        let act = if self.is_gshift2_active {
            &mapping.gshift2
        } else {
            &mapping.gshift
        };
        is_custom_click_action(&act.cmd, act.action_type, "RButton")
    }

    pub fn handle_event(&mut self, event: EngineEvent) -> bool {
        match event {
            EngineEvent::HardwareKey { hw_key, is_down } => {
                // In Native HID++ Host Mode, `0x8110` drives ALL 11 buttons directly
                // (including LeftClick & RightClick) in exact order; ignore duplicate Windows hook events.
                if self.hidpp_status.host_mode && self.hidpp_status.spy_active {
                    return true;
                }
                if hw_key.eq_ignore_ascii_case("WheelLeft")
                    || hw_key.eq_ignore_ascii_case("WheelRight")
                    || hw_key.eq_ignore_ascii_case("TiltLeft")
                    || hw_key.eq_ignore_ascii_case("TiltRight")
                {
                    if is_down {
                        self.handle_wheel_tilt(&hw_key);
                    }
                } else {
                    self.handle_hw_key(&hw_key, is_down);
                }
            }
            EngineEvent::DirectButton { btn_id, is_down } => {
                // Always track visual press state for live highlight in Studio
                if is_down {
                    self.visual_pressed_buttons.insert(btn_id.clone());
                    self.button_flash_at.insert(btn_id.clone(), Instant::now());
                } else {
                    self.visual_pressed_buttons.remove(&btn_id);
                }

                if self.is_master_suspended {
                    return true;
                }

                // Route all 11 native HID++ buttons into Quick Remap when active
                // (supports holding physical B-Shift mouse button + clicking target button!).
                if self.quick_remap.is_active() {
                    let outcome = self.quick_remap.on_mouse_button(
                        &btn_id,
                        is_down,
                        Instant::now(),
                        &self.config,
                        &self.current_profile,
                        self.current_layer(),
                        self.injector.as_ref(),
                    );
                    self.handle_quick_remap_outcome(outcome);
                    self.callbacks.on_state_changed();
                    return true;
                }

                // In Host Mode, never hijack plain unmapped LeftClick/RightClick so Windows clicking stays safe.
                if matches!(btn_id.as_str(), "LeftClick" | "RightClick") {
                    if btn_id == "LeftClick" && self.rapid_fire_enabled {
                        self.handle_rapid_fire(is_down);
                        return true;
                    }
                    let mapping = self.config.get_button_mapping(&self.current_profile, &btn_id);
                    let layer = self.current_layer();
                    let act = mapping.for_layer(layer);
                    let default_key = if btn_id == "LeftClick" { "LButton" } else { "RButton" };
                    let custom = is_custom_click_action(&act.cmd, act.action_type, default_key);
                    let already_dispatched = self.button_dispatched_layer.contains_key(&btn_id)
                        || self.active_held_buttons.contains_key(&btn_id)
                        || self.deactivated_while_held.contains_key(&btn_id);
                    if !custom && !already_dispatched {
                        if !is_down {
                            self.physical_button_states.remove(&btn_id);
                        }
                        return true;
                    }
                }

                self.dispatch_button(&btn_id, is_down);
                self.callbacks.on_state_changed();
            }
            EngineEvent::HidppStatusUpdated(status) => {
                let was_live = self.hidpp_status.connected
                    && self.hidpp_status.host_mode
                    && self.hidpp_status.spy_active;
                let now_live = status.connected && status.host_mode && status.spy_active;
                self.hidpp_status = status;
                if was_live && !now_live {
                    self.stop_all_running_macros(false);
                    self.visual_pressed_buttons.clear();
                }
                self.callbacks.on_state_changed();
            }
            EngineEvent::VisualButton { hw_key, is_down } => {
                let resolved = self
                    .config
                    .resolve_button_id(&hw_key)
                    .or_else(|| match hw_key.to_ascii_lowercase().as_str() {
                        "leftclick" | "lbutton" => Some("LeftClick".to_string()),
                        "rightclick" | "rbutton" => Some("RightClick".to_string()),
                        "mbutton" | "middle" => Some("Middle".to_string()),
                        "xbutton1" | "back" => Some("Back".to_string()),
                        "xbutton2" | "forward" => Some("Forward".to_string()),
                        "dpishift" => Some("DpiShift".to_string()),
                        "tiltleft" | "wheelleft" => Some("TiltLeft".to_string()),
                        "tiltright" | "wheelright" => Some("TiltRight".to_string()),
                        "profilecycle" | "g9" => Some("ProfileCycle".to_string()),
                        "g8" => Some("G8".to_string()),
                        "g7" => Some("G7".to_string()),
                        _ => None,
                    });
                if let Some(btn_id) = resolved {
                    if is_down {
                        self.visual_pressed_buttons.insert(btn_id.clone());
                        self.button_flash_at.insert(btn_id, Instant::now());
                    } else {
                        self.visual_pressed_buttons.remove(&btn_id);
                    }
                    self.callbacks.on_state_changed();
                }
            }
            EngineEvent::VisualWheel { dir } => {
                let btn_id = match dir {
                    WheelDir::Up => "WheelUp",
                    WheelDir::Down => "WheelDown",
                    WheelDir::Left => "TiltLeft",
                    WheelDir::Right => "TiltRight",
                };
                let now = Instant::now();
                self.last_wheel_flash = Some((btn_id.to_string(), now));
                self.button_flash_at.insert(btn_id.to_string(), now);
            }
            EngineEvent::Wheel { dir } => self.handle_wheel(dir),
            EngineEvent::SnapTapKey { key, is_down } => {
                if !self.is_master_suspended
                    && !self.quick_remap.is_active()
                    && self.snap_tap.is_active(
                        &self.current_profile,
                        self.config.profile_has_target_exe(&self.current_profile),
                    )
                {
                    self.snap_tap
                        .on_key_event(key, is_down, self.injector.as_ref());
                }
            }
            EngineEvent::GlobalShortcut(id) => match id {
                ShortcutId::QuickRemap => {
                    let outcome = self.quick_remap.start(
                        self.current_layer(),
                        Instant::now(),
                        self.injector.as_ref(),
                    );
                    self.handle_quick_remap_outcome(outcome);
                }
                ShortcutId::CreateProfile => {
                    self.callbacks.on_request_create_profile();
                }
                ShortcutId::ToggleStudio => {
                    self.callbacks.on_toggle_studio();
                }
                ShortcutId::MasterKillswitch => {
                    self.toggle_master_suspension();
                }
                ShortcutId::QuickRemapBShift => {}
            },
            EngineEvent::QuickRemapKey { vk, is_down } => {
                let outcome = self.quick_remap.on_key(
                    vk,
                    is_down,
                    Instant::now(),
                    &mut self.config,
                    &self.current_profile,
                    self.injector.as_ref(),
                );
                self.handle_quick_remap_outcome(outcome);
            }
            EngineEvent::QuickRemapMouseButton { btn, is_down } => {
                let outcome = self.quick_remap.on_mouse_button(
                    &btn,
                    is_down,
                    Instant::now(),
                    &self.config,
                    &self.current_profile,
                    self.current_layer(),
                    self.injector.as_ref(),
                );
                self.handle_quick_remap_outcome(outcome);
            }
            EngineEvent::QuickRemapTick => {
                self.tick(Instant::now());
            }
            EngineEvent::AutoSwitchRequest { profile, reason } => {
                self.handle_auto_switch(&profile, &reason);
            }
            EngineEvent::SelectProfile(name) => {
                self.set_profile(&name);
            }
            EngineEvent::ToggleMasterSuspension => {
                self.toggle_master_suspension();
            }
            EngineEvent::ToggleAutoSwitch => {
                self.config.auto_switch_enabled = !self.config.auto_switch_enabled;
                let _ = self.config.save_profile_config();
                self.notify_osd(
                    if self.config.auto_switch_enabled {
                        "Auto-Switch: Enabled"
                    } else {
                        "Auto-Switch: Disabled"
                    },
                    "Window focus tracking",
                    2500,
                );
                self.callbacks.on_state_changed();
            }
            EngineEvent::ToggleSnapTap => {
                let next = !self.snap_tap.enabled;
                self.snap_tap.enabled = next;
                self.snap_tap.reset();
                let _ = self.config.save_snap_tap(next);
                self.notify_osd(
                    "Snap Tap",
                    if next { "Snap Tap: ON" } else { "Snap Tap: OFF" },
                    2500,
                );
                self.callbacks.on_state_changed();
            }
            EngineEvent::ToggleInterception => {
                let next = !self.config.general.use_interception_driver;
                let _ = self.config.save_interception(next);
                self.callbacks.on_state_changed();
            }
            EngineEvent::ToggleRunAtStartup => {
                self.callbacks.on_toggle_startup();
            }
            EngineEvent::EmergencyUnstick => {
                self.emergency_unstick();
            }
            EngineEvent::ReloadConfig => {
                if let Ok(new_cfg) = AppConfig::load_from_file(&self.config.config_path) {
                    self.stop_all_running_macros(false);
                    self.snap_tap.enabled = new_cfg.settings.snap_tap_enabled;
                    self.snap_tap.mode = new_cfg.settings.snap_tap_mode;
                    self.snap_tap.min_dwell = Duration::from_millis(new_cfg.settings.snap_tap_dwell_ms);
                    let keep_prof = if new_cfg.has_profile(&self.current_profile) {
                        self.current_profile.clone()
                    } else {
                        new_cfg.default_profile_name().to_string()
                    };
                    self.config = new_cfg;
                    self.current_profile = keep_prof;
                    self.notify_osd(
                        "Config Reloaded",
                        &format!("Profile: {}", self.current_profile),
                        2500,
                    );
                    self.callbacks.on_state_changed();
                }
            }
            EngineEvent::CreateProfileFromFocusedWindow {
                proc_name,
                exe_path,
            } => {
                let clean = proc_name
                    .strip_suffix(".exe")
                    .or_else(|| proc_name.strip_suffix(".EXE"))
                    .unwrap_or(&proc_name)
                    .trim()
                    .to_string();
                if !clean.is_empty() {
                    if let Ok(created) = self.config.add_profile(&clean, &proc_name) {
                        if created {
                            log::info!("Created profile '{clean}' for {}", exe_path.display());
                        }
                        self.set_profile(&clean);
                        self.injector.speak(if created {
                            "Profile created"
                        } else {
                            "Profile exists"
                        });
                        self.notify_osd(
                            if created {
                                "Profile Created"
                            } else {
                                "Profile Exists"
                            },
                            &format!("{clean} ({proc_name})"),
                            3000,
                        );
                        self.callbacks.on_state_changed();
                    }
                }
            }
            EngineEvent::SaveButtonLayer {
                profile,
                btn_id,
                layer,
                action,
            } => {
                let label = action.label.clone();
                if self.config.save_button_layer(&profile, &btn_id, layer, action).is_ok() {
                    self.push_activity(
                        "PROFILE",
                        format!("Saved {btn_id} ({})", layer.display_name()),
                        format!("{label} on [{profile}]"),
                    );
                    self.callbacks.on_state_changed();
                }
            }
            EngineEvent::ResetButtonMapping { profile, btn_id } => {
                if self.config.reset_button_to_default(&profile, &btn_id).is_ok() {
                    self.push_activity(
                        "PROFILE",
                        format!("Reset {btn_id} to default"),
                        format!("Profile [{profile}]"),
                    );
                    self.callbacks.on_state_changed();
                }
            }
            EngineEvent::UpdateButtonConfig {
                btn_id,
                name,
                tag,
                side,
                hw_key,
            } => {
                if self
                    .config
                    .update_button_config(&btn_id, &name, &tag, &side, &hw_key)
                    .is_ok()
                {
                    self.push_activity(
                        "SYSTEM",
                        format!("Updated button {btn_id}"),
                        format!("Key: {hw_key} | Tag: {tag}"),
                    );
                    self.callbacks.on_state_changed();
                }
            }
            EngineEvent::ResetHardwareKeysToDefaults => {
                if self.config.reset_hardware_keys_to_defaults().is_ok() {
                    self.push_activity(
                        "SYSTEM",
                        "Reset hardware keys to defaults",
                        "All buttons switched from F-keys to native default keys",
                    );
                    self.notify_osd(
                        "Hardware Keys Reset",
                        "All buttons reset to default keys (instead of F-keys)",
                        2500,
                    );
                    self.callbacks.on_state_changed();
                }
            }
            EngineEvent::SaveDiagramPoints(points) => {
                if self.config.save_diagram_points(&points).is_ok() {
                    self.push_activity(
                        "SYSTEM",
                        "Calibration saved",
                        format!("{} pin coordinates persisted", points.len()),
                    );
                    self.callbacks.on_state_changed();
                }
            }
            EngineEvent::AddProfile { name, target_exe } => {
                if let Ok(created) = self.config.add_profile(&name, &target_exe) {
                    if created {
                        self.push_activity("PROFILE", format!("Created profile '{name}'"), target_exe);
                        self.set_profile(&name);
                        self.injector.speak("Profile created");
                    }
                    self.callbacks.on_state_changed();
                }
            }
            EngineEvent::DeleteProfile(name) => {
                if let Ok(deleted) = self.config.delete_profile(&name) {
                    if deleted {
                        if self.current_profile == name {
                            let def = self.config.default_profile_name().to_string();
                            self.set_profile(&def);
                        }
                        self.push_activity("PROFILE", format!("Deleted profile '{name}'"), "");
                    }
                    self.callbacks.on_state_changed();
                }
            }
            EngineEvent::RenameProfile { old_name, new_name } => {
                if let Ok(renamed) = self.config.rename_profile(&old_name, &new_name) {
                    if renamed {
                        if self.current_profile == old_name {
                            self.current_profile = new_name.clone();
                        }
                        self.push_activity(
                            "PROFILE",
                            format!("Renamed '{old_name}' -> '{new_name}'"),
                            "",
                        );
                    }
                    self.callbacks.on_state_changed();
                }
            }
            EngineEvent::UpdateProfileMeta { name, meta } => {
                if self.config.update_profile_meta(&name, meta).is_ok() {
                    self.push_activity("PROFILE", format!("Updated metadata for '{name}'"), "");
                    self.callbacks.on_state_changed();
                }
            }
            EngineEvent::SetLockedProfile(name) => {
                self.config.locked_profile = name.clone();
                let _ = self.config.save_profile_config();
                if !name.is_empty() && self.config.has_profile(&name) {
                    self.set_profile(&name);
                }
                self.push_activity(
                    "PROFILE",
                    if name.is_empty() {
                        "Profile unlocked".to_string()
                    } else {
                        format!("Locked profile: {name}")
                    },
                    "",
                );
                self.callbacks.on_state_changed();
            }
            EngineEvent::UpdateGeneralSettings {
                game_key_delay_ms,
                use_interception,
                focus_mode,
                focus_delay_ms,
                mouse_image,
            } => {
                self.config.general.game_key_delay_ms = game_key_delay_ms;
                self.config.general.use_interception_driver = use_interception;
                self.config.general.focus_on_hover_mode = focus_mode;
                self.config.general.focus_on_hover_delay_ms = focus_delay_ms.clamp(0, 1000);
                self.config.general.mouse_image = mouse_image;
                let _ = self.config.save_general_settings();
                self.push_activity("SYSTEM", "General settings saved", "");
                self.callbacks.on_state_changed();
            }
            EngineEvent::UpdateAppSettings {
                notification_mode,
                mute_when_focused,
                pause_gpu_when_unfocused,
                snap_tap_enabled,
                snap_tap_mode,
                snap_tap_dwell_ms,
            } => {
                self.config.settings.notification_mode = notification_mode;
                self.config.settings.mute_when_focused = mute_when_focused;
                self.config.settings.pause_gpu_when_unfocused = pause_gpu_when_unfocused;
                self.config.settings.snap_tap_enabled = snap_tap_enabled;
                self.config.settings.snap_tap_mode = snap_tap_mode;
                self.config.settings.snap_tap_dwell_ms = snap_tap_dwell_ms;
                self.snap_tap.enabled = snap_tap_enabled;
                self.snap_tap.mode = snap_tap_mode;
                self.snap_tap.min_dwell = Duration::from_millis(snap_tap_dwell_ms);
                self.snap_tap.reset();
                let _ = self.config.save_app_settings();
                self.push_activity("SYSTEM", "Input & HUD settings saved", "");
                self.callbacks.on_state_changed();
            }
            EngineEvent::UpdateShortcuts(shortcuts) => {
                if self.config.save_shortcuts(shortcuts).unwrap_or(false) {
                    self.push_activity("SYSTEM", "Global shortcuts updated", "");
                    self.callbacks.on_state_changed();
                }
            }
            EngineEvent::SaveActionPreset(preset) => {
                let name = preset.name.clone();
                if self.config.save_action_preset(preset).is_ok() {
                    self.push_activity("MACRO", format!("Saved preset '{name}'"), "");
                    self.callbacks.on_state_changed();
                }
            }
            EngineEvent::DeleteActionPreset(id) => {
                if self.config.delete_action_preset(&id).is_ok() {
                    self.push_activity("MACRO", format!("Deleted preset '{id}'"), "");
                    self.callbacks.on_state_changed();
                }
            }
            EngineEvent::ExportConfigBackup(path) => {
                if let Some(parent) = path.parent() {
                    if !parent.as_os_str().is_empty() {
                        let _ = std::fs::create_dir_all(parent);
                    }
                }
                let fname = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("backup.ini")
                    .to_string();
                match std::fs::copy(&self.config.config_path, &path) {
                    Ok(_) => {
                        self.push_activity("SYSTEM", "Backup Exported", &fname);
                        self.notify_osd("Backup Exported", &fname, 3000);
                    }
                    Err(e) => {
                        let msg = format!("{e}");
                        self.push_activity("SYSTEM", "Backup Export Failed", &msg);
                        self.notify_osd("Backup Failed", &msg, 3500);
                    }
                }
                self.callbacks.on_state_changed();
            }
            EngineEvent::ImportConfigBackup(path) => {
                let fname = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("backup.ini")
                    .to_string();
                match AppConfig::load_from_file(&path) {
                    Ok(mut new_cfg) => {
                        if let Err(e) = std::fs::copy(&path, &self.config.config_path) {
                            let msg = format!("{e}");
                            self.push_activity("SYSTEM", "Backup Restore Failed", &msg);
                            self.notify_osd("Restore Failed", &msg, 3500);
                        } else {
                            new_cfg.config_path = self.config.config_path.clone();
                            self.stop_all_running_macros(false);
                            self.snap_tap.enabled = new_cfg.settings.snap_tap_enabled;
                            self.snap_tap.mode = new_cfg.settings.snap_tap_mode;
                            self.snap_tap.min_dwell =
                                Duration::from_millis(new_cfg.settings.snap_tap_dwell_ms);
                            let keep_prof = if new_cfg.has_profile(&self.current_profile) {
                                self.current_profile.clone()
                            } else {
                                new_cfg.default_profile_name().to_string()
                            };
                            self.config = new_cfg;
                            self.current_profile = keep_prof;
                            self.push_activity("SYSTEM", "Backup Restored", &fname);
                            self.notify_osd("Backup Restored", &fname, 3000);
                        }
                    }
                    Err(e) => {
                        let msg = format!("Invalid backup: {e}");
                        self.push_activity("SYSTEM", "Backup Restore Failed", &msg);
                        self.notify_osd("Restore Failed", &msg, 3500);
                    }
                }
                self.callbacks.on_state_changed();
            }
            EngineEvent::InjectVirtualKeyDelayed { hw_key, delay_secs } => {
                if let Some(target) = parse_key_name(&hw_key) {
                    let inj = self.injector.clone();
                    let key_label = hw_key.clone();
                    let cb = self.callbacks.clone();
                    self.push_activity(
                        "SYSTEM",
                        format!("Virtual Key Injector queued: {hw_key}"),
                        format!("Injecting in {delay_secs}s"),
                    );
                    self.notify_osd(
                        &format!("Injecting {hw_key}"),
                        &format!("Switch focus to OMM — firing in {delay_secs}s"),
                        (delay_secs.max(1) as u32) * 1000,
                    );
                    thread::spawn(move || {
                        thread::sleep(Duration::from_secs(delay_secs.min(10)));
                        match target {
                            KeyTarget::Wheel(d) => inj.wheel(d),
                            other => inj.key_tap(other, 60),
                        }
                        inj.beep(1050, 90);
                        cb.show_osd("Virtual Key Injected", &key_label, 2000);
                    });
                } else {
                    self.notify_osd("Invalid Key", &hw_key, 2500);
                }
                self.callbacks.on_state_changed();
            }
            EngineEvent::UpdateGameKeyDelay(ms) => {
                self.config.general.game_key_delay_ms = ms.min(200);
                let _ = self.config.save_general_settings();
                self.push_activity("SYSTEM", format!("Game Key Delay set to {} ms", self.config.general.game_key_delay_ms), "");
                self.callbacks.on_state_changed();
            }
            EngineEvent::SetSwitchOnHoverAll(enabled) => {
                self.config.general.switch_on_hover_all = enabled;
                let _ = self.config.save_general_settings();
                let msg = if enabled {
                    "ON — All profiles switch on hover"
                } else {
                    "OFF — Per-profile hover mode"
                };
                self.push_activity("SYSTEM", format!("Global Hover Override: {msg}"), "");
                self.notify_osd("Global Hover Switch", msg, 2200);
                self.callbacks.on_state_changed();
            }
            EngineEvent::SetStudioFocused(focused) => {
                self.is_studio_focused = focused;
                if focused && self.config.settings.mute_when_focused {
                    // Preserve currently pressed physical buttons so gaining focus doesn't drop live highlights.
                    let saved_phys = self.physical_button_states.clone();
                    self.stop_all_running_macros(false);
                    self.physical_button_states = saved_phys;
                }
            }
            EngineEvent::SetStudioRecording(recording) => {
                self.is_studio_recording = recording;
                if !recording {
                    self.pending_recorded_keys.clear();
                }
            }
            EngineEvent::StudioKeyCaptured { vk, is_down } => {
                if self.is_studio_recording || crate::hooks::is_studio_recording() {
                    self.pending_recorded_keys.push_back(StudioRecordedKey {
                        vk,
                        is_down,
                        at: Instant::now(),
                    });
                }
            }
            EngineEvent::ClearActivityLog => {
                self.activity_log.clear();
            }
            EngineEvent::Shutdown => {
                self.stop_all_running_macros(true);
                return false;
            }
        }
        true
    }

    pub fn tick(&mut self, now: Instant) -> bool {
        let mut changed = false;

        // 1. Wheel tilt auto-release (200ms after last pulse)
        let expired_tilts: Vec<(String, String)> = self
            .wheel_hold_states
            .iter()
            .filter(|(_, (_, last))| {
                now.saturating_duration_since(*last) >= Duration::from_millis(Self::WHEEL_TILT_RELEASE_MS)
            })
            .map(|(hw, (btn, _))| (hw.clone(), btn.clone()))
            .collect();
        if !expired_tilts.is_empty() {
            changed = true;
            for (hw, btn) in expired_tilts {
                self.wheel_hold_states.remove(&hw);
                self.dispatch_button(&btn, false);
            }
        }

        // 2. Quick Remap timeout & combo finalize
        let outcome = self.quick_remap.tick(
            now,
            &mut self.config,
            &self.current_profile,
            self.injector.as_ref(),
        );
        if !matches!(outcome, QuickRemapOutcome::None) {
            changed = true;
        }
        self.handle_quick_remap_outcome(outcome);
        changed
    }

    fn handle_quick_remap_outcome(&mut self, outcome: QuickRemapOutcome) {
        match outcome {
            QuickRemapOutcome::None => {}
            QuickRemapOutcome::Notify {
                title,
                subtitle,
                duration_ms,
            } => {
                self.notify_osd(&title, &subtitle, duration_ms);
            }
            QuickRemapOutcome::ShiftEngage {
                btn_id,
                layer,
                is_down,
            } => {
                if layer == Layer::GShift2 {
                    self.handle_shift2_modifier(&btn_id, is_down);
                } else {
                    self.handle_shift1_modifier(&btn_id, is_down);
                }
                if is_down {
                    self.notify_osd(
                        "B-Shift Layer Active",
                        "Step 1: Click the mouse button to remap on B-Shift layer (Esc to cancel)",
                        4000,
                    );
                } else if self.quick_remap.mode() == QuickRemapMode::WaitButton {
                    self.notify_osd(
                        "Quick Remap Active",
                        "Step 1: Click the mouse button you want to remap (Esc to cancel)",
                        4000,
                    );
                }
            }
            QuickRemapOutcome::Saved {
                title, subtitle, ..
            } => {
                self.release_all_shift_modifiers();
                self.notify_osd(&title, &subtitle, 3500);
                self.callbacks.on_state_changed();
            }
            QuickRemapOutcome::Cancelled { title, subtitle } => {
                self.release_all_shift_modifiers();
                self.notify_osd(&title, &subtitle, 2500);
                self.callbacks.on_state_changed();
            }
        }
    }

    fn release_all_shift_modifiers(&mut self) {
        self.shift_holders.clear();
        self.is_gshift1_active = false;
        self.is_gshift2_active = false;
    }

    pub fn handle_auto_switch(&mut self, profile: &str, reason: &str) {
        if !self.config.auto_switch_enabled || !self.config.locked_profile.is_empty() {
            return;
        }
        // Mid-hold guard: NEVER switch profiles while the user is holding any mouse button or macro!
        if !self.active_held_buttons.is_empty()
            || !self.physical_button_states.is_empty()
            || !self.active_sequences.is_empty()
        {
            return;
        }
        if profile != self.current_profile && self.config.has_profile(profile) {
            log::info!(
                "AutoSwitch: {reason} -> {profile} (was: {})",
                self.current_profile
            );
            self.push_activity(
                "PROFILE",
                format!("AutoSwitch -> {profile}"),
                reason.to_string(),
            );
            self.set_profile(profile);
        }
    }

    pub fn set_profile(&mut self, profile_name: &str) {
        if !self.config.has_profile(profile_name) {
            return;
        }
        self.stop_all_running_macros(false);
        self.snap_tap.reset();
        self.current_profile = profile_name.to_string();
        let desc = self
            .config
            .profile_metadata
            .get(profile_name)
            .map(|m| m.desc.clone())
            .unwrap_or_default();
        self.notify_osd(&format!("Profile: {profile_name}"), &desc, 2000);
        self.callbacks.on_state_changed();
    }

    pub fn cycle_profile(&mut self) {
        if self.config.profiles.is_empty() {
            return;
        }
        let next_idx = self
            .config
            .profiles
            .iter()
            .position(|p| p == &self.current_profile)
            .map(|i| (i + 1) % self.config.profiles.len())
            .unwrap_or(0);
        let next_name = self.config.profiles[next_idx].clone();
        self.set_profile(&next_name);
    }

    pub fn toggle_master_suspension(&mut self) {
        self.is_master_suspended = !self.is_master_suspended;
        if self.is_master_suspended {
            self.stop_all_running_macros(true);
            self.snap_tap.reset();
            self.quick_remap.reset();
            self.injector.speak("App stopped");
            self.notify_osd(
                "My Mouse My Choice: STOPPED",
                "All intercepts suspended",
                3000,
            );
        } else {
            self.injector.speak("App active");
            self.notify_osd(
                "My Mouse My Choice: ACTIVE",
                "Mouse intercepts and macros resumed",
                2500,
            );
        }
        self.callbacks.on_state_changed();
    }

    pub fn handle_wheel_tilt(&mut self, hw_key: &str) {
        if self.is_master_suspended {
            return;
        }
        let Some(btn_id) = self.config.resolve_button_id(hw_key) else {
            return;
        };
        let now = Instant::now();
        let key_lc = hw_key.to_ascii_lowercase();
        let is_new = !self.wheel_hold_states.contains_key(&key_lc);
        self.wheel_hold_states.insert(key_lc, (btn_id.clone(), now));
        if is_new {
            self.dispatch_button(&btn_id, true);
        }
    }

    pub fn handle_wheel(&mut self, dir: WheelDir) {
        if self.is_master_suspended {
            return;
        }
        let btn_id = match dir {
            WheelDir::Up => "WheelUp",
            WheelDir::Down => "WheelDown",
            WheelDir::Left => {
                self.handle_wheel_tilt("WheelLeft");
                return;
            }
            WheelDir::Right => {
                self.handle_wheel_tilt("WheelRight");
                return;
            }
        };
        let now = Instant::now();
        self.last_wheel_flash = Some((btn_id.to_string(), now));
        self.button_flash_at.insert(btn_id.to_string(), now);
        if self.config.settings.mute_when_focused && self.is_studio_focused {
            self.injector.wheel(dir);
            return;
        }
        let layer = self.current_layer();
        let mapping = self.config.get_button_mapping(&self.current_profile, btn_id);
        let act = mapping.for_layer(layer);
        let braced = format!("{{{btn_id}}}");
        if act.cmd.is_empty()
            || (act.action_type == ActionType::Default && act.cmd.eq_ignore_ascii_case(&braced))
            || (act.action_type == ActionType::Send && act.cmd.eq_ignore_ascii_case(&braced))
        {
            self.injector.wheel(dir);
            return;
        }
        self.execute_action_once(act);
    }

    pub fn handle_hw_key(&mut self, hw_key: &str, is_down: bool) {
        if self.is_master_suspended {
            return;
        }
        if hw_key.eq_ignore_ascii_case("LeftClick") && self.rapid_fire_enabled {
            self.handle_rapid_fire(is_down);
            return;
        }
        if let Some(btn_id) = self.config.resolve_button_id(hw_key) {
            self.dispatch_button(&btn_id, is_down);
        }
    }

    pub fn dispatch_button(&mut self, btn_id: &str, is_down: bool) {
        if self.is_master_suspended {
            return;
        }

        // Filter OS typematic auto-repeat for keyboard/F-key mapped mouse buttons
        if is_down {
            if matches!(btn_id, "LeftClick" | "RightClick") {
                self.deactivated_while_held.remove(btn_id);
            } else if self.physical_button_states.contains(btn_id) {
                return;
            }
            self.physical_button_states.insert(btn_id.to_string());
            self.button_flash_at.insert(btn_id.to_string(), Instant::now());
        } else {
            self.physical_button_states.remove(btn_id);
        }

        let mapping = self.config.get_button_mapping(&self.current_profile, btn_id);

        // 1. Handle button release
        if !is_down {
            if let Some(shift_layer) = self.shift_holders.remove(btn_id) {
                if shift_layer == Layer::GShift2 {
                    self.handle_shift2_modifier(btn_id, false);
                } else {
                    self.handle_shift1_modifier(btn_id, false);
                }
                return;
            }

            if let Some(prev_layer) = self.deactivated_while_held.remove(btn_id) {
                self.button_dispatched_layer.remove(btn_id);
                // Action was already released when the shift layer deactivated; suppress duplicate Up.
                let _ = prev_layer;
                return;
            }

            if let Some(disp_layer) = self.button_dispatched_layer.remove(btn_id) {
                self.execute_button_event(btn_id, disp_layer, false);
                return;
            }

            let layer = self.current_layer();
            self.execute_button_event(btn_id, layer, false);
            return;
        }

        // 2. Handle button press
        let is_shift_active = !self.shift_holders.is_empty() || self.is_gshift_active();
        let current_layer = self.current_layer();

        if is_shift_active && !self.shift_holders.contains_key(btn_id) {
            let act = mapping.for_layer(current_layer);
            if !act.is_shift_modifier() {
                if self.config.settings.mute_when_focused && self.is_studio_focused {
                    self.push_activity(
                        "BUTTON",
                        format!("Muted in Studio (Test Mode) — {btn_id}"),
                        format!("{} | {}", act.label, self.current_profile),
                    );
                    return;
                }
                self.push_activity(
                    "BUTTON",
                    format!("Press {btn_id}"),
                    format!("Layer: {} | {}", current_layer.display_name(), self.current_profile),
                );
                self.button_dispatched_layer
                    .insert(btn_id.to_string(), current_layer);
                self.execute_button_event(btn_id, current_layer, true);
                return;
            }
        }

        if let Some(shift_layer) = mapping.normal.shift_layer() {
            self.shift_holders.insert(btn_id.to_string(), shift_layer);
            self.push_activity(
                "SHIFT",
                format!("Hold {}", shift_layer.display_name()),
                format!("Trigger: {btn_id}"),
            );
            if shift_layer == Layer::GShift2 {
                self.handle_shift2_modifier(btn_id, true);
            } else {
                self.handle_shift1_modifier(btn_id, true);
            }
            return;
        }

        if self.config.settings.mute_when_focused && self.is_studio_focused {
            let act = mapping.for_layer(current_layer);
            self.push_activity(
                "BUTTON",
                format!("Muted in Studio (Test Mode) — {btn_id}"),
                format!("{} | {}", act.label, self.current_profile),
            );
            return;
        }

        self.push_activity(
            "BUTTON",
            format!("Press {btn_id}"),
            format!("Layer: {} | {}", current_layer.display_name(), self.current_profile),
        );
        self.button_dispatched_layer
            .insert(btn_id.to_string(), current_layer);
        self.execute_button_event(btn_id, current_layer, true);
    }

    fn handle_shift1_modifier(&mut self, _btn_id: &str, is_down: bool) {
        if is_down {
            self.is_gshift1_active = true;
        } else {
            self.is_gshift1_active = false;
            self.on_shift_layer_deactivated(Layer::GShift);
        }
    }

    fn handle_shift2_modifier(&mut self, _btn_id: &str, is_down: bool) {
        if is_down {
            self.is_gshift2_active = true;
        } else {
            self.is_gshift2_active = false;
            self.on_shift_layer_deactivated(Layer::GShift2);
        }
    }

    fn on_shift_layer_deactivated(&mut self, layer: Layer) {
        // 1. Find all buttons dispatched on this shift layer
        let to_release: Vec<(String, Layer)> = self
            .button_dispatched_layer
            .iter()
            .filter(|(_, disp)| **disp == layer)
            .map(|(btn, disp)| (btn.clone(), *disp))
            .collect();

        for (btn_id, disp_layer) in to_release {
            self.button_dispatched_layer.remove(&btn_id);
            let is_still_held = self.physical_button_states.contains(&btn_id);
            if is_still_held {
                self.deactivated_while_held
                    .insert(btn_id.clone(), disp_layer);
            }
            self.execute_button_event(&btn_id, disp_layer, false);
        }

        // 2. Finish any active sequences
        let seq_btns: Vec<String> = self.active_sequences.keys().cloned().collect();
        for btn_id in seq_btns {
            self.finish_sequence(&btn_id, None);
        }

        // 3. Stop hold timers if no shift layer remains active
        if !self.is_gshift_active() {
            let hold_btns: Vec<String> = self.active_hold_workers.keys().cloned().collect();
            for btn_id in hold_btns {
                self.stop_hold(&btn_id);
            }
        }

        // 4. Failsafe modifier unstick (NEVER unstick modifiers held by active buttons)
        self.unstick_orphan_modifiers(false);
    }

    fn execute_button_event(&mut self, btn_id: &str, layer: Layer, is_down: bool) {
        let mapping = self.config.get_button_mapping(&self.current_profile, btn_id);
        let act = mapping.for_layer(layer).clone();

        if is_down {
            if self.active_toggle_workers.contains_key(btn_id) {
                self.stop_toggle(btn_id);
                return;
            }
            match act.play_type {
                PlayType::NoRepeat => self.execute_action_down(&act, btn_id),
                PlayType::RepeatWhileHolding => self.start_hold(btn_id, act),
                PlayType::Toggle => self.start_toggle(btn_id, act),
                PlayType::Sequence => self.start_sequence(btn_id, act),
            }
        } else {
            match act.play_type {
                PlayType::NoRepeat => self.execute_action_up(btn_id),
                PlayType::RepeatWhileHolding => self.stop_hold(btn_id),
                PlayType::Toggle => {} // Toggle stops on second press
                PlayType::Sequence => self.finish_sequence(btn_id, Some(&act)),
            }
        }
    }

    fn execute_action_down(&mut self, act: &ActionDef, btn_id: &str) {
        if act.action_type == ActionType::Special && act.cmd == "DpiShift" {
            self.dpi_shift_holders.insert(btn_id.to_string());
            if let Some(ref htx) = self.hidpp_cmd_tx {
                let _ = htx.send(HidppCommand::SetDpiShift { active: true });
            }
            return;
        }
        // In Native HID++ Host Mode, preserve default hardware behavior for DPI / Profile buttons
        // when the user left them on `Default` (empty command).
        if act.action_type == ActionType::Default
            && act.cmd.is_empty()
            && self.hidpp_status.connected
            && self.hidpp_status.host_mode
        {
            match btn_id {
                "G8" => {
                    self.step_hidpp_dpi(1);
                    return;
                }
                "G7" => {
                    self.step_hidpp_dpi(-1);
                    return;
                }
                "DpiShift" => {
                    self.dpi_shift_holders.insert(btn_id.to_string());
                    if let Some(ref htx) = self.hidpp_cmd_tx {
                        let _ = htx.send(HidppCommand::SetDpiShift { active: true });
                    }
                    return;
                }
                "ProfileCycle" => {
                    self.cycle_profile();
                    return;
                }
                _ => {}
            }
        }
        if act.action_type == ActionType::Text && !act.cmd.is_empty() {
            self.injector.send_text(&act.cmd);
            return;
        }
        if matches!(act.action_type, ActionType::Send | ActionType::Default) && !act.cmd.is_empty() {
            match parse_ahk_command(&act.cmd) {
                ParsedCommand::HoldKey(target) => {
                    self.injector.key_down(target);
                    let repeat_cancel = if target.is_keyboard_key() {
                        let cancel = Arc::new(AtomicBool::new(false));
                        let cancel_bg = cancel.clone();
                        let inj = self.injector.clone();
                        let initial = self.typematic_initial_delay;
                        let interval = self.typematic_repeat_interval;
                        thread::spawn(move || {
                            if sleep_cancellable(initial, &cancel_bg) {
                                return;
                            }
                            while !cancel_bg.load(Ordering::Acquire) {
                                inj.key_down(target);
                                if sleep_cancellable(interval, &cancel_bg) {
                                    break;
                                }
                            }
                        });
                        Some(cancel)
                    } else {
                        None
                    };
                    self.active_held_buttons.insert(
                        btn_id.to_string(),
                        HeldButtonState {
                            release_targets: vec![target],
                            pressed_at: Instant::now(),
                            repeat_cancel,
                        },
                    );
                    return;
                }
                ParsedCommand::HoldChord { modifiers, keys } => {
                    let mut release_targets = Vec::with_capacity(modifiers.len() + keys.len());
                    for m in &modifiers {
                        self.injector.key_down(*m);
                    }
                    for k in &keys {
                        self.injector.key_down(*k);
                    }
                    // Release keys first, then modifiers in reverse order
                    for k in keys.iter().rev() {
                        release_targets.push(*k);
                    }
                    for m in modifiers.iter().rev() {
                        release_targets.push(*m);
                    }
                    self.active_held_buttons.insert(
                        btn_id.to_string(),
                        HeldButtonState {
                            release_targets,
                            pressed_at: Instant::now(),
                            repeat_cancel: None,
                        },
                    );
                    return;
                }
                _ => {}
            }
        }
        self.execute_action_once(act);
    }

    fn execute_action_up(&mut self, btn_id: &str) {
        if self.dpi_shift_holders.remove(btn_id) && self.dpi_shift_holders.is_empty() {
            if let Some(ref htx) = self.hidpp_cmd_tx {
                let _ = htx.send(HidppCommand::SetDpiShift { active: false });
            }
        }
        let Some(state) = self.active_held_buttons.remove(btn_id) else {
            return;
        };
        if let Some(cancel) = state.repeat_cancel {
            cancel.store(true, Ordering::Release);
        }
        let min_hold = Duration::from_millis(self.config.general.game_key_delay_ms);
        let elapsed = state.pressed_at.elapsed();
        if min_hold > elapsed {
            thread::sleep(min_hold - elapsed);
        }
        for target in state.release_targets {
            self.injector.key_up(target);
        }
    }

    fn step_hidpp_dpi(&mut self, delta: i8) {
        if let Some(ref htx) = self.hidpp_cmd_tx {
            let _ = htx.send(HidppCommand::StepDpi { delta });
            // Predict next stage for instant OSD feedback
            if let Some(ref prof) = self.hidpp_status.onboard_profile {
                let valid: Vec<(usize, u16)> = prof
                    .dpi_stages
                    .iter()
                    .enumerate()
                    .filter(|(_, &d)| d >= 100)
                    .map(|(i, &d)| (i, d))
                    .collect();
                if !valid.is_empty() {
                    let cur_idx = self
                        .hidpp_status
                        .active_dpi_idx
                        .unwrap_or(prof.default_dpi_idx) as usize;
                    let pos = valid.iter().position(|(i, _)| *i == cur_idx).unwrap_or(0);
                    let next_pos = if delta > 0 {
                        (pos + 1).min(valid.len() - 1)
                    } else if delta < 0 {
                        pos.saturating_sub(1)
                    } else {
                        (pos + 1) % valid.len()
                    };
                    let (stage_idx, next_dpi) = valid[next_pos];
                    self.notify_osd(
                        &format!("DPI: {next_dpi}"),
                        &format!("Stage {} of {}", stage_idx + 1, valid.len()),
                        1400,
                    );
                }
            }
        }
    }

    fn execute_action_once(&mut self, act: &ActionDef) {
        if act.action_type == ActionType::Special {
            match act.cmd.as_str() {
                "CycleProfile" => self.cycle_profile(),
                "ToggleRapidFire" => self.toggle_rapid_fire(),
                "DpiUp" => self.step_hidpp_dpi(1),
                "DpiDown" => self.step_hidpp_dpi(-1),
                "DpiCycle" => self.step_hidpp_dpi(0),
                _ => {}
            }
            return;
        }
        execute_action_once_with(
            act,
            self.config.general.game_key_delay_ms,
            self.injector.as_ref(),
        );
    }

    fn start_hold(&mut self, btn_id: &str, act: ActionDef) {
        self.stop_hold(btn_id);
        let interval = Duration::from_millis(act.repeat_interval_ms.max(1));
        let delay = self.config.general.game_key_delay_ms;
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_bg = cancel.clone();
        let inj = self.injector.clone();

        self.active_hold_workers
            .insert(btn_id.to_string(), RepeatWorker { cancel });

        thread::spawn(move || {
            while !cancel_bg.load(Ordering::Acquire) {
                execute_action_once_with(&act, delay, inj.as_ref());
                if sleep_cancellable(interval, &cancel_bg) {
                    break;
                }
            }
        });
    }

    fn stop_hold(&mut self, btn_id: &str) {
        if let Some(worker) = self.active_hold_workers.remove(btn_id) {
            worker.cancel.store(true, Ordering::Release);
        }
    }

    fn start_toggle(&mut self, btn_id: &str, act: ActionDef) {
        self.stop_toggle(btn_id);
        let interval = Duration::from_millis(act.repeat_interval_ms.max(1));
        let delay = self.config.general.game_key_delay_ms;
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_bg = cancel.clone();
        let inj = self.injector.clone();
        let label = act.label.clone();

        self.active_toggle_workers
            .insert(btn_id.to_string(), RepeatWorker { cancel });

        thread::spawn(move || {
            while !cancel_bg.load(Ordering::Acquire) {
                execute_action_once_with(&act, delay, inj.as_ref());
                if sleep_cancellable(interval, &cancel_bg) {
                    break;
                }
            }
        });

        self.notify_osd("Toggle: RUNNING", &label, 2000);
        self.injector.beep(1200, 60);
    }

    fn stop_toggle(&mut self, btn_id: &str) {
        if let Some(worker) = self.active_toggle_workers.remove(btn_id) {
            worker.cancel.store(true, Ordering::Release);
            self.notify_osd("Toggle: STOPPED", "Idle", 1500);
            self.injector.beep(700, 60);
        }
    }

    fn start_sequence(&mut self, btn_id: &str, act: ActionDef) {
        self.next_seq_token += 1;
        let token = self.next_seq_token;
        let token_ref = self
            .sequence_tokens
            .entry(btn_id.to_string())
            .or_insert_with(|| Arc::new(AtomicU64::new(0)))
            .clone();
        token_ref.store(token, Ordering::Release);

        let press_steps = act.seq_press.clone();
        let hold_steps = act.seq_hold.clone();
        let interval = Duration::from_millis(act.repeat_interval_ms.max(1));
        let inj = self.injector.clone();
        let token_bg = token_ref.clone();

        self.active_sequences.insert(
            btn_id.to_string(),
            SequenceWorker {
                token,
                token_ref,
                action: act,
            },
        );

        thread::spawn(move || {
            if !press_steps.is_empty() {
                play_steps(&press_steps, Some((&token_bg, token)), false, inj.as_ref());
            }
            if !hold_steps.is_empty() {
                while token_bg.load(Ordering::Acquire) == token {
                    play_steps(&hold_steps, Some((&token_bg, token)), false, inj.as_ref());
                    if sleep_until_token_changes(interval, &token_bg, token) {
                        break;
                    }
                }
            }
        });
    }

    fn finish_sequence(&mut self, btn_id: &str, fallback_act: Option<&ActionDef>) {
        let mut release_steps: Vec<MacroStep> = Vec::new();
        if let Some(worker) = self.active_sequences.remove(btn_id) {
            // Invalidate token immediately so running worker exits on next check/sleep slice
            worker.token_ref.compare_exchange(
                worker.token,
                0,
                Ordering::AcqRel,
                Ordering::Acquire,
            ).ok();
            release_steps = worker.action.seq_release;
        }
        if release_steps.is_empty() {
            if let Some(act) = fallback_act {
                release_steps = act.seq_release.clone();
            }
        }
        if !release_steps.is_empty() {
            let inj = self.injector.clone();
            play_steps(&release_steps, None, true, inj.as_ref());
        }
        self.unstick_orphan_modifiers(false);
    }

    pub fn toggle_rapid_fire(&mut self) {
        self.rapid_fire_enabled = !self.rapid_fire_enabled;
        if !self.rapid_fire_enabled {
            self.handle_rapid_fire(false);
        }
        let cps = 1000 / self.rapid_fire_interval_ms.max(1);
        let msg = if self.rapid_fire_enabled {
            format!("ENABLED ({cps} CPS)")
        } else {
            "DISABLED".to_string()
        };
        self.notify_osd(&format!("Rapid Fire: {msg}"), "Left click while holding", 2000);
        self.injector
            .beep(if self.rapid_fire_enabled { 1100 } else { 650 }, 100);
        self.callbacks.on_state_changed();
    }

    fn handle_rapid_fire(&mut self, is_down: bool) {
        if is_down {
            if self.rapid_fire_cancel.is_some() {
                return;
            }
            let cancel = Arc::new(AtomicBool::new(false));
            let cancel_bg = cancel.clone();
            let inj = self.injector.clone();
            let interval = Duration::from_millis(self.rapid_fire_interval_ms.max(1));
            self.rapid_fire_cancel = Some(cancel);
            thread::spawn(move || {
                while !cancel_bg.load(Ordering::Acquire) {
                    inj.key_tap(KeyTarget::Mouse(MouseButton::Left), 5);
                    if sleep_cancellable(interval, &cancel_bg) {
                        break;
                    }
                }
            });
        } else if let Some(cancel) = self.rapid_fire_cancel.take() {
            cancel.store(true, Ordering::Release);
        }
    }

    pub fn is_modifier_held_by_active_button(&self, mod_group: &str) -> bool {
        let group = mod_group.to_ascii_lowercase();
        for state in self.active_held_buttons.values() {
            for target in &state.release_targets {
                if target.modifier_group() == Some(group.as_str()) {
                    return true;
                }
            }
        }
        for btn_id in &self.physical_button_states {
            let layer = self
                .button_dispatched_layer
                .get(btn_id)
                .copied()
                .unwrap_or_else(|| self.current_layer());
            let act = self
                .config
                .get_button_mapping(&self.current_profile, btn_id);
            let cmd_lc = act.for_layer(layer).cmd.to_ascii_lowercase();
            let matches = match group.as_str() {
                "ctrl" => cmd_lc.contains("ctrl") || cmd_lc.contains("control") || cmd_lc.contains('^'),
                "shift" => cmd_lc.contains("shift") || cmd_lc.contains('+'),
                "alt" => cmd_lc.contains("alt") || cmd_lc.contains('!'),
                "win" => cmd_lc.contains("win") || cmd_lc.contains('#'),
                "lbutton" | "rbutton" | "mbutton" => cmd_lc.contains(&group),
                _ => false,
            };
            if matches {
                return true;
            }
        }
        false
    }

    fn unstick_orphan_modifiers(&self, force: bool) {
        let checks = [
            ("ctrl", ctrl_key()),
            ("shift", shift_key()),
            ("alt", alt_key()),
            ("win", lwin_key()),
            ("lbutton", KeyTarget::Mouse(MouseButton::Left)),
            ("rbutton", KeyTarget::Mouse(MouseButton::Right)),
            ("mbutton", KeyTarget::Mouse(MouseButton::Middle)),
        ];
        for (group, target) in checks {
            if !force && self.is_modifier_held_by_active_button(group) {
                continue;
            }
            if !self.injector.is_key_physically_down(target)
                && self.injector.is_key_logically_down(target)
            {
                self.injector.key_up(target);
            }
        }
    }

    pub fn stop_all_running_macros(&mut self, force_unstick_modifiers: bool) {
        // 0. Release any active DPI Shift hold
        if !self.dpi_shift_holders.is_empty() {
            self.dpi_shift_holders.clear();
            if let Some(ref htx) = self.hidpp_cmd_tx {
                let _ = htx.send(HidppCommand::SetDpiShift { active: false });
            }
        }

        // 1. Cancel rapid fire
        self.handle_rapid_fire(false);

        // 2. Stop hold & toggle workers
        for worker in self.active_hold_workers.drain().map(|(_, w)| w) {
            worker.cancel.store(true, Ordering::Release);
        }
        for worker in self.active_toggle_workers.drain().map(|(_, w)| w) {
            worker.cancel.store(true, Ordering::Release);
        }

        // 3. Invalidate and release active sequences
        let seqs: Vec<(String, SequenceWorker)> = self.active_sequences.drain().collect();
        for (_, worker) in seqs {
            worker.token_ref.store(0, Ordering::Release);
            if !worker.action.seq_release.is_empty() {
                play_steps(&worker.action.seq_release, None, true, self.injector.as_ref());
            }
        }

        // 4. Release all held buttons & cancel typematic repeat timers
        let held: Vec<HeldButtonState> = self.active_held_buttons.drain().map(|(_, s)| s).collect();
        for state in held {
            if let Some(cancel) = state.repeat_cancel {
                cancel.store(true, Ordering::Release);
            }
            for target in state.release_targets {
                self.injector.key_up(target);
            }
        }

        // 5. Clear wheel tilt states
        self.wheel_hold_states.clear();

        // 6. Unstick orphan modifiers
        self.unstick_orphan_modifiers(force_unstick_modifiers);

        // 7. Reset tracking maps
        self.physical_button_states.clear();
        self.shift_holders.clear();
        self.is_gshift1_active = false;
        self.is_gshift2_active = false;
        self.button_dispatched_layer.clear();
        self.deactivated_while_held.clear();
    }

    pub fn emergency_unstick(&mut self) {
        self.stop_all_running_macros(true);
        for target in [
            ctrl_key(),
            shift_key(),
            alt_key(),
            lwin_key(),
            KeyTarget::Mouse(MouseButton::Left),
            KeyTarget::Mouse(MouseButton::Right),
            KeyTarget::Mouse(MouseButton::Middle),
        ] {
            self.injector.key_up(target);
        }
        self.notify_osd("Keys Released", "All stuck keys & macros cleared", 2000);
    }
}

fn execute_action_once_with(
    act: &ActionDef,
    game_key_delay_ms: u64,
    injector: &dyn InputInjector,
) {
    match act.action_type {
        ActionType::Text => {
            if !act.cmd.is_empty() {
                injector.send_text(&act.cmd);
            }
        }
        ActionType::Send | ActionType::Default => match parse_ahk_command(&act.cmd) {
            ParsedCommand::Empty => {}
            ParsedCommand::HoldKey(target) => {
                injector.key_tap(target, game_key_delay_ms);
            }
            ParsedCommand::HoldChord { modifiers, keys } => {
                for m in &modifiers {
                    injector.key_down(*m);
                }
                for k in &keys {
                    injector.key_down(*k);
                }
                if game_key_delay_ms > 0 {
                    thread::sleep(Duration::from_millis(game_key_delay_ms));
                }
                for k in keys.iter().rev() {
                    injector.key_up(*k);
                }
                for m in modifiers.iter().rev() {
                    injector.key_up(*m);
                }
            }
            ParsedCommand::OneShotRepeat { key, count } => {
                for i in 0..count {
                    match key {
                        KeyTarget::Wheel(d) => injector.wheel(d),
                        other => injector.key_tap(other, 15),
                    }
                    if i + 1 < count {
                        thread::sleep(Duration::from_millis(if key.is_mouse_button() {
                            50
                        } else {
                            10
                        }));
                    }
                }
            }
            ParsedCommand::KeySequence(seq) => {
                for item in seq {
                    match item {
                        KeyAction::Down(k) => injector.key_down(k),
                        KeyAction::Up(k) => injector.key_up(k),
                        KeyAction::Tap(k) => injector.key_tap(k, game_key_delay_ms),
                    }
                }
            }
        },
        ActionType::Macro => {
            if !act.steps.is_empty() {
                play_steps(&act.steps, None, false, injector);
            }
        }
        ActionType::Special => {}
    }
}

fn play_steps(
    steps: &[MacroStep],
    token_guard: Option<(&AtomicU64, u64)>,
    is_release: bool,
    injector: &dyn InputInjector,
) {
    let total = steps.len();
    for (idx, step) in steps.iter().enumerate() {
        if let Some((tok_ref, expected)) = token_guard {
            if tok_ref.load(Ordering::Acquire) != expected {
                return;
            }
        }
        if step.key.eq_ignore_ascii_case("DoubleClick") {
            injector.key_tap(KeyTarget::Mouse(MouseButton::Left), 15);
            thread::sleep(Duration::from_millis(50));
            injector.key_tap(KeyTarget::Mouse(MouseButton::Left), 15);
            continue;
        }
        if step.key.eq_ignore_ascii_case("TripleClick") {
            for i in 0..3 {
                injector.key_tap(KeyTarget::Mouse(MouseButton::Left), 15);
                if i < 2 {
                    thread::sleep(Duration::from_millis(50));
                }
            }
            continue;
        }
        if let Some(target) = parse_key_name(&step.key) {
            match step.action {
                StepAction::Down => injector.key_down(target),
                StepAction::Up => injector.key_up(target),
            }
        }
        if idx + 1 < total && step.delay_ms > 0 {
            let sleep_ms = if is_release {
                step.delay_ms.min(30)
            } else {
                step.delay_ms
            };
            if sleep_ms > 0 {
                let dur = Duration::from_millis(sleep_ms);
                if let Some((tok_ref, expected)) = token_guard {
                    if sleep_until_token_changes(dur, tok_ref, expected) {
                        return;
                    }
                } else {
                    thread::sleep(dur);
                }
            }
        }
    }
}

fn sleep_cancellable(duration: Duration, cancel: &AtomicBool) -> bool {
    let deadline = Instant::now() + duration;
    while Instant::now() < deadline {
        if cancel.load(Ordering::Acquire) {
            return true;
        }
        let rem = deadline.saturating_duration_since(Instant::now());
        thread::sleep(rem.min(Duration::from_millis(5)));
    }
    cancel.load(Ordering::Acquire)
}

fn sleep_until_token_changes(duration: Duration, token_ref: &AtomicU64, expected: u64) -> bool {
    let deadline = Instant::now() + duration;
    while Instant::now() < deadline {
        if token_ref.load(Ordering::Acquire) != expected {
            return true;
        }
        let rem = deadline.saturating_duration_since(Instant::now());
        thread::sleep(rem.min(Duration::from_millis(5)));
    }
    token_ref.load(Ordering::Acquire) != expected
}
