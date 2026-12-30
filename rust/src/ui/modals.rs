use crate::config::{
    AppConfig, FocusOnHoverMode, GlobalShortcutsConfig, NotificationMode, ProfileMeta,
    SnapTapMode,
};
use crate::engine::{ActivityEntry, EngineEvent};
use crate::tray::is_startup_enabled;
use crate::ui::theme::{
    with_alpha, ACCENT_AMBER, ACCENT_BLUE, ACCENT_CYAN, ACCENT_VIOLET, BG_CARD, BG_CARD_HOVER,
    BG_INPUT, BG_ROOT, BORDER_BRIGHT, BORDER_SUBTLE, STATUS_ACTIVE, STATUS_DANGER, STATUS_MINT,
    TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY,
};
use egui::{Color32, CornerRadius, FontId, RichText, Stroke, Vec2};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

pub const HW_KEY_OPTIONS: &[&str] = &[
    "",
    // Default Native Mouse / Logitech Keys
    "LeftClick",
    "RightClick",
    "Middle",
    "Back",
    "Forward",
    "DpiShift",
    "TiltLeft",
    "TiltRight",
    "ProfileCycle",
    "DpiUp",
    "DpiDown",
    // Standard Windows Mouse Keys
    "MButton",
    "XButton1",
    "XButton2",
    "WheelUp",
    "WheelDown",
    "WheelLeft",
    "WheelRight",
    // Virtual F-Keys (F13–F24)
    "F13",
    "F14",
    "F15",
    "F16",
    "F17",
    "F18",
    "F19",
    "F20",
    "F21",
    "F22",
    "F23",
    "F24",
];

fn hw_key_display_label(opt: &str) -> &'static str {
    match opt {
        "" => "None (Virtual / Scroll)",
        "LeftClick" => "LeftClick (Default M1)",
        "RightClick" => "RightClick (Default M2)",
        "Middle" => "Middle (Default M3)",
        "Back" => "Back (Default G4)",
        "Forward" => "Forward (Default G5)",
        "DpiShift" => "DpiShift (Default Sniper)",
        "TiltLeft" => "TiltLeft (Default Tilt L)",
        "TiltRight" => "TiltRight (Default Tilt R)",
        "ProfileCycle" => "ProfileCycle (Default G9)",
        "DpiUp" => "DpiUp (Default G8)",
        "DpiDown" => "DpiDown (Default G7)",
        "MButton" => "MButton (Mouse 3)",
        "XButton1" => "XButton1 (Mouse 4 / Back)",
        "XButton2" => "XButton2 (Mouse 5 / Forward)",
        "WheelUp" => "WheelUp (Scroll Up)",
        "WheelDown" => "WheelDown (Scroll Down)",
        "WheelLeft" => "WheelLeft (Tilt Left)",
        "WheelRight" => "WheelRight (Tilt Right)",
        _ => "",
    }
}

pub struct ButtonConfigModal {
    pub btn_id: String,
    pub name: String,
    pub tag: String,
    pub side: String,
    pub hw_key: String,
}

impl ButtonConfigModal {
    pub fn open_for(config: &AppConfig, btn_id: &str) -> Option<Self> {
        let b = config.button_layouts.iter().find(|x| x.id == btn_id)?;
        Some(Self {
            btn_id: b.id.clone(),
            name: b.name.clone(),
            tag: b.tag.clone(),
            side: b.side.clone(),
            hw_key: b.hw_key.clone(),
        })
    }

    pub fn render(
        &mut self,
        ctx: &egui::Context,
        config: &AppConfig,
    ) -> (bool, Option<EngineEvent>) {
        let mut keep_open = true;
        let mut close_inside = false;
        let mut event = None;

        egui::Window::new(format!("Configure Hardware Button — {}", self.btn_id))
            .open(&mut keep_open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                egui::Grid::new("hw_btn_grid")
                    .num_columns(2)
                    .spacing([12.0, 8.0])
                    .show(ui, |ui| {
                        ui.label(RichText::new("Name:").color(TEXT_MUTED));
                        ui.add(egui::TextEdit::singleline(&mut self.name).desired_width(240.0));
                        ui.end_row();

                        ui.label(RichText::new("Short Tag:").color(TEXT_MUTED));
                        ui.add(egui::TextEdit::singleline(&mut self.tag).desired_width(120.0));
                        ui.end_row();

                        ui.label(RichText::new("Card Side:").color(TEXT_MUTED));
                        ui.horizontal(|ui| {
                            ui.radio_value(&mut self.side, "left".to_string(), "Left");
                            ui.radio_value(&mut self.side, "right".to_string(), "Right");
                        });
                        ui.end_row();

                        ui.label(RichText::new("Hardware Key:").color(TEXT_MUTED));
                        let display = {
                            let friendly = hw_key_display_label(&self.hw_key);
                            if !friendly.is_empty() {
                                friendly.to_string()
                            } else {
                                self.hw_key.clone()
                            }
                        };
                        egui::ComboBox::from_id_salt("hw_key_combo")
                            .selected_text(display)
                            .width(260.0)
                            .height(380.0)
                            .show_ui(ui, |ui| {
                                for &opt in HW_KEY_OPTIONS {
                                    let owner = if opt.is_empty() {
                                        None
                                    } else {
                                        config
                                            .hw_key_to_button
                                            .get(opt)
                                            .filter(|b| b.as_str() != self.btn_id)
                                    };
                                    let base = {
                                        let friendly = hw_key_display_label(opt);
                                        if !friendly.is_empty() {
                                            friendly.to_string()
                                        } else {
                                            opt.to_string()
                                        }
                                    };
                                    let text = if let Some(b) = owner {
                                        format!("{base}  [in use: {b}]")
                                    } else {
                                        base
                                    };
                                    ui.selectable_value(&mut self.hw_key, opt.to_string(), text);
                                }
                            });
                        ui.end_row();
                    });

                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if ui.button("Cancel").clicked() {
                        close_inside = true;
                    }
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("Reset All to Defaults")
                                    .color(ACCENT_AMBER)
                                    .small(),
                            )
                            .fill(with_alpha(ACCENT_AMBER, 20))
                            .stroke(Stroke::new(1.0_f32, with_alpha(ACCENT_AMBER, 130))),
                        )
                        .on_hover_text(
                            "Reset all mouse buttons to default native keys instead of F13–F24",
                        )
                        .clicked()
                    {
                        event = Some(EngineEvent::ResetHardwareKeysToDefaults);
                        close_inside = true;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let save = egui::Button::new(
                            RichText::new("Save Button").color(Color32::WHITE).strong(),
                        )
                        .fill(ACCENT_BLUE)
                        .stroke(Stroke::new(1.0_f32, ACCENT_CYAN));
                        if ui.add(save).clicked() {
                            event = Some(EngineEvent::UpdateButtonConfig {
                                btn_id: self.btn_id.clone(),
                                name: self.name.clone(),
                                tag: self.tag.clone(),
                                side: self.side.clone(),
                                hw_key: self.hw_key.clone(),
                            });
                            close_inside = true;
                        }
                    });
                });
            });

        (keep_open && !close_inside, event)
    }
}

pub enum ProfileModalMode {
    Create,
    Edit { original_name: String },
}

pub struct ProfileModal {
    pub mode: ProfileModalMode,
    pub name: String,
    pub target_exe: String,
    pub desc: String,
    pub switch_on_hover: bool,
    pub focus_on_hover: bool,
    pub osd_icon_only: bool,
    pub is_default: bool,
    pub icon: String,
    running_apps: Vec<(String, String, PathBuf)>,
    app_filter: String,
    icon_cache: crate::ui::icon_extract::RunningAppIconCache,
}

const PROFILE_ICON_PRESETS: &[(&str, &str)] = &[
    ("auto", "App Icon"),
    ("game", "Game"),
    ("code", "Code"),
    ("chrome", "Browser"),
    ("media", "Media"),
    ("creative", "Creative"),
];

fn draw_pill_toggle(ui: &mut egui::Ui, value: &mut bool) -> egui::Response {
    let desired = Vec2::new(40.0, 22.0);
    let (rect, mut resp) = ui.allocate_exact_size(desired, egui::Sense::click());
    if resp.clicked() {
        *value = !*value;
        resp.mark_changed();
    }
    let p = ui.painter();
    let track_col = if *value {
        STATUS_ACTIVE
    } else {
        Color32::from_rgb(0x2A, 0x33, 0x45)
    };
    p.rect_filled(rect, egui::CornerRadius::same(11), track_col);
    p.rect_stroke(
        rect,
        egui::CornerRadius::same(11),
        Stroke::new(
            1.0_f32,
            if *value {
                with_alpha(STATUS_ACTIVE, 200)
            } else {
                BORDER_BRIGHT
            },
        ),
        egui::StrokeKind::Inside,
    );
    let knob_x = if *value {
        rect.right() - 11.0
    } else {
        rect.left() + 11.0
    };
    p.circle_filled(
        egui::Pos2::new(knob_x, rect.center().y),
        8.0,
        if *value {
            Color32::WHITE
        } else {
            Color32::from_rgb(0xCB, 0xD5, 0xE1)
        },
    );
    resp
}

fn draw_kbd_chip(ui: &mut egui::Ui, text: &str) {
    egui::Frame::NONE
        .fill(Color32::from_rgb(0x18, 0x20, 0x30))
        .stroke(Stroke::new(1.0_f32, BORDER_BRIGHT))
        .corner_radius(egui::CornerRadius::same(4))
        .inner_margin(egui::Margin::symmetric(6, 2))
        .show(ui, |ui| {
            ui.label(
                RichText::new(text)
                    .monospace()
                    .size(9.5)
                    .strong()
                    .color(TEXT_PRIMARY),
            );
        });
}

