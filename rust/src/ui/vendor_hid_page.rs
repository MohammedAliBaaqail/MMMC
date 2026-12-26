use crate::config::AppConfig;
use crate::engine::EngineEvent;
use crate::ui::theme::{
    with_alpha, ACCENT_AMBER, ACCENT_CYAN, BG_CARD, BG_CARD_HOVER, BG_HEADER, BG_INPUT, BG_ROOT,
    BORDER_BRIGHT, BORDER_SUBTLE, STATUS_ACTIVE, STATUS_DANGER, TEXT_MUTED, TEXT_PRIMARY,
    TEXT_SECONDARY,
};
use crossbeam_channel::Sender;
use egui::{
    Color32, ComboBox, CornerRadius, FontId, RichText, ScrollArea, Sense, Stroke, StrokeKind, Vec2,
};
use hidapi::HidApi;
use parking_lot::Mutex;
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Instant;

const MAX_PACKET_LOG: usize = 80;

#[derive(Debug, Clone)]
pub struct HidInterfaceEntry {
    pub path: String,
    pub vid: u16,
    pub pid: u16,
    pub usage_page: u16,
    pub usage: u16,
    pub interface_number: i32,
    pub product: String,
    pub manufacturer: String,
}

impl HidInterfaceEntry {
    pub fn is_vendor_specific(&self) -> bool {
        self.usage_page >= 0xFF00
    }

    pub fn vid_pid_key(&self) -> String {
        format!("{:04X}:{:04X}", self.vid, self.pid)
    }
}

#[derive(Debug, Clone)]
pub struct CapturedPacket {
    pub seq: u64,
    pub elapsed_ms: u128,
    pub bytes: Vec<u8>,
    pub diff_indices: Vec<usize>,
    pub transitions: Vec<(u8, usize, u8, bool)>, // (report_id, byte_idx, bit_mask, is_down)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VendorButtonRule {
    pub vid_pid: String,
    pub usage_page: u16,
    pub usage: u16,
    pub report_id: u8,
    pub byte_idx: usize,
    pub bit_mask: u8,
    pub btn_id: String,
}

impl VendorButtonRule {
    pub fn summary(&self) -> String {
        let bit = self.bit_mask.trailing_zeros();
        format!(
            "RID 0x{:02X} · byte[{}] · bit {} (0x{:02X})",
            self.report_id, self.byte_idx, bit, self.bit_mask
        )
    }
}

struct SnifferShared {
    packets: VecDeque<CapturedPacket>,
    last_error: Option<String>,
    connected: bool,
    seq: u64,
    last_by_rid: HashMap<u8, Vec<u8>>,
    pending_capture: Option<String>, // btn_id waiting for next press transition
    captured_rule: Option<VendorButtonRule>,
    rules: Vec<VendorButtonRule>,
    paused: bool,
    forward_to_engine: bool,
    active_rule_pressed: HashMap<(u8, usize, u8), bool>,
}

pub struct VendorHidPageState {
    pub devices: Vec<HidInterfaceEntry>,
    pub selected_idx: Option<usize>,
    pub vendor_only: bool,
    pub search_filter: String,
    pub target_btn_id: String,
    pub rules: Vec<VendorButtonRule>,
    pub status_msg: Option<(String, Color32)>,
    pub scanned_once: bool,
    pub rules_path: Option<PathBuf>,

    stop_flag: Option<Arc<AtomicBool>>,
    listener_thread: Option<JoinHandle<()>>,
    shared: Arc<Mutex<SnifferShared>>,
    listening_path: Option<String>,
}

impl Default for VendorHidPageState {
    fn default() -> Self {
        Self {
            devices: Vec::new(),
            selected_idx: None,
            vendor_only: true,
            search_filter: String::new(),
            target_btn_id: "Back".to_string(),
            rules: Vec::new(),
            status_msg: None,
            scanned_once: false,
            rules_path: None,
            stop_flag: None,
            listener_thread: None,
            shared: Arc::new(Mutex::new(SnifferShared {
                packets: VecDeque::new(),
                last_error: None,
                connected: false,
                seq: 0,
                last_by_rid: HashMap::new(),
                pending_capture: None,
                captured_rule: None,
                rules: Vec::new(),
                paused: false,
                forward_to_engine: true,
                active_rule_pressed: HashMap::new(),
            })),
            listening_path: None,
        }
    }
}

impl Drop for VendorHidPageState {
    fn drop(&mut self) {
        self.stop_listening();
    }
}

