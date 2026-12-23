use crate::config::Layer;
use egui::{
    Color32, CornerRadius, FontData, FontDefinitions, FontFamily, Pos2, Rect, Sense, Stroke,
    StrokeKind, Style, Vec2, Visuals,
};
use std::path::Path;
use std::sync::Arc;

// Exact Web UI palette (web/style.css)
pub const BG_ROOT: Color32 = Color32::from_rgb(0x0B, 0x0D, 0x14);
pub const BG_HEADER: Color32 = Color32::from_rgb(0x10, 0x12, 0x1C);
pub const BG_PROFILE_BAR: Color32 = Color32::from_rgb(0x0E, 0x10, 0x19);
pub const BG_PANEL: Color32 = Color32::from_rgb(0x12, 0x14, 0x20);
pub const BG_CARD: Color32 = Color32::from_rgb(0x16, 0x1A, 0x2A);
pub const BG_CARD_HOVER: Color32 = Color32::from_rgb(0x1E, 0x24, 0x3C);
pub const BG_INPUT: Color32 = Color32::from_rgb(0x0A, 0x0D, 0x14);

// rgba(255, 255, 255, a/255) premultiplied == (a, a, a, a)
pub const BORDER_SUBTLE: Color32 = Color32::from_rgba_premultiplied(22, 22, 22, 22);
pub const BORDER_BRIGHT: Color32 = Color32::from_rgba_premultiplied(44, 44, 44, 44);

pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(0xE6, 0xEA, 0xF8);
pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(0x94, 0x9D, 0xB5);
pub const TEXT_MUTED: Color32 = Color32::from_rgb(0x62, 0x6A, 0x84);

pub const ACCENT_CYAN: Color32 = Color32::from_rgb(0x00, 0xD2, 0xFF);
pub const ACCENT_BLUE: Color32 = Color32::from_rgb(0x3A, 0x86, 0xFF);
pub const ACCENT_AMBER: Color32 = Color32::from_rgb(0xFA, 0xB3, 0x87); // B-Shift 1 warm amber/peach
pub const ACCENT_VIOLET: Color32 = Color32::from_rgb(0xCB, 0xA6, 0xF7); // B-Shift 2 soft lavender
pub const ACCENT_MAGENTA: Color32 = Color32::from_rgb(0xD9, 0x46, 0xEF); // Quick Remap accent

pub const STATUS_ACTIVE: Color32 = Color32::from_rgb(0x22, 0xC5, 0x5E);
pub const STATUS_MINT: Color32 = Color32::from_rgb(0xA6, 0xE3, 0xA1);
pub const STATUS_DANGER: Color32 = Color32::from_rgb(0xF3, 0x8B, 0xA8);
pub const STATUS_WARNING: Color32 = Color32::from_rgb(0xF5, 0x9E, 0x0B);

pub fn layer_accent(layer: Layer) -> Color32 {
    match layer {
        Layer::Normal => ACCENT_CYAN,
        Layer::GShift => ACCENT_AMBER,
        Layer::GShift2 => ACCENT_VIOLET,
    }
}

pub fn with_alpha(c: Color32, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)
}

