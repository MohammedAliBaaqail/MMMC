use mmmc_core::config::ini::IniDocument;
use mmmc_core::config::{
    ActionDef, ActionType, AppConfig, Layer, MacroStep, PlayType, SnapTapMode, StepAction,
};
use mmmc_core::engine::quick_remap::{QuickRemapMode, QuickRemapOutcome};
use mmmc_core::engine::snaptap::{SnapKey, SnapTap};
use mmmc_core::engine::{EngineCallbacks, EngineEvent, NoopCallbacks, ProfileEngine};
use mmmc_core::injector::InputInjector;
use mmmc_core::keys::{
    alt_key, ctrl_key, lwin_key, parse_ahk_command, parse_key_name, shift_key, KeyTarget,
    MouseButton, ParsedCommand, WheelDir,
};
use parking_lot::Mutex;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, PartialEq, Eq)]
enum MockOp {
    Down(KeyTarget),
    Up(KeyTarget),
    Wheel(WheelDir),
    Text(String),
    Beep(u32, u32),
}

#[derive(Default)]
struct MockInjector {
    ops: Mutex<Vec<MockOp>>,
    phys_down: Mutex<HashSet<KeyTarget>>,
    logical_down: Mutex<HashSet<KeyTarget>>,
}

impl MockInjector {
    fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    fn take_ops(&self) -> Vec<MockOp> {
        std::mem::take(&mut *self.ops.lock())
    }

    fn ops(&self) -> Vec<MockOp> {
        self.ops.lock().clone()
    }

    fn set_phys_down(&self, target: KeyTarget, down: bool) {
        let mut set = self.phys_down.lock();
        if down {
            set.insert(target);
        } else {
            set.remove(&target);
        }
    }
}

impl InputInjector for MockInjector {
    fn key_down(&self, target: KeyTarget) {
        self.ops.lock().push(MockOp::Down(target));
        self.logical_down.lock().insert(target);
    }

    fn key_up(&self, target: KeyTarget) {
        self.ops.lock().push(MockOp::Up(target));
        self.logical_down.lock().remove(&target);
    }

    fn wheel(&self, dir: WheelDir) {
        self.ops.lock().push(MockOp::Wheel(dir));
    }

    fn send_text(&self, text: &str) {
        self.ops.lock().push(MockOp::Text(text.to_string()));
    }

    fn is_key_physically_down(&self, target: KeyTarget) -> bool {
        self.phys_down.lock().contains(&target)
    }

    fn is_key_logically_down(&self, target: KeyTarget) -> bool {
        self.logical_down.lock().contains(&target)
    }

    fn beep(&self, freq_hz: u32, duration_ms: u32) {
        self.ops.lock().push(MockOp::Beep(freq_hz, duration_ms));
    }
}

fn temp_ini_path(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join("mmmc_rust_tests");
    let _ = std::fs::create_dir_all(&dir);
    dir.join(format!("{name}_{}.ini", std::process::id()))
}

fn make_test_config(name: &str) -> AppConfig {
    let path = temp_ini_path(name);
    let raw = r#"[General]
DefaultProfile=Desktop
GameKeyDelay=0
UseInterceptionDriver=0

[DiagramPoints]
Back_X=309
Back_Y=296

[ActionPresets]
Count=1

[ActionPreset_p1]
Name=MyPreset
Cmd=^c

[Profiles]
List=Desktop,PBZ
AutoSwitchEnabled=1
LockedProfile=

[Profile_Desktop]
TargetExe=
Icon=desktop
IsDefault=1
Desc=Desktop

[Profile_PBZ]
TargetExe=PBZ.exe
Icon=PBZ
IsDefault=0
Desc=PBZ Game

[HardwareFKeys]
Middle=F13
Back=F14
DpiShift=F15
Forward=F16
TiltLeft=F17
TiltRight=F18
ProfileCycle=F19
G8=F20
G7=MButton

[Mapping_Desktop_DpiShift]
Normal_Type=Special
Normal_Cmd=GShift1
Normal_Label=B-Shift 1 Layer

[Mapping_PBZ_G8]
Normal_Type=Send
Normal_Cmd={Ctrl}
Normal_Label=Ctrl
Normal_PlayType=NoRepeat
"#;
    std::fs::write(&path, raw).unwrap();
    AppConfig::load_from_file(&path).unwrap()
}