impl VendorHidPageState {
    pub fn ensure_initialized(&mut self, asset_root: Option<&Path>) {
        if self.rules_path.is_none() {
            let p = asset_root
                .map(|r| r.join("vendor_hid_rules.txt"))
                .unwrap_or_else(|| PathBuf::from("vendor_hid_rules.txt"));
            self.rules = load_rules(&p);
            self.shared.lock().rules = self.rules.clone();
            self.rules_path = Some(p);
        }
        if !self.scanned_once {
            self.scan_devices();
        }
    }

    pub fn scan_devices(&mut self) {
        self.scanned_once = true;
        let prev_path = self
            .selected_idx
            .and_then(|i| self.devices.get(i))
            .map(|d| d.path.clone());

        match HidApi::new() {
            Ok(api) => {
                let mut list: Vec<HidInterfaceEntry> = api
                    .device_list()
                    .map(|info| HidInterfaceEntry {
                        path: info.path().to_string_lossy().into_owned(),
                        vid: info.vendor_id(),
                        pid: info.product_id(),
                        usage_page: info.usage_page(),
                        usage: info.usage(),
                        interface_number: info.interface_number(),
                        product: info
                            .product_string()
                            .unwrap_or("HID Device")
                            .trim()
                            .to_string(),
                        manufacturer: info
                            .manufacturer_string()
                            .unwrap_or("")
                            .trim()
                            .to_string(),
                    })
                    .collect();

                list.sort_by(|a, b| {
                    b.is_vendor_specific()
                        .cmp(&a.is_vendor_specific())
                        .then_with(|| a.vid.cmp(&b.vid))
                        .then_with(|| a.pid.cmp(&b.pid))
                        .then_with(|| a.usage_page.cmp(&b.usage_page))
                        .then_with(|| a.usage.cmp(&b.usage))
                });

                self.selected_idx = prev_path
                    .and_then(|p| list.iter().position(|d| d.path == p))
                    .or_else(|| list.iter().position(|d| d.is_vendor_specific()))
                    .or_else(|| if list.is_empty() { None } else { Some(0) });

                let vendor_count = list.iter().filter(|d| d.is_vendor_specific()).count();
                self.status_msg = Some((
                    format!(
                        "Found {} HID interfaces ({} vendor-specific).",
                        list.len(),
                        vendor_count
                    ),
                    STATUS_ACTIVE,
                ));
                self.devices = list;
            }
            Err(e) => {
                self.status_msg = Some((format!("HID scan failed: {e}"), STATUS_DANGER));
            }
        }
    }

    pub fn is_listening(&self) -> bool {
        self.listener_thread.is_some()
    }