pub fn apply_theme(ctx: &egui::Context, asset_root: Option<&Path>) {
    // Load JetBrains Mono as primary font for both Proportional and Monospace (matching Web UI)
    if let Some(root) = asset_root {
        let mono_path = root.join("JetBrainsMono-VariableFont_wght.ttf");
        if let Ok(bytes) = std::fs::read(&mono_path) {
            let mut fonts = FontDefinitions::default();
            fonts
                .font_data
                .insert("jetbrains_mono".to_string(), Arc::new(FontData::from_owned(bytes)));
            fonts
                .families
                .entry(FontFamily::Proportional)
                .or_default()
                .insert(0, "jetbrains_mono".to_string());
            fonts
                .families
                .entry(FontFamily::Monospace)
                .or_default()
                .insert(0, "jetbrains_mono".to_string());
            ctx.set_fonts(fonts);
        }
    }

    let mut visuals = Visuals::dark();
    visuals.dark_mode = true;
    visuals.panel_fill = BG_PANEL;
    visuals.window_fill = BG_HEADER;
    visuals.extreme_bg_color = BG_INPUT;
    visuals.faint_bg_color = BG_CARD;
    visuals.window_stroke = Stroke::new(1.0_f32, BORDER_BRIGHT);
    visuals.window_corner_radius = CornerRadius::same(12);
    visuals.menu_corner_radius = CornerRadius::same(8);

    visuals.widgets.noninteractive.bg_fill = BG_CARD;
    visuals.widgets.noninteractive.weak_bg_fill = BG_CARD;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(7);

    visuals.widgets.inactive.bg_fill = BG_CARD;
    visuals.widgets.inactive.weak_bg_fill = BG_CARD;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(7);

    visuals.widgets.hovered.bg_fill = BG_CARD_HOVER;
    visuals.widgets.hovered.weak_bg_fill = BG_CARD_HOVER;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, with_alpha(ACCENT_CYAN, 175));
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(7);

    visuals.widgets.active.bg_fill = Color32::from_rgb(0x16, 0x2B, 0x44);
    visuals.widgets.active.weak_bg_fill = Color32::from_rgb(0x16, 0x2B, 0x44);
    visuals.widgets.active.bg_stroke = Stroke::new(1.4_f32, ACCENT_CYAN);
    visuals.widgets.active.fg_stroke = Stroke::new(1.4_f32, Color32::WHITE);
    visuals.widgets.active.corner_radius = CornerRadius::same(7);

    visuals.selection.bg_fill = with_alpha(ACCENT_CYAN, 52);
    visuals.selection.stroke = Stroke::new(1.0_f32, ACCENT_CYAN);

    let mut style = Style {
        visuals,
        ..Default::default()
    };
    style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    style.spacing.button_padding = egui::vec2(10.0, 5.0);
    style.spacing.window_margin = egui::Margin::same(16);
    ctx.set_style(style);
}

// ── Shared Crisp Vector Mini-Icon Library (no missing Unicode glyphs) ──

pub fn draw_check_icon(p: &egui::Painter, r: Rect, c: Color32) {
    let s = Stroke::new(1.9_f32, c);
    let a = Pos2::new(r.left() + r.width() * 0.16, r.top() + r.height() * 0.54);
    let b = Pos2::new(r.left() + r.width() * 0.42, r.top() + r.height() * 0.80);
    let d = Pos2::new(r.left() + r.width() * 0.86, r.top() + r.height() * 0.24);
    p.line_segment([a, b], s);
    p.line_segment([b, d], s);
}

pub fn draw_zap_icon(p: &egui::Painter, r: Rect, c: Color32) {
    let s = Stroke::new(1.4_f32, c);
    let p1 = Pos2::new(r.left() + r.width() * 0.58, r.top() + r.height() * 0.08);
    let p2 = Pos2::new(r.left() + r.width() * 0.18, r.top() + r.height() * 0.55);
    let p3 = Pos2::new(r.left() + r.width() * 0.50, r.top() + r.height() * 0.55);
    let p4 = Pos2::new(r.left() + r.width() * 0.40, r.top() + r.height() * 0.94);
    let p5 = Pos2::new(r.left() + r.width() * 0.82, r.top() + r.height() * 0.44);
    let p6 = Pos2::new(r.left() + r.width() * 0.50, r.top() + r.height() * 0.44);
    p.line_segment([p1, p2], s);
    p.line_segment([p2, p3], s);
    p.line_segment([p3, p4], s);
    p.line_segment([p4, p5], s);
    p.line_segment([p5, p6], s);
    p.line_segment([p6, p1], s);
}

pub fn draw_left_arrow_icon(p: &egui::Painter, r: Rect, c: Color32) {
    let s = Stroke::new(1.6_f32, c);
    let cy = r.center().y;
    p.line_segment([Pos2::new(r.left() + r.width() * 0.2, cy), Pos2::new(r.right() - r.width() * 0.15, cy)], s);
    p.line_segment([Pos2::new(r.left() + r.width() * 0.2, cy), Pos2::new(r.left() + r.width() * 0.5, r.top() + r.height() * 0.2)], s);
    p.line_segment([Pos2::new(r.left() + r.width() * 0.2, cy), Pos2::new(r.left() + r.width() * 0.5, r.bottom() - r.height() * 0.2)], s);
}

