use hidapi::HidApi;
use mmmc_core::hidpp::{
    decode_onboard_button_4b, get_active_onboard_profile, get_feature_index, get_onboard_mode,
    get_sensor_dpi, get_sensor_dpi_list_raw, known_cid_name, ping_device, probe_all_logitech,
    read_onboard_memory_16, set_mouse_button_spy, set_onboard_mode, set_sensor_dpi,
    FEAT_ADJUSTABLE_DPI, FEAT_MOUSE_BUTTON_SPY, FEAT_ONBOARD_PROFILES, HIDPP_USAGE_PAGE,
    LOGITECH_VID, REPORT_ID_LONG, REPORT_ID_SHORT,
};
use std::time::{Duration, Instant};

fn run_spy(duration_secs: u64) {
    let api = match HidApi::new() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("HidApi::new failed: {e}");
            std::process::exit(1);
        }
    };

    for info in api.device_list() {
        if info.vendor_id() != LOGITECH_VID
            || info.usage_page() != HIDPP_USAGE_PAGE
            || info.usage() != 0x0002
        {
            continue;
        }
        let Ok(dev) = api.open_path(info.path()) else {
            continue;
        };
        for dev_idx in [0xFFu8, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06] {
            if ping_device(&dev, dev_idx).is_none() {
                continue;
            }
            let Some(spy_idx) = get_feature_index(&dev, dev_idx, FEAT_MOUSE_BUTTON_SPY) else {
                continue;
            };
            let ok = set_mouse_button_spy(&dev, dev_idx, spy_idx, true);
            println!(
                "=== MOUSE_BUTTON_SPY (0x8110, idx=0x{spy_idx:02X}) started={ok} on PID=0x{:04X} dev_idx=0x{dev_idx:02X} ===",
                info.product_id()
            );
            println!("Listening for {duration_secs}s — press each of your 11 mouse buttons one by one...");
            let _ = std::io::Write::flush(&mut std::io::stdout());

            let deadline = Instant::now() + Duration::from_secs(duration_secs);
            let mut buf = [0u8; 64];
            let mut prev_mask: u16 = 0;

            while Instant::now() < deadline {
                match dev.read_timeout(&mut buf, 100) {
                    Ok(n) if n >= 6 => {
                        let rid = buf[0];
                        if (rid == REPORT_ID_LONG || rid == REPORT_ID_SHORT)
                            && buf[1] == dev_idx
                            && buf[2] == spy_idx
                            && (buf[3] >> 4) == 0x00
                        {
                            let mask = u16::from_be_bytes([buf[4], buf[5]]);
                            let changed = mask ^ prev_mask;
                            if changed != 0 {
                                for bit in 0..16u16 {
                                    let bit_val = 1u16 << bit;
                                    if (changed & bit_val) != 0 {
                                        let is_down = (mask & bit_val) != 0;
                                        println!(
                                            "{:<4} bit={:>2} (0x{:04X})  full_mask=0x{:04X}",
                                            if is_down { "DOWN" } else { "UP" },
                                            bit,
                                            bit_val,
                                            mask
                                        );
                                        let _ = std::io::Write::flush(&mut std::io::stdout());
                                    }
                                }
                                prev_mask = mask;
                            }
                        }
                    }
                    Ok(_) => {}
                    Err(_) => break,
                }
            }

            let stopped = set_mouse_button_spy(&dev, dev_idx, spy_idx, false);
            println!("=== MOUSE_BUTTON_SPY stopped={stopped} ===");
            return;
        }
    }

    eprintln!("No live HID++ device with 0x8110 MOUSE_BUTTON_SPY found.");
    std::process::exit(1);
}

