use crate::hidpp::{
    decode_onboard_button_4b, HidppCommand, HidppStatus, OnboardProfileSnapshot,
    ONBOARD_BUTTON_LABELS, ONBOARD_DEFAULT_BUTTONS, ONBOARD_PRESET_GROUPS,
};
use crate::ui::theme::{
    with_alpha, ACCENT_AMBER, ACCENT_CYAN, BG_CARD, BG_CARD_HOVER, BG_HEADER, BG_ROOT,
    BORDER_BRIGHT, BORDER_SUBTLE, STATUS_ACTIVE, TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY,
};
use crossbeam_channel::Sender;
use egui::{
    Color32, ComboBox, CornerRadius, FontId, RichText, ScrollArea, Sense, Slider, Stroke,
    StrokeKind, Vec2,
};
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub struct OnboardPageState {
    pub draft: Option<OnboardProfileSnapshot>,
    pub draft_slot: Option<u8>,
    pub dirty: bool,
    pub key_search: String,
    pub last_dpi_send: Instant,
}

impl Default for OnboardPageState {
    fn default() -> Self {
        Self {
            draft: None,
            draft_slot: None,
            dirty: false,
            key_search: String::new(),
            last_dpi_send: Instant::now(),
        }
    }
}

impl OnboardPageState {
    pub fn sync_from_status(&mut self, status: &HidppStatus) {
        if let Some(ref src) = status.onboard_profile {
            let needs_load = match (&self.draft, self.draft_slot) {
                (None, _) => true,
                (Some(_), Some(s)) if s != src.slot => true,
                (Some(d), _) if !self.dirty && d.raw_sector != src.raw_sector => true,
                _ => false,
            };
            if needs_load {
                self.draft = Some(src.clone());
                self.draft_slot = Some(src.slot);
                self.dirty = false;
            }
        }
    }
}

