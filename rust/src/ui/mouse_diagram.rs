use crate::config::{ActionType, AppConfig, ButtonLayoutDef, Layer};
use crate::ui::theme::{
    draw_zap_icon, layer_accent, with_alpha, ACCENT_AMBER, ACCENT_CYAN, BORDER_SUBTLE,
    STATUS_ACTIVE, STATUS_MINT, TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY,
};
use egui::{
    Align2, Color32, ColorImage, CornerRadius, FontId, Key, Pos2, Rect, Sense, Stroke, StrokeKind,
    TextureHandle, TextureOptions, Vec2,
};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::{Duration, Instant};

// Matches web/style.css (.mouse-render-wrapper 620x480) + web/index.html (SVG viewBox 860x500)
const WRAP_W: f32 = 620.0;
const WRAP_H: f32 = 480.0;
const SVG_W: f32 = 860.0;
const SVG_H: f32 = 500.0;

pub struct DiagramOutput {
    pub clicked_button: Option<String>,
    pub double_clicked_button: Option<String>,
    pub open_hw_config: Option<String>,
    pub dropped_on_button: Option<String>,
    pub stage_rect: Rect,
}

pub struct MouseTextureCache {
    loaded_name: String,
    texture: Option<TextureHandle>,
    size: Vec2,
}

impl Default for MouseTextureCache {
    fn default() -> Self {
        Self {
            loaded_name: String::new(),
            texture: None,
            size: Vec2::new(536.0, 465.0),
        }
    }
}

impl MouseTextureCache {
    pub fn ensure_loaded(&mut self, ctx: &egui::Context, asset_root: Option<&Path>, image_name: &str) {
        if self.loaded_name == image_name {
            return;
        }
        self.loaded_name = image_name.to_string();
        self.texture = None;

        let disk_bytes = asset_root
            .and_then(|root| std::fs::read(root.join("assets").join(image_name)).ok());
        let bytes_ref: &[u8] = if let Some(ref b) = disk_bytes {
            b.as_slice()
        } else if let Some(embedded) = crate::embedded_assets::mouse_image_bytes(image_name) {
            embedded
        } else {
            return;
        };
        let Ok(dyn_img) = image::load_from_memory(bytes_ref) else {
            return;
        };
        let rgba = dyn_img.to_rgba8();
        let size = [rgba.width() as usize, rgba.height() as usize];
        self.size = Vec2::new(size[0] as f32, size[1] as f32);
        let color_img = ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
        self.texture = Some(ctx.load_texture(
            format!("mouse_{image_name}"),
            color_img,
            TextureOptions::LINEAR,
        ));
    }
}