fn draw_preset_mini_icon(painter: &egui::Painter, rect: egui::Rect, id: &str, col: Color32) {
    let c = rect.center();
    let s = Stroke::new(1.6_f32, col);
    match id {
        "auto" => {
            // Lightning bolt
            painter.line_segment([c + Vec2::new(1.0, -6.5), c + Vec2::new(-3.5, 0.5)], s);
            painter.line_segment([c + Vec2::new(-3.5, 0.5), c + Vec2::new(1.5, 0.5)], s);
            painter.line_segment([c + Vec2::new(1.5, 0.5), c + Vec2::new(-1.5, 6.5)], s);
        }
        "game" => {
            // Gamepad outline
            let r = egui::Rect::from_center_size(c, Vec2::new(13.0, 8.5));
            painter.rect_stroke(r, egui::CornerRadius::same(4), s, egui::StrokeKind::Inside);
            painter.circle_filled(c + Vec2::new(-3.0, 0.0), 1.3, col);
            painter.circle_filled(c + Vec2::new(3.0, -1.0), 1.1, col);
            painter.circle_filled(c + Vec2::new(4.3, 1.0), 1.1, col);
        }
        "code" => {
            // < >
            painter.line_segment([c + Vec2::new(-2.0, -4.5), c + Vec2::new(-6.0, 0.0)], s);
            painter.line_segment([c + Vec2::new(-6.0, 0.0), c + Vec2::new(-2.0, 4.5)], s);
            painter.line_segment([c + Vec2::new(2.0, -4.5), c + Vec2::new(6.0, 0.0)], s);
            painter.line_segment([c + Vec2::new(6.0, 0.0), c + Vec2::new(2.0, 4.5)], s);
        }
        "chrome" => {
            // Globe
            painter.circle_stroke(c, 5.8, s);
            painter.line_segment([c + Vec2::new(-5.5, 0.0), c + Vec2::new(5.5, 0.0)], s);
            painter.line_segment([c + Vec2::new(0.0, -5.5), c + Vec2::new(0.0, 5.5)], s);
        }
        "media" => {
            // Music note
            painter.line_segment([c + Vec2::new(-2.0, 4.5), c + Vec2::new(-2.0, -4.5)], s);
            painter.line_segment([c + Vec2::new(-2.0, -4.5), c + Vec2::new(4.5, -5.5)], s);
            painter.line_segment([c + Vec2::new(4.5, -5.5), c + Vec2::new(4.5, 3.0)], s);
            painter.circle_filled(c + Vec2::new(-3.8, 4.5), 2.0, col);
            painter.circle_filled(c + Vec2::new(2.7, 3.0), 2.0, col);
        }
        _ => {
            // Palette / Creative
            painter.circle_stroke(c, 5.8, s);
            painter.circle_filled(c + Vec2::new(-2.2, -2.0), 1.3, col);
            painter.circle_filled(c + Vec2::new(2.0, -2.2), 1.3, col);
            painter.circle_filled(c + Vec2::new(2.2, 2.0), 1.3, col);
        }
    }
}

impl ProfileModal {
    pub fn create() -> Self {
        Self {
            mode: ProfileModalMode::Create,
            name: String::new(),
            target_exe: String::new(),
            desc: String::new(),
            switch_on_hover: false,
            focus_on_hover: false,
            osd_icon_only: false,
            is_default: false,
            icon: "auto".to_string(),
            running_apps: crate::window_monitor::list_running_windows(),
            app_filter: String::new(),
            icon_cache: crate::ui::icon_extract::RunningAppIconCache::default(),
        }
    }

    pub fn edit(name: &str, meta: &ProfileMeta) -> Self {
        Self {
            mode: ProfileModalMode::Edit {
                original_name: name.to_string(),
            },
            name: name.to_string(),
            target_exe: meta.target_exe.clone(),
            desc: meta.desc.clone(),
            switch_on_hover: meta.switch_on_hover,
            focus_on_hover: meta.focus_on_hover,
            osd_icon_only: meta.osd_icon_only,
            is_default: meta.is_default,
            icon: meta.icon.clone(),
            running_apps: crate::window_monitor::list_running_windows(),
            app_filter: String::new(),
            icon_cache: crate::ui::icon_extract::RunningAppIconCache::default(),
        }
    }

    fn toggle_exe(&mut self, exe: &str) {
        let mut parts: Vec<String> = self
            .target_exe
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        if let Some(pos) = parts.iter().position(|p| p.eq_ignore_ascii_case(exe)) {
            parts.remove(pos);
        } else {
            parts.push(exe.to_string());
            if self.name.trim().is_empty() {
                let stem = exe
                    .trim_end_matches(".exe")
                    .trim_end_matches(".EXE")
                    .to_string();
                self.name = stem;
            }
        }
        self.target_exe = parts.join(", ");
    }