#[test]
fn test_ini_round_trip_preserves_unknown_sections() {
    let mut cfg = make_test_config("ini_rt");
    cfg.save_button_layer("PBZ", "Back", Layer::Normal, ActionDef::send("{j}", "J"))
        .unwrap();

    let reloaded = IniDocument::load(&cfg.config_path).unwrap();
    assert_eq!(reloaded.get("DiagramPoints", "Back_X"), Some("309"));
    assert_eq!(reloaded.get("ActionPreset_p1", "Name"), Some("MyPreset"));
    assert_eq!(reloaded.get("Mapping_PBZ_Back", "Normal_Cmd"), Some("{j}"));
    assert_eq!(reloaded.get("Mapping_PBZ_Back", "Normal_Label"), Some("J"));

    // Verify UTF-16LE BOM parsing works cleanly
    let utf16_path = temp_ini_path("ini_utf16");
    let text = "[General]\r\nGameKeyDelay=42\r\n";
    let mut bytes = vec![0xFFu8, 0xFEu8];
    for u in text.encode_utf16() {
        bytes.extend_from_slice(&u.to_le_bytes());
    }
    std::fs::write(&utf16_path, bytes).unwrap();
    let doc16 = IniDocument::load(&utf16_path).unwrap();
    assert_eq!(doc16.get("General", "GameKeyDelay"), Some("42"));

    let _ = std::fs::remove_file(&cfg.config_path);
    let _ = std::fs::remove_file(&utf16_path);
}

#[test]
fn test_load_real_settings_ini() {
    let real_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("settings.ini");
    if !real_path.exists() {
        return;
    }
    let cfg = AppConfig::load_from_file(&real_path).unwrap();
    assert!(cfg.has_profile("Desktop"));
    assert!(cfg.profiles.len() >= 2);
    assert_eq!(cfg.resolve_button_id("F13").as_deref(), Some("Middle"));
    assert_eq!(cfg.resolve_button_id("F20").as_deref(), Some("G8"));
    assert_eq!(cfg.resolve_button_id("MButton").as_deref(), Some("G7"));
}

#[test]
fn test_parse_ahk_commands() {
    assert_eq!(parse_ahk_command("{Ctrl}"), ParsedCommand::HoldKey(ctrl_key()));
    assert_eq!(parse_ahk_command("Ctrl"), ParsedCommand::HoldKey(ctrl_key()));
    assert_eq!(
        parse_ahk_command("{LCtrl}"),
        ParsedCommand::HoldKey(ctrl_key())
    );
    assert_eq!(
        parse_ahk_command("{q}"),
        ParsedCommand::HoldKey(parse_key_name("q").unwrap())
    );
    assert_eq!(
        parse_ahk_command("{MButton}"),
        ParsedCommand::HoldKey(KeyTarget::Mouse(MouseButton::Middle))
    );
    assert_eq!(
        parse_ahk_command("{F14}"),
        ParsedCommand::HoldKey(parse_key_name("F14").unwrap())
    );
    assert_eq!(
        parse_ahk_command("^c"),
        ParsedCommand::HoldChord {
            modifiers: vec![ctrl_key()],
            keys: vec![parse_key_name("c").unwrap()],
        }
    );
    assert_eq!(
        parse_ahk_command("^+{Tab}"),
        ParsedCommand::HoldChord {
            modifiers: vec![ctrl_key(), shift_key()],
            keys: vec![parse_key_name("Tab").unwrap()],
        }
    );
    assert_eq!(
        parse_ahk_command("#{Up}"),
        ParsedCommand::HoldChord {
            modifiers: vec![lwin_key()],
            keys: vec![parse_key_name("Up").unwrap()],
        }
    );
    assert_eq!(
        parse_ahk_command("{Volume_Up 2}"),
        ParsedCommand::OneShotRepeat {
            key: parse_key_name("Volume_Up").unwrap(),
            count: 2,
        }
    );
    assert_eq!(
        parse_ahk_command("{DoubleClick}"),
        ParsedCommand::OneShotRepeat {
            key: KeyTarget::Mouse(MouseButton::Left),
            count: 2,
        }
    );
    assert_eq!(
        parse_ahk_command("{Blind}^+{a down}{Space down}{d down}{d up}{Space up}{a up}"),
        ParsedCommand::HoldChord {
            modifiers: vec![ctrl_key(), shift_key()],
            keys: vec![
                parse_key_name("a").unwrap(),
                parse_key_name("Space").unwrap(),
                parse_key_name("d").unwrap(),
            ],
        }
    );
}

