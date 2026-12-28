pub mod daemon;

use hidapi::{HidApi, HidDevice};
use std::time::{Duration, Instant};

pub use daemon::{
    start_hidpp_daemon, start_hidpp_daemon_with_resync, HidppCommand, HidppDaemonHandle,
    HidppStatus,
};

pub const LOGITECH_VID: u16 = 0x046D;
pub const HIDPP_USAGE_PAGE: u16 = 0xFF00;

pub const REPORT_ID_SHORT: u8 = 0x10;
pub const REPORT_ID_LONG: u8 = 0x11;
pub const LONG_REPORT_LEN: usize = 20;

pub const SW_ID: u8 = 0x0A;

// Well-known HID++ 2.0 feature IDs
pub const FEAT_ROOT: u16 = 0x0000;
pub const FEAT_FEATURE_SET: u16 = 0x0001;
pub const FEAT_DEVICE_NAME: u16 = 0x0005;
pub const FEAT_BATTERY_STATUS: u16 = 0x1000;
pub const FEAT_UNIFIED_BATTERY: u16 = 0x1004;
pub const FEAT_REPROG_CONTROLS_V4: u16 = 0x1B04;
pub const FEAT_ADJUSTABLE_DPI: u16 = 0x2201;
pub const FEAT_REPORT_RATE: u16 = 0x8060;
pub const FEAT_ONBOARD_PROFILES: u16 = 0x8100;
pub const FEAT_MOUSE_BUTTON_SPY: u16 = 0x8110;

#[derive(Debug, Clone)]
pub struct CidInfo {
    pub index: u8,
    pub cid: u16,
    pub tid: u16,
    pub flags: u8,
    pub flags2: u8,
    pub pos: u8,
    pub group: u8,
    pub gmask: u8,
}

impl CidInfo {
    pub fn is_mouse(&self) -> bool {
        (self.flags & 0x01) != 0
    }
    pub fn is_fkey(&self) -> bool {
        (self.flags & 0x02) != 0
    }
    pub fn is_hotkey(&self) -> bool {
        (self.flags & 0x04) != 0
    }
    pub fn is_reprog(&self) -> bool {
        (self.flags & 0x10) != 0
    }
    pub fn is_divertable(&self) -> bool {
        (self.flags & 0x20) != 0
    }
    pub fn is_persist_divert(&self) -> bool {
        (self.flags & 0x40) != 0
    }
    pub fn is_analytics(&self) -> bool {
        (self.flags & 0x80) != 0
    }
    pub fn is_raw_xy(&self) -> bool {
        (self.flags2 & 0x01) != 0
    }
    pub fn is_force_raw_xy(&self) -> bool {
        (self.flags2 & 0x02) != 0
    }

    pub fn flags_summary(&self) -> String {
        let mut out = Vec::new();
        if self.is_mouse() {
            out.push("mouse");
        }
        if self.is_fkey() {
            out.push("fkey");
        }
        if self.is_hotkey() {
            out.push("hotkey");
        }
        if self.is_reprog() {
            out.push("reprog");
        }
        if self.is_divertable() {
            out.push("DIVERT");
        }
        if self.is_persist_divert() {
            out.push("persist_divert");
        }
        if self.is_analytics() {
            out.push("analytics");
        }
        if self.is_raw_xy() {
            out.push("raw_xy");
        }
        if self.is_force_raw_xy() {
            out.push("force_raw_xy");
        }
        out.join(", ")
    }
}