fn run_onboard_dump() {
    let api = match HidApi::new() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("HidApi::new failed: {e}");
            std::process::exit(1);
        }
    };
    for info in api.device_list() {
        if info.vendor_id() != LOGITECH_VID
            || info.usage_page() != HIDPP_USAGE_PAGE
            || info.usage() != 0x0002
        {
            continue;
        }
        let Ok(dev) = api.open_path(info.path()) else {
            continue;
        };
        for dev_idx in [0xFFu8, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06] {
            if ping_device(&dev, dev_idx).is_none() {
                continue;
            }
            let Some(oi) = get_feature_index(&dev, dev_idx, FEAT_ONBOARD_PROFILES) else {
                continue;
            };
            let active = get_active_onboard_profile(&dev, dev_idx, oi);
            println!("Active onboard profile (0x8100 fn 0x04): {active:?}");
            let cur_mode = mmmc_core::hidpp::get_onboard_mode(&dev, dev_idx, oi);
            println!("Current onboard mode (0x8100 fn 0x02): {cur_mode:?}");
            // Sector 0 = Profile Directory
            println!("\n[Sector 0x0000 Directory — first 32 bytes]");
            for off in (0..32u16).step_by(16) {
                if let Some(chunk) = read_onboard_memory_16(&dev, dev_idx, oi, 0, off) {
                    let hex: Vec<String> = chunk.iter().map(|b| format!("{b:02X}")).collect();
                    println!("  +{off:02X}: {}", hex.join(" "));
                }
            }
            let _sector = match active {
                Some((hi, lo)) if (hi, lo) != (0, 0) => u16::from_be_bytes([hi, lo]),
                _ => 0x0001u16,
            };
            for s in [0x0001u16, 0x0002u16] {
                println!("\n[Profile Sector 0x{s:04X} — bytes +00..+50 and +F0..+FF]");
                let mut raw = Vec::new();
                for off in (0..256u16).step_by(16) {
                    if let Some(chunk) = read_onboard_memory_16(&dev, dev_idx, oi, s, off) {
                        if off < 0x50 || off >= 0xF0 {
                            let hex: Vec<String> = chunk.iter().map(|b| format!("{b:02X}")).collect();
                            println!("  +{off:02X}: {}", hex.join(" "));
                        }
                        raw.extend_from_slice(&chunk);
                    }
                }
                if raw.len() == 256 {
                    // Check standard CRC-16/CCITT-FALSE over 0..253 or 0..254
                    let crc_253 = mmmc_core::hidpp::crc16_ccitt(&raw[..253]);
                    let crc_254 = mmmc_core::hidpp::crc16_ccitt(&raw[..254]);
                    let stored_fe = u16::from_be_bytes([raw[254], raw[255]]);
                    let stored_fd = u16::from_be_bytes([raw[253], raw[254]]);
                    println!(
                        "  CRC check: stored[254..256]=0x{stored_fe:04X} (calc254=0x{crc_254:04X}) | stored[253..255]=0x{stored_fd:04X} (calc253=0x{crc_253:04X})"
                    );
                }
                // Check standard 0x20 offset (or scan for 0x80 0x01 0x00 0x01 Left Click)
                if let Some(pos) = raw.windows(4).position(|w| w == [0x80, 0x01, 0x00, 0x01]) {
                    println!("\n[Decoded 11 Buttons starting at offset +0x{pos:02X}]");
                    for i in 0..11 {
                        let start = pos + i * 4;
                        if start + 4 <= raw.len() {
                            let b = [raw[start], raw[start + 1], raw[start + 2], raw[start + 3]];
                            println!(
                                "  btn {:>2}: [{:02X} {:02X} {:02X} {:02X}] -> {}",
                                i + 1,
                                b[0],
                                b[1],
                                b[2],
                                b[3],
                                decode_onboard_button_4b(b)
                            );
                        }
                    }
                }
            }
            return;
        }
    }
    eprintln!("No live HID++ device with 0x8100 ONBOARD_PROFILES found.");
}

