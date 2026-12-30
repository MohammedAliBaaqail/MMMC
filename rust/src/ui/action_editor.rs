use crate::config::{
    ActionDef, ActionPreset, ActionType, Layer, MacroStep, PlayType, StepAction,
};
use crate::engine::quick_remap::build_single_combo;
use crate::engine::StudioRecordedKey;
use crate::keys::vk_to_normalized_name;
use crate::ui::theme::{
    draw_check_icon, draw_doc_icon, draw_down_arrow_icon, draw_keyboard_icon, draw_layers_icon,
    draw_left_arrow_icon, draw_mouse_mini_icon, draw_pill_switch, draw_repeat_icon,
    draw_right_arrow_icon, draw_sequence_icon, draw_toggle_icon, draw_up_arrow_icon,
    draw_zap_icon, layer_accent, with_alpha, ACCENT_AMBER, ACCENT_BLUE, ACCENT_CYAN,
    ACCENT_VIOLET, BG_CARD, BG_CARD_HOVER, BG_HEADER, BG_INPUT, BG_ROOT, BORDER_BRIGHT,
    BORDER_SUBTLE, STATUS_ACTIVE, STATUS_DANGER, STATUS_MINT, TEXT_MUTED, TEXT_PRIMARY,
    TEXT_SECONDARY,
};
use egui::{
    Align2, Color32, CornerRadius, FontId, Key, Modifiers, Pos2, Rect, RichText, Sense, Stroke,
    StrokeKind, Vec2,
};
use std::collections::HashSet;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditorTab {
    Keystroke,
    Macro,
    Text,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MacroSection {
    Steps,
    SeqPress,
    SeqHold,
    SeqRelease,
}

pub enum EditorOutcome {
    Open,
    Cancelled,
    Save {
        profile: String,
        btn_id: String,
        layer: Layer,
        action: ActionDef,
        save_preset: Option<ActionPreset>,
        updated_game_delay_ms: Option<u64>,
    },
}

pub struct ActionEditorState {
    pub profile: String,
    pub btn_id: String,
    pub btn_display_name: String,
    pub layer: Layer,
    pub tab: EditorTab,

    pub action_type: ActionType,
    pub cmd: String,
    pub label: String,
    pub play_type: PlayType,
    pub repeat_interval_ms: u64,

    pub steps: Vec<MacroStep>,
    pub seq_press: Vec<MacroStep>,
    pub seq_hold: Vec<MacroStep>,
    pub seq_release: Vec<MacroStep>,

    pub is_recording_single: bool,
    pub is_recording_macro: bool,
    macro_record_target: MacroSection,
    rec_keys_down: HashSet<String>,
    rec_mods: HashSet<String>,
    rec_combo_keys: Vec<String>,
    last_macro_event_at: Option<Instant>,

    pub save_to_presets: bool,
    pub preset_name: String,
    pub game_key_delay_ms: u64,
    pub initial_game_key_delay_ms: u64,
    pub show_bshift_picker: bool,

    // Macro visual editor options (matching Screenshot 4)
    use_standard_delays: bool,
    standard_delay_ms: u64,
    show_key_down_up: bool,
    smart_direction_adapt: bool,
    show_macro_adder: bool,
    selected_macro_step: Option<(MacroSection, usize)>,

    new_step_key: String,
    new_step_delay: u64,
}

impl ActionEditorState {
    pub fn open_for(
        profile: String,
        btn_id: String,
        btn_display_name: String,
        layer: Layer,
        action: &ActionDef,
        game_key_delay_ms: u64,
    ) -> Self {
        let tab = match action.action_type {
            ActionType::Macro => EditorTab::Macro,
            ActionType::Text => EditorTab::Text,
            _ => {
                if action.play_type == PlayType::Sequence {
                    EditorTab::Macro
                } else {
                    EditorTab::Keystroke
                }
            }
        };
        Self {
            profile,
            btn_id,
            btn_display_name,
            layer,
            tab,
            action_type: action.action_type,
            cmd: action.cmd.clone(),
            label: action.label.clone(),
            play_type: action.play_type,
            repeat_interval_ms: action.repeat_interval_ms.max(10),
            steps: action.steps.clone(),
            seq_press: action.seq_press.clone(),
            seq_hold: action.seq_hold.clone(),
            seq_release: action.seq_release.clone(),
            is_recording_single: false,
            is_recording_macro: false,
            macro_record_target: MacroSection::Steps,
            rec_keys_down: HashSet::new(),
            rec_mods: HashSet::new(),
            rec_combo_keys: Vec::new(),
            last_macro_event_at: None,
            save_to_presets: false,
            preset_name: String::new(),
            game_key_delay_ms,
            initial_game_key_delay_ms: game_key_delay_ms,
            show_bshift_picker: action.is_shift_modifier(),
            use_standard_delays: true,
            standard_delay_ms: 50,
            show_key_down_up: true,
            smart_direction_adapt: false,
            show_macro_adder: false,
            selected_macro_step: None,
            new_step_key: "LButton".to_string(),
            new_step_delay: 50,
        }
    }

    pub fn is_recording(&self) -> bool {
        self.is_recording_single || self.is_recording_macro
    }

    pub fn feed_recorded_keys(&mut self, keys: &[StudioRecordedKey]) {
        for rk in keys {
            let Some(name) = vk_to_normalized_name(rk.vk) else {
                continue;
            };
            if self.is_recording_single {
                if rk.is_down {
                    if name == "Escape" && self.rec_keys_down.is_empty() && self.rec_mods.is_empty()
                    {
                        self.is_recording_single = false;
                        crate::hooks::set_studio_recording_immediate(false);
                        self.rec_keys_down.clear();
                        self.rec_mods.clear();
                        self.rec_combo_keys.clear();
                        continue;
                    }
                    self.rec_keys_down.insert(name.clone());
                    if matches!(name.as_str(), "Ctrl" | "Alt" | "Shift" | "Win") {
                        self.rec_mods.insert(name);
                    } else if !self.rec_combo_keys.iter().any(|k| k == &name) {
                        self.rec_combo_keys.push(name);
                    }
                    let combo = build_single_combo(&self.rec_mods, &self.rec_combo_keys);
                    if !combo.cmd.is_empty() {
                        self.cmd = combo.cmd;
                        self.label = combo.label;
                        self.action_type = ActionType::Send;
                    }
                } else {
                    self.rec_keys_down.remove(&name);
                    if self.rec_keys_down.is_empty() && !self.cmd.is_empty() {
                        self.is_recording_single = false;
                        crate::hooks::set_studio_recording_immediate(false);
                        self.rec_mods.clear();
                        self.rec_combo_keys.clear();
                    }
                }
            } else if self.is_recording_macro {
                if rk.is_down && name == "Escape" {
                    self.is_recording_macro = false;
                    crate::hooks::set_studio_recording_immediate(false);
                    self.last_macro_event_at = None;
                    continue;
                }
                let delay = if self.use_standard_delays {
                    self.standard_delay_ms
                } else if let Some(prev) = self.last_macro_event_at {
                    rk.at.saturating_duration_since(prev).as_millis() as u64
                } else {
                    50
                };
                self.last_macro_event_at = Some(rk.at);
                let step = MacroStep {
                    action: if rk.is_down {
                        StepAction::Down
                    } else {
                        StepAction::Up
                    },
                    key: if name.len() == 1 {
                        name.to_ascii_lowercase()
                    } else {
                        name
                    },
                    delay_ms: delay.clamp(10, 5000),
                };
                let target = self.macro_list_mut(self.macro_record_target);
                if let Some(last) = target.last_mut() {
                    last.delay_ms = delay.clamp(10, 5000);
                }
                target.push(step);
                self.action_type = ActionType::Macro;
            }
        }
    }

    fn macro_list_mut(&mut self, section: MacroSection) -> &mut Vec<MacroStep> {
        match section {
            MacroSection::Steps => &mut self.steps,
            MacroSection::SeqPress => &mut self.seq_press,
            MacroSection::SeqHold => &mut self.seq_hold,
            MacroSection::SeqRelease => &mut self.seq_release,
        }
    }

    fn build_save_outcome(&mut self) -> EditorOutcome {
        self.is_recording_single = false;
        self.is_recording_macro = false;
        crate::hooks::set_studio_recording_immediate(false);

        let mut action = ActionDef {
            action_type: self.action_type,
            cmd: self.cmd.clone(),
            label: if self.label.trim().is_empty() {
                self.cmd.clone()
            } else {
                self.label.trim().to_string()
            },
            play_type: self.play_type,
            repeat_interval_ms: self.repeat_interval_ms.max(10),
            steps: self.steps.clone(),
            seq_press: self.seq_press.clone(),
            seq_hold: self.seq_hold.clone(),
            seq_release: self.seq_release.clone(),
        };
        if action.action_type == ActionType::Macro && action.cmd.trim().is_empty() {
            action.cmd = "Macro".to_string();
        }
        let save_layer = if action.is_shift_modifier() {
            Layer::Normal
        } else {
            self.layer
        };

        let save_preset = if self.save_to_presets && !action.cmd.trim().is_empty() {
            let ts = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_millis())
                .unwrap_or(0);
            let pname = if self.preset_name.trim().is_empty() {
                action.label.clone()
            } else {
                self.preset_name.trim().to_string()
            };
            Some(ActionPreset {
                id: format!("preset_{ts}"),
                name: pname.clone(),
                label: if self.tab == EditorTab::Text {
                    pname
                } else {
                    action.label.clone()
                },
                action_type: action.action_type,
                cmd: action.cmd.clone(),
                play_type: action.play_type,
                repeat_interval_ms: action.repeat_interval_ms,
                steps: action.steps.clone(),
                seq_press: action.seq_press.clone(),
                seq_hold: action.seq_hold.clone(),
                seq_release: action.seq_release.clone(),
            })
        } else {
            None
        };

        let updated_game_delay_ms = if self.game_key_delay_ms != self.initial_game_key_delay_ms {
            Some(self.game_key_delay_ms.min(200))
        } else {
            None
        };

        EditorOutcome::Save {
            profile: self.profile.clone(),
            btn_id: self.btn_id.clone(),
            layer: save_layer,
            action,
            save_preset,
            updated_game_delay_ms,
        }
    }

    /// Full-window takeover Button Studio workstation matching Screenshot 4.
    /// Uses proper TopBottomPanel + CentralPanel so nothing ever stretches or clips!
    pub fn render_full_window(&mut self, ctx: &egui::Context) -> EditorOutcome {
        let mut outcome = EditorOutcome::Open;
        let accent = layer_accent(self.layer);

        if !self.is_recording() && ctx.input(|i| i.key_pressed(Key::Escape)) {
            return EditorOutcome::Cancelled;
        }
        let held_mods = ctx.input(|i| i.modifiers);

        // 1. Top Header Bar (60px exact height)
        egui::TopBottomPanel::top("studio_header")
            .exact_height(60.0)
            .frame(
                egui::Frame::NONE
                    .fill(BG_HEADER)
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .inner_margin(egui::Margin::symmetric(20, 10)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.set_height(40.0);

                    // BACK TO MOUSE button with painted left arrow
                    if render_icon_button(
                        ui,
                        "BACK TO MOUSE",
                        BG_CARD,
                        BORDER_BRIGHT,
                        TEXT_PRIMARY,
                        Vec2::new(136.0, 34.0),
                        draw_left_arrow_icon,
                    )
                    .clicked()
                    {
                        self.is_recording_single = false;
                        self.is_recording_macro = false;
                        outcome = EditorOutcome::Cancelled;
                    }

                    ui.add_space(6.0);
                    let (div_r, _) = ui.allocate_exact_size(Vec2::new(4.0, 26.0), Sense::hover());
                    ui.painter().line_segment(
                        [Pos2::new(div_r.center().x, div_r.top()), Pos2::new(div_r.center().x, div_r.bottom())],
                        Stroke::new(1.0_f32, BORDER_BRIGHT),
                    );
                    ui.add_space(6.0);

                    // Title block
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        ui.horizontal(|ui| {
                            egui::Frame::NONE
                                .fill(with_alpha(accent, 30))
                                .stroke(Stroke::new(1.0_f32, with_alpha(accent, 130)))
                                .corner_radius(CornerRadius::same(4))
                                .inner_margin(egui::Margin::symmetric(6, 2))
                                .show(ui, |ui| {
                                    ui.label(
                                        RichText::new("BUTTON STUDIO")
                                            .monospace()
                                            .size(9.5)
                                            .strong()
                                            .color(accent),
                                    );
                                });
                            ui.label(
                                RichText::new(format!(
                                    "BUTTON STUDIO — {}",
                                    self.btn_display_name.to_uppercase()
                                ))
                                .strong()
                                .size(13.5)
                                .color(TEXT_PRIMARY),
                            );
                        });
                        ui.label(
                            RichText::new(format!(
                                "Profile: {}  •  Active Layer: {}",
                                self.profile,
                                self.layer.display_name()
                            ))
                            .small()
                            .color(TEXT_MUTED),
                        );
                    });

                    // Right action buttons
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        if render_save_apply_btn(ui, 134.0, 34.0).clicked() {
                            outcome = self.build_save_outcome();
                        }
                        if ui
                            .add(
                                egui::Button::new(RichText::new("Cancel").color(TEXT_PRIMARY))
                                    .fill(BG_CARD)
                                    .stroke(Stroke::new(1.0_f32, BORDER_BRIGHT))
                                    .corner_radius(CornerRadius::same(8))
                                    .min_size(Vec2::new(82.0, 34.0)),
                            )
                            .clicked()
                        {
                            self.is_recording_single = false;
                            self.is_recording_macro = false;
                            outcome = EditorOutcome::Cancelled;
                        }
                    });
                });
            });

        // 2. Centered Mode Tabs Bar (50px exact height)
        egui::TopBottomPanel::top("studio_tabs")
            .exact_height(50.0)
            .frame(
                egui::Frame::NONE
                    .fill(Color32::from_rgb(0x0D, 0x10, 0x19))
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .inner_margin(egui::Margin::symmetric(16, 6)),
            )
            .show(ctx, |ui| {
                let tab_strip_w = 560.0_f32.min(ui.available_width());
                let pad = ((ui.available_width() - tab_strip_w) * 0.5).max(0.0);
                ui.horizontal(|ui| {
                    ui.add_space(pad);
                    egui::Frame::NONE
                        .fill(BG_HEADER)
                        .stroke(Stroke::new(1.0_f32, BORDER_BRIGHT))
                        .corner_radius(CornerRadius::same(9))
                        .inner_margin(egui::Margin::same(3))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 3.0;
                                let seg_w = (tab_strip_w - 18.0) / 3.0;
                                let defs: [(EditorTab, &str, ActionType, fn(&egui::Painter, Rect, Color32)); 3] = [
                                    (EditorTab::Keystroke, "Single / Combination", ActionType::Send, draw_keyboard_icon),
                                    (EditorTab::Macro, "Macro Recorder", ActionType::Macro, draw_layers_icon),
                                    (EditorTab::Text, "Insert Text Block", ActionType::Text, draw_doc_icon),
                                ];
                                for (t, text, atype, icon_fn) in defs {
                                    let selected = self.tab == t;
                                    let (r, resp) = ui.allocate_exact_size(
                                        Vec2::new(seg_w.max(120.0), 30.0),
                                        Sense::click(),
                                    );
                                    let p = ui.painter();
                                    let fg = if selected { accent } else { TEXT_SECONDARY };
                                    p.rect_filled(
                                        r,
                                        CornerRadius::same(7),
                                        if selected {
                                            with_alpha(accent, 34)
                                        } else if resp.hovered() {
                                            BG_CARD
                                        } else {
                                            Color32::TRANSPARENT
                                        },
                                    );
                                    if selected {
                                        p.rect_stroke(
                                            r,
                                            CornerRadius::same(7),
                                            Stroke::new(1.1_f32, with_alpha(accent, 155)),
                                            StrokeKind::Inside,
                                        );
                                    }
                                    let g = p.layout_no_wrap(
                                        text.to_string(),
                                        FontId::proportional(11.5),
                                        if selected { Color32::WHITE } else { TEXT_SECONDARY },
                                    );
                                    let total_w = 14.0 + 6.0 + g.size().x;
                                    let start_x = r.center().x - total_w * 0.5;
                                    icon_fn(
                                        p,
                                        Rect::from_center_size(
                                            Pos2::new(start_x + 7.0, r.center().y),
                                            Vec2::splat(13.0),
                                        ),
                                        fg,
                                    );
                                    p.galley(
                                        Pos2::new(start_x + 20.0, r.center().y - g.size().y * 0.5),
                                        g,
                                        if selected { Color32::WHITE } else { TEXT_SECONDARY },
                                    );
                                    if resp.clicked() {
                                        self.tab = t;
                                        self.is_recording_single = false;
                                        self.is_recording_macro = false;
                                        if self.action_type != atype && !self.cmd.starts_with("GShift") {
                                            self.action_type = atype;
                                        }
                                        if t == EditorTab::Text {
                                            self.play_type = PlayType::NoRepeat;
                                        }
                                    }
                                }
                            });
                        });
                });
            });

        // 3. Bottom Footer Bar (58px exact height)
        egui::TopBottomPanel::bottom("studio_footer")
            .exact_height(58.0)
            .frame(
                egui::Frame::NONE
                    .fill(BG_HEADER)
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .inner_margin(egui::Margin::symmetric(20, 10)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.set_height(38.0);
                    draw_pill_switch(ui, &mut self.save_to_presets);
                    ui.add_space(6.0);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        let title = if self.tab == EditorTab::Text {
                            "Save to Text Blocks"
                        } else {
                            "Save to Custom Presets"
                        };
                        let sub = if self.tab == EditorTab::Text {
                            "Save this snippet to the Command Catalog under Text Blocks"
                        } else {
                            "Save this action to the Command Catalog under Custom Presets"
                        };
                        ui.label(RichText::new(title).strong().size(12.0).color(TEXT_PRIMARY));
                        ui.label(RichText::new(sub).size(10.0).color(TEXT_MUTED));
                    });
                    if self.save_to_presets {
                        ui.add_space(10.0);
                        ui.add(
                            egui::TextEdit::singleline(&mut self.preset_name)
                                .desired_width(180.0)
                                .hint_text(if self.label.is_empty() {
                                    "Preset name..."
                                } else {
                                    self.label.as_str()
                                }),
                        );
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        if render_save_apply_btn(ui, 134.0, 34.0).clicked() {
                            outcome = self.build_save_outcome();
                        }
                        if ui
                            .add(
                                egui::Button::new(RichText::new("Cancel (Esc)").color(TEXT_PRIMARY))
                                    .fill(BG_CARD)
                                    .stroke(Stroke::new(1.0_f32, BORDER_BRIGHT))
                                    .corner_radius(CornerRadius::same(8))
                                    .min_size(Vec2::new(112.0, 34.0)),
                            )
                            .clicked()
                        {
                            self.is_recording_single = false;
                            self.is_recording_macro = false;
                            outcome = EditorOutcome::Cancelled;
                        }
                    });
                });
            });

        // 4. Main Scrollable Workspace Content
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(BG_ROOT))
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("studio_body_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        egui::Frame::NONE
                            .inner_margin(egui::Margin::symmetric(24, 20))
                            .show(ui, |ui| match self.tab {
                                EditorTab::Keystroke => {
                                    self.render_keystroke_tab(ui, accent, held_mods);
                                }
                                EditorTab::Macro => self.render_macro_tab(ui, accent),
                                EditorTab::Text => self.render_text_tab(ui, accent),
                            });
                    });
            });

        outcome
    }

    fn apply_injected_key(&mut self, ahk_token: &str, display_name: &str, mods: Modifiers) {
        let mut prefix_cmd = String::new();
        let mut prefix_lbl = Vec::new();
        if mods.ctrl {
            prefix_cmd.push('^');
            prefix_lbl.push("Ctrl");
        }
        if mods.alt {
            prefix_cmd.push('!');
            prefix_lbl.push("Alt");
        }
        if mods.shift {
            prefix_cmd.push('+');
            prefix_lbl.push("Shift");
        }
        if mods.command {
            prefix_cmd.push('#');
            prefix_lbl.push("Win");
        }
        self.action_type = ActionType::Send;
        self.cmd = format!("{prefix_cmd}{ahk_token}");
        self.label = if prefix_lbl.is_empty() {
            display_name.to_string()
        } else {
            format!("{} + {display_name}", prefix_lbl.join(" + "))
        };
        self.is_recording_single = false;
        self.show_bshift_picker = false;
    }

    fn render_keystroke_tab(&mut self, ui: &mut egui::Ui, accent: Color32, held_mods: Modifiers) {
        ui.columns(2, |cols| {
            // ── LEFT CARD: ACTIVE BINDING / KEYSTROKE RECORDING ──
            let left = &mut cols[0];
            studio_card_frame().show(left, |ui| {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        ui.label(
                            RichText::new("ACTIVE BINDING")
                                .monospace()
                                .size(9.5)
                                .strong()
                                .color(accent),
                        );
                        ui.label(
                            RichText::new("Keystroke Recording")
                                .size(15.0)
                                .strong()
                                .color(TEXT_PRIMARY),
                        );
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let (dot_col, txt) = if self.is_recording_single {
                            (STATUS_DANGER, "● RECORDING")
                        } else {
                            (accent, "● READY")
                        };
                        egui::Frame::NONE
                            .fill(with_alpha(dot_col, 24))
                            .stroke(Stroke::new(1.0_f32, with_alpha(dot_col, 130)))
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(egui::Margin::symmetric(10, 4))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(txt)
                                        .monospace()
                                        .size(10.0)
                                        .strong()
                                        .color(dot_col),
                                );
                            });
                    });
                });

                ui.add_space(12.0);

                // Hero dashed-cyan capture box
                let box_w = ui.available_width();
                let (box_rect, box_resp) =
                    ui.allocate_exact_size(Vec2::new(box_w, 92.0), Sense::click());
                if box_resp.clicked() {
                    self.is_recording_macro = false;
                    self.is_recording_single = !self.is_recording_single;
                    crate::hooks::set_studio_recording_immediate(self.is_recording());
                    self.rec_keys_down.clear();
                    self.rec_mods.clear();
                    self.rec_combo_keys.clear();
                }

                let box_col = if self.is_recording_single {
                    STATUS_DANGER
                } else {
                    accent
                };
                let painter = ui.painter();
                painter.rect_filled(
                    box_rect,
                    CornerRadius::same(10),
                    with_alpha(box_col, if self.is_recording_single { 22 } else { 10 }),
                );
                draw_dashed_rect(
                    painter,
                    box_rect,
                    Stroke::new(1.5_f32, with_alpha(box_col, if self.is_recording_single { 220 } else { 145 })),
                    6.0,
                    4.0,
                );

                let display_txt = if self.is_recording_single && self.label.is_empty() {
                    "Listening for key press... (Esc to cancel)".to_string()
                } else if self.action_type == ActionType::Default && self.cmd.is_empty() {
                    "Default / Pass-Through".to_string()
                } else if !self.label.trim().is_empty() {
                    self.label.clone()
                } else if !self.cmd.trim().is_empty() {
                    self.cmd.clone()
                } else {
                    "[ Press Any Key or Click Mouse Button Below ]".to_string()
                };
                let is_empty_hint = self.label.trim().is_empty() && self.cmd.trim().is_empty();
                painter.text(
                    box_rect.center(),
                    Align2::CENTER_CENTER,
                    display_txt,
                    if is_empty_hint {
                        FontId::proportional(13.0)
                    } else {
                        FontId::monospace(24.0)
                    },
                    if self.is_recording_single && is_empty_hint {
                        STATUS_DANGER
                    } else if is_empty_hint {
                        TEXT_MUTED
                    } else if self.action_type == ActionType::Special {
                        ACCENT_AMBER
                    } else {
                        accent
                    },
                );

                ui.add_space(10.0);

                // 3 action buttons row
                ui.horizontal(|ui| {
                    let rec_txt = if self.is_recording_single {
                        "■ Stop Recording"
                    } else {
                        "● Record Key"
                    };
                    let rec_fill = if self.is_recording_single {
                        with_alpha(STATUS_DANGER, 185)
                    } else {
                        ACCENT_BLUE
                    };
                    if ui
                        .add(
                            egui::Button::new(RichText::new(rec_txt).color(Color32::WHITE).strong())
                                .fill(rec_fill)
                                .stroke(Stroke::new(
                                    1.0_f32,
                                    if self.is_recording_single { STATUS_DANGER } else { accent },
                                ))
                                .corner_radius(CornerRadius::same(7))
                                .min_size(Vec2::new(124.0, 30.0)),
                        )
                        .clicked()
                    {
                        self.is_recording_macro = false;
                        self.is_recording_single = !self.is_recording_single;
                        crate::hooks::set_studio_recording_immediate(self.is_recording());
                        self.rec_keys_down.clear();
                        self.rec_mods.clear();
                        self.rec_combo_keys.clear();
                    }

                    if ui
                        .add(
                            egui::Button::new(RichText::new("Clear Key").color(TEXT_PRIMARY))
                                .fill(BG_CARD_HOVER)
                                .stroke(Stroke::new(1.0_f32, BORDER_BRIGHT))
                                .corner_radius(CornerRadius::same(7))
                                .min_size(Vec2::new(92.0, 30.0)),
                        )
                        .clicked()
                    {
                        self.is_recording_single = false;
                        crate::hooks::set_studio_recording_immediate(self.is_recording());
                        self.cmd.clear();
                        self.label.clear();
                        self.action_type = ActionType::Default;
                    }

                    if render_icon_button(
                        ui,
                        "Assign B-Shift",
                        with_alpha(ACCENT_AMBER, 24),
                        with_alpha(ACCENT_AMBER, 130),
                        ACCENT_AMBER,
                        Vec2::new(132.0, 30.0),
                        draw_zap_icon,
                    )
                    .clicked()
                    {
                        self.show_bshift_picker = !self.show_bshift_picker;
                    }
                });

                if self.show_bshift_picker {
                    ui.add_space(8.0);
                    egui::Frame::NONE
                        .fill(with_alpha(ACCENT_AMBER, 16))
                        .stroke(Stroke::new(1.0_f32, with_alpha(ACCENT_AMBER, 95)))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(egui::Margin::same(10))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new("SPECIAL & B-SHIFT ACTIONS")
                                    .monospace()
                                    .size(9.5)
                                    .strong()
                                    .color(ACCENT_AMBER),
                            );
                            ui.add_space(4.0);
                            ui.horizontal_wrapped(|ui| {
                                let specials = [
                                    ("B-Shift 1 Layer", "GShift1", ActionType::Special, ACCENT_AMBER),
                                    ("B-Shift 2 Layer", "GShift2", ActionType::Special, ACCENT_VIOLET),
                                    ("Next Profile", "CycleProfile", ActionType::Special, ACCENT_CYAN),
                                    ("Rapid Fire", "ToggleRapidFire", ActionType::Special, STATUS_MINT),
                                    ("DPI Up", "DpiUp", ActionType::Special, ACCENT_CYAN),
                                    ("DPI Down", "DpiDown", ActionType::Special, ACCENT_CYAN),
                                    ("Cycle DPI", "DpiCycle", ActionType::Special, ACCENT_CYAN),
                                    ("DPI Shift (Hold)", "DpiShift", ActionType::Special, ACCENT_AMBER),
                                    ("Default / Pass-Through", "", ActionType::Default, TEXT_SECONDARY),
                                ];
                                for (lbl, cmd, atype, col) in specials {
                                    let is_sel = self.action_type == atype && self.cmd == cmd;
                                    let b = egui::Button::new(
                                        RichText::new(lbl).small().color(if is_sel {
                                            Color32::WHITE
                                        } else {
                                            col
                                        }),
                                    )
                                    .fill(if is_sel { with_alpha(col, 65) } else { BG_CARD })
                                    .stroke(Stroke::new(
                                        1.0_f32,
                                        if is_sel { col } else { with_alpha(col, 95) },
                                    ));
                                    if ui.add(b).clicked() {
                                        self.action_type = atype;
                                        self.cmd = cmd.to_string();
                                        self.label = lbl.to_string();
                                        self.play_type = PlayType::NoRepeat;
                                    }
                                }
                            });
                        });
                }

                ui.add_space(8.0);
                ui.label(
                    RichText::new("Press any key or combination on your keyboard (e.g. Q, Enter, Ctrl + C, Shift + G, Alt + Tab).")
                        .small()
                        .color(TEXT_MUTED),
                );

                ui.add_space(12.0);
                ui.separator();
                ui.add_space(8.0);

                ui.label(
                    RichText::new("INJECT MOUSE BUTTON")
                        .monospace()
                        .size(10.0)
                        .strong()
                        .color(TEXT_SECONDARY),
                );
                ui.label(
                    RichText::new("Click to inject into combination (hold Ctrl/Alt/Shift/Win to combine)")
                        .size(10.0)
                        .color(TEXT_MUTED),
                );
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    let mouse_btns = [
                        ("Left Click", "{LButton}", "LButton"),
                        ("Middle Click", "{MButton}", "MButton"),
                        ("Right Click", "{RButton}", "RButton"),
                        ("Scroll Up", "{WheelUp}", "WheelUp"),
                        ("Scroll Down", "{WheelDown}", "WheelDown"),
                    ];
                    for (lbl, tok, hl) in mouse_btns {
                        let (rect, resp) = ui.allocate_exact_size(Vec2::new(108.0, 32.0), Sense::click());
                        let p = ui.painter();
                        p.rect_filled(
                            rect,
                            CornerRadius::same(7),
                            if resp.hovered() { BG_CARD_HOVER } else { BG_INPUT },
                        );
                        p.rect_stroke(
                            rect,
                            CornerRadius::same(7),
                            Stroke::new(
                                1.0_f32,
                                if resp.hovered() { ACCENT_CYAN } else { BORDER_BRIGHT },
                            ),
                            StrokeKind::Inside,
                        );
                        let icon_r = Rect::from_center_size(
                            Pos2::new(rect.left() + 16.0, rect.center().y),
                            Vec2::new(16.0, 20.0),
                        );
                        draw_mouse_mini_icon(p, icon_r, Some(hl), TEXT_SECONDARY);
                        p.text(
                            Pos2::new(rect.left() + 30.0, rect.center().y),
                            Align2::LEFT_CENTER,
                            lbl,
                            FontId::proportional(10.0),
                            TEXT_PRIMARY,
                        );
                        if resp.clicked() {
                            self.apply_injected_key(tok, lbl, held_mods);
                        }
                    }
                });

                ui.add_space(12.0);
                ui.label(
                    RichText::new("EXTENDED & NAVIGATION KEYS")
                        .monospace()
                        .size(10.0)
                        .strong()
                        .color(TEXT_SECONDARY),
                );
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    let ext_keys = [
                        ("Home", "{Home}"),
                        ("End", "{End}"),
                        ("Insert", "{Insert}"),
                        ("Delete", "{Delete}"),
                        ("Page Up", "{PgUp}"),
                        ("Page Down", "{PgDn}"),
                        ("PrtScn", "{PrintScreen}"),
                        ("Scroll Lock", "{ScrollLock}"),
                        ("Pause", "{Pause}"),
                        ("Num Lock", "{NumLock}"),
                    ];
                    for (lbl, tok) in ext_keys {
                        let b = egui::Button::new(RichText::new(lbl).small().color(TEXT_SECONDARY))
                            .fill(BG_INPUT)
                            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                            .corner_radius(CornerRadius::same(5));
                        if ui.add(b).clicked() {
                            self.apply_injected_key(tok, lbl, held_mods);
                        }
                    }
                });

                ui.add_space(10.0);
                ui.collapsing(
                    RichText::new("Manual AHK / Label Override")
                        .small()
                        .color(TEXT_MUTED),
                    |ui| {
                        egui::Grid::new("manual_override_grid")
                            .num_columns(2)
                            .spacing([10.0, 6.0])
                            .show(ui, |ui| {
                                ui.label(RichText::new("AHK Command:").small().color(TEXT_MUTED));
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.cmd)
                                        .font(egui::TextStyle::Monospace)
                                        .desired_width(220.0)
                                        .hint_text("{Ctrl}, ^c, #{Up}"),
                                );
                                ui.end_row();
                                ui.label(RichText::new("Display Label:").small().color(TEXT_MUTED));
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.label)
                                        .desired_width(220.0),
                                );
                                ui.end_row();
                            });
                    },
                );
            });

            // ── RIGHT CARD: TRIGGER LOGIC / PLAYBACK MODE ──
            let right = &mut cols[1];
            studio_card_frame().show(right, |ui| {
                ui.label(
                    RichText::new("TRIGGER LOGIC")
                        .monospace()
                        .size(9.5)
                        .strong()
                        .color(accent),
                );
                ui.label(
                    RichText::new("Playback Mode")
                        .size(15.0)
                        .strong()
                        .color(TEXT_PRIMARY),
                );
                ui.add_space(12.0);

                render_mode_card(
                    ui,
                    &mut self.play_type,
                    PlayType::NoRepeat,
                    "No Repeat",
                    "Default",
                    TEXT_SECONDARY,
                    "Direct Passthrough. Key is held down while physically held, and released on release.",
                    accent,
                    draw_right_arrow_icon,
                );
                ui.add_space(8.0);
                render_mode_card(
                    ui,
                    &mut self.play_type,
                    PlayType::RepeatWhileHolding,
                    "Repeat While Holding",
                    "Rapid",
                    ACCENT_CYAN,
                    "Repeatedly fires the combination while holding down the mouse button.",
                    accent,
                    draw_repeat_icon,
                );
                ui.add_space(8.0);
                render_mode_card(
                    ui,
                    &mut self.play_type,
                    PlayType::Toggle,
                    "Toggle (Loop)",
                    "Continuous",
                    ACCENT_AMBER,
                    "Press once to start repeating continuously; press again to stop.",
                    accent,
                    draw_toggle_icon,
                );

                ui.add_space(12.0);

                if matches!(self.play_type, PlayType::RepeatWhileHolding | PlayType::Toggle) {
                    egui::Frame::NONE
                        .fill(BG_INPUT)
                        .stroke(Stroke::new(1.0_f32, with_alpha(ACCENT_CYAN, 85)))
                        .corner_radius(CornerRadius::same(9))
                        .inner_margin(egui::Margin::symmetric(14, 12))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.vertical(|ui| {
                                    ui.label(
                                        RichText::new("DELAY BETWEEN ACTIVATIONS")
                                            .monospace()
                                            .size(10.0)
                                            .strong()
                                            .color(TEXT_PRIMARY),
                                    );
                                    ui.label(
                                        RichText::new("Speed of rapid-fire loop")
                                            .small()
                                            .color(TEXT_MUTED),
                                    );
                                });
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    ui.add(
                                        egui::DragValue::new(&mut self.repeat_interval_ms)
                                            .range(10..=5000)
                                            .suffix(" ms"),
                                    );
                                });
                            });
                        });
                    ui.add_space(8.0);
                }

                egui::Frame::NONE
                    .fill(BG_INPUT)
                    .stroke(Stroke::new(1.0_f32, BORDER_BRIGHT))
                    .corner_radius(CornerRadius::same(9))
                    .inner_margin(egui::Margin::symmetric(14, 12))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.label(
                                    RichText::new("GAME KEY DELAY / HOLD DURATION")
                                        .monospace()
                                        .size(10.0)
                                        .strong()
                                        .color(TEXT_PRIMARY),
                                );
                                ui.label(
                                    RichText::new("Minimum hold time so games register taps")
                                        .small()
                                        .color(TEXT_MUTED),
                                );
                            });
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.add(
                                    egui::DragValue::new(&mut self.game_key_delay_ms)
                                        .range(0..=200)
                                        .suffix(" ms"),
                                );
                            });
                        });
                    });

                ui.add_space(10.0);
                let explain = match self.play_type {
                    PlayType::NoRepeat => {
                        "• Direct Passthrough: Holds button down while physically held, and releases on release (no repeating)."
                    }
                    PlayType::RepeatWhileHolding => {
                        "• Repeat While Holding: Sends repeated presses at the chosen interval until released."
                    }
                    PlayType::Toggle => {
                        "• Toggle (Loop): Click once to start looping continuously; click again to stop."
                    }
                    PlayType::Sequence => {
                        "• Sequence: Plays Press, loops Hold while held, then plays Release."
                    }
                };
                ui.label(RichText::new(explain).small().color(TEXT_MUTED));
            });
        });
    }

    fn render_macro_tab(&mut self, ui: &mut egui::Ui, accent: Color32) {
        self.action_type = ActionType::Macro;
        ui.columns(2, |cols| {
            // ── LEFT CARD: SEQUENCE TIMELINE / MACRO FLOW (matches Screenshot 4) ──
            let left = &mut cols[0];
            studio_card_frame().show(left, |ui| {
                ui.label(
                    RichText::new("SEQUENCE TIMELINE")
                        .monospace()
                        .size(9.5)
                        .strong()
                        .color(accent),
                );
                ui.label(
                    RichText::new("Macro Flow")
                        .size(16.0)
                        .strong()
                        .color(TEXT_PRIMARY),
                );
                ui.add_space(14.0);

                ui.label(
                    RichText::new("MACRO NAME")
                        .monospace()
                        .size(9.5)
                        .color(TEXT_MUTED),
                );
                ui.add_space(3.0);
                ui.add(
                    egui::TextEdit::singleline(&mut self.label)
                        .desired_width(f32::INFINITY)
                        .margin(egui::Margin::symmetric(12, 10))
                        .hint_text("Enter macro name..."),
                );
                ui.add_space(14.0);

                // Live recording banner
                if self.is_recording_macro {
                    egui::Frame::NONE
                        .fill(with_alpha(STATUS_DANGER, 28))
                        .stroke(Stroke::new(1.0_f32, STATUS_DANGER))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(egui::Margin::symmetric(12, 8))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new("● RECORDING IN PROGRESS — Press keys (Esc to stop)")
                                        .small()
                                        .strong()
                                        .color(STATUS_DANGER),
                                );
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if ui.button("Stop").clicked() {
                                        self.is_recording_macro = false;
                                        crate::hooks::set_studio_recording_immediate(false);
                                        self.last_macro_event_at = None;
                                    }
                                });
                            });
                        });
                    ui.add_space(8.0);
                }

                // Visual flow box(es)
                if self.play_type == PlayType::Sequence {
                    self.render_visual_flow_box(ui, "ON PRESS", MacroSection::SeqPress, accent);
                    ui.add_space(8.0);
                    self.render_visual_flow_box(ui, "WHILE HOLDING", MacroSection::SeqHold, accent);
                    ui.add_space(8.0);
                    self.render_visual_flow_box(ui, "ON RELEASE", MacroSection::SeqRelease, accent);
                } else {
                    self.render_visual_flow_box(ui, "ACTIONS", MacroSection::Steps, accent);
                }

                // Inline selected step edit/delete strip
                if let Some((sec, idx)) = self.selected_macro_step {
                    let list_len = self.macro_list_mut(sec).len();
                    if idx < list_len {
                        ui.add_space(8.0);
                        let mut do_delete = false;
                        egui::Frame::NONE
                            .fill(BG_INPUT)
                            .stroke(Stroke::new(1.0_f32, with_alpha(accent, 95)))
                            .corner_radius(CornerRadius::same(7))
                            .inner_margin(egui::Margin::symmetric(10, 7))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    let step = &mut self.macro_list_mut(sec)[idx];
                                    ui.label(RichText::new(format!("Step #{}", idx + 1)).monospace().small().color(accent));
                                    let is_down = step.action == StepAction::Down;
                                    if ui
                                        .button(
                                            RichText::new(if is_down { "DOWN" } else { "UP" })
                                                .monospace()
                                                .small()
                                                .color(if is_down { ACCENT_CYAN } else { ACCENT_VIOLET }),
                                        )
                                        .clicked()
                                    {
                                        step.action = if is_down { StepAction::Up } else { StepAction::Down };
                                    }
                                    ui.add(
                                        egui::TextEdit::singleline(&mut step.key)
                                            .font(egui::TextStyle::Monospace)
                                            .desired_width(96.0),
                                    );
                                    ui.add(egui::DragValue::new(&mut step.delay_ms).range(0..=5000).suffix(" ms"));
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        if ui.button(RichText::new("Remove").small().color(STATUS_DANGER)).clicked() {
                                            do_delete = true;
                                        }
                                    });
                                });
                            });
                        if do_delete {
                            self.macro_list_mut(sec).remove(idx);
                            self.selected_macro_step = None;
                        }
                    } else {
                        self.selected_macro_step = None;
                    }
                }

                // Expandable quick-add / record toolbar (toggled by dashed [ + ] tile)
                if self.show_macro_adder || self.is_recording_macro {
                    ui.add_space(8.0);
                    egui::Frame::NONE
                        .fill(Color32::from_rgb(0x0E, 0x12, 0x1E))
                        .stroke(Stroke::new(1.0_f32, BORDER_BRIGHT))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(egui::Margin::same(10))
                        .show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                let rec_btn = egui::Button::new(
                                    RichText::new(if self.is_recording_macro {
                                        "■ Stop Recording"
                                    } else {
                                        "● Record Keys"
                                    })
                                    .small()
                                    .strong()
                                    .color(Color32::WHITE),
                                )
                                .fill(if self.is_recording_macro {
                                    with_alpha(STATUS_DANGER, 185)
                                } else {
                                    ACCENT_BLUE
                                });
                                if ui.add(rec_btn).clicked() {
                                    self.is_recording_single = false;
                                    self.is_recording_macro = !self.is_recording_macro;
                                    crate::hooks::set_studio_recording_immediate(self.is_recording());
                                    self.last_macro_event_at = None;
                                }
                                if ui.button("Clear Section").clicked() {
                                    self.macro_list_mut(self.macro_record_target).clear();
                                    self.selected_macro_step = None;
                                }
                                ui.separator();
                                ui.add(egui::TextEdit::singleline(&mut self.new_step_key).desired_width(86.0));
                                ui.add(egui::DragValue::new(&mut self.new_step_delay).range(0..=5000).suffix(" ms"));
                                if ui.button("+ Down").clicked() && !self.new_step_key.trim().is_empty() {
                                    let k = self.new_step_key.trim().to_string();
                                    let d = if self.use_standard_delays { self.standard_delay_ms } else { self.new_step_delay };
                                    self.macro_list_mut(self.macro_record_target).push(MacroStep {
                                        action: StepAction::Down,
                                        key: k,
                                        delay_ms: d,
                                    });
                                }
                                if ui.button("+ Up").clicked() && !self.new_step_key.trim().is_empty() {
                                    let k = self.new_step_key.trim().to_string();
                                    let d = if self.use_standard_delays { self.standard_delay_ms } else { self.new_step_delay };
                                    self.macro_list_mut(self.macro_record_target).push(MacroStep {
                                        action: StepAction::Up,
                                        key: k,
                                        delay_ms: d,
                                    });
                                }
                                if ui.button("+ Tap").clicked() && !self.new_step_key.trim().is_empty() {
                                    let k = self.new_step_key.trim().to_string();
                                    let d = if self.use_standard_delays { self.standard_delay_ms } else { self.new_step_delay };
                                    let list = self.macro_list_mut(self.macro_record_target);
                                    list.push(MacroStep { action: StepAction::Down, key: k.clone(), delay_ms: d });
                                    list.push(MacroStep { action: StepAction::Up, key: k, delay_ms: d });
                                }
                            });
                        });
                }

                ui.add_space(16.0);

                // 3 Option Toggle Cards matching Screenshot 4
                let avail_w = ui.available_width();
                let half_w = ((avail_w - 8.0) * 0.5).max(160.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    // Card 1: USE STANDARD DELAYS + editable cyan pill
                    ui.allocate_ui(Vec2::new(half_w, 54.0), |ui| {
                        egui::Frame::NONE
                            .fill(Color32::from_rgb(0x10, 0x14, 0x20))
                            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(egui::Margin::symmetric(10, 9))
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    ui.checkbox(&mut self.use_standard_delays, "");
                                    ui.vertical(|ui| {
                                        ui.spacing_mut().item_spacing.y = 1.0;
                                        ui.label(
                                            RichText::new("USE STANDARD DELAYS")
                                                .monospace()
                                                .size(9.5)
                                                .strong()
                                                .color(TEXT_PRIMARY),
                                        );
                                        ui.label(
                                            RichText::new("Fixed delay between actions")
                                                .size(9.5)
                                                .color(TEXT_MUTED),
                                        );
                                    });
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        ui.add(
                                            egui::DragValue::new(&mut self.standard_delay_ms)
                                                .range(5..=2000)
                                                .suffix(" ms"),
                                        );
                                    });
                                });
                            });
                    });

                    // Card 2: SHOW KEY DOWN / KEY UP
                    ui.allocate_ui(Vec2::new(half_w, 54.0), |ui| {
                        egui::Frame::NONE
                            .fill(Color32::from_rgb(0x10, 0x14, 0x20))
                            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(egui::Margin::symmetric(10, 9))
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    ui.checkbox(&mut self.show_key_down_up, "");
                                    ui.vertical(|ui| {
                                        ui.spacing_mut().item_spacing.y = 1.0;
                                        ui.label(
                                            RichText::new("SHOW KEY DOWN / KEY UP")
                                                .monospace()
                                                .size(9.5)
                                                .strong()
                                                .color(TEXT_PRIMARY),
                                        );
                                        ui.label(
                                            RichText::new("Display separate press & release blocks")
                                                .size(9.5)
                                                .color(TEXT_MUTED),
                                        );
                                    });
                                });
                            });
                    });
                });

                ui.add_space(8.0);
                // Card 3: SMART DIRECTION ADAPTATION
                egui::Frame::NONE
                    .fill(Color32::from_rgb(0x10, 0x14, 0x20))
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(egui::Margin::symmetric(10, 9))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.checkbox(&mut self.smart_direction_adapt, "");
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 1.0;
                                ui.label(
                                    RichText::new("SMART DIRECTION ADAPTATION")
                                        .monospace()
                                        .size(9.5)
                                        .strong()
                                        .color(TEXT_PRIMARY),
                                );
                                ui.label(
                                    RichText::new("Auto flip Down/Up when dragging between sections")
                                        .size(9.5)
                                        .color(TEXT_MUTED),
                                );
                            });
                        });
                    });
            });

            // ── RIGHT CARD: TRIGGER LOGIC / PLAYBACK MODE ──
            let right = &mut cols[1];
            studio_card_frame().show(right, |ui| {
                ui.label(
                    RichText::new("TRIGGER LOGIC")
                        .monospace()
                        .size(9.5)
                        .strong()
                        .color(accent),
                );
                ui.label(
                    RichText::new("Playback Mode")
                        .size(16.0)
                        .strong()
                        .color(TEXT_PRIMARY),
                );
                ui.add_space(12.0);

                render_mode_card(
                    ui,
                    &mut self.play_type,
                    PlayType::NoRepeat,
                    "No Repeat",
                    "Default",
                    TEXT_SECONDARY,
                    "Plays through the macro sequence once when triggered.",
                    accent,
                    draw_right_arrow_icon,
                );
                ui.add_space(8.0);
                render_mode_card(
                    ui,
                    &mut self.play_type,
                    PlayType::RepeatWhileHolding,
                    "Repeat While Holding",
                    "Rapid",
                    ACCENT_CYAN,
                    "Repeats the macro sequence continuously while holding down the mouse button.",
                    accent,
                    draw_repeat_icon,
                );
                ui.add_space(8.0);
                render_mode_card(
                    ui,
                    &mut self.play_type,
                    PlayType::Toggle,
                    "Toggle (Loop)",
                    "Continuous",
                    ACCENT_AMBER,
                    "Press once to start repeating indefinitely; press again to stop.",
                    accent,
                    draw_toggle_icon,
                );
                ui.add_space(8.0);
                render_mode_card(
                    ui,
                    &mut self.play_type,
                    PlayType::Sequence,
                    "Sequence",
                    "Multi-Phase",
                    ACCENT_VIOLET,
                    "Executes distinct actions On Press, While Holding, and On Release.",
                    accent,
                    draw_sequence_icon,
                );

                ui.add_space(12.0);
                if matches!(self.play_type, PlayType::RepeatWhileHolding | PlayType::Toggle | PlayType::Sequence) {
                    egui::Frame::NONE
                        .fill(BG_INPUT)
                        .stroke(Stroke::new(1.0_f32, with_alpha(ACCENT_CYAN, 85)))
                        .corner_radius(CornerRadius::same(9))
                        .inner_margin(egui::Margin::symmetric(14, 10))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.vertical(|ui| {
                                    ui.label(
                                        RichText::new("LOOP / REPEAT INTERVAL")
                                            .monospace()
                                            .size(9.5)
                                            .strong()
                                            .color(TEXT_PRIMARY),
                                    );
                                    ui.label(
                                        RichText::new("Delay between repeated executions")
                                            .small()
                                            .color(TEXT_MUTED),
                                    );
                                });
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    ui.add(
                                        egui::DragValue::new(&mut self.repeat_interval_ms)
                                            .range(10..=5000)
                                            .suffix(" ms"),
                                    );
                                });
                            });
                        });
                    ui.add_space(8.0);
                }

                let explain = match self.play_type {
                    PlayType::NoRepeat => "• No Repeat: Plays through the recorded macro actions once per button press.",
                    PlayType::RepeatWhileHolding => "• Repeat While Holding: Loops the macro continuously while held.",
                    PlayType::Toggle => "• Toggle (Loop): Starts looping on press; stops on the next press.",
                    PlayType::Sequence => "• Sequence: Runs On Press, loops While Holding, then runs On Release.",
                };
                ui.label(RichText::new(explain).small().color(TEXT_MUTED));
            });
        });
    }

    fn render_visual_flow_box(
        &mut self,
        ui: &mut egui::Ui,
        heading: &str,
        section: MacroSection,
        accent: Color32,
    ) {
        let steps_snapshot: Vec<MacroStep> = match section {
            MacroSection::Steps => self.steps.clone(),
            MacroSection::SeqPress => self.seq_press.clone(),
            MacroSection::SeqHold => self.seq_hold.clone(),
            MacroSection::SeqRelease => self.seq_release.clone(),
        };

        egui::Frame::NONE
            .fill(Color32::from_rgb(0x0C, 0x10, 0x1A))
            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
            .corner_radius(CornerRadius::same(9))
            .inner_margin(egui::Margin::symmetric(14, 12))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    let (bar_r, _) = ui.allocate_exact_size(Vec2::new(3.0, 12.0), Sense::hover());
                    ui.painter().rect_filled(bar_r, CornerRadius::same(1), accent);
                    ui.label(
                        RichText::new(heading)
                            .monospace()
                            .size(10.0)
                            .strong()
                            .color(accent),
                    );
                    ui.label(
                        RichText::new(format!("({})", steps_snapshot.len()))
                            .monospace()
                            .size(10.0)
                            .color(TEXT_MUTED),
                    );
                });
                ui.add_space(10.0);

                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
                    for (idx, step) in steps_snapshot.iter().enumerate() {
                        if !self.show_key_down_up && step.action == StepAction::Up {
                            continue;
                        }
                        let is_sel = self.selected_macro_step == Some((section, idx));
                        let is_down = step.action == StepAction::Down;
                        let key_hl = normalize_mouse_highlight(&step.key);
                        let arrow_col = if is_down { ACCENT_CYAN } else { ACCENT_VIOLET };

                        let tile_size = if key_hl.is_some() {
                            Vec2::new(34.0, 52.0)
                        } else {
                            Vec2::new((step.key.len() as f32 * 8.0 + 20.0).clamp(40.0, 110.0), 42.0)
                        };
                        let (r, resp) = ui.allocate_exact_size(tile_size, Sense::click());
                        let p = ui.painter();

                        if let Some(hl) = key_hl {
                            if is_sel || resp.hovered() {
                                p.rect_filled(
                                    r.expand(2.0),
                                    CornerRadius::same(6),
                                    with_alpha(accent, 34),
                                );
                            }
                            let icon_y = if is_down { r.top() + 14.0 } else { r.bottom() - 14.0 };
                            let arrow_y = if is_down { r.bottom() - 7.0 } else { r.top() + 7.0 };
                            let icon_r = Rect::from_center_size(Pos2::new(r.center().x, icon_y), Vec2::new(22.0, 28.0));
                            let arrow_r = Rect::from_center_size(Pos2::new(r.center().x, arrow_y), Vec2::splat(10.0));
                            draw_mouse_mini_icon(p, icon_r, Some(hl), if is_sel { ACCENT_CYAN } else { TEXT_SECONDARY });
                            if is_down {
                                draw_down_arrow_icon(p, arrow_r, arrow_col);
                            } else {
                                draw_up_arrow_icon(p, arrow_r, arrow_col);
                            }
                        } else {
                            p.rect_filled(
                                r,
                                CornerRadius::same(6),
                                if is_sel { with_alpha(accent, 36) } else { BG_CARD },
                            );
                            p.rect_stroke(
                                r,
                                CornerRadius::same(6),
                                Stroke::new(1.0_f32, if is_sel { accent } else { BORDER_BRIGHT }),
                                StrokeKind::Inside,
                            );
                            p.text(
                                Pos2::new(r.center().x, r.top() + 14.0),
                                Align2::CENTER_CENTER,
                                step.key.to_ascii_uppercase(),
                                FontId::monospace(10.5),
                                TEXT_PRIMARY,
                            );
                            let arrow_r = Rect::from_center_size(
                                Pos2::new(r.center().x, r.bottom() - 9.0),
                                Vec2::splat(9.0),
                            );
                            if is_down {
                                draw_down_arrow_icon(p, arrow_r, arrow_col);
                            } else {
                                draw_up_arrow_icon(p, arrow_r, arrow_col);
                            }
                        }

                        if resp.clicked() {
                            self.macro_record_target = section;
                            self.selected_macro_step = if is_sel { None } else { Some((section, idx)) };
                        }

                        // Optional delay chip when standard delays is OFF
                        if !self.use_standard_delays && idx + 1 < steps_snapshot.len() && step.delay_ms > 0 {
                            ui.label(
                                RichText::new(format!("{}ms", step.delay_ms))
                                    .monospace()
                                    .size(8.5)
                                    .color(TEXT_MUTED),
                            );
                        }
                    }

                    // Dashed [ + ] add button tile (exact match to Screenshot 4)
                    let (plus_r, plus_resp) = ui.allocate_exact_size(Vec2::splat(36.0), Sense::click());
                    let pp = ui.painter();
                    pp.rect_filled(
                        plus_r,
                        CornerRadius::same(7),
                        if plus_resp.hovered() { BG_CARD_HOVER } else { Color32::from_rgb(0x13, 0x17, 0x24) },
                    );
                    draw_dashed_rect(
                        pp,
                        plus_r,
                        Stroke::new(1.2_f32, if plus_resp.hovered() { ACCENT_CYAN } else { BORDER_BRIGHT }),
                        4.0,
                        3.0,
                    );
                    pp.text(
                        plus_r.center(),
                        Align2::CENTER_CENTER,
                        "+",
                        FontId::monospace(16.0),
                        if plus_resp.hovered() { ACCENT_CYAN } else { TEXT_PRIMARY },
                    );
                    if plus_resp.clicked() {
                        self.macro_record_target = section;
                        self.show_macro_adder = !self.show_macro_adder;
                    }
                });
            });
    }

    fn render_text_tab(&mut self, ui: &mut egui::Ui, accent: Color32) {
        self.action_type = ActionType::Text;
        self.play_type = PlayType::NoRepeat;

        let card_w = 720.0_f32.min(ui.available_width());
        let pad = ((ui.available_width() - card_w) * 0.5).max(0.0);
        ui.horizontal(|ui| {
            ui.add_space(pad);
            ui.allocate_ui(Vec2::new(card_w, ui.available_height()), |ui| {
                studio_card_frame().show(ui, |ui| {
                    ui.label(
                        RichText::new("TEXT SNIPPET")
                            .monospace()
                            .size(9.5)
                            .strong()
                            .color(accent),
                    );
                    ui.label(
                        RichText::new("Insert Text Block")
                            .size(16.0)
                            .strong()
                            .color(TEXT_PRIMARY),
                    );
                    ui.add_space(12.0);

                    ui.label(
                        RichText::new("DISPLAY LABEL")
                            .monospace()
                            .size(9.5)
                            .color(TEXT_MUTED),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut self.label)
                            .desired_width(f32::INFINITY)
                            .hint_text("e.g. Email Signature, GGWP, Snippet..."),
                    );
                    ui.add_space(12.0);

                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("TEXT TO TYPE")
                                .monospace()
                                .size(9.5)
                                .color(TEXT_MUTED),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(
                                RichText::new(format!("{} chars", self.cmd.chars().count()))
                                    .monospace()
                                    .small()
                                    .color(TEXT_MUTED),
                            );
                        });
                    });
                    ui.add(
                        egui::TextEdit::multiline(&mut self.cmd)
                            .desired_rows(10)
                            .desired_width(f32::INFINITY)
                            .font(egui::TextStyle::Monospace)
                            .hint_text("Enter text snippet to type via Unicode SendInput..."),
                    );
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new("Sent directly via native Unicode SendInput — works reliably across layouts and preserves newlines.")
                            .small()
                            .color(TEXT_MUTED),
                    );
                });
            });
        });
    }
}

