pub mod ini;

use ini::IniDocument;
use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Layer {
    Normal,
    GShift,
    GShift2,
}

impl Layer {
    pub fn ini_prefix(self) -> &'static str {
        match self {
            Layer::Normal => "Normal_",
            Layer::GShift => "GShift_",
            Layer::GShift2 => "GShift2_",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Layer::Normal => "Normal",
            Layer::GShift => "GShift",
            Layer::GShift2 => "GShift2",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionType {
    Send,
    Default,
    Text,
    Macro,
    Special,
}

impl ActionType {
    pub fn from_ini(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "send" => ActionType::Send,
            "default" => ActionType::Default,
            "text" => ActionType::Text,
            "macro" => ActionType::Macro,
            "special" => ActionType::Special,
            _ => ActionType::Send,
        }
    }

    pub fn as_ini(self) -> &'static str {
        match self {
            ActionType::Send => "Send",
            ActionType::Default => "Default",
            ActionType::Text => "Text",
            ActionType::Macro => "Macro",
            ActionType::Special => "Special",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayType {
    NoRepeat,
    RepeatWhileHolding,
    Toggle,
    Sequence,
}

impl PlayType {
    pub fn from_ini(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "norepeat" | "no repeat" => PlayType::NoRepeat,
            "repeatwhileholding" | "repeat while holding" => PlayType::RepeatWhileHolding,
            "toggle" => PlayType::Toggle,
            "sequence" => PlayType::Sequence,
            _ => PlayType::NoRepeat,
        }
    }

    pub fn as_ini(self) -> &'static str {
        match self {
            PlayType::NoRepeat => "NoRepeat",
            PlayType::RepeatWhileHolding => "RepeatWhileHolding",
            PlayType::Toggle => "Toggle",
            PlayType::Sequence => "Sequence",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepAction {
    Down,
    Up,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MacroStep {
    pub action: StepAction,
    pub key: String,
    pub delay_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActionDef {
    pub action_type: ActionType,
    pub cmd: String,
    pub label: String,
    pub play_type: PlayType,
    pub repeat_interval_ms: u64,
    pub steps: Vec<MacroStep>,
    pub seq_press: Vec<MacroStep>,
    pub seq_hold: Vec<MacroStep>,
    pub seq_release: Vec<MacroStep>,
}

impl ActionDef {
    pub fn send(cmd: &str, label: &str) -> Self {
        Self {
            action_type: ActionType::Send,
            cmd: cmd.to_string(),
            label: label.to_string(),
            play_type: PlayType::NoRepeat,
            repeat_interval_ms: 50,
            steps: Vec::new(),
            seq_press: Vec::new(),
            seq_hold: Vec::new(),
            seq_release: Vec::new(),
        }
    }

    pub fn default_action(cmd: &str, label: &str) -> Self {
        Self {
            action_type: ActionType::Default,
            cmd: cmd.to_string(),
            label: label.to_string(),
            play_type: PlayType::NoRepeat,
            repeat_interval_ms: 50,
            steps: Vec::new(),
            seq_press: Vec::new(),
            seq_hold: Vec::new(),
            seq_release: Vec::new(),
        }
    }

    pub fn special(cmd: &str, label: &str) -> Self {
        Self {
            action_type: ActionType::Special,
            cmd: cmd.to_string(),
            label: label.to_string(),
            play_type: PlayType::NoRepeat,
            repeat_interval_ms: 50,
            steps: Vec::new(),
            seq_press: Vec::new(),
            seq_hold: Vec::new(),
            seq_release: Vec::new(),
        }
    }

    pub fn is_shift_modifier(&self) -> bool {
        self.action_type == ActionType::Special
            && matches!(self.cmd.as_str(), "GShift" | "GShift1" | "GShift2")
    }

    pub fn shift_layer(&self) -> Option<Layer> {
        if self.action_type != ActionType::Special {
            return None;
        }
        match self.cmd.as_str() {
            "GShift" | "GShift1" => Some(Layer::GShift),
            "GShift2" => Some(Layer::GShift2),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ButtonMapping {
    pub normal: ActionDef,
    pub gshift: ActionDef,
    pub gshift2: ActionDef,
}

impl ButtonMapping {
    pub fn for_layer(&self, layer: Layer) -> &ActionDef {
        match layer {
            Layer::Normal => &self.normal,
            Layer::GShift => &self.gshift,
            Layer::GShift2 => &self.gshift2,
        }
    }

    pub fn for_layer_mut(&mut self, layer: Layer) -> &mut ActionDef {
        match layer {
            Layer::Normal => &mut self.normal,
            Layer::GShift => &mut self.gshift,
            Layer::GShift2 => &mut self.gshift2,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotificationMode {
    Text,
    Icon,
    Disabled,
}

impl NotificationMode {
    pub fn from_ini(mode: Option<&str>, legacy_show_osd: Option<&str>) -> Self {
        match mode.unwrap_or("").trim().to_ascii_lowercase().as_str() {
            "text" => NotificationMode::Text,
            "icon" => NotificationMode::Icon,
            "disabled" | "off" | "0" => NotificationMode::Disabled,
            "" => {
                if legacy_show_osd == Some("0") {
                    NotificationMode::Disabled
                } else {
                    NotificationMode::Text
                }
            }
            _ => NotificationMode::Text,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusOnHoverMode {
    Off,
    Profile,
    All,
}

impl FocusOnHoverMode {
    pub fn from_ini(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "off" | "0" | "disabled" => FocusOnHoverMode::Off,
            "all" => FocusOnHoverMode::All,
            _ => FocusOnHoverMode::Profile,
        }
    }

    pub fn as_ini(self) -> &'static str {
        match self {
            FocusOnHoverMode::Off => "off",
            FocusOnHoverMode::Profile => "profile",
            FocusOnHoverMode::All => "all",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnapTapMode {
    Games,
    All,
}

impl SnapTapMode {
    pub fn from_ini(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "all" => SnapTapMode::All,
            _ => SnapTapMode::Games,
        }
    }

    pub fn as_ini(self) -> &'static str {
        match self {
            SnapTapMode::Games => "games",
            SnapTapMode::All => "all",
        }
    }
}

#[derive(Debug, Clone)]
pub struct GeneralConfig {
    pub default_profile: String,
    pub game_key_delay_ms: u64,
    pub use_interception_driver: bool,
    pub run_at_startup: bool,
    pub focus_on_hover_mode: FocusOnHoverMode,
    pub focus_on_hover_delay_ms: u64,
    pub switch_on_hover_all: bool,
    pub mouse_image: String,
}

impl Default for GeneralConfig {
    fn default() -> Self {
        Self {
            default_profile: "Desktop".to_string(),
            game_key_delay_ms: 20,
            use_interception_driver: false,
            run_at_startup: false,
            focus_on_hover_mode: FocusOnHoverMode::Profile,
            focus_on_hover_delay_ms: 120,
            switch_on_hover_all: false,
            mouse_image: "g502x.png".to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ButtonLayoutDef {
    pub id: String,
    pub name: String,
    pub tag: String,
    pub side: String,
    pub hw_key: String,
    pub x: f32,
    pub y: f32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActionPreset {
    pub id: String,
    pub name: String,
    pub label: String,
    pub action_type: ActionType,
    pub cmd: String,
    pub play_type: PlayType,
    pub repeat_interval_ms: u64,
    pub steps: Vec<MacroStep>,
    pub seq_press: Vec<MacroStep>,
    pub seq_hold: Vec<MacroStep>,
    pub seq_release: Vec<MacroStep>,
}

impl ActionPreset {
    pub fn to_action_def(&self) -> ActionDef {
        ActionDef {
            action_type: self.action_type,
            cmd: self.cmd.clone(),
            label: if self.label.is_empty() {
                self.name.clone()
            } else {
                self.label.clone()
            },
            play_type: self.play_type,
            repeat_interval_ms: self.repeat_interval_ms,
            steps: self.steps.clone(),
            seq_press: self.seq_press.clone(),
            seq_hold: self.seq_hold.clone(),
            seq_release: self.seq_release.clone(),
        }
    }
}

pub fn default_button_layouts() -> Vec<ButtonLayoutDef> {
    let entries: &[(&str, f32, f32, &str, &str, &str, &str)] = &[
        ("LeftClick", 213.0, 25.0, "left", "Left Click (M1)", "M1", "LeftClick"),
        ("G8", 96.0, 41.0, "left", "G8 (DPI Up)", "G8", "F20"),
        ("G7", 178.0, 128.0, "left", "G7 (DPI Down)", "G7", "F21"),
        ("DpiShift", 166.0, 251.0, "left", "DPI Shift (Sniper)", "DPI", "F15"),
        ("Forward", 213.0, 218.0, "left", "G5 (Forward)", "G5", "F16"),
        ("Back", 310.0, 293.0, "left", "G4 (Back)", "G4", "F14"),
        ("RightClick", 414.0, -33.0, "right", "Right Click (M2)", "M2", "RightClick"),
        ("TiltLeft", 266.0, -5.0, "right", "Wheel Tilt Left", "TL", "F17"),
        ("WheelUp", 241.0, -66.0, "right", "Wheel Scroll Up", "W-UP", ""),
        ("Middle", 306.0, -37.0, "right", "Wheel Click (M3)", "MID", "F13"),
        ("WheelDown", 346.0, -9.0, "right", "Wheel Scroll Down", "W-DN", ""),
        ("TiltRight", 349.0, -59.0, "right", "Wheel Tilt Right", "TR", "F18"),
        ("ProfileCycle", 406.0, 34.0, "right", "G9 (Profile Cycle)", "G9", "F19"),
    ];
    entries
        .iter()
        .map(|&(id, x, y, side, name, tag, hw_key)| ButtonLayoutDef {
            id: id.to_string(),
            name: name.to_string(),
            tag: tag.to_string(),
            side: side.to_string(),
            hw_key: hw_key.to_string(),
            x,
            y,
        })
        .collect()
}

#[derive(Debug, Clone)]
pub struct SettingsConfig {
    pub notification_mode: NotificationMode,
    pub mute_when_focused: bool,
    pub pause_gpu_when_unfocused: bool,
    pub snap_tap_enabled: bool,
    pub snap_tap_mode: SnapTapMode,
    pub snap_tap_dwell_ms: u64,
}

impl Default for SettingsConfig {
    fn default() -> Self {
        Self {
            notification_mode: NotificationMode::Text,
            mute_when_focused: true,
            pause_gpu_when_unfocused: true,
            snap_tap_enabled: false,
            snap_tap_mode: SnapTapMode::Games,
            snap_tap_dwell_ms: 100,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct ProfileMeta {
    pub target_exe: String,
    pub icon: String,
    pub is_default: bool,
    pub switch_on_hover: bool,
    pub focus_on_hover: bool,
    pub osd_icon_only: bool,
    pub desc: String,
}

impl ProfileMeta {
    pub fn default_for(name: &str) -> Self {
        let is_desktop = name.eq_ignore_ascii_case("Desktop");
        Self {
            target_exe: String::new(),
            icon: if is_desktop {
                "desktop".to_string()
            } else {
                "auto".to_string()
            },
            is_default: is_desktop,
            switch_on_hover: false,
            focus_on_hover: false,
            osd_icon_only: false,
            desc: if is_desktop {
                "Default System & Desktop Profile".to_string()
            } else {
                format!("{name} Profile")
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShortcutId {
    QuickRemap,
    CreateProfile,
    ToggleStudio,
    MasterKillswitch,
    QuickRemapBShift,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GlobalShortcutsConfig {
    pub quick_remap: String,
    pub create_profile: String,
    pub toggle_studio: String,
    pub master_killswitch: String,
    pub quick_remap_bshift: String,
}

impl Default for GlobalShortcutsConfig {
    fn default() -> Self {
        Self {
            quick_remap: "^+F1".to_string(),
            create_profile: "^+F2".to_string(),
            toggle_studio: "^+F3".to_string(),
            master_killswitch: "^+F4".to_string(),
            quick_remap_bshift: "^+F5".to_string(),
        }
    }
}

impl GlobalShortcutsConfig {
    pub fn get(&self, id: ShortcutId) -> &str {
        match id {
            ShortcutId::QuickRemap => &self.quick_remap,
            ShortcutId::CreateProfile => &self.create_profile,
            ShortcutId::ToggleStudio => &self.toggle_studio,
            ShortcutId::MasterKillswitch => &self.master_killswitch,
            ShortcutId::QuickRemapBShift => &self.quick_remap_bshift,
        }
    }

    pub fn count_keys(ahk_key: &str) -> usize {
        let mut s = ahk_key.trim();
        if s.is_empty() {
            return 0;
        }
        let mut mods = 0usize;
        while s.len() > 1 {
            let ch = s.as_bytes()[0];
            if matches!(ch, b'^' | b'!' | b'+' | b'#') {
                mods += 1;
                s = &s[1..];
            } else {
                break;
            }
        }
        if s.is_empty() {
            0
        } else {
            mods + 1
        }
    }

    pub fn format_display(ahk_key: &str) -> String {
        let mut s = ahk_key.trim();
        let mut parts: Vec<String> = Vec::new();
        while s.len() > 1 {
            let ch = s.as_bytes()[0];
            match ch {
                b'^' => {
                    parts.push("Ctrl".to_string());
                    s = &s[1..];
                }
                b'!' => {
                    parts.push("Alt".to_string());
                    s = &s[1..];
                }
                b'+' => {
                    parts.push("Shift".to_string());
                    s = &s[1..];
                }
                b'#' => {
                    parts.push("Win".to_string());
                    s = &s[1..];
                }
                _ => break,
            }
        }
        if !s.is_empty() {
            if s.len() == 1 {
                parts.push(s.to_ascii_uppercase());
            } else {
                parts.push(s.to_string());
            }
        }
        parts.join("+")
    }
}

pub const DEFAULT_HARDWARE_FKEYS: &[(&str, &str)] = &[
    ("Middle", "Middle"),
    ("Back", "Back"),
    ("DpiShift", "DpiShift"),
    ("Forward", "Forward"),
    ("TiltLeft", "TiltLeft"),
    ("TiltRight", "TiltRight"),
    ("ProfileCycle", "ProfileCycle"),
    ("G8", "DpiUp"),
    ("G7", "DpiDown"),
];

pub fn default_desktop_mappings() -> HashMap<String, ButtonMapping> {
    let mut m = HashMap::new();
    let mut ins = |btn: &str, normal: ActionDef, gshift: ActionDef| {
        let gshift2 = normal.clone();
        m.insert(
            btn.to_string(),
            ButtonMapping {
                normal,
                gshift,
                gshift2,
            },
        );
    };

    ins(
        "TiltLeft",
        ActionDef::send("^+{Tab}", "Prev Browser Tab"),
        ActionDef::send("#{Left}", "Snap Win Left"),
    );
    ins(
        "TiltRight",
        ActionDef::send("^{Tab}", "Next Browser Tab"),
        ActionDef::send("#{Right}", "Snap Win Right"),
    );
    ins(
        "Middle",
        ActionDef::send("{MButton}", "Middle Click"),
        ActionDef::send("^w", "Close Tab"),
    );
    ins(
        "G8",
        ActionDef::send("{Volume_Up 2}", "Volume Up"),
        ActionDef::send("#{Up}", "Maximize Win"),
    );
    ins(
        "G7",
        ActionDef::send("{Volume_Down 2}", "Volume Down"),
        ActionDef::send("#{Down}", "Minimize Win"),
    );
    ins(
        "DpiShift",
        ActionDef::default_action("", "DPI Shift"),
        ActionDef::default_action("", "Default"),
    );
    ins(
        "Forward",
        ActionDef::send("!{Right}", "Browser Forward"),
        ActionDef::send("^w", "Close Tab"),
    );
    ins(
        "Back",
        ActionDef::send("!{Left}", "Browser Back"),
        ActionDef::send("^+t", "Reopen Tab"),
    );
    ins(
        "ProfileCycle",
        ActionDef::special("CycleProfile", "Next Profile"),
        ActionDef::special("CycleProfile", "Next Profile"),
    );
    ins(
        "WheelUp",
        ActionDef::default_action("{WheelUp}", "Default Scroll Up"),
        ActionDef::send("{Volume_Up 2}", "Volume Up"),
    );
    ins(
        "WheelDown",
        ActionDef::default_action("{WheelDown}", "Default Scroll Down"),
        ActionDef::send("{Volume_Down 2}", "Volume Down"),
    );
    ins(
        "LeftClick",
        ActionDef::default_action("{LButton}", "Left Click"),
        ActionDef::default_action("{LButton}", "Default Left Click"),
    );
    ins(
        "RightClick",
        ActionDef::default_action("{RButton}", "Right Click"),
        ActionDef::default_action("{RButton}", "Default Right Click"),
    );
    m
}

pub fn default_button_mapping(btn_id: &str) -> ButtonMapping {
    default_desktop_mappings()
        .remove(btn_id)
        .unwrap_or_else(|| {
            let def = ActionDef::default_action("", "Default");
            ButtonMapping {
                normal: def.clone(),
                gshift: def.clone(),
                gshift2: def,
            }
        })
}

pub fn serialize_steps(steps: &[MacroStep]) -> String {
    let mut parts = Vec::with_capacity(steps.len());
    for s in steps {
        if s.key.is_empty() {
            continue;
        }
        let ch = match s.action {
            StepAction::Down => 'D',
            StepAction::Up => 'U',
        };
        parts.push(format!("{ch}:{}:{}", s.key, s.delay_ms));
    }
    parts.join("|")
}

pub fn deserialize_steps(step_str: &str) -> Vec<MacroStep> {
    let mut steps = Vec::new();
    if step_str.is_empty() {
        return steps;
    }
    for part in step_str.split('|') {
        if part.is_empty() {
            continue;
        }
        let items: Vec<&str> = part.split(':').collect();
        if items.len() >= 2 {
            let action = if items[0] == "D" {
                StepAction::Down
            } else {
                StepAction::Up
            };
            let key = items[1].to_string();
            let delay_ms = items
                .get(2)
                .and_then(|d| d.parse::<u64>().ok())
                .unwrap_or(50);
            steps.push(MacroStep {
                action,
                key,
                delay_ms,
            });
        }
    }
    steps
}

pub fn clean_label(s: &str) -> String {
    if !s.contains("<svg") && !s.contains('⚡') && !s.contains("? B-Shift") {
        return s.to_string();
    }
    let mut out = s.to_string();
    while let Some(start) = out.find("<svg") {
        if let Some(end_rel) = out[start..].find("</svg>") {
            out.replace_range(start..start + end_rel + 6, "");
        } else {
            break;
        }
    }
    out = out.replace('⚡', "").replace('?', "");
    let trimmed = out.trim();
    if trimmed.is_empty() {
        "B-Shift 1 Layer".to_string()
    } else {
        trimmed.to_string()
    }
}

pub fn resolve_key_alias(key_name: &str) -> &str {
    match key_name.to_ascii_lowercase().as_str() {
        "mbutton" | "middle" | "wheelclick" | "mouse3" => "Middle",
        "xbutton1" | "back" | "mouse4" => "Back",
        "xbutton2" | "forward" | "mouse5" => "Forward",
        "wheelleft" | "tiltleft" => "TiltLeft",
        "wheelright" | "tiltright" => "TiltRight",
        "dpishift" | "sniper" => "DpiShift",
        "profilecycle" | "cycleprofiles" | "g9" => "ProfileCycle",
        "dpiup" | "g8" => "G8",
        "dpidown" | "g7" => "G7",
        _ => key_name,
    }
}

pub fn parse_bool(s: &str) -> bool {
    matches!(s.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes")
}

fn unescape_text_cmd(s: &str) -> String {
    let s = s.replace("\\n", "\n");
    s.replace("\\\\", "\\")
}

fn escape_text_cmd(s: &str) -> String {
    let s = s.replace('\\', "\\\\");
    let s = s.replace("\r\n", "\\n");
    let s = s.replace('\n', "\\n");
    s.replace('\r', "\\n")
}

#[derive(Debug, Clone)]
pub struct AppConfig {
    pub config_path: PathBuf,
    pub ini: IniDocument,
    pub general: GeneralConfig,
    pub settings: SettingsConfig,
    pub profiles: Vec<String>,
    pub auto_switch_enabled: bool,
    pub locked_profile: String,
    pub profile_metadata: HashMap<String, ProfileMeta>,
    pub shortcuts: GlobalShortcutsConfig,
    pub button_to_hw_key: HashMap<String, String>,
    pub hw_key_to_button: HashMap<String, String>,
    pub mappings: HashMap<String, HashMap<String, ButtonMapping>>,
    pub button_names: HashMap<String, String>,
    pub custom_button_names: HashMap<String, String>,
    pub button_layouts: Vec<ButtonLayoutDef>,
    pub action_presets: Vec<ActionPreset>,
}

impl AppConfig {
    pub fn load_from_file(path: impl AsRef<Path>) -> io::Result<Self> {
        let config_path = path.as_ref().to_path_buf();
        let ini = IniDocument::load(&config_path)?;
        Ok(Self::from_ini_doc(config_path, ini))
    }

    pub fn from_ini_doc(config_path: PathBuf, ini: IniDocument) -> Self {
        let general = GeneralConfig {
            default_profile: ini.get_or("General", "DefaultProfile", "Desktop"),
            game_key_delay_ms: ini
                .get("General", "GameKeyDelay")
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap_or(20),
            use_interception_driver: ini
                .get("General", "UseInterceptionDriver")
                .map(parse_bool)
                .unwrap_or(false),
            run_at_startup: ini
                .get("General", "RunAtStartup")
                .map(parse_bool)
                .unwrap_or(false),
            focus_on_hover_mode: FocusOnHoverMode::from_ini(&ini.get_or(
                "General",
                "FocusOnHoverMode",
                "profile",
            )),
            focus_on_hover_delay_ms: ini
                .get("General", "FocusOnHoverDelay")
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap_or(120)
                .clamp(0, 1000),
            switch_on_hover_all: ini
                .get("General", "SwitchOnHoverAll")
                .map(parse_bool)
                .unwrap_or(false),
            mouse_image: {
                let raw = ini.get_or("General", "MouseImage", "g502x.png");
                let trimmed = raw.trim();
                if trimmed.is_empty() {
                    "g502x.png".to_string()
                } else {
                    Path::new(trimmed)
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| "g502x.png".to_string())
                }
            },
        };

        let settings = SettingsConfig {
            notification_mode: NotificationMode::from_ini(
                ini.get("Settings", "NotificationMode"),
                ini.get("Settings", "ShowOSD"),
            ),
            mute_when_focused: ini
                .get("Settings", "MuteWhenFocused")
                .map(parse_bool)
                .unwrap_or(true),
            pause_gpu_when_unfocused: ini
                .get("Settings", "PauseGpuWhenUnfocused")
                .map(parse_bool)
                .unwrap_or(true),
            snap_tap_enabled: ini
                .get("Settings", "SnapTap")
                .map(parse_bool)
                .unwrap_or(false),
            snap_tap_mode: SnapTapMode::from_ini(&ini.get_or("Settings", "SnapTapMode", "games")),
            snap_tap_dwell_ms: ini
                .get("Settings", "SnapTapDwellMs")
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap_or(100),
        };

        let mut profiles = Vec::new();
        let saved_list = ini.get_or("Profiles", "List", "");
        if !saved_list.is_empty() {
            for item in saved_list.split(',') {
                let p = item.trim();
                if !p.is_empty() {
                    profiles.push(p.to_string());
                }
            }
        }
        if profiles.is_empty() {
            profiles.push("Desktop".to_string());
        }

        let auto_switch_enabled = ini
            .get("Profiles", "AutoSwitchEnabled")
            .map(parse_bool)
            .unwrap_or(true);
        let locked_profile = ini.get_or("Profiles", "LockedProfile", "");

        let mut profile_metadata = HashMap::new();
        for prof in &profiles {
            let mut meta = ProfileMeta::default_for(prof);
            let sec = format!("Profile_{prof}");
            if let Some(v) = ini.get(&sec, "TargetExe") {
                meta.target_exe = v.to_string();
            }
            if let Some(v) = ini.get(&sec, "Icon") {
                if prof != "Desktop" && (v == "generic" || v.is_empty()) {
                    meta.icon = "auto".to_string();
                } else {
                    meta.icon = v.to_string();
                }
            }
            if let Some(v) = ini.get(&sec, "IsDefault") {
                meta.is_default = parse_bool(v);
            }
            if let Some(v) = ini.get(&sec, "SwitchOnHover") {
                meta.switch_on_hover = parse_bool(v);
            }
            if let Some(v) = ini.get(&sec, "FocusOnHover") {
                meta.focus_on_hover = parse_bool(v);
            }
            if let Some(v) = ini.get(&sec, "OsdIconOnly") {
                meta.osd_icon_only = parse_bool(v);
            }
            if let Some(v) = ini.get(&sec, "Desc") {
                meta.desc = v.to_string();
            }
            profile_metadata.insert(prof.clone(), meta);
        }

        let def_sc = GlobalShortcutsConfig::default();
        let read_sc = |key: &str, def: &str| -> String {
            let val = ini.get_or("Shortcuts", key, def).trim().to_string();
            if GlobalShortcutsConfig::count_keys(&val) >= 3 {
                val
            } else {
                def.to_string()
            }
        };
        let shortcuts = GlobalShortcutsConfig {
            quick_remap: read_sc("quickRemap", &def_sc.quick_remap),
            create_profile: read_sc("createProfile", &def_sc.create_profile),
            toggle_studio: read_sc("toggleStudio", &def_sc.toggle_studio),
            master_killswitch: read_sc("masterKillswitch", &def_sc.master_killswitch),
            quick_remap_bshift: read_sc("quickRemapBShift", &def_sc.quick_remap_bshift),
        };

        // Load Hardware F-Key assignments (strict 1-to-1 uniqueness).
        let mut button_to_hw_key: HashMap<String, String> = HashMap::new();
        let mut hw_key_to_button: HashMap<String, String> = HashMap::new();
        let mut button_names: HashMap<String, String> = HashMap::new();
        let mut custom_button_names: HashMap<String, String> = HashMap::new();

        // 1. Load explicit [HardwareFKeys] entries first (strict 1-to-1 uniqueness).
        for (btn_id, hw_key) in ini.section_keys("HardwareFKeys") {
            let btn_id = btn_id.trim();
            let hw_key = hw_key.trim();
            if btn_id.is_empty() || hw_key.is_empty() {
                continue;
            }
            if !button_to_hw_key.contains_key(btn_id) && !hw_key_to_button.contains_key(hw_key) {
                button_to_hw_key.insert(btn_id.to_string(), hw_key.to_string());
                hw_key_to_button.insert(hw_key.to_string(), btn_id.to_string());
            }
        }

        // 2. Load buttons from [Buttons] List and [Button_<id>], preferring explicit Key= over defaults.
        let mut all_buttons: HashSet<String> = default_desktop_mappings().into_keys().collect();
        let btn_list_str = ini.get_or("Buttons", "List", "");
        for item in btn_list_str.split(',') {
            let btn_id = item.trim();
            if btn_id.is_empty() {
                continue;
            }
            all_buttons.insert(btn_id.to_string());
            let sec = format!("Button_{btn_id}");
            if let Some(name) = ini.get(&sec, "Name") {
                if !name.is_empty() {
                    button_names.insert(btn_id.to_string(), name.to_string());
                }
            }
            let key = ini
                .get(&sec, "Key")
                .map(|s| s.trim())
                .filter(|s| !s.is_empty());
            if let Some(hkey) = key {
                if !button_to_hw_key.contains_key(btn_id) {
                    if let Some(old_btn) =
                        hw_key_to_button.insert(hkey.to_string(), btn_id.to_string())
                    {
                        if old_btn != btn_id {
                            button_to_hw_key.remove(&old_btn);
                        }
                    }
                    button_to_hw_key.insert(btn_id.to_string(), hkey.to_string());
                }
            }
        }

        // 3. Apply DEFAULT_HARDWARE_FKEYS only for buttons with no explicit assignment in INI.
        for (btn_id, def_fkey) in DEFAULT_HARDWARE_FKEYS {
            if !button_to_hw_key.contains_key(*btn_id) && !hw_key_to_button.contains_key(*def_fkey) {
                button_to_hw_key.insert((*btn_id).to_string(), (*def_fkey).to_string());
                hw_key_to_button.insert((*def_fkey).to_string(), (*btn_id).to_string());
            }
        }

        for (btn_id, name) in ini.section_keys("ButtonNames") {
            if !name.is_empty() {
                button_names.insert(btn_id.clone(), name.clone());
                custom_button_names.insert(btn_id, name);
            }
        }

        // Load mappings for every profile & button across Normal, GShift, GShift2.
        let base_defaults = default_desktop_mappings();
        let mut mappings: HashMap<String, HashMap<String, ButtonMapping>> = HashMap::new();

        for profile in &profiles {
            let mut prof_map = HashMap::new();
            for btn_id in &all_buttons {
                let def = base_defaults
                    .get(btn_id)
                    .cloned()
                    .unwrap_or_else(|| default_button_mapping(btn_id));
                let section = format!("Mapping_{profile}_{btn_id}");

                let normal = load_layer_action(&ini, &section, Layer::Normal, &def.normal);
                let gshift = load_layer_action(&ini, &section, Layer::GShift, &def.gshift);
                let gshift2 = load_layer_action(&ini, &section, Layer::GShift2, &def.normal);

                prof_map.insert(
                    btn_id.clone(),
                    ButtonMapping {
                        normal,
                        gshift,
                        gshift2,
                    },
                );
            }
            mappings.insert(profile.clone(), prof_map);
        }

        // Build ordered button_layouts from [Buttons] List (or defaults) + [Button_*] + [DiagramPoints]
        let default_layouts = default_button_layouts();
        let default_layout_map: HashMap<String, ButtonLayoutDef> = default_layouts
            .iter()
            .cloned()
            .map(|b| (b.id.clone(), b))
            .collect();
        let mut layout_ids: Vec<String> = Vec::new();
        for item in btn_list_str.split(',') {
            let b = item.trim();
            if !b.is_empty() && !layout_ids.iter().any(|x| x == b) {
                layout_ids.push(b.to_string());
            }
        }
        if layout_ids.is_empty() {
            layout_ids = default_layouts.iter().map(|b| b.id.clone()).collect();
        }
        let mut button_layouts: Vec<ButtonLayoutDef> = Vec::with_capacity(layout_ids.len());
        for b_id in layout_ids {
            let def_b = default_layout_map.get(&b_id);
            let sec = format!("Button_{b_id}");
            let name = ini
                .get(&sec, "Name")
                .filter(|s| !s.is_empty())
                .map(|s| s.to_string())
                .or_else(|| button_names.get(&b_id).cloned())
                .or_else(|| def_b.map(|d| d.name.clone()))
                .unwrap_or_else(|| b_id.clone());
            let tag = ini
                .get(&sec, "Tag")
                .filter(|s| !s.is_empty())
                .map(|s| s.to_string())
                .or_else(|| def_b.map(|d| d.tag.clone()))
                .unwrap_or_else(|| b_id.clone());
            let side = ini
                .get(&sec, "Side")
                .filter(|s| !s.is_empty())
                .map(|s| s.to_ascii_lowercase())
                .or_else(|| def_b.map(|d| d.side.clone()))
                .unwrap_or_else(|| "left".to_string());
            let hw_key = button_to_hw_key
                .get(&b_id)
                .cloned()
                .unwrap_or_default();
            let x = ini
                .get("DiagramPoints", &format!("{b_id}_X"))
                .and_then(|s| s.parse::<f32>().ok())
                .or_else(|| def_b.map(|d| d.x))
                .unwrap_or(250.0);
            let y = ini
                .get("DiagramPoints", &format!("{b_id}_Y"))
                .and_then(|s| s.parse::<f32>().ok())
                .or_else(|| def_b.map(|d| d.y))
                .unwrap_or(200.0);
            button_layouts.push(ButtonLayoutDef {
                id: b_id,
                name,
                tag,
                side,
                hw_key,
                x,
                y,
            });
        }

        // Load ActionPresets from [ActionPresets] List and [ActionPreset_<id>]
        let mut action_presets: Vec<ActionPreset> = Vec::new();
        let presets_list = ini.get_or("ActionPresets", "List", "");
        for item in presets_list.split(',') {
            let pid = item.trim();
            if pid.is_empty() {
                continue;
            }
            let sec = format!("ActionPreset_{pid}");
            if !ini.has_section(&sec) {
                continue;
            }
            let action_type = ActionType::from_ini(&ini.get_or(&sec, "Type", "Send"));
            let mut cmd = ini.get_or(&sec, "Cmd", "");
            if action_type == ActionType::Text {
                cmd = unescape_text_cmd(&cmd);
            }
            let name = clean_label(&ini.get_or(&sec, "Name", pid));
            let label = clean_label(&ini.get_or(&sec, "Label", &name));
            let play_type = PlayType::from_ini(&ini.get_or(&sec, "PlayType", "NoRepeat"));
            let repeat_interval_ms = ini
                .get(&sec, "RepeatInterval")
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap_or(50);
            let steps = deserialize_steps(&ini.get_or(&sec, "Steps", ""));
            let seq_press = deserialize_steps(&ini.get_or(&sec, "SeqPress", ""));
            let seq_hold = deserialize_steps(&ini.get_or(&sec, "SeqHold", ""));
            let seq_release = deserialize_steps(&ini.get_or(&sec, "SeqRelease", ""));
            action_presets.push(ActionPreset {
                id: pid.to_string(),
                name,
                label,
                action_type,
                cmd,
                play_type,
                repeat_interval_ms,
                steps,
                seq_press,
                seq_hold,
                seq_release,
            });
        }

        Self {
            config_path,
            ini,
            general,
            settings,
            profiles,
            auto_switch_enabled,
            locked_profile,
            profile_metadata,
            shortcuts,
            button_to_hw_key,
            hw_key_to_button,
            mappings,
            button_names,
            custom_button_names,
            button_layouts,
            action_presets,
        }
    }

    pub fn resolve_button_id(&self, key_or_fkey: &str) -> Option<String> {
        if let Some(btn) = self.hw_key_to_button.get(key_or_fkey) {
            return Some(btn.clone());
        }
        // Case-insensitive lookup in hw_key_to_button
        for (k, v) in &self.hw_key_to_button {
            if k.eq_ignore_ascii_case(key_or_fkey) {
                return Some(v.clone());
            }
        }
        let alias = resolve_key_alias(key_or_fkey);
        if let Some(btn) = self.hw_key_to_button.get(alias) {
            return Some(btn.clone());
        }
        if self.button_to_hw_key.contains_key(alias) {
            return Some(alias.to_string());
        }
        None
    }

    pub fn has_hardware_key(&self, key_name: &str) -> bool {
        if self
            .hw_key_to_button
            .keys()
            .any(|k| k.eq_ignore_ascii_case(key_name))
        {
            return true;
        }
        let alias = resolve_key_alias(key_name);
        self.hw_key_to_button.contains_key(alias) || self.button_to_hw_key.contains_key(alias)
    }

    pub fn get_button_mapping(&self, profile: &str, btn_id: &str) -> ButtonMapping {
        if let Some(prof_map) = self.mappings.get(profile) {
            if let Some(mapping) = prof_map.get(btn_id) {
                return mapping.clone();
            }
        }
        default_button_mapping(btn_id)
    }

    pub fn button_display_name(&self, btn_id: &str) -> String {
        if let Some(name) = self.button_names.get(btn_id) {
            return name.clone();
        }
        match btn_id {
            "Middle" => "Middle Click".to_string(),
            "Back" => "Back Button".to_string(),
            "Forward" => "Forward Button".to_string(),
            "DpiShift" => "B-Shift / Sniper".to_string(),
            "TiltLeft" => "Wheel Tilt Left".to_string(),
            "TiltRight" => "Wheel Tilt Right".to_string(),
            "ProfileCycle" => "Profile Cycle".to_string(),
            "G8" => "DPI Up (G8)".to_string(),
            "G7" => "DPI Down (G7)".to_string(),
            "WheelUp" => "Scroll Up".to_string(),
            "WheelDown" => "Scroll Down".to_string(),
            "LeftClick" => "Left Click".to_string(),
            "RightClick" => "Right Click".to_string(),
            other => other.to_string(),
        }
    }

    /// Matches DEFAULT_CARD_BADGES + customButtonNames in web/app.js.
    pub fn card_badge_label(&self, btn_id: &str) -> String {
        if let Some(name) = self.custom_button_names.get(btn_id) {
            let trimmed = name.trim();
            if !trimmed.is_empty() {
                return trimmed.to_string();
            }
        }
        match btn_id {
            "LeftClick" => "M1".to_string(),
            "G8" => "G8".to_string(),
            "G7" => "G7".to_string(),
            "DpiShift" => "DPI Shift".to_string(),
            "Forward" => "G5".to_string(),
            "Back" => "G4".to_string(),
            "RightClick" => "M2".to_string(),
            "TiltLeft" => "Tilt Left".to_string(),
            "WheelUp" => "Scroll Up".to_string(),
            "Middle" => "Wheel Click".to_string(),
            "WheelDown" => "Scroll Down".to_string(),
            "TiltRight" => "Tilt Right".to_string(),
            "ProfileCycle" => "G9".to_string(),
            other => self
                .button_layouts
                .iter()
                .find(|b| b.id == other)
                .map(|b| b.tag.clone())
                .unwrap_or_else(|| other.to_string()),
        }
    }

    /// Hotspot pin label shown above each circle on the mouse diagram.
    pub fn hotspot_pin_label(&self, btn_id: &str) -> String {
        if let Some(name) = self.custom_button_names.get(btn_id) {
            let trimmed = name.trim();
            if !trimmed.is_empty() {
                return trimmed.to_string();
            }
        }
        self.button_layouts
            .iter()
            .find(|b| b.id == btn_id)
            .map(|b| b.tag.clone())
            .unwrap_or_else(|| btn_id.to_string())
    }

    pub fn has_profile(&self, name: &str) -> bool {
        self.profiles.iter().any(|p| p == name)
    }

    pub fn default_profile_name(&self) -> &str {
        for prof in &self.profiles {
            if let Some(meta) = self.profile_metadata.get(prof) {
                if meta.is_default {
                    return prof.as_str();
                }
            }
        }
        if self.has_profile(&self.general.default_profile) {
            &self.general.default_profile
        } else {
            self.profiles
                .first()
                .map(|s| s.as_str())
                .unwrap_or("Desktop")
        }
    }

    pub fn has_any_hover_profile(&self) -> bool {
        self.profile_metadata.values().any(|m| m.switch_on_hover)
    }

    pub fn find_profile_for_process(&self, proc_name: &str, hover_only: bool) -> Option<String> {
        let clean_proc = strip_exe_suffix(proc_name.trim());
        if clean_proc.is_empty() {
            return None;
        }
        for prof in &self.profiles {
            let meta = self.profile_metadata.get(prof);
            if hover_only && !meta.map(|m| m.switch_on_hover).unwrap_or(false) {
                continue;
            }
            if let Some(m) = meta {
                if !m.target_exe.is_empty() {
                    for part in m.target_exe.split(',') {
                        let exe = strip_exe_suffix(part.trim());
                        if !exe.is_empty() && exe.eq_ignore_ascii_case(clean_proc) {
                            return Some(prof.clone());
                        }
                    }
                }
            }
            if prof != "Desktop" && prof.eq_ignore_ascii_case(clean_proc) {
                return Some(prof.clone());
            }
        }
        None
    }

    pub fn profile_has_target_exe(&self, profile: &str) -> bool {
        self.profile_metadata
            .get(profile)
            .map(|m| !m.target_exe.is_empty())
            .unwrap_or(false)
    }

    pub fn save_button_layer(
        &mut self,
        profile: &str,
        btn_id: &str,
        mut layer: Layer,
        action: ActionDef,
    ) -> io::Result<()> {
        if action.is_shift_modifier() {
            layer = Layer::Normal;
        }

        let entry = self
            .mappings
            .entry(profile.to_string())
            .or_default()
            .entry(btn_id.to_string())
            .or_insert_with(|| default_button_mapping(btn_id));
        *entry.for_layer_mut(layer) = action.clone();

        let section = format!("Mapping_{profile}_{btn_id}");
        let pfx = layer.ini_prefix();
        self.ini
            .set(&section, &format!("{pfx}Type"), action.action_type.as_ini());
        let saved_cmd = if action.action_type == ActionType::Text {
            escape_text_cmd(&action.cmd)
        } else {
            action.cmd.clone()
        };
        self.ini.set(&section, &format!("{pfx}Cmd"), saved_cmd);
        self.ini
            .set(&section, &format!("{pfx}Label"), action.label.clone());
        self.ini
            .set(&section, &format!("{pfx}PlayType"), action.play_type.as_ini());
        self.ini.set(
            &section,
            &format!("{pfx}RepeatInterval"),
            action.repeat_interval_ms.to_string(),
        );
        self.ini
            .set(&section, &format!("{pfx}Steps"), serialize_steps(&action.steps));
        self.ini.set(
            &section,
            &format!("{pfx}SeqPress"),
            serialize_steps(&action.seq_press),
        );
        self.ini.set(
            &section,
            &format!("{pfx}SeqHold"),
            serialize_steps(&action.seq_hold),
        );
        self.ini.set(
            &section,
            &format!("{pfx}SeqRelease"),
            serialize_steps(&action.seq_release),
        );

        self.ini.save(&self.config_path)
    }

    pub fn save_profile_config(&mut self) -> io::Result<()> {
        self.ini
            .set("Profiles", "List", self.profiles.join(","));
        self.ini.set(
            "Profiles",
            "AutoSwitchEnabled",
            if self.auto_switch_enabled { "1" } else { "0" },
        );
        self.ini
            .set("Profiles", "LockedProfile", self.locked_profile.clone());

        for prof in &self.profiles {
            if let Some(meta) = self.profile_metadata.get(prof) {
                let sec = format!("Profile_{prof}");
                self.ini.set(&sec, "TargetExe", meta.target_exe.clone());
                self.ini.set(&sec, "Icon", meta.icon.clone());
                self.ini
                    .set(&sec, "IsDefault", if meta.is_default { "1" } else { "0" });
                self.ini.set(
                    &sec,
                    "SwitchOnHover",
                    if meta.switch_on_hover { "1" } else { "0" },
                );
                self.ini.set(
                    &sec,
                    "FocusOnHover",
                    if meta.focus_on_hover { "1" } else { "0" },
                );
                self.ini.set(
                    &sec,
                    "OsdIconOnly",
                    if meta.osd_icon_only { "1" } else { "0" },
                );
                self.ini.set(&sec, "Desc", meta.desc.clone());
            }
        }
        self.ini.save(&self.config_path)
    }

    pub fn add_profile(&mut self, name: &str, target_exe: &str) -> io::Result<bool> {
        let name = name.trim();
        if name.is_empty() || self.profiles.iter().any(|p| p.eq_ignore_ascii_case(name)) {
            return Ok(false);
        }
        let mut meta = ProfileMeta::default_for(name);
        meta.target_exe = target_exe.to_string();
        meta.is_default = false;
        self.profiles.push(name.to_string());
        self.profile_metadata.insert(name.to_string(), meta);
        self.mappings
            .insert(name.to_string(), default_desktop_mappings());
        self.save_profile_config()?;
        Ok(true)
    }

    pub fn save_snap_tap(&mut self, enabled: bool) -> io::Result<()> {
        self.settings.snap_tap_enabled = enabled;
        self.ini
            .set("Settings", "SnapTap", if enabled { "1" } else { "0" });
        self.ini.save(&self.config_path)
    }

    pub fn save_interception(&mut self, enabled: bool) -> io::Result<()> {
        self.general.use_interception_driver = enabled;
        self.ini.set(
            "General",
            "UseInterceptionDriver",
            if enabled { "1" } else { "0" },
        );
        self.ini.save(&self.config_path)
    }

    pub fn save_run_at_startup(&mut self, enabled: bool) -> io::Result<()> {
        self.general.run_at_startup = enabled;
        self.ini
            .set("General", "RunAtStartup", if enabled { "1" } else { "0" });
        self.ini.save(&self.config_path)
    }

    pub fn reset_button_to_default(&mut self, profile: &str, btn_id: &str) -> io::Result<()> {
        let def = default_button_mapping(btn_id);
        self.save_button_layer(profile, btn_id, Layer::Normal, def.normal)?;
        self.save_button_layer(profile, btn_id, Layer::GShift, def.gshift)?;
        self.save_button_layer(profile, btn_id, Layer::GShift2, def.gshift2)
    }

    pub fn save_diagram_points(&mut self, points: &HashMap<String, (f32, f32)>) -> io::Result<()> {
        for (btn_id, &(x, y)) in points {
            let rx = x.round();
            let ry = y.round();
            self.ini
                .set("DiagramPoints", &format!("{btn_id}_X"), (rx as i32).to_string());
            self.ini
                .set("DiagramPoints", &format!("{btn_id}_Y"), (ry as i32).to_string());
            if let Some(layout) = self.button_layouts.iter_mut().find(|b| b.id == *btn_id) {
                layout.x = rx;
                layout.y = ry;
            }
        }
        self.ini.save(&self.config_path)
    }

    pub fn update_button_config(
        &mut self,
        btn_id: &str,
        name: &str,
        tag: &str,
        side: &str,
        hw_key: &str,
    ) -> io::Result<()> {
        let name = name.trim();
        let tag = tag.trim();
        let side = if side.eq_ignore_ascii_case("right") {
            "right"
        } else {
            "left"
        };
        let hw_key = hw_key.trim();

        // Enforce strict 1-to-1 hardware key uniqueness across all buttons
        if !hw_key.is_empty() {
            let prev_owners: Vec<String> = self
                .button_to_hw_key
                .iter()
                .filter(|(b, k)| b.as_str() != btn_id && k.eq_ignore_ascii_case(hw_key))
                .map(|(b, _)| b.clone())
                .collect();
            for owner in prev_owners {
                self.button_to_hw_key.remove(&owner);
                self.ini.set(&format!("Button_{owner}"), "Key", "");
                if let Some(b) = self.button_layouts.iter_mut().find(|x| x.id == owner) {
                    b.hw_key.clear();
                }
            }
        }

        if let Some(old_key) = self.button_to_hw_key.remove(btn_id) {
            self.hw_key_to_button.remove(&old_key);
        }
        if !hw_key.is_empty() {
            self.button_to_hw_key
                .insert(btn_id.to_string(), hw_key.to_string());
            self.hw_key_to_button
                .insert(hw_key.to_string(), btn_id.to_string());
        }

        self.button_names.insert(btn_id.to_string(), name.to_string());
        let sec = format!("Button_{btn_id}");
        self.ini.set(&sec, "Name", name);
        self.ini.set(&sec, "Tag", tag);
        self.ini.set(&sec, "Side", side);
        self.ini.set(&sec, "Key", hw_key);

        if let Some(layout) = self.button_layouts.iter_mut().find(|b| b.id == btn_id) {
            layout.name = name.to_string();
            layout.tag = tag.to_string();
            layout.side = side.to_string();
            layout.hw_key = hw_key.to_string();
        } else {
            self.button_layouts.push(ButtonLayoutDef {
                id: btn_id.to_string(),
                name: name.to_string(),
                tag: tag.to_string(),
                side: side.to_string(),
                hw_key: hw_key.to_string(),
                x: 250.0,
                y: 200.0,
            });
            let ids: Vec<String> = self.button_layouts.iter().map(|b| b.id.clone()).collect();
            self.ini.set("Buttons", "List", ids.join(","));
        }

        // Rebuild [HardwareFKeys] cleanly
        self.ini.delete_section("HardwareFKeys");
        let mut pairs: Vec<(&String, &String)> = self.button_to_hw_key.iter().collect();
        pairs.sort_by_key(|(b, _)| *b);
        for (b, k) in pairs {
            self.ini.set("HardwareFKeys", b, k);
        }

        self.ini.save(&self.config_path)
    }

    /// Reset all button hardware keys to their native defaults instead of F13–F24.
    pub fn reset_hardware_keys_to_defaults(&mut self) -> io::Result<()> {
        self.button_to_hw_key.clear();
        self.hw_key_to_button.clear();

        let mut defaults: Vec<(&str, &str)> = vec![
            ("LeftClick", "LeftClick"),
            ("RightClick", "RightClick"),
        ];
        defaults.extend_from_slice(DEFAULT_HARDWARE_FKEYS);

        // Clear Key= on all known buttons first
        for layout in &mut self.button_layouts {
            layout.hw_key.clear();
            self.ini.set(&format!("Button_{}", layout.id), "Key", "");
        }

        // Apply native defaults
        for (btn_id, def_key) in defaults {
            self.button_to_hw_key
                .insert(btn_id.to_string(), def_key.to_string());
            self.hw_key_to_button
                .insert(def_key.to_string(), btn_id.to_string());
            self.ini.set(&format!("Button_{btn_id}"), "Key", def_key);
            if let Some(layout) = self.button_layouts.iter_mut().find(|b| b.id == btn_id) {
                layout.hw_key = def_key.to_string();
            }
        }

        // Rebuild [HardwareFKeys] cleanly
        self.ini.delete_section("HardwareFKeys");
        let mut pairs: Vec<(&String, &String)> = self.button_to_hw_key.iter().collect();
        pairs.sort_by_key(|(b, _)| *b);
        for (b, k) in pairs {
            self.ini.set("HardwareFKeys", b, k);
        }

        self.ini.save(&self.config_path)
    }

    pub fn delete_profile(&mut self, name: &str) -> io::Result<bool> {
        if name.eq_ignore_ascii_case("Desktop") {
            return Ok(false);
        }
        let is_default = self
            .profile_metadata
            .get(name)
            .map(|m| m.is_default)
            .unwrap_or(false);
        if is_default {
            return Ok(false);
        }
        let before = self.profiles.len();
        self.profiles.retain(|p| p != name);
        if self.profiles.len() == before {
            return Ok(false);
        }
        self.profile_metadata.remove(name);
        if let Some(prof_map) = self.mappings.remove(name) {
            for btn_id in prof_map.keys() {
                self.ini.delete_section(&format!("Mapping_{name}_{btn_id}"));
            }
        }
        self.ini.delete_section(&format!("Profile_{name}"));
        if self.locked_profile == name {
            self.locked_profile.clear();
        }
        self.save_profile_config()?;
        Ok(true)
    }

    pub fn rename_profile(&mut self, old_name: &str, new_name: &str) -> io::Result<bool> {
        let new_name = new_name.trim();
        if old_name.eq_ignore_ascii_case("Desktop")
            || new_name.is_empty()
            || old_name == new_name
            || !self.has_profile(old_name)
            || self.profiles.iter().any(|p| p.eq_ignore_ascii_case(new_name))
        {
            return Ok(false);
        }
        if let Some(pos) = self.profiles.iter().position(|p| p == old_name) {
            self.profiles[pos] = new_name.to_string();
        }
        if let Some(meta) = self.profile_metadata.remove(old_name) {
            self.profile_metadata.insert(new_name.to_string(), meta);
        }
        self.ini.delete_section(&format!("Profile_{old_name}"));

        if let Some(prof_map) = self.mappings.remove(old_name) {
            for btn_id in prof_map.keys() {
                self.ini
                    .delete_section(&format!("Mapping_{old_name}_{btn_id}"));
            }
            self.mappings.insert(new_name.to_string(), prof_map.clone());
            for (btn_id, bm) in prof_map {
                self.save_button_layer(new_name, &btn_id, Layer::Normal, bm.normal)?;
                self.save_button_layer(new_name, &btn_id, Layer::GShift, bm.gshift)?;
                self.save_button_layer(new_name, &btn_id, Layer::GShift2, bm.gshift2)?;
            }
        }
        if self.locked_profile == old_name {
            self.locked_profile = new_name.to_string();
        }
        self.save_profile_config()?;
        Ok(true)
    }

    pub fn update_profile_meta(&mut self, name: &str, meta: ProfileMeta) -> io::Result<()> {
        if !self.has_profile(name) {
            return Ok(());
        }
        self.profile_metadata.insert(name.to_string(), meta);
        self.save_profile_config()
    }

    pub fn save_general_settings(&mut self) -> io::Result<()> {
        self.ini
            .set("General", "DefaultProfile", self.general.default_profile.clone());
        self.ini.set(
            "General",
            "GameKeyDelay",
            self.general.game_key_delay_ms.to_string(),
        );
        self.ini.set(
            "General",
            "UseInterceptionDriver",
            if self.general.use_interception_driver {
                "1"
            } else {
                "0"
            },
        );
        self.ini.set(
            "General",
            "RunAtStartup",
            if self.general.run_at_startup {
                "1"
            } else {
                "0"
            },
        );
        self.ini.set(
            "General",
            "FocusOnHoverMode",
            self.general.focus_on_hover_mode.as_ini(),
        );
        self.ini.set(
            "General",
            "FocusOnHoverDelay",
            self.general.focus_on_hover_delay_ms.clamp(0, 1000).to_string(),
        );
        self.ini.set(
            "General",
            "SwitchOnHoverAll",
            if self.general.switch_on_hover_all {
                "1"
            } else {
                "0"
            },
        );
        self.ini
            .set("General", "MouseImage", self.general.mouse_image.clone());
        self.ini.save(&self.config_path)
    }

    pub fn save_app_settings(&mut self) -> io::Result<()> {
        let notif_str = match self.settings.notification_mode {
            NotificationMode::Text => "text",
            NotificationMode::Icon => "icon",
            NotificationMode::Disabled => "disabled",
        };
        self.ini.set("Settings", "NotificationMode", notif_str);
        self.ini.set(
            "Settings",
            "ShowOSD",
            if self.settings.notification_mode == NotificationMode::Disabled {
                "0"
            } else {
                "1"
            },
        );
        self.ini.set(
            "Settings",
            "MuteWhenFocused",
            if self.settings.mute_when_focused {
                "1"
            } else {
                "0"
            },
        );
        self.ini.set(
            "Settings",
            "PauseGpuWhenUnfocused",
            if self.settings.pause_gpu_when_unfocused {
                "1"
            } else {
                "0"
            },
        );
        self.ini.set(
            "Settings",
            "SnapTap",
            if self.settings.snap_tap_enabled {
                "1"
            } else {
                "0"
            },
        );
        self.ini
            .set("Settings", "SnapTapMode", self.settings.snap_tap_mode.as_ini());
        self.ini.set(
            "Settings",
            "SnapTapDwellMs",
            self.settings.snap_tap_dwell_ms.to_string(),
        );
        self.ini.save(&self.config_path)
    }

    pub fn save_shortcuts(&mut self, shortcuts: GlobalShortcutsConfig) -> io::Result<bool> {
        let entries = [
            ("quickRemap", shortcuts.quick_remap.trim()),
            ("createProfile", shortcuts.create_profile.trim()),
            ("toggleStudio", shortcuts.toggle_studio.trim()),
            ("masterKillswitch", shortcuts.master_killswitch.trim()),
            ("quickRemapBShift", shortcuts.quick_remap_bshift.trim()),
        ];
        let mut seen = HashSet::new();
        for (_, val) in entries {
            if GlobalShortcutsConfig::count_keys(val) < 3 {
                return Ok(false);
            }
            if !seen.insert(val.to_ascii_lowercase()) {
                return Ok(false);
            }
        }
        for (key, val) in entries {
            self.ini.set("Shortcuts", key, val);
        }
        self.shortcuts = shortcuts;
        self.ini.save(&self.config_path)?;
        Ok(true)
    }

    pub fn save_action_preset(&mut self, preset: ActionPreset) -> io::Result<()> {
        if let Some(existing) = self.action_presets.iter_mut().find(|p| p.id == preset.id) {
            *existing = preset.clone();
        } else {
            self.action_presets.push(preset.clone());
        }
        let ids: Vec<String> = self.action_presets.iter().map(|p| p.id.clone()).collect();
        self.ini.set("ActionPresets", "List", ids.join(","));

        let sec = format!("ActionPreset_{}", preset.id);
        self.ini.set(&sec, "Name", preset.name);
        self.ini.set(&sec, "Label", preset.label);
        self.ini.set(&sec, "Type", preset.action_type.as_ini());
        let saved_cmd = if preset.action_type == ActionType::Text {
            escape_text_cmd(&preset.cmd)
        } else {
            preset.cmd
        };
        self.ini.set(&sec, "Cmd", saved_cmd);
        self.ini.set(&sec, "PlayType", preset.play_type.as_ini());
        self.ini.set(
            &sec,
            "RepeatInterval",
            preset.repeat_interval_ms.to_string(),
        );
        self.ini.set(&sec, "Color", "none");
        self.ini.set(&sec, "Steps", serialize_steps(&preset.steps));
        self.ini
            .set(&sec, "SeqPress", serialize_steps(&preset.seq_press));
        self.ini
            .set(&sec, "SeqHold", serialize_steps(&preset.seq_hold));
        self.ini
            .set(&sec, "SeqRelease", serialize_steps(&preset.seq_release));
        self.ini.save(&self.config_path)
    }

    pub fn delete_action_preset(&mut self, id: &str) -> io::Result<()> {
        self.action_presets.retain(|p| p.id != id);
        let ids: Vec<String> = self.action_presets.iter().map(|p| p.id.clone()).collect();
        self.ini.set("ActionPresets", "List", ids.join(","));
        self.ini.delete_section(&format!("ActionPreset_{id}"));
        self.ini.save(&self.config_path)
    }
}

fn load_layer_action(ini: &IniDocument, section: &str, layer: Layer, def: &ActionDef) -> ActionDef {
    let pfx = layer.ini_prefix();
    let action_type = ActionType::from_ini(&ini.get_or(
        section,
        &format!("{pfx}Type"),
        def.action_type.as_ini(),
    ));
    let mut cmd = ini.get_or(section, &format!("{pfx}Cmd"), &def.cmd);
    if action_type == ActionType::Text {
        cmd = unescape_text_cmd(&cmd);
    }
    let label = clean_label(&ini.get_or(section, &format!("{pfx}Label"), &def.label));
    let play_type = PlayType::from_ini(&ini.get_or(
        section,
        &format!("{pfx}PlayType"),
        "NoRepeat",
    ));
    let repeat_interval_ms = ini
        .get(section, &format!("{pfx}RepeatInterval"))
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(50);

    let steps = deserialize_steps(&ini.get_or(section, &format!("{pfx}Steps"), ""));
    let seq_press = deserialize_steps(&ini.get_or(section, &format!("{pfx}SeqPress"), ""));
    let seq_hold = deserialize_steps(&ini.get_or(section, &format!("{pfx}SeqHold"), ""));
    let seq_release = deserialize_steps(&ini.get_or(section, &format!("{pfx}SeqRelease"), ""));

    ActionDef {
        action_type,
        cmd,
        label,
        play_type,
        repeat_interval_ms,
        steps,
        seq_press,
        seq_hold,
        seq_release,
    }
}

fn strip_exe_suffix(s: &str) -> &str {
    if s.len() > 4 && s[s.len() - 4..].eq_ignore_ascii_case(".exe") {
        &s[..s.len() - 4]
    } else {
        s
    }
}
