use crate::config::{ActionDef, ActionType};

#[derive(Debug, Clone, Copy)]
pub struct CatalogItem {
    pub name: &'static str,
    pub action_type: ActionType,
    pub cmd: &'static str,
    pub label: &'static str,
    pub badge: &'static str,
}

impl CatalogItem {
    pub fn to_action_def(self) -> ActionDef {
        match self.action_type {
            ActionType::Send => ActionDef::send(self.cmd, self.label),
            ActionType::Default => ActionDef::default_action(self.cmd, self.label),
            ActionType::Special => ActionDef::special(self.cmd, self.label),
            _ => ActionDef::send(self.cmd, self.label),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct CatalogCategory {
    pub name: &'static str,
    pub items: &'static [CatalogItem],
}

pub const CATALOG_CATEGORIES: &[CatalogCategory] = &[
    CatalogCategory {
        name: "Mouse Clicks & Actions",
        items: &[
            CatalogItem { name: "Left Click", action_type: ActionType::Send, cmd: "{LButton}", label: "Left Click", badge: "M1" },
            CatalogItem { name: "Right Click", action_type: ActionType::Send, cmd: "{RButton}", label: "Right Click", badge: "M2" },
            CatalogItem { name: "Middle Click", action_type: ActionType::Send, cmd: "{MButton}", label: "Middle Click", badge: "M3" },
            CatalogItem { name: "Double Click", action_type: ActionType::Send, cmd: "{DoubleClick}", label: "Double Click", badge: "2x" },
            CatalogItem { name: "Triple Click", action_type: ActionType::Send, cmd: "{TripleClick}", label: "Triple Click", badge: "3x" },
            CatalogItem { name: "Back (Mouse 4)", action_type: ActionType::Send, cmd: "{XButton1}", label: "Mouse Back", badge: "M4" },
            CatalogItem { name: "Forward (Mouse 5)", action_type: ActionType::Send, cmd: "{XButton2}", label: "Mouse Forward", badge: "M5" },
            CatalogItem { name: "Scroll Up", action_type: ActionType::Default, cmd: "{WheelUp}", label: "Scroll Up", badge: "W+" },
            CatalogItem { name: "Scroll Down", action_type: ActionType::Default, cmd: "{WheelDown}", label: "Scroll Down", badge: "W-" },
        ],
    },
    CatalogCategory {
        name: "System & Window",
        items: &[
            CatalogItem { name: "Snap Win Left", action_type: ActionType::Send, cmd: "#{Left}", label: "Snap Win Left", badge: "Win+Left" },
            CatalogItem { name: "Snap Win Right", action_type: ActionType::Send, cmd: "#{Right}", label: "Snap Win Right", badge: "Win+Right" },
            CatalogItem { name: "Maximize Window", action_type: ActionType::Send, cmd: "#{Up}", label: "Maximize Win", badge: "Win+Up" },
            CatalogItem { name: "Minimize Window", action_type: ActionType::Send, cmd: "#{Down}", label: "Minimize Win", badge: "Win+Down" },
            CatalogItem { name: "Close Window", action_type: ActionType::Send, cmd: "!{F4}", label: "Close Window", badge: "Alt+F4" },
            CatalogItem { name: "Show Desktop", action_type: ActionType::Send, cmd: "#d", label: "Show Desktop", badge: "Win+D" },
            CatalogItem { name: "Task View", action_type: ActionType::Send, cmd: "#{Tab}", label: "Task View", badge: "Win+Tab" },
            CatalogItem { name: "Next Virtual Desktop", action_type: ActionType::Send, cmd: "^#{Right}", label: "Next Desktop", badge: "Ctrl+Win+R" },
            CatalogItem { name: "Prev Virtual Desktop", action_type: ActionType::Send, cmd: "^#{Left}", label: "Prev Desktop", badge: "Ctrl+Win+L" },
            CatalogItem { name: "Screenshot Region", action_type: ActionType::Send, cmd: "#+s", label: "Screenshot", badge: "Win+Shift+S" },
        ],
    },
    CatalogCategory {
        name: "Edit & Clipboard",
        items: &[
            CatalogItem { name: "Copy", action_type: ActionType::Send, cmd: "^c", label: "Copy", badge: "Ctrl+C" },
            CatalogItem { name: "Cut", action_type: ActionType::Send, cmd: "^x", label: "Cut", badge: "Ctrl+X" },
            CatalogItem { name: "Paste", action_type: ActionType::Send, cmd: "^v", label: "Paste", badge: "Ctrl+V" },
            CatalogItem { name: "Paste Plain Text", action_type: ActionType::Send, cmd: "^+v", label: "Paste Plain", badge: "Ctrl+Shift+V" },
            CatalogItem { name: "Undo", action_type: ActionType::Send, cmd: "^z", label: "Undo", badge: "Ctrl+Z" },
            CatalogItem { name: "Redo", action_type: ActionType::Send, cmd: "^y", label: "Redo", badge: "Ctrl+Y" },
            CatalogItem { name: "Select All", action_type: ActionType::Send, cmd: "^a", label: "Select All", badge: "Ctrl+A" },
            CatalogItem { name: "Find", action_type: ActionType::Send, cmd: "^f", label: "Find", badge: "Ctrl+F" },
            CatalogItem { name: "Save", action_type: ActionType::Send, cmd: "^s", label: "Save", badge: "Ctrl+S" },
            CatalogItem { name: "Enter", action_type: ActionType::Send, cmd: "{Enter}", label: "Enter", badge: "Enter" },
            CatalogItem { name: "Escape", action_type: ActionType::Send, cmd: "{Escape}", label: "Escape", badge: "Esc" },
        ],
    },
    CatalogCategory {
        name: "Browser",
        items: &[
            CatalogItem { name: "Browser Back", action_type: ActionType::Send, cmd: "!{Left}", label: "Browser Back", badge: "Alt+Left" },
            CatalogItem { name: "Browser Forward", action_type: ActionType::Send, cmd: "!{Right}", label: "Browser Forward", badge: "Alt+Right" },
            CatalogItem { name: "New Tab", action_type: ActionType::Send, cmd: "^t", label: "New Tab", badge: "Ctrl+T" },
            CatalogItem { name: "Close Tab", action_type: ActionType::Send, cmd: "^w", label: "Close Tab", badge: "Ctrl+W" },
            CatalogItem { name: "Reopen Closed Tab", action_type: ActionType::Send, cmd: "^+t", label: "Reopen Tab", badge: "Ctrl+Shift+T" },
            CatalogItem { name: "Next Tab", action_type: ActionType::Send, cmd: "^{Tab}", label: "Next Tab", badge: "Ctrl+Tab" },
            CatalogItem { name: "Prev Tab", action_type: ActionType::Send, cmd: "^+{Tab}", label: "Prev Tab", badge: "Ctrl+Shift+Tab" },
            CatalogItem { name: "Refresh", action_type: ActionType::Send, cmd: "{F5}", label: "Refresh", badge: "F5" },
            CatalogItem { name: "Zoom In", action_type: ActionType::Send, cmd: "^{+}", label: "Zoom In", badge: "Ctrl++" },
            CatalogItem { name: "Zoom Out", action_type: ActionType::Send, cmd: "^-", label: "Zoom Out", badge: "Ctrl+-" },
            CatalogItem { name: "Reset Zoom", action_type: ActionType::Send, cmd: "^0", label: "Reset Zoom", badge: "Ctrl+0" },
        ],
    },
    CatalogCategory {
        name: "Media & Volume",
        items: &[
            CatalogItem { name: "Volume Up", action_type: ActionType::Send, cmd: "{Volume_Up 2}", label: "Volume Up", badge: "VOL+" },
            CatalogItem { name: "Volume Down", action_type: ActionType::Send, cmd: "{Volume_Down 2}", label: "Volume Down", badge: "VOL-" },
            CatalogItem { name: "Mute Audio", action_type: ActionType::Send, cmd: "{Volume_Mute}", label: "Mute", badge: "MUTE" },
            CatalogItem { name: "Play / Pause", action_type: ActionType::Send, cmd: "{Media_Play_Pause}", label: "Play / Pause", badge: "PLAY" },
            CatalogItem { name: "Next Track", action_type: ActionType::Send, cmd: "{Media_Next}", label: "Next Track", badge: "NEXT" },
            CatalogItem { name: "Prev Track", action_type: ActionType::Send, cmd: "{Media_Prev}", label: "Prev Track", badge: "PREV" },
        ],
    },
    CatalogCategory {
        name: "B-Shift & Special",
        items: &[
            CatalogItem { name: "B-Shift 1 Layer", action_type: ActionType::Special, cmd: "GShift1", label: "B-Shift 1 Layer", badge: "SHIFT 1" },
            CatalogItem { name: "B-Shift 2 Layer", action_type: ActionType::Special, cmd: "GShift2", label: "B-Shift 2 Layer", badge: "SHIFT 2" },
            CatalogItem { name: "Next Profile (Cycle)", action_type: ActionType::Special, cmd: "CycleProfile", label: "Next Profile", badge: "CYCLE" },
            CatalogItem { name: "Toggle Rapid Fire", action_type: ActionType::Special, cmd: "ToggleRapidFire", label: "Rapid Fire", badge: "AUTO" },
            CatalogItem { name: "DPI Up (HID++)", action_type: ActionType::Special, cmd: "DpiUp", label: "DPI Up", badge: "DPI+" },
            CatalogItem { name: "DPI Down (HID++)", action_type: ActionType::Special, cmd: "DpiDown", label: "DPI Down", badge: "DPI-" },
            CatalogItem { name: "Cycle DPI (HID++)", action_type: ActionType::Special, cmd: "DpiCycle", label: "Cycle DPI", badge: "DPI" },
            CatalogItem { name: "DPI Shift (Hold)", action_type: ActionType::Special, cmd: "DpiShift", label: "DPI Shift", badge: "SNIPER" },
            CatalogItem { name: "Ctrl (Holdable)", action_type: ActionType::Send, cmd: "{Ctrl}", label: "Ctrl", badge: "CTRL" },
            CatalogItem { name: "Shift (Holdable)", action_type: ActionType::Send, cmd: "{Shift}", label: "Shift", badge: "SHIFT" },
            CatalogItem { name: "Alt (Holdable)", action_type: ActionType::Send, cmd: "{Alt}", label: "Alt", badge: "ALT" },
        ],
    },
];
