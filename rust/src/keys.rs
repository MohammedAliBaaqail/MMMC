#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct VirtualKey {
    pub vk: u16,
    pub scan: u16,
    pub extended: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MouseButton {
    Left,
    Right,
    Middle,
    X1,
    X2,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WheelDir {
    Up,
    Down,
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KeyTarget {
    Keyboard(VirtualKey),
    Mouse(MouseButton),
    Wheel(WheelDir),
}

impl KeyTarget {
    pub fn is_mouse_button(self) -> bool {
        matches!(self, KeyTarget::Mouse(_))
    }

    pub fn is_modifier(self) -> bool {
        matches!(
            self,
            KeyTarget::Keyboard(VirtualKey { vk, .. })
                if matches!(vk, 0x10 | 0x11 | 0x12 | 0x5B | 0x5C | 0xA0..=0xA5)
        )
    }

    pub fn is_keyboard_key(self) -> bool {
        matches!(self, KeyTarget::Keyboard(_))
    }

    pub fn modifier_group(self) -> Option<&'static str> {
        match self {
            KeyTarget::Keyboard(VirtualKey { vk, .. }) => match vk {
                0x11 | 0xA2 | 0xA3 => Some("ctrl"),
                0x10 | 0xA0 | 0xA1 => Some("shift"),
                0x12 | 0xA4 | 0xA5 => Some("alt"),
                0x5B | 0x5C => Some("win"),
                _ => None,
            },
            KeyTarget::Mouse(MouseButton::Left) => Some("lbutton"),
            KeyTarget::Mouse(MouseButton::Right) => Some("rbutton"),
            KeyTarget::Mouse(MouseButton::Middle) => Some("mbutton"),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyAction {
    Down(KeyTarget),
    Up(KeyTarget),
    Tap(KeyTarget),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParsedCommand {
    Empty,
    HoldKey(KeyTarget),
    HoldChord {
        modifiers: Vec<KeyTarget>,
        keys: Vec<KeyTarget>,
    },
    OneShotRepeat {
        key: KeyTarget,
        count: u32,
    },
    KeySequence(Vec<KeyAction>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParsedShortcut {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
    pub main_vk: u16,
}

impl ParsedShortcut {
    pub fn parse(ahk_key: &str) -> Option<Self> {
        let mut s = ahk_key.trim();
        let mut ctrl = false;
        let mut alt = false;
        let mut shift = false;
        let mut win = false;

        while s.len() > 1 {
            match s.as_bytes()[0] {
                b'^' => {
                    ctrl = true;
                    s = &s[1..];
                }
                b'!' => {
                    alt = true;
                    s = &s[1..];
                }
                b'+' => {
                    shift = true;
                    s = &s[1..];
                }
                b'#' => {
                    win = true;
                    s = &s[1..];
                }
                _ => break,
            }
        }

        let target = parse_key_name(s)?;
        let main_vk = match target {
            KeyTarget::Keyboard(k) => k.vk,
            _ => return None,
        };
        Some(Self {
            ctrl,
            alt,
            shift,
            win,
            main_vk,
        })
    }

    pub fn matches(&self, ctrl: bool, alt: bool, shift: bool, win: bool, vk: u16) -> bool {
        self.ctrl == ctrl
            && self.alt == alt
            && self.shift == shift
            && self.win == win
            && self.main_vk == vk
    }
}

pub fn ctrl_key() -> KeyTarget {
    KeyTarget::Keyboard(VirtualKey {
        vk: 0xA2,
        scan: 0x1D,
        extended: false,
    })
}

pub fn shift_key() -> KeyTarget {
    KeyTarget::Keyboard(VirtualKey {
        vk: 0xA0,
        scan: 0x2A,
        extended: false,
    })
}

pub fn alt_key() -> KeyTarget {
    KeyTarget::Keyboard(VirtualKey {
        vk: 0xA4,
        scan: 0x38,
        extended: false,
    })
}

pub fn lwin_key() -> KeyTarget {
    KeyTarget::Keyboard(VirtualKey {
        vk: 0x5B,
        scan: 0x5B,
        extended: true,
    })
}

pub fn vk_from_u16(vk: u16) -> VirtualKey {
    let (scan, extended) = match vk {
        0xA2 => (0x1D, false),
        0xA3 => (0x1D, true),
        0xA0 => (0x2A, false),
        0xA1 => (0x36, false),
        0xA4 => (0x38, false),
        0xA5 => (0x38, true),
        0x5B => (0x5B, true),
        0x5C => (0x5C, true),
        0x2D => (0x52, true),
        0x2E => (0x53, true),
        0x24 => (0x47, true),
        0x23 => (0x4F, true),
        0x21 => (0x49, true),
        0x22 => (0x51, true),
        0x26 => (0x48, true),
        0x28 => (0x50, true),
        0x25 => (0x4B, true),
        0x27 => (0x4D, true),
        0x6F => (0x35, true),
        0x90 => (0x45, true),
        0x2C => (0x37, true),
        0x5D => (0x5D, true),
        _ => (0, false),
    };
    VirtualKey { vk, scan, extended }
}

pub fn parse_key_name(raw: &str) -> Option<KeyTarget> {
    let name = raw.trim().trim_start_matches('{').trim_end_matches('}').trim();
    if name.is_empty() {
        return None;
    }

    // Single ASCII character
    if name.len() == 1 {
        let ch = name.as_bytes()[0];
        return match ch {
            b'a'..=b'z' => Some(KeyTarget::Keyboard(vk_from_u16((ch - 32) as u16))),
            b'A'..=b'Z' | b'0'..=b'9' => Some(KeyTarget::Keyboard(vk_from_u16(ch as u16))),
            b';' => Some(KeyTarget::Keyboard(vk_from_u16(0xBA))),
            b'=' => Some(KeyTarget::Keyboard(vk_from_u16(0xBB))),
            b',' => Some(KeyTarget::Keyboard(vk_from_u16(0xBC))),
            b'-' => Some(KeyTarget::Keyboard(vk_from_u16(0xBD))),
            b'.' => Some(KeyTarget::Keyboard(vk_from_u16(0xBE))),
            b'/' => Some(KeyTarget::Keyboard(vk_from_u16(0xBF))),
            b'`' => Some(KeyTarget::Keyboard(vk_from_u16(0xC0))),
            b'[' => Some(KeyTarget::Keyboard(vk_from_u16(0xDB))),
            b'\\' => Some(KeyTarget::Keyboard(vk_from_u16(0xDC))),
            b']' => Some(KeyTarget::Keyboard(vk_from_u16(0xDD))),
            b'\'' => Some(KeyTarget::Keyboard(vk_from_u16(0xDE))),
            b'+' => Some(KeyTarget::Keyboard(vk_from_u16(0xBB))),
            _ => None,
        };
    }

    let lower = name.to_ascii_lowercase();

    // Function keys F1..=F24
    if let Some(rest) = lower.strip_prefix('f') {
        if let Ok(n) = rest.parse::<u16>() {
            if (1..=24).contains(&n) {
                return Some(KeyTarget::Keyboard(vk_from_u16(0x6F + n)));
            }
        }
    }

    // Numpad digits
    if let Some(rest) = lower.strip_prefix("numpad") {
        if rest.len() == 1 && rest.as_bytes()[0].is_ascii_digit() {
            let n = (rest.as_bytes()[0] - b'0') as u16;
            return Some(KeyTarget::Keyboard(vk_from_u16(0x60 + n)));
        }
        return match rest {
            "add" => Some(KeyTarget::Keyboard(vk_from_u16(0x6B))),
            "sub" => Some(KeyTarget::Keyboard(vk_from_u16(0x6D))),
            "mult" => Some(KeyTarget::Keyboard(vk_from_u16(0x6A))),
            "div" => Some(KeyTarget::Keyboard(vk_from_u16(0x6F))),
            "dot" => Some(KeyTarget::Keyboard(vk_from_u16(0x6E))),
            "enter" => Some(KeyTarget::Keyboard(VirtualKey {
                vk: 0x0D,
                scan: 0x1C,
                extended: true,
            })),
            _ => None,
        };
    }

    match lower.as_str() {
        // Mouse buttons
        "lbutton" | "leftclick" | "mouse1" | "primaryclick" => {
            Some(KeyTarget::Mouse(MouseButton::Left))
        }
        "rbutton" | "rightclick" | "mouse2" | "secondaryclick" => {
            Some(KeyTarget::Mouse(MouseButton::Right))
        }
        "mbutton" | "middle" | "middleclick" | "wheelclick" | "mouse3" => {
            Some(KeyTarget::Mouse(MouseButton::Middle))
        }
        "xbutton1" | "back" | "mouse4" => Some(KeyTarget::Mouse(MouseButton::X1)),
        "xbutton2" | "forward" | "mouse5" => Some(KeyTarget::Mouse(MouseButton::X2)),

        // Wheel
        "wheelup" => Some(KeyTarget::Wheel(WheelDir::Up)),
        "wheeldown" => Some(KeyTarget::Wheel(WheelDir::Down)),
        "wheelleft" | "tiltleft" => Some(KeyTarget::Wheel(WheelDir::Left)),
        "wheelright" | "tiltright" => Some(KeyTarget::Wheel(WheelDir::Right)),

        // Modifiers
        "ctrl" | "control" | "lctrl" | "lcontrol" => Some(ctrl_key()),
        "rctrl" | "rcontrol" => Some(KeyTarget::Keyboard(vk_from_u16(0xA3))),
        "shift" | "lshift" => Some(shift_key()),
        "rshift" => Some(KeyTarget::Keyboard(vk_from_u16(0xA1))),
        "alt" | "lalt" => Some(alt_key()),
        "ralt" => Some(KeyTarget::Keyboard(vk_from_u16(0xA5))),
        "win" | "lwin" => Some(lwin_key()),
        "rwin" => Some(KeyTarget::Keyboard(vk_from_u16(0x5C))),

        // Navigation & editing
        "space" => Some(KeyTarget::Keyboard(vk_from_u16(0x20))),
        "enter" | "return" => Some(KeyTarget::Keyboard(vk_from_u16(0x0D))),
        "tab" => Some(KeyTarget::Keyboard(vk_from_u16(0x09))),
        "escape" | "esc" => Some(KeyTarget::Keyboard(vk_from_u16(0x1B))),
        "backspace" | "bs" => Some(KeyTarget::Keyboard(vk_from_u16(0x08))),
        "delete" | "del" => Some(KeyTarget::Keyboard(vk_from_u16(0x2E))),
        "insert" | "ins" => Some(KeyTarget::Keyboard(vk_from_u16(0x2D))),
        "home" => Some(KeyTarget::Keyboard(vk_from_u16(0x24))),
        "end" => Some(KeyTarget::Keyboard(vk_from_u16(0x23))),
        "pgup" | "pageup" => Some(KeyTarget::Keyboard(vk_from_u16(0x21))),
        "pgdn" | "pagedown" => Some(KeyTarget::Keyboard(vk_from_u16(0x22))),
        "up" => Some(KeyTarget::Keyboard(vk_from_u16(0x26))),
        "down" => Some(KeyTarget::Keyboard(vk_from_u16(0x28))),
        "left" => Some(KeyTarget::Keyboard(vk_from_u16(0x25))),
        "right" => Some(KeyTarget::Keyboard(vk_from_u16(0x27))),
        "capslock" => Some(KeyTarget::Keyboard(vk_from_u16(0x14))),
        "numlock" => Some(KeyTarget::Keyboard(vk_from_u16(0x90))),
        "scrolllock" => Some(KeyTarget::Keyboard(vk_from_u16(0x91))),
        "printscreen" => Some(KeyTarget::Keyboard(vk_from_u16(0x2C))),
        "pause" => Some(KeyTarget::Keyboard(vk_from_u16(0x13))),
        "appskey" => Some(KeyTarget::Keyboard(vk_from_u16(0x5D))),

        // Media & volume
        "volume_up" => Some(KeyTarget::Keyboard(VirtualKey {
            vk: 0xAF,
            scan: 0,
            extended: true,
        })),
        "volume_down" => Some(KeyTarget::Keyboard(VirtualKey {
            vk: 0xAE,
            scan: 0,
            extended: true,
        })),
        "volume_mute" => Some(KeyTarget::Keyboard(VirtualKey {
            vk: 0xAD,
            scan: 0,
            extended: true,
        })),
        "media_next" => Some(KeyTarget::Keyboard(VirtualKey {
            vk: 0xB0,
            scan: 0,
            extended: true,
        })),
        "media_prev" => Some(KeyTarget::Keyboard(VirtualKey {
            vk: 0xB1,
            scan: 0,
            extended: true,
        })),
        "media_stop" => Some(KeyTarget::Keyboard(VirtualKey {
            vk: 0xB2,
            scan: 0,
            extended: true,
        })),
        "media_play_pause" => Some(KeyTarget::Keyboard(VirtualKey {
            vk: 0xB3,
            scan: 0,
            extended: true,
        })),
        _ => None,
    }
}

pub fn vk_to_normalized_name(vk: u16) -> Option<String> {
    if (0x41..=0x5A).contains(&vk) {
        return Some((vk as u8 as char).to_string());
    }
    if (0x30..=0x39).contains(&vk) {
        return Some((vk as u8 as char).to_string());
    }
    if (0x60..=0x69).contains(&vk) {
        return Some(format!("Numpad{}", vk - 0x60));
    }
    if (0x70..=0x87).contains(&vk) {
        return Some(format!("F{}", vk - 0x6F));
    }
    let name = match vk {
        0x11 | 0xA2 | 0xA3 => "Ctrl",
        0x10 | 0xA0 | 0xA1 => "Shift",
        0x12 | 0xA4 | 0xA5 => "Alt",
        0x5B | 0x5C => "Win",
        0x1B => "Escape",
        0x20 => "Space",
        0x09 => "Tab",
        0x0D => "Enter",
        0x08 => "Backspace",
        0x2E => "Delete",
        0x2D => "Insert",
        0x24 => "Home",
        0x23 => "End",
        0x21 => "PgUp",
        0x22 => "PgDn",
        0x26 => "Up",
        0x28 => "Down",
        0x25 => "Left",
        0x27 => "Right",
        0x14 => "CapsLock",
        0x90 => "NumLock",
        0x91 => "ScrollLock",
        0x2C => "PrintScreen",
        0x13 => "Pause",
        0x6A => "NumpadMult",
        0x6B => "NumpadAdd",
        0x6D => "NumpadSub",
        0x6E => "NumpadDot",
        0x6F => "NumpadDiv",
        0xBA => ";",
        0xBB => "=",
        0xBC => ",",
        0xBD => "-",
        0xBE => ".",
        0xBF => "/",
        0xC0 => "`",
        0xDB => "[",
        0xDC => "\\",
        0xDD => "]",
        0xDE => "'",
        _ => return None,
    };
    Some(name.to_string())
}

fn is_excluded_from_hold(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "wheelup" | "wheeldown" | "wheelleft" | "wheelright" | "doubleclick" | "tripleclick"
    ) || lower.contains("volume_")
        || lower.contains("media_")
}

fn strip_blind_and_mods(cmd: &str) -> (Vec<KeyTarget>, &str) {
    let mut s = cmd.trim();
    if s.len() >= 7 && s[..7].eq_ignore_ascii_case("{blind}") {
        s = &s[7..];
    }
    let mut mods = Vec::new();
    while !s.is_empty() {
        match s.as_bytes()[0] {
            b'^' => {
                if !mods.contains(&ctrl_key()) {
                    mods.push(ctrl_key());
                }
                s = &s[1..];
            }
            b'!' => {
                if !mods.contains(&alt_key()) {
                    mods.push(alt_key());
                }
                s = &s[1..];
            }
            b'+' => {
                if !mods.contains(&shift_key()) {
                    mods.push(shift_key());
                }
                s = &s[1..];
            }
            b'#' => {
                if !mods.contains(&lwin_key()) {
                    mods.push(lwin_key());
                }
                s = &s[1..];
            }
            _ => break,
        }
    }
    (mods, s)
}

pub fn parse_ahk_command(raw_cmd: &str) -> ParsedCommand {
    let cmd = raw_cmd.trim();
    if cmd.is_empty() {
        return ParsedCommand::Empty;
    }

    let lower = cmd.to_ascii_lowercase();
    if lower == "{doubleclick}" || lower == "{lbutton 2}" {
        return ParsedCommand::OneShotRepeat {
            key: KeyTarget::Mouse(MouseButton::Left),
            count: 2,
        };
    }
    if lower == "{tripleclick}" || lower == "{lbutton 3}" {
        return ParsedCommand::OneShotRepeat {
            key: KeyTarget::Mouse(MouseButton::Left),
            count: 3,
        };
    }
    if matches!(
        lower.as_str(),
        "{wheelup}" | "{wheeldown}" | "{wheelleft}" | "{wheelright}"
    ) {
        if let Some(target) = parse_key_name(cmd) {
            return ParsedCommand::OneShotRepeat {
                key: target,
                count: 1,
            };
        }
    }

    // Handle braced single token with optional repeat count: e.g. {Volume_Up 2}, {Ctrl}, {q}
    if cmd.starts_with('{') && cmd.ends_with('}') && !cmd[1..cmd.len() - 1].contains('{') {
        let inner = cmd[1..cmd.len() - 1].trim();
        let parts: Vec<&str> = inner.split_whitespace().collect();
        if parts.len() == 2 {
            if let (Some(key), Ok(count)) = (parse_key_name(parts[0]), parts[1].parse::<u32>()) {
                return ParsedCommand::OneShotRepeat {
                    key,
                    count: count.max(1),
                };
            }
        }
        if parts.len() == 1 {
            if is_excluded_from_hold(parts[0]) {
                if let Some(key) = parse_key_name(parts[0]) {
                    return ParsedCommand::OneShotRepeat { key, count: 1 };
                }
                return ParsedCommand::Empty;
            }
            if let Some(key) = parse_key_name(parts[0]) {
                return ParsedCommand::HoldKey(key);
            }
        }
    }

    // Handle bare holdable key name without braces: e.g. "Ctrl", "LCtrl", "Space", "q"
    if !cmd.contains('{')
        && !cmd.contains('}')
        && !cmd.contains(' ')
        && !matches!(cmd.as_bytes()[0], b'^' | b'!' | b'+' | b'#')
    {
        if is_excluded_from_hold(cmd) {
            if let Some(key) = parse_key_name(cmd) {
                return ParsedCommand::OneShotRepeat { key, count: 1 };
            }
            return ParsedCommand::Empty;
        }
        if let Some(key) = parse_key_name(cmd) {
            return ParsedCommand::HoldKey(key);
        }
    }

    // Handle modifier prefix + key or chord sequence
    let (modifiers, rest) = strip_blind_and_mods(cmd);

    // Explicit {key down}... chord hold support (e.g. "{Blind}^+{a down}{Space down}{d down}{d up}{Space up}{a up}")
    if rest.to_ascii_lowercase().contains(" down}") {
        let mut keys = Vec::new();
        let mut cursor = rest;
        while let Some(open) = cursor.find('{') {
            let after = &cursor[open + 1..];
            let Some(close) = after.find('}') else {
                break;
            };
            let token = after[..close].trim();
            cursor = &after[close + 1..];

            let mut parts = token.split_whitespace();
            let Some(name) = parts.next() else {
                continue;
            };
            let action = parts.next().map(|s| s.to_ascii_lowercase());
            if action.as_deref() == Some("down") {
                if let Some(target) = parse_key_name(name) {
                    if !keys.contains(&target) {
                        keys.push(target);
                    }
                }
            } else if action.is_none() {
                if let Some(target @ KeyTarget::Mouse(_)) = parse_key_name(name) {
                    if !keys.contains(&target) {
                        keys.push(target);
                    }
                }
            }
        }
        if !keys.is_empty() {
            return ParsedCommand::HoldChord { modifiers, keys };
        }
    }

    // Modifier + single key/mouse button: e.g. "^c", "#{Up}", "^{LButton}", "^+{Tab}"
    if !modifiers.is_empty() && !rest.is_empty() {
        let clean_rest = if rest.starts_with('{')
            && rest.ends_with('}')
            && !rest[1..rest.len() - 1].contains('{')
        {
            &rest[1..rest.len() - 1]
        } else {
            rest
        };
        if !clean_rest.contains('{') && !clean_rest.contains('}') {
            if let Some(target) = parse_key_name(clean_rest) {
                if is_excluded_from_hold(clean_rest) {
                    let mut seq = Vec::new();
                    for m in &modifiers {
                        seq.push(KeyAction::Down(*m));
                    }
                    seq.push(KeyAction::Tap(target));
                    for m in modifiers.iter().rev() {
                        seq.push(KeyAction::Up(*m));
                    }
                    return ParsedCommand::KeySequence(seq);
                }
                return ParsedCommand::HoldChord {
                    modifiers,
                    keys: vec![target],
                };
            }
        }
    }

    // Fallback generic sequence parser
    let mut seq = Vec::new();
    for m in &modifiers {
        seq.push(KeyAction::Down(*m));
    }
    let mut chars = rest.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '{' {
            let mut token = String::new();
            for inner in chars.by_ref() {
                if inner == '}' {
                    break;
                }
                token.push(inner);
            }
            let parts: Vec<&str> = token.split_whitespace().collect();
            if let Some(name) = parts.first() {
                if name.eq_ignore_ascii_case("blind") {
                    continue;
                }
                if let Some(target) = parse_key_name(name) {
                    match parts.get(1).map(|s| s.to_ascii_lowercase()).as_deref() {
                        Some("down") => seq.push(KeyAction::Down(target)),
                        Some("up") => seq.push(KeyAction::Up(target)),
                        Some(n_str) => {
                            let count = n_str.parse::<u32>().unwrap_or(1).max(1);
                            for _ in 0..count {
                                seq.push(KeyAction::Tap(target));
                            }
                        }
                        None => seq.push(KeyAction::Tap(target)),
                    }
                }
            }
        } else {
            let mut buf = [0u8; 4];
            let s = ch.encode_utf8(&mut buf);
            if let Some(target) = parse_key_name(s) {
                seq.push(KeyAction::Tap(target));
            }
        }
    }
    for m in modifiers.iter().rev() {
        seq.push(KeyAction::Up(*m));
    }

    if seq.is_empty() {
        ParsedCommand::Empty
    } else {
        ParsedCommand::KeySequence(seq)
    }
}

pub fn is_custom_click_action(cmd: &str, action_type: crate::config::ActionType, native_btn: &str) -> bool {
    if cmd.is_empty() {
        return false;
    }
    let lower = cmd.trim().to_ascii_lowercase();
    let native_lower = native_btn.to_ascii_lowercase();
    let native_braced = format!("{{{native_lower}}}");
    if action_type == crate::config::ActionType::Default
        && (lower == native_lower || lower == native_braced)
    {
        return false;
    }
    if action_type == crate::config::ActionType::Send && lower == native_braced {
        return false;
    }
    true
}