#[test]
fn test_ctrl_hold_typematic_repeat_and_autoswitch_guard() {
    let cfg = make_test_config("ctrl_hold");
    let inj = MockInjector::new();
    let cb: Arc<dyn EngineCallbacks> = Arc::new(NoopCallbacks);
    let mut engine = ProfileEngine::new(cfg, inj.clone(), cb);
    engine.set_typematic_timings(Duration::from_millis(25), Duration::from_millis(15));
    engine.set_profile("PBZ");
    inj.take_ops();

    // Press G8 (F20) -> {Ctrl}
    engine.handle_event(EngineEvent::HardwareKey {
        hw_key: "F20".to_string(),
        is_down: true,
    });
    assert_eq!(engine.active_held_count(), 1);
    assert!(engine.is_modifier_held_by_active_button("ctrl"));

    // Mid-hold auto-switch must be ignored
    engine.handle_event(EngineEvent::AutoSwitchRequest {
        profile: "Desktop".to_string(),
        reason: "test hover".to_string(),
    });
    assert_eq!(engine.current_profile, "PBZ");

    // Wait for typematic repeats to fire
    thread::sleep(Duration::from_millis(90));
    let down_count = inj
        .ops()
        .iter()
        .filter(|op| **op == MockOp::Down(ctrl_key()))
        .count();
    assert!(
        down_count >= 2,
        "expected typematic repeat Down events, got {down_count}"
    );

    // Release G8 -> sends Ctrl up once and stops repeats
    engine.handle_event(EngineEvent::HardwareKey {
        hw_key: "F20".to_string(),
        is_down: false,
    });
    assert_eq!(engine.active_held_count(), 0);
    let up_count = inj
        .ops()
        .iter()
        .filter(|op| **op == MockOp::Up(ctrl_key()))
        .count();
    assert_eq!(up_count, 1);

    let count_after_up = inj.ops().len();
    thread::sleep(Duration::from_millis(60));
    assert_eq!(
        inj.ops().len(),
        count_after_up,
        "typematic repeat continued after release"
    );

    let _ = std::fs::remove_file(&engine.config.config_path);
}

#[test]
fn test_bshift_deactivated_while_held() {
    let mut cfg = make_test_config("bshift");
    cfg.save_button_layer(
        "Desktop",
        "Forward",
        Layer::GShift,
        ActionDef::send("{x}", "X"),
    )
    .unwrap();

    let inj = MockInjector::new();
    let mut engine = ProfileEngine::new(cfg, inj.clone(), Arc::new(NoopCallbacks));

    // Hold DpiShift (F15) -> B-Shift 1
    engine.handle_hw_key("F15", true);
    assert_eq!(engine.current_layer(), Layer::GShift);

    // Press Forward (F16) while holding B-Shift -> {x} down
    engine.handle_hw_key("F16", true);
    assert!(inj.ops().contains(&MockOp::Down(parse_key_name("x").unwrap())));

    // Release B-Shift while Forward is still held -> {x} released immediately & marked DeactivatedWhileHeld
    engine.handle_hw_key("F15", false);
    assert_eq!(engine.current_layer(), Layer::Normal);
    assert!(engine.is_deactivated_while_held("Forward"));
    let x_ups_before = inj
        .ops()
        .iter()
        .filter(|op| **op == MockOp::Up(parse_key_name("x").unwrap()))
        .count();
    assert_eq!(x_ups_before, 1);

    // Releasing Forward later should NOT send duplicate Up or trigger Normal action
    inj.take_ops();
    engine.handle_hw_key("F16", false);
    assert!(!engine.is_deactivated_while_held("Forward"));
    assert!(inj.ops().is_empty());

    let _ = std::fs::remove_file(&engine.config.config_path);
}