    pub fn start_listening(
        &mut self,
        entry: HidInterfaceEntry,
        tx: Sender<EngineEvent>,
        egui_ctx: egui::Context,
    ) {
        self.stop_listening();

        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = stop.clone();
        let shared_bg = self.shared.clone();
        let path_for_thread = entry.path.clone();
        let vid_pid = entry.vid_pid_key();
        let usage_page = entry.usage_page;
        let usage = entry.usage;

        {
            let mut s = shared_bg.lock();
            s.packets.clear();
            s.last_error = None;
            s.connected = false;
            s.last_by_rid.clear();
            s.pending_capture = None;
            s.captured_rule = None;
            s.active_rule_pressed.clear();
            s.rules = self.rules.clone();
        }

        let handle = thread::Builder::new()
            .name("mmmc-vendor-hid".to_string())
            .spawn(move || {
                let api = match HidApi::new() {
                    Ok(a) => a,
                    Err(e) => {
                        shared_bg.lock().last_error = Some(format!("HidApi init error: {e}"));
                        egui_ctx.request_repaint();
                        return;
                    }
                };
                let Ok(c_path) = std::ffi::CString::new(path_for_thread.as_str()) else {
                    shared_bg.lock().last_error = Some("Invalid HID device path".to_string());
                    egui_ctx.request_repaint();
                    return;
                };
                let dev = match api.open_path(c_path.as_c_str()) {
                    Ok(d) => d,
                    Err(e) => {
                        shared_bg.lock().last_error =
                            Some(format!("Could not open interface: {e}"));
                        egui_ctx.request_repaint();
                        return;
                    }
                };

                shared_bg.lock().connected = true;
                egui_ctx.request_repaint();

                let started = Instant::now();
                let mut buf = [0u8; 64];

                while !stop_bg.load(Ordering::Acquire) {
                    match dev.read_timeout(&mut buf, 40) {
                        Ok(n) if n > 0 => {
                            let bytes = buf[..n].to_vec();
                            let rid = bytes[0];
                            let mut emit_events: Vec<(String, bool)> = Vec::new();
                            let mut need_repaint = false;

                            {
                                let mut s = shared_bg.lock();
                                let prev = s.last_by_rid.get(&rid).cloned();
                                let mut diff_indices = Vec::new();
                                let mut transitions = Vec::new();

                                if let Some(ref prev_b) = prev {
                                    let max_len = bytes.len().max(prev_b.len());
                                    for idx in 1..max_len {
                                        let a = prev_b.get(idx).copied().unwrap_or(0);
                                        let b = bytes.get(idx).copied().unwrap_or(0);
                                        let changed = a ^ b;
                                        if changed != 0 {
                                            diff_indices.push(idx);
                                            for bit in 0..8u8 {
                                                let mask = 1u8 << bit;
                                                if (changed & mask) != 0 {
                                                    let is_down = (b & mask) != 0;
                                                    transitions.push((rid, idx, mask, is_down));
                                                }
                                            }
                                        }
                                    }
                                }

                                // Capture mode: grab the very first rising bit transition
                                if let Some(target_btn) = s.pending_capture.clone() {
                                    if let Some(&(r_id, b_idx, mask, _)) =
                                        transitions.iter().find(|t| t.3)
                                    {
                                        s.captured_rule = Some(VendorButtonRule {
                                            vid_pid: vid_pid.clone(),
                                            usage_page,
                                            usage,
                                            report_id: r_id,
                                            byte_idx: b_idx,
                                            bit_mask: mask,
                                            btn_id: target_btn,
                                        });
                                        s.pending_capture = None;
                                        need_repaint = true;
                                    }
                                }

                                // Apply saved rules to emit live DirectButton events
                                if s.forward_to_engine && !transitions.is_empty() {
                                    let mut rule_updates: Vec<((u8, usize, u8), String, bool)> =
                                        Vec::new();
                                    for rule in &s.rules {
                                        if rule.vid_pid == vid_pid
                                            && rule.usage_page == usage_page
                                            && rule.usage == usage
                                            && rule.report_id == rid
                                        {
                                            if let Some(&val) = bytes.get(rule.byte_idx) {
                                                let is_down = (val & rule.bit_mask) != 0;
                                                let key =
                                                    (rule.report_id, rule.byte_idx, rule.bit_mask);
                                                let was_down = s
                                                    .active_rule_pressed
                                                    .get(&key)
                                                    .copied()
                                                    .unwrap_or(false);
                                                if is_down != was_down {
                                                    rule_updates.push((
                                                        key,
                                                        rule.btn_id.clone(),
                                                        is_down,
                                                    ));
                                                }
                                            }
                                        }
                                    }
                                    for (key, btn_id, is_down) in rule_updates {
                                        s.active_rule_pressed.insert(key, is_down);
                                        emit_events.push((btn_id, is_down));
                                    }
                                }

                                s.last_by_rid.insert(rid, bytes.clone());

                                if !s.paused {
                                    s.seq += 1;
                                    let seq = s.seq;
                                    s.packets.push_front(CapturedPacket {
                                        seq,
                                        elapsed_ms: started.elapsed().as_millis(),
                                        bytes,
                                        diff_indices,
                                        transitions,
                                    });
                                    while s.packets.len() > MAX_PACKET_LOG {
                                        s.packets.pop_back();
                                    }
                                    need_repaint = true;
                                }
                            }

                            for (btn_id, is_down) in emit_events {
                                let _ = tx.send(EngineEvent::DirectButton { btn_id, is_down });
                            }
                            if need_repaint {
                                egui_ctx.request_repaint();
                            }
                        }
                        Ok(_) => {}
                        Err(e) => {
                            shared_bg.lock().last_error = Some(format!("Read error: {e}"));
                            egui_ctx.request_repaint();
                            break;
                        }
                    }
                }

                shared_bg.lock().connected = false;
                egui_ctx.request_repaint();
            })
            .ok();

        let vp_label = entry.vid_pid_key();
        let prod_label = entry.product.clone();
        self.stop_flag = Some(stop);
        self.listener_thread = handle;
        self.listening_path = Some(entry.path);
        self.status_msg = Some((
            format!(
                "Listening on {prod_label} ({vp_label}) — press any custom mouse button!"
            ),
            ACCENT_CYAN,
        ));
    }