pub fn draw_right_arrow_icon(p: &egui::Painter, r: Rect, c: Color32) {
    let s = Stroke::new(1.7_f32, c);
    let cy = r.center().y;
    p.line_segment([Pos2::new(r.left() + r.width() * 0.15, cy), Pos2::new(r.right() - r.width() * 0.2, cy)], s);
    p.line_segment([Pos2::new(r.right() - r.width() * 0.2, cy), Pos2::new(r.right() - r.width() * 0.5, r.top() + r.height() * 0.22)], s);
    p.line_segment([Pos2::new(r.right() - r.width() * 0.2, cy), Pos2::new(r.right() - r.width() * 0.5, r.bottom() - r.height() * 0.22)], s);
}

pub fn draw_keyboard_icon(p: &egui::Painter, r: Rect, c: Color32) {
    let s = Stroke::new(1.3_f32, c);
    let body = Rect::from_min_max(
        Pos2::new(r.left() + 1.0, r.top() + r.height() * 0.2),
        Pos2::new(r.right() - 1.0, r.bottom() - r.height() * 0.2),
    );
    p.rect_stroke(body, CornerRadius::same(2), s, StrokeKind::Inside);
    for ix in 0..3 {
        let x = body.left() + 3.0 + ix as f32 * (body.width() - 6.0) / 2.0;
        p.circle_filled(Pos2::new(x, body.top() + body.height() * 0.36), 0.9, c);
    }
    p.line_segment(
        [
            Pos2::new(body.left() + 3.0, body.bottom() - body.height() * 0.28),
            Pos2::new(body.right() - 3.0, body.bottom() - body.height() * 0.28),
        ],
        s,
    );
}

pub fn draw_layers_icon(p: &egui::Painter, r: Rect, c: Color32) {
    let s = Stroke::new(1.3_f32, c);
    let cx = r.center().x;
    let hw = r.width() * 0.44;
    let top_d = [
        Pos2::new(cx, r.top() + 1.0),
        Pos2::new(cx + hw, r.top() + r.height() * 0.34),
        Pos2::new(cx, r.top() + r.height() * 0.62),
        Pos2::new(cx - hw, r.top() + r.height() * 0.34),
        Pos2::new(cx, r.top() + 1.0),
    ];
    for w in top_d.windows(2) {
        p.line_segment([w[0], w[1]], s);
    }
    p.line_segment([Pos2::new(cx - hw, r.top() + r.height() * 0.58), Pos2::new(cx, r.top() + r.height() * 0.85)], s);
    p.line_segment([Pos2::new(cx + hw, r.top() + r.height() * 0.58), Pos2::new(cx, r.top() + r.height() * 0.85)], s);
}

pub fn draw_doc_icon(p: &egui::Painter, r: Rect, c: Color32) {
    let s = Stroke::new(1.3_f32, c);
    let box_r = Rect::from_min_max(
        Pos2::new(r.left() + 2.0, r.top() + 1.0),
        Pos2::new(r.right() - 2.0, r.bottom() - 1.0),
    );
    p.rect_stroke(box_r, CornerRadius::same(2), s, StrokeKind::Inside);
    p.line_segment([Pos2::new(box_r.left() + 2.5, box_r.top() + 4.0), Pos2::new(box_r.right() - 2.5, box_r.top() + 4.0)], s);
    p.line_segment([Pos2::new(box_r.left() + 2.5, box_r.center().y + 0.5), Pos2::new(box_r.right() - 2.5, box_r.center().y + 0.5)], s);
    p.line_segment([Pos2::new(box_r.left() + 2.5, box_r.bottom() - 3.5), Pos2::new(box_r.right() - 4.0, box_r.bottom() - 3.5)], s);
}