fn normalize_mouse_highlight(key: &str) -> Option<&'static str> {
    match key.trim().to_ascii_lowercase().as_str() {
        "lbutton" | "leftclick" | "mouse1" => Some("LButton"),
        "rbutton" | "rightclick" | "mouse2" => Some("RButton"),
        "mbutton" | "middle" | "middleclick" | "mouse3" => Some("MButton"),
        "wheelup" => Some("WheelUp"),
        "wheeldown" => Some("WheelDown"),
        _ => None,
    }
}

fn studio_card_frame() -> egui::Frame {
    egui::Frame::NONE
        .fill(Color32::from_rgb(0x13, 0x17, 0x24))
        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(egui::Margin::same(20))
}

fn render_save_apply_btn(ui: &mut egui::Ui, w: f32, h: f32) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::click());
    let p = ui.painter();
    let dark_text = Color32::from_rgb(0x06, 0x13, 0x1D);
    if resp.hovered() {
        p.rect_stroke(
            r.expand(1.5),
            CornerRadius::same(9),
            Stroke::new(3.0_f32, with_alpha(ACCENT_CYAN, 75)),
            StrokeKind::Outside,
        );
    }
    p.rect_filled(
        r,
        CornerRadius::same(8),
        if resp.hovered() {
            Color32::from_rgb(0x22, 0xDB, 0xFF)
        } else {
            ACCENT_CYAN
        },
    );
    let g = p.layout_no_wrap("Save & Apply".to_string(), FontId::proportional(11.5), dark_text);
    let total_w = 13.0 + 6.0 + g.size().x;
    let sx = r.center().x - total_w * 0.5;
    draw_check_icon(
        p,
        Rect::from_center_size(Pos2::new(sx + 6.5, r.center().y), Vec2::splat(13.0)),
        dark_text,
    );
    p.galley(Pos2::new(sx + 19.0, r.center().y - g.size().y * 0.5), g, dark_text);
    resp
}