fn run_dpi_probe() {
    let api = match HidApi::new() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("HidApi::new failed: {e}");
            std::process::exit(1);
        }
    };
    for info in api.device_list() {
        if info.vendor_id() != LOGITECH_VID
            || info.usage_page() != HIDPP_USAGE_PAGE
            || info.usage() != 0x0002
        {
            continue;
        }
        let Ok(dev) = api.open_path(info.path()) else {
            continue;
        };
        for dev_idx in [0xFFu8, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06] {
            if ping_device(&dev, dev_idx).is_none() {
                continue;
            }
            let oi = get_feature_index(&dev, dev_idx, FEAT_ONBOARD_PROFILES);
            let di = get_feature_index(&dev, dev_idx, FEAT_ADJUSTABLE_DPI);
            println!("Device PID=0x{:04X} dev_idx=0x{dev_idx:02X} onboard_idx={oi:?} dpi_idx={di:?}", info.product_id());
            let Some(di) = di else { continue; };
            if let Some(raw) = get_sensor_dpi_list_raw(&dev, dev_idx, di, 0) {
                let hex: Vec<String> = raw[4..20].iter().map(|b| format!("{b:02X}")).collect();
                println!("0x2201 fn 0x01 getSensorDpiList(0): {}", hex.join(" "));
            }
            let orig_mode = oi.and_then(|o| get_onboard_mode(&dev, dev_idx, o));
            println!("Initial mode: {orig_mode:?}");
            let dpi_before = get_sensor_dpi(&dev, dev_idx, di, 0);
            println!("0x2201 getSensorDpi(0) in initial mode: {dpi_before:?}");

            if let Some(o) = oi {
                let sw_ok = set_onboard_mode(&dev, dev_idx, o, 2);
                std::thread::sleep(Duration::from_millis(50));
                let dpi_in_host = get_sensor_dpi(&dev, dev_idx, di, 0);
                println!("Switched to Host Mode (ok={sw_ok}) -> getSensorDpi(0)={dpi_in_host:?}");

                // Try setting 1600 DPI in Host Mode via 0x2201 fn 0x03
                let set_ok = set_sensor_dpi(&dev, dev_idx, di, 0, 1600);
                std::thread::sleep(Duration::from_millis(50));
                let dpi_after_set = get_sensor_dpi(&dev, dev_idx, di, 0);
                println!("After setSensorDpi(0, 1600) (ok={set_ok}) -> getSensorDpi(0)={dpi_after_set:?}");

                // Restore original DPI and mode
                if let Some((orig_dpi, _)) = dpi_before {
                    if orig_dpi >= 100 {
                        let _ = set_sensor_dpi(&dev, dev_idx, di, 0, orig_dpi);
                    }
                }
                if let Some(m) = orig_mode {
                    let _ = set_onboard_mode(&dev, dev_idx, o, m);
                }
            }
            return;
        }
    }
    eprintln!("No live HID++ device with 0x2201 ADJUSTABLE_DPI found.");
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--dpi") {
        run_dpi_probe();
        return;
    }
    if args.iter().any(|a| a == "--onboard") {
        run_onboard_dump();
        return;
    }
    if let Some(pos) = args.iter().position(|a| a == "--spy") {
        let secs = args
            .get(pos + 1)
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(20);
        run_spy(secs);
        return;
    }

    println!("=== MMMC HID++ 2.0/4.2 Full Read-Only Device Probe ===");
    match probe_all_logitech() {
        Ok((ifaces, devices)) => {
            println!("\n[1] Logitech HID Interfaces Found ({}):", ifaces.len());
            for line in &ifaces {
                println!("  {line}");
            }

            println!("\n[2] Live HID++ Devices ({}):", devices.len());
            if devices.is_empty() {
                println!("  (No live HID++ devices responded on usage_page 0xFF00 / usage 0x0002.)");
                return;
            }

            for dev in &devices {
                let name = dev.hidpp_name.as_deref().unwrap_or(&dev.product_string);
                println!("\n------------------------------------------------------------");
                println!(
                    "Device: \"{name}\" | PID=0x{:04X} | dev_idx=0x{:02X} | HID++ {}.{}",
                    dev.pid, dev.device_index, dev.proto_major, dev.proto_minor
                );
                if let Some((pct, status)) = dev.battery {
                    let st_txt = match status {
                        0 => "discharging",
                        1 => "recharging",
                        2 => "slow recharge",
                        3 => "charge complete",
                        _ => "unknown",
                    };
                    println!("Battery: {pct}% ({st_txt})");
                }
                if let Some(nb) = dev.spy_button_count {
                    println!("MOUSE_BUTTON_SPY (0x8110) button count: {nb}");
                }
                if let Some(mode) = dev.onboard_mode {
                    let mtxt = match mode {
                        1 => "Onboard",
                        2 => "Host / Software",
                        _ => "Unknown",
                    };
                    println!("ONBOARD_PROFILES (0x8100) mode: {mode} ({mtxt})");
                }
                if let Some(d) = dev.onboard_desc {
                    println!(
                        "ONBOARD_PROFILES desc: mem_model=0x{:02X} prof_fmt=0x{:02X} macro_fmt=0x{:02X} profiles={} profiles_oob={} buttons={} sectors={} sector_sz={}B",
                        d[4],
                        d[5],
                        d[6],
                        d[7],
                        d[8],
                        d[9],
                        d[10],
                        u16::from_be_bytes([d[11], d[12]])
                    );
                }

                println!("\nAll Features in IFeatureSet ({}):", dev.all_features.len());
                for &(idx, fid, ftype) in &dev.all_features {
                    let known = dev
                        .features
                        .iter()
                        .find(|(id, _, _)| *id == fid)
                        .map(|(_, n, _)| *n)
                        .unwrap_or("");
                    println!("  idx 0x{idx:02X}: 0x{fid:04X} (type=0x{ftype:02X}) {known}");
                }

                if !dev.cids.is_empty() {
                    println!("\nREPROG_CONTROLS_V4 CIDs ({}):", dev.cids.len());
                    println!(
                        "  {:>3}  {:>6}  {:>6}  {:>3}  {:>3}  {:>4}  {:<26}  Flags",
                        "#", "CID", "TID", "Pos", "Grp", "Mask", "Known Name"
                    );
                    for c in &dev.cids {
                        println!(
                            "  {:>3}  0x{:04X}  0x{:04X}  {:>3}  {:>3}  0x{:02X}  {:<26}  {}",
                            c.index,
                            c.cid,
                            c.tid,
                            c.pos,
                            c.group,
                            c.gmask,
                            known_cid_name(c.cid),
                            c.flags_summary()
                        );
                    }
                }
            }
        }
        Err(e) => {
            eprintln!("Probe error: {e}");
            std::process::exit(1);
        }
    }
}
