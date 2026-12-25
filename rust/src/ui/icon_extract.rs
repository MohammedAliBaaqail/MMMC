use egui::{ColorImage, Context, TextureHandle, TextureOptions};
use std::collections::HashMap;
use std::path::Path;

#[derive(Default)]
pub struct RunningAppIconCache {
    textures: HashMap<String, Option<TextureHandle>>,
}

impl RunningAppIconCache {
    pub fn get_or_load(
        &mut self,
        ctx: &Context,
        exe_name: &str,
        exe_path: &Path,
        asset_root: Option<&Path>,
    ) -> Option<&TextureHandle> {
        let key = exe_name.to_ascii_lowercase();
        if !self.textures.contains_key(&key) {
            let img = load_from_web_icons(exe_name, asset_root)
                .or_else(|| extract_exe_icon_rgba(exe_path));
            let tex = img.map(|(w, h, rgba)| {
                let ci = ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba);
                ctx.load_texture(format!("win_ico_{key}"), ci, TextureOptions::LINEAR)
            });
            self.textures.insert(key.clone(), tex);
        }
        self.textures.get(&key).and_then(|o| o.as_ref())
    }
}

fn load_from_web_icons(exe_name: &str, asset_root: Option<&Path>) -> Option<(u32, u32, Vec<u8>)> {
    let root = asset_root?;
    let stem = exe_name
        .strip_suffix(".exe")
        .or_else(|| exe_name.strip_suffix(".EXE"))
        .unwrap_or(exe_name)
        .to_ascii_lowercase();
    let dir = root.join("web").join("icons");
    let entries = std::fs::read_dir(dir).ok()?;
    for e in entries.flatten() {
        let p = e.path();
        if p.extension().and_then(|s| s.to_str()).map(|s| s.eq_ignore_ascii_case("png")) != Some(true) {
            continue;
        }
        let fstem = p
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if fstem == stem {
            let bytes = std::fs::read(&p).ok()?;
            let rgba = image::load_from_memory(&bytes).ok()?.to_rgba8();
            return Some((rgba.width(), rgba.height(), rgba.into_raw()));
        }
    }
    None
}

#[cfg(windows)]
fn extract_exe_icon_rgba(exe_path: &Path) -> Option<(u32, u32, Vec<u8>)> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, GetObjectW, BITMAP,
        BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
    };
    use windows::Win32::UI::Shell::ExtractIconExW;
    use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, ICONINFO};

    if !exe_path.exists() {
        return None;
    }
    let wide: Vec<u16> = OsStr::new(exe_path.as_os_str())
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    unsafe {
        let mut large: [HICON; 1] = [HICON::default()];
        let count = ExtractIconExW(PCWSTR(wide.as_ptr()), 0, Some(large.as_mut_ptr()), None, 1);
        if count == 0 || large[0].is_invalid() {
            return None;
        }
        let hicon = large[0];

        let mut info = ICONINFO::default();
        if GetIconInfo(hicon, &mut info).is_err() {
            let _ = DestroyIcon(hicon);
            return None;
        }

        let mut bm = BITMAP::default();
        let got = GetObjectW(
            info.hbmColor,
            std::mem::size_of::<BITMAP>() as i32,
            Some(&mut bm as *mut _ as *mut _),
        );
        if got == 0 || bm.bmWidth <= 0 || bm.bmHeight <= 0 {
            if !info.hbmColor.is_invalid() {
                let _ = DeleteObject(info.hbmColor);
            }
            if !info.hbmMask.is_invalid() {
                let _ = DeleteObject(info.hbmMask);
            }
            let _ = DestroyIcon(hicon);
            return None;
        }

        let w = bm.bmWidth as u32;
        let h = bm.bmHeight as u32;
        let mut bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w as i32,
                biHeight: -(h as i32), // top-down
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };

        let mut pixels = vec![0u8; (w * h * 4) as usize];
        let hdc = CreateCompatibleDC(None);
        let lines = GetDIBits(
            hdc,
            info.hbmColor,
            0,
            h,
            Some(pixels.as_mut_ptr() as *mut _),
            &mut bi,
            DIB_RGB_COLORS,
        );
        let _ = DeleteDC(hdc);
        if !info.hbmColor.is_invalid() {
            let _ = DeleteObject(info.hbmColor);
        }
        if !info.hbmMask.is_invalid() {
            let _ = DeleteObject(info.hbmMask);
        }
        let _ = DestroyIcon(hicon);

        if lines == 0 {
            return None;
        }
        // Convert BGRA -> RGBA and fix fully-transparent alpha from legacy icons
        let any_alpha = pixels.chunks_exact(4).any(|px| px[3] != 0);
        for px in pixels.chunks_exact_mut(4) {
            px.swap(0, 2);
            if !any_alpha {
                px[3] = 255;
            }
        }
        Some((w, h, pixels))
    }
}

#[cfg(not(windows))]
fn extract_exe_icon_rgba(_exe_path: &Path) -> Option<(u32, u32, Vec<u8>)> {
    None
}
