pub mod action_editor;
pub mod catalog;
pub mod icon_extract;
pub mod modals;
pub mod mouse_diagram;
pub mod onboard_page;
pub mod theme;
pub mod vendor_hid_page;

use crate::config::{
    ActionDef, ActionType, AppConfig, GlobalShortcutsConfig, Layer, NotificationMode, PlayType,
    ProfileMeta, ShortcutId,
};
use crate::engine::{EngineEvent, UiSharedState};
use crate::hidpp::{HidppCommand, HidppStatus};
use onboard_page::OnboardPageState;
use vendor_hid_page::VendorHidPageState;
use action_editor::{ActionEditorState, EditorOutcome};
use catalog::CATALOG_CATEGORIES;
use crossbeam_channel::Sender;
use egui::{
    Align2, Color32, ColorImage, CornerRadius, FontId, Pos2, Rect, RichText, Sense, Stroke,
    StrokeKind, TextureHandle, TextureOptions, Vec2,
};
use modals::{
    render_activity_log, BackupModal, ButtonConfigModal, ProfileModal, SettingsAction,
    SettingsModal, VirtualKeyInjectorModal,
};
use mouse_diagram::{render_mouse_diagram, MouseTextureCache};
use parking_lot::RwLock;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use theme::{
    apply_theme, draw_archive_icon, draw_chevron_icon, draw_cpu_icon, draw_crosshair_icon,
    draw_doc_icon, draw_keyboard_icon, draw_layers_icon, draw_mouse_mini_icon, draw_search_icon,
    draw_star_icon, draw_zap_icon, layer_accent, with_alpha, ACCENT_AMBER, ACCENT_BLUE,
    ACCENT_CYAN, ACCENT_MAGENTA, BG_CARD, BG_CARD_HOVER, BG_HEADER, BG_INPUT, BG_PANEL,
    BG_PROFILE_BAR, BG_ROOT, BORDER_BRIGHT, BORDER_SUBTLE, STATUS_ACTIVE, STATUS_DANGER,
    STATUS_MINT, STATUS_WARNING, TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY,
};

pub struct StudioSharedHandles {
    pub ui_state: Arc<RwLock<UiSharedState>>,
    pub tx: Sender<EngineEvent>,
    pub asset_root: Option<PathBuf>,
    pub pending_show: Arc<AtomicBool>,
    pub pending_toggle_visible: Arc<AtomicBool>,
    pub pending_exit: Arc<AtomicBool>,
    pub studio_visible: Arc<AtomicBool>,
    pub egui_ctx: Arc<RwLock<Option<egui::Context>>>,
    pub hidpp_host_mode: Arc<AtomicBool>,
    pub hidpp_cmd_tx: Sender<HidppCommand>,
}

#[derive(Default)]
struct UiIconCache {
    indexed: bool,
    icon_paths_lc: HashMap<String, PathBuf>,
    profile_textures: HashMap<String, Option<TextureHandle>>,
}

impl UiIconCache {
    fn ensure_index(&mut self, asset_root: Option<&Path>) {
        if self.indexed {
            return;
        }
        self.indexed = true;
        let Some(root) = asset_root else {
            return;
        };
        let icons_dir = root.join("web").join("icons");
        if let Ok(entries) = std::fs::read_dir(icons_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                let is_png = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.eq_ignore_ascii_case("png"))
                    .unwrap_or(false);
                if !is_png {
                    continue;
                }
                if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                    self.icon_paths_lc.insert(stem.to_ascii_lowercase(), path);
                }
            }
        }
    }

    fn get_profile_icon(
        &mut self,
        ctx: &egui::Context,
        asset_root: Option<&Path>,
        profile: &str,
        meta: Option<&ProfileMeta>,
    ) -> Option<TextureHandle> {
        self.ensure_index(asset_root);
        let cache_key = profile.to_string();
        if let Some(existing) = self.profile_textures.get(&cache_key) {
            return existing.clone();
        }

        let mut candidates: Vec<String> = Vec::new();
        if let Some(m) = meta {
            let ic = m.icon.trim();
            if !ic.is_empty() && !ic.eq_ignore_ascii_case("auto") {
                let stem = ic
                    .strip_suffix(".png")
                    .or_else(|| ic.strip_suffix(".PNG"))
                    .unwrap_or(ic);
                candidates.push(stem.to_ascii_lowercase());
            }
            if !m.target_exe.trim().is_empty() {
                for raw in m.target_exe.split(',') {
                    let exe = raw.trim();
                    let stem = exe
                        .strip_suffix(".exe")
                        .or_else(|| exe.strip_suffix(".EXE"))
                        .unwrap_or(exe);
                    if !stem.is_empty() {
                        candidates.push(stem.to_ascii_lowercase());
                    }
                }
            }
        }
        candidates.push(profile.to_ascii_lowercase());

        let mut loaded = None;
        for c in candidates {
            if let Some(path) = self.icon_paths_lc.get(&c) {
                loaded = load_texture_from_path(ctx, &format!("prof_icon_{profile}"), path);
                if loaded.is_some() {
                    break;
                }
            }
        }
        self.profile_textures.insert(cache_key, loaded.clone());
        loaded
    }
}

fn load_texture_from_path(ctx: &egui::Context, id: &str, path: &Path) -> Option<TextureHandle> {
    let bytes = std::fs::read(path).ok()?;
    let dyn_img = image::load_from_memory(&bytes).ok()?;
    let rgba = dyn_img.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    let img = ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
    Some(ctx.load_texture(id.to_string(), img, TextureOptions::LINEAR))
}

pub struct StudioApp {
    shared: StudioSharedHandles,
    cached_revision: u64,
    cached_config: AppConfig,

    selected_button: String,
    hovered_button: Option<String>,
    viewed_layer: Layer,
    last_physical_layer: Layer,
    sidebar_search: String,
    sidebar_open_sections: HashMap<String, bool>,
    profile_search: String,
    profile_scroll_x: f32,
    last_active_profile: String,

    dragging_command: Option<(String, ActionDef)>,
    local_toast: Option<(String, String, Instant)>,

    is_calibrating: bool,
    calib_draft: HashMap<String, (f32, f32)>,
    texture_cache: MouseTextureCache,
    icon_cache: UiIconCache,

    action_editor: Option<ActionEditorState>,
    hw_modal: Option<ButtonConfigModal>,
    profile_modal: Option<ProfileModal>,
    settings_modal: Option<SettingsModal>,
    backup_modal: Option<BackupModal>,
    vk_injector_modal: Option<VirtualKeyInjectorModal>,
    onboard_state: OnboardPageState,
    show_vendor_hid_page: bool,
    vendor_hid_state: VendorHidPageState,
    profile_ctx_menu: Option<(String, Pos2, bool)>,
    copied_profile_mappings: Option<(String, Vec<(String, crate::config::ButtonMapping)>)>,
    show_activity_log: bool,
    activity_filter: String,
    custom_dpi_draft: u16,
    last_custom_dpi_send: Instant,

    always_on_top: bool,
    window_visible: bool,
    last_focused: bool,
    last_recording_sent: bool,
    force_quit: bool,
}

impl StudioApp {
    pub fn new(cc: &eframe::CreationContext<'_>, shared: StudioSharedHandles) -> Self {
        apply_theme(&cc.egui_ctx, shared.asset_root.as_deref());
        *shared.egui_ctx.write() = Some(cc.egui_ctx.clone());

        let (rev, cfg) = {
            let s = shared.ui_state.read();
            (s.config_revision, s.config.clone())
        };
        // Default select G8 (or first button) to match Screenshot 3
        let selected_button = if cfg.button_layouts.iter().any(|b| b.id == "G8") {
            "G8".to_string()
        } else {
            cfg.button_layouts
                .first()
                .map(|b| b.id.clone())
                .unwrap_or_else(|| "G8".to_string())
        };

        let mut sidebar_open_sections = HashMap::new();
        sidebar_open_sections.insert("Custom Presets".to_string(), true);
        sidebar_open_sections.insert("Text Blocks".to_string(), true);
        sidebar_open_sections.insert("Mouse Clicks & Actions".to_string(), true);

        let initial_visible = shared.studio_visible.load(Ordering::Acquire);
        Self {
            shared,
            cached_revision: rev,
            cached_config: cfg,
            selected_button,
            hovered_button: None,
            viewed_layer: Layer::Normal,
            last_physical_layer: Layer::Normal,
            sidebar_search: String::new(),
            sidebar_open_sections,
            profile_search: String::new(),
            profile_scroll_x: 0.0,
            last_active_profile: String::new(),
            dragging_command: None,
            local_toast: None,
            is_calibrating: false,
            calib_draft: HashMap::new(),
            texture_cache: MouseTextureCache::default(),
            icon_cache: UiIconCache::default(),
            action_editor: None,
            hw_modal: None,
            profile_modal: None,
            settings_modal: None,
            backup_modal: None,
            vk_injector_modal: None,
            onboard_state: OnboardPageState::default(),
            show_vendor_hid_page: false,
            vendor_hid_state: VendorHidPageState::default(),
            profile_ctx_menu: None,
            copied_profile_mappings: None,
            show_activity_log: false,
            activity_filter: String::new(),
            custom_dpi_draft: 1600,
            last_custom_dpi_send: Instant::now(),
            always_on_top: false,
            window_visible: initial_visible,
            last_focused: false,
            last_recording_sent: false,
            force_quit: false,
        }
    }

    fn send(&self, ev: EngineEvent) {
        let _ = self.shared.tx.send(ev);
    }

    fn push_local_toast(&mut self, title: impl Into<String>, subtitle: impl Into<String>) {
        self.local_toast = Some((title.into(), subtitle.into(), Instant::now()));
    }

    fn start_calibration(&mut self) {
        self.is_calibrating = true;
        self.calib_draft = self
            .cached_config
            .button_layouts
            .iter()
            .map(|b| (b.id.clone(), (b.x, b.y)))
            .collect();
    }

    fn sync_from_engine(&mut self) -> (String, Layer, bool, bool, bool) {
        let (prof, layer, suspended, rapid_fire, interc_avail, mut rec_keys) = {
            let mut s = self.shared.ui_state.write();
            let drained: Vec<_> = s.recorded_keys.drain(..).collect();
            let rev = s.config_revision;
            if rev != self.cached_revision {
                self.cached_config = s.config.clone();
                self.cached_revision = rev;
            }
            (
                s.current_profile.clone(),
                s.current_layer,
                s.is_suspended,
                s.rapid_fire_enabled,
                s.interception_available,
                drained,
            )
        };
        let direct_keys = crate::hooks::drain_studio_recorded_keys();
        if !direct_keys.is_empty() {
            // Prefer the direct 1-hop hook queue to avoid duplicating keys also queued via engine
            rec_keys = direct_keys;
        }
        if !rec_keys.is_empty() {
            crate::hooks::diag_log(&format!(
                "sync_from_engine: delivering {} keys to action_editor (present={})",
                rec_keys.len(),
                self.action_editor.is_some()
            ));
            if let Some(ref mut ed) = self.action_editor {
                ed.feed_recorded_keys(&rec_keys);
            }
        }
        (prof, layer, suspended, rapid_fire, interc_avail)
    }

    fn open_editor_for(&mut self, profile: &str, btn_id: &str) {
        let mapping = self.cached_config.get_button_mapping(profile, btn_id);
        let act = mapping.for_layer(self.viewed_layer).clone();
        let display = self.cached_config.card_badge_label(btn_id);
        let delay_ms = self.cached_config.general.game_key_delay_ms;
        self.action_editor = Some(ActionEditorState::open_for(
            profile.to_string(),
            btn_id.to_string(),
            display,
            self.viewed_layer,
            &act,
            delay_ms,
        ));
    }

    fn assign_command(&mut self, profile: &str, btn_id: &str, label: &str, action: ActionDef) {
        let target_layer = if action.is_shift_modifier() {
            Layer::Normal
        } else {
            self.viewed_layer
        };
        self.send(EngineEvent::SaveButtonLayer {
            profile: profile.to_string(),
            btn_id: btn_id.to_string(),
            layer: target_layer,
            action,
        });
        let disp = self.cached_config.button_display_name(btn_id);
        self.push_local_toast(
            "Command Assigned",
            format!("{label} -> {disp} ({})", target_layer.display_name()),
        );
    }

    fn profile_shift_flags(&self, profile: &str) -> (bool, bool) {
        let mut has_s1 = false;
        let mut has_s2 = false;
        for btn in &self.cached_config.button_layouts {
            let m = self.cached_config.get_button_mapping(profile, &btn.id);
            match m.normal.shift_layer() {
                Some(Layer::GShift) => has_s1 = true,
                Some(Layer::GShift2) => has_s2 = true,
                _ => {}
            }
        }
        (has_s1, has_s2)
    }

