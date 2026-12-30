use crate::config::GlobalShortcutsConfig;
use crate::engine::EngineEvent;
use crossbeam_channel::Sender;
use parking_lot::RwLock;
use std::path::Path;
use std::sync::Arc;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
    HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_SZ,
};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconFromResourceEx, CreatePopupMenu, DestroyMenu, GetCursorPos, LoadIconW,
    LoadImageW, LookupIconIdFromDirectoryEx, SetForegroundWindow, TrackPopupMenu, HICON,
    IDI_APPLICATION, IMAGE_ICON, LR_DEFAULTCOLOR, LR_DEFAULTSIZE, LR_LOADFROMFILE, MF_CHECKED,
    MF_POPUP, MF_SEPARATOR, MF_STRING, MF_UNCHECKED, TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_RETURNCMD,
    TPM_RIGHTBUTTON, WM_APP,
};

pub const WM_TRAY_ICON: u32 = WM_APP + 1;
const TRAY_ID: u32 = 1;

const ID_OPEN_STUDIO: u32 = 1000;
const ID_KILLSWITCH: u32 = 1001;
const ID_QUICK_REMAP: u32 = 1002;
const ID_AUTO_SWITCH: u32 = 1003;
const ID_SNAP_TAP: u32 = 1004;
const ID_RUN_STARTUP: u32 = 1005;
const ID_CREATE_PROFILE: u32 = 1006;
const ID_UNSTICK: u32 = 1007;
const ID_RELOAD: u32 = 1008;
const ID_EXIT: u32 = 1009;
const ID_PROFILE_BASE: u32 = 2000;

const RUN_REG_SUBKEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const RUN_VALUE_NAME: &str = "MyMouseMyChoiceRust";

#[derive(Debug, Clone)]
pub struct TrayStateSnapshot {
    pub is_suspended: bool,
    pub auto_switch_enabled: bool,
    pub snap_tap_enabled: bool,
    pub current_profile: String,
    pub profiles: Vec<String>,
    pub shortcuts: GlobalShortcutsConfig,
}

pub struct TrayIcon {
    hwnd: HWND,
    added: bool,
}

impl TrayIcon {
    pub fn create(hwnd: HWND, icon_path: Option<&Path>) -> Self {
        let hicon = load_tray_icon(icon_path);
        let tip: Vec<u16> = "My Mouse My Choice (Rust Engine)\0"
            .encode_utf16()
            .collect();
        let mut sz_tip = [0u16; 128];
        let copy_len = tip.len().min(sz_tip.len());
        sz_tip[..copy_len].copy_from_slice(&tip[..copy_len]);

        let nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: TRAY_ID,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: WM_TRAY_ICON,
            hIcon: hicon,
            szTip: sz_tip,
            ..Default::default()
        };

