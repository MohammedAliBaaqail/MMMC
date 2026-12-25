use crate::config::{ActionDef, AppConfig, Layer, ShortcutId};
use crate::injector::InputInjector;
use crate::keys::{parse_key_name, vk_to_normalized_name, KeyTarget, MouseButton, ParsedShortcut};
use std::collections::HashSet;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuickRemapMode {
    Idle,
    WaitButton,
    WaitKey,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapturedCombo {
    pub cmd: String,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuickRemapOutcome {
    None,
    Notify {
        title: String,
        subtitle: String,
        duration_ms: u32,
    },
    ShiftEngage {
        btn_id: String,
        layer: Layer,
        is_down: bool,
    },
    Saved {
        profile: String,
        btn_id: String,
        layer: Layer,
        action: ActionDef,
        title: String,
        subtitle: String,
    },
    Cancelled {
        title: String,
        subtitle: String,
    },
}

/// 3-step live system-wide mouse button remapper.
/// Port of lib/QuickRemap.ahk with full B-Shift layer awareness.
pub struct QuickRemap {
    mode: QuickRemapMode,
    target_button: String,
    target_display_name: String,
    target_layer: Layer,
    holding_shift_button: Option<String>,
    phys_buttons_down: HashSet<String>,

    keys_down: HashSet<String>,
    modifiers: HashSet<String>,
    combo_keys: Vec<String>,
    captured: Option<CapturedCombo>,

    timeout_at: Option<Instant>,
    finalize_at: Option<Instant>,
    sound_enabled: bool,
}

impl QuickRemap {
    const TIMEOUT: Duration = Duration::from_secs(10);
    const FINALIZE_DEBOUNCE: Duration = Duration::from_millis(200);
    const FINALIZE_MOUSE_DEBOUNCE: Duration = Duration::from_millis(250);

    pub fn new() -> Self {
        Self {
            mode: QuickRemapMode::Idle,
            target_button: String::new(),
            target_display_name: String::new(),
            target_layer: Layer::Normal,
            holding_shift_button: None,
            phys_buttons_down: HashSet::new(),
            keys_down: HashSet::new(),
            modifiers: HashSet::new(),
            combo_keys: Vec::new(),
            captured: None,
            timeout_at: None,
            finalize_at: None,
            sound_enabled: true,
        }
    }

    pub fn set_sound_enabled(&mut self, enabled: bool) {
        self.sound_enabled = enabled;
    }

    pub fn mode(&self) -> QuickRemapMode {
        self.mode
    }

    pub fn is_active(&self) -> bool {
        self.mode != QuickRemapMode::Idle
    }

    pub fn start(&mut self, current_layer: Layer, now: Instant, injector: &dyn InputInjector) -> QuickRemapOutcome {
        if self.is_active() {
            return self.cancel(injector);
        }
        self.mode = QuickRemapMode::WaitButton;
        self.target_button.clear();
        self.target_display_name.clear();
        self.target_layer = current_layer;
        self.holding_shift_button = None;
        self.phys_buttons_down.clear();
        self.keys_down.clear();
        self.modifiers.clear();
        self.combo_keys.clear();
        self.captured = None;
        self.finalize_at = None;
        self.timeout_at = Some(now + Self::TIMEOUT);

        self.play_step1(injector);
        QuickRemapOutcome::Notify {
            title: "Quick Remap Active".to_string(),
            subtitle: "Step 1: Click the mouse button you want to remap (Esc to cancel)".to_string(),
            duration_ms: 6000,
        }
    }

    pub fn cancel(&mut self, injector: &dyn InputInjector) -> QuickRemapOutcome {
        if !self.is_active() {
            return QuickRemapOutcome::None;
        }
        self.reset();
        self.play_cancel(injector);
        QuickRemapOutcome::Cancelled {
            title: "Quick Remap Cancelled".to_string(),
            subtitle: "No changes were made.".to_string(),
        }
    }

    pub fn on_mouse_button(
        &mut self,
        raw_btn_id: &str,
        is_down: bool,
        now: Instant,
        config: &AppConfig,
        current_profile: &str,
        active_layer: Layer,
        injector: &dyn InputInjector,
    ) -> QuickRemapOutcome {
        match self.mode {
            QuickRemapMode::Idle => QuickRemapOutcome::None,
            QuickRemapMode::WaitButton => {
                let btn_id = config
                    .resolve_button_id(raw_btn_id)
                    .unwrap_or_else(|| raw_btn_id.to_string());

                if is_down {
                    if self.phys_buttons_down.contains(&btn_id) {
                        return QuickRemapOutcome::None;
                    }
                    self.phys_buttons_down.insert(btn_id.clone());
                } else {
                    self.phys_buttons_down.remove(&btn_id);
                }

                // Check if this button is a B-Shift modifier on Normal layer
                let mapping = config.get_button_mapping(current_profile, &btn_id);
                let is_another_shift_held = self
                    .holding_shift_button
                    .as_deref()
                    .is_some_and(|b| b != btn_id);
                if !is_another_shift_held {
                    if let Some(shift_layer) = mapping.normal.shift_layer() {
                        if is_down {
                            if self.holding_shift_button.as_deref() == Some(btn_id.as_str()) {
                                return QuickRemapOutcome::None;
                            }
                            self.holding_shift_button = Some(btn_id.clone());
                            self.target_layer = shift_layer;
                            self.timeout_at = Some(now + Self::TIMEOUT);
                            if self.sound_enabled {
                                injector.beep(1200, 60);
                            }
                            return QuickRemapOutcome::ShiftEngage {
                                btn_id,
                                layer: shift_layer,
                                is_down: true,
                            };
                        } else {
                            if self.holding_shift_button.as_deref() == Some(btn_id.as_str()) {
                                self.holding_shift_button = None;
                            }
                            if self.mode == QuickRemapMode::WaitButton {
                                self.target_layer = Layer::Normal;
                            }
                            return QuickRemapOutcome::ShiftEngage {
                                btn_id,
                                layer: shift_layer,
                                is_down: false,
                            };
                        }
                    }
                }

                if !is_down {
                    return QuickRemapOutcome::None;
                }

                let phys_shift = injector.is_key_physically_down(KeyTarget::Keyboard(crate::keys::vk_from_u16(0xA0)))
                    || injector.is_key_physically_down(KeyTarget::Keyboard(crate::keys::vk_from_u16(0xA1)));

                let target_layer = if self.target_layer == Layer::GShift2 || active_layer == Layer::GShift2 {
                    Layer::GShift2
                } else if phys_shift || self.target_layer == Layer::GShift || active_layer == Layer::GShift {
                    Layer::GShift
                } else {
                    Layer::Normal
                };

                // Guard: LeftClick/RightClick cannot be remapped on Normal layer
                if matches!(btn_id.as_str(), "LeftClick" | "RightClick") && target_layer == Layer::Normal {
                    if self.sound_enabled {
                        injector.beep(650, 100);
                    }
                    self.reset();
                    return QuickRemapOutcome::Cancelled {
                        title: "B-Shift Required".to_string(),
                        subtitle: "Left/Right click cannot be remapped on Normal layer. Hold Shift or B-Shift + Click.".to_string(),
                    };
                }

                self.target_button = btn_id.clone();
                self.target_layer = target_layer;
                let base_name = config.button_display_name(&btn_id);
                self.target_display_name = if target_layer != Layer::Normal {
                    format!("B-Shift + {base_name}")
                } else {
                    base_name
                };
                self.mode = QuickRemapMode::WaitKey;
                self.keys_down.clear();
                self.modifiers.clear();
                self.combo_keys.clear();
                self.captured = None;
                self.finalize_at = None;
                self.timeout_at = Some(now + Self::TIMEOUT);

                self.play_step2(injector);
                let bshift_disp = crate::config::GlobalShortcutsConfig::format_display(
                    &config.shortcuts.quick_remap_bshift,
                );
                QuickRemapOutcome::Notify {
                    title: format!("Target: {}", self.target_display_name),
                    subtitle: format!("Step 2: Press key/combo, or {bshift_disp} for B-Shift (Esc to cancel)"),
                    duration_ms: 6000,
                }
            }
            QuickRemapMode::WaitKey => {
                if !is_down {
                    return QuickRemapOutcome::None;
                }
                let mouse_key = match raw_btn_id {
                    "LeftClick" | "LButton" => "LButton",
                    "RightClick" | "RButton" => "RButton",
                    "Middle" | "MButton" => "MButton",
                    "Back" | "XButton1" => "XButton1",
                    "Forward" | "XButton2" => "XButton2",
                    _ => return QuickRemapOutcome::None,
                };
                // Ignore mouse buttons acting as B-Shift modifiers
                let logical_btn = crate::config::resolve_key_alias(mouse_key);
                if config
                    .get_button_mapping(current_profile, logical_btn)
                    .normal
                    .is_shift_modifier()
                {
                    return QuickRemapOutcome::None;
                }
                self.timeout_at = Some(now + Self::TIMEOUT);
                self.finalize_at = Some(now + Self::FINALIZE_MOUSE_DEBOUNCE);
                if !self.combo_keys.iter().any(|k| k == mouse_key) {
                    self.combo_keys.push(mouse_key.to_string());
                }
                let combo = build_single_combo(&self.modifiers, &self.combo_keys);
                let label = combo.label.clone();
                self.captured = Some(combo);
                if !label.is_empty() {
                    QuickRemapOutcome::Notify {
                        title: format!("Recording: {label}"),
                        subtitle: format!("Release keys to apply to {}", self.target_display_name),
                        duration_ms: 4000,
                    }
                } else {
                    QuickRemapOutcome::None
                }
            }
        }
    }

    pub fn on_key(
        &mut self,
        vk: u16,
        is_down: bool,
        now: Instant,
        config: &mut AppConfig,
        current_profile: &str,
        injector: &dyn InputInjector,
    ) -> QuickRemapOutcome {
        if self.mode == QuickRemapMode::WaitButton {
            if vk == 0x1B && is_down {
                return self.cancel(injector);
            }
            return QuickRemapOutcome::None;
        }
        if self.mode != QuickRemapMode::WaitKey {
            return QuickRemapOutcome::None;
        }
        let Some(k_name) = vk_to_normalized_name(vk) else {
            return QuickRemapOutcome::None;
        };

        // Ignore mouse hardware F-keys (F13-F24) and mapped hardware keys
        if is_f13_to_f24(&k_name) || config.hw_key_to_button.contains_key(&k_name) {
            return QuickRemapOutcome::None;
        }

        if is_down {
            self.timeout_at = Some(now + Self::TIMEOUT);
            self.finalize_at = None;

            if k_name == "Escape"
                && self.keys_down.is_empty()
                && self.modifiers.is_empty()
                && self.combo_keys.is_empty()
            {
                return self.cancel(injector);
            }

            self.keys_down.insert(k_name.clone());
            if matches!(k_name.as_str(), "Ctrl" | "Alt" | "Shift" | "Win") {
                self.modifiers.insert(k_name.clone());
            } else if !self.combo_keys.iter().any(|k| k == &k_name) {
                self.combo_keys.push(k_name.clone());
            }

            // Sync physical modifier states
            if injector.is_key_physically_down(KeyTarget::Keyboard(crate::keys::vk_from_u16(0xA2)))
                || injector.is_key_physically_down(KeyTarget::Keyboard(crate::keys::vk_from_u16(0xA3)))
            {
                self.modifiers.insert("Ctrl".to_string());
            }
            if injector.is_key_physically_down(KeyTarget::Keyboard(crate::keys::vk_from_u16(0xA4)))
                || injector.is_key_physically_down(KeyTarget::Keyboard(crate::keys::vk_from_u16(0xA5)))
            {
                self.modifiers.insert("Alt".to_string());
            }
            if injector.is_key_physically_down(KeyTarget::Keyboard(crate::keys::vk_from_u16(0xA0)))
                || injector.is_key_physically_down(KeyTarget::Keyboard(crate::keys::vk_from_u16(0xA1)))
            {
                self.modifiers.insert("Shift".to_string());
            }
            if injector.is_key_physically_down(KeyTarget::Keyboard(crate::keys::vk_from_u16(0x5B)))
                || injector.is_key_physically_down(KeyTarget::Keyboard(crate::keys::vk_from_u16(0x5C)))
            {
                self.modifiers.insert("Win".to_string());
            }

            // Check B-Shift assignment shortcut
            if !matches!(k_name.as_str(), "Ctrl" | "Alt" | "Shift" | "Win") {
                if let Some(sc) = ParsedShortcut::parse(config.shortcuts.get(ShortcutId::QuickRemapBShift)) {
                    if sc.matches(
                        self.modifiers.contains("Ctrl"),
                        self.modifiers.contains("Alt"),
                        self.modifiers.contains("Shift"),
                        self.modifiers.contains("Win"),
                        vk,
                    ) {
                        return self.assign_bshift(config, current_profile, injector);
                    }
                }
            }

            let combo = build_single_combo(&self.modifiers, &self.combo_keys);
            let label = combo.label.clone();
            self.captured = Some(combo);
            if !label.is_empty() {
                QuickRemapOutcome::Notify {
                    title: format!("Recording: {label}"),
                    subtitle: format!("Release keys to apply to {}", self.target_display_name),
                    duration_ms: 4000,
                }
            } else {
                QuickRemapOutcome::None
            }
        } else {
            self.keys_down.remove(&k_name);
            if self.keys_down.is_empty() && self.captured.is_some() {
                self.finalize_at = Some(now + Self::FINALIZE_DEBOUNCE);
            }
            QuickRemapOutcome::None
        }
    }

    pub fn tick(
        &mut self,
        now: Instant,
        config: &mut AppConfig,
        current_profile: &str,
        injector: &dyn InputInjector,
    ) -> QuickRemapOutcome {
        if !self.is_active() {
            return QuickRemapOutcome::None;
        }
        if let Some(fin_at) = self.finalize_at {
            if now >= fin_at {
                return self.finalize_combo(config, current_profile, injector);
            }
        }
        if let Some(to_at) = self.timeout_at {
            if now >= to_at {
                self.reset();
                self.play_cancel(injector);
                return QuickRemapOutcome::Cancelled {
                    title: "Quick Remap Timed Out".to_string(),
                    subtitle: "Recording cancelled due to inactivity.".to_string(),
                };
            }
        }
        QuickRemapOutcome::None
    }

    pub fn finalize_combo(
        &mut self,
        config: &mut AppConfig,
        current_profile: &str,
        injector: &dyn InputInjector,
    ) -> QuickRemapOutcome {
        if self.mode != QuickRemapMode::WaitKey {
            return QuickRemapOutcome::None;
        }
        let Some(combo) = self.captured.take() else {
            return QuickRemapOutcome::None;
        };
        if combo.cmd.is_empty() {
            return QuickRemapOutcome::None;
        }

        let btn_id = self.target_button.clone();
        let btn_name = self.target_display_name.clone();
        let layer = self.target_layer;
        let action = ActionDef::send(&combo.cmd, &combo.label);

        if let Err(err) = config.save_button_layer(current_profile, &btn_id, layer, action.clone()) {
            log::error!("Failed to save Quick Remap binding: {err}");
        }

        self.reset();
        self.play_step3(injector);
        QuickRemapOutcome::Saved {
            profile: current_profile.to_string(),
            btn_id,
            layer,
            action,
            title: format!("Remapped {btn_name}"),
            subtitle: format!("Assigned: {} ({current_profile})", combo.label),
        }
    }

    fn assign_bshift(
        &mut self,
        config: &mut AppConfig,
        current_profile: &str,
        injector: &dyn InputInjector,
    ) -> QuickRemapOutcome {
        let btn_id = self.target_button.clone();
        let base_name = config.button_display_name(&btn_id);
        let action = ActionDef::special("GShift1", "B-Shift 1 Layer");

        if let Err(err) = config.save_button_layer(current_profile, &btn_id, Layer::Normal, action.clone()) {
            log::error!("Failed to save B-Shift assignment: {err}");
        }

        self.reset();
        self.play_step3(injector);
        QuickRemapOutcome::Saved {
            profile: current_profile.to_string(),
            btn_id,
            layer: Layer::Normal,
            action,
            title: format!("B-Shift Assigned: {base_name}"),
            subtitle: format!("Assigned: B-Shift 1 Layer ({current_profile})"),
        }
    }

    pub fn reset(&mut self) {
        self.mode = QuickRemapMode::Idle;
        self.target_button.clear();
        self.target_display_name.clear();
        self.target_layer = Layer::Normal;
        self.holding_shift_button = None;
        self.phys_buttons_down.clear();
        self.keys_down.clear();
        self.modifiers.clear();
        self.combo_keys.clear();
        self.captured = None;
        self.timeout_at = None;
        self.finalize_at = None;
    }

    fn play_step1(&self, injector: &dyn InputInjector) {
        if self.sound_enabled {
            injector.beep(750, 70);
            std::thread::sleep(Duration::from_millis(30));
            injector.beep(1100, 90);
        }
    }

    fn play_step2(&self, injector: &dyn InputInjector) {
        if self.sound_enabled {
            injector.beep(950, 110);
        }
    }

    fn play_step3(&self, injector: &dyn InputInjector) {
        if self.sound_enabled {
            injector.beep(1200, 70);
            std::thread::sleep(Duration::from_millis(30));
            injector.beep(1500, 110);
        }
    }

    fn play_cancel(&self, injector: &dyn InputInjector) {
        if self.sound_enabled {
            injector.beep(600, 80);
            std::thread::sleep(Duration::from_millis(30));
            injector.beep(450, 100);
        }
    }
}

impl Default for QuickRemap {
    fn default() -> Self {
        Self::new()
    }
}

pub fn build_single_combo(modifiers: &HashSet<String>, keys: &[String]) -> CapturedCombo {
    let mut prefix = String::new();
    let mut lbl_parts: Vec<String> = Vec::new();

    if modifiers.contains("Ctrl") {
        prefix.push('^');
        lbl_parts.push("Ctrl".to_string());
    }
    if modifiers.contains("Alt") {
        prefix.push('!');
        lbl_parts.push("Alt".to_string());
    }
    if modifiers.contains("Shift") {
        prefix.push('+');
        lbl_parts.push("Shift".to_string());
    }
    if modifiers.contains("Win") {
        prefix.push('#');
        lbl_parts.push("Win".to_string());
    }

    let mut clean_keys = Vec::new();
    for k in keys {
        if matches!(k.as_str(), "Ctrl" | "Alt" | "Shift" | "Win") {
            continue;
        }
        let nice_key = match k.as_str() {
            "LButton" => "Left Click".to_string(),
            "RButton" => "Right Click".to_string(),
            "MButton" => "Middle Click".to_string(),
            "XButton1" => "Back Click".to_string(),
            "XButton2" => "Forward Click".to_string(),
            other if other.len() == 1 => other.to_ascii_uppercase(),
            other => other.to_string(),
        };
        lbl_parts.push(nice_key);

        let ahk_key = if k.len() == 1 {
            k.to_ascii_lowercase()
        } else {
            k.clone()
        };
        clean_keys.push(ahk_key);
    }

    if clean_keys.is_empty() {
        if let Some(last_mod) = lbl_parts.last() {
            return CapturedCombo {
                cmd: format!("{{{last_mod}}}"),
                label: lbl_parts.join(" + "),
            };
        }
        return CapturedCombo {
            cmd: String::new(),
            label: String::new(),
        };
    }

    if clean_keys.len() == 1 {
        return CapturedCombo {
            cmd: format!("{prefix}{{{}}}", clean_keys[0]),
            label: lbl_parts.join(" + "),
        };
    }

    let mut down_seq = String::new();
    let mut up_seq = String::new();
    for k in &clean_keys {
        down_seq.push_str(&format!("{{{k} down}}"));
        up_seq = format!("{{{k} up}}{up_seq}");
    }
    CapturedCombo {
        cmd: format!("{{Blind}}{prefix}{down_seq}{up_seq}"),
        label: lbl_parts.join(" + "),
    }
}

fn is_f13_to_f24(name: &str) -> bool {
    if let Some(rest) = name.strip_prefix('F') {
        if let Ok(n) = rest.parse::<u16>() {
            return (13..=24).contains(&n);
        }
    }
    false
}

#[allow(dead_code)]
fn _assert_mouse_target(b: MouseButton) -> Option<KeyTarget> {
    parse_key_name(match b {
        MouseButton::Left => "LButton",
        MouseButton::Right => "RButton",
        MouseButton::Middle => "MButton",
        MouseButton::X1 => "XButton1",
        MouseButton::X2 => "XButton2",
    })
}