    fn render_header_bar(
        &mut self,
        ctx: &egui::Context,
        is_suspended: bool,
        rapid_fire: bool,
    ) {
        egui::TopBottomPanel::top("header_bar")
            .exact_height(52.0)
            .frame(
                egui::Frame::NONE
                    .fill(BG_HEADER)
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .inner_margin(egui::Margin::symmetric(14, 8)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.set_height(36.0);
                    ui.spacing_mut().item_spacing.x = 8.0;

                    // ── LEFT: Shortcuts + APP: ACTIVE + Hardware Offline ──
                    if render_header_btn(
                        ui,
                        "Shortcuts",
                        BG_CARD,
                        BORDER_SUBTLE,
                        TEXT_PRIMARY,
                        32.0,
                        Some(draw_keyboard_icon),
                    )
                    .on_hover_text("View & edit global app shortcuts (Ctrl+Shift+F1–F4)")
                    .clicked()
                    {
                        self.settings_modal = Some(SettingsModal::open_on_shortcuts(
                            &self.cached_config,
                            self.shared.asset_root.as_deref(),
                        ));
                    }

                    // Clean APP: ACTIVE pill
                    let status_col = if is_suspended { STATUS_DANGER } else { STATUS_ACTIVE };
                    let status_label = if is_suspended { "APP: STOPPED" } else { "APP: ACTIVE" };
                    let ks_disp = GlobalShortcutsConfig::format_display(
                        &self.cached_config.shortcuts.master_killswitch,
                    );
                    if render_status_pill(ui, status_col, status_label)
                        .on_hover_text(format!("Click or press {ks_disp} to pause/resume"))
                        .clicked()
                    {
                        self.send(EngineEvent::ToggleMasterSuspension);
                    }

                    // Live Logitech HID++ Hardware pill (or Hardware Offline when disconnected)
                    let hidpp_status = self.shared.ui_state.read().hidpp_status.clone();
                    let pill_resp = render_hardware_pill(ui, &hidpp_status);
                    if hidpp_status.connected {
                        let mode_txt = if hidpp_status.host_mode {
                            "Native Host Mode ON (RAM-only, no F13-F20 needed)"
                        } else {
                            "Spy Active (Onboard Mode) — click to toggle Native Host Mode"
                        };
                        let pill_resp = pill_resp.on_hover_text(format!(
                            "{} — {}\nLeft-click: Toggle Native Host Mode\nRight-click: Open Onboard Memory Setup",
                            hidpp_status.device_name, mode_txt
                        ));
                        if pill_resp.clicked() && hidpp_status.has_onboard_profiles {
                            let next = !self.shared.hidpp_host_mode.load(Ordering::Acquire);
                            self.shared.hidpp_host_mode.store(next, Ordering::Release);
                            self.push_local_toast(
                                if next {
                                    "Switching to Native Host Mode"
                                } else {
                                    "Restoring Onboard Mode"
                                },
                                format!("{} (RAM-only, safe on exit)", hidpp_status.device_name),
                            );
                        } else if pill_resp.secondary_clicked() {
                            self.vk_injector_modal = Some(VirtualKeyInjectorModal::open());
                        }
                    } else if pill_resp
                        .on_hover_text("Open Onboard Memory Setup & Virtual Key Injector")
                        .clicked()
                    {
                        self.vk_injector_modal = Some(VirtualKeyInjectorModal::open());
                    }

                    // Live Hardware DPI selector pill (works in BOTH Native HID++ Mode & Onboard Mode)
                    if hidpp_status.connected && hidpp_status.has_adjustable_dpi {
                        let dpi_label = hidpp_status
                            .current_dpi
                            .map(|d| format!("{d} DPI"))
                            .unwrap_or_else(|| "DPI".to_string());
                        let dpi_btn_id = ui.make_persistent_id("hdr_dpi_popup");
                        let dpi_resp = render_header_btn(
                            ui,
                            &dpi_label,
                            with_alpha(ACCENT_CYAN, 20),
                            with_alpha(ACCENT_CYAN, 115),
                            ACCENT_CYAN,
                            32.0,
                            None,
                        )
                        .on_hover_text(
                            "Live hardware DPI (0x2201) — click to pick any Onboard Memory DPI stage while in HID++ Native Mode",
                        );
                        if dpi_resp.clicked() {
                            if let Some(cur) = hidpp_status.current_dpi {
                                self.custom_dpi_draft = cur.clamp(100, 25600);
                            }
                            ui.memory_mut(|m| m.toggle_popup(dpi_btn_id));
                        }
                        egui::popup_below_widget(
                            ui,
                            dpi_btn_id,
                            &dpi_resp,
                            egui::PopupCloseBehavior::CloseOnClickOutside,
                            |ui| {
                                ui.set_min_width(256.0);
                                ui.label(
                                    RichText::new("ONBOARD DPI STAGES")
                                        .font(FontId::monospace(9.5))
                                        .color(TEXT_MUTED)
                                        .strong(),
                                );
                                ui.add_space(4.0);
                                if let Some(ref prof) = hidpp_status.onboard_profile {
                                    for (i, &stage_dpi) in prof.dpi_stages.iter().enumerate() {
                                        if stage_dpi < 100 {
                                            continue;
                                        }
                                        let is_cur = hidpp_status.active_dpi_idx == Some(i as u8)
                                            || (hidpp_status.active_dpi_idx.is_none()
                                                && hidpp_status.current_dpi == Some(stage_dpi));
                                        let is_shift = prof.shift_dpi_idx as usize == i;
                                        let marker = if is_cur { "● " } else { "   " };
                                        let suffix = if is_shift { "  ◆" } else { "" };
                                        let txt = format!(
                                            "{marker}{}.  {} DPI{suffix}",
                                            i + 1,
                                            stage_dpi
                                        );
                                        let col = if is_cur {
                                            ACCENT_CYAN
                                        } else {
                                            TEXT_PRIMARY
                                        };
                                        if ui
                                            .selectable_label(
                                                is_cur,
                                                RichText::new(txt)
                                                    .font(FontId::monospace(11.0))
                                                    .color(col),
                                            )
                                            .clicked()
                                        {
                                            self.custom_dpi_draft = stage_dpi;
                                            let _ = self.shared.hidpp_cmd_tx.send(
                                                HidppCommand::SetDpi {
                                                    dpi: stage_dpi,
                                                    stage_idx: Some(i as u8),
                                                },
                                            );
                                            ui.memory_mut(|m| m.close_popup());
                                        }
                                    }
                                    ui.add_space(2.0);
                                    ui.horizontal(|ui| {
                                        if ui.small_button("− Step").clicked() {
                                            let _ = self
                                                .shared
                                                .hidpp_cmd_tx
                                                .send(HidppCommand::StepDpi { delta: -1 });
                                        }
                                        if ui.small_button("+ Step").clicked() {
                                            let _ = self
                                                .shared
                                                .hidpp_cmd_tx
                                                .send(HidppCommand::StepDpi { delta: 1 });
                                        }
                                    });
                                } else {
                                    ui.label(
                                        RichText::new("No onboard profile loaded")
                                            .small()
                                            .color(TEXT_MUTED),
                                    );
                                }

                                ui.separator();
                                ui.label(
                                    RichText::new("CUSTOM DPI")
                                        .font(FontId::monospace(9.5))
                                        .color(ACCENT_CYAN)
                                        .strong(),
                                );
                                ui.add_space(4.0);
                                ui.spacing_mut().slider_width = 160.0;
                                let slider_resp = ui.add(
                                    egui::Slider::new(&mut self.custom_dpi_draft, 100..=25600)
                                        .step_by(50.0)
                                        .logarithmic(true)
                                        .suffix(" DPI"),
                                );
                                let snapped = ((self.custom_dpi_draft.saturating_add(25)) / 50
                                    * 50)
                                    .clamp(100, 25600);
                                if slider_resp.changed() {
                                    self.custom_dpi_draft = snapped;
                                    let should_send = !slider_resp.dragged()
                                        || self.last_custom_dpi_send.elapsed()
                                            >= Duration::from_millis(60);
                                    if should_send {
                                        self.last_custom_dpi_send = Instant::now();
                                        let _ = self.shared.hidpp_cmd_tx.send(
                                            HidppCommand::SetDpi {
                                                dpi: snapped,
                                                stage_idx: None,
                                            },
                                        );
                                    }
                                } else if slider_resp.drag_stopped() {
                                    self.last_custom_dpi_send = Instant::now();
                                    let _ = self.shared.hidpp_cmd_tx.send(HidppCommand::SetDpi {
                                        dpi: snapped,
                                        stage_idx: None,
                                    });
                                } else if !slider_resp.dragged() && !slider_resp.has_focus() {
                                    if let Some(cur) = hidpp_status.current_dpi {
                                        if self.last_custom_dpi_send.elapsed()
                                            >= Duration::from_millis(250)
                                        {
                                            self.custom_dpi_draft = cur.clamp(100, 25600);
                                        }
                                    }
                                }
                            },
                        );
                    }

                    if render_header_btn(
                        ui,
                        "Vendor HID",
                        if self.show_vendor_hid_page {
                            with_alpha(ACCENT_CYAN, 28)
                        } else {
                            BG_CARD
                        },
                        if self.show_vendor_hid_page {
                            ACCENT_CYAN
                        } else {
                            BORDER_SUBTLE
                        },
                        if self.show_vendor_hid_page {
                            ACCENT_CYAN
                        } else {
                            TEXT_PRIMARY
                        },
                        32.0,
                        Some(draw_cpu_icon),
                    )
                    .on_hover_text(
                        "Open Native Vendor HID Reader — sniff & map custom buttons from any mouse",
                    )
                    .clicked()
                    {
                        self.show_vendor_hid_page = !self.show_vendor_hid_page;
                    }

                    if rapid_fire {
                        render_status_pill(ui, ACCENT_AMBER, "RAPID FIRE");
                    }

                    // ── RIGHT: Quick Remap | Activity Log | Backup / Sync | Settings | [Bell Pin Shield] ──
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;

                        let qr_disp = GlobalShortcutsConfig::format_display(
                            &self.cached_config.shortcuts.quick_remap,
                        );
                        if render_header_btn(
                            ui,
                            "Quick Remap",
                            with_alpha(ACCENT_MAGENTA, 38),
                            with_alpha(ACCENT_MAGENTA, 165),
                            Color32::from_rgb(0xF5, 0xD0, 0xFE),
                            32.0,
                            Some(draw_crosshair_icon),
                        )
                        .on_hover_text(format!("Live Quick Remap ({qr_disp})"))
                        .clicked()
                        {
                            self.send(EngineEvent::GlobalShortcut(ShortcutId::QuickRemap));
                        }

                        if render_header_btn(
                            ui,
                            ">_ Activity Log",
                            if self.show_activity_log {
                                with_alpha(ACCENT_CYAN, 26)
                            } else {
                                BG_CARD
                            },
                            if self.show_activity_log {
                                ACCENT_CYAN
                            } else {
                                BORDER_SUBTLE
                            },
                            if self.show_activity_log {
                                ACCENT_CYAN
                            } else {
                                TEXT_PRIMARY
                            },
                            32.0,
                            None,
                        )
                        .clicked()
                        {
                            self.show_activity_log = !self.show_activity_log;
                        }

                        if render_header_btn(
                            ui,
                            "Backup / Sync",
                            BG_CARD,
                            BORDER_SUBTLE,
                            TEXT_PRIMARY,
                            32.0,
                            Some(draw_archive_icon),
                        )
                        .clicked()
                        {
                            self.backup_modal =
                                Some(BackupModal::open_from(self.shared.asset_root.as_deref()));
                        }

                        if render_header_btn(
                            ui,
                            "Settings",
                            BG_CARD,
                            BORDER_SUBTLE,
                            TEXT_PRIMARY,
                            32.0,
                            Some(draw_gear_icon),
                        )
                        .clicked()
                        {
                            self.settings_modal = Some(SettingsModal::open_from(
                                &self.cached_config,
                                self.shared.asset_root.as_deref(),
                            ));
                        }

                        // Grouped 3-icon utility toggle container [Bell | Pin | Amber Shield]
                        ui.allocate_ui(Vec2::new(90.0, 32.0), |ui| {
                            egui::Frame::NONE
                                .fill(Color32::from_rgb(0x14, 0x18, 0x26))
                                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                                .corner_radius(CornerRadius::same(8))
                                .inner_margin(egui::Margin::same(3))
                                .show(ui, |ui| {
                                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                        ui.spacing_mut().item_spacing.x = 2.0;

                                        // Bell: OSD Notification Mode
                                        let nmode = self.cached_config.settings.notification_mode;
                                        let bell_on = nmode != NotificationMode::Disabled;
                                        let bell_tip = match nmode {
                                            NotificationMode::Text => "OSD Notifications: Text (Click to cycle)",
                                            NotificationMode::Icon => "OSD Notifications: Icon (Click to cycle)",
                                            NotificationMode::Disabled => "OSD Notifications: Off (Click to cycle)",
                                        };
                                        if grouped_icon_btn(
                                            ui,
                                            bell_on,
                                            if bell_on { ACCENT_CYAN } else { TEXT_MUTED },
                                            bell_tip,
                                            draw_bell_icon,
                                        )
                                        .clicked()
                                        {
                                            let next = match nmode {
                                                NotificationMode::Text => NotificationMode::Icon,
                                                NotificationMode::Icon => NotificationMode::Disabled,
                                                NotificationMode::Disabled => NotificationMode::Text,
                                            };
                                            self.send(EngineEvent::UpdateAppSettings {
                                                notification_mode: next,
                                                mute_when_focused: self
                                                    .cached_config
                                                    .settings
                                                    .mute_when_focused,
                                                pause_gpu_when_unfocused: self
                                                    .cached_config
                                                    .settings
                                                    .pause_gpu_when_unfocused,
                                                snap_tap_enabled: self
                                                    .cached_config
                                                    .settings
                                                    .snap_tap_enabled,
                                                snap_tap_mode: self.cached_config.settings.snap_tap_mode,
                                                snap_tap_dwell_ms: self
                                                    .cached_config
                                                    .settings
                                                    .snap_tap_dwell_ms,
                                            });
                                            self.push_local_toast("OSD Mode", format!("{next:?}"));
                                        }

                                        // Pin: Always on Top
                                        if grouped_icon_btn(
                                            ui,
                                            self.always_on_top,
                                            if self.always_on_top {
                                                ACCENT_CYAN
                                            } else {
                                                TEXT_MUTED
                                            },
                                            if self.always_on_top {
                                                "Always on Top: ON"
                                            } else {
                                                "Always on Top: OFF"
                                            },
                                            draw_pin_icon,
                                        )
                                        .clicked()
                                        {
                                            self.always_on_top = !self.always_on_top;
                                            ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(
                                                if self.always_on_top {
                                                    egui::WindowLevel::AlwaysOnTop
                                                } else {
                                                    egui::WindowLevel::Normal
                                                },
                                            ));
                                        }

                                        // Shield: Focus Test Mode (warm amber fill+border like Screenshot 3)
                                        let mute_on = self.cached_config.settings.mute_when_focused;
                                        if grouped_icon_btn(
                                            ui,
                                            mute_on,
                                            if mute_on { STATUS_WARNING } else { TEXT_MUTED },
                                            if mute_on {
                                                "Focus Test Mode: Active (Clicks highlight diagram without executing macros)"
                                            } else {
                                                "Focus Test Mode: Off"
                                            },
                                            draw_shield_icon,
                                        )
                                        .clicked()
                                        {
                                            self.send(EngineEvent::UpdateAppSettings {
                                                notification_mode: self
                                                    .cached_config
                                                    .settings
                                                    .notification_mode,
                                                mute_when_focused: !mute_on,
                                                pause_gpu_when_unfocused: self
                                                    .cached_config
                                                    .settings
                                                    .pause_gpu_when_unfocused,
                                                snap_tap_enabled: self
                                                    .cached_config
                                                    .settings
                                                    .snap_tap_enabled,
                                                snap_tap_mode: self.cached_config.settings.snap_tap_mode,
                                                snap_tap_dwell_ms: self
                                                    .cached_config
                                                    .settings
                                                    .snap_tap_dwell_ms,
                                            });
                                        }
                                    });
                                });
                        });
                    });
                });
            });
    }

    fn render_profile_strip(&mut self, ctx: &egui::Context, current_profile: &str) {
        let is_locked = !self.cached_config.locked_profile.is_empty();
        let active_is_desktop = current_profile.eq_ignore_ascii_case("Desktop");

        egui::TopBottomPanel::top("profile_strip")
            .exact_height(62.0)
            .frame(
                egui::Frame::NONE
                    .fill(BG_PROFILE_BAR)
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .inner_margin(egui::Margin::symmetric(12, 8)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.set_height(46.0);
                    ui.spacing_mut().item_spacing.x = 6.0;

                    // Search box with painted search icon
                    let (sr, _) = ui.allocate_exact_size(Vec2::new(138.0, 30.0), Sense::hover());
                    let sp = ui.painter();
                    sp.rect_filled(sr, CornerRadius::same(7), BG_INPUT);
                    sp.rect_stroke(
                        sr,
                        CornerRadius::same(7),
                        Stroke::new(1.0_f32, BORDER_SUBTLE),
                        StrokeKind::Inside,
                    );
                    draw_search_icon(
                        sp,
                        Rect::from_center_size(Pos2::new(sr.left() + 13.0, sr.center().y), Vec2::splat(12.0)),
                        TEXT_MUTED,
                    );
                    ui.put(
                        Rect::from_min_max(
                            Pos2::new(sr.left() + 24.0, sr.top() + 3.0),
                            Pos2::new(sr.right() - 4.0, sr.bottom() - 3.0),
                        ),
                        egui::TextEdit::singleline(&mut self.profile_search)
                            .frame(false)
                            .hint_text("Filter profiles..."),
                    );

                    if icon_square_btn(ui, false, TEXT_PRIMARY, "Add New Profile", draw_plus_icon)
                        .clicked()
                    {
                        self.profile_modal = Some(ProfileModal::create());
                    }
                    if icon_square_btn(
                        ui,
                        false,
                        TEXT_PRIMARY,
                        "Configure Profile & Executable",
                        draw_gear_icon,
                    )
                    .clicked()
                    {
                        if let Some(meta) = self.cached_config.profile_metadata.get(current_profile)
                        {
                            self.profile_modal = Some(ProfileModal::edit(current_profile, meta));
                        }
                    }
                    if icon_square_btn(
                        ui,
                        is_locked,
                        if is_locked { ACCENT_AMBER } else { TEXT_PRIMARY },
                        if is_locked {
                            "Profile Locked (Click to enable Auto-Switch)"
                        } else {
                            "Lock Current Profile (Freeze Auto-Switch)"
                        },
                        if is_locked { draw_lock_icon } else { draw_unlock_icon },
                    )
                    .clicked()
                    {
                        let next = if is_locked {
                            String::new()
                        } else {
                            current_profile.to_string()
                        };
                        self.send(EngineEvent::SetLockedProfile(next));
                    }
                    ui.add_enabled_ui(!active_is_desktop, |ui| {
                        if icon_square_btn(
                            ui,
                            false,
                            if active_is_desktop { TEXT_MUTED } else { STATUS_DANGER },
                            "Delete Current Profile",
                            draw_trash_icon,
                        )
                        .clicked()
                        {
                            self.send(EngineEvent::DeleteProfile(current_profile.to_string()));
                        }
                    });

                    ui.add_space(6.0);

                    // Fixed Desktop card (rich emerald active glow matching Screenshot 3)
                    let desktop_name = self.cached_config.default_profile_name().to_string();
                    let desk_active = current_profile == desktop_name;
                    let (desk_rect, desk_resp) =
                        ui.allocate_exact_size(Vec2::new(164.0, 44.0), Sense::click());
                    let desk_col = Color32::from_rgb(0x10, 0xB9, 0x81);
                    let p = ui.painter();
                    if desk_active {
                        p.rect_stroke(
                            desk_rect.expand(2.0),
                            CornerRadius::same(10),
                            Stroke::new(3.5_f32, with_alpha(desk_col, 48)),
                            StrokeKind::Outside,
                        );
                    }
                    p.rect_filled(
                        desk_rect,
                        CornerRadius::same(8),
                        if desk_active {
                            Color32::from_rgb(0x10, 0x30, 0x28)
                        } else if desk_resp.hovered() {
                            Color32::from_rgb(0x12, 0x24, 0x22)
                        } else {
                            Color32::from_rgb(0x0F, 0x1B, 0x1B)
                        },
                    );
                    p.rect_stroke(
                        desk_rect,
                        CornerRadius::same(8),
                        Stroke::new(
                            if desk_active { 1.6_f32 } else { 1.0_f32 },
                            with_alpha(desk_col, if desk_active { 235 } else { 100 }),
                        ),
                        StrokeKind::Inside,
                    );
                    let mon_rect = Rect::from_center_size(
                        Pos2::new(desk_rect.left() + 24.0, desk_rect.center().y),
                        Vec2::splat(20.0),
                    );
                    draw_monitor_icon(p, mon_rect, if desk_active { STATUS_MINT } else { desk_col });
                    p.text(
                        Pos2::new(desk_rect.left() + 44.0, desk_rect.top() + 9.0),
                        Align2::LEFT_TOP,
                        "Desktop",
                        FontId::proportional(11.5),
                        if desk_active { Color32::WHITE } else { TEXT_PRIMARY },
                    );
                    p.text(
                        Pos2::new(desk_rect.left() + 44.0, desk_rect.top() + 25.0),
                        Align2::LEFT_TOP,
                        "Default (Explorer)",
                        FontId::monospace(8.5),
                        if desk_active { STATUS_MINT } else { with_alpha(desk_col, 175) },
                    );
                    if desk_resp.clicked() {
                        self.send(EngineEvent::SelectProfile(desktop_name.clone()));
                    }
                    if desk_resp.secondary_clicked() {
                        let pos = ctx
                            .pointer_latest_pos()
                            .unwrap_or(desk_rect.left_bottom());
                        self.profile_ctx_menu = Some((desktop_name.clone(), pos, true));
                    }

                    // Vertical separator
                    let (sep_rect, _) = ui.allocate_exact_size(Vec2::new(10.0, 34.0), Sense::hover());
                    ui.painter().line_segment(
                        [
                            Pos2::new(sep_rect.center().x, sep_rect.top()),
                            Pos2::new(sep_rect.center().x, sep_rect.bottom()),
                        ],
                        Stroke::new(1.0_f32, BORDER_BRIGHT),
                    );

                    // Left scroll arrow (exact 24x44 matching tiles)
                    let (left_arr_r, left_arr_resp) =
                        ui.allocate_exact_size(Vec2::new(24.0, 44.0), Sense::click());
                    {
                        let p = ui.painter();
                        p.rect_filled(
                            left_arr_r,
                            CornerRadius::same(7),
                            if left_arr_resp.hovered() { BG_CARD_HOVER } else { BG_CARD },
                        );
                        p.rect_stroke(
                            left_arr_r,
                            CornerRadius::same(7),
                            Stroke::new(
                                1.0_f32,
                                if left_arr_resp.hovered() { BORDER_BRIGHT } else { BORDER_SUBTLE },
                            ),
                            StrokeKind::Inside,
                        );
                        p.text(
                            left_arr_r.center(),
                            Align2::CENTER_CENTER,
                            "‹",
                            FontId::monospace(16.0),
                            if left_arr_resp.hovered() { Color32::WHITE } else { TEXT_SECONDARY },
                        );
                    }
                    if left_arr_resp.clicked() {
                        self.profile_scroll_x = (self.profile_scroll_x - 220.0).max(0.0);
                    }

                    let carousel_w = (ui.available_width() - 30.0).max(120.0);
                    let filter_lc = self.profile_search.trim().to_ascii_lowercase();
                    let profiles: Vec<String> = self
                        .cached_config
                        .profiles
                        .iter()
                        .filter(|p| !p.eq_ignore_ascii_case("Desktop"))
                        .filter(|p| {
                            if filter_lc.is_empty() {
                                return true;
                            }
                            if p.to_ascii_lowercase().contains(&filter_lc) {
                                return true;
                            }
                            self.cached_config
                                .profile_metadata
                                .get(*p)
                                .map(|m| m.target_exe.to_ascii_lowercase().contains(&filter_lc))
                                .unwrap_or(false)
                        })
                        .cloned()
                        .collect();

                    let strip_gap = 8.0_f32;
                    let tile_w = 164.0_f32;
                    let tile_h = 44.0_f32;
                    let stride = tile_w + strip_gap;
                    let max_scroll = ((profiles.len() as f32 * stride - strip_gap) - carousel_w).max(0.0);

                    // Auto-scroll carousel whenever the active profile changes
                    if current_profile != self.last_active_profile {
                        self.last_active_profile = current_profile.to_string();
                        if let Some(idx) = profiles.iter().position(|p| p == current_profile) {
                            let tile_left = idx as f32 * stride;
                            let tile_right = tile_left + tile_w;
                            let view_left = self.profile_scroll_x;
                            let view_right = self.profile_scroll_x + carousel_w;
                            if tile_left < view_left {
                                self.profile_scroll_x = tile_left;
                            } else if tile_right > view_right {
                                self.profile_scroll_x = tile_right - carousel_w;
                            }
                        }
                    }

                    // Exact rect sharing the exact top/bottom Y with Desktop & arrow buttons
                    let (strip_rect, _) =
                        ui.allocate_exact_size(Vec2::new(carousel_w, tile_h), Sense::hover());
                    if ui.rect_contains_pointer(strip_rect) {
                        let delta = ctx.input(|i| i.smooth_scroll_delta);
                        let move_x = if delta.y.abs() >= delta.x.abs() {
                            delta.y
                        } else {
                            delta.x
                        };
                        if move_x.abs() > 0.1 {
                            self.profile_scroll_x -= move_x * 1.6;
                        }
                    }
                    self.profile_scroll_x = self.profile_scroll_x.clamp(0.0, max_scroll);

                    // Direct clipped positioning — mathematically identical top/bottom to arrows!
                    let clipped_painter = ui.painter_at(strip_rect);
                    for (idx, prof) in profiles.into_iter().enumerate() {
                        let x = strip_rect.left() + idx as f32 * stride - self.profile_scroll_x;
                        let rect = Rect::from_min_size(
                            Pos2::new(x, strip_rect.top()),
                            Vec2::new(tile_w, tile_h),
                        );
                        if rect.right() <= strip_rect.left() || rect.left() >= strip_rect.right() {
                            continue;
                        }
                        let hit_rect = rect.intersect(strip_rect);
                        let resp = ui.interact(
                            hit_rect,
                            ui.id().with(("prof_tile", &prof)),
                            Sense::click(),
                        );

                        let active = prof == current_profile;
                        let meta = self.cached_config.profile_metadata.get(&prof);
                        let tex = self.icon_cache.get_profile_icon(
                            ctx,
                            self.shared.asset_root.as_deref(),
                            &prof,
                            meta,
                        );
                        let subtitle = meta
                            .and_then(|m| {
                                let t = m.target_exe.split(',').next()?.trim();
                                if t.is_empty() { None } else { Some(t) }
                            })
                            .unwrap_or("Custom Profile");

                        if active {
                            clipped_painter.rect_stroke(
                                rect.shrink(1.0),
                                CornerRadius::same(9),
                                Stroke::new(2.5_f32, with_alpha(ACCENT_CYAN, 70)),
                                StrokeKind::Inside,
                            );
                        }
                        clipped_painter.rect_filled(
                            rect,
                            CornerRadius::same(8),
                            if active {
                                with_alpha(ACCENT_CYAN, 28)
                            } else if resp.hovered() {
                                BG_CARD_HOVER
                            } else {
                                BG_CARD
                            },
                        );
                        clipped_painter.rect_stroke(
                            rect,
                            CornerRadius::same(8),
                            Stroke::new(
                                if active { 1.6_f32 } else { 1.0_f32 },
                                if active {
                                    ACCENT_CYAN
                                } else if resp.hovered() {
                                    BORDER_BRIGHT
                                } else {
                                    BORDER_SUBTLE
                                },
                            ),
                            StrokeKind::Inside,
                        );

                        let icon_rect = Rect::from_center_size(
                            Pos2::new(rect.left() + 22.0, rect.center().y),
                            Vec2::splat(26.0),
                        );
                        if let Some(ref handle) = tex {
                            clipped_painter.image(
                                handle.id(),
                                icon_rect,
                                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                                Color32::WHITE,
                            );
                        } else {
                            clipped_painter.rect_filled(
                                icon_rect,
                                CornerRadius::same(6),
                                Color32::from_rgb(0x0F, 0x13, 0x20),
                            );
                            let mono: String = prof
                                .chars()
                                .take(2)
                                .collect::<String>()
                                .to_ascii_uppercase();
                            clipped_painter.text(
                                icon_rect.center(),
                                Align2::CENTER_CENTER,
                                mono,
                                FontId::monospace(10.0),
                                if active { ACCENT_CYAN } else { TEXT_SECONDARY },
                            );
                        }

                        clipped_painter.text(
                            Pos2::new(rect.left() + 42.0, rect.top() + 9.0),
                            Align2::LEFT_TOP,
                            truncate_chars(&prof, 14),
                            FontId::proportional(11.0),
                            if active { Color32::WHITE } else { TEXT_PRIMARY },
                        );
                        clipped_painter.text(
                            Pos2::new(rect.left() + 42.0, rect.top() + 25.0),
                            Align2::LEFT_TOP,
                            truncate_chars(subtitle, 16),
                            FontId::monospace(8.5),
                            if active { ACCENT_CYAN } else { TEXT_MUTED },
                        );

                        if resp.clicked() {
                            self.send(EngineEvent::SelectProfile(prof.clone()));
                        }
                        if resp.secondary_clicked() {
                            let pos = ctx.pointer_latest_pos().unwrap_or(rect.left_bottom());
                            self.profile_ctx_menu = Some((prof.clone(), pos, true));
                        }
                    }

                    // Right scroll arrow (exact 24x44 matching tiles)
                    let (right_arr_r, right_arr_resp) =
                        ui.allocate_exact_size(Vec2::new(24.0, 44.0), Sense::click());
                    {
                        let p = ui.painter();
                        p.rect_filled(
                            right_arr_r,
                            CornerRadius::same(7),
                            if right_arr_resp.hovered() { BG_CARD_HOVER } else { BG_CARD },
                        );
                        p.rect_stroke(
                            right_arr_r,
                            CornerRadius::same(7),
                            Stroke::new(
                                1.0_f32,
                                if right_arr_resp.hovered() { BORDER_BRIGHT } else { BORDER_SUBTLE },
                            ),
                            StrokeKind::Inside,
                        );
                        p.text(
                            right_arr_r.center(),
                            Align2::CENTER_CENTER,
                            "›",
                            FontId::monospace(16.0),
                            if right_arr_resp.hovered() { Color32::WHITE } else { TEXT_SECONDARY },
                        );
                    }
                    if right_arr_resp.clicked() {
                        self.profile_scroll_x += 220.0;
                    }
                });
            });
    }

    fn render_catalog_sidebar(&mut self, ctx: &egui::Context, current_profile: &str) {
        // Fixed exact width prevents egui from reserving a wider unpainted black gap!
        egui::SidePanel::left("left_sidebar")
            .resizable(false)
            .exact_width(272.0)
            .frame(
                egui::Frame::NONE
                    .fill(BG_PANEL)
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .inner_margin(egui::Margin::symmetric(12, 10)),
            )
            .show(ctx, |ui| {
                ui.label(
                    RichText::new("COMMAND CATALOG")
                        .monospace()
                        .size(10.5)
                        .strong()
                        .color(TEXT_SECONDARY),
                );
                ui.add_space(6.0);

                // Search input with painted search icon
                let sw = ui.available_width();
                let (sr, _) = ui.allocate_exact_size(Vec2::new(sw, 30.0), Sense::hover());
                let sp = ui.painter();
                sp.rect_filled(sr, CornerRadius::same(7), BG_INPUT);
                sp.rect_stroke(
                    sr,
                    CornerRadius::same(7),
                    Stroke::new(1.0_f32, BORDER_SUBTLE),
                    StrokeKind::Inside,
                );
                draw_search_icon(
                    sp,
                    Rect::from_center_size(Pos2::new(sr.left() + 13.0, sr.center().y), Vec2::splat(12.0)),
                    TEXT_MUTED,
                );
                let clear_pad = if self.sidebar_search.is_empty() { 6.0 } else { 24.0 };
                ui.put(
                    Rect::from_min_max(
                        Pos2::new(sr.left() + 24.0, sr.top() + 3.0),
                        Pos2::new(sr.right() - clear_pad, sr.bottom() - 3.0),
                    ),
                    egui::TextEdit::singleline(&mut self.sidebar_search)
                        .frame(false)
                        .hint_text("Search commands, keys, presets..."),
                );
                if !self.sidebar_search.is_empty()
                    && ui
                        .put(
                            Rect::from_center_size(Pos2::new(sr.right() - 12.0, sr.center().y), Vec2::splat(18.0)),
                            egui::Button::new(RichText::new("×").size(12.0).color(TEXT_MUTED))
                                .fill(Color32::TRANSPARENT)
                                .stroke(Stroke::NONE),
                        )
                        .clicked()
                {
                    self.sidebar_search.clear();
                }

                ui.add_space(4.0);
                ui.label(
                    RichText::new("Drag & drop any command onto a mouse button or callout card")
                        .size(9.5)
                        .color(TEXT_MUTED),
                );
                ui.add_space(8.0);

                let q = self.sidebar_search.trim().to_ascii_lowercase();
                let mut assign_queue: Option<(String, ActionDef)> = None;
                let mut delete_preset_id: Option<String> = None;

                egui::ScrollArea::vertical()
                    .id_salt("catalog_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let inner_w = ui.available_width().max(180.0);

                        // 1. Custom Presets (non-Text)
                        let custom_presets: Vec<_> = self
                            .cached_config
                            .action_presets
                            .iter()
                            .filter(|p| p.action_type != ActionType::Text)
                            .filter(|p| {
                                q.is_empty()
                                    || p.name.to_ascii_lowercase().contains(&q)
                                    || p.cmd.to_ascii_lowercase().contains(&q)
                            })
                            .cloned()
                            .collect();

                        let open_presets = *self
                            .sidebar_open_sections
                            .get("Custom Presets")
                            .unwrap_or(&true)
                            || !q.is_empty();
                        if render_section_header(
                            ui,
                            inner_w,
                            "Custom Presets",
                            custom_presets.len(),
                            ACCENT_CYAN,
                            open_presets,
                            draw_star_icon,
                        )
                        .clicked()
                        {
                            self.sidebar_open_sections
                                .insert("Custom Presets".to_string(), !open_presets);
                        }
                        if open_presets {
                            for preset in &custom_presets {
                                let is_macro = preset.action_type == ActionType::Macro
                                    || preset.play_type == PlayType::Sequence;
                                let badge = if is_macro { Some("MACRO") } else { None };
                                let (row_resp, del_clicked) = render_flat_catalog_row(
                                    ui,
                                    inner_w,
                                    &preset.name,
                                    badge,
                                    ACCENT_CYAN,
                                    true,
                                    if is_macro {
                                        draw_layers_icon
                                    } else {
                                        draw_keyboard_icon
                                    },
                                );
                                if del_clicked {
                                    delete_preset_id = Some(preset.id.clone());
                                } else {
                                    if row_resp.drag_started() {
                                        self.dragging_command =
                                            Some((preset.name.clone(), preset.to_action_def()));
                                    }
                                    if row_resp.clicked() {
                                        assign_queue =
                                            Some((preset.name.clone(), preset.to_action_def()));
                                    }
                                }
                            }
                            ui.add_space(6.0);
                        } else {
                            ui.add_space(4.0);
                        }

                        // 2. Text Blocks
                        let text_blocks: Vec<_> = self
                            .cached_config
                            .action_presets
                            .iter()
                            .filter(|p| p.action_type == ActionType::Text)
                            .filter(|p| {
                                q.is_empty()
                                    || p.name.to_ascii_lowercase().contains(&q)
                                    || p.cmd.to_ascii_lowercase().contains(&q)
                            })
                            .cloned()
                            .collect();

                        let open_text = *self
                            .sidebar_open_sections
                            .get("Text Blocks")
                            .unwrap_or(&true)
                            || !q.is_empty();
                        if render_section_header(
                            ui,
                            inner_w,
                            "Text Blocks",
                            text_blocks.len(),
                            STATUS_MINT,
                            open_text,
                            draw_doc_icon,
                        )
                        .clicked()
                        {
                            self.sidebar_open_sections
                                .insert("Text Blocks".to_string(), !open_text);
                        }
                        if open_text {
                            if text_blocks.is_empty() {
                                ui.add_space(4.0);
                                let (er, _) =
                                    ui.allocate_exact_size(Vec2::new(inner_w, 54.0), Sense::hover());
                                let ep = ui.painter();
                                ep.rect_filled(er, CornerRadius::same(7), Color32::from_rgb(0x0E, 0x11, 0x1B));
                                draw_dashed_box(ep, er, Stroke::new(1.0_f32, BORDER_BRIGHT), 4.0, 3.0);
                                ep.text(
                                    er.center(),
                                    Align2::CENTER_CENTER,
                                    "No text blocks yet. Turn on\n\"Save to Text Blocks\" in\nButton Studio.",
                                    FontId::proportional(9.5),
                                    TEXT_MUTED,
                                );
                                ui.add_space(6.0);
                            } else {
                                for preset in &text_blocks {
                                    let (row_resp, del_clicked) = render_flat_catalog_row(
                                        ui,
                                        inner_w,
                                        &preset.name,
                                        Some("TEXT"),
                                        STATUS_MINT,
                                        true,
                                        draw_doc_icon,
                                    );
                                    if del_clicked {
                                        delete_preset_id = Some(preset.id.clone());
                                    } else {
                                        if row_resp.drag_started() {
                                            self.dragging_command =
                                                Some((preset.name.clone(), preset.to_action_def()));
                                        }
                                        if row_resp.clicked() {
                                            assign_queue =
                                                Some((preset.name.clone(), preset.to_action_def()));
                                        }
                                    }
                                }
                                ui.add_space(6.0);
                            }
                        } else {
                            ui.add_space(4.0);
                        }

                        // 3. Built-in Catalog Categories
                        for cat in CATALOG_CATEGORIES {
                            let visible_items: Vec<_> = cat
                                .items
                                .iter()
                                .filter(|it| {
                                    q.is_empty()
                                        || it.name.to_ascii_lowercase().contains(&q)
                                        || it.label.to_ascii_lowercase().contains(&q)
                                        || it.badge.to_ascii_lowercase().contains(&q)
                                })
                                .collect();
                            if visible_items.is_empty() {
                                continue;
                            }
                            let is_open = *self
                                .sidebar_open_sections
                                .get(cat.name)
                                .unwrap_or(&(cat.name == "Mouse Clicks & Actions"))
                                || !q.is_empty();
                            if render_section_header(
                                ui,
                                inner_w,
                                cat.name,
                                visible_items.len(),
                                ACCENT_CYAN,
                                is_open,
                                |p, r, c| draw_mouse_mini_icon(p, r, None, c),
                            )
                            .clicked()
                            {
                                self.sidebar_open_sections
                                    .insert(cat.name.to_string(), !is_open);
                            }
                            if is_open {
                                for item in visible_items {
                                    let (row_resp, _) = render_flat_catalog_row(
                                        ui,
                                        inner_w,
                                        item.name,
                                        Some(item.badge),
                                        TEXT_SECONDARY,
                                        false,
                                        |p, r, c| draw_mouse_mini_icon(p, r, None, c),
                                    );
                                    if row_resp.drag_started() {
                                        self.dragging_command =
                                            Some((item.name.to_string(), item.to_action_def()));
                                    }
                                    if row_resp.clicked() {
                                        assign_queue =
                                            Some((item.name.to_string(), item.to_action_def()));
                                    }
                                }
                                ui.add_space(6.0);
                            } else {
                                ui.add_space(4.0);
                            }
                        }
                    });

                if let Some((lbl, act)) = assign_queue {
                    let target = self.selected_button.clone();
                    self.assign_command(current_profile, &target, &lbl, act);
                }
                if let Some(id) = delete_preset_id {
                    self.send(EngineEvent::DeleteActionPreset(id));
                }
            });
    }
}