    pub fn render_full_page(
        &mut self,
        ctx: &egui::Context,
        asset_root: Option<&Path>,
    ) -> (bool, Vec<EngineEvent>) {
        let mut keep_open = true;
        let mut events = Vec::new();
        let is_create = matches!(self.mode, ProfileModalMode::Create);
        let heading = if is_create {
            "CREATE APP PROFILE"
        } else {
            "EDIT APP PROFILE"
        };

        let screen = ctx.screen_rect();
        egui::Area::new(egui::Id::new("profile_modal_fullpage"))
            .fixed_pos(screen.min)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                ui.set_min_size(screen.size());
                ui.set_max_size(screen.size());

                // Solid dark backdrop matching Web UI
                ui.painter().rect_filled(screen, egui::CornerRadius::ZERO, BG_ROOT);

                let pad_rect = screen.shrink2(Vec2::new(16.0, 14.0));
                ui.painter().rect_filled(
                    pad_rect,
                    egui::CornerRadius::same(12),
                    Color32::from_rgb(0x0D, 0x11, 0x1C),
                );
                ui.painter().rect_stroke(
                    pad_rect,
                    egui::CornerRadius::same(12),
                    Stroke::new(1.0_f32, BORDER_SUBTLE),
                    egui::StrokeKind::Inside,
                );

                // Split into Header / Body / Footer manually with exact geometry
                let header_h = 64.0;
                let footer_h = 64.0;
                let header_rect =
                    egui::Rect::from_min_size(pad_rect.min, Vec2::new(pad_rect.width(), header_h));
                let footer_rect = egui::Rect::from_min_size(
                    egui::Pos2::new(pad_rect.left(), pad_rect.bottom() - footer_h),
                    Vec2::new(pad_rect.width(), footer_h),
                );
                let body_rect = egui::Rect::from_min_max(
                    egui::Pos2::new(pad_rect.left(), header_rect.bottom()),
                    egui::Pos2::new(pad_rect.right(), footer_rect.top()),
                );

                // Header divider + Footer divider
                ui.painter().line_segment(
                    [
                        egui::Pos2::new(header_rect.left(), header_rect.bottom()),
                        egui::Pos2::new(header_rect.right(), header_rect.bottom()),
                    ],
                    Stroke::new(1.0_f32, BORDER_SUBTLE),
                );
                ui.painter().line_segment(
                    [
                        egui::Pos2::new(footer_rect.left(), footer_rect.top()),
                        egui::Pos2::new(footer_rect.right(), footer_rect.top()),
                    ],
                    Stroke::new(1.0_f32, BORDER_SUBTLE),
                );

                // ── HEADER ──
                ui.allocate_new_ui(
                    egui::UiBuilder::new().max_rect(header_rect.shrink2(Vec2::new(24.0, 12.0))),
                    |ui| {
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 2.0;
                                ui.label(
                                    RichText::new(heading)
                                        .size(16.0)
                                        .strong()
                                        .color(TEXT_PRIMARY),
                                );
                                ui.label(
                                    RichText::new(
                                        "Configure auto-switching application targets, or press Ctrl+Shift+F2 on any window to create instantly",
                                    )
                                    .size(11.0)
                                    .color(TEXT_MUTED),
                                );
                            });
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new("×").size(20.0).color(TEXT_SECONDARY),
                                            )
                                            .fill(Color32::TRANSPARENT)
                                            .stroke(Stroke::NONE),
                                        )
                                        .clicked()
                                    {
                                        keep_open = false;
                                    }
                                },
                            );
                        });
                    },
                );

                // ── BODY (Left 340px Form | Right Full-Width 2-Col Open Windows Grid) ──
                let inner_body = body_rect.shrink2(Vec2::new(22.0, 16.0));
                let left_w = 340.0_f32.min(inner_body.width() * 0.40);
                let left_rect = egui::Rect::from_min_size(
                    inner_body.min,
                    Vec2::new(left_w, inner_body.height()),
                );
                let right_rect = egui::Rect::from_min_max(
                    egui::Pos2::new(left_rect.right() + 26.0, inner_body.top()),
                    inner_body.max,
                );

                // Subtle vertical divider between columns
                ui.painter().line_segment(
                    [
                        egui::Pos2::new(left_rect.right() + 13.0, body_rect.top()),
                        egui::Pos2::new(left_rect.right() + 13.0, body_rect.bottom()),
                    ],
                    Stroke::new(1.0_f32, BORDER_SUBTLE),
                );

                // ── LEFT COLUMN ──
                ui.allocate_new_ui(egui::UiBuilder::new().max_rect(left_rect), |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("prof_left_col_scroll")
                        .show(ui, |ui| {
                            // QUICK SHORTCUT card with keycaps
                            egui::Frame::NONE
                                .fill(with_alpha(ACCENT_CYAN, 16))
                                .stroke(Stroke::new(1.0_f32, with_alpha(ACCENT_CYAN, 100)))
                                .corner_radius(egui::CornerRadius::same(10))
                                .inner_margin(egui::Margin::symmetric(12, 10))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new("QUICK SHORTCUT")
                                                .monospace()
                                                .size(9.5)
                                                .strong()
                                                .color(ACCENT_CYAN),
                                        );
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                ui.spacing_mut().item_spacing.x = 3.0;
                                                draw_kbd_chip(ui, "F2");
                                                ui.label(RichText::new("+").size(9.0).color(TEXT_MUTED));
                                                draw_kbd_chip(ui, "Shift");
                                                ui.label(RichText::new("+").size(9.0).color(TEXT_MUTED));
                                                draw_kbd_chip(ui, "Ctrl");
                                            },
                                        );
                                    });
                                    ui.add_space(4.0);
                                    ui.label(
                                        RichText::new(
                                            "Press Ctrl + Shift + F2 anywhere in Windows to instantly create a profile bound to your active focused window.",
                                        )
                                        .size(10.0)
                                        .color(TEXT_SECONDARY),
                                    );
                                });
                            ui.add_space(12.0);

                            ui.label(
                                RichText::new("Profile Name:")
                                    .size(11.0)
                                    .color(TEXT_SECONDARY),
                            );
                            ui.add_space(4.0);
                            ui.add_enabled(
                                is_create || !self.is_default,
                                egui::TextEdit::singleline(&mut self.name)
                                    .hint_text("e.g. Blender, BlueStacks, Elden Ring, Photoshop")
                                    .margin(egui::Margin::symmetric(10, 8))
                                    .desired_width(f32::INFINITY),
                            );
                            ui.add_space(12.0);

                            if self.is_default && !is_create {
                                egui::Frame::NONE
                                    .fill(with_alpha(ACCENT_AMBER, 20))
                                    .stroke(Stroke::new(1.0_f32, with_alpha(ACCENT_AMBER, 110)))
                                    .corner_radius(egui::CornerRadius::same(8))
                                    .inner_margin(egui::Margin::symmetric(12, 9))
                                    .show(ui, |ui| {
                                        ui.label(
                                            RichText::new("System Default Profile")
                                                .size(11.0)
                                                .strong()
                                                .color(ACCENT_AMBER),
                                        );
                                        ui.label(
                                            RichText::new(
                                                "Activates automatically whenever no specific app profile is focused.",
                                            )
                                            .size(10.0)
                                            .color(TEXT_MUTED),
                                        );
                                    });
                            } else {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new("Target Executable(s):")
                                            .size(11.0)
                                            .color(TEXT_SECONDARY),
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if ui
                                                .add(
                                                    egui::Button::new(
                                                        RichText::new("↻ Rescan Apps")
                                                            .size(10.0)
                                                            .color(ACCENT_CYAN),
                                                    )
                                                    .fill(with_alpha(ACCENT_CYAN, 20))
                                                    .stroke(Stroke::new(
                                                        1.0_f32,
                                                        with_alpha(ACCENT_CYAN, 110),
                                                    ))
                                                    .corner_radius(egui::CornerRadius::same(6)),
                                                )
                                                .clicked()
                                            {
                                                self.running_apps =
                                                    crate::window_monitor::list_running_windows();
                                            }
                                        },
                                    );
                                });
                                ui.add_space(4.0);
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.target_exe)
                                        .hint_text("e.g. vivaldi.exe, chrome.exe, brave.exe")
                                        .margin(egui::Margin::symmetric(10, 8))
                                        .desired_width(f32::INFINITY),
                                );
                                ui.add_space(3.0);
                                ui.label(
                                    RichText::new(
                                        "Assign multiple executables separated by commas. Click any window card on the right to toggle or add it instantly.",
                                    )
                                    .size(9.5)
                                    .color(TEXT_MUTED),
                                );
                            }
                            ui.add_space(12.0);

                            // Switch on Mouse Hover — real sliding pill toggle card!
                            egui::Frame::NONE
                                .fill(if self.switch_on_hover {
                                    with_alpha(STATUS_ACTIVE, 18)
                                } else {
                                    BG_CARD
                                })
                                .stroke(Stroke::new(
                                    1.0_f32,
                                    if self.switch_on_hover {
                                        with_alpha(STATUS_ACTIVE, 140)
                                    } else {
                                        BORDER_SUBTLE
                                    },
                                ))
                                .corner_radius(egui::CornerRadius::same(10))
                                .inner_margin(egui::Margin::symmetric(12, 10))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        draw_pill_toggle(ui, &mut self.switch_on_hover);
                                        ui.add_space(8.0);
                                        ui.vertical(|ui| {
                                            ui.spacing_mut().item_spacing.y = 2.0;
                                            ui.label(
                                                RichText::new("Switch on Mouse Hover")
                                                    .size(11.5)
                                                    .strong()
                                                    .color(TEXT_PRIMARY),
                                            );
                                            ui.label(
                                                RichText::new(
                                                    "Instantly activate this profile when cursor hovers over the app window (no click or focus needed)",
                                                )
                                                .size(9.5)
                                                .color(TEXT_MUTED),
                                            );
                                        });
                                    });
                                });
                            ui.add_space(8.0);

                            // Focus Window on Hover — real sliding pill toggle card!
                            egui::Frame::NONE
                                .fill(if self.focus_on_hover {
                                    with_alpha(ACCENT_CYAN, 18)
                                } else {
                                    BG_CARD
                                })
                                .stroke(Stroke::new(
                                    1.0_f32,
                                    if self.focus_on_hover {
                                        with_alpha(ACCENT_CYAN, 140)
                                    } else {
                                        BORDER_SUBTLE
                                    },
                                ))
                                .corner_radius(egui::CornerRadius::same(10))
                                .inner_margin(egui::Margin::symmetric(12, 10))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        draw_pill_toggle(ui, &mut self.focus_on_hover);
                                        ui.add_space(8.0);
                                        ui.vertical(|ui| {
                                            ui.spacing_mut().item_spacing.y = 2.0;
                                            ui.label(
                                                RichText::new("Focus Window on Hover")
                                                    .size(11.5)
                                                    .strong()
                                                    .color(TEXT_PRIMARY),
                                            );
                                            ui.label(
                                                RichText::new(
                                                    "Automatically bring windows into focus when cursor hovers over them while this profile is active",
                                                )
                                                .size(9.5)
                                                .color(TEXT_MUTED),
                                            );
                                        });
                                    });
                                });
                            ui.add_space(12.0);

                            // Profile Icon preset strip (matches Web UI icon tiles!)
                            ui.label(
                                RichText::new("Profile Icon:")
                                    .size(11.0)
                                    .color(TEXT_SECONDARY),
                            );
                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                for &(id, lbl) in PROFILE_ICON_PRESETS {
                                    let sel = self.icon == id;
                                    let (tile_rect, resp) = ui.allocate_exact_size(
                                        Vec2::new(50.0, 52.0),
                                        egui::Sense::click(),
                                    );
                                    if resp.clicked() {
                                        self.icon = id.to_string();
                                    }
                                    let p = ui.painter();
                                    p.rect_filled(
                                        tile_rect,
                                        egui::CornerRadius::same(8),
                                        if sel {
                                            with_alpha(ACCENT_CYAN, 26)
                                        } else if resp.hovered() {
                                            BG_CARD_HOVER
                                        } else {
                                            BG_CARD
                                        },
                                    );
                                    p.rect_stroke(
                                        tile_rect,
                                        egui::CornerRadius::same(8),
                                        Stroke::new(
                                            1.0_f32,
                                            if sel { ACCENT_CYAN } else { BORDER_SUBTLE },
                                        ),
                                        egui::StrokeKind::Inside,
                                    );
                                    let ico_rect = egui::Rect::from_center_size(
                                        egui::Pos2::new(tile_rect.center().x, tile_rect.top() + 19.0),
                                        Vec2::splat(16.0),
                                    );
                                    draw_preset_mini_icon(
                                        p,
                                        ico_rect,
                                        id,
                                        if sel { ACCENT_CYAN } else { TEXT_SECONDARY },
                                    );
                                    p.text(
                                        egui::Pos2::new(tile_rect.center().x, tile_rect.bottom() - 10.0),
                                        egui::Align2::CENTER_CENTER,
                                        lbl,
                                        FontId::proportional(8.8),
                                        if sel { ACCENT_CYAN } else { TEXT_MUTED },
                                    );
                                }
                            });
                            ui.add_space(12.0);

                            // Real-Time Auto-Switch & Hover info box
                            egui::Frame::NONE
                                .fill(with_alpha(ACCENT_CYAN, 14))
                                .stroke(Stroke::new(1.0_f32, with_alpha(ACCENT_CYAN, 80)))
                                .corner_radius(egui::CornerRadius::same(10))
                                .inner_margin(egui::Margin::symmetric(12, 10))
                                .show(ui, |ui| {
                                    ui.label(
                                        RichText::new("Real-Time Auto-Switch & Hover")
                                            .size(10.5)
                                            .strong()
                                            .color(ACCENT_CYAN),
                                    );
                                    ui.add_space(3.0);
                                    ui.label(
                                        RichText::new(
                                            "Profiles switch automatically when bound apps receive focus. Enable Switch on Mouse Hover to activate this profile the moment your cursor enters its window without clicking!",
                                        )
                                        .size(9.5)
                                        .color(TEXT_SECONDARY),
                                    );
                                });
                        });
                });

                // ── RIGHT COLUMN: PICK FROM OPEN WINDOWS (2-Column Real Icon Cards!) ──
                ui.allocate_new_ui(egui::UiBuilder::new().max_rect(right_rect), |ui| {
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            ui.label(
                                RichText::new("PICK FROM OPEN WINDOWS")
                                    .size(12.0)
                                    .strong()
                                    .color(TEXT_PRIMARY),
                            );
                            ui.label(
                                RichText::new(
                                    "Click any running window card below to bind it to this profile",
                                )
                                .size(10.5)
                                .color(TEXT_MUTED),
                            );
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut self.app_filter)
                                    .hint_text("Filter running apps...")
                                    .margin(egui::Margin::symmetric(10, 6))
                                    .desired_width(210.0),
                            );
                        });
                    });
                    ui.add_space(14.0);

                    let selected_exes: Vec<String> = self
                        .target_exe
                        .split(',')
                        .map(|s| s.trim().to_ascii_lowercase())
                        .filter(|s| !s.is_empty())
                        .collect();
                    let filter_lc = self.app_filter.trim().to_ascii_lowercase();
                    let filtered: Vec<(String, String, PathBuf)> = self
                        .running_apps
                        .iter()
                        .filter(|(exe, title, _)| {
                            filter_lc.is_empty()
                                || exe.to_ascii_lowercase().contains(&filter_lc)
                                || title.to_ascii_lowercase().contains(&filter_lc)
                        })
                        .cloned()
                        .collect();

                    let mut clicked_exe: Option<String> = None;
                    egui::ScrollArea::vertical()
                        .id_salt("prof_running_apps_grid")
                        .show(ui, |ui| {
                            if filtered.is_empty() {
                                ui.add_space(24.0);
                                ui.label(
                                    RichText::new("No matching open windows found. Click Rescan Apps.")
                                        .size(11.5)
                                        .color(TEXT_MUTED),
                                );
                            }
                            let col_gap = 12.0;
                            let card_w = ((ui.available_width() - col_gap) * 0.5).max(180.0);
                            let card_h = 58.0;

                            for pair in filtered.chunks(2) {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = col_gap;
                                    for (exe, title, exe_path) in pair {
                                        let active =
                                            selected_exes.contains(&exe.to_ascii_lowercase());
                                        let (rect, resp) = ui.allocate_exact_size(
                                            Vec2::new(card_w, card_h),
                                            egui::Sense::click(),
                                        );
                                        if resp.clicked() {
                                            clicked_exe = Some(exe.clone());
                                        }
                                        let p = ui.painter();
                                        p.rect_filled(
                                            rect,
                                            egui::CornerRadius::same(10),
                                            if active {
                                                with_alpha(ACCENT_CYAN, 24)
                                            } else if resp.hovered() {
                                                BG_CARD_HOVER
                                            } else {
                                                BG_CARD
                                            },
                                        );
                                        p.rect_stroke(
                                            rect,
                                            egui::CornerRadius::same(10),
                                            Stroke::new(
                                                1.0_f32,
                                                if active {
                                                    ACCENT_CYAN
                                                } else if resp.hovered() {
                                                    BORDER_BRIGHT
                                                } else {
                                                    BORDER_SUBTLE
                                                },
                                            ),
                                            egui::StrokeKind::Inside,
                                        );

                                        // Icon box (34x34)
                                        let ico_rect = egui::Rect::from_min_size(
                                            egui::Pos2::new(rect.left() + 12.0, rect.center().y - 17.0),
                                            Vec2::splat(34.0),
                                        );
                                        p.rect_filled(
                                            ico_rect,
                                            egui::CornerRadius::same(8),
                                            Color32::from_rgb(0x16, 0x1D, 0x2C),
                                        );
                                        if let Some(tex) = self.icon_cache.get_or_load(
                                            ctx,
                                            exe,
                                            exe_path,
                                            asset_root,
                                        ) {
                                            p.image(
                                                tex.id(),
                                                ico_rect.shrink(3.0),
                                                egui::Rect::from_min_max(
                                                    egui::Pos2::ZERO,
                                                    egui::Pos2::new(1.0, 1.0),
                                                ),
                                                Color32::WHITE,
                                            );
                                        } else {
                                            let initial = exe
                                                .chars()
                                                .next()
                                                .unwrap_or('?')
                                                .to_ascii_uppercase()
                                                .to_string();
                                            p.text(
                                                ico_rect.center(),
                                                egui::Align2::CENTER_CENTER,
                                                initial,
                                                FontId::proportional(14.0),
                                                ACCENT_CYAN,
                                            );
                                        }

                                        // Title + exe text
                                        let max_chars = ((card_w - 66.0) / 6.5).max(16.0) as usize;
                                        let disp_title = if title.chars().count() > max_chars {
                                            format!(
                                                "{}…",
                                                title.chars().take(max_chars).collect::<String>()
                                            )
                                        } else {
                                            title.clone()
                                        };
                                        let tx = ico_rect.right() + 12.0;
                                        p.text(
                                            egui::Pos2::new(tx, rect.center().y - 9.0),
                                            egui::Align2::LEFT_CENTER,
                                            disp_title,
                                            FontId::proportional(11.5),
                                            TEXT_PRIMARY,
                                        );
                                        p.text(
                                            egui::Pos2::new(tx, rect.center().y + 9.0),
                                            egui::Align2::LEFT_CENTER,
                                            exe,
                                            FontId::monospace(9.8),
                                            ACCENT_CYAN,
                                        );
                                    }
                                });
                                ui.add_space(10.0);
                            }
                        });
                    if let Some(exe) = clicked_exe {
                        self.toggle_exe(&exe);
                    }
                });

                // ── FOOTER (Save Profile LEFT | Delete + Cancel RIGHT, matches Web UI!) ──
                ui.allocate_new_ui(
                    egui::UiBuilder::new().max_rect(footer_rect.shrink2(Vec2::new(24.0, 14.0))),
                    |ui| {
                        ui.horizontal(|ui| {
                            let save = egui::Button::new(
                                RichText::new(if is_create {
                                    "✓  Save Profile"
                                } else {
                                    "✓  Save Profile"
                                })
                                .size(12.0)
                                .color(Color32::WHITE)
                                .strong(),
                            )
                            .fill(ACCENT_BLUE)
                            .stroke(Stroke::new(1.0_f32, with_alpha(ACCENT_CYAN, 160)))
                            .corner_radius(egui::CornerRadius::same(8))
                            .min_size(Vec2::new(144.0, 34.0));
                            if ui.add(save).clicked() && !self.name.trim().is_empty() {
                                let new_name = self.name.trim().to_string();
                                let meta = ProfileMeta {
                                    target_exe: self.target_exe.trim().to_string(),
                                    icon: self.icon.clone(),
                                    is_default: self.is_default,
                                    switch_on_hover: self.switch_on_hover,
                                    focus_on_hover: self.focus_on_hover,
                                    osd_icon_only: self.osd_icon_only,
                                    desc: self.desc.trim().to_string(),
                                };
                                match &self.mode {
                                    ProfileModalMode::Create => {
                                        events.push(EngineEvent::AddProfile {
                                            name: new_name.clone(),
                                            target_exe: meta.target_exe.clone(),
                                        });
                                        events.push(EngineEvent::UpdateProfileMeta {
                                            name: new_name,
                                            meta,
                                        });
                                    }
                                    ProfileModalMode::Edit { original_name } => {
                                        let target_name =
                                            if original_name != &new_name && !self.is_default {
                                                events.push(EngineEvent::RenameProfile {
                                                    old_name: original_name.clone(),
                                                    new_name: new_name.clone(),
                                                });
                                                new_name
                                            } else {
                                                original_name.clone()
                                            };
                                        events.push(EngineEvent::UpdateProfileMeta {
                                            name: target_name,
                                            meta,
                                        });
                                    }
                                }
                                keep_open = false;
                            }

                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let cancel = egui::Button::new(
                                        RichText::new("Cancel")
                                            .size(11.5)
                                            .color(TEXT_SECONDARY),
                                    )
                                    .fill(BG_CARD)
                                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                                    .corner_radius(egui::CornerRadius::same(8))
                                    .min_size(Vec2::new(88.0, 34.0));
                                    if ui.add(cancel).clicked() {
                                        keep_open = false;
                                    }
                                    if let ProfileModalMode::Edit { ref original_name } = self.mode
                                    {
                                        if !self.is_default
                                            && !original_name.eq_ignore_ascii_case("Desktop")
                                        {
                                            if ui
                                                .add(
                                                    egui::Button::new(
                                                        RichText::new("Delete Profile")
                                                            .size(11.5)
                                                            .color(STATUS_DANGER),
                                                    )
                                                    .fill(with_alpha(STATUS_DANGER, 20))
                                                    .stroke(Stroke::new(
                                                        1.0_f32,
                                                        with_alpha(STATUS_DANGER, 110),
                                                    ))
                                                    .corner_radius(egui::CornerRadius::same(8))
                                                    .min_size(Vec2::new(116.0, 34.0)),
                                                )
                                                .clicked()
                                            {
                                                events.push(EngineEvent::DeleteProfile(
                                                    original_name.clone(),
                                                ));
                                                keep_open = false;
                                            }
                                        }
                                    }
                                },
                            );
                        });
                    },
                );
            });

        (keep_open, events)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsAction {
    None,
    StartCalibration,
    OpenVirtualKeyInjector,
    OpenBackup,
    OpenVendorHidPage,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SettingsTab {
    Studio,
    Shortcuts,
}

pub struct SettingsModal {
    tab: SettingsTab,
    game_key_delay_ms: u64,
    use_interception: bool,
    run_at_startup: bool,
    focus_mode: FocusOnHoverMode,
    focus_delay_ms: u64,
    switch_on_hover_all: bool,
    mouse_image: String,

    notification_mode: NotificationMode,
    mute_when_focused: bool,
    pause_gpu_when_unfocused: bool,
    snap_tap_enabled: bool,
    snap_tap_mode: SnapTapMode,
    snap_tap_dwell_ms: u64,

    shortcuts: GlobalShortcutsConfig,
    shortcut_error: Option<String>,
    available_mouse_images: Vec<String>,
}

impl SettingsModal {
    pub fn open_from(config: &AppConfig, asset_root: Option<&Path>) -> Self {
        let mut available_mouse_images: Vec<String> = crate::embedded_assets::EMBEDDED_MOUSE_IMAGES
            .iter()
            .map(|(n, _)| (*n).to_string())
            .collect();
        if let Some(root) = asset_root {
            if let Ok(entries) = std::fs::read_dir(root.join("assets")) {
                for entry in entries.flatten() {
                    let name = entry.file_name().to_string_lossy().into_owned();
                    let lower = name.to_ascii_lowercase();
                    if lower.ends_with(".png")
                        && !lower.starts_with("screenshot_")
                        && !lower.starts_with("toggle_")
                        && lower != "app.png"
                        && !available_mouse_images
                            .iter()
                            .any(|existing| existing.eq_ignore_ascii_case(&name))
                    {
                        available_mouse_images.push(name);
                    }
                }
            }
        }
        available_mouse_images.sort();
        if !available_mouse_images.contains(&config.general.mouse_image) {
            available_mouse_images.insert(0, config.general.mouse_image.clone());
        }

        Self {
            tab: SettingsTab::Studio,
            game_key_delay_ms: config.general.game_key_delay_ms,
            use_interception: config.general.use_interception_driver,
            run_at_startup: is_startup_enabled(),
            focus_mode: config.general.focus_on_hover_mode,
            focus_delay_ms: config.general.focus_on_hover_delay_ms,
            switch_on_hover_all: config.general.switch_on_hover_all,
            mouse_image: config.general.mouse_image.clone(),
            notification_mode: config.settings.notification_mode,
            mute_when_focused: config.settings.mute_when_focused,
            pause_gpu_when_unfocused: config.settings.pause_gpu_when_unfocused,
            snap_tap_enabled: config.settings.snap_tap_enabled,
            snap_tap_mode: config.settings.snap_tap_mode,
            snap_tap_dwell_ms: config.settings.snap_tap_dwell_ms,
            shortcuts: config.shortcuts.clone(),
            shortcut_error: None,
            available_mouse_images,
        }
    }

    pub fn open_on_shortcuts(config: &AppConfig, asset_root: Option<&Path>) -> Self {
        let mut s = Self::open_from(config, asset_root);
        s.tab = SettingsTab::Shortcuts;
        s
    }

    pub fn render(
        &mut self,
        ctx: &egui::Context,
        interception_available: bool,
    ) -> (bool, Vec<EngineEvent>, SettingsAction) {
        let mut keep_open = true;
        let mut close_inside = false;
        let mut events = Vec::new();
        let mut action = SettingsAction::None;

        egui::Window::new("STUDIO SETTINGS")
            .open(&mut keep_open)
            .collapsible(false)
            .resizable(false)
            .fixed_size(Vec2::new(820.0, 580.0))
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.tab, SettingsTab::Studio, "Studio Settings (All 11 Tiles)");
                    ui.selectable_value(&mut self.tab, SettingsTab::Shortcuts, "Global Shortcuts");
                });
                ui.separator();

                match self.tab {
                    SettingsTab::Studio => {
                        let card = |ui: &mut egui::Ui,
                                    accent: Color32,
                                    title: &str,
                                    subtitle: &str,
                                    add_body: &mut dyn FnMut(&mut egui::Ui)| {
                            egui::Frame::NONE
                                .fill(BG_CARD)
                                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                                .corner_radius(egui::CornerRadius::same(10))
                                .inner_margin(egui::Margin::symmetric(14, 12))
                                .show(ui, |ui| {
                                    ui.set_min_width(ui.available_width());
                                    ui.label(
                                        RichText::new(title)
                                            .size(12.5)
                                            .strong()
                                            .color(accent),
                                    );
                                    ui.label(
                                        RichText::new(subtitle)
                                            .size(10.0)
                                            .color(TEXT_MUTED),
                                    );
                                    ui.add_space(6.0);
                                    add_body(ui);
                                });
                            ui.add_space(8.0);
                        };

                        egui::ScrollArea::vertical()
                            .id_salt("settings_11_tiles_scroll")
                            .max_height(415.0)
                            .show(ui, |ui| {
                                ui.columns(2, |cols| {
                                    // ── LEFT COLUMN (Tiles 1, 3, 5, 7, 9, 11) ──
                                    cols[0].vertical(|ui| {
                                        // 1. Mouse Diagram & Presets
                                        card(
                                            ui,
                                            ACCENT_CYAN,
                                            "Mouse Diagram & Presets",
                                            "Choose the mouse image shown on the main stage.",
                                            &mut |ui| {
                                                egui::ComboBox::from_id_salt("mouse_img_combo")
                                                    .selected_text(&self.mouse_image)
                                                    .width(260.0)
                                                    .show_ui(ui, |ui| {
                                                        for img in &self.available_mouse_images {
                                                            ui.selectable_value(
                                                                &mut self.mouse_image,
                                                                img.clone(),
                                                                img,
                                                            );
                                                        }
                                                    });
                                            },
                                        );

                                        // 3. Pointer & Card Alignment
                                        card(
                                            ui,
                                            ACCENT_AMBER,
                                            "Pointer & Card Alignment",
                                            "Drag pointer dots or nudge coordinates with arrow keys.",
                                            &mut |ui| {
                                                if ui
                                                    .add(
                                                        egui::Button::new(
                                                            RichText::new("Calibrate Mouse Pins")
                                                                .color(ACCENT_AMBER),
                                                        )
                                                        .fill(with_alpha(ACCENT_AMBER, 24))
                                                        .stroke(Stroke::new(
                                                            1.0_f32,
                                                            with_alpha(ACCENT_AMBER, 130),
                                                        )),
                                                    )
                                                    .clicked()
                                                {
                                                    action = SettingsAction::StartCalibration;
                                                    close_inside = true;
                                                }
                                            },
                                        );

                                        // 5. Backup & Restore Studio
                                        card(
                                            ui,
                                            ACCENT_CYAN,
                                            "Backup & Restore Studio",
                                            "Export or restore your full settings.ini profile backup.",
                                            &mut |ui| {
                                                if ui
                                                    .add(
                                                        egui::Button::new(
                                                            RichText::new("Open Backup / Sync")
                                                                .color(ACCENT_CYAN),
                                                        )
                                                        .fill(with_alpha(ACCENT_CYAN, 20))
                                                        .stroke(Stroke::new(
                                                            1.0_f32,
                                                            with_alpha(ACCENT_CYAN, 120),
                                                        )),
                                                    )
                                                    .clicked()
                                                {
                                                    action = SettingsAction::OpenBackup;
                                                    close_inside = true;
                                                }
                                            },
                                        );

                                        // 7. Studio Focus & Safety
                                        card(
                                            ui,
                                            STATUS_ACTIVE,
                                            "Studio Focus & Safety",
                                            "Control muting, idle GPU usage, startup, and stuck keys.",
                                            &mut |ui| {
                                                ui.checkbox(
                                                    &mut self.mute_when_focused,
                                                    "Mute mappings while Studio is focused",
                                                );
                                                ui.checkbox(
                                                    &mut self.pause_gpu_when_unfocused,
                                                    "Pause GPU rendering (0%) when unfocused",
                                                );
                                                ui.checkbox(
                                                    &mut self.run_at_startup,
                                                    "Launch automatically at Windows login",
                                                );
                                                ui.add_space(4.0);
                                                if ui.button("Emergency Unstick Keys").clicked() {
                                                    events.push(EngineEvent::EmergencyUnstick);
                                                }
                                            },
                                        );

                                        // 9. Window Hover Focus (Focus Follows Mouse)
                                        card(
                                            ui,
                                            ACCENT_CYAN,
                                            "Window Hover Focus & Switching",
                                            "Auto-switch profiles or focus windows when hovering.",
                                            &mut |ui| {
                                                let prev_all = self.switch_on_hover_all;
                                                ui.horizontal(|ui| {
                                                    draw_pill_toggle(ui, &mut self.switch_on_hover_all);
                                                    ui.add_space(6.0);
                                                    ui.label(
                                                        RichText::new("Force Switch on Mouse Hover (All Profiles)")
                                                            .strong()
                                                            .color(if self.switch_on_hover_all {
                                                                STATUS_ACTIVE
                                                            } else {
                                                                TEXT_PRIMARY
                                                            }),
                                                    );
                                                });
                                                if self.switch_on_hover_all != prev_all {
                                                    events.push(EngineEvent::SetSwitchOnHoverAll(
                                                        self.switch_on_hover_all,
                                                    ));
                                                }
                                                ui.label(
                                                    RichText::new("Applies & saves immediately. Overrides per-profile hover flags — hovering any window switches to its profile.")
                                                        .size(9.5)
                                                        .color(TEXT_MUTED),
                                                );
                                                ui.add_space(4.0);
                                                ui.horizontal(|ui| {
                                                    ui.selectable_value(
                                                        &mut self.focus_mode,
                                                        FocusOnHoverMode::Off,
                                                        "Off",
                                                    );
                                                    ui.selectable_value(
                                                        &mut self.focus_mode,
                                                        FocusOnHoverMode::Profile,
                                                        "Per Profile",
                                                    );
                                                    ui.selectable_value(
                                                        &mut self.focus_mode,
                                                        FocusOnHoverMode::All,
                                                        "All",
                                                    );
                                                });
                                                ui.add_space(4.0);
                                                ui.horizontal(|ui| {
                                                    ui.label(
                                                        RichText::new("Hover Delay:")
                                                            .small()
                                                            .color(TEXT_MUTED),
                                                    );
                                                    ui.add(
                                                        egui::DragValue::new(&mut self.focus_delay_ms)
                                                            .range(0..=1000)
                                                            .suffix(" ms"),
                                                    );
                                                });
                                                ui.horizontal_wrapped(|ui| {
                                                    for ms in [0u64, 50, 100, 200, 350, 500] {
                                                        if ui
                                                            .small_button(format!("{ms}ms"))
                                                            .clicked()
                                                        {
                                                            self.focus_delay_ms = ms;
                                                        }
                                                    }
                                                });
                                            },
                                        );

                                        // 11. Snap Tap (A / D SOCD Cleaner)
                                        card(
                                            ui,
                                            STATUS_ACTIVE,
                                            "Snap Tap (A / D SOCD Cleaner)",
                                            "Last-input priority for rapid counter-strafing in FPS games.",
                                            &mut |ui| {
                                                ui.checkbox(
                                                    &mut self.snap_tap_enabled,
                                                    "Enable Snap Tap",
                                                );
                                                ui.horizontal(|ui| {
                                                    ui.selectable_value(
                                                        &mut self.snap_tap_mode,
                                                        SnapTapMode::Games,
                                                        "Game Profiles",
                                                    );
                                                    ui.selectable_value(
                                                        &mut self.snap_tap_mode,
                                                        SnapTapMode::All,
                                                        "Always On",
                                                    );
                                                });
                                                ui.horizontal(|ui| {
                                                    ui.label(
                                                        RichText::new("Dwell:")
                                                            .small()
                                                            .color(TEXT_MUTED),
                                                    );
                                                    ui.add(
                                                        egui::DragValue::new(
                                                            &mut self.snap_tap_dwell_ms,
                                                        )
                                                        .range(0..=500)
                                                        .suffix(" ms"),
                                                    );
                                                });
                                                ui.horizontal_wrapped(|ui| {
                                                    for ms in [0u64, 15, 30, 50, 80] {
                                                        if ui
                                                            .small_button(format!("{ms}ms"))
                                                            .clicked()
                                                        {
                                                            self.snap_tap_dwell_ms = ms;
                                                        }
                                                    }
                                                });
                                            },
                                        );
                                    });

                                    // ── RIGHT COLUMN (Tiles 2, 4, 6, 8, 10) ──
                                    cols[1].vertical(|ui| {
                                        // 2. Custom Mouse Buttons
                                        card(
                                            ui,
                                            TEXT_PRIMARY,
                                            "Custom Mouse Buttons",
                                            "Rename buttons, tags, or legacy hardware keys.",
                                            &mut |ui| {
                                                ui.label(
                                                    RichText::new(
                                                        "Select any button card on the main stage and click its label or tag to customize it.",
                                                    )
                                                    .small()
                                                    .color(TEXT_MUTED),
                                                );
                                            },
                                        );

                                        // 4. Hardware Memory Setup
                                        card(
                                            ui,
                                            ACCENT_CYAN,
                                            "Hardware Memory Setup",
                                            "Virtual F13-F24 key injector for non-HID++ mice.",
                                            &mut |ui| {
                                                if ui
                                                    .add(
                                                        egui::Button::new(
                                                            RichText::new(
                                                                "Onboard Memory Key Injector",
                                                            )
                                                            .color(ACCENT_CYAN),
                                                        )
                                                        .fill(with_alpha(ACCENT_CYAN, 20))
                                                        .stroke(Stroke::new(
                                                            1.0_f32,
                                                            with_alpha(ACCENT_CYAN, 120),
                                                        )),
                                                    )
                                                    .clicked()
                                                {
                                                    action = SettingsAction::OpenVirtualKeyInjector;
                                                    close_inside = true;
                                                }
                                                if ui
                                                    .add(
                                                        egui::Button::new(
                                                            RichText::new(
                                                                "Native Vendor HID Reader",
                                                            )
                                                            .color(STATUS_ACTIVE),
                                                        )
                                                        .fill(with_alpha(STATUS_ACTIVE, 20))
                                                        .stroke(Stroke::new(
                                                            1.0_f32,
                                                            with_alpha(STATUS_ACTIVE, 120),
                                                        )),
                                                    )
                                                    .clicked()
                                                {
                                                    action = SettingsAction::OpenVendorHidPage;
                                                    close_inside = true;
                                                }
                                                if ui
                                                    .add(
                                                        egui::Button::new(
                                                            RichText::new(
                                                                "Reset All HW Keys to Defaults",
                                                            )
                                                            .color(ACCENT_AMBER),
                                                        )
                                                        .fill(with_alpha(ACCENT_AMBER, 20))
                                                        .stroke(Stroke::new(
                                                            1.0_f32,
                                                            with_alpha(ACCENT_AMBER, 120),
                                                        )),
                                                    )
                                                    .on_hover_text(
                                                        "Reset all buttons to default native keys instead of F13–F24",
                                                    )
                                                    .clicked()
                                                {
                                                    events.push(
                                                        EngineEvent::ResetHardwareKeysToDefaults,
                                                    );
                                                }
                                            },
                                        );

                                        // 6. Profile Switch Notification
                                        card(
                                            ui,
                                            ACCENT_CYAN,
                                            "Profile Switch Notification",
                                            "Choose how the floating OSD banner appears when switching profiles.",
                                            &mut |ui| {
                                                ui.horizontal(|ui| {
                                                    ui.selectable_value(
                                                        &mut self.notification_mode,
                                                        NotificationMode::Text,
                                                        "Text Banner",
                                                    );
                                                    ui.selectable_value(
                                                        &mut self.notification_mode,
                                                        NotificationMode::Icon,
                                                        "Icon Only",
                                                    );
                                                    ui.selectable_value(
                                                        &mut self.notification_mode,
                                                        NotificationMode::Disabled,
                                                        "Off",
                                                    );
                                                });
                                            },
                                        );

                                        // 8. Game Input & Keystroke Delay
                                        card(
                                            ui,
                                            ACCENT_AMBER,
                                            "Game Input & Keystroke Delay",
                                            "Hold duration for virtual key taps so games register reliably.",
                                            &mut |ui| {
                                                ui.horizontal(|ui| {
                                                    ui.label(
                                                        RichText::new("Delay:")
                                                            .small()
                                                            .color(TEXT_MUTED),
                                                    );
                                                    ui.add(
                                                        egui::DragValue::new(
                                                            &mut self.game_key_delay_ms,
                                                        )
                                                        .range(0..=200)
                                                        .suffix(" ms"),
                                                    );
                                                });
                                                ui.horizontal_wrapped(|ui| {
                                                    for ms in [0u64, 15, 25, 40, 60, 100] {
                                                        if ui
                                                            .small_button(format!("{ms}ms"))
                                                            .clicked()
                                                        {
                                                            self.game_key_delay_ms = ms;
                                                        }
                                                    }
                                                });
                                            },
                                        );

                                        // 10. Interception Kernel Driver Mode
                                        card(
                                            ui,
                                            ACCENT_AMBER,
                                            "Interception Kernel Driver Mode",
                                            "Hardware-level input injection (optional fallback to SendInput).",
                                            &mut |ui| {
                                                ui.checkbox(
                                                    &mut self.use_interception,
                                                    "Use Interception Kernel Mode",
                                                );
                                                let status = if interception_available {
                                                    RichText::new("Driver Status: Available")
                                                        .color(STATUS_ACTIVE)
                                                        .small()
                                                } else {
                                                    RichText::new(
                                                        "Driver Status: Unavailable (SendInput fallback)",
                                                    )
                                                    .color(ACCENT_AMBER)
                                                    .small()
                                                };
                                                ui.label(status);
                                            },
                                        );
                                    });
                                });
                            });
                    }
                    SettingsTab::Shortcuts => {
                        ui.label(
                            RichText::new("AHK format (^ = Ctrl, ! = Alt, + = Shift, # = Win). Minimum 3 keys per shortcut.")
                                .small()
                                .color(TEXT_MUTED),
                        );
                        ui.add_space(6.0);
                        egui::Grid::new("settings_shortcuts_grid")
                            .num_columns(3)
                            .spacing([10.0, 10.0])
                            .show(ui, |ui| {
                                let rows: [(&str, &mut String); 5] = [
                                    ("Quick Remap:", &mut self.shortcuts.quick_remap),
                                    ("Create Profile:", &mut self.shortcuts.create_profile),
                                    ("Toggle Studio:", &mut self.shortcuts.toggle_studio),
                                    ("Master Killswitch:", &mut self.shortcuts.master_killswitch),
                                    ("Quick Remap B-Shift:", &mut self.shortcuts.quick_remap_bshift),
                                ];
                                for (lbl, val) in rows {
                                    ui.label(RichText::new(lbl).color(TEXT_MUTED));
                                    ui.add(
                                        egui::TextEdit::singleline(val)
                                            .font(egui::TextStyle::Monospace)
                                            .desired_width(140.0),
                                    );
                                    ui.label(
                                        RichText::new(GlobalShortcutsConfig::format_display(val))
                                            .monospace()
                                            .small()
                                            .color(ACCENT_CYAN),
                                    );
                                    ui.end_row();
                                }
                            });
                        if let Some(ref err) = self.shortcut_error {
                            ui.add_space(6.0);
                            ui.label(RichText::new(err).color(STATUS_DANGER).small());
                        }
                    }
                }

                ui.separator();
                ui.horizontal(|ui| {
                    if ui.button("Cancel").clicked() {
                        close_inside = true;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let save = egui::Button::new(
                            RichText::new("Save Settings").color(Color32::WHITE).strong(),
                        )
                        .fill(ACCENT_BLUE)
                        .stroke(Stroke::new(1.0_f32, ACCENT_CYAN));
                        if ui.add(save).clicked() {
                            let vals = [
                                self.shortcuts.quick_remap.trim(),
                                self.shortcuts.create_profile.trim(),
                                self.shortcuts.toggle_studio.trim(),
                                self.shortcuts.master_killswitch.trim(),
                                self.shortcuts.quick_remap_bshift.trim(),
                            ];
                            let valid_count = vals
                                .iter()
                                .all(|v| GlobalShortcutsConfig::count_keys(v) >= 3);
                            let mut seen = std::collections::HashSet::new();
                            let unique = vals.iter().all(|v| seen.insert(v.to_ascii_lowercase()));

                            if !valid_count || !unique {
                                self.shortcut_error = Some(
                                    "Each shortcut must have >= 3 keys and be unique.".to_string(),
                                );
                                self.tab = SettingsTab::Shortcuts;
                                return;
                            }

                            events.push(EngineEvent::UpdateGeneralSettings {
                                game_key_delay_ms: self.game_key_delay_ms,
                                use_interception: self.use_interception,
                                focus_mode: self.focus_mode,
                                focus_delay_ms: self.focus_delay_ms,
                                mouse_image: self.mouse_image.clone(),
                            });
                            events.push(EngineEvent::SetSwitchOnHoverAll(self.switch_on_hover_all));
                            events.push(EngineEvent::UpdateAppSettings {
                                notification_mode: self.notification_mode,
                                mute_when_focused: self.mute_when_focused,
                                pause_gpu_when_unfocused: self.pause_gpu_when_unfocused,
                                snap_tap_enabled: self.snap_tap_enabled,
                                snap_tap_mode: self.snap_tap_mode,
                                snap_tap_dwell_ms: self.snap_tap_dwell_ms,
                            });
                            events.push(EngineEvent::UpdateShortcuts(self.shortcuts.clone()));
                            if self.run_at_startup != is_startup_enabled() {
                                events.push(EngineEvent::ToggleRunAtStartup);
                            }
                            close_inside = true;
                        }
                    });
                });
            });

        (keep_open && !close_inside, events, action)
    }
}