pub fn draw_archive_icon(p: &egui::Painter, r: Rect, c: Color32) {
    let s = Stroke::new(1.3_f32, c);
    let lid = Rect::from_min_max(Pos2::new(r.left() + 1.0, r.top() + 2.0), Pos2::new(r.right() - 1.0, r.top() + 5.5));
    let body = Rect::from_min_max(Pos2::new(r.left() + 2.2, r.top() + 5.5), Pos2::new(r.right() - 2.2, r.bottom() - 1.5));
    p.rect_stroke(lid, CornerRadius::same(1), s, StrokeKind::Inside);
    p.rect_stroke(body, CornerRadius::same(1), s, StrokeKind::Inside);
    p.line_segment([Pos2::new(r.center().x - 2.0, body.top() + 3.0), Pos2::new(r.center().x + 2.0, body.top() + 3.0)], s);
}

pub fn draw_crosshair_icon(p: &egui::Painter, r: Rect, c: Color32) {
    let s = Stroke::new(1.35_f32, c);
    let rad = r.width().min(r.height()) * 0.34;
    p.circle_stroke(r.center(), rad, s);
    p.line_segment([Pos2::new(r.center().x, r.top() + 0.5), Pos2::new(r.center().x, r.center().y - rad * 0.55)], s);
    p.line_segment([Pos2::new(r.center().x, r.center().y + rad * 0.55), Pos2::new(r.center().x, r.bottom() - 0.5)], s);
    p.line_segment([Pos2::new(r.left() + 0.5, r.center().y), Pos2::new(r.center().x - rad * 0.55, r.center().y)], s);
    p.line_segment([Pos2::new(r.center().x + rad * 0.55, r.center().y), Pos2::new(r.right() - 0.5, r.center().y)], s);
}

pub fn draw_cpu_icon(p: &egui::Painter, r: Rect, c: Color32) {
    let s = Stroke::new(1.2_f32, c);
    let core = r.shrink(3.0);
    p.rect_stroke(core, CornerRadius::same(1), s, StrokeKind::Inside);
    for off in [-2.2_f32, 2.2_f32] {
        p.line_segment([Pos2::new(core.center().x + off, r.top()), Pos2::new(core.center().x + off, core.top())], s);
        p.line_segment([Pos2::new(core.center().x + off, core.bottom()), Pos2::new(core.center().x + off, r.bottom())], s);
        p.line_segment([Pos2::new(r.left(), core.center().y + off), Pos2::new(core.left(), core.center().y + off)], s);
        p.line_segment([Pos2::new(core.right(), core.center().y + off), Pos2::new(r.right(), core.center().y + off)], s);
    }
}

pub fn draw_star_icon(p: &egui::Painter, r: Rect, c: Color32) {
    let s = Stroke::new(1.3_f32, c);
    let cx = r.center().x;
    let cy = r.center().y;
    let outer = r.width().min(r.height()) * 0.48;
    let inner = outer * 0.44;
    let mut pts = Vec::with_capacity(11);
    for i in 0..=10 {
        let angle = -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::PI / 5.0;
        let rad = if i % 2 == 0 { outer } else { inner };
        pts.push(Pos2::new(cx + angle.cos() * rad, cy + angle.sin() * rad));
    }
    for w in pts.windows(2) {
        p.line_segment([w[0], w[1]], s);
    }
}

pub fn draw_search_icon(p: &egui::Painter, r: Rect, c: Color32) {
    let s = Stroke::new(1.4_f32, c);
    let center = Pos2::new(r.left() + r.width() * 0.42, r.top() + r.height() * 0.42);
    let rad = r.width().min(r.height()) * 0.28;
    p.circle_stroke(center, rad, s);
    p.line_segment(
        [
            center + Vec2::new(rad * 0.72, rad * 0.72),
            Pos2::new(r.right() - 1.5, r.bottom() - 1.5),
        ],
        s,
    );
}