impl eframe::App for StudioApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Handle external tray / global shortcut commands
        if self.shared.pending_exit.swap(false, Ordering::AcqRel) {
            self.force_quit = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        if self.shared.pending_show.swap(false, Ordering::AcqRel) {
            self.window_visible = true;
            self.shared.studio_visible.store(true, Ordering::Release);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
        if self.shared.pending_toggle_visible.swap(false, Ordering::AcqRel) {
            self.window_visible = !self.window_visible;
            self.shared
                .studio_visible
                .store(self.window_visible, Ordering::Release);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(self.window_visible));
            if self.window_visible {
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            }
        }

        // Hide to tray on X button unless quitting from tray
        if ctx.input(|i| i.viewport().close_requested()) && !self.force_quit {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.window_visible = false;
            self.shared.studio_visible.store(false, Ordering::Release);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            self.last_focused = false;
            self.send(EngineEvent::SetStudioFocused(false));
            self.last_recording_sent = false;
            crate::hooks::set_studio_recording_immediate(false);
            crate::hooks::sync_studio_raw_input(false);
            self.send(EngineEvent::SetStudioRecording(false));
            return;
        }

        // Pause all UI layout/rendering and stop repaint scheduling while minimized or hidden
        let is_minimized = ctx.input(|i| i.viewport().minimized == Some(true));
        let is_visible_now = self.window_visible && !is_minimized;
        self.shared
            .studio_visible
            .store(is_visible_now, Ordering::Release);
        if !is_visible_now {
            if self.last_focused {
                self.last_focused = false;
                self.send(EngineEvent::SetStudioFocused(false));
            }
            if self.last_recording_sent {
                self.last_recording_sent = false;
                crate::hooks::set_studio_recording_immediate(false);
                crate::hooks::sync_studio_raw_input(false);
                self.send(EngineEvent::SetStudioRecording(false));
            }
            return;
        }

        // Track focus transitions
        let focused = ctx.input(|i| i.focused) && self.window_visible;
        if focused != self.last_focused {
            self.last_focused = focused;
            self.send(EngineEvent::SetStudioFocused(focused));
        }

        // Fallback capture of onboard F13-F24 directly from the focused egui/winit window
        // (some Windows/driver configurations deliver F13-F24 to the focused window directly
        // without triggering WH_KEYBOARD_LL while Studio has focus).
        if focused && self.action_editor.is_none() {
            let fkey_events: Vec<(String, bool)> = ctx.input(|i| {
                let mut out = Vec::new();
                for ev in &i.events {
                    if let egui::Event::Key {
                        key,
                        pressed,
                        repeat: false,
                        ..
                    } = ev
                    {
                        let name = match key {
                            egui::Key::F13 => Some("F13"),
                            egui::Key::F14 => Some("F14"),
                            egui::Key::F15 => Some("F15"),
                            egui::Key::F16 => Some("F16"),
                            egui::Key::F17 => Some("F17"),
                            egui::Key::F18 => Some("F18"),
                            egui::Key::F19 => Some("F19"),
                            egui::Key::F20 => Some("F20"),
                            egui::Key::F21 => Some("F21"),
                            egui::Key::F22 => Some("F22"),
                            egui::Key::F23 => Some("F23"),
                            egui::Key::F24 => Some("F24"),
                            _ => None,
                        };
                        if let Some(hw) = name {
                            out.push((hw.to_string(), *pressed));
                        }
                    }
                }
                out
            });
            for (hw_key, is_down) in fkey_events {
                self.send(EngineEvent::HardwareKey { hw_key, is_down });
            }
        }

        let (current_profile, physical_layer, is_suspended, rapid_fire, interc_avail) =
            self.sync_from_engine();
        if physical_layer != self.last_physical_layer {
            self.last_physical_layer = physical_layer;
            if self.action_editor.is_none() {
                self.viewed_layer = physical_layer;
            }
        }
        let (pressed_buttons, button_flash_at, last_wheel_flash, activity_log, engine_toast) = {
            let s = self.shared.ui_state.read();
            (
                s.pressed_buttons.clone(),
                s.button_flash_at.clone(),
                s.last_wheel_flash.clone(),
                s.activity_log.clone(),
                s.last_toast.clone(),
            )
        };

        // Attach Studio WndProc subclass once focused so Raw Input (RIDEV_NOHOTKEYS) can
        // capture & suppress Windows keys (`Win`, `Win+*`, `Alt+F4`, etc.) while recording.
        if focused {
            crate::hooks::attach_studio_window_for_recording(ctx);
        }

        let mut now_recording = self
            .action_editor
            .as_ref()
            .map(|e| e.is_recording())
            .unwrap_or(false);
        if now_recording != self.last_recording_sent {
            self.last_recording_sent = now_recording;
            crate::hooks::set_studio_recording_immediate(now_recording);
            crate::hooks::sync_studio_raw_input(now_recording);
            self.send(EngineEvent::SetStudioRecording(now_recording));
        } else if now_recording {
            crate::hooks::sync_studio_raw_input(true);
        }

        let pause_unfocused = self.cached_config.settings.pause_gpu_when_unfocused;
        let should_repaint = is_visible_now && (focused || !pause_unfocused || now_recording);
        self.shared
            .studio_visible
            .store(should_repaint, Ordering::Release);

        // ── FULL-WINDOW BUTTON STUDIO TAKEOVER (matches Screenshot 4) ──
        if let Some(mut editor) = self.action_editor.take() {
            match editor.render_full_window(ctx) {
                EditorOutcome::Open => {
                    self.action_editor = Some(editor);
                }
                EditorOutcome::Cancelled => {}
                EditorOutcome::Save {
                    profile,
                    btn_id,
                    layer,
                    action,
                    save_preset,
                    updated_game_delay_ms,
                } => {
                    let lbl = action.label.clone();
                    self.send(EngineEvent::SaveButtonLayer {
                        profile,
                        btn_id: btn_id.clone(),
                        layer,
                        action,
                    });
                    if let Some(preset) = save_preset {
                        self.send(EngineEvent::SaveActionPreset(preset));
                    }
                    if let Some(ms) = updated_game_delay_ms {
                        self.send(EngineEvent::UpdateGameKeyDelay(ms));
                    }
                    let disp = self.cached_config.card_badge_label(&btn_id);
                    self.push_local_toast("Saved & Applied", format!("{disp} -> {lbl}"));
                }
            }
            // Immediately sync recording transitions triggered on THIS frame (zero-frame lag).
            now_recording = self
                .action_editor
                .as_ref()
                .map(|e| e.is_recording())
                .unwrap_or(false);
            if now_recording != self.last_recording_sent {
                self.last_recording_sent = now_recording;
                crate::hooks::set_studio_recording_immediate(now_recording);
                crate::hooks::sync_studio_raw_input(now_recording);
                self.send(EngineEvent::SetStudioRecording(now_recording));
            }
            if should_repaint || now_recording {
                ctx.request_repaint_after(Duration::from_millis(if now_recording { 16 } else { 50 }));
            }
            return;
        }

        // Keep mouse texture synced
        let mouse_img = self.cached_config.general.mouse_image.clone();
        self.texture_cache
            .ensure_loaded(ctx, self.shared.asset_root.as_deref(), &mouse_img);

        let accent = layer_accent(self.viewed_layer);
        let (has_shift1, has_shift2) = self.profile_shift_flags(&current_profile);

        // 1. Top Header Bar
        self.render_header_bar(ctx, is_suspended, rapid_fire);

        // 2. Master Suspended Banner
        if is_suspended {
            let ks_disp = GlobalShortcutsConfig::format_display(
                &self.cached_config.shortcuts.master_killswitch,
            );
            egui::TopBottomPanel::top("suspended_banner")
                .exact_height(32.0)
                .frame(
                    egui::Frame::NONE
                        .fill(with_alpha(STATUS_DANGER, 38))
                        .stroke(Stroke::new(1.0_f32, with_alpha(STATUS_DANGER, 130)))
                        .inner_margin(egui::Margin::symmetric(16, 4)),
                )
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!(
                                "APP FUNCTIONS STOPPED — All mouse intercepts and macros are paused. Press {ks_disp} or click the status pill to resume."
                            ))
                            .small()
                            .strong()
                            .color(STATUS_DANGER),
                        );
                    });
                });
        }

        // 3. Dedicated Native Vendor HID Page or Onboard Memory Page
        let hidpp_snap = self.shared.ui_state.read().hidpp_status.clone();
        let show_onboard_page =
            hidpp_snap.connected && hidpp_snap.has_onboard_profiles && !hidpp_snap.host_mode;
        if self.show_vendor_hid_page {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE.fill(BG_ROOT))
                .show(ctx, |ui| {
                    if vendor_hid_page::render_vendor_hid_page(
                        ui,
                        ctx,
                        &mut self.vendor_hid_state,
                        &self.cached_config,
                        self.shared.asset_root.as_deref(),
                        &self.shared.tx,
                    ) {
                        self.show_vendor_hid_page = false;
                    }
                });
        } else if show_onboard_page {
            let pressed = self.shared.ui_state.read().pressed_buttons.clone();
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE.fill(BG_ROOT))
                .show(ctx, |ui| {
                    onboard_page::render_onboard_page(
                        ui,
                        &mut self.onboard_state,
                        &hidpp_snap,
                        &pressed,
                        &self.shared.hidpp_cmd_tx,
                        &self.shared.hidpp_host_mode,
                    );
                });
        } else {

        // 3. Profile Strip Bar
        self.render_profile_strip(ctx, &current_profile);

        // 4. Left Catalog Sidebar
        self.render_catalog_sidebar(ctx, &current_profile);

        // 5. Central Mouse Stage
        let mut stage_rect_for_overlays = Rect::NOTHING;
        let mut dropped_info: Option<(String, String, ActionDef)> = None;

        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(BG_ROOT))
            .show(ctx, |ui| {
                // Stage Top Toolbar
                egui::Frame::NONE
                    .fill(Color32::from_rgb(0x0D, 0x10, 0x1A))
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .inner_margin(egui::Margin::symmetric(16, 8))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let disp = self.cached_config.button_display_name(&self.selected_button);
                            let mapping = self
                                .cached_config
                                .get_button_mapping(&current_profile, &self.selected_button);
                            let act = mapping.for_layer(self.viewed_layer);
                            ui.label(
                                RichText::new("TARGET:")
                                    .monospace()
                                    .size(10.0)
                                    .color(TEXT_MUTED),
                            );
                            ui.label(RichText::new(disp).strong().size(12.0).color(TEXT_PRIMARY));
                            egui::Frame::NONE
                                .fill(with_alpha(accent, 26))
                                .stroke(Stroke::new(1.0_f32, with_alpha(accent, 120)))
                                .corner_radius(CornerRadius::same(6))
                                .inner_margin(egui::Margin::symmetric(8, 2))
                                .show(ui, |ui| {
                                    ui.label(
                                        RichText::new(&act.label)
                                            .monospace()
                                            .size(10.0)
                                            .color(accent),
                                    );
                                });

                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                let reset_btn = egui::Button::new(
                                    RichText::new("Reset Default")
                                        .size(11.0)
                                        .color(TEXT_PRIMARY),
                                )
                                .fill(BG_CARD)
                                .stroke(Stroke::new(1.0_f32, BORDER_BRIGHT))
                                .corner_radius(CornerRadius::same(7))
                                .min_size(Vec2::new(112.0, 28.0));
                                if ui.add(reset_btn).clicked() {
                                    self.send(EngineEvent::ResetButtonMapping {
                                        profile: current_profile.clone(),
                                        btn_id: self.selected_button.clone(),
                                    });
                                    self.push_local_toast(
                                        "Reset Default",
                                        format!("{} restored", self.selected_button),
                                    );
                                }

                                let edit_btn = egui::Button::new(
                                    RichText::new("Record / Customize")
                                        .size(11.0)
                                        .color(Color32::WHITE)
                                        .strong(),
                                )
                                .fill(ACCENT_BLUE)
                                .stroke(Stroke::new(1.0_f32, with_alpha(ACCENT_CYAN, 150)))
                                .corner_radius(CornerRadius::same(7))
                                .min_size(Vec2::new(146.0, 28.0));
                                if ui.add(edit_btn).clicked() {
                                    let btn_id = self.selected_button.clone();
                                    self.open_editor_for(&current_profile, &btn_id);
                                }
                            });
                        });
                    });

                // Collapsible Pin Calibration Banner
                if self.is_calibrating {
                    egui::Frame::NONE
                        .fill(with_alpha(ACCENT_AMBER, 24))
                        .stroke(Stroke::new(1.0_f32, with_alpha(ACCENT_AMBER, 150)))
                        .inner_margin(egui::Margin::symmetric(16, 7))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new("POINTER CALIBRATION MODE")
                                        .monospace()
                                        .size(10.0)
                                        .strong()
                                        .color(ACCENT_AMBER),
                                );
                                ui.label(
                                    RichText::new(
                                        "— Drag pins or use Arrow keys (Shift = 5px) to nudge selected pin",
                                    )
                                    .small()
                                    .color(TEXT_PRIMARY),
                                );
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    let save_btn = egui::Button::new(
                                        RichText::new("Save Calibration")
                                            .small()
                                            .strong()
                                            .color(Color32::WHITE),
                                    )
                                    .fill(STATUS_ACTIVE)
                                    .stroke(Stroke::NONE);
                                    if ui.add(save_btn).clicked() {
                                        self.send(EngineEvent::SaveDiagramPoints(
                                            self.calib_draft.clone(),
                                        ));
                                        self.is_calibrating = false;
                                        self.calib_draft.clear();
                                        self.push_local_toast(
                                            "Calibration Saved",
                                            "Pin positions updated",
                                        );
                                    }
                                    if ui.button("Cancel").clicked() {
                                        self.is_calibrating = false;
                                        self.calib_draft.clear();
                                    }
                                    if ui.button("Reset Defaults").clicked() {
                                        self.calib_draft = self
                                            .cached_config
                                            .button_layouts
                                            .iter()
                                            .map(|b| (b.id.clone(), (b.x, b.y)))
                                            .collect();
                                    }
                                });
                            });
                        });
                }

                // Interactive Mouse Diagram
                let is_dragging = self.dragging_command.is_some();
                let hidpp_host_mode = self.shared.ui_state.read().hidpp_status.host_mode;
                let diag_out = render_mouse_diagram(
                    ui,
                    &self.cached_config,
                    &current_profile,
                    self.viewed_layer,
                    &self.selected_button,
                    &mut self.hovered_button,
                    &pressed_buttons,
                    &button_flash_at,
                    last_wheel_flash.as_ref(),
                    self.is_calibrating,
                    &mut self.calib_draft,
                    &self.texture_cache,
                    is_dragging,
                    hidpp_host_mode,
                );
                stage_rect_for_overlays = diag_out.stage_rect;

                if let Some(btn) = diag_out.clicked_button {
                    self.selected_button = btn;
                }
                if let Some(btn) = diag_out.double_clicked_button {
                    self.selected_button = btn.clone();
                    self.open_editor_for(&current_profile, &btn);
                }
                if let Some(btn) = diag_out.open_hw_config {
                    self.selected_button = btn.clone();
                    self.hw_modal = ButtonConfigModal::open_for(&self.cached_config, &btn);
                }
                if let Some(drop_btn) = diag_out.dropped_on_button {
                    if let Some((lbl, act)) = self.dragging_command.take() {
                        dropped_info = Some((drop_btn, lbl, act));
                    }
                }
            });

        // Complete drag release cleanly
        if let Some((drop_btn, lbl, act)) = dropped_info {
            self.selected_button = drop_btn.clone();
            self.assign_command(&current_profile, &drop_btn, &lbl, act);
        } else if self.dragging_command.is_some() && ctx.input(|i| i.pointer.any_released()) {
            self.dragging_command = None;
        }

        // Floating drag preview pill near cursor
        if let Some((ref lbl, _)) = self.dragging_command {
            if let Some(pos) = ctx.pointer_hover_pos() {
                let painter = ctx.layer_painter(egui::LayerId::new(
                    egui::Order::Tooltip,
                    egui::Id::new("drag_preview"),
                ));
                let g = painter.layout_no_wrap(
                    format!("+ {lbl}"),
                    FontId::monospace(10.5),
                    Color32::WHITE,
                );
                let pill_rect = Rect::from_min_size(
                    Pos2::new(pos.x + 14.0, pos.y + 10.0),
                    Vec2::new(g.size().x + 18.0, 26.0),
                );
                painter.rect_filled(
                    pill_rect,
                    CornerRadius::same(7),
                    Color32::from_rgba_unmultiplied(0x10, 0x16, 0x28, 240),
                );
                painter.rect_stroke(
                    pill_rect,
                    CornerRadius::same(7),
                    Stroke::new(1.4_f32, ACCENT_CYAN),
                    StrokeKind::Inside,
                );
                painter.galley(
                    Pos2::new(pill_rect.left() + 9.0, pill_rect.center().y - g.size().y * 0.5),
                    g,
                    Color32::WHITE,
                );
            }
        }

        // Bottom-docked rounded capsule layer switcher (exact match to Screenshot 3)
        if stage_rect_for_overlays.width() > 200.0 {
            let show_s2 = has_shift2 || self.viewed_layer == Layer::GShift2;
            let show_s1 = has_shift1 || !has_shift2 || self.viewed_layer == Layer::GShift;
            let center_bottom = Pos2::new(
                stage_rect_for_overlays.center().x,
                stage_rect_for_overlays.bottom() - 12.0,
            );
            egui::Area::new(egui::Id::new("bottom_layer_bar"))
                .order(egui::Order::Foreground)
                .pivot(Align2::CENTER_BOTTOM)
                .fixed_pos(center_bottom)
                .show(ctx, |ui| {
                    egui::Frame::NONE
                        .fill(Color32::from_rgba_unmultiplied(0x11, 0x15, 0x22, 245))
                        .stroke(Stroke::new(1.0_f32, BORDER_BRIGHT))
                        .corner_radius(CornerRadius::same(20))
                        .inner_margin(egui::Margin::same(4))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;

                                // DEFAULT segment
                                let sel_n = self.viewed_layer == Layer::Normal;
                                let (r, resp) =
                                    ui.allocate_exact_size(Vec2::new(92.0, 28.0), Sense::click());
                                let p = ui.painter();
                                if sel_n {
                                    p.rect_filled(r, CornerRadius::same(14), Color32::from_rgb(0x26, 0x2D, 0x42));
                                    p.rect_stroke(r, CornerRadius::same(14), Stroke::new(1.0_f32, with_alpha(Color32::WHITE, 80)), StrokeKind::Inside);
                                }
                                p.text(
                                    r.center(),
                                    Align2::CENTER_CENTER,
                                    "DEFAULT",
                                    FontId::monospace(10.0),
                                    if sel_n { Color32::WHITE } else { TEXT_SECONDARY },
                                );
                                if resp.clicked() {
                                    self.viewed_layer = Layer::Normal;
                                }

                                // B-SHIFT (or B-SHIFT 1) segment
                                if show_s1 {
                                    let lbl = if show_s2 { "B-SHIFT 1" } else { "B-SHIFT" };
                                    let sel = self.viewed_layer == Layer::GShift;
                                    let phys = physical_layer == Layer::GShift;
                                    let col = layer_accent(Layer::GShift);
                                    if layer_zap_segment(ui, lbl, sel || phys, col).clicked() {
                                        self.viewed_layer = if sel {
                                            Layer::Normal
                                        } else {
                                            Layer::GShift
                                        };
                                    }
                                }

                                // B-SHIFT 2 segment (only when mapped in profile or viewed)
                                if show_s2 {
                                    let sel = self.viewed_layer == Layer::GShift2;
                                    let phys = physical_layer == Layer::GShift2;
                                    let col = layer_accent(Layer::GShift2);
                                    if layer_zap_segment(ui, "B-SHIFT 2", sel || phys, col).clicked()
                                    {
                                        self.viewed_layer = if sel {
                                            Layer::Normal
                                        } else {
                                            Layer::GShift2
                                        };
                                    }
                                }
                            });
                        });
                });

            // Bottom-right live toast (3.5s)
            let active_toast = match (&engine_toast, &self.local_toast) {
                (Some(a), Some(b)) => {
                    if a.2 >= b.2 { Some(a) } else { Some(b) }
                }
                (Some(a), None) => Some(a),
                (None, Some(b)) => Some(b),
                (None, None) => None,
            }
            .filter(|t| t.2.elapsed() < Duration::from_millis(3500));

            if let Some((title, subtitle, _)) = active_toast {
                let br = Pos2::new(
                    stage_rect_for_overlays.right() - 16.0,
                    stage_rect_for_overlays.bottom() - 16.0,
                );
                egui::Area::new(egui::Id::new("live_toast"))
                    .order(egui::Order::Foreground)
                    .pivot(Align2::RIGHT_BOTTOM)
                    .fixed_pos(br)
                    .show(ctx, |ui| {
                        egui::Frame::NONE
                            .fill(Color32::from_rgba_unmultiplied(0x11, 0x18, 0x27, 240))
                            .stroke(Stroke::new(1.4_f32, ACCENT_CYAN))
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(egui::Margin::symmetric(14, 10))
                            .show(ui, |ui| {
                                ui.set_min_width(210.0);
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 2.0;
                                    ui.label(
                                        RichText::new(title)
                                            .strong()
                                            .size(12.0)
                                            .color(Color32::WHITE),
                                    );
                                    if !subtitle.is_empty() {
                                        ui.label(
                                            RichText::new(subtitle)
                                                .small()
                                                .color(ACCENT_CYAN),
                                        );
                                    }
                                });
                            });
                    });
            }
        }

        }

        // 6. Profile Right-Click Context Menu (matches Web UI)
        if let Some((ctx_prof, menu_pos, just_opened)) = self.profile_ctx_menu.clone() {
            let is_default = ctx_prof.eq_ignore_ascii_case("Desktop")
                || self
                    .cached_config
                    .profile_metadata
                    .get(&ctx_prof)
                    .map(|m| m.is_default)
                    .unwrap_or(false);
            let is_locked = self.cached_config.locked_profile.eq_ignore_ascii_case(&ctx_prof);
            let has_copy = self.copied_profile_mappings.is_some();

            let mut close_menu = false;
            let area_resp = egui::Area::new(egui::Id::new("profile_ctx_menu_area"))
                .fixed_pos(menu_pos)
                .order(egui::Order::Tooltip)
                .show(ctx, |ui| {
                    egui::Frame::NONE
                        .fill(Color32::from_rgb(0x13, 0x19, 0x26))
                        .stroke(Stroke::new(1.0_f32, BORDER_BRIGHT))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(egui::Margin::symmetric(6, 6))
                        .show(ui, |ui| {
                            ui.set_min_width(184.0);
                            ui.label(
                                RichText::new(&ctx_prof)
                                    .monospace()
                                    .size(9.5)
                                    .strong()
                                    .color(ACCENT_CYAN),
                            );
                            ui.separator();

                            let menu_btn = |ui: &mut egui::Ui, label: &str, col: Color32, enabled: bool| {
                                ui.add_enabled(
                                    enabled,
                                    egui::Button::new(
                                        RichText::new(label).size(11.0).color(if enabled {
                                            col
                                        } else {
                                            TEXT_MUTED
                                        }),
                                    )
                                    .fill(Color32::TRANSPARENT)
                                    .stroke(Stroke::NONE)
                                    .min_size(Vec2::new(172.0, 26.0)),
                                )
                            };

                            if menu_btn(ui, "Copy Mappings", TEXT_PRIMARY, true).clicked() {
                                let copied: Vec<(String, crate::config::ButtonMapping)> = self
                                    .cached_config
                                    .button_layouts
                                    .iter()
                                    .map(|b| {
                                        (
                                            b.id.clone(),
                                            self.cached_config
                                                .get_button_mapping(&ctx_prof, &b.id)
                                                .clone(),
                                        )
                                    })
                                    .collect();
                                self.copied_profile_mappings = Some((ctx_prof.clone(), copied));
                                self.push_local_toast(
                                    "Mappings Copied",
                                    format!("Copied all button mappings from {ctx_prof}"),
                                );
                                close_menu = true;
                            }

                            let paste_lbl = if let Some((ref src, _)) = self.copied_profile_mappings {
                                format!("Paste from {src}")
                            } else {
                                "Paste Mappings".to_string()
                            };
                            if menu_btn(ui, &paste_lbl, TEXT_PRIMARY, has_copy).clicked() {
                                if let Some((_, ref items)) = self.copied_profile_mappings.clone() {
                                    for (btn_id, mapping) in items {
                                        self.send(EngineEvent::SaveButtonLayer {
                                            profile: ctx_prof.clone(),
                                            btn_id: btn_id.clone(),
                                            layer: Layer::Normal,
                                            action: mapping.normal.clone(),
                                        });
                                        self.send(EngineEvent::SaveButtonLayer {
                                            profile: ctx_prof.clone(),
                                            btn_id: btn_id.clone(),
                                            layer: Layer::GShift,
                                            action: mapping.gshift.clone(),
                                        });
                                        self.send(EngineEvent::SaveButtonLayer {
                                            profile: ctx_prof.clone(),
                                            btn_id: btn_id.clone(),
                                            layer: Layer::GShift2,
                                            action: mapping.gshift2.clone(),
                                        });
                                    }
                                    self.push_local_toast(
                                        "Mappings Pasted",
                                        format!("Applied copied mappings to {ctx_prof}"),
                                    );
                                }
                                close_menu = true;
                            }

                            if menu_btn(ui, "Edit Profile", TEXT_PRIMARY, true).clicked() {
                                let meta = self
                                    .cached_config
                                    .profile_metadata
                                    .get(&ctx_prof)
                                    .cloned()
                                    .unwrap_or_default();
                                self.profile_modal = Some(ProfileModal::edit(&ctx_prof, &meta));
                                close_menu = true;
                            }

                            let lock_lbl = if is_locked {
                                "Unlock Profile"
                            } else {
                                "Lock Profile"
                            };
                            if menu_btn(ui, lock_lbl, ACCENT_AMBER, true).clicked() {
                                let next = if is_locked {
                                    String::new()
                                } else {
                                    ctx_prof.clone()
                                };
                                self.send(EngineEvent::SetLockedProfile(next));
                                close_menu = true;
                            }

                            if !is_default {
                                ui.separator();
                                if menu_btn(ui, "Delete Profile", STATUS_DANGER, true).clicked() {
                                    self.send(EngineEvent::DeleteProfile(ctx_prof.clone()));
                                    close_menu = true;
                                }
                            }
                        });
                });
            let outside_click = !just_opened
                && (ctx.input(|i| i.key_pressed(egui::Key::Escape))
                    || (ctx.input(|i| i.pointer.any_click())
                        && !area_resp.response.contains_pointer()));
            if close_menu || outside_click {
                self.profile_ctx_menu = None;
            } else if just_opened {
                self.profile_ctx_menu = Some((ctx_prof, menu_pos, false));
                ctx.request_repaint();
            }
        }

        // 6. Floating Modals
        if let Some(mut modal) = self.hw_modal.take() {
            let (keep, ev) = modal.render(ctx, &self.cached_config);
            if let Some(e) = ev {
                self.send(e);
            }
            if keep {
                self.hw_modal = Some(modal);
            }
        }

        if let Some(mut modal) = self.profile_modal.take() {
            let (keep, evs) = modal.render_full_page(ctx, self.shared.asset_root.as_deref());
            for e in evs {
                self.send(e);
            }
            if keep {
                self.profile_modal = Some(modal);
            }
        }

        if let Some(mut modal) = self.settings_modal.take() {
            let (keep, evs, action) = modal.render(ctx, interc_avail);
            for e in evs {
                self.send(e);
            }
            match action {
                SettingsAction::None => {}
                SettingsAction::StartCalibration => {
                    self.action_editor = None;
                    self.start_calibration();
                }
                SettingsAction::OpenVirtualKeyInjector => {
                    self.vk_injector_modal = Some(VirtualKeyInjectorModal::open());
                }
                SettingsAction::OpenBackup => {
                    self.backup_modal =
                        Some(BackupModal::open_from(self.shared.asset_root.as_deref()));
                }
                SettingsAction::OpenVendorHidPage => {
                    self.show_vendor_hid_page = true;
                }
            }
            if keep {
                self.settings_modal = Some(modal);
            }
        }

        if let Some(mut modal) = self.backup_modal.take() {
            let (keep, ev) = modal.render(ctx);
            if let Some(e) = ev {
                self.send(e);
            }
            if keep {
                self.backup_modal = Some(modal);
            }
        }

        if let Some(mut modal) = self.vk_injector_modal.take() {
            let (keep, ev) = modal.render(ctx, &self.cached_config);
            if let Some(e) = ev {
                self.send(e);
            }
            if keep {
                self.vk_injector_modal = Some(modal);
            }
        }

        if self.show_activity_log
            && render_activity_log(
                ctx,
                &mut self.show_activity_log,
                &mut self.activity_filter,
                &activity_log,
            )
        {
            self.send(EngineEvent::ClearActivityLog);
        }

        let is_drag = self.dragging_command.is_some();
        let has_live_press = !pressed_buttons.is_empty()
            || last_wheel_flash
                .as_ref()
                .is_some_and(|(_, t)| t.elapsed() < Duration::from_millis(200))
            || button_flash_at
                .values()
                .any(|t| t.elapsed() < Duration::from_millis(90));
        if should_repaint {
            ctx.request_repaint_after(Duration::from_millis(
                if now_recording || is_drag || has_live_press { 16 } else { 50 },
            ));
        }
    }
}