pub struct BackupModal {
    export_path: String,
    import_path: String,
    discovered_backups: Vec<PathBuf>,
    status_msg: Option<(String, Color32)>,
}

impl BackupModal {
    pub fn open_from(_asset_root: Option<&Path>) -> Self {
        let base_dir = crate::embedded_assets::app_data_dir().join("backups");
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let export_path = base_dir
            .join(format!("settings_backup_{ts}.ini"))
            .to_string_lossy()
            .into_owned();

        let mut discovered_backups = Vec::new();
        if let Ok(entries) = std::fs::read_dir(&base_dir) {
            for e in entries.flatten() {
                let p = e.path();
                if p.extension()
                    .and_then(|x| x.to_str())
                    .map(|x| x.eq_ignore_ascii_case("ini"))
                    .unwrap_or(false)
                {
                    discovered_backups.push(p);
                }
            }
        }
        discovered_backups.sort();
        discovered_backups.reverse();

        let import_path = discovered_backups
            .first()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();

        Self {
            export_path,
            import_path,
            discovered_backups,
            status_msg: None,
        }
    }

    pub fn render(&mut self, ctx: &egui::Context) -> (bool, Option<EngineEvent>) {
        let mut keep_open = true;
        let mut close_inside = false;
        let mut event = None;

        egui::Window::new("Backup / Sync")
            .open(&mut keep_open)
            .collapsible(false)
            .resizable(false)
            .default_width(540.0)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                // Export Card
                egui::Frame::NONE
                    .fill(BG_CARD)
                    .stroke(Stroke::new(1.0_f32, with_alpha(ACCENT_CYAN, 95)))
                    .corner_radius(CornerRadius::same(9))
                    .inner_margin(egui::Margin::same(14))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new("EXPORT BACKUP")
                                .monospace()
                                .size(10.0)
                                .strong()
                                .color(ACCENT_CYAN),
                        );
                        ui.label(
                            RichText::new("Save all profiles, mouse layouts, macros, and settings to a backup .ini file.")
                                .small()
                                .color(TEXT_MUTED),
                        );
                        ui.add_space(6.0);
                        ui.add(
                            egui::TextEdit::singleline(&mut self.export_path)
                                .font(egui::TextStyle::Monospace)
                                .desired_width(f32::INFINITY),
                        );
                        ui.add_space(6.0);
                        let exp_btn = egui::Button::new(
                            RichText::new("Export Full Backup (.ini)")
                                .color(Color32::WHITE)
                                .strong(),
                        )
                        .fill(ACCENT_BLUE)
                        .stroke(Stroke::new(1.0_f32, ACCENT_CYAN));
                        if ui.add(exp_btn).clicked() && !self.export_path.trim().is_empty() {
                            let p = PathBuf::from(self.export_path.trim());
                            event = Some(EngineEvent::ExportConfigBackup(p.clone()));
                            if !self.discovered_backups.contains(&p) {
                                self.discovered_backups.insert(0, p.clone());
                            }
                            self.import_path = self.export_path.clone();
                            self.status_msg = Some(("Export queued.".to_string(), STATUS_MINT));
                        }
                    });

                ui.add_space(10.0);

                // Import / Restore Card
                egui::Frame::NONE
                    .fill(BG_CARD)
                    .stroke(Stroke::new(1.0_f32, with_alpha(ACCENT_AMBER, 95)))
                    .corner_radius(CornerRadius::same(9))
                    .inner_margin(egui::Margin::same(14))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new("RESTORE BACKUP")
                                .monospace()
                                .size(10.0)
                                .strong()
                                .color(ACCENT_AMBER),
                        );
                        ui.label(
                            RichText::new("Choose a backup .ini file to validate and restore into active settings.ini.")
                                .small()
                                .color(TEXT_MUTED),
                        );
                        ui.add_space(6.0);
                        ui.add(
                            egui::TextEdit::singleline(&mut self.import_path)
                                .font(egui::TextStyle::Monospace)
                                .desired_width(f32::INFINITY)
                                .hint_text("Path to settings_backup_*.ini"),
                        );

                        if !self.discovered_backups.is_empty() {
                            ui.add_space(6.0);
                            ui.label(
                                RichText::new("Available backups:")
                                    .small()
                                    .color(TEXT_SECONDARY),
                            );
                            egui::ScrollArea::vertical()
                                .id_salt("backup_list_scroll")
                                .max_height(110.0)
                                .show(ui, |ui| {
                                    for p in &self.discovered_backups {
                                        let fname = p
                                            .file_name()
                                            .and_then(|n| n.to_str())
                                            .unwrap_or("backup.ini");
                                        let p_str = p.to_string_lossy();
                                        let sel = self.import_path == p_str.as_ref();
                                        if ui
                                            .selectable_label(sel, RichText::new(fname).monospace().small())
                                            .clicked()
                                        {
                                            self.import_path = p_str.into_owned();
                                        }
                                    }
                                });
                        }

                        ui.add_space(6.0);
                        let res_btn = egui::Button::new(
                            RichText::new("Restore Backup").color(ACCENT_AMBER).strong(),
                        )
                        .fill(with_alpha(ACCENT_AMBER, 28))
                        .stroke(Stroke::new(1.0_f32, ACCENT_AMBER));
                        if ui.add(res_btn).clicked() && !self.import_path.trim().is_empty() {
                            let p = PathBuf::from(self.import_path.trim());
                            event = Some(EngineEvent::ImportConfigBackup(p));
                            self.status_msg = Some(("Restore queued.".to_string(), ACCENT_AMBER));
                        }
                    });

                if let Some((ref msg, col)) = self.status_msg {
                    ui.add_space(6.0);
                    ui.label(RichText::new(msg).small().color(col));
                }

                ui.add_space(8.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Close").clicked() {
                        close_inside = true;
                    }
                });
            });

        (keep_open && !close_inside, event)
    }
}