pub fn render_onboard_page(
    ui: &mut egui::Ui,
    state: &mut OnboardPageState,
    status: &HidppStatus,
    pressed_buttons: &HashSet<String>,
    hidpp_cmd_tx: &Sender<HidppCommand>,
    hidpp_host_mode: &Arc<AtomicBool>,
) {
    state.sync_from_status(status);

    // Sub-header bar (OMM style: device, profile selector, Refresh, Revert, Save, Switch to Native)
    egui::Frame::NONE
        .fill(BG_HEADER)
        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
        .inner_margin(egui::Margin::symmetric(20, 12))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;

                // ONBOARD MEMORY badge
                egui::Frame::NONE
                    .fill(with_alpha(ACCENT_AMBER, 28))
                    .stroke(Stroke::new(1.0_f32, with_alpha(ACCENT_AMBER, 150)))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(egui::Margin::symmetric(10, 5))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new("ONBOARD MEMORY")
                                .font(FontId::monospace(10.5))
                                .color(ACCENT_AMBER)
                                .strong(),
                        );
                    });

                let dev_label = if status.device_name.is_empty() {
                    "Logitech Mouse".to_string()
                } else {
                    status.device_name.clone()
                };
                ui.label(
                    RichText::new(dev_label)
                        .font(FontId::proportional(13.5))
                        .color(TEXT_PRIMARY)
                        .strong(),
                );

                if let Some(pct) = status.battery_pct {
                    ui.label(
                        RichText::new(format!("{pct}%"))
                            .font(FontId::monospace(11.5))
                            .color(STATUS_ACTIVE),
                    );
                }

                // Profile selector dropdown
                let selected_slot = state
                    .draft
                    .as_ref()
                    .map(|p| p.slot)
                    .or_else(|| status.onboard_profile.as_ref().map(|p| p.slot))
                    .unwrap_or(1);
                let sel_text = format!("Profile {selected_slot}");
                ComboBox::from_id_salt("onboard_profile_select")
                    .selected_text(sel_text)
                    .width(126.0)
                    .show_ui(ui, |ui| {
                        for entry in &status.onboard_directory {
                            let label = if entry.enabled {
                                format!("Profile {}", entry.slot)
                            } else {
                                format!("Profile {} (Off)", entry.slot)
                            };
                            if ui.selectable_label(entry.slot == selected_slot, label).clicked() {
                                state.dirty = false;
                                state.draft_slot = Some(entry.slot);
                                let _ = hidpp_cmd_tx.send(HidppCommand::RefreshOnboard {
                                    slot: Some(entry.slot),
                                });
                            }
                        }
                    });

                if ui
                    .add(
                        egui::Button::new(
                            RichText::new("Refresh")
                                .font(FontId::proportional(11.0))
                                .color(TEXT_PRIMARY),
                        )
                        .fill(BG_CARD)
                        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                        .corner_radius(CornerRadius::same(6)),
                    )
                    .on_hover_text("Re-read active profile from mouse onboard flash")
                    .clicked()
                {
                    state.dirty = false;
                    let _ = hidpp_cmd_tx.send(HidppCommand::RefreshOnboard {
                        slot: Some(selected_slot),
                    });
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;

                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("Switch to Native Mode")
                                    .font(FontId::proportional(11.0))
                                    .color(ACCENT_CYAN)
                                    .strong(),
                            )
                            .fill(with_alpha(ACCENT_CYAN, 24))
                            .stroke(Stroke::new(1.0_f32, with_alpha(ACCENT_CYAN, 150)))
                            .corner_radius(CornerRadius::same(6)),
                        )
                        .on_hover_text("Return to app profiles & macros powered by HID++")
                        .clicked()
                    {
                        hidpp_host_mode.store(true, Ordering::Release);
                    }

                    let save_enabled = state.dirty && state.draft.is_some();
                    if ui
                        .add_enabled(
                            save_enabled,
                            egui::Button::new(
                                RichText::new("SAVE TO MOUSE")
                                    .font(FontId::proportional(11.0))
                                    .color(if save_enabled {
                                        Color32::from_rgb(0x06, 0x13, 0x1F)
                                    } else {
                                        TEXT_MUTED
                                    })
                                    .strong(),
                            )
                            .fill(if save_enabled { ACCENT_CYAN } else { BG_CARD })
                            .stroke(Stroke::new(
                                1.0_f32,
                                if save_enabled { ACCENT_CYAN } else { BORDER_SUBTLE },
                            ))
                            .corner_radius(CornerRadius::same(6)),
                        )
                        .on_hover_text("Write changes to onboard flash memory with CRC-16 checksum")
                        .clicked()
                    {
                        if let Some(ref draft) = state.draft {
                            let _ = hidpp_cmd_tx.send(HidppCommand::WriteOnboardProfile {
                                profile: draft.clone(),
                            });
                            state.dirty = false;
                        }
                    }

                    if ui
                        .add_enabled(
                            state.dirty,
                            egui::Button::new(
                                RichText::new("REVERT")
                                    .font(FontId::proportional(11.0))
                                    .color(if state.dirty { TEXT_PRIMARY } else { TEXT_MUTED }),
                            )
                            .fill(BG_CARD)
                            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                            .corner_radius(CornerRadius::same(6)),
                        )
                        .clicked()
                    {
                        state.draft = status.onboard_profile.clone();
                        state.dirty = false;
                    }

                    let has_draft = state.draft.is_some();
                    if ui
                        .add_enabled(
                            has_draft,
                            egui::Button::new(
                                RichText::new("RESET DEFAULTS")
                                    .font(FontId::proportional(11.0))
                                    .color(if has_draft { ACCENT_AMBER } else { TEXT_MUTED }),
                            )
                            .fill(if has_draft {
                                with_alpha(ACCENT_AMBER, 22)
                            } else {
                                BG_CARD
                            })
                            .stroke(Stroke::new(
                                1.0_f32,
                                if has_draft {
                                    with_alpha(ACCENT_AMBER, 130)
                                } else {
                                    BORDER_SUBTLE
                                },
                            ))
                            .corner_radius(CornerRadius::same(6)),
                        )
                        .on_hover_text(
                            "Reset all 11 buttons to G502 X factory defaults (click SAVE TO MOUSE to apply)",
                        )
                        .clicked()
                    {
                        if let Some(ref mut draft) = state.draft {
                            draft.buttons = ONBOARD_DEFAULT_BUTTONS;
                            state.dirty = true;
                        }
                    }
                });
            });
        });

    // Main body
    egui::Frame::NONE
        .fill(BG_ROOT)
        .inner_margin(egui::Margin::symmetric(36, 28))
        .show(ui, |ui| {
            let Some(ref mut draft) = state.draft else {
                ui.vertical_centered(|ui| {
                    ui.add_space(80.0);
                    ui.label(
                        RichText::new("Reading onboard memory profile from mouse...")
                            .font(FontId::proportional(14.0))
                            .color(TEXT_SECONDARY),
                    );
                });
                return;
            };

            if let Some(ref msg) = status.onboard_message {
                ui.label(
                    RichText::new(msg)
                        .font(FontId::monospace(10.5))
                        .color(if msg.starts_with("Save failed") {
                            Color32::from_rgb(0xF8, 0x71, 0x71)
                        } else {
                            STATUS_ACTIVE
                        }),
                );
                ui.add_space(12.0);
            }

            ui.columns(2, |cols| {
                // ── LEFT COLUMN: DPI Stages (1..5) ──
                cols[0].vertical(|ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("DPI")
                                .font(FontId::proportional(18.0))
                                .color(TEXT_PRIMARY)
                                .strong(),
                        );
                        if let Some(live_dpi) = status.current_dpi {
                            ui.add_space(10.0);
                            egui::Frame::NONE
                                .fill(with_alpha(ACCENT_CYAN, 26))
                                .stroke(Stroke::new(1.0_f32, with_alpha(ACCENT_CYAN, 140)))
                                .corner_radius(CornerRadius::same(5))
                                .inner_margin(egui::Margin::symmetric(8, 3))
                                .show(ui, |ui| {
                                    ui.label(
                                        RichText::new(format!("LIVE: {live_dpi} DPI"))
                                            .font(FontId::monospace(10.0))
                                            .color(ACCENT_CYAN)
                                            .strong(),
                                    );
                                });
                        }
                    });
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(
                            "Click SET to activate & preview a stage (also synced to HID++ Native Mode). ◆ = Shift DPI.",
                        )
                        .font(FontId::proportional(11.0))
                        .color(TEXT_MUTED),
                    );
                    ui.add_space(14.0);

                    for i in 0..5usize {
                        let is_default = draft.default_dpi_idx as usize == i;
                        let is_shift = draft.shift_dpi_idx as usize == i;
                        let bg = if is_default {
                            with_alpha(ACCENT_CYAN, 22)
                        } else {
                            BG_CARD
                        };
                        let border = if is_default {
                            ACCENT_CYAN
                        } else {
                            BORDER_SUBTLE
                        };

                        egui::Frame::NONE
                            .fill(bg)
                            .stroke(Stroke::new(1.0_f32, border))
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(egui::Margin::symmetric(14, 10))
                            .show(ui, |ui| {
                                ui.set_max_width(410.0);
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(format!("{}", i + 1))
                                            .font(FontId::monospace(12.5))
                                            .color(TEXT_SECONDARY)
                                            .strong(),
                                    );
                                    ui.add_space(8.0);

                                    let mut val = draft.dpi_stages[i];
                                    ui.spacing_mut().slider_width = 165.0;
                                    let dv = ui.add(
                                        Slider::new(&mut val, 100..=25600)
                                            .step_by(50.0)
                                            .logarithmic(true)
                                            .suffix(" DPI"),
                                    );
                                    if dv.changed() {
                                        // Round to 50 DPI steps like Logitech sensor
                                        let snapped =
                                            ((val.saturating_add(25)) / 50 * 50).clamp(100, 25600);
                                        draft.dpi_stages[i] = snapped;
                                        state.dirty = true;
                                        if is_default
                                            && (!dv.dragged()
                                                || state.last_dpi_send.elapsed()
                                                    >= Duration::from_millis(60))
                                        {
                                            state.last_dpi_send = Instant::now();
                                            let _ = hidpp_cmd_tx.send(HidppCommand::SetDpi {
                                                dpi: snapped,
                                                stage_idx: Some(i as u8),
                                            });
                                        }
                                    } else if dv.drag_stopped() && is_default {
                                        state.last_dpi_send = Instant::now();
                                        let _ = hidpp_cmd_tx.send(HidppCommand::SetDpi {
                                            dpi: draft.dpi_stages[i],
                                            stage_idx: Some(i as u8),
                                        });
                                    }

                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if ui
                                                .add(
                                                    egui::Button::new(
                                                        RichText::new(if is_default {
                                                            "DEFAULT"
                                                        } else {
                                                            "SET"
                                                        })
                                                        .font(FontId::monospace(9.5))
                                                        .color(if is_default {
                                                            ACCENT_CYAN
                                                        } else {
                                                            TEXT_SECONDARY
                                                        }),
                                                    )
                                                    .fill(Color32::TRANSPARENT)
                                                    .stroke(Stroke::new(
                                                        1.0_f32,
                                                        if is_default {
                                                            ACCENT_CYAN
                                                        } else {
                                                            BORDER_SUBTLE
                                                        },
                                                    ))
                                                    .corner_radius(CornerRadius::same(4)),
                                                )
                                                .clicked()
                                            {
                                                draft.default_dpi_idx = i as u8;
                                                state.dirty = true;
                                                let _ = hidpp_cmd_tx.send(HidppCommand::SetDpi {
                                                    dpi: draft.dpi_stages[i],
                                                    stage_idx: Some(i as u8),
                                                });
                                            }

                                            if ui
                                                .add(
                                                    egui::Button::new(
                                                        RichText::new(if is_shift { "◆" } else { "◇" })
                                                            .font(FontId::proportional(11.0))
                                                            .color(if is_shift {
                                                                ACCENT_AMBER
                                                            } else {
                                                                TEXT_MUTED
                                                            }),
                                                    )
                                                    .fill(Color32::TRANSPARENT)
                                                    .stroke(Stroke::NONE),
                                                )
                                                .on_hover_text("Set as DPI Shift stage")
                                                .clicked()
                                            {
                                                draft.shift_dpi_idx = i as u8;
                                                state.dirty = true;
                                            }
                                        },
                                    );
                                });
                            });
                        ui.add_space(8.0);
                    }

                    ui.add_space(16.0);
                    ui.label(
                        RichText::new(
                            "Note: Changes are kept locally until you click SAVE TO MOUSE.\nOnboard mode only supports simple button assignments.",
                        )
                        .font(FontId::proportional(10.5))
                        .color(TEXT_MUTED),
                    );
                });

                // ── RIGHT COLUMN: Assignments (1..11) ──
                cols[1].vertical(|ui| {
                    ui.label(
                        RichText::new("Assignments")
                            .font(FontId::proportional(18.0))
                            .color(TEXT_PRIMARY)
                            .strong(),
                    );
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("Button")
                                .font(FontId::monospace(10.0))
                                .color(TEXT_MUTED),
                        );
                        ui.add_space(120.0);
                        ui.label(
                            RichText::new("Onboard Assignment")
                                .font(FontId::monospace(10.0))
                                .color(TEXT_MUTED),
                        );
                    });
                    ui.add_space(8.0);

                    let btn_ids = [
                        "LeftClick",
                        "RightClick",
                        "Middle",
                        "Back",
                        "DpiShift",
                        "Forward",
                        "TiltLeft",
                        "TiltRight",
                        "ProfileCycle",
                        "G8",
                        "G7",
                    ];

                    ScrollArea::vertical().show(ui, |ui| {
                        for i in 0..11usize {
                            let is_pressed = pressed_buttons.contains(btn_ids[i]);
                            let is_locked = i < 2; // M1/M2 locked like G HUB / OMM
                            let cur_bytes = draft.buttons[i];
                            let cur_label = decode_onboard_button_4b(cur_bytes);
                            let label_color = if is_locked {
                                TEXT_MUTED
                            } else if cur_label == "G-Shift" {
                                Color32::from_rgb(0xFB, 0x71, 0x85)
                            } else {
                                TEXT_PRIMARY
                            };

                            let row_bg = if is_pressed {
                                with_alpha(STATUS_ACTIVE, 34)
                            } else {
                                Color32::TRANSPARENT
                            };
                            let (row_rect, _) = ui.allocate_exact_size(
                                Vec2::new(ui.available_width().min(500.0), 34.0),
                                Sense::hover(),
                            );
                            if is_pressed {
                                ui.painter().rect_filled(
                                    row_rect,
                                    CornerRadius::same(6),
                                    row_bg,
                                );
                                ui.painter().rect_stroke(
                                    row_rect,
                                    CornerRadius::same(6),
                                    Stroke::new(1.0_f32, with_alpha(STATUS_ACTIVE, 160)),
                                    StrokeKind::Inside,
                                );
                            }

                            ui.allocate_new_ui(
                                egui::UiBuilder::new().max_rect(row_rect),
                                |ui| {
                                    ui.horizontal_centered(|ui| {
                                        ui.add_space(6.0);
                                        ui.label(
                                            RichText::new(format!("{:>2}", i + 1))
                                                .font(FontId::monospace(11.5))
                                                .color(if is_pressed {
                                                    STATUS_ACTIVE
                                                } else {
                                                    TEXT_SECONDARY
                                                })
                                                .strong(),
                                        );
                                        ui.add_space(8.0);
                                        ui.allocate_ui(Vec2::new(122.0, 26.0), |ui| {
                                            ui.label(
                                                RichText::new(ONBOARD_BUTTON_LABELS[i])
                                                    .font(FontId::proportional(11.0))
                                                    .color(if is_pressed {
                                                        STATUS_ACTIVE
                                                    } else {
                                                        TEXT_SECONDARY
                                                    }),
                                            );
                                        });

                                        if is_locked {
                                            egui::Frame::NONE
                                                .fill(BG_CARD)
                                                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                                                .corner_radius(CornerRadius::same(6))
                                                .inner_margin(egui::Margin::symmetric(10, 5))
                                                .show(ui, |ui| {
                                                    ui.set_min_width(240.0);
                                                    ui.label(
                                                        RichText::new(cur_label)
                                                            .font(FontId::proportional(11.5))
                                                            .color(TEXT_MUTED),
                                                    );
                                                });
                                        } else {
                                            let combo_id = format!("onboard_btn_{i}");
                                            let mut next_bytes = cur_bytes;
                                            let search_lc = state.key_search.trim().to_ascii_lowercase();
                                            let resp = ComboBox::from_id_salt(combo_id)
                                                .width(260.0)
                                                .height(420.0)
                                                .selected_text(
                                                    RichText::new(&cur_label)
                                                        .font(FontId::proportional(11.5))
                                                        .color(label_color),
                                                )
                                                .show_ui(ui, |ui| {
                                                    ui.add(
                                                        egui::TextEdit::singleline(
                                                            &mut state.key_search,
                                                        )
                                                        .hint_text("Search keys (e.g. F13, Ctrl, Home)...")
                                                        .desired_width(236.0),
                                                    );
                                                    ui.separator();
                                                    let mut any_match = false;
                                                    for &(group_name, items) in ONBOARD_PRESET_GROUPS {
                                                        let matching: Vec<_> = items
                                                            .iter()
                                                            .filter(|(name, _)| {
                                                                search_lc.is_empty()
                                                                    || name
                                                                        .to_ascii_lowercase()
                                                                        .contains(&search_lc)
                                                                    || group_name
                                                                        .to_ascii_lowercase()
                                                                        .contains(&search_lc)
                                                            })
                                                            .collect();
                                                        if matching.is_empty() {
                                                            continue;
                                                        }
                                                        any_match = true;
                                                        ui.add_space(4.0);
                                                        ui.label(
                                                            RichText::new(group_name)
                                                                .font(FontId::monospace(9.5))
                                                                .color(ACCENT_CYAN)
                                                                .strong(),
                                                        );
                                                        for &(preset_name, preset_bytes) in matching {
                                                            let selected = preset_bytes == cur_bytes;
                                                            if ui
                                                                .selectable_label(selected, preset_name)
                                                                .clicked()
                                                            {
                                                                next_bytes = preset_bytes;
                                                                state.key_search.clear();
                                                            }
                                                        }
                                                    }
                                                    if !any_match {
                                                        ui.label(
                                                            RichText::new("No matching keys")
                                                                .font(FontId::proportional(11.0))
                                                                .color(TEXT_MUTED),
                                                        );
                                                    }
                                                });
                                            let _ = resp;
                                            if next_bytes != cur_bytes {
                                                draft.buttons[i] = next_bytes;
                                                state.dirty = true;
                                            }
                                        }
                                    });
                                },
                            );
                            ui.add_space(4.0);
                        }
                    });
                });
            });
        });
}

// Keep helper import live if needed for styling tweaks later
#[allow(dead_code)]
fn _unused_style_refs() {
    let _ = (BG_CARD_HOVER, BORDER_BRIGHT);
}