pub fn draw_chevron_icon(p: &egui::Painter, r: Rect, c: Color32, open: bool) {
    let s = Stroke::new(1.5_f32, c);
    let cx = r.center().x;
    let cy = r.center().y;
    if open {
        p.line_segment([Pos2::new(cx - 3.5, cy - 1.8), Pos2::new(cx, cy + 2.0)], s);
        p.line_segment([Pos2::new(cx, cy + 2.0), Pos2::new(cx + 3.5, cy - 1.8)], s);
    } else {
        p.line_segment([Pos2::new(cx - 1.8, cy - 3.5), Pos2::new(cx + 2.0, cy)], s);
        p.line_segment([Pos2::new(cx + 2.0, cy), Pos2::new(cx - 1.8, cy + 3.5)], s);
    }
}

pub fn draw_repeat_icon(p: &egui::Painter, r: Rect, c: Color32) {
    let s = Stroke::new(1.6_f32, c);
    let rad = r.width().min(r.height()) * 0.36;
    p.circle_stroke(r.center(), rad, s);
    // Small arrow head on top-right
    let tip = Pos2::new(r.center().x + rad * 0.78, r.center().y - rad * 0.55);
    p.line_segment([tip, Pos2::new(tip.x + 1.5, tip.y - 3.5)], s);
    p.line_segment([tip, Pos2::new(tip.x - 3.5, tip.y - 0.5)], s);
}

pub fn draw_toggle_icon(p: &egui::Painter, r: Rect, c: Color32) {
    let s = Stroke::new(1.5_f32, c);
    let pill = Rect::from_center_size(r.center(), Vec2::new(r.width() * 0.92, r.height() * 0.56));
    p.rect_stroke(pill, CornerRadius::same((pill.height() * 0.5) as u8), s, StrokeKind::Inside);
    p.circle_filled(Pos2::new(pill.left() + pill.height() * 0.5, pill.center().y), pill.height() * 0.28, c);
}

pub fn draw_sequence_icon(p: &egui::Painter, r: Rect, c: Color32) {
    let s = Stroke::new(1.3_f32, c);
    let back = Rect::from_min_max(Pos2::new(r.left() + 1.0, r.top() + 1.0), Pos2::new(r.right() - 4.0, r.bottom() - 4.0));
    let front = Rect::from_min_max(Pos2::new(r.left() + 4.0, r.top() + 4.0), Pos2::new(r.right() - 1.0, r.bottom() - 1.0));
    p.rect_stroke(back, CornerRadius::same(2), s, StrokeKind::Inside);
    p.rect_filled(front, CornerRadius::same(2), BG_CARD);
    p.rect_stroke(front, CornerRadius::same(2), s, StrokeKind::Inside);
}