// ── Header, Sidebar & Layer Capsule Helpers ──

fn render_header_btn(
    ui: &mut egui::Ui,
    text: &str,
    fill: Color32,
    border: Color32,
    fg: Color32,
    height: f32,
    icon_fn: Option<fn(&egui::Painter, Rect, Color32)>,
) -> egui::Response {
    let font = FontId::proportional(11.0);
    let galley = ui.painter().layout_no_wrap(text.to_string(), font, fg);
    let icon_w = if icon_fn.is_some() { 18.0 } else { 0.0 };
    let total_w = 22.0 + icon_w + galley.size().x;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(total_w, height), Sense::click());
    let p = ui.painter();
    p.rect_filled(
        rect,
        CornerRadius::same(8),
        if resp.hovered() {
            BG_CARD_HOVER
        } else {
            fill
        },
    );
    p.rect_stroke(
        rect,
        CornerRadius::same(8),
        Stroke::new(
            1.0_f32,
            if resp.hovered() {
                with_alpha(fg, 160)
            } else {
                border
            },
        ),
        StrokeKind::Inside,
    );
    let mut x = rect.left() + 11.0;
    if let Some(f) = icon_fn {
        f(
            p,
            Rect::from_center_size(Pos2::new(x + 6.0, rect.center().y), Vec2::splat(13.0)),
            fg,
        );
        x += 18.0;
    }
    p.galley(Pos2::new(x, rect.center().y - galley.size().y * 0.5), galley, fg);
    resp
}