#[test]
fn test_repeat_toggle_sequence_and_emergency_unstick() {
    let mut cfg = make_test_config("macros");

    // RepeatWhileHolding
    let mut rep_act = ActionDef::send("{q}", "Q");
    rep_act.play_type = PlayType::RepeatWhileHolding;
    rep_act.repeat_interval_ms = 15;
    cfg.save_button_layer("Desktop", "G8", Layer::Normal, rep_act)
        .unwrap();

    // Toggle
    let mut tog_act = ActionDef::send("{e}", "E");
    tog_act.play_type = PlayType::Toggle;
    tog_act.repeat_interval_ms = 15;
    cfg.save_button_layer("Desktop", "Middle", Layer::Normal, tog_act)
        .unwrap();

    // Sequence
    let mut seq_act = ActionDef {
        action_type: ActionType::Macro,
        cmd: "Macro".to_string(),
        label: "SeqTest".to_string(),
        play_type: PlayType::Sequence,
        repeat_interval_ms: 20,
        steps: Vec::new(),
        seq_press: vec![
            MacroStep {
                action: StepAction::Down,
                key: "r".to_string(),
                delay_ms: 100,
            },
            MacroStep {
                action: StepAction::Down,
                key: "t".to_string(),
                delay_ms: 0,
            },
        ],
        seq_hold: Vec::new(),
        seq_release: vec![MacroStep {
            action: StepAction::Up,
            key: "r".to_string(),
            delay_ms: 0,
        }],
    };
    seq_act.steps = seq_act.seq_press.clone();
    cfg.save_button_layer("Desktop", "Back", Layer::Normal, seq_act)
        .unwrap();

    let inj = MockInjector::new();
    let mut engine = ProfileEngine::new(cfg, inj.clone(), Arc::new(NoopCallbacks));

    // 1. RepeatWhileHolding
    engine.handle_hw_key("F20", true);
    assert!(engine.has_active_hold("G8"));
    thread::sleep(Duration::from_millis(60));
    engine.handle_hw_key("F20", false);
    assert!(!engine.has_active_hold("G8"));
    let q_downs = inj
        .ops()
        .iter()
        .filter(|op| **op == MockOp::Down(parse_key_name("q").unwrap()))
        .count();
    assert!(q_downs >= 2, "expected multiple Q taps, got {q_downs}");

    // 2. Toggle
    inj.take_ops();
    engine.handle_hw_key("F13", true);
    engine.handle_hw_key("F13", false);
    assert!(engine.has_active_toggle("Middle"));
    thread::sleep(Duration::from_millis(55));
    engine.handle_hw_key("F13", true);
    engine.handle_hw_key("F13", false);
    assert!(!engine.has_active_toggle("Middle"));
    let e_downs = inj
        .ops()
        .iter()
        .filter(|op| **op == MockOp::Down(parse_key_name("e").unwrap()))
        .count();
    assert!(e_downs >= 2, "expected multiple E taps, got {e_downs}");

    // 3. Sequence cancellation mid-press (release before 100ms delay finishes)
    inj.take_ops();
    engine.handle_hw_key("F14", true);
    assert!(engine.has_active_sequence("Back"));
    thread::sleep(Duration::from_millis(20));
    engine.handle_hw_key("F14", false);
    assert!(!engine.has_active_sequence("Back"));
    thread::sleep(Duration::from_millis(120));
    let ops = inj.ops();
    assert!(ops.contains(&MockOp::Down(parse_key_name("r").unwrap())));
    assert!(ops.contains(&MockOp::Up(parse_key_name("r").unwrap())));
    assert!(
        !ops.contains(&MockOp::Down(parse_key_name("t").unwrap())),
        "cancelled sequence should not execute step after sleep"
    );

    // 4. EmergencyUnstick releases everything
    inj.take_ops();
    engine.handle_event(EngineEvent::EmergencyUnstick);
    let ops = inj.ops();
    assert!(ops.contains(&MockOp::Up(ctrl_key())));
    assert!(ops.contains(&MockOp::Up(shift_key())));
    assert!(ops.contains(&MockOp::Up(alt_key())));

    let _ = std::fs::remove_file(&engine.config.config_path);
}