pub struct VirtualKeyInjectorModal {
    countdown_key: Option<String>,
    countdown_ends_at: Option<Instant>,
}

impl VirtualKeyInjectorModal {
    pub fn open() -> Self {
        Self {
            countdown_key: None,
            countdown_ends_at: None,
        }
    }

    pub fn render(
        &mut self,
        ctx: &egui::Context,
        config: &AppConfig,
    ) -> (bool, Option<EngineEvent>) {
        let mut keep_open = true;
        let mut close_inside = false;
        let mut event = None;

        // Clear expired countdown
        let remaining_secs = self.countdown_ends_at.and_then(|end| {
            let now = Instant::now();
            if now < end {
                Some((end.duration_since(now).as_secs_f32()).ceil() as u64)
            } else {
                None
            }
        });
        if remaining_secs.is_none() && self.countdown_key.is_some() {
            self.countdown_key = None;
            self.countdown_ends_at = None;
        } else if remaining_secs.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }

        let modal_w = 720.0_f32;
        egui::Window::new("ONBOARD MEMORY SETUP & VIRTUAL KEY INJECTOR")
            .open(&mut keep_open)
            .collapsible(false)
            .resizable(false)
            .fixed_size(Vec2::new(modal_w, 480.0))
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                let inner_w = modal_w - 32.0;
                ui.set_width(inner_w);
                ui.set_max_width(inner_w);