fn render_status_pill(ui: &mut egui::Ui, color: Color32, text: &str) -> egui::Response {
    let font = FontId::monospace(10.0);
    let g = ui.painter().layout_no_wrap(text.to_string(), font, color);
    let w = 28.0 + g.size().x;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 30.0), Sense::click());
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(15), with_alpha(color, 22));
    p.rect_stroke(
        rect,
        CornerRadius::same(15),
        Stroke::new(1.0_f32, with_alpha(color, if resp.hovered() { 200 } else { 110 })),
        StrokeKind::Inside,
    );
    p.circle_filled(Pos2::new(rect.left() + 13.0, rect.center().y), 3.2, color);
    p.galley(Pos2::new(rect.left() + 21.0, rect.center().y - g.size().y * 0.5), g, color);
    resp
}

fn render_hardware_pill(ui: &mut egui::Ui, status: &HidppStatus) -> egui::Response {
    let text = status.pill_label();
    let text_color = if status.connected {
        if status.host_mode {
            ACCENT_CYAN
        } else {
            TEXT_PRIMARY
        }
    } else {
        TEXT_SECONDARY
    };
    let dot_color = if status.connected {
        if status.host_mode {
            ACCENT_CYAN
        } else {
            STATUS_ACTIVE
        }
    } else {
        TEXT_MUTED
    };
    let border_col = if status.connected {
        with_alpha(dot_color, 130)
    } else {
        BORDER_SUBTLE
    };
    let bg_col = if status.connected {
        with_alpha(dot_color, 20)
    } else {
        Color32::from_rgb(0x14, 0x18, 0x26)
    };
    let g = ui
        .painter()
        .layout_no_wrap(text, FontId::proportional(10.5), text_color);
    let w = 44.0 + g.size().x;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 30.0), Sense::click());
    let p = ui.painter();
    p.rect_filled(
        rect,
        CornerRadius::same(15),
        if resp.hovered() {
            BG_CARD_HOVER
        } else {
            bg_col
        },
    );
    p.rect_stroke(
        rect,
        CornerRadius::same(15),
        Stroke::new(
            1.0_f32,
            if resp.hovered() {
                BORDER_BRIGHT
            } else {
                border_col
            },
        ),
        StrokeKind::Inside,
    );
    p.circle_filled(Pos2::new(rect.left() + 12.0, rect.center().y), 3.0, dot_color);
    draw_cpu_icon(
        p,
        Rect::from_center_size(Pos2::new(rect.left() + 25.0, rect.center().y), Vec2::splat(11.0)),
        text_color,
    );
    p.galley(
        Pos2::new(rect.left() + 34.0, rect.center().y - g.size().y * 0.5),
        g,
        text_color,
    );
    resp
}