        let added = unsafe { Shell_NotifyIconW(NIM_ADD, &nid).as_bool() };
        Self { hwnd, added }
    }

    pub fn show_menu(
        &self,
        state: &Arc<RwLock<TrayStateSnapshot>>,
        tx: &Sender<EngineEvent>,
    ) -> bool {
        let snap = state.read().clone();
        let menu = unsafe { CreatePopupMenu() };
        let Ok(hmenu) = menu else {
            return false;
        };

        let st_label = format!(
            "Open Studio ({})",
            GlobalShortcutsConfig::format_display(&snap.shortcuts.toggle_studio)
        );
        let ks_label = format!(
            "Master App Killswitch ({})",
            GlobalShortcutsConfig::format_display(&snap.shortcuts.master_killswitch)
        );
        let qr_label = format!(
            "Live Quick Remap ({})",
            GlobalShortcutsConfig::format_display(&snap.shortcuts.quick_remap)
        );
        let cp_label = format!(
            "Create Profile for Active App ({})",
            GlobalShortcutsConfig::format_display(&snap.shortcuts.create_profile)
        );

        unsafe {
            append_item(hmenu, ID_OPEN_STUDIO, &st_label, false);
            append_item(hmenu, ID_KILLSWITCH, &ks_label, snap.is_suspended);
            let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, None);
            append_item(hmenu, ID_QUICK_REMAP, &qr_label, false);
            append_item(
                hmenu,
                ID_AUTO_SWITCH,
                "Auto-Switch App Profiles",
                snap.auto_switch_enabled,
            );
            append_item(hmenu, ID_SNAP_TAP, "Snap Tap (A/D SOCD)", snap.snap_tap_enabled);
            append_item(
                hmenu,
                ID_RUN_STARTUP,
                "Run at Windows Startup",
                is_startup_enabled(),
            );
            let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, None);

            if let Ok(sub) = CreatePopupMenu() {
                for (idx, prof) in snap.profiles.iter().enumerate() {
                    let is_curr = prof == &snap.current_profile;
                    append_item(sub, ID_PROFILE_BASE + idx as u32, prof, is_curr);
                }
                let label_w = wide("Select Profile");
                let _ = AppendMenuW(hmenu, MF_POPUP, sub.0 as usize, PCWSTR(label_w.as_ptr()));
            }

            append_item(hmenu, ID_CREATE_PROFILE, &cp_label, false);
            let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, None);
            append_item(hmenu, ID_UNSTICK, "Release Stuck Keys", false);
            append_item(hmenu, ID_RELOAD, "Reload Config (settings.ini)", false);
            append_item(hmenu, ID_EXIT, "Exit", false);

            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let _ = SetForegroundWindow(self.hwnd);
            let cmd = TrackPopupMenu(
                hmenu,
                TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RIGHTBUTTON | TPM_RETURNCMD,
                pt.x,
                pt.y,
                0,
                self.hwnd,
                None,
            );
            let _ = DestroyMenu(hmenu);

            let id = cmd.0 as u32;
            match id {
                0 => false,
                ID_OPEN_STUDIO => {
                    let _ = tx.send(EngineEvent::GlobalShortcut(
                        crate::config::ShortcutId::ToggleStudio,
                    ));
                    false
                }
                ID_KILLSWITCH => {
                    let _ = tx.send(EngineEvent::ToggleMasterSuspension);
                    false
                }
                ID_QUICK_REMAP => {
                    let _ = tx.send(EngineEvent::GlobalShortcut(
                        crate::config::ShortcutId::QuickRemap,
                    ));
                    false
                }
                ID_AUTO_SWITCH => {
                    let _ = tx.send(EngineEvent::ToggleAutoSwitch);
                    false
                }
                ID_SNAP_TAP => {
                    let _ = tx.send(EngineEvent::ToggleSnapTap);
                    false
                }
                ID_RUN_STARTUP => {
                    let _ = tx.send(EngineEvent::ToggleRunAtStartup);
                    false
                }
                ID_CREATE_PROFILE => {
                    let _ = tx.send(EngineEvent::GlobalShortcut(
                        crate::config::ShortcutId::CreateProfile,
                    ));
                    false
                }
                ID_UNSTICK => {
                    let _ = tx.send(EngineEvent::EmergencyUnstick);
                    false
                }
                ID_RELOAD => {
                    let _ = tx.send(EngineEvent::ReloadConfig);
                    false
                }
                ID_EXIT => true,
                n if n >= ID_PROFILE_BASE => {
                    let idx = (n - ID_PROFILE_BASE) as usize;
                    if let Some(prof) = snap.profiles.get(idx) {
                        let _ = tx.send(EngineEvent::SelectProfile(prof.clone()));
                    }
                    false
                }
                _ => false,
            }
        }
    }
}

impl Drop for TrayIcon {
    fn drop(&mut self) {
        if self.added {
            let nid = NOTIFYICONDATAW {
                cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: self.hwnd,
                uID: TRAY_ID,
                ..Default::default()
            };
            unsafe {
                let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
            }
            self.added = false;
        }
    }
}