                ui.label(
                    RichText::new("Inject virtual F13-F24 keys into mouse hardware memory software")
                        .small()
                        .color(TEXT_MUTED),
                );
                ui.add_space(8.0);

                // Cyan-bordered 5-step instruction box
                egui::Frame::NONE
                    .fill(with_alpha(ACCENT_CYAN, 14))
                    .stroke(Stroke::new(1.0_f32, with_alpha(ACCENT_CYAN, 95)))
                    .corner_radius(CornerRadius::same(9))
                    .inner_margin(egui::Margin::same(12))
                    .show(ui, |ui| {
                        ui.set_width(inner_w - 24.0);
                        ui.label(
                            RichText::new("HOW TO CONFIGURE IN ONBOARD MEMORY MANAGER:")
                                .monospace()
                                .size(10.0)
                                .strong()
                                .color(ACCENT_CYAN),
                        );
                        ui.add_space(4.0);
                        for line in [
                            "1. Open your mouse's Onboard Memory utility (e.g. OMM.exe, Synapse, etc.).",
                            "2. Click the mouse button you want to configure and select Keystroke -> Record.",
                            "3. Click the matching \"Inject Key\" button below — a 3-second countdown will start.",
                            "4. Switch focus back to the record field during the countdown. The key is auto-typed!",
                            "5. Save to mouse onboard memory and close the configuration tool.",
                        ] {
                            ui.label(RichText::new(line).small().color(TEXT_PRIMARY));
                        }
                    });