fn grouped_icon_btn(
    ui: &mut egui::Ui,
    active: bool,
    color: Color32,
    tooltip: &str,
    draw_fn: fn(&egui::Painter, Rect, Color32),
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::click());
    let p = ui.painter();
    if active {
        p.rect_filled(rect, CornerRadius::same(6), with_alpha(color, 36));
        p.rect_stroke(
            rect,
            CornerRadius::same(6),
            Stroke::new(1.0_f32, with_alpha(color, 155)),
            StrokeKind::Inside,
        );
    } else if resp.hovered() {
        p.rect_filled(rect, CornerRadius::same(6), BG_CARD_HOVER);
    }
    draw_fn(p, rect.shrink(6.0), color);
    resp.on_hover_text(tooltip)
}

fn icon_square_btn(
    ui: &mut egui::Ui,
    active: bool,
    color: Color32,
    tooltip: &str,
    draw_fn: fn(&egui::Painter, Rect, Color32),
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::click());
    let p = ui.painter();
    let fill = if active {
        with_alpha(color, 34)
    } else if resp.hovered() {
        BG_CARD_HOVER
    } else {
        BG_CARD
    };
    let border = if active {
        with_alpha(color, 155)
    } else if resp.hovered() {
        BORDER_BRIGHT
    } else {
        BORDER_SUBTLE
    };
    p.rect_filled(rect, CornerRadius::same(7), fill);
    p.rect_stroke(rect, CornerRadius::same(7), Stroke::new(1.0_f32, border), StrokeKind::Inside);
    draw_fn(p, rect.shrink(7.0), color);
    resp.on_hover_text(tooltip)
}

