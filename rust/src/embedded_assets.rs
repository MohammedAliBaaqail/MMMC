use std::path::{Path, PathBuf};

pub const APP_PNG: &[u8] = include_bytes!("../../assets/app.png");
pub const APP_ICO: &[u8] = include_bytes!("../../assets/app.ico");
pub const JETBRAINS_MONO_TTF: &[u8] = include_bytes!("../../JetBrainsMono-VariableFont_wght.ttf");
pub const DEFAULT_SETTINGS_INI: &str = include_str!("../../settings.default.ini");

pub const EMBEDDED_MOUSE_IMAGES: &[(&str, &[u8])] = &[
    ("g502x.png", include_bytes!("../../assets/g502x.png")),
    (
        "logitech_g604.png",
        include_bytes!("../../assets/logitech_g604.png"),
    ),
    (
        "logitech_gprox.png",
        include_bytes!("../../assets/logitech_gprox.png"),
    ),
    (
        "razer_basilisk_v3.png",
        include_bytes!("../../assets/razer_basilisk_v3.png"),
    ),
    (
        "razer_naga_v2.png",
        include_bytes!("../../assets/razer_naga_v2.png"),
    ),
    (
        "steelseries_rival5.png",
        include_bytes!("../../assets/steelseries_rival5.png"),
    ),
];

pub fn mouse_image_bytes(name: &str) -> Option<&'static [u8]> {
    EMBEDDED_MOUSE_IMAGES
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(name))
        .map(|(_, bytes)| *bytes)
}

/// Returns `%APPDATA%\MyMouseMyChoice` (creating the directory if needed).
pub fn app_data_dir() -> PathBuf {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("USERPROFILE")
                .map(|p| PathBuf::from(p).join("AppData").join("Roaming"))
        })
        .unwrap_or_else(|| PathBuf::from("."));
    let dir = base.join("MyMouseMyChoice");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

/// Resolves `settings.ini` inside `%APPDATA%\MyMouseMyChoice\settings.ini` (unless `--config` is passed).
/// Automatically migrates a legacy `settings.ini` from `legacy_root` on first run, or writes the
/// embedded default configuration if none exists.
pub fn resolve_settings_path(override_path: Option<PathBuf>, legacy_root: Option<&Path>) -> PathBuf {
    if let Some(p) = override_path {
        return p;
    }
    let dir = app_data_dir();
    let target = dir.join("settings.ini");
    if !target.exists() {
        let migrated = legacy_root
            .map(|r| r.join("settings.ini"))
            .filter(|p| p.exists())
            .and_then(|src| std::fs::copy(&src, &target).ok())
            .is_some();
        if !migrated {
            let _ = std::fs::write(&target, DEFAULT_SETTINGS_INI);
        }
    }
    target
}

/// Resolves `vendor_hid_rules.txt` inside `%APPDATA%\MyMouseMyChoice\vendor_hid_rules.txt`,
/// migrating from `legacy_root` if present.
pub fn resolve_vendor_hid_rules_path(legacy_root: Option<&Path>) -> PathBuf {
    let dir = app_data_dir();
    let target = dir.join("vendor_hid_rules.txt");
    if !target.exists() {
        if let Some(src) = legacy_root
            .map(|r| r.join("vendor_hid_rules.txt"))
            .filter(|p| p.exists())
        {
            let _ = std::fs::copy(&src, &target);
        }
    }
    target
}