                ui.add_space(8.0);

                // Live status banner
                let (banner_col, banner_txt) = if let (Some(k), Some(rem)) =
                    (&self.countdown_key, remaining_secs)
                {
                    (
                        ACCENT_AMBER,
                        format!("Injecting {k} in {rem}s... Switch focus to OMM now!"),
                    )
                } else {
                    (
                        TEXT_SECONDARY,
                        "Ready. Click any button below to start 3-second countdown.".to_string(),
                    )
                };
                egui::Frame::NONE
                    .fill(BG_INPUT)
                    .stroke(Stroke::new(
                        1.0_f32,
                        if remaining_secs.is_some() { ACCENT_AMBER } else { BORDER_SUBTLE },
                    ))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(egui::Margin::symmetric(12, 9))
                    .show(ui, |ui| {
                        ui.set_width(inner_w - 24.0);
                        ui.label(RichText::new(banner_txt).strong().small().color(banner_col));
                    });

                ui.add_space(10.0);

                // Fixed 3-column card rows (no egui::Grid feedback loop!)
                let buttons: Vec<_> = config
                    .button_layouts
                    .iter()
                    .filter(|b| {
                        !b.hw_key.is_empty()
                            && !matches!(
                                b.hw_key.to_ascii_lowercase().as_str(),
                                "lbutton" | "rbutton" | "leftclick" | "rightclick"
                            )
                    })
                    .collect();