fn layer_zap_segment(ui: &mut egui::Ui, label: &str, active: bool, col: Color32) -> egui::Response {
    let g = ui.painter().layout_no_wrap(
        label.to_string(),
        FontId::monospace(10.0),
        if active { col } else { TEXT_SECONDARY },
    );
    let w = 32.0 + g.size().x;
    let (r, resp) = ui.allocate_exact_size(Vec2::new(w, 28.0), Sense::click());
    let p = ui.painter();
    if active {
        p.rect_filled(r, CornerRadius::same(14), with_alpha(col, 32));
        p.rect_stroke(r, CornerRadius::same(14), Stroke::new(1.1_f32, col), StrokeKind::Inside);
    } else if resp.hovered() {
        p.rect_filled(r, CornerRadius::same(14), with_alpha(col, 16));
    }
    let sx = r.center().x - (11.0 + 5.0 + g.size().x) * 0.5;
    draw_zap_icon(
        p,
        Rect::from_center_size(Pos2::new(sx + 5.5, r.center().y), Vec2::splat(11.0)),
        if active { col } else { ACCENT_AMBER },
    );
    p.galley(
        Pos2::new(sx + 16.0, r.center().y - g.size().y * 0.5),
        g,
        if active { col } else { TEXT_SECONDARY },
    );
    resp
}