fn load_tray_icon(icon_path: Option<&Path>) -> HICON {
    if let Some(path) = icon_path {
        if path.exists() {
            let w = wide(&path.to_string_lossy());
            let h = unsafe {
                LoadImageW(
                    None,
                    PCWSTR(w.as_ptr()),
                    IMAGE_ICON,
                    0,
                    0,
                    LR_LOADFROMFILE | LR_DEFAULTSIZE,
                )
            };
            if let Ok(handle) = h {
                if !handle.is_invalid() {
                    return HICON(handle.0);
                }
            }
        }
    }
    // 1. Try PE-embedded icon resource (#1 compiled via build.rs)
    if let Ok(hmod) = unsafe { GetModuleHandleW(None) } {
        if let Ok(handle) = unsafe {
            LoadImageW(
                hmod,
                PCWSTR(1usize as *const u16),
                IMAGE_ICON,
                0,
                0,
                LR_DEFAULTSIZE,
            )
        } {
            if !handle.is_invalid() {
                return HICON(handle.0);
            }
        }
    }
    // 2. Fallback: construct HICON directly from embedded APP_ICO bytes in memory
    let ico = crate::embedded_assets::APP_ICO;
    if ico.len() > 22 {
        unsafe {
            let offset = LookupIconIdFromDirectoryEx(ico.as_ptr(), true, 32, 32, LR_DEFAULTCOLOR);
            if offset > 0 && (offset as usize) < ico.len() {
                let slice = &ico[offset as usize..];
                if let Ok(hicon) =
                    CreateIconFromResourceEx(slice, true, 0x00030000, 32, 32, LR_DEFAULTCOLOR)
                {
                    if !hicon.is_invalid() {
                        return hicon;
                    }
                }
            }
        }
    }
    unsafe { LoadIconW(None, IDI_APPLICATION).unwrap_or_default() }
}

unsafe fn append_item(
    hmenu: windows::Win32::UI::WindowsAndMessaging::HMENU,
    id: u32,
    text: &str,
    checked: bool,
) {
    let w = wide(text);
    let flags = MF_STRING | if checked { MF_CHECKED } else { MF_UNCHECKED };
    let _ = AppendMenuW(hmenu, flags, id as usize, PCWSTR(w.as_ptr()));
}

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn is_startup_enabled() -> bool {
    let subkey = wide(RUN_REG_SUBKEY);
    let value = wide(RUN_VALUE_NAME);
    let mut hkey = HKEY::default();
    let ok = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            0,
            KEY_READ,
            &mut hkey,
        )
        .is_ok()
    };
    if !ok {
        return false;
    }
    let mut size: u32 = 0;
    let exists = unsafe {
        RegQueryValueExW(
            hkey,
            PCWSTR(value.as_ptr()),
            None,
            None,
            None,
            Some(&mut size),
        )
        .is_ok()
            && size > 0
    };
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    exists
}

pub fn set_startup_enabled(enable: bool) -> bool {
    let subkey = wide(RUN_REG_SUBKEY);
    let value = wide(RUN_VALUE_NAME);
    let mut hkey = HKEY::default();
    let ok = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            0,
            KEY_WRITE,
            &mut hkey,
        )
        .is_ok()
    };
    if !ok {
        return false;
    }
    let res = if enable {
        let exe = std::env::current_exe().unwrap_or_default();
        let cmd = format!("\"{}\" --minimized", exe.display());
        let cmd_w = wide(&cmd);
        let bytes = unsafe {
            std::slice::from_raw_parts(cmd_w.as_ptr() as *const u8, cmd_w.len() * 2)
        };
        unsafe {
            RegSetValueExW(hkey, PCWSTR(value.as_ptr()), 0, REG_SZ, Some(bytes)).is_ok()
        }
    } else {
        unsafe { RegDeleteValueW(hkey, PCWSTR(value.as_ptr())).is_ok() }
    };
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    res
}