#[derive(Debug, Clone)]
pub struct ProbedDevice {
    pub path: String,
    pub pid: u16,
    pub product_string: String,
    pub device_index: u8,
    pub proto_major: u8,
    pub proto_minor: u8,
    pub hidpp_name: Option<String>,
    pub battery: Option<(u8, u8)>, // (percent, status)
    pub features: Vec<(u16, &'static str, u8)>,
    pub all_features: Vec<(u8, u16, u8)>, // (idx, feature_id, feat_type)
    pub spy_button_count: Option<u8>,
    pub onboard_mode: Option<u8>,
    pub onboard_desc: Option<[u8; LONG_REPORT_LEN]>,
    pub cids: Vec<CidInfo>,
}

/// Send a 20-byte HID++ 2.0 long request and wait for the matching response.
pub fn hidpp_request(
    dev: &HidDevice,
    dev_idx: u8,
    feat_idx: u8,
    func: u8,
    params: &[u8],
    timeout: Duration,
) -> Option<[u8; LONG_REPORT_LEN]> {
    let mut pkt = [0u8; LONG_REPORT_LEN];
    pkt[0] = REPORT_ID_LONG;
    pkt[1] = dev_idx;
    pkt[2] = feat_idx;
    pkt[3] = ((func & 0x0F) << 4) | (SW_ID & 0x0F);
    for (i, &b) in params.iter().take(16).enumerate() {
        pkt[4 + i] = b;
    }

    if dev.write(&pkt).is_err() {
        return None;
    }

    let deadline = Instant::now() + timeout;
    let mut buf = [0u8; 64];
    while Instant::now() < deadline {
        let rem = deadline.saturating_duration_since(Instant::now());
        let wait_ms = rem.as_millis().clamp(1, 50) as i32;
        match dev.read_timeout(&mut buf, wait_ms) {
            Ok(n) if n >= 7 => {
                let rid = buf[0];
                if (rid == REPORT_ID_LONG || rid == REPORT_ID_SHORT) && buf[1] == dev_idx {
                    // HID++ 2.0 error reply
                    if buf[2] == 0xFF && buf[3] == feat_idx {
                        return None;
                    }
                    // HID++ 1.0 error reply
                    if buf[2] == 0x8F && buf[3] == feat_idx {
                        return None;
                    }
                    if buf[2] == feat_idx && buf[3] == pkt[3] {
                        let mut out = [0u8; LONG_REPORT_LEN];
                        let copy_len = n.min(LONG_REPORT_LEN);
                        out[..copy_len].copy_from_slice(&buf[..copy_len]);
                        return Some(out);
                    }
                }
            }
            Ok(_) => {}
            Err(_) => return None,
        }
    }
    None
}

pub fn ping_device(dev: &HidDevice, dev_idx: u8) -> Option<(u8, u8)> {
    let resp = hidpp_request(dev, dev_idx, 0x00, 0x01, &[0x00, 0x00, 0x5A], Duration::from_millis(250))?;
    if resp[6] == 0x5A {
        Some((resp[4], resp[5]))
    } else {
        None
    }
}

pub fn get_feature_index(dev: &HidDevice, dev_idx: u8, feature_id: u16) -> Option<u8> {
    let hi = ((feature_id >> 8) & 0xFF) as u8;
    let lo = (feature_id & 0xFF) as u8;
    let resp = hidpp_request(dev, dev_idx, 0x00, 0x00, &[hi, lo], Duration::from_millis(250))?;
    let idx = resp[4];
    if idx == 0 {
        None
    } else {
        Some(idx)
    }
}

pub fn get_device_name(dev: &HidDevice, dev_idx: u8, name_feat_idx: u8) -> Option<String> {
    let len_resp = hidpp_request(dev, dev_idx, name_feat_idx, 0x00, &[], Duration::from_millis(250))?;
    let total_len = len_resp[4] as usize;
    if total_len == 0 || total_len > 128 {
        return None;
    }
    let mut bytes = Vec::with_capacity(total_len);
    let mut offset = 0usize;
    while offset < total_len {
        let chunk = hidpp_request(
            dev,
            dev_idx,
            name_feat_idx,
            0x01,
            &[offset as u8],
            Duration::from_millis(250),
        )?;
        let take = (total_len - offset).min(16);
        bytes.extend_from_slice(&chunk[4..4 + take]);
        offset += take;
    }
    Some(String::from_utf8_lossy(&bytes).trim_end_matches('\0').to_string())
}

pub fn get_unified_battery(dev: &HidDevice, dev_idx: u8, feat_idx: u8) -> Option<(u8, u8)> {
    let resp = hidpp_request(dev, dev_idx, feat_idx, 0x01, &[], Duration::from_millis(250))?;
    Some((resp[4], resp[6]))
}

/// Enable or disable live `0x8110 MOUSE_BUTTON_SPY` notifications (RAM-only, zero flash writes).
pub fn set_mouse_button_spy(dev: &HidDevice, dev_idx: u8, spy_idx: u8, enable: bool) -> bool {
    let func = if enable { 0x01 } else { 0x02 };
    hidpp_request(dev, dev_idx, spy_idx, func, &[], Duration::from_millis(300)).is_some()
}

/// Read current `0x8100 ONBOARD_PROFILES` mode: `1` = Onboard, `2` = Host / Software.
pub fn get_onboard_mode(dev: &HidDevice, dev_idx: u8, onboard_idx: u8) -> Option<u8> {
    hidpp_request(dev, dev_idx, onboard_idx, 0x02, &[], Duration::from_millis(250)).map(|r| r[4])
}

/// Switch `0x8100 ONBOARD_PROFILES` mode in RAM only (`1` = Onboard, `2` = Host / Software).
/// Never writes to onboard flash memory.
pub fn set_onboard_mode(dev: &HidDevice, dev_idx: u8, onboard_idx: u8, mode: u8) -> bool {
    hidpp_request(dev, dev_idx, onboard_idx, 0x01, &[mode], Duration::from_millis(300)).is_some()
}

/// Read current & default sensor DPI via `0x2201 ADJUSTABLE_DPI` (`fn 0x02 getSensorDpi`).
/// Returns `(current_dpi, default_dpi)`.
pub fn get_sensor_dpi(
    dev: &HidDevice,
    dev_idx: u8,
    dpi_idx: u8,
    sensor_idx: u8,
) -> Option<(u16, u16)> {
    let r = hidpp_request(
        dev,
        dev_idx,
        dpi_idx,
        0x02,
        &[sensor_idx],
        Duration::from_millis(250),
    )?;
    let current = u16::from_be_bytes([r[5], r[6]]);
    let default_dpi = u16::from_be_bytes([r[7], r[8]]);
    Some((current, default_dpi))
}

/// Set live sensor DPI in RAM via `0x2201 ADJUSTABLE_DPI` (`fn 0x03 setSensorDpi`).
/// Never writes to onboard flash memory.
pub fn set_sensor_dpi(
    dev: &HidDevice,
    dev_idx: u8,
    dpi_idx: u8,
    sensor_idx: u8,
    dpi: u16,
) -> bool {
    let b = dpi.to_be_bytes();
    hidpp_request(
        dev,
        dev_idx,
        dpi_idx,
        0x03,
        &[sensor_idx, b[0], b[1]],
        Duration::from_millis(300),
    )
    .is_some()
}

/// Query sensor DPI range/list via `0x2201 ADJUSTABLE_DPI` (`fn 0x01 getSensorDpiList`).
pub fn get_sensor_dpi_list_raw(
    dev: &HidDevice,
    dev_idx: u8,
    dpi_idx: u8,
    sensor_idx: u8,
) -> Option<[u8; LONG_REPORT_LEN]> {
    hidpp_request(
        dev,
        dev_idx,
        dpi_idx,
        0x01,
        &[sensor_idx],
        Duration::from_millis(250),
    )
}

/// Activate / reload an onboard profile sector via `0x8100` `fn 0x03 setCurrentProfile`.
pub fn set_active_onboard_profile(
    dev: &HidDevice,
    dev_idx: u8,
    onboard_idx: u8,
    sector: u16,
) -> bool {
    let s = sector.to_be_bytes();
    hidpp_request(
        dev,
        dev_idx,
        onboard_idx,
        0x03,
        &[s[0], s[1]],
        Duration::from_millis(300),
    )
    .is_some()
}

/// Standard CRC-16/CCITT-FALSE used by Logitech `0x8100 ONBOARD_PROFILES` sectors.
pub fn crc16_ccitt(data: &[u8]) -> u16 {
    let mut crc: u16 = 0xFFFF;
    for &byte in data {
        crc ^= (byte as u16) << 8;
        for _ in 0..8 {
            if (crc & 0x8000) != 0 {
                crc = (crc << 1) ^ 0x1021;
            } else {
                crc <<= 1;
            }
        }
    }
    crc
}

/// Read the active onboard profile slot index via `0x8100` `fn 0x04 getCurrentProfile`.
/// Returns `(sector_hi, sector_lo)` (typically `0x00, 0x01..=0x05`).
pub fn get_active_onboard_profile(dev: &HidDevice, dev_idx: u8, onboard_idx: u8) -> Option<(u8, u8)> {
    let r = hidpp_request(dev, dev_idx, onboard_idx, 0x04, &[], Duration::from_millis(300))?;
    Some((r[4], r[5]))
}

/// Read 16 bytes from `0x8100` onboard memory via `fn 0x05 memoryRead(sector_hi, sector_lo, offset_hi, offset_lo)`.
/// Strictly read-only.
pub fn read_onboard_memory_16(
    dev: &HidDevice,
    dev_idx: u8,
    onboard_idx: u8,
    sector: u16,
    offset: u16,
) -> Option<[u8; 16]> {
    let s = sector.to_be_bytes();
    let o = offset.to_be_bytes();
    let r = hidpp_request(
        dev,
        dev_idx,
        onboard_idx,
        0x05,
        &[s[0], s[1], o[0], o[1]],
        Duration::from_millis(300),
    )?;
    let mut out = [0u8; 16];
    out.copy_from_slice(&r[4..20]);
    Some(out)
}

/// Decode a 4-byte Logitech `0x8100` onboard button binding entry into a human-readable label.
/// Special codes verified live against Logitech G HUB / OMM on G502 X PLUS (`PID=0xC547`).
pub fn decode_onboard_button_4b(b: [u8; 4]) -> String {
    match b[0] {
        // Mouse button bitmask: [0x80, 0x01, mask_hi, mask_lo]
        0x80 => match b[1] {
            0x01 => {
                let mask = u16::from_be_bytes([b[2], b[3]]);
                match mask {
                    0x0001 => "Primary Click (Mouse 1)".to_string(),
                    0x0002 => "Secondary Click (Mouse 2)".to_string(),
                    0x0004 => "Middle Click (Mouse 3)".to_string(),
                    0x0008 => "Back Button Click (Mouse 4)".to_string(),
                    0x0010 => "Forward Button Click (Mouse 5)".to_string(),
                    _ => format!("Mouse 0x{mask:04X}"),
                }
            }
            // Keyboard keystroke: [0x80, 0x02, modifiers, hid_usage]
            0x02 => {
                let mods = b[2];
                let usage = b[3];
                let mut parts = Vec::new();
                if (mods & 0x01) != 0 { parts.push("Ctrl"); }
                if (mods & 0x02) != 0 { parts.push("Shift"); }
                if (mods & 0x04) != 0 { parts.push("Alt"); }
                if (mods & 0x08) != 0 { parts.push("Win"); }
                if (mods & 0x10) != 0 { parts.push("Right Ctrl"); }
                if (mods & 0x20) != 0 { parts.push("Right Shift"); }
                if (mods & 0x40) != 0 { parts.push("Right Alt"); }
                if (mods & 0x80) != 0 { parts.push("Right Win"); }
                if usage == 0 {
                    if parts.is_empty() {
                        "None".to_string()
                    } else {
                        parts.join("+")
                    }
                } else {
                    let key_name = hid_usage_to_name(usage);
                    if parts.is_empty() {
                        key_name
                    } else {
                        format!("{}+{}", parts.join("+"), key_name)
                    }
                }
            }
            // Consumer / Media key: [0x80, 0x03, hi, lo]
            0x03 => {
                let code = u16::from_be_bytes([b[2], b[3]]);
                match code {
                    0x00E9 => "Volume Up".to_string(),
                    0x00EA => "Volume Down".to_string(),
                    0x00E2 => "Mute".to_string(),
                    0x00CD => "Play / Pause".to_string(),
                    0x00B5 => "Next Track".to_string(),
                    0x00B6 => "Prev Track".to_string(),
                    _ => format!("Media 0x{code:04X}"),
                }
            }
            other => format!("HID[{other:02X} {:02X} {:02X}]", b[2], b[3]),
        },
        // Special / Onboard action: [0x90, action_code, ...]
        0x90 => match b[1] {
            0x01 => "Tilt Left".to_string(),
            0x02 => "Tilt Right".to_string(),
            0x03 => "Next DPI".to_string(),
            0x04 => "Previous DPI".to_string(),
            0x05 => "Cycle DPI".to_string(),
            0x06 => "Default DPI".to_string(),
            0x07 => "DPI Shift".to_string(),
            0x08 => "Cycle Profiles".to_string(),
            0x09 => "G-Shift".to_string(),
            0x0A => "Cycle Profiles".to_string(),
            0x0B => "G-Shift".to_string(),
            0x0F => "Disabled".to_string(),
            other => format!("Special 0x{other:02X}"),
        },
        // Macro pointer
        0x00..=0x7F if b != [0x00, 0x00, 0x00, 0x00] => {
            format!("Macro({:02X} {:02X} {:02X} {:02X})", b[0], b[1], b[2], b[3])
        }
        0xFF => "Disabled".to_string(),
        _ => format!("Raw({:02X} {:02X} {:02X} {:02X})", b[0], b[1], b[2], b[3]),
    }
}

/// Physical button labels in `0x8100` onboard profile order (`1..=11`).
pub const ONBOARD_BUTTON_LABELS: [&str; 11] = [
    "Primary (M1)",
    "Secondary (M2)",
    "Wheel Click (M3)",
    "Back (G4)",
    "DPI Shift (Sniper)",
    "Forward (G5)",
    "Tilt Left",
    "Tilt Right",
    "G9 (Cycle)",
    "G8 (DPI Up)",
    "G7 (DPI Down)",
];

/// Factory default button assignments for Logitech G502 X / G502 X PLUS (`1..=11`).
pub const ONBOARD_DEFAULT_BUTTONS: [[u8; 4]; 11] = [
    [0x80, 0x01, 0x00, 0x01], // 1: Primary (M1)
    [0x80, 0x01, 0x00, 0x02], // 2: Secondary (M2)
    [0x80, 0x01, 0x00, 0x04], // 3: Wheel Click (M3)
    [0x80, 0x01, 0x00, 0x08], // 4: Back (G4)
    [0x90, 0x07, 0x00, 0x00], // 5: DPI Shift (Sniper)
    [0x80, 0x01, 0x00, 0x10], // 6: Forward (G5)
    [0x90, 0x01, 0x00, 0x00], // 7: Tilt Left
    [0x90, 0x02, 0x00, 0x00], // 8: Tilt Right
    [0x90, 0x0A, 0x00, 0x00], // 9: G9 (Cycle Profiles)
    [0x90, 0x03, 0x00, 0x00], // 10: G8 (Next DPI)
    [0x90, 0x04, 0x00, 0x00], // 11: G7 (Previous DPI)
];

/// Categorized onboard button remap options supported directly by Logitech `0x8100` flash memory.
pub const ONBOARD_PRESET_GROUPS: &[(&str, &[(&str, [u8; 4])])] = &[
    (
        "MOUSE & ONBOARD",
        &[
            ("Primary Click (Mouse 1)", [0x80, 0x01, 0x00, 0x01]),
            ("Secondary Click (Mouse 2)", [0x80, 0x01, 0x00, 0x02]),
            ("Middle Click (Mouse 3)", [0x80, 0x01, 0x00, 0x04]),
            ("Back Button Click (Mouse 4)", [0x80, 0x01, 0x00, 0x08]),
            ("Forward Button Click (Mouse 5)", [0x80, 0x01, 0x00, 0x10]),
            ("Tilt Left", [0x90, 0x01, 0x00, 0x00]),
            ("Tilt Right", [0x90, 0x02, 0x00, 0x00]),
            ("Next DPI", [0x90, 0x03, 0x00, 0x00]),
            ("Previous DPI", [0x90, 0x04, 0x00, 0x00]),
            ("Cycle DPI", [0x90, 0x05, 0x00, 0x00]),
            ("Default DPI", [0x90, 0x06, 0x00, 0x00]),
            ("DPI Shift", [0x90, 0x07, 0x00, 0x00]),
            ("Cycle Profiles", [0x90, 0x0A, 0x00, 0x00]),
            ("G-Shift", [0x90, 0x0B, 0x00, 0x00]),
            ("Disabled", [0x90, 0x0F, 0x00, 0x00]),
        ],
    ),
    (
        "MEDIA & VOLUME",
        &[
            ("Volume Up", [0x80, 0x03, 0x00, 0xE9]),
            ("Volume Down", [0x80, 0x03, 0x00, 0xEA]),
            ("Mute", [0x80, 0x03, 0x00, 0xE2]),
            ("Play / Pause", [0x80, 0x03, 0x00, 0xCD]),
            ("Next Track", [0x80, 0x03, 0x00, 0xB5]),
            ("Prev Track", [0x80, 0x03, 0x00, 0xB6]),
        ],
    ),
    (
        "VIRTUAL F-KEYS (F13–F24)",
        &[
            ("F13", [0x80, 0x02, 0x00, 0x68]),
            ("F14", [0x80, 0x02, 0x00, 0x69]),
            ("F15", [0x80, 0x02, 0x00, 0x6A]),
            ("F16", [0x80, 0x02, 0x00, 0x6B]),
            ("F17", [0x80, 0x02, 0x00, 0x6C]),
            ("F18", [0x80, 0x02, 0x00, 0x6D]),
            ("F19", [0x80, 0x02, 0x00, 0x6E]),
            ("F20", [0x80, 0x02, 0x00, 0x6F]),
            ("F21", [0x80, 0x02, 0x00, 0x70]),
            ("F22", [0x80, 0x02, 0x00, 0x71]),
            ("F23", [0x80, 0x02, 0x00, 0x72]),
            ("F24", [0x80, 0x02, 0x00, 0x73]),
        ],
    ),
    (
        "FUNCTION KEYS (F1–F12)",
        &[
            ("F1", [0x80, 0x02, 0x00, 0x3A]),
            ("F2", [0x80, 0x02, 0x00, 0x3B]),
            ("F3", [0x80, 0x02, 0x00, 0x3C]),
            ("F4", [0x80, 0x02, 0x00, 0x3D]),
            ("F5", [0x80, 0x02, 0x00, 0x3E]),
            ("F6", [0x80, 0x02, 0x00, 0x3F]),
            ("F7", [0x80, 0x02, 0x00, 0x40]),
            ("F8", [0x80, 0x02, 0x00, 0x41]),
            ("F9", [0x80, 0x02, 0x00, 0x42]),
            ("F10", [0x80, 0x02, 0x00, 0x43]),
            ("F11", [0x80, 0x02, 0x00, 0x44]),
            ("F12", [0x80, 0x02, 0x00, 0x45]),
        ],
    ),
    (
        "NAVIGATION & SYSTEM",
        &[
            ("Enter", [0x80, 0x02, 0x00, 0x28]),
            ("Esc", [0x80, 0x02, 0x00, 0x29]),
            ("Backspace", [0x80, 0x02, 0x00, 0x2A]),
            ("Tab", [0x80, 0x02, 0x00, 0x2B]),
            ("Space", [0x80, 0x02, 0x00, 0x2C]),
            ("Insert", [0x80, 0x02, 0x00, 0x49]),
            ("Delete", [0x80, 0x02, 0x00, 0x4C]),
            ("Home", [0x80, 0x02, 0x00, 0x4A]),
            ("End", [0x80, 0x02, 0x00, 0x4D]),
            ("Page Up", [0x80, 0x02, 0x00, 0x4B]),
            ("Page Down", [0x80, 0x02, 0x00, 0x4E]),
            ("Up Arrow", [0x80, 0x02, 0x00, 0x52]),
            ("Down Arrow", [0x80, 0x02, 0x00, 0x51]),
            ("Left Arrow", [0x80, 0x02, 0x00, 0x50]),
            ("Right Arrow", [0x80, 0x02, 0x00, 0x4F]),
            ("Print Screen", [0x80, 0x02, 0x00, 0x46]),
            ("Scroll Lock", [0x80, 0x02, 0x00, 0x47]),
            ("Pause / Break", [0x80, 0x02, 0x00, 0x48]),
            ("Num Lock", [0x80, 0x02, 0x00, 0x53]),
            ("Caps Lock", [0x80, 0x02, 0x00, 0x39]),
        ],
    ),
    (
        "MODIFIERS",
        &[
            ("Ctrl", [0x80, 0x02, 0x01, 0x00]),
            ("Shift", [0x80, 0x02, 0x02, 0x00]),
            ("Alt", [0x80, 0x02, 0x04, 0x00]),
            ("Win", [0x80, 0x02, 0x08, 0x00]),
            ("Right Ctrl", [0x80, 0x02, 0x10, 0x00]),
            ("Right Shift", [0x80, 0x02, 0x20, 0x00]),
            ("Right Alt", [0x80, 0x02, 0x40, 0x00]),
            ("Right Win", [0x80, 0x02, 0x80, 0x00]),
        ],
    ),
    (
        "LETTERS (A–Z)",
        &[
            ("A", [0x80, 0x02, 0x00, 0x04]),
            ("B", [0x80, 0x02, 0x00, 0x05]),
            ("C", [0x80, 0x02, 0x00, 0x06]),
            ("D", [0x80, 0x02, 0x00, 0x07]),
            ("E", [0x80, 0x02, 0x00, 0x08]),
            ("F", [0x80, 0x02, 0x00, 0x09]),
            ("G", [0x80, 0x02, 0x00, 0x0A]),
            ("H", [0x80, 0x02, 0x00, 0x0B]),
            ("I", [0x80, 0x02, 0x00, 0x0C]),
            ("J", [0x80, 0x02, 0x00, 0x0D]),
            ("K", [0x80, 0x02, 0x00, 0x0E]),
            ("L", [0x80, 0x02, 0x00, 0x0F]),
            ("M", [0x80, 0x02, 0x00, 0x10]),
            ("N", [0x80, 0x02, 0x00, 0x11]),
            ("O", [0x80, 0x02, 0x00, 0x12]),
            ("P", [0x80, 0x02, 0x00, 0x13]),
            ("Q", [0x80, 0x02, 0x00, 0x14]),
            ("R", [0x80, 0x02, 0x00, 0x15]),
            ("S", [0x80, 0x02, 0x00, 0x16]),
            ("T", [0x80, 0x02, 0x00, 0x17]),
            ("U", [0x80, 0x02, 0x00, 0x18]),
            ("V", [0x80, 0x02, 0x00, 0x19]),
            ("W", [0x80, 0x02, 0x00, 0x1A]),
            ("X", [0x80, 0x02, 0x00, 0x1B]),
            ("Y", [0x80, 0x02, 0x00, 0x1C]),
            ("Z", [0x80, 0x02, 0x00, 0x1D]),
        ],
    ),
    (
        "NUMBERS & SYMBOLS",
        &[
            ("1", [0x80, 0x02, 0x00, 0x1E]),
            ("2", [0x80, 0x02, 0x00, 0x1F]),
            ("3", [0x80, 0x02, 0x00, 0x20]),
            ("4", [0x80, 0x02, 0x00, 0x21]),
            ("5", [0x80, 0x02, 0x00, 0x22]),
            ("6", [0x80, 0x02, 0x00, 0x23]),
            ("7", [0x80, 0x02, 0x00, 0x24]),
            ("8", [0x80, 0x02, 0x00, 0x25]),
            ("9", [0x80, 0x02, 0x00, 0x26]),
            ("0", [0x80, 0x02, 0x00, 0x27]),
            ("-", [0x80, 0x02, 0x00, 0x2D]),
            ("=", [0x80, 0x02, 0x00, 0x2E]),
            ("[", [0x80, 0x02, 0x00, 0x2F]),
            ("]", [0x80, 0x02, 0x00, 0x30]),
            ("\\", [0x80, 0x02, 0x00, 0x31]),
            (";", [0x80, 0x02, 0x00, 0x33]),
            ("'", [0x80, 0x02, 0x00, 0x34]),
            ("`", [0x80, 0x02, 0x00, 0x35]),
            (",", [0x80, 0x02, 0x00, 0x36]),
            (".", [0x80, 0x02, 0x00, 0x37]),
            ("/", [0x80, 0x02, 0x00, 0x38]),
        ],
    ),
];

/// Simple onboard button remap options supported directly by Logitech `0x8100` flash memory.
pub const ONBOARD_PRESETS: &[(&str, [u8; 4])] = &[
    ("Primary Click (Mouse 1)", [0x80, 0x01, 0x00, 0x01]),
    ("Secondary Click (Mouse 2)", [0x80, 0x01, 0x00, 0x02]),
    ("Middle Click (Mouse 3)", [0x80, 0x01, 0x00, 0x04]),
    ("Back Button Click (Mouse 4)", [0x80, 0x01, 0x00, 0x08]),
    ("Forward Button Click (Mouse 5)", [0x80, 0x01, 0x00, 0x10]),
    ("Tilt Left", [0x90, 0x01, 0x00, 0x00]),
    ("Tilt Right", [0x90, 0x02, 0x00, 0x00]),
    ("Next DPI", [0x90, 0x03, 0x00, 0x00]),
    ("Previous DPI", [0x90, 0x04, 0x00, 0x00]),
    ("Cycle DPI", [0x90, 0x05, 0x00, 0x00]),
    ("Default DPI", [0x90, 0x06, 0x00, 0x00]),
    ("DPI Shift", [0x90, 0x07, 0x00, 0x00]),
    ("Cycle Profiles", [0x90, 0x0A, 0x00, 0x00]),
    ("G-Shift", [0x90, 0x0B, 0x00, 0x00]),
    ("Volume Up", [0x80, 0x03, 0x00, 0xE9]),
    ("Volume Down", [0x80, 0x03, 0x00, 0xEA]),
    ("Mute", [0x80, 0x03, 0x00, 0xE2]),
    ("Play / Pause", [0x80, 0x03, 0x00, 0xCD]),
    ("F13", [0x80, 0x02, 0x00, 0x68]),
    ("F14", [0x80, 0x02, 0x00, 0x69]),
    ("F15", [0x80, 0x02, 0x00, 0x6A]),
    ("F16", [0x80, 0x02, 0x00, 0x6B]),
    ("F17", [0x80, 0x02, 0x00, 0x6C]),
    ("F18", [0x80, 0x02, 0x00, 0x6D]),
    ("F19", [0x80, 0x02, 0x00, 0x6E]),
    ("F20", [0x80, 0x02, 0x00, 0x6F]),
    ("F21", [0x80, 0x02, 0x00, 0x70]),
    ("F22", [0x80, 0x02, 0x00, 0x71]),
    ("F23", [0x80, 0x02, 0x00, 0x72]),
    ("F24", [0x80, 0x02, 0x00, 0x73]),
    ("Disabled", [0x90, 0x0F, 0x00, 0x00]),
];

pub const ONBOARD_SECTOR_SIZE: usize = 255;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OnboardDirectoryEntry {
    pub slot: u8,
    pub sector: u16,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OnboardProfileSnapshot {
    pub slot: u8,
    pub sector: u16,
    pub enabled: bool,
    pub report_rate_raw: u8,
    pub default_dpi_idx: u8,
    pub shift_dpi_idx: u8,
    pub dpi_stages: [u16; 5],
    pub buttons: [[u8; 4]; 11],
    pub raw_sector: [u8; ONBOARD_SECTOR_SIZE],
}

impl OnboardProfileSnapshot {
    pub fn from_raw(slot: u8, sector: u16, enabled: bool, raw: [u8; ONBOARD_SECTOR_SIZE]) -> Self {
        let mut dpi_stages = [800u16; 5];
        for i in 0..5 {
            let off = 3 + i * 2;
            let v = u16::from_le_bytes([raw[off], raw[off + 1]]);
            if v > 0 && v != 0xFFFF {
                dpi_stages[i] = v;
            }
        }
        let mut buttons = [[0u8; 4]; 11];
        for i in 0..11 {
            let off = 0x20 + i * 4;
            buttons[i].copy_from_slice(&raw[off..off + 4]);
        }
        Self {
            slot,
            sector,
            enabled,
            report_rate_raw: raw[0],
            default_dpi_idx: raw[1].min(4),
            shift_dpi_idx: raw[2].min(4),
            dpi_stages,
            buttons,
            raw_sector: raw,
        }
    }

    pub fn to_sector_bytes(&self) -> [u8; ONBOARD_SECTOR_SIZE] {
        let mut out = self.raw_sector;
        out[0] = self.report_rate_raw;
        out[1] = self.default_dpi_idx.min(4);
        out[2] = self.shift_dpi_idx.min(4);
        for i in 0..5 {
            let off = 3 + i * 2;
            let b = self.dpi_stages[i].to_le_bytes();
            out[off] = b[0];
            out[off + 1] = b[1];
        }
        for i in 0..11 {
            let off = 0x20 + i * 4;
            out[off..off + 4].copy_from_slice(&self.buttons[i]);
        }
        let crc = crc16_ccitt(&out[..ONBOARD_SECTOR_SIZE - 2]);
        let cb = crc.to_be_bytes();
        out[ONBOARD_SECTOR_SIZE - 2] = cb[0];
        out[ONBOARD_SECTOR_SIZE - 1] = cb[1];
        out
    }
}

/// Read the `0x8100` profile directory from Sector `0x0000`.
pub fn read_onboard_directory(
    dev: &HidDevice,
    dev_idx: u8,
    onboard_idx: u8,
) -> Vec<OnboardDirectoryEntry> {
    let mut raw = [0u8; 32];
    let Some(c0) = read_onboard_memory_16(dev, dev_idx, onboard_idx, 0, 0) else {
        return Vec::new();
    };
    let Some(c1) = read_onboard_memory_16(dev, dev_idx, onboard_idx, 0, 16) else {
        return Vec::new();
    };
    raw[..16].copy_from_slice(&c0);
    raw[16..32].copy_from_slice(&c1);
    let mut out = Vec::new();
    for i in 0..5usize {
        let off = i * 4;
        let sector = u16::from_be_bytes([raw[off], raw[off + 1]]);
        if sector == 0xFFFF || sector == 0 {
            continue;
        }
        out.push(OnboardDirectoryEntry {
            slot: (i + 1) as u8,
            sector,
            enabled: raw[off + 2] != 0,
        });
    }
    out
}

/// Read a full 255-byte `0x8100` onboard profile sector (strictly read-only).
pub fn read_onboard_profile(
    dev: &HidDevice,
    dev_idx: u8,
    onboard_idx: u8,
    entry: &OnboardDirectoryEntry,
) -> Option<OnboardProfileSnapshot> {
    let mut raw = [0u8; ONBOARD_SECTOR_SIZE];
    for off in (0..240u16).step_by(16) {
        let chunk = read_onboard_memory_16(dev, dev_idx, onboard_idx, entry.sector, off)?;
        raw[off as usize..off as usize + 16].copy_from_slice(&chunk);
    }
    // Last 15 bytes (240..255) — read 16 bytes starting at 239 (239..255)
    let tail = read_onboard_memory_16(dev, dev_idx, onboard_idx, entry.sector, 239)?;
    raw[239..255].copy_from_slice(&tail);
    Some(OnboardProfileSnapshot::from_raw(
        entry.slot,
        entry.sector,
        entry.enabled,
        raw,
    ))
}

/// Write a full 255-byte `0x8100` onboard profile sector with CRC-16/CCITT checksum.
/// Called ONLY when the user explicitly clicks **Save to Mouse**.
pub fn write_onboard_profile_sector(
    dev: &HidDevice,
    dev_idx: u8,
    onboard_idx: u8,
    sector: u16,
    data: &[u8; ONBOARD_SECTOR_SIZE],
) -> Result<(), String> {
    let s = sector.to_be_bytes();
    let len = (ONBOARD_SECTOR_SIZE as u16).to_be_bytes();
    if hidpp_request(
        dev,
        dev_idx,
        onboard_idx,
        0x06,
        &[s[0], s[1], 0x00, 0x00, len[0], len[1]],
        Duration::from_millis(500),
    )
    .is_none()
    {
        return Err("Failed to initialize onboard memory write (fn 0x06)".to_string());
    }

    let mut off = 0usize;
    while off < ONBOARD_SECTOR_SIZE {
        let mut chunk = [0u8; 16];
        let take = (ONBOARD_SECTOR_SIZE - off).min(16);
        chunk[..take].copy_from_slice(&data[off..off + take]);
        if hidpp_request(
            dev,
            dev_idx,
            onboard_idx,
            0x07,
            &chunk,
            Duration::from_millis(500),
        )
        .is_none()
        {
            return Err(format!("Failed writing onboard memory at offset +0x{off:02X}"));
        }
        off += 16;
    }

    if hidpp_request(dev, dev_idx, onboard_idx, 0x08, &[], Duration::from_millis(800)).is_none() {
        return Err("Failed to commit onboard memory write (fn 0x08)".to_string());
    }
    Ok(())
}

fn hid_usage_to_name(usage: u8) -> String {
    match usage {
        0x04..=0x1D => ((b'A' + (usage - 0x04)) as char).to_string(),
        0x1E..=0x26 => ((b'1' + (usage - 0x1E)) as char).to_string(),
        0x27 => "0".to_string(),
        0x28 => "Enter".to_string(),
        0x29 => "Esc".to_string(),
        0x2A => "Backspace".to_string(),
        0x2B => "Tab".to_string(),
        0x2C => "Space".to_string(),
        0x2D => "-".to_string(),
        0x2E => "=".to_string(),
        0x2F => "[".to_string(),
        0x30 => "]".to_string(),
        0x31 => "\\".to_string(),
        0x33 => ";".to_string(),
        0x34 => "'".to_string(),
        0x35 => "`".to_string(),
        0x36 => ",".to_string(),
        0x37 => ".".to_string(),
        0x38 => "/".to_string(),
        0x39 => "Caps Lock".to_string(),
        0x3A..=0x45 => format!("F{}", usage - 0x39),
        0x46 => "Print Screen".to_string(),
        0x47 => "Scroll Lock".to_string(),
        0x48 => "Pause".to_string(),
        0x49 => "Insert".to_string(),
        0x4A => "Home".to_string(),
        0x4B => "Page Up".to_string(),
        0x4C => "Delete".to_string(),
        0x4D => "End".to_string(),
        0x4E => "Page Down".to_string(),
        0x4F => "Right".to_string(),
        0x50 => "Left".to_string(),
        0x51 => "Down".to_string(),
        0x52 => "Up".to_string(),
        0x53 => "Num Lock".to_string(),
        0x68..=0x73 => format!("F{}", usage - 0x5B), // 0x68 = F13 .. 0x73 = F24
        other => format!("HID:0x{other:02X}"),
    }
}

/// Verified live on Logitech G502 X PLUS (`PID=0xC547`) via `0x8110 MOUSE_BUTTON_SPY`.
pub fn g502_spy_bit_to_button(bit: u8) -> Option<&'static str> {
    match bit {
        0 => Some("LeftClick"),
        1 => Some("RightClick"),
        2 => Some("Middle"),
        3 => Some("Back"),
        4 => Some("DpiShift"),
        5 => Some("Forward"),
        6 => Some("TiltLeft"),
        7 => Some("TiltRight"),
        8 => Some("ProfileCycle"),
        9 => Some("G8"),
        10 => Some("G7"),
        _ => None,
    }
}

/// Diff two 16-bit `0x8110` spy masks into `(btn_id, is_down)` transitions.
pub fn diff_spy_mask(prev: u16, curr: u16) -> Vec<(&'static str, bool)> {
    let changed = prev ^ curr;
    if changed == 0 {
        return Vec::new();
    }
    let mut out = Vec::new();
    for bit in 0..16u8 {
        let mask = 1u16 << bit;
        if (changed & mask) != 0 {
            if let Some(btn_id) = g502_spy_bit_to_button(bit) {
                out.push((btn_id, (curr & mask) != 0));
            }
        }
    }
    out
}

pub fn get_all_features(dev: &HidDevice, dev_idx: u8, feat_set_idx: u8) -> Vec<(u8, u16, u8)> {
    let Some(cnt_resp) = hidpp_request(dev, dev_idx, feat_set_idx, 0x00, &[], Duration::from_millis(250))
    else {
        return Vec::new();
    };
    let count = cnt_resp[4];
    let mut out = Vec::with_capacity(count as usize);
    for i in 1..=count {
        if let Some(r) = hidpp_request(dev, dev_idx, feat_set_idx, 0x01, &[i], Duration::from_millis(250)) {
            let fid = u16::from_be_bytes([r[4], r[5]]);
            let ftype = r[6];
            out.push((i, fid, ftype));
        }
    }
    out
}

pub fn get_reprog_cids(dev: &HidDevice, dev_idx: u8, feat_idx: u8) -> Vec<CidInfo> {
    let Some(count_resp) = hidpp_request(dev, dev_idx, feat_idx, 0x00, &[], Duration::from_millis(300))
    else {
        return Vec::new();
    };
    let count = count_resp[4];
    let mut out = Vec::with_capacity(count as usize);
    for i in 0..count {
        if let Some(r) = hidpp_request(dev, dev_idx, feat_idx, 0x01, &[i], Duration::from_millis(250)) {
            let cid = u16::from_be_bytes([r[4], r[5]]);
            let tid = u16::from_be_bytes([r[6], r[7]]);
            out.push(CidInfo {
                index: i,
                cid,
                tid,
                flags: r[8],
                pos: r[9],
                group: r[10],
                gmask: r[11],
                flags2: r[12],
            });
        }
    }
    out
}

pub fn probe_all_logitech() -> Result<(Vec<String>, Vec<ProbedDevice>), String> {
    let api = HidApi::new().map_err(|e| format!("HidApi::new failed: {e}"))?;
    let mut interface_lines = Vec::new();
    let mut probed = Vec::new();

    let tracked_features: &[(u16, &str)] = &[
        (FEAT_FEATURE_SET, "FEATURE_SET"),
        (FEAT_DEVICE_NAME, "DEVICE_NAME"),
        (FEAT_BATTERY_STATUS, "BATTERY_STATUS"),
        (FEAT_UNIFIED_BATTERY, "UNIFIED_BATTERY"),
        (FEAT_REPROG_CONTROLS_V4, "REPROG_CONTROLS_V4"),
        (FEAT_ADJUSTABLE_DPI, "ADJUSTABLE_DPI"),
        (FEAT_REPORT_RATE, "REPORT_RATE"),
        (FEAT_ONBOARD_PROFILES, "ONBOARD_PROFILES"),
        (FEAT_MOUSE_BUTTON_SPY, "MOUSE_BUTTON_SPY"),
    ];

    for info in api.device_list() {
        if info.vendor_id() != LOGITECH_VID {
            continue;
        }
        let pid = info.product_id();
        let up = info.usage_page();
        let u = info.usage();
        let iface = info.interface_number();
        let prod = info.product_string().unwrap_or("(no name)").to_string();
        let path_str = info.path().to_string_lossy().into_owned();
        interface_lines.push(format!(
            "VID=046D PID={pid:04X} usage_page=0x{up:04X} usage=0x{u:04X} iface={iface} product=\"{prod}\""
        ));

        // Only open vendor-specific HID++ interfaces (0xFF00, usage 0x0002 long report first)
        if up != HIDPP_USAGE_PAGE || u != 0x0002 {
            continue;
        }
        let Ok(dev) = api.open_path(info.path()) else {
            continue;
        };

        // Try direct USB (0xFF) and wireless receiver slots (0x01..=0x06)
        for dev_idx in [0xFFu8, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06] {
            let Some((maj, min)) = ping_device(&dev, dev_idx) else {
                continue;
            };
            let mut features = Vec::new();
            let mut fset_idx = None;
            let mut name_idx = None;
            let mut batt_idx = None;
            let mut reprog_idx = None;
            let mut spy_idx = None;
            let mut onboard_idx = None;
            for &(fid, fname) in tracked_features {
                if let Some(fidx) = get_feature_index(&dev, dev_idx, fid) {
                    features.push((fid, fname, fidx));
                    if fid == FEAT_FEATURE_SET {
                        fset_idx = Some(fidx);
                    } else if fid == FEAT_DEVICE_NAME {
                        name_idx = Some(fidx);
                    } else if fid == FEAT_UNIFIED_BATTERY {
                        batt_idx = Some(fidx);
                    } else if fid == FEAT_REPROG_CONTROLS_V4 {
                        reprog_idx = Some(fidx);
                    } else if fid == FEAT_MOUSE_BUTTON_SPY {
                        spy_idx = Some(fidx);
                    } else if fid == FEAT_ONBOARD_PROFILES {
                        onboard_idx = Some(fidx);
                    }
                }
            }
            let all_features = fset_idx
                .map(|fi| get_all_features(&dev, dev_idx, fi))
                .unwrap_or_default();
            let spy_button_count = spy_idx.and_then(|fi| {
                hidpp_request(&dev, dev_idx, fi, 0x00, &[], Duration::from_millis(250)).map(|r| r[4])
            });
            let onboard_mode = onboard_idx.and_then(|fi| {
                hidpp_request(&dev, dev_idx, fi, 0x02, &[], Duration::from_millis(250)).map(|r| r[4])
            });
            let onboard_desc = onboard_idx.and_then(|fi| {
                hidpp_request(&dev, dev_idx, fi, 0x00, &[], Duration::from_millis(250))
            });
            let hidpp_name = name_idx.and_then(|fi| get_device_name(&dev, dev_idx, fi));
            let battery = batt_idx.and_then(|fi| get_unified_battery(&dev, dev_idx, fi));
            let cids = reprog_idx
                .map(|fi| get_reprog_cids(&dev, dev_idx, fi))
                .unwrap_or_default();

            probed.push(ProbedDevice {
                path: path_str.clone(),
                pid,
                product_string: prod.clone(),
                device_index: dev_idx,
                proto_major: maj,
                proto_minor: min,
                hidpp_name,
                battery,
                features,
                all_features,
                spy_button_count,
                onboard_mode,
                onboard_desc,
                cids,
            });
        }
    }

    Ok((interface_lines, probed))
}

pub fn known_cid_name(cid: u16) -> &'static str {
    match cid {
        0x0050 => "Left Button (M1)",
        0x0051 => "Right Button (M2)",
        0x0052 => "Middle Button (M3)",
        0x0053 => "Back Button (G4)",
        0x0056 => "Forward Button (G5)",
        0x005B => "Wheel Tilt Left",
        0x005D => "Wheel Tilt Right",
        0x00C3 => "Gesture / DPI Shift",
        0x00C4 => "Smart Shift / Wheel Mode",
        0x00D0 => "Scroll Up",
        0x00D1 => "Scroll Down",
        0x00D7 => "DPI / Mode Shift",
        0x00FC => "DPI Down (G7)",
        0x00FD => "DPI Up (G8)",
        0x00FE => "DPI Cycle / Onboard",
        0x0100 => "Profile Cycle (G9)",
        0x01A0..=0x01AF => "Extra G-Key",
        _ => "Unknown / Model-Specific",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn g502_spy_mapping_covers_all_11_buttons() {
        let expected = [
            (0, "LeftClick"),
            (1, "RightClick"),
            (2, "Middle"),
            (3, "Back"),
            (4, "DpiShift"),
            (5, "Forward"),
            (6, "TiltLeft"),
            (7, "TiltRight"),
            (8, "ProfileCycle"),
            (9, "G8"),
            (10, "G7"),
        ];
        for (bit, name) in expected {
            assert_eq!(g502_spy_bit_to_button(bit), Some(name));
        }
        assert_eq!(g502_spy_bit_to_button(11), None);
    }

    #[test]
    fn diff_spy_mask_reports_press_and_release() {
        assert!(diff_spy_mask(0x0000, 0x0000).is_empty());
        assert_eq!(diff_spy_mask(0x0000, 0x0200), vec![("G8", true)]);
        assert_eq!(diff_spy_mask(0x0200, 0x0600), vec![("G7", true)]);
        assert_eq!(
            diff_spy_mask(0x0600, 0x0401),
            vec![("LeftClick", true), ("G8", false)]
        );
    }

    #[test]
    fn hidpp_status_pill_label_formats_correctly() {
        let off = HidppStatus::default();
        assert_eq!(off.pill_label(), "Hardware Offline");

        let spy = HidppStatus {
            connected: true,
            device_name: "G502 X PLUS".to_string(),
            battery_pct: Some(75),
            ..Default::default()
        };
        assert_eq!(spy.pill_label(), "G502 X PLUS  75%");

        let native = HidppStatus {
            host_mode: true,
            ..spy
        };
        assert_eq!(native.pill_label(), "G502 X PLUS  75%  NATIVE");
    }

    #[test]
    fn onboard_profile_round_trip_preserves_dpi_and_buttons() {
        let mut raw = [0xFFu8; ONBOARD_SECTOR_SIZE];
        raw[0] = 0x01; // report rate raw
        raw[1] = 0x02; // default dpi idx = stage 3 (1600)
        raw[2] = 0x00; // shift dpi idx = stage 1 (800)
        let dpis = [800u16, 1200, 1600, 2400, 3200];
        for (i, d) in dpis.iter().enumerate() {
            let b = d.to_le_bytes();
            raw[3 + i * 2] = b[0];
            raw[3 + i * 2 + 1] = b[1];
        }
        raw[0x20..0x24].copy_from_slice(&[0x80, 0x01, 0x00, 0x01]); // M1
        raw[0x30..0x34].copy_from_slice(&[0x90, 0x0B, 0x00, 0x00]); // G-Shift

        let mut snap = OnboardProfileSnapshot::from_raw(2, 2, true, raw);
        assert_eq!(snap.default_dpi_idx, 2);
        assert_eq!(snap.shift_dpi_idx, 0);
        assert_eq!(snap.dpi_stages, dpis);
        assert_eq!(decode_onboard_button_4b(snap.buttons[4]), "G-Shift");

        // Modify button 11 (G7) to F20 and serialize
        snap.buttons[10] = [0x80, 0x02, 0x00, 0x6F];
        let out = snap.to_sector_bytes();
        let expected_crc = crc16_ccitt(&out[..ONBOARD_SECTOR_SIZE - 2]).to_be_bytes();
        assert_eq!(&out[ONBOARD_SECTOR_SIZE - 2..], &expected_crc);
        let parsed = OnboardProfileSnapshot::from_raw(2, 2, true, out);
        assert_eq!(decode_onboard_button_4b(parsed.buttons[10]), "F20");
    }
}