fn render_section_header(
    ui: &mut egui::Ui,
    width: f32,
    title: &str,
    count: usize,
    accent: Color32,
    open: bool,
    icon_fn: fn(&egui::Painter, Rect, Color32),
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 34.0), Sense::click());
    let p = ui.painter();
    p.rect_filled(
        rect,
        CornerRadius::same(8),
        if resp.hovered() {
            Color32::from_rgb(0x1B, 0x22, 0x35)
        } else {
            Color32::from_rgb(0x14, 0x19, 0x28)
        },
    );
    p.rect_stroke(
        rect,
        CornerRadius::same(8),
        Stroke::new(
            1.0_f32,
            if open { with_alpha(accent, 70) } else { BORDER_SUBTLE },
        ),
        StrokeKind::Inside,
    );
    icon_fn(
        p,
        Rect::from_center_size(Pos2::new(rect.left() + 16.0, rect.center().y), Vec2::splat(13.0)),
        accent,
    );
    let tg = p.layout_no_wrap(
        truncate_chars(title, 18),
        FontId::proportional(11.0),
        TEXT_PRIMARY,
    );
    let tx = rect.left() + 28.0;
    let tg_w = tg.size().x;
    p.galley(Pos2::new(tx, rect.center().y - tg.size().y * 0.5), tg, TEXT_PRIMARY);

    // Count pill right next to title
    let cg = p.layout_no_wrap(count.to_string(), FontId::monospace(9.0), accent);
    let cw = (cg.size().x + 10.0).max(18.0);
    let cr = Rect::from_center_size(
        Pos2::new(tx + tg_w + 10.0 + cw * 0.5, rect.center().y),
        Vec2::new(cw, 16.0),
    );
    if cr.right() < rect.right() - 22.0 {
        p.rect_filled(cr, CornerRadius::same(8), with_alpha(accent, 28));
        p.galley(
            Pos2::new(cr.center().x - cg.size().x * 0.5, cr.center().y - cg.size().y * 0.5),
            cg,
            accent,
        );
    }

    draw_chevron_icon(
        p,
        Rect::from_center_size(Pos2::new(rect.right() - 14.0, rect.center().y), Vec2::splat(10.0)),
        TEXT_SECONDARY,
        open,
    );
    resp
}

fn render_flat_catalog_row(
    ui: &mut egui::Ui,
    width: f32,
    name: &str,
    badge: Option<&str>,
    badge_col: Color32,
    deletable: bool,
    icon_fn: fn(&egui::Painter, Rect, Color32),
) -> (egui::Response, bool) {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 30.0), Sense::click_and_drag());
    let hovered = resp.hovered();
    let pointer_pos = ui.ctx().pointer_hover_pos();
    let del_rect = Rect::from_center_size(Pos2::new(rect.right() - 11.0, rect.center().y), Vec2::splat(16.0));
    let over_del = deletable && hovered && pointer_pos.map(|pp| del_rect.contains(pp)).unwrap_or(false);
    let del_clicked = over_del && resp.clicked();

    let p = ui.painter();
    if hovered {
        p.rect_filled(rect, CornerRadius::same(5), Color32::from_rgb(0x1A, 0x20, 0x34));
    }
    // Subtle flat bottom divider
    p.line_segment(
        [Pos2::new(rect.left() + 4.0, rect.bottom() - 0.5), Pos2::new(rect.right() - 4.0, rect.bottom() - 0.5)],
        Stroke::new(1.0_f32, Color32::from_rgba_premultiplied(12, 12, 12, 12)),
    );

    icon_fn(
        p,
        Rect::from_center_size(Pos2::new(rect.left() + 12.0, rect.center().y), Vec2::splat(11.0)),
        if hovered { ACCENT_CYAN } else { TEXT_MUTED },
    );

    let mut right_edge = rect.right() - 6.0;
    if deletable && hovered {
        p.text(
            del_rect.center(),
            Align2::CENTER_CENTER,
            "×",
            FontId::monospace(12.0),
            if over_del { STATUS_DANGER } else { TEXT_MUTED },
        );
        right_edge = del_rect.left() - 4.0;
    }

    if let Some(btxt) = badge {
        let bg = p.layout_no_wrap(btxt.to_string(), FontId::monospace(8.5), badge_col);
        let bw = bg.size().x + 8.0;
        let br = Rect::from_min_size(
            Pos2::new(right_edge - bw, rect.center().y - 8.0),
            Vec2::new(bw, 16.0),
        );
        p.rect_filled(br, CornerRadius::same(4), with_alpha(badge_col, 24));
        p.rect_stroke(br, CornerRadius::same(4), Stroke::new(1.0_f32, with_alpha(badge_col, 95)), StrokeKind::Inside);
        p.galley(Pos2::new(br.left() + 4.0, br.center().y - bg.size().y * 0.5), bg, badge_col);
        right_edge = br.left() - 6.0;
    }

    let text_x = rect.left() + 24.0;
    let max_chars = ((right_edge - text_x) / 6.4).max(6.0) as usize;
    p.text(
        Pos2::new(text_x, rect.center().y),
        Align2::LEFT_CENTER,
        truncate_chars(name, max_chars),
        FontId::proportional(10.5),
        if hovered { Color32::WHITE } else { TEXT_PRIMARY },
    );

    (resp, del_clicked)
}

fn draw_dashed_box(painter: &egui::Painter, rect: Rect, stroke: Stroke, dash: f32, gap: f32) {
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

fn draw_bell_icon(p: &egui::Painter, r: Rect, c: Color32) {
    let s = Stroke::new(1.4_f32, c);
    let cx = r.center().x;
    p.circle_stroke(Pos2::new(cx, r.top() + 5.0), 3.6, s);
    p.line_segment([Pos2::new(cx - 5.0, r.bottom() - 3.5), Pos2::new(cx + 5.0, r.bottom() - 3.5)], s);
    p.line_segment([Pos2::new(cx - 3.6, r.top() + 5.5), Pos2::new(cx - 4.6, r.bottom() - 3.5)], s);
    p.line_segment([Pos2::new(cx + 3.6, r.top() + 5.5), Pos2::new(cx + 4.6, r.bottom() - 3.5)], s);
    p.circle_filled(Pos2::new(cx, r.bottom() - 1.2), 1.3, c);
}

fn draw_pin_icon(p: &egui::Painter, r: Rect, c: Color32) {
    let s = Stroke::new(1.4_f32, c);
    let cx = r.center().x;
    p.line_segment([Pos2::new(cx - 3.2, r.top() + 1.5), Pos2::new(cx + 3.2, r.top() + 1.5)], s);
    p.line_segment([Pos2::new(cx - 2.3, r.top() + 1.5), Pos2::new(cx - 4.0, r.center().y + 1.5)], s);
    p.line_segment([Pos2::new(cx + 2.3, r.top() + 1.5), Pos2::new(cx + 4.0, r.center().y + 1.5)], s);
    p.line_segment([Pos2::new(cx - 4.5, r.center().y + 1.5), Pos2::new(cx + 4.5, r.center().y + 1.5)], s);
    p.line_segment([Pos2::new(cx, r.center().y + 1.5), Pos2::new(cx, r.bottom() - 1.0)], s);
}

fn draw_shield_icon(p: &egui::Painter, r: Rect, c: Color32) {
    let s = Stroke::new(1.4_f32, c);
    let cx = r.center().x;
    let pts = [
        Pos2::new(cx, r.top() + 0.8),
        Pos2::new(r.right() - 1.2, r.top() + 3.4),
        Pos2::new(r.right() - 2.2, r.center().y + 2.2),
        Pos2::new(cx, r.bottom() - 0.5),
        Pos2::new(r.left() + 2.2, r.center().y + 2.2),
        Pos2::new(r.left() + 1.2, r.top() + 3.4),
        Pos2::new(cx, r.top() + 0.8),
    ];
    for w in pts.windows(2) {
        p.line_segment([w[0], w[1]], s);
    }
}

fn draw_monitor_icon(p: &egui::Painter, r: Rect, c: Color32) {
    let s = Stroke::new(1.5_f32, c);
    let screen = Rect::from_min_max(r.min, Pos2::new(r.right(), r.bottom() - 5.0));
    p.rect_stroke(screen, CornerRadius::same(2), s, StrokeKind::Inside);
    p.line_segment([Pos2::new(r.center().x, screen.bottom()), Pos2::new(r.center().x, r.bottom() - 1.0)], s);
    p.line_segment([Pos2::new(r.center().x - 4.5, r.bottom() - 1.0), Pos2::new(r.center().x + 4.5, r.bottom() - 1.0)], s);
}

fn draw_plus_icon(p: &egui::Painter, r: Rect, c: Color32) {
    let s = Stroke::new(1.7_f32, c);
    p.line_segment([Pos2::new(r.center().x, r.top() + 2.0), Pos2::new(r.center().x, r.bottom() - 2.0)], s);
    p.line_segment([Pos2::new(r.left() + 2.0, r.center().y), Pos2::new(r.right() - 2.0, r.center().y)], s);
}

fn draw_gear_icon(p: &egui::Painter, r: Rect, c: Color32) {
    let s = Stroke::new(1.3_f32, c);
    p.circle_stroke(r.center(), r.width() * 0.28, s);
    for k in 0..6 {
        let a = k as f32 * std::f32::consts::TAU / 6.0;
        let dir = Vec2::new(a.cos(), a.sin());
        p.line_segment([r.center() + dir * (r.width() * 0.30), r.center() + dir * (r.width() * 0.46)], s);
    }
}

fn draw_lock_icon(p: &egui::Painter, r: Rect, c: Color32) {
    let s = Stroke::new(1.4_f32, c);
    let body = Rect::from_min_max(Pos2::new(r.left() + 2.0, r.center().y - 1.0), Pos2::new(r.right() - 2.0, r.bottom() - 1.0));
    p.rect_stroke(body, CornerRadius::same(2), s, StrokeKind::Inside);
    p.line_segment([Pos2::new(r.center().x - 3.0, body.top()), Pos2::new(r.center().x - 3.0, r.top() + 3.0)], s);
    p.line_segment([Pos2::new(r.center().x + 3.0, body.top()), Pos2::new(r.center().x + 3.0, r.top() + 3.0)], s);
    p.line_segment([Pos2::new(r.center().x - 3.0, r.top() + 3.0), Pos2::new(r.center().x + 3.0, r.top() + 3.0)], s);
}

fn draw_unlock_icon(p: &egui::Painter, r: Rect, c: Color32) {
    let s = Stroke::new(1.4_f32, c);
    let body = Rect::from_min_max(Pos2::new(r.left() + 2.0, r.center().y - 1.0), Pos2::new(r.right() - 2.0, r.bottom() - 1.0));
    p.rect_stroke(body, CornerRadius::same(2), s, StrokeKind::Inside);
    p.line_segment([Pos2::new(r.center().x - 3.0, body.top()), Pos2::new(r.center().x - 3.0, r.top() + 2.5)], s);
    p.line_segment([Pos2::new(r.center().x - 3.0, r.top() + 2.5), Pos2::new(r.center().x + 3.0, r.top() + 2.5)], s);
}

fn draw_trash_icon(p: &egui::Painter, r: Rect, c: Color32) {
    let s = Stroke::new(1.4_f32, c);
    p.line_segment([Pos2::new(r.left() + 2.0, r.top() + 3.5), Pos2::new(r.right() - 2.0, r.top() + 3.5)], s);
    let can = Rect::from_min_max(Pos2::new(r.left() + 3.5, r.top() + 3.5), Pos2::new(r.right() - 3.5, r.bottom() - 1.0));
    p.rect_stroke(can, CornerRadius::same(1), s, StrokeKind::Inside);
    p.line_segment([Pos2::new(r.center().x - 2.0, r.top() + 1.5), Pos2::new(r.center().x + 2.0, r.top() + 1.5)], s);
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