#[test]
fn test_snaptap_socd_behavior() {
    let inj = MockInjector::new();
    let mut st = SnapTap::new(true, SnapTapMode::Games, 100);
    assert!(!st.is_active("Desktop", false));
    assert!(st.is_active("PBZ", true));

    let a = parse_key_name("a").unwrap();
    let d = parse_key_name("d").unwrap();
    let t0 = Instant::now();

    // Case 1: Overlap >= 100ms resumes opposing key
    inj.set_phys_down(a, true);
    st.on_key_event_at(SnapKey::A, true, t0, inj.as_ref());
    inj.set_phys_down(d, true);
    st.on_key_event_at(SnapKey::D, true, t0 + Duration::from_millis(120), inj.as_ref());
    assert_eq!(st.active_key(), Some(SnapKey::D));
    assert!(inj.ops().contains(&MockOp::Up(a)));

    inj.take_ops();
    inj.set_phys_down(d, false);
    st.on_key_event_at(SnapKey::D, false, t0 + Duration::from_millis(180), inj.as_ref());
    assert_eq!(st.active_key(), Some(SnapKey::A));
    assert_eq!(inj.ops(), vec![MockOp::Down(a)]);

    // Case 2: Releasing suppressed key does NOT emit duplicate down
    inj.take_ops();
    inj.set_phys_down(d, true);
    st.on_key_event_at(SnapKey::D, true, t0 + Duration::from_millis(200), inj.as_ref());
    inj.take_ops();
    inj.set_phys_down(a, false);
    st.on_key_event_at(SnapKey::A, false, t0 + Duration::from_millis(220), inj.as_ref());
    assert_eq!(st.active_key(), Some(SnapKey::D));
    assert!(inj.ops().is_empty());

    // Case 3: Fast typing rollover (< 100ms) does NOT resume opposing key
    st.reset();
    inj.take_ops();
    inj.set_phys_down(a, true);
    st.on_key_event_at(SnapKey::A, true, t0, inj.as_ref());
    inj.set_phys_down(d, true);
    st.on_key_event_at(SnapKey::D, true, t0 + Duration::from_millis(40), inj.as_ref());
    inj.take_ops();
    inj.set_phys_down(d, false);
    st.on_key_event_at(SnapKey::D, false, t0 + Duration::from_millis(60), inj.as_ref());
    assert_eq!(st.active_key(), None);
    assert!(inj.ops().is_empty());
}

#[test]
fn test_quick_remap_flows() {
    let mut cfg = make_test_config("quick_remap");
    let inj = MockInjector::new();
    let mut qr = mmmc_core::engine::quick_remap::QuickRemap::new();
    qr.set_sound_enabled(false);
    let t0 = Instant::now();

    // 1. Escape cancels WaitButton
    qr.start(Layer::Normal, t0, inj.as_ref());
    assert_eq!(qr.mode(), QuickRemapMode::WaitButton);
    let out = qr.cancel(inj.as_ref());
    assert!(matches!(out, QuickRemapOutcome::Cancelled { .. }));
    assert_eq!(qr.mode(), QuickRemapMode::Idle);

    // 2. LeftClick on Normal layer is rejected
    qr.start(Layer::Normal, t0, inj.as_ref());
    let out = qr.on_mouse_button(
        "LeftClick",
        true,
        t0,
        &cfg,
        "Desktop",
        Layer::Normal,
        inj.as_ref(),
    );
    assert!(matches!(out, QuickRemapOutcome::Cancelled { .. }));
    assert_eq!(qr.mode(), QuickRemapMode::Idle);

    // 3. Full 3-step flow with B-Shift hold selects GShift layer & persists to INI
    qr.start(Layer::Normal, t0, inj.as_ref());
    let eng = qr.on_mouse_button(
        "F15",
        true,
        t0,
        &cfg,
        "Desktop",
        Layer::Normal,
        inj.as_ref(),
    );
    assert!(matches!(
        eng,
        QuickRemapOutcome::ShiftEngage {
            layer: Layer::GShift,
            is_down: true,
            ..
        }
    ));

    let sel = qr.on_mouse_button(
        "F14",
        true,
        t0,
        &cfg,
        "Desktop",
        Layer::GShift,
        inj.as_ref(),
    );
    assert!(matches!(sel, QuickRemapOutcome::Notify { .. }));
    assert_eq!(qr.mode(), QuickRemapMode::WaitKey);

    // Press Ctrl + K and release
    inj.set_phys_down(ctrl_key(), true);
    qr.on_key(0xA2, true, t0, &mut cfg, "Desktop", inj.as_ref());
    qr.on_key(b'K' as u16, true, t0, &mut cfg, "Desktop", inj.as_ref());
    qr.on_key(b'K' as u16, false, t0, &mut cfg, "Desktop", inj.as_ref());
    inj.set_phys_down(ctrl_key(), false);
    qr.on_key(0xA2, false, t0, &mut cfg, "Desktop", inj.as_ref());

    // Advance past 200ms debounce
    let saved = qr.tick(
        t0 + Duration::from_millis(250),
        &mut cfg,
        "Desktop",
        inj.as_ref(),
    );
    assert!(matches!(
        saved,
        QuickRemapOutcome::Saved {
            layer: Layer::GShift,
            ..
        }
    ));
    let reloaded = AppConfig::load_from_file(&cfg.config_path).unwrap();
    assert_eq!(
        reloaded.get_button_mapping("Desktop", "Back").gshift.cmd,
        "^{k}"
    );

    let _ = std::fs::remove_file(&cfg.config_path);
}