fn render_icon_button(
    ui: &mut egui::Ui,
    text: &str,
    fill: Color32,
    border: Color32,
    fg: Color32,
    size: Vec2,
    icon_fn: fn(&egui::Painter, Rect, Color32),
) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(size, Sense::click());
    let p = ui.painter();
    p.rect_filled(
        r,
        CornerRadius::same(8),
        if resp.hovered() { BG_CARD_HOVER } else { fill },
    );
    p.rect_stroke(
        r,
        CornerRadius::same(8),
        Stroke::new(1.0_f32, if resp.hovered() { ACCENT_CYAN } else { border }),
        StrokeKind::Inside,
    );
    let g = p.layout_no_wrap(text.to_string(), FontId::monospace(10.5), fg);
    let total_w = 13.0 + 6.0 + g.size().x;
    let sx = r.center().x - total_w * 0.5;
    icon_fn(
        p,
        Rect::from_center_size(Pos2::new(sx + 6.5, r.center().y), Vec2::splat(12.0)),
        fg,
    );
    p.galley(Pos2::new(sx + 19.0, r.center().y - g.size().y * 0.5), g, fg);
    resp
}

#[allow(clippy::too_many_arguments)]
fn render_mode_card(
    ui: &mut egui::Ui,
    current: &mut PlayType,
    value: PlayType,
    title: &str,
    badge: &str,
    badge_color: Color32,
    desc: &str,
    accent: Color32,
    icon_fn: fn(&egui::Painter, Rect, Color32),
) {
    let selected = *current == value;
    let avail_w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(avail_w, 66.0), Sense::click());
    let p = ui.painter();

    if selected {
        p.rect_stroke(
            rect.expand(1.5),
            CornerRadius::same(11),
            Stroke::new(3.0_f32, with_alpha(accent, 42)),
            StrokeKind::Outside,
        );
    }
    p.rect_filled(
        rect,
        CornerRadius::same(10),
        if selected {
            with_alpha(accent, 26)
        } else if resp.hovered() {
            Color32::from_rgb(0x18, 0x1D, 0x2E)
        } else {
            BG_INPUT
        },
    );
    p.rect_stroke(
        rect,
        CornerRadius::same(10),
        Stroke::new(
            if selected { 1.5_f32 } else { 1.0_f32 },
            if selected { accent } else { BORDER_SUBTLE },
        ),
        StrokeKind::Inside,
    );

    // 32x32 rounded square vector icon box
    let icon_box = Rect::from_center_size(
        Pos2::new(rect.left() + 28.0, rect.center().y),
        Vec2::splat(34.0),
    );
    p.rect_filled(
        icon_box,
        CornerRadius::same(8),
        if selected {
            with_alpha(accent, 38)
        } else {
            Color32::from_rgb(0x19, 0x1E, 0x2E)
        },
    );
    icon_fn(p, icon_box.shrink(8.0), if selected { accent } else { TEXT_SECONDARY });

    // Title
    let tx = icon_box.right() + 14.0;
    p.text(
        Pos2::new(tx, rect.top() + 16.0),
        Align2::LEFT_TOP,
        title,
        FontId::proportional(12.5),
        if selected { Color32::WHITE } else { TEXT_PRIMARY },
    );

    // Right-aligned badge pill
    let bg = p.layout_no_wrap(badge.to_string(), FontId::monospace(9.0), badge_color);
    let br = Rect::from_min_size(
        Pos2::new(rect.right() - bg.size().x - 24.0, rect.top() + 15.0),
        Vec2::new(bg.size().x + 10.0, 17.0),
    );
    p.rect_filled(br, CornerRadius::same(4), with_alpha(badge_color, 28));
    p.rect_stroke(
        br,
        CornerRadius::same(4),
        Stroke::new(1.0_f32, with_alpha(badge_color, 105)),
        StrokeKind::Inside,
    );
    p.galley(
        Pos2::new(br.left() + 5.0, br.center().y - bg.size().y * 0.5),
        bg,
        badge_color,
    );

    // Description
    let max_d = ((rect.right() - tx - 16.0) / 5.9).max(20.0) as usize;
    p.text(
        Pos2::new(tx, rect.top() + 37.0),
        Align2::LEFT_TOP,
        truncate_chars(desc, max_d),
        FontId::proportional(9.8),
        TEXT_MUTED,
    );

    if resp.clicked() {
        *current = value;
    }
}