                let gap = 10.0_f32;
                let card_w = (inner_w - gap * 2.0) / 3.0;
                for row in buttons.chunks(3) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        for b in row {
                            let badge_col = if b.hw_key.starts_with('F') {
                                ACCENT_CYAN
                            } else {
                                STATUS_MINT
                            };
                            let (card_r, _) =
                                ui.allocate_exact_size(Vec2::new(card_w, 68.0), egui::Sense::hover());
                            let p = ui.painter();
                            p.rect_filled(card_r, CornerRadius::same(8), BG_CARD);
                            p.rect_stroke(
                                card_r,
                                CornerRadius::same(8),
                                Stroke::new(1.0_f32, BORDER_BRIGHT),
                                egui::StrokeKind::Inside,
                            );

                            // Top row: Button Name (left) + HW Key pill (right)
                            let bg = p.layout_no_wrap(
                                b.hw_key.clone(),
                                egui::FontId::monospace(9.0),
                                badge_col,
                            );
                            let pill_w = bg.size().x + 10.0;
                            let pill_r = egui::Rect::from_min_size(
                                egui::Pos2::new(card_r.right() - pill_w - 10.0, card_r.top() + 9.0),
                                Vec2::new(pill_w, 16.0),
                            );
                            p.rect_filled(pill_r, CornerRadius::same(4), with_alpha(badge_col, 26));
                            p.rect_stroke(
                                pill_r,
                                CornerRadius::same(4),
                                Stroke::new(1.0_f32, with_alpha(badge_col, 110)),
                                egui::StrokeKind::Inside,
                            );
                            p.galley(
                                egui::Pos2::new(pill_r.left() + 5.0, pill_r.center().y - bg.size().y * 0.5),
                                bg,
                                badge_col,
                            );

                            let max_name = ((pill_r.left() - card_r.left() - 16.0) / 6.3).max(6.0) as usize;
                            let short_name: String = if b.name.chars().count() > max_name {
                                let mut s: String = b.name.chars().take(max_name.saturating_sub(1)).collect();
                                s.push('…');
                                s
                            } else {
                                b.name.clone()
                            };
                            p.text(
                                egui::Pos2::new(card_r.left() + 10.0, pill_r.center().y),
                                egui::Align2::LEFT_CENTER,
                                short_name,
                                egui::FontId::proportional(10.5),
                                TEXT_PRIMARY,
                            );

                            // Bottom row: Inject button inside card rect
                            let btn_r = egui::Rect::from_min_max(
                                egui::Pos2::new(card_r.left() + 10.0, card_r.bottom() - 34.0),
                                egui::Pos2::new(card_r.right() - 10.0, card_r.bottom() - 9.0),
                            );
                            let btn_resp = ui.put(
                                btn_r,
                                egui::Button::new(
                                    RichText::new(format!("Inject {} (3s)", b.hw_key))
                                        .size(10.0)
                                        .strong()
                                        .color(ACCENT_CYAN),
                                )
                                .fill(with_alpha(ACCENT_CYAN, 26))
                                .stroke(Stroke::new(1.0_f32, with_alpha(ACCENT_CYAN, 115))),
                            );
                            if btn_resp.clicked() {
                                self.countdown_key = Some(b.hw_key.clone());
                                self.countdown_ends_at =
                                    Some(Instant::now() + std::time::Duration::from_secs(3));
                                event = Some(EngineEvent::InjectVirtualKeyDelayed {
                                    hw_key: b.hw_key.clone(),
                                    delay_secs: 3,
                                });
                            }
                        }
                    });
                    ui.add_space(gap);
                }

                ui.add_space(4.0);
                ui.separator();
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.allocate_ui(Vec2::new(inner_w - 86.0, 28.0), |ui| {
                        ui.label(
                            RichText::new(
                                "Physical keyboards lack F13-F24 keys. This assistant injects them virtually to eliminate conflicts.",
                            )
                            .size(9.5)
                            .color(TEXT_MUTED),
                        );
                    });
                    if ui
                        .add(egui::Button::new("Done").min_size(Vec2::new(72.0, 28.0)))
                        .clicked()
                    {
                        close_inside = true;
                    }
                });
            });

        (keep_open && !close_inside, event)
    }
}

pub fn render_activity_log(
    ctx: &egui::Context,
    open: &mut bool,
    filter: &mut String,
    entries: &VecDeque<ActivityEntry>,
) -> bool {
    let mut clear_requested = false;
    egui::Window::new("Live Activity Log")
        .open(open)
        .collapsible(true)
        .resizable(true)
        .default_size([640.0, 380.0])
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Filter:").color(TEXT_MUTED));
                ui.add(egui::TextEdit::singleline(filter).desired_width(220.0));
                if ui.button("Clear").clicked() {
                    clear_requested = true;
                }
                ui.label(
                    RichText::new(format!("{} events", entries.len()))
                        .small()
                        .color(TEXT_MUTED),
                );
            });
            ui.separator();

            let f_lc = filter.trim().to_ascii_lowercase();
            egui::ScrollArea::vertical()
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    for entry in entries {
                        if !f_lc.is_empty()
                            && !entry.category.to_ascii_lowercase().contains(&f_lc)
                            && !entry.title.to_ascii_lowercase().contains(&f_lc)
                            && !entry.detail.to_ascii_lowercase().contains(&f_lc)
                        {
                            continue;
                        }
                        let cat_col = match entry.category.as_str() {
                            "BUTTON" => ACCENT_CYAN,
                            "SHIFT" => ACCENT_AMBER,
                            "MACRO" => ACCENT_VIOLET,
                            "PROFILE" => STATUS_MINT,
                            _ => TEXT_MUTED,
                        };
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(&entry.timestamp)
                                    .monospace()
                                    .small()
                                    .color(TEXT_MUTED),
                            );
                            ui.label(
                                RichText::new(format!("[{:^7}]", entry.category))
                                    .monospace()
                                    .small()
                                    .color(cat_col)
                                    .background_color(with_alpha(cat_col, 25)),
                            );
                            ui.label(
                                RichText::new(&entry.title)
                                    .monospace()
                                    .small()
                                    .color(TEXT_PRIMARY),
                            );
                            if !entry.detail.is_empty() {
                                ui.label(
                                    RichText::new(&entry.detail)
                                        .monospace()
                                        .small()
                                        .color(TEXT_MUTED),
                                );
                            }
                        });
                    }
                });
        });
    clear_requested
}
