# My Mouse My Choice — Pure-Rust Native Mouse & Macro Studio

A fast, zero-bloat **pure-Rust** Windows mouse controller, native **Logitech HID++ 2.0 / 4.2** button engine, onboard memory editor, and macro studio — replacing heavy manufacturer suites (G HUB, Synapse, etc.) with a single lightweight native app (`egui` + Win32 + `hidapi`).

---

## 📸 Screenshots

### Main Studio Dashboard
![Main Studio Dashboard](assets/screenshot_main.png)

### Button Studio & Macro Engine
![Button Studio & Macro Engine](assets/screenshot_button_studio.png)

### Keystroke Recording & Direct Mouse Injection
![Keystroke Recording](assets/screenshot_keystroke.png)

---

## ⚡ Key Features

### 1. Native Logitech HID++ 4.2 Direct Button Control (Zero G HUB, Zero Zadig)
- **All 11 physical buttons read natively over HID++** via `0x8110 MOUSE_BUTTON_SPY` + RAM-only `0x8100 ONBOARD_PROFILES` Host Mode — **no `F13`–`F24` onboard memory hacks**, no G HUB, no WinUSB/Zadig driver swaps.
- **Verified live on Logitech G502 X PLUS (`PID=0xC547`)** over the standard LIGHTSPEED USB Receiver:
  - Left Click (`M1`), Right Click (`M2`), Wheel Click (`M3`), Back (`G4`), DPI Shift (Sniper), Forward (`G5`), Wheel Tilt Left, Wheel Tilt Right, G9 (Profile Cycle), G8 (DPI Up), G7 (DPI Down).
- **Safe RAM-only Host Mode:** Automatically switches to **Native Mode (`NATIVE`)** on startup so every button runs your MMMC profiles, B-Shift layers, and macros cleanly (without leaking raw `MButton`/`XButton` clicks), and **always restores Onboard Mode on exit or disconnect**.
- **Live Hardware Telemetry:** Real-time device status & battery percentage (`0x1004 UNIFIED_BATTERY`) in the header pill, plus instant green button highlights in Studio.

### 2. Dedicated Onboard Memory Editor (G HUB / OMM Replacement)
- Toggle the top hardware pill from **`NATIVE`** to **Onboard Memory** to open a dedicated **Onboard Memory** page directly inside Studio:
  - Browse onboard **Profiles 1–5** directly from `0x8100` flash memory.
  - Edit all **5 DPI stages** (`100–25600 DPI`), **Default DPI**, and **DPI Shift stage (`◆`)**.
  - View and remap **Assignments 1–11** with simple hardware bindings (Mouse Clicks, Tilt Left/Right, Next/Previous/Cycle/Default DPI, DPI Shift, G-Shift, Cycle Profiles, Media Keys, F13–F20, Disabled).
  - Writes to mouse flash **only** when you click **SAVE TO MOUSE** (with full **CRC-16/CCITT** sector checksum verification).

### 3. Universal Fallback for Any Other Mouse
- Non-Logitech mice (Razer, SteelSeries, Corsair, etc.) continue to work seamlessly through low-level Win32 hooks (`WH_KEYBOARD_LL` / `WH_MOUSE_LL`) and the built-in **Onboard Memory Virtual Key Injector** (`F13`–`F24`).

### 4. Profiles, Hover Auto-Switch & Multi-Monitor OSD
- **Full-Page Create / Edit App Profile:** Live open-window scanner with real extracted `.exe` icons, multi-executable binding (e.g. `vivaldi.exe, chrome.exe`), and instant `Ctrl+Shift+F2` capture.
- **Hover Auto-Switch & Focus Follows Mouse:**
  - Per-profile **Switch on Mouse Hover** and **Focus Window on Hover**.
  - Global **Force Switch on Mouse Hover (All Profiles)** instant-apply switch in Settings (Per-Monitor V2 DPI aware across mixed-DPI monitors; hovering the taskbar/desktop switches straight to `Desktop`).
- **Right-Click Profile Context Menu:** Copy Mappings, Paste Mappings (all 3 layers), Edit Profile, Lock/Unlock Profile, and Delete Profile.
- **Cursor-Monitor OSD Notifications:** Appears on the monitor where your mouse cursor currently is, in **Text Banner**, **Icon Only** (real app PNG icon), or **Off** mode.

### 5. Button Studio, B-Shift Layers, Macros & Gaming Tools
- **B-Shift 1 & B-Shift 2 Layers:** Hold any assigned modifier button to unlock 2nd and 3rd layers for every button and scroll wheel (with live layer preview in Studio).
- **Macro Sequencer:** Single key / combo, Insert Text Block, or visual **Macro Recorder** supporting **No Repeat**, **Repeat While Holding**, **Toggle**, and **Sequence** (On Press / While Holding / On Release).
- **Quick Remap (`Ctrl+Shift+F1`):** Remap any mouse button live in-game without opening Studio.
- **Snap Tap (A / D SOCD Cleaner):** Configurable dwell time for Game Profiles or Always On.
- **Optional Interception Kernel Driver Mode:** Hardware-level injection (`flags = 0`) when `interception.dll` is installed, with automatic fallback to Win32 `SendInput`.