    pub fn stop_listening(&mut self) {
        if let Some(flag) = self.stop_flag.take() {
            flag.store(true, Ordering::Release);
        }
        if let Some(t) = self.listener_thread.take() {
            let _ = t.join();
        }
        self.listening_path = None;
        let mut s = self.shared.lock();
        s.connected = false;
        s.pending_capture = None;
    }

    fn save_rules(&mut self) {
        self.shared.lock().rules = self.rules.clone();
        if let Some(ref p) = self.rules_path {
            if let Err(e) = save_rules(p, &self.rules) {
                self.status_msg = Some((format!("Failed to save rules: {e}"), STATUS_DANGER));
            } else {
                self.status_msg = Some((
                    format!("Saved {} Vendor HID button rule(s).", self.rules.len()),
                    STATUS_ACTIVE,
                ));
            }
        }
    }
}

fn save_rules(path: &Path, rules: &[VendorButtonRule]) -> std::io::Result<()> {
    let mut out = String::from("# Native Vendor HID button rules: vid_pid|usage_page|usage|report_id|byte_idx|bit_mask|btn_id\n");
    for r in rules {
        out.push_str(&format!(
            "{}|{:04X}|{:04X}|{:02X}|{}|{:02X}|{}\n",
            r.vid_pid, r.usage_page, r.usage, r.report_id, r.byte_idx, r.bit_mask, r.btn_id
        ));
    }
    std::fs::write(path, out)
}

fn load_rules(path: &Path) -> Vec<VendorButtonRule> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let parts: Vec<&str> = trimmed.split('|').collect();
        if parts.len() != 7 {
            continue;
        }
        let (Ok(up), Ok(u), Ok(rid), Ok(idx), Ok(mask)) = (
            u16::from_str_radix(parts[1], 16),
            u16::from_str_radix(parts[2], 16),
            u8::from_str_radix(parts[3], 16),
            parts[4].parse::<usize>(),
            u8::from_str_radix(parts[5], 16),
        ) else {
            continue;
        };
        out.push(VendorButtonRule {
            vid_pid: parts[0].to_string(),
            usage_page: up,
            usage: u,
            report_id: rid,
            byte_idx: idx,
            bit_mask: mask,
            btn_id: parts[6].to_string(),
        });
    }
    out
}