fn draw_dashed_rect(
    painter: &egui::Painter,
    rect: Rect,
    stroke: Stroke,
    dash: f32,
    gap: f32,
) {
    let edges = [
        (Pos2::new(rect.left(), rect.top()), Pos2::new(rect.right(), rect.top())),
        (Pos2::new(rect.right(), rect.top()), Pos2::new(rect.right(), rect.bottom())),
        (Pos2::new(rect.right(), rect.bottom()), Pos2::new(rect.left(), rect.bottom())),
        (Pos2::new(rect.left(), rect.bottom()), Pos2::new(rect.left(), rect.top())),
    ];
    for (a, b) in edges {
        let len = a.distance(b);
        if len <= 0.1 {
            continue;
        }
        let dir = (b - a) / len;
        let mut t = 0.0_f32;
        while t < len {
            let end = (t + dash).min(len);
            painter.line_segment([a + dir * t, a + dir * end], stroke);
            t += dash + gap;
        }
    }
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let mut iter = s.chars();
    let mut out = String::new();
    for _ in 0..max_chars {
        match iter.next() {
            Some(c) => out.push(c),
            None => return out,
        }
    }
    if iter.next().is_some() {
        out.push('…');
    }
    out
}

#[allow(dead_code)]
fn _keep_unused_ok() {
    let _ = STATUS_ACTIVE;
}