pub fn draw_mouse_mini_icon(p: &egui::Painter, r: Rect, highlight: Option<&str>, outline: Color32) {
    let w = r.height() * 0.72;
    let body = Rect::from_center_size(r.center(), Vec2::new(w, r.height()));
    let rad = (body.width() * 0.48) as u8;
    p.rect_filled(body, CornerRadius::same(rad), Color32::from_rgb(0x10, 0x13, 0x20));
    p.rect_stroke(body, CornerRadius::same(rad), Stroke::new(1.3_f32, outline), StrokeKind::Inside);

    let top_h = body.height() * 0.40;
    let mid_x = body.center().x;

    // Divider line
    p.line_segment(
        [Pos2::new(body.left() + 1.0, body.top() + top_h), Pos2::new(body.right() - 1.0, body.top() + top_h)],
        Stroke::new(0.9_f32, with_alpha(outline, 130)),
    );
    p.line_segment(
        [Pos2::new(mid_x, body.top() + 1.0), Pos2::new(mid_x, body.top() + top_h)],
        Stroke::new(0.9_f32, with_alpha(outline, 130)),
    );

    if let Some(hl) = highlight {
        match hl {
            "LButton" => {
                let left = Rect::from_min_max(
                    Pos2::new(body.left() + 1.2, body.top() + 1.2),
                    Pos2::new(mid_x - 0.5, body.top() + top_h - 0.5),
                );
                p.rect_filled(left, CornerRadius::same(3), ACCENT_CYAN);
            }
            "RButton" => {
                let right = Rect::from_min_max(
                    Pos2::new(mid_x + 0.5, body.top() + 1.2),
                    Pos2::new(body.right() - 1.2, body.top() + top_h - 0.5),
                );
                p.rect_filled(right, CornerRadius::same(3), ACCENT_CYAN);
            }
            "MButton" | "WheelUp" | "WheelDown" => {
                let wheel = Rect::from_center_size(
                    Pos2::new(mid_x, body.top() + top_h * 0.52),
                    Vec2::new(body.width() * 0.24, body.height() * 0.25),
                );
                p.rect_filled(wheel, CornerRadius::same(2), ACCENT_CYAN);
            }
            _ => {}
        }
    }

    // Scroll indicator chevron if WheelUp / WheelDown
    if highlight == Some("WheelUp") {
        let cy = body.bottom() - body.height() * 0.24;
        let s = Stroke::new(1.3_f32, ACCENT_CYAN);
        p.line_segment([Pos2::new(mid_x - 3.0, cy + 1.5), Pos2::new(mid_x, cy - 1.8)], s);
        p.line_segment([Pos2::new(mid_x, cy - 1.8), Pos2::new(mid_x + 3.0, cy + 1.5)], s);
    } else if highlight == Some("WheelDown") {
        let cy = body.bottom() - body.height() * 0.24;
        let s = Stroke::new(1.3_f32, ACCENT_CYAN);
        p.line_segment([Pos2::new(mid_x - 3.0, cy - 1.5), Pos2::new(mid_x, cy + 1.8)], s);
        p.line_segment([Pos2::new(mid_x, cy + 1.8), Pos2::new(mid_x + 3.0, cy - 1.5)], s);
    }
}

pub fn draw_down_arrow_icon(p: &egui::Painter, r: Rect, c: Color32) {
    let s = Stroke::new(1.3_f32, c);
    let cx = r.center().x;
    p.line_segment([Pos2::new(cx, r.top() + 1.0), Pos2::new(cx, r.bottom() - 1.0)], s);
    p.line_segment([Pos2::new(cx - 2.5, r.bottom() - 3.5), Pos2::new(cx, r.bottom() - 1.0)], s);
    p.line_segment([Pos2::new(cx + 2.5, r.bottom() - 3.5), Pos2::new(cx, r.bottom() - 1.0)], s);
}

pub fn draw_up_arrow_icon(p: &egui::Painter, r: Rect, c: Color32) {
    let s = Stroke::new(1.3_f32, c);
    let cx = r.center().x;
    p.line_segment([Pos2::new(cx, r.top() + 1.0), Pos2::new(cx, r.bottom() - 1.0)], s);
    p.line_segment([Pos2::new(cx - 2.5, r.top() + 3.5), Pos2::new(cx, r.top() + 1.0)], s);
    p.line_segment([Pos2::new(cx + 2.5, r.top() + 3.5), Pos2::new(cx, r.top() + 1.0)], s);
}

/// Sleek sliding pill toggle switch matching Screenshot 4's footer.
pub fn draw_pill_switch(ui: &mut egui::Ui, checked: &mut bool) -> egui::Response {
    let size = Vec2::new(38.0, 20.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    if resp.clicked() {
        *checked = !*checked;
    }
    let p = ui.painter();
    let rad = CornerRadius::same(10);
    let bg = if *checked {
        ACCENT_CYAN
    } else {
        Color32::from_rgb(0x26, 0x2C, 0x40)
    };
    let border = if *checked { ACCENT_CYAN } else { BORDER_BRIGHT };
    p.rect_filled(rect, rad, bg);
    p.rect_stroke(rect, rad, Stroke::new(1.0_f32, border), StrokeKind::Inside);
    let knob_x = if *checked {
        rect.right() - 10.0
    } else {
        rect.left() + 10.0
    };
    p.circle_filled(
        Pos2::new(knob_x, rect.center().y),
        7.0,
        if *checked { Color32::WHITE } else { TEXT_SECONDARY },
    );
    resp
}