/// Renders the full-page Native Vendor HID Reader. Returns `true` if user clicked Back to Studio.
pub fn render_vendor_hid_page(
    ui: &mut egui::Ui,
    ctx: &egui::Context,
    state: &mut VendorHidPageState,
    config: &AppConfig,
    asset_root: Option<&Path>,
    tx: &Sender<EngineEvent>,
) -> bool {
    state.ensure_initialized(asset_root);
    let mut go_back = false;

    // Pull any newly captured rule from the listener thread
    let newly_captured = state.shared.lock().captured_rule.take();
    if let Some(rule) = newly_captured {
        // Replace existing rule targeting same (vid_pid, usage_page, usage, rid, byte_idx, bit_mask)
        state.rules.retain(|r| {
            !(r.vid_pid == rule.vid_pid
                && r.usage_page == rule.usage_page
                && r.usage == rule.usage
                && r.report_id == rule.report_id
                && r.byte_idx == rule.byte_idx
                && r.bit_mask == rule.bit_mask)
        });
        let summary = format!(
            "Mapped {} -> {} ({})",
            rule.btn_id,
            rule.vid_pid,
            rule.summary()
        );
        state.rules.push(rule);
        state.save_rules();
        state.status_msg = Some((summary, STATUS_ACTIVE));
    }

    // ── TOP BAR ──
    egui::Frame::NONE
        .fill(BG_HEADER)
        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
        .inner_margin(egui::Margin::symmetric(20, 12))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;

                if ui
                    .add(
                        egui::Button::new(
                            RichText::new("← Back to Studio")
                                .font(FontId::proportional(11.5))
                                .color(TEXT_PRIMARY),
                        )
                        .fill(BG_CARD)
                        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                        .corner_radius(CornerRadius::same(6)),
                    )
                    .clicked()
                {
                    go_back = true;
                }

                egui::Frame::NONE
                    .fill(with_alpha(ACCENT_CYAN, 26))
                    .stroke(Stroke::new(1.0_f32, with_alpha(ACCENT_CYAN, 150)))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(egui::Margin::symmetric(10, 5))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new("NATIVE VENDOR HID")
                                .font(FontId::monospace(10.5))
                                .color(ACCENT_CYAN)
                                .strong(),
                        );
                    });

                ui.label(
                    RichText::new("Universal Mouse Button Sniffer & Mapper")
                        .font(FontId::proportional(12.5))
                        .color(TEXT_SECONDARY),
                );

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;

                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("Scan Devices")
                                    .font(FontId::proportional(11.0))
                                    .color(ACCENT_CYAN)
                                    .strong(),
                            )
                            .fill(with_alpha(ACCENT_CYAN, 22))
                            .stroke(Stroke::new(1.0_f32, with_alpha(ACCENT_CYAN, 140)))
                            .corner_radius(CornerRadius::same(6)),
                        )
                        .clicked()
                    {
                        state.scan_devices();
                    }

                    ui.checkbox(&mut state.vendor_only, "Vendor Only (0xFFxx)");
                });
            });
        });

    // ── MAIN CONTENT ──
    egui::Frame::NONE
        .fill(BG_ROOT)
        .inner_margin(egui::Margin::symmetric(20, 16))
        .show(ui, |ui| {
            if let Some((ref msg, col)) = state.status_msg {
                ui.label(
                    RichText::new(msg)
                        .font(FontId::monospace(10.5))
                        .color(col),
                );
                ui.add_space(10.0);
            }

            let total_w = ui.available_width();
            let available_h = (ui.available_height() - 4.0).max(360.0);
            let left_w = 370.0_f32;
            let gap = 16.0_f32;
            let right_w = (total_w - left_w - gap).max(380.0);

            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap;

                // ── LEFT: HID INTERFACE LIST ──
                ui.allocate_ui_with_layout(
                    Vec2::new(left_w, available_h),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        egui::Frame::NONE
                            .fill(BG_CARD)
                            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(egui::Margin::same(14))
                            .show(ui, |ui| {
                                ui.set_width(left_w - 28.0);
                                ui.set_min_height(available_h - 28.0);
                                ui.vertical(|ui| {
                                    ui.label(
                                        RichText::new("HID INTERFACES")
                                            .font(FontId::monospace(10.5))
                                            .color(ACCENT_CYAN)
                                            .strong(),
                                    );
                                    ui.add_space(6.0);
                                    ui.add(
                                        egui::TextEdit::singleline(&mut state.search_filter)
                                            .hint_text("Filter by name, VID, PID...")
                                            .desired_width(f32::INFINITY),
                                    );
                                    ui.add_space(8.0);

                                    let filter_lc = state.search_filter.trim().to_ascii_lowercase();
                                    let listening_path = state.listening_path.clone();

                                    ScrollArea::vertical()
                                        .id_salt("vendor_hid_dev_list")
                                        .max_height((available_h - 150.0).max(160.0))
                                        .auto_shrink([false, false])
                                        .show(ui, |ui| {
                                            ui.vertical(|ui| {
                                                let mut clicked_idx = None;
                                                let mut shown_count = 0usize;
                                                for (idx, dev) in state.devices.iter().enumerate() {
                                                    if state.vendor_only && !dev.is_vendor_specific() {
                                                        continue;
                                                    }
                                                    if !filter_lc.is_empty() {
                                                        let hay = format!(
                                                            "{} {} {:04x}:{:04x} {:04x}",
                                                            dev.product,
                                                            dev.manufacturer,
                                                            dev.vid,
                                                            dev.pid,
                                                            dev.usage_page
                                                        )
                                                        .to_ascii_lowercase();
                                                        if !hay.contains(&filter_lc) {
                                                            continue;
                                                        }
                                                    }
                                                    shown_count += 1;

                                                    let is_selected = state.selected_idx == Some(idx);
                                                    let is_active =
                                                        listening_path.as_deref() == Some(dev.path.as_str());
                                                    let bg = if is_active {
                                                        with_alpha(STATUS_ACTIVE, 24)
                                                    } else if is_selected {
                                                        with_alpha(ACCENT_CYAN, 22)
                                                    } else {
                                                        BG_INPUT
                                                    };
                                                    let border = if is_active {
                                                        STATUS_ACTIVE
                                                    } else if is_selected {
                                                        ACCENT_CYAN
                                                    } else {
                                                        BORDER_SUBTLE
                                                    };

                                                    let row_w = (left_w - 40.0).max(200.0);
                                                    let (rect, resp) = ui.allocate_exact_size(
                                                        Vec2::new(row_w, 54.0),
                                                        Sense::click(),
                                                    );
                                                    let draw_bg = if resp.hovered() && !is_selected && !is_active {
                                                        BG_CARD_HOVER
                                                    } else {
                                                        bg
                                                    };
                                                    ui.painter().rect_filled(rect, CornerRadius::same(7), draw_bg);
                                                    ui.painter().rect_stroke(
                                                        rect,
                                                        CornerRadius::same(7),
                                                        Stroke::new(1.0_f32, border),
                                                        StrokeKind::Inside,
                                                    );
                                                    ui.allocate_new_ui(
                                                        egui::UiBuilder::new()
                                                            .max_rect(rect.shrink2(Vec2::new(10.0, 6.0))),
                                                        |ui| {
                                                            ui.vertical(|ui| {
                                                                ui.horizontal(|ui| {
                                                                    ui.label(
                                                                        RichText::new(&dev.product)
                                                                            .font(FontId::proportional(11.5))
                                                                            .color(TEXT_PRIMARY)
                                                                            .strong(),
                                                                    );
                                                                    if is_active {
                                                                        ui.label(
                                                                            RichText::new("LIVE")
                                                                                .font(FontId::monospace(9.0))
                                                                                .color(STATUS_ACTIVE)
                                                                                .strong(),
                                                                        );
                                                                    }
                                                                });
                                                                ui.label(
                                                                    RichText::new(format!(
                                                                        "{:04X}:{:04X} · UP 0x{:04X} U 0x{:04X} if{}",
                                                                        dev.vid,
                                                                        dev.pid,
                                                                        dev.usage_page,
                                                                        dev.usage,
                                                                        dev.interface_number
                                                                    ))
                                                                    .font(FontId::monospace(9.5))
                                                                    .color(if dev.is_vendor_specific() {
                                                                        ACCENT_CYAN
                                                                    } else {
                                                                        TEXT_MUTED
                                                                    }),
                                                                );
                                                            });
                                                        },
                                                    );
                                                    if resp.clicked() {
                                                        clicked_idx = Some(idx);
                                                    }
                                                    ui.add_space(6.0);
                                                }
                                                if shown_count == 0 {
                                                    ui.label(
                                                        RichText::new("No matching HID interfaces.")
                                                            .font(FontId::proportional(11.0))
                                                            .color(TEXT_MUTED),
                                                    );
                                                }
                                                if let Some(idx) = clicked_idx {
                                                    state.selected_idx = Some(idx);
                                                }
                                            });
                                        });

                                    ui.add_space(10.0);
                                    ui.horizontal(|ui| {
                                        let is_listening = state.is_listening();
                                        if is_listening {
                                            if ui
                                                .add(
                                                    egui::Button::new(
                                                        RichText::new("Stop Listening")
                                                            .color(STATUS_DANGER)
                                                            .strong(),
                                                    )
                                                    .fill(with_alpha(STATUS_DANGER, 22))
                                                    .stroke(Stroke::new(
                                                        1.0_f32,
                                                        with_alpha(STATUS_DANGER, 150),
                                                    ))
                                                    .corner_radius(CornerRadius::same(6))
                                                    .min_size(Vec2::new(140.0, 32.0)),
                                                )
                                                .clicked()
                                            {
                                                state.stop_listening();
                                                state.status_msg =
                                                    Some(("Stopped listening.".to_string(), TEXT_SECONDARY));
                                            }
                                        } else if let Some(entry) =
                                            state.selected_idx.and_then(|i| state.devices.get(i)).cloned()
                                        {
                                            if ui
                                                .add(
                                                    egui::Button::new(
                                                        RichText::new("Start Listening")
                                                            .color(Color32::from_rgb(0x06, 0x13, 0x1F))
                                                            .strong(),
                                                    )
                                                    .fill(ACCENT_CYAN)
                                                    .stroke(Stroke::new(1.0_f32, ACCENT_CYAN))
                                                    .corner_radius(CornerRadius::same(6))
                                                    .min_size(Vec2::new(140.0, 32.0)),
                                                )
                                                .clicked()
                                            {
                                                state.start_listening(entry, tx.clone(), ctx.clone());
                                            }
                                        }
                                    });
                                });
                            });
                    },
                );

                // ── RIGHT: BUTTON LEARNER + LIVE PACKET LOG + SAVED RULES ──
                ui.allocate_ui_with_layout(
                    Vec2::new(right_w, available_h),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        // Top card: Button Learner
                        egui::Frame::NONE
                            .fill(BG_CARD)
                            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(egui::Margin::same(14))
                            .show(ui, |ui| {
                                ui.set_width(right_w - 28.0);
                                ui.vertical(|ui| {
                                    ui.label(
                                        RichText::new("CAPTURE & MAP CUSTOM BUTTON")
                                            .font(FontId::monospace(10.5))
                                            .color(ACCENT_AMBER)
                                            .strong(),
                                    );
                                    ui.add_space(6.0);
                                    ui.horizontal_wrapped(|ui| {
                                        ui.spacing_mut().item_spacing = Vec2::new(10.0, 6.0);
                                        ui.label(
                                            RichText::new("Target Button:")
                                                .font(FontId::proportional(11.5))
                                                .color(TEXT_SECONDARY),
                                        );
                                        let cur_name = config.button_display_name(&state.target_btn_id);
                                        ComboBox::from_id_salt("vendor_hid_target_btn")
                                            .width(180.0)
                                            .selected_text(cur_name)
                                            .show_ui(ui, |ui| {
                                                for btn in &config.button_layouts {
                                                    ui.selectable_value(
                                                        &mut state.target_btn_id,
                                                        btn.id.clone(),
                                                        format!("{} ({})", btn.name, btn.id),
                                                    );
                                                }
                                            });

                                        let (is_waiting, mut forward_on, mut paused) = {
                                            let s = state.shared.lock();
                                            (s.pending_capture.is_some(), s.forward_to_engine, s.paused)
                                        };

                                        if state.is_listening() {
                                            let btn_txt = if is_waiting {
                                                "Press Mouse Button..."
                                            } else {
                                                "Capture Next Press"
                                            };
                                            if ui
                                                .add(
                                                    egui::Button::new(
                                                        RichText::new(btn_txt)
                                                            .color(if is_waiting {
                                                                Color32::from_rgb(0x1F, 0x13, 0x06)
                                                            } else {
                                                                ACCENT_AMBER
                                                            })
                                                            .strong(),
                                                    )
                                                    .fill(if is_waiting {
                                                        ACCENT_AMBER
                                                    } else {
                                                        with_alpha(ACCENT_AMBER, 24)
                                                    })
                                                    .stroke(Stroke::new(1.0_f32, ACCENT_AMBER))
                                                    .corner_radius(CornerRadius::same(6)),
                                                )
                                                .clicked()
                                            {
                                                let mut s = state.shared.lock();
                                                if is_waiting {
                                                    s.pending_capture = None;
                                                } else {
                                                    s.pending_capture = Some(state.target_btn_id.clone());
                                                }
                                            }
                                        }

                                        if ui
                                            .checkbox(&mut forward_on, "Send to Engine Live")
                                            .changed()
                                        {
                                            state.shared.lock().forward_to_engine = forward_on;
                                        }
                                        if ui.checkbox(&mut paused, "Pause Log").changed() {
                                            state.shared.lock().paused = paused;
                                        }
                                        if ui.button("Clear Log").clicked() {
                                            state.shared.lock().packets.clear();
                                        }
                                    });
                                    if let Some(err) = state.shared.lock().last_error.clone() {
                                        ui.add_space(4.0);
                                        ui.label(
                                            RichText::new(err)
                                                .font(FontId::monospace(10.0))
                                                .color(STATUS_DANGER),
                                        );
                                    }
                                });
                            });

                        ui.add_space(10.0);

                        // Middle card: Live Raw Packet Monitor
                        let log_h = ((available_h - 280.0).max(180.0)).min(420.0);
                        egui::Frame::NONE
                            .fill(BG_CARD)
                            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(egui::Margin::same(14))
                            .show(ui, |ui| {
                                ui.set_width(right_w - 28.0);
                                ui.set_min_height(log_h);
                                ui.vertical(|ui| {
                                    ui.label(
                                        RichText::new("LIVE RAW PACKETS (CHANGED BITS HIGHLIGHTED)")
                                            .font(FontId::monospace(10.5))
                                            .color(ACCENT_CYAN)
                                            .strong(),
                                    );
                                    ui.add_space(6.0);

                                    let packets: Vec<CapturedPacket> =
                                        state.shared.lock().packets.iter().cloned().collect();
                                    if packets.is_empty() {
                                        ui.label(
                                            RichText::new(if state.is_listening() {
                                                "Waiting for HID packets... press any button on the selected mouse."
                                            } else {
                                                "Select a vendor interface on the left and click Start Listening."
                                            })
                                            .font(FontId::proportional(11.0))
                                            .color(TEXT_MUTED),
                                        );
                                    } else {
                                        ScrollArea::vertical()
                                            .id_salt("vendor_hid_pkt_log")
                                            .max_height((log_h - 42.0).max(100.0))
                                            .auto_shrink([false, false])
                                            .show(ui, |ui| {
                                                ui.vertical(|ui| {
                                                    for pkt in &packets {
                                                        ui.horizontal(|ui| {
                                                            ui.label(
                                                                RichText::new(format!("#{:04}", pkt.seq))
                                                                    .font(FontId::monospace(10.0))
                                                                    .color(TEXT_MUTED),
                                                            );
                                                            let hex = pkt
                                                                .bytes
                                                                .iter()
                                                                .take(24)
                                                                .map(|b| format!("{b:02X}"))
                                                                .collect::<Vec<_>>()
                                                                .join(" ");
                                                            ui.label(
                                                                RichText::new(hex)
                                                                    .font(FontId::monospace(10.5))
                                                                    .color(if pkt.transitions.is_empty() {
                                                                        TEXT_SECONDARY
                                                                    } else {
                                                                        TEXT_PRIMARY
                                                                    }),
                                                            );
                                                            if !pkt.transitions.is_empty() {
                                                                let t_str = pkt
                                                                    .transitions
                                                                    .iter()
                                                                    .map(|(rid, idx, mask, down)| {
                                                                        format!(
                                                                            "{} RID:{:02X} [{}]&{:02X}",
                                                                            if *down { "▼" } else { "▲" },
                                                                            rid,
                                                                            idx,
                                                                            mask
                                                                        )
                                                                    })
                                                                    .collect::<Vec<_>>()
                                                                    .join(" ");
                                                                ui.label(
                                                                    RichText::new(t_str)
                                                                        .font(FontId::monospace(10.0))
                                                                        .color(STATUS_ACTIVE),
                                                                );
                                                            }
                                                        });
                                                    }
                                                });
                                            });
                                    }
                                });
                            });

                        ui.add_space(10.0);

                        // Bottom card: Saved Vendor HID Rules
                        egui::Frame::NONE
                            .fill(BG_CARD)
                            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(egui::Margin::same(14))
                            .show(ui, |ui| {
                                ui.set_width(right_w - 28.0);
                                ui.vertical(|ui| {
                                    ui.label(
                                        RichText::new(format!(
                                            "SAVED VENDOR BUTTON RULES ({})",
                                            state.rules.len()
                                        ))
                                        .font(FontId::monospace(10.5))
                                        .color(STATUS_ACTIVE)
                                        .strong(),
                                    );
                                    ui.add_space(6.0);
                                    if state.rules.is_empty() {
                                        ui.label(
                                            RichText::new(
                                                "No custom vendor HID rules yet. Click 'Capture Next Press' above to learn a button.",
                                            )
                                            .font(FontId::proportional(11.0))
                                            .color(TEXT_MUTED),
                                        );
                                    } else {
                                        let mut remove_idx = None;
                                        ScrollArea::vertical()
                                            .id_salt("vendor_hid_rules_list")
                                            .max_height(130.0)
                                            .auto_shrink([false, true])
                                            .show(ui, |ui| {
                                                ui.vertical(|ui| {
                                                    for (i, r) in state.rules.iter().enumerate() {
                                                        ui.horizontal(|ui| {
                                                            ui.label(
                                                                RichText::new(&r.vid_pid)
                                                                    .font(FontId::monospace(10.0))
                                                                    .color(ACCENT_CYAN),
                                                            );
                                                            ui.label(
                                                                RichText::new(r.summary())
                                                                    .font(FontId::monospace(10.0))
                                                                    .color(TEXT_SECONDARY),
                                                            );
                                                            ui.label(
                                                                RichText::new(format!("→ {}", r.btn_id))
                                                                    .font(FontId::monospace(10.5))
                                                                    .color(STATUS_ACTIVE)
                                                                    .strong(),
                                                            );
                                                            if ui.small_button("Remove").clicked() {
                                                                remove_idx = Some(i);
                                                            }
                                                        });
                                                    }
                                                });
                                            });
                                        if let Some(i) = remove_idx {
                                            state.rules.remove(i);
                                            state.save_rules();
                                        }
                                    }
                                });
                            });
                    },
                );
            });
        });

    go_back
}

#[allow(dead_code)]
fn _keep_theme_refs() {
    let _ = BORDER_BRIGHT;
}