#[test]
fn test_osd_paint_with_empty_strings_does_not_crash() {
    use mmmc_core::config::NotificationMode;
    use mmmc_core::osd::OsdWindow;

    let Some(osd) = OsdWindow::create(NotificationMode::Text) else {
        return;
    };
    let handle = osd.handle();
    // Show with empty title and empty subtitle, then pump queued window messages
    handle.show("", "", 500);
    handle.show("Title only", "", 500);
    handle.show("", "Subtitle only", 500);
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{
            DispatchMessageW, PeekMessageW, TranslateMessage, MSG, PM_REMOVE,
        };
        let mut msg = MSG::default();
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

#[test]
fn test_real_settings_loads_layouts_and_presets() {
    let real_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("settings.ini");
    if !real_path.exists() {
        return;
    }
    let cfg = AppConfig::load_from_file(&real_path).unwrap();
    assert!(cfg.button_layouts.len() >= 10);
    let back = cfg.button_layouts.iter().find(|b| b.id == "Back").unwrap();
    assert_eq!(back.tag, "G4");
    assert_eq!(back.x, 309.0);
    assert_eq!(back.y, 296.0);
    assert!(!cfg.action_presets.is_empty());

    // Verify all onboard F13-F20 keys + G7 MButton resolve accurately
    assert_eq!(cfg.resolve_button_id("F13").as_deref(), Some("Middle"));
    assert_eq!(cfg.resolve_button_id("F14").as_deref(), Some("Back"));
    assert_eq!(cfg.resolve_button_id("F15").as_deref(), Some("DpiShift"));
    assert_eq!(cfg.resolve_button_id("F16").as_deref(), Some("Forward"));
    assert_eq!(cfg.resolve_button_id("F17").as_deref(), Some("TiltLeft"));
    assert_eq!(cfg.resolve_button_id("F18").as_deref(), Some("TiltRight"));
    assert_eq!(cfg.resolve_button_id("F19").as_deref(), Some("ProfileCycle"));
    assert_eq!(cfg.resolve_button_id("F20").as_deref(), Some("G8"));
    assert_eq!(cfg.resolve_button_id("MButton").as_deref(), Some("G7"));
}

#[test]
fn test_studio_config_mutations() {
    let mut cfg = make_test_config("studio_mutations");

    // 1. Reassign hardware key F20 from G8 -> Back (1-to-1 uniqueness)
    cfg.update_button_config("Back", "G4 Back", "G4", "left", "F20")
        .unwrap();
    assert_eq!(cfg.button_to_hw_key.get("Back").map(String::as_str), Some("F20"));
    assert_eq!(cfg.hw_key_to_button.get("F20").map(String::as_str), Some("Back"));
    assert!(!cfg.button_to_hw_key.contains_key("G8"));

    // 2. Save diagram points
    let mut pts = std::collections::HashMap::new();
    pts.insert("Back".to_string(), (315.0, 290.0));
    cfg.save_diagram_points(&pts).unwrap();
    let reloaded = AppConfig::load_from_file(&cfg.config_path).unwrap();
    let back = reloaded.button_layouts.iter().find(|b| b.id == "Back").unwrap();
    assert_eq!((back.x, back.y), (315.0, 290.0));

    // 3. Save & delete action preset
    let preset = mmmc_core::config::ActionPreset {
        id: "preset_test_1".to_string(),
        name: "Test Macro".to_string(),
        label: "Test Macro".to_string(),
        action_type: ActionType::Macro,
        cmd: "Macro".to_string(),
        play_type: PlayType::NoRepeat,
        repeat_interval_ms: 50,
        steps: vec![MacroStep {
            action: StepAction::Down,
            key: "q".to_string(),
            delay_ms: 25,
        }],
        seq_press: Vec::new(),
        seq_hold: Vec::new(),
        seq_release: Vec::new(),
    };
    cfg.save_action_preset(preset).unwrap();
    assert!(AppConfig::load_from_file(&cfg.config_path)
        .unwrap()
        .action_presets
        .iter()
        .any(|p| p.id == "preset_test_1"));
    cfg.delete_action_preset("preset_test_1").unwrap();
    assert!(!AppConfig::load_from_file(&cfg.config_path)
        .unwrap()
        .action_presets
        .iter()
        .any(|p| p.id == "preset_test_1"));

    // 4. Rename & delete profile (Desktop protected)
    assert!(!cfg.delete_profile("Desktop").unwrap());
    assert!(cfg.rename_profile("PBZ", "PBZ_Renamed").unwrap());
    assert!(cfg.has_profile("PBZ_Renamed"));
    assert!(!cfg.has_profile("PBZ"));
    assert!(cfg.delete_profile("PBZ_Renamed").unwrap());
    assert!(!cfg.has_profile("PBZ_Renamed"));

    let _ = std::fs::remove_file(&cfg.config_path);
}

#[test]
fn test_studio_focus_mutes_actions_but_tracks_pressed_buttons() {
    let cfg = make_test_config("studio_mute");
    let inj = MockInjector::new();
    let mut engine = ProfileEngine::new(cfg, inj.clone(), Arc::new(NoopCallbacks));
    engine.set_profile("PBZ");
    engine.handle_event(EngineEvent::SetStudioFocused(true));
    inj.take_ops();

    // Press G8 (F20 -> {Ctrl}) while Studio is focused with MuteWhenFocused=true
    engine.handle_event(EngineEvent::HardwareKey {
        hw_key: "F20".to_string(),
        is_down: true,
    });
    assert!(engine.is_button_pressed("G8"));
    assert!(inj.ops().is_empty(), "action must be muted while Studio is focused");
    assert!(engine
        .activity_log()
        .iter()
        .any(|e| e.title.contains("Muted in Studio")));

    engine.handle_event(EngineEvent::HardwareKey {
        hw_key: "F20".to_string(),
        is_down: false,
    });
    assert!(!engine.is_button_pressed("G8"));

    let _ = std::fs::remove_file(&engine.config.config_path);
}

#[test]
fn test_export_and_import_config_backup_round_trip() {
    let cfg = make_test_config("backup_roundtrip");
    let cfg_path = cfg.config_path.clone();
    let backup_path = std::env::temp_dir().join(format!("mmmc_backup_{}.ini", std::process::id()));
    let _ = std::fs::remove_file(&backup_path);

    let inj = MockInjector::new();
    let mut engine = ProfileEngine::new(cfg, inj, Arc::new(NoopCallbacks));

    // Export current config
    engine.handle_event(EngineEvent::ExportConfigBackup(backup_path.clone()));
    assert!(backup_path.exists());

    // Mutate active config
    engine.handle_event(EngineEvent::SaveButtonLayer {
        profile: "Desktop".to_string(),
        btn_id: "G8".to_string(),
        layer: Layer::Normal,
        action: ActionDef::send("{z}", "Temp Z"),
    });
    assert_eq!(
        engine.config.get_button_mapping("Desktop", "G8").normal.cmd,
        "{z}"
    );

    // Restore backup -> original G8 binding restored and toast recorded
    engine.handle_event(EngineEvent::ImportConfigBackup(backup_path.clone()));
    assert_ne!(
        engine.config.get_button_mapping("Desktop", "G8").normal.cmd,
        "{z}"
    );

    let mut ui_state = mmmc_core::engine::UiSharedState::new(
        engine.config.clone(),
        engine.current_profile.clone(),
        false,
    );
    engine.sync_ui_state(&mut ui_state, true);
    let toast = ui_state.last_toast.expect("expected restore toast");
    assert_eq!(toast.0, "Backup Restored");

    let _ = std::fs::remove_file(&cfg_path);
    let _ = std::fs::remove_file(&backup_path);
}