#[allow(clippy::too_many_arguments)]
pub fn render_mouse_diagram(
    ui: &mut egui::Ui,
    config: &AppConfig,
    current_profile: &str,
    viewed_layer: Layer,
    selected_button: &str,
    hovered_button: &mut Option<String>,
    pressed_buttons: &HashSet<String>,
    button_flash_at: &HashMap<String, Instant>,
    last_wheel_flash: Option<&(String, Instant)>,
    is_calibrating: bool,
    calib_draft: &mut HashMap<String, (f32, f32)>,
    texture_cache: &MouseTextureCache,
    is_dragging_command: bool,
    hidpp_host_mode: bool,
) -> DiagramOutput {
    let avail = ui.available_rect_before_wrap();
    let total_rect = Rect::from_min_size(
        avail.min,
        Vec2::new(avail.width().max(640.0), avail.height().max(400.0)),
    );
    ui.allocate_rect(total_rect, Sense::hover());

    let mut output = DiagramOutput {
        clicked_button: None,
        double_clicked_button: None,
        open_hw_config: None,
        dropped_on_button: None,
        stage_rect: total_rect,
    };

    // Arrow-key nudging while calibrating (1px normal, 5px with Shift)
    if is_calibrating {
        let (dx, dy) = ui.ctx().input(|i| {
            let step = if i.modifiers.shift { 5.0_f32 } else { 1.0_f32 };
            let mut dx = 0.0_f32;
            let mut dy = 0.0_f32;
            if i.key_pressed(Key::ArrowLeft) {
                dx -= step;
            }
            if i.key_pressed(Key::ArrowRight) {
                dx += step;
            }
            if i.key_pressed(Key::ArrowUp) {
                dy -= step;
            }
            if i.key_pressed(Key::ArrowDown) {
                dy += step;
            }
            (dx, dy)
        });
        if dx != 0.0 || dy != 0.0 {
            if let Some(base) = config
                .button_layouts
                .iter()
                .find(|b| b.id == selected_button)
                .map(|b| (b.x, b.y))
            {
                let entry = calib_draft.entry(selected_button.to_string()).or_insert(base);
                entry.0 = (entry.0 + dx).round();
                entry.1 = (entry.1 + dy).round();
            }
        }
    }

    let accent = layer_accent(viewed_layer);
    let pointer_pos = ui.ctx().input(|i| i.pointer.hover_pos().or(i.pointer.interact_pos()));
    let pointer_released = ui.ctx().input(|i| i.pointer.any_released());

    // Center the 3-column stage (max 1040px wide) so cards stay snug next to the mouse
    let stage_w = total_rect.width().min(1040.0);
    let stage_area = Rect::from_center_size(
        total_rect.center(),
        Vec2::new(stage_w, total_rect.height()),
    );
    let card_col_w = (stage_w * 0.18).clamp(155.0, 176.0);
    let side_pad = 16.0;
    let bottom_reserve = 56.0;
    let left_col = Rect::from_min_max(
        Pos2::new(stage_area.left() + side_pad, stage_area.top() + 14.0),
        Pos2::new(
            stage_area.left() + side_pad + card_col_w,
            stage_area.bottom() - bottom_reserve,
        ),
    );
    let right_col = Rect::from_min_max(
        Pos2::new(stage_area.right() - side_pad - card_col_w, stage_area.top() + 14.0),
        Pos2::new(
            stage_area.right() - side_pad,
            stage_area.bottom() - bottom_reserve,
        ),
    );
    let center_rect = Rect::from_min_max(
        Pos2::new(left_col.right() + 10.0, stage_area.top() + 10.0),
        Pos2::new(right_col.left() - 10.0, stage_area.bottom() - bottom_reserve),
    );

    // Match web/style.css (.mouse-render-wrapper max 620x480) + SVG viewBox (860x500 xMidYMid meet)
    let scale = (center_rect.width() / WRAP_W)
        .min(center_rect.height() / WRAP_H)
        .clamp(0.45, 1.0_f32);
    let wrap_rect =
        Rect::from_center_size(center_rect.center(), Vec2::new(WRAP_W * scale, WRAP_H * scale));
    let svg_scale = (wrap_rect.width() / SVG_W).min(wrap_rect.height() / SVG_H);
    let svg_size = Vec2::new(SVG_W * svg_scale, SVG_H * svg_scale);
    let svg_origin = wrap_rect.center() - svg_size * 0.5;

    let svg_to_screen = |x: f32, y: f32| -> Pos2 {
        Pos2::new(svg_origin.x + x * svg_scale, svg_origin.y + y * svg_scale)
    };
    let screen_to_svg = |p: Pos2| -> (f32, f32) {
        (
            (p.x - svg_origin.x) / svg_scale,
            (p.y - svg_origin.y) / svg_scale,
        )
    };

    let painter = ui.painter().clone();

    // Draw mouse image cleanly on dark obsidian backdrop (no hard circular discs)
    if let Some(ref tex) = texture_cache.texture {
        let img_scale = (wrap_rect.width() / texture_cache.size.x)
            .min(wrap_rect.height() / texture_cache.size.y);
        let draw_size = texture_cache.size * img_scale;
        let img_rect = Rect::from_center_size(wrap_rect.center(), draw_size);
        painter.image(
            tex.id(),
            img_rect,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
    } else {
        painter.rect_filled(wrap_rect, CornerRadius::same(16), Color32::from_rgb(0x11, 0x15, 0x21));
        painter.rect_stroke(
            wrap_rect,
            CornerRadius::same(16),
            Stroke::new(1.0_f32, BORDER_SUBTLE),
            StrokeKind::Inside,
        );
        painter.text(
            wrap_rect.center(),
            Align2::CENTER_CENTER,
            format!("Mouse image not found:\nassets/{}", config.general.mouse_image),
            FontId::proportional(13.5),
            TEXT_MUTED,
        );
    }

    // Separate buttons into left and right columns
    let left_buttons: Vec<&ButtonLayoutDef> = config
        .button_layouts
        .iter()
        .filter(|b| b.side != "right")
        .collect();
    let right_buttons: Vec<&ButtonLayoutDef> = config
        .button_layouts
        .iter()
        .filter(|b| b.side == "right")
        .collect();

    let mut card_rects: HashMap<String, (Rect, bool)> = HashMap::new();
    layout_card_column(left_col, &left_buttons, true, &mut card_rects);
    layout_card_column(right_col, &right_buttons, false, &mut card_rects);

    let wheel_flash_btn = last_wheel_flash.and_then(|(b, at)| {
        if at.elapsed() < Duration::from_millis(200) {
            Some(b.as_str())
        } else {
            None
        }
    });

    // Determine drop target if currently dragging a command from the catalog
    let mut drop_target_id: Option<String> = None;
    if is_dragging_command {
        if let Some(pp) = pointer_pos {
            for btn in &config.button_layouts {
                let (px, py) = calib_draft.get(&btn.id).copied().unwrap_or((btn.x, btn.y));
                let target = svg_to_screen(px, py);
                if pp.distance(target) <= 20.0 {
                    drop_target_id = Some(btn.id.clone());
                    break;
                }
            }
            if drop_target_id.is_none() {
                for btn in &config.button_layouts {
                    if let Some(&(rect, _)) = card_rects.get(&btn.id) {
                        if rect.expand(3.0).contains(pp) {
                            drop_target_id = Some(btn.id.clone());
                            break;
                        }
                    }
                }
            }
            if pointer_released {
                if let Some(ref tid) = drop_target_id {
                    output.dropped_on_button = Some(tid.clone());
                }
            }
        }
    }

    let is_btn_live = |id: &str| -> bool {
        pressed_buttons.contains(id)
            || wheel_flash_btn == Some(id)
            || button_flash_at
                .get(id)
                .is_some_and(|at| at.elapsed() < Duration::from_millis(75))
    };

    let mut new_hover: Option<String> = None;

    // 1. Draw dashed cubic Bezier leader lines first (under cards & hotspots)
    for btn in &config.button_layouts {
        let Some(&(card_rect, is_left)) = card_rects.get(&btn.id) else {
            continue;
        };
        let (px, py) = calib_draft
            .get(&btn.id)
            .copied()
            .unwrap_or((btn.x, btn.y));
        let target = svg_to_screen(px, py);
        let anchor = Pos2::new(
            if is_left { card_rect.right() } else { card_rect.left() },
            card_rect.center().y,
        );
        let is_selected = selected_button == btn.id;
        let is_hovered = hovered_button.as_deref() == Some(btn.id.as_str());
        let is_pressed = is_btn_live(&btn.id);
        let is_drop = drop_target_id.as_deref() == Some(btn.id.as_str());

        let line_color = if is_pressed {
            STATUS_ACTIVE
        } else if is_drop {
            ACCENT_CYAN
        } else if is_calibrating && is_selected {
            ACCENT_AMBER
        } else if is_selected || is_hovered {
            accent
        } else {
            with_alpha(accent, 90)
        };
        let line_w = if is_pressed || is_selected || is_drop {
            2.1_f32
        } else if is_hovered {
            1.6_f32
        } else {
            1.15_f32
        };
        let with_glow = is_pressed || is_selected || is_hovered || is_drop;

        let mid_x = (anchor.x + target.x) * 0.5;
        draw_dashed_cubic_bezier(
            &painter,
            [anchor, Pos2::new(mid_x, anchor.y), Pos2::new(mid_x, target.y), target],
            line_color,
            line_w,
            3.5_f32,
            3.0_f32,
            with_glow,
        );
        painter.circle_filled(
            anchor,
            if is_selected || is_pressed || is_drop { 3.2 } else { 2.4 },
            line_color,
        );
    }

    // 2. Draw compact callout cards matching Screenshot 3
    for btn in &config.button_layouts {
        let Some(&(card_rect, _is_left)) = card_rects.get(&btn.id) else {
            continue;
        };
        let is_drop = drop_target_id.as_deref() == Some(btn.id.as_str());

        let badge_text = config.card_badge_label(&btn.id);
        let tag_galley = painter.layout_no_wrap(
            badge_text,
            FontId::monospace(9.5),
            TEXT_PRIMARY,
        );
        let tag_bg = Rect::from_min_size(
            Pos2::new(card_rect.left() + 8.0, card_rect.top() + 6.0),
            Vec2::new((tag_galley.size().x + 8.0).min(card_rect.width() - 16.0), 15.0),
        );

        let hw_label = if hidpp_host_mode
            && !matches!(btn.id.as_str(), "WheelUp" | "WheelDown" | "LeftClick" | "RightClick")
        {
            "HID++"
        } else {
            btn.hw_key.as_str()
        };
        let hw_rect_opt = if !hw_label.is_empty() {
            let hw_color = if hw_label == "HID++" {
                ACCENT_CYAN
            } else {
                hw_key_badge_color(hw_label, accent)
            };
            let hw_galley = painter.layout_no_wrap(
                hw_label.to_string(),
                FontId::monospace(9.0),
                hw_color,
            );
            let r = Rect::from_min_size(
                Pos2::new(tag_bg.right() + 5.0, card_rect.top() + 6.0),
                Vec2::new(hw_galley.size().x + 7.0, 15.0),
            );
            if r.right() <= card_rect.right() - 4.0 {
                Some((r, hw_color, hw_galley))
            } else {
                None
            }
        } else {
            None
        };

        let id = ui.id().with(("btn_card", &btn.id));
        let resp = ui.interact(card_rect, id, Sense::click());
        if resp.hovered() {
            new_hover = Some(btn.id.clone());
        }
        if resp.clicked() {
            let clicked_hw_pill = hw_rect_opt
                .as_ref()
                .zip(resp.interact_pointer_pos())
                .map(|((r, _, _), pp)| r.expand(2.0).contains(pp))
                .unwrap_or(false);
            output.clicked_button = Some(btn.id.clone());
            if clicked_hw_pill {
                output.open_hw_config = Some(btn.id.clone());
            }
        }
        if resp.double_clicked() {
            output.double_clicked_button = Some(btn.id.clone());
        }
        resp.context_menu(|ui| {
            if ui.button("Edit Action / Macro").clicked() {
                output.double_clicked_button = Some(btn.id.clone());
                ui.close_menu();
            }
            if ui.button("Configure Hardware Key").clicked() {
                output.open_hw_config = Some(btn.id.clone());
                ui.close_menu();
            }
        });

        let mapping = config.get_button_mapping(current_profile, &btn.id);
        let act = mapping.for_layer(viewed_layer);
        let is_active_shift_trigger = viewed_layer != Layer::Normal
            && mapping.normal.shift_layer() == Some(viewed_layer);
        let is_selected = selected_button == btn.id;
        let is_hovered = resp.hovered() || hovered_button.as_deref() == Some(btn.id.as_str());
        let is_pressed = is_btn_live(&btn.id);
        let is_shift_btn = act.is_shift_modifier() || is_active_shift_trigger;

        let fill = if is_drop {
            with_alpha(ACCENT_CYAN, 40)
        } else if is_pressed {
            with_alpha(STATUS_ACTIVE, 38)
        } else if is_selected {
            with_alpha(accent, 28)
        } else if is_hovered {
            Color32::from_rgb(0x19, 0x1F, 0x32)
        } else {
            Color32::from_rgb(0x11, 0x15, 0x21)
        };
        let border = if is_drop {
            Stroke::new(1.8_f32, ACCENT_CYAN)
        } else if is_pressed {
            Stroke::new(1.7_f32, STATUS_ACTIVE)
        } else if is_selected {
            Stroke::new(1.5_f32, accent)
        } else if is_shift_btn {
            Stroke::new(1.1_f32, with_alpha(ACCENT_AMBER, 130))
        } else if is_hovered {
            Stroke::new(1.1_f32, with_alpha(accent, 165))
        } else {
            Stroke::new(1.0_f32, BORDER_SUBTLE)
        };

        if is_selected || is_pressed || is_drop {
            let glow_col = if is_pressed { STATUS_ACTIVE } else if is_drop { ACCENT_CYAN } else { accent };
            painter.rect_stroke(
                card_rect.expand(1.5),
                CornerRadius::same(8),
                Stroke::new(2.8_f32, with_alpha(glow_col, 40)),
                StrokeKind::Outside,
            );
        }

        painter.rect_filled(card_rect, CornerRadius::same(7), fill);
        painter.rect_stroke(card_rect, CornerRadius::same(7), border, StrokeKind::Inside);

        // Tag pill
        painter.rect_filled(
            tag_bg,
            CornerRadius::same(4),
            Color32::from_rgb(0x1D, 0x22, 0x32),
        );
        painter.rect_stroke(
            tag_bg,
            CornerRadius::same(4),
            Stroke::new(1.0_f32, with_alpha(Color32::WHITE, 22)),
            StrokeKind::Inside,
        );
        painter.galley(
            Pos2::new(tag_bg.left() + 4.0, tag_bg.center().y - tag_galley.size().y * 0.5),
            tag_galley,
            TEXT_PRIMARY,
        );

        // HW key pill (omitted when empty, e.g. Scroll Up / Scroll Down)
        if let Some((hw_rect, hw_color, hw_galley)) = hw_rect_opt {
            painter.rect_filled(hw_rect, CornerRadius::same(4), with_alpha(hw_color, 24));
            painter.rect_stroke(
                hw_rect,
                CornerRadius::same(4),
                Stroke::new(1.0_f32, with_alpha(hw_color, 105)),
                StrokeKind::Inside,
            );
            painter.galley(
                Pos2::new(hw_rect.left() + 3.5, hw_rect.center().y - hw_galley.size().y * 0.5),
                hw_galley,
                hw_color,
            );
        }

        // Row 2: Action Label (with tiny lightning icon on B-Shift trigger buttons)
        let action_text = if is_active_shift_trigger {
            match viewed_layer {
                Layer::GShift => "B-Shift 1 (Active)",
                Layer::GShift2 => "B-Shift 2 (Active)",
                Layer::Normal => "B-Shift (Active)",
            }
        } else if act.label.is_empty() {
            if act.cmd.is_empty() {
                "Default"
            } else {
                act.cmd.as_str()
            }
        } else {
            act.label.as_str()
        };
        let is_plain_default = act.action_type == ActionType::Default
            || action_text.eq_ignore_ascii_case("Left Click")
            || action_text.eq_ignore_ascii_case("Right Click")
            || action_text.eq_ignore_ascii_case("Default");
        let label_color = if is_pressed {
            Color32::WHITE
        } else if is_drop {
            ACCENT_CYAN
        } else if is_shift_btn {
            ACCENT_AMBER
        } else if is_plain_default {
            TEXT_SECONDARY
        } else {
            accent
        };

        let mut text_x = card_rect.left() + 8.0;
        let text_y = card_rect.top() + 26.0;
        if is_shift_btn {
            let zr = Rect::from_min_size(Pos2::new(text_x, text_y + 1.0), Vec2::splat(11.0));
            draw_zap_icon(&painter, zr, ACCENT_AMBER);
            text_x += 14.0;
        }
        let max_chars = ((card_rect.right() - text_x - 8.0) / 6.3).max(6.0) as usize;
        painter.text(
            Pos2::new(text_x, text_y),
            Align2::LEFT_TOP,
            truncate_chars(action_text, max_chars),
            FontId::proportional(10.5),
            label_color,
        );
    }

    // 3. Draw interactive hotspot pins on top of mouse image
    for btn in &config.button_layouts {
        let (px, py) = calib_draft
            .get(&btn.id)
            .copied()
            .unwrap_or((btn.x, btn.y));
        let target = svg_to_screen(px, py);
        let is_selected = selected_button == btn.id;
        let is_hovered = hovered_button.as_deref() == Some(btn.id.as_str());
        let is_pressed = is_btn_live(&btn.id);
        let is_drop = drop_target_id.as_deref() == Some(btn.id.as_str());
        let active = is_selected || is_pressed || is_drop;

        let radius = if is_calibrating {
            8.5
        } else if active {
            6.5
        } else {
            5.5
        };

        let hit_rect = Rect::from_center_size(target, Vec2::splat((radius + 9.0) * 2.0));
        let sense = if is_calibrating {
            Sense::click_and_drag()
        } else {
            Sense::click()
        };
        let resp = ui.interact(hit_rect, ui.id().with(("hotspot", &btn.id)), sense);

        if resp.hovered() {
            new_hover = Some(btn.id.clone());
        }
        if resp.clicked() {
            output.clicked_button = Some(btn.id.clone());
        }
        if resp.double_clicked() && !is_calibrating {
            output.double_clicked_button = Some(btn.id.clone());
        }
        if is_calibrating && resp.dragged() {
            if let Some(pointer) = resp.interact_pointer_pos() {
                let (nx, ny) = screen_to_svg(pointer);
                calib_draft.insert(btn.id.clone(), (nx.round(), ny.round()));
            }
        }

        let pin_color = if is_pressed {
            STATUS_ACTIVE
        } else if is_drop {
            ACCENT_CYAN
        } else if is_calibrating {
            ACCENT_AMBER
        } else {
            accent
        };

        if active || is_hovered || is_calibrating {
            painter.circle_filled(target, 16.0, with_alpha(pin_color, if active { 52 } else { 30 }));
            painter.circle_filled(target, 10.5, with_alpha(pin_color, if active { 110 } else { 62 }));
        }

        if active {
            painter.circle_filled(target, radius, Color32::WHITE);
            painter.circle_stroke(target, radius, Stroke::new(2.0_f32, pin_color));
        } else {
            painter.circle_filled(target, radius, Color32::from_rgba_unmultiplied(0x10, 0x14, 0x22, 225));
            painter.circle_stroke(target, radius, Stroke::new(1.5_f32, pin_color));
        }

        let pin_tag = config.hotspot_pin_label(&btn.id);
        let lbl = if is_calibrating {
            format!("{pin_tag} ({px:.0},{py:.0})")
        } else {
            pin_tag
        };
        painter.text(
            Pos2::new(target.x, target.y - radius - 8.0),
            Align2::CENTER_BOTTOM,
            lbl,
            FontId::monospace(if active { 10.5 } else { 9.0 }),
            if is_calibrating {
                ACCENT_AMBER
            } else if active {
                Color32::WHITE
            } else {
                with_alpha(TEXT_PRIMARY, 205)
            },
        );
    }

    *hovered_button = new_hover;
    output
}

fn hw_key_badge_color(hw_key: &str, layer_accent: Color32) -> Color32 {
    let lower = hw_key.to_ascii_lowercase();
    if lower.starts_with('f') && lower.len() >= 2 && lower[1..].chars().all(|c| c.is_ascii_digit()) {
        layer_accent
    } else if matches!(
        lower.as_str(),
        "mbutton" | "middle" | "xbutton1" | "xbutton2" | "wheelleft" | "wheelright" | "tiltleft" | "tiltright"
    ) {
        STATUS_MINT
    } else {
        TEXT_SECONDARY
    }
}

fn draw_dashed_cubic_bezier(
    painter: &egui::Painter,
    pts: [Pos2; 4],
    color: Color32,
    width: f32,
    dash_len: f32,
    gap_len: f32,
    with_glow: bool,
) {
    const SAMPLES: usize = 96;
    let mut prev = pts[0];
    let mut in_dash = true;
    let mut rem = dash_len.max(0.5_f32);
    let glow_stroke = Stroke::new(width + 4.0_f32, with_alpha(color, 44));
    let main_stroke = Stroke::new(width, color);

    for i in 1..=SAMPLES {
        let t = i as f32 / SAMPLES as f32;
        let mt = 1.0_f32 - t;
        let next = Pos2::new(
            mt * mt * mt * pts[0].x
                + 3.0_f32 * mt * mt * t * pts[1].x
                + 3.0_f32 * mt * t * t * pts[2].x
                + t * t * t * pts[3].x,
            mt * mt * mt * pts[0].y
                + 3.0_f32 * mt * mt * t * pts[1].y
                + 3.0_f32 * mt * t * t * pts[2].y
                + t * t * t * pts[3].y,
        );

        let mut cur = prev;
        let mut seg_left = cur.distance(next);
        while seg_left > 1e-4_f32 {
            let take = rem.min(seg_left);
            let frac = take / seg_left;
            let cut = Pos2::new(
                cur.x + (next.x - cur.x) * frac,
                cur.y + (next.y - cur.y) * frac,
            );
            if in_dash {
                if with_glow {
                    painter.line_segment([cur, cut], glow_stroke);
                }
                painter.line_segment([cur, cut], main_stroke);
            }
            cur = cut;
            seg_left -= take;
            rem -= take;
            if rem <= 1e-4_f32 {
                in_dash = !in_dash;
                rem = if in_dash {
                    dash_len.max(0.5_f32)
                } else {
                    gap_len.max(0.5_f32)
                };
            }
        }
        prev = next;
    }
}

fn layout_card_column(
    col: Rect,
    buttons: &[&ButtonLayoutDef],
    is_left: bool,
    out: &mut HashMap<String, (Rect, bool)>,
) {
    if buttons.is_empty() {
        return;
    }
    let card_h = 46.0_f32;
    let max_gap = 10.0_f32;
    let count = buttons.len();
    let natural_total = count as f32 * card_h + (count.saturating_sub(1) as f32) * max_gap;
    let (h, gap) = if natural_total <= col.height() {
        (card_h, max_gap)
    } else {
        let gap = 5.0_f32;
        let h = ((col.height() - (count.saturating_sub(1) as f32) * gap) / count as f32).max(38.0);
        (h, gap)
    };
    let used = count as f32 * h + (count.saturating_sub(1) as f32) * gap;
    let mut y = col.center().y - used * 0.5;
    for b in buttons {
        let rect = Rect::from_min_size(Pos2::new(col.left(), y), Vec2::new(col.width(), h));
        out.insert(b.id.clone(), (rect, is_left));
        y += h + gap;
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