---

## 🖱️ Native G502 X PLUS HID++ Button Map (`0x8110`)

| Bit | Mask | Button ID | Physical Button |
| :---: | :---: | :--- | :--- |
| `0` | `0x0001` | `LeftClick` | Primary Click (`M1`) |
| `1` | `0x0002` | `RightClick` | Secondary Click (`M2`) |
| `2` | `0x0004` | `Middle` | Wheel Click (`M3`) |
| `3` | `0x0008` | `Back` | Side Back (`G4`) |
| `4` | `0x0010` | `DpiShift` | DPI Shift / Sniper (Thumb) |
| `5` | `0x0020` | `Forward` | Side Forward (`G5`) |
| `6` | `0x0040` | `TiltLeft` | Wheel Tilt Left |
| `7` | `0x0080` | `TiltRight` | Wheel Tilt Right |
| `8` | `0x0100` | `ProfileCycle` | G9 (Behind Wheel) |
| `9` | `0x0200` | `G8` | G8 (Top Index / DPI Up) |
| `10` | `0x0400` | `G7` | G7 (Lower Index / DPI Down) |

---

## 🚀 Quick Start

### Using Prebuilt Windows Binaries
Prebuilt release binaries are included in `rust/bin/`:
- **`rust/bin/mmmc-studio.exe`** — Full native GUI Studio + background engine + tray + OSD + HID++ daemon.
- **`rust/bin/mmmc-engine.exe`** — Headless tray-only engine (no GUI window).
- **`rust/bin/mmmc-hidpp-probe.exe`** — Diagnostic CLI to inspect Logitech HID++ features (`--spy 20` for live buttons, `--onboard` for onboard profile bytes).

1. Run **`rust/bin/mmmc-studio.exe`** (keep `assets/`, `JetBrainsMono-VariableFont_wght.ttf`, and `settings.default.ini` in the repo root next to `rust/`).
2. If you have a supported Logitech HID++ mouse (e.g. **G502 X PLUS**), the header pill automatically turns cyan with **`G502 X PLUS  XX%  NATIVE`** — all 11 buttons are ready immediately!
3. Click the header pill anytime to switch into the **Onboard Memory** editor, or right-click it to open the legacy Virtual Key Injector.

---

## 📁 Project Structure

- `rust/src/bin/mmmc_studio.rs` — Pure-Rust `eframe`/`egui` Studio entry point, single-instance Win32 wake, tray & OSD thread, Per-Monitor V2 DPI setup.
- `rust/src/main.rs` — Headless `mmmc-engine.exe` entry point.
- `rust/src/bin/mmmc_hidpp_probe.rs` — Read-only HID++ 2.0/4.2 device, button-spy, and onboard memory probe CLI.
- `rust/src/hidpp/` — Native Logitech HID++ protocol (`mod.rs`) and background auto-reconnect daemon (`daemon.rs`) implementing `0x1004` battery, `0x8100` onboard profiles read/write + CRC-16/CCITT, and `0x8110` 11-button spy.
- `rust/src/engine/` — Core `ProfileEngine`, B-Shift layers, macro/sequence workers, `QuickRemap`, and `SnapTap` SOCD cleaner.
- `rust/src/hooks.rs` — Low-level Win32 keyboard/mouse hooks with native Host Mode raw-click suppression.
- `rust/src/window_monitor.rs` — Per-Monitor V2 DPI-aware focus + hover monitor (`WindowFromPoint` + UWP unwrapping + Focus Follows Mouse).
- `rust/src/osd.rs` — Native Win32 cursor-monitor OSD (Text + real PNG Icon-Only mode).
- `rust/src/ui/` — Native `egui` Studio UI (`mod.rs`, `mouse_diagram.rs`, `action_editor.rs`, `onboard_page.rs`, `modals.rs`, `icon_extract.rs`, `catalog.rs`, `theme.rs`).
- `rust/src/config/mod.rs` — `settings.ini` loader/saver with full backward compatibility.
- `assets/` — Mouse diagram PNGs and application icons.
- `settings.default.ini` — Default configuration template copied to `settings.ini` on first run.

---

## 🔨 Building from Source

Requires the [Rust toolchain](https://rustup.rs/) (MSVC target on Windows):

```powershell
# Run tests
cargo test --manifest-path rust\Cargo.toml

# Build optimized release binaries
cargo build --release --manifest-path rust\Cargo.toml
```

Compiled binaries are output to `target\release\` (`mmmc-studio.exe`, `mmmc-engine.exe`, `mmmc-hidpp-probe.exe`).
