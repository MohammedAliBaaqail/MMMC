use crate::config::NotificationMode;
use parking_lot::Mutex;
use std::path::PathBuf;
use std::sync::atomic::{AtomicIsize, AtomicU8, Ordering};
use std::sync::Arc;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateFontW, CreatePen, CreateSolidBrush, DeleteObject, DrawTextW, EndPaint,
    FillRect, GetMonitorInfoW, InvalidateRect, MonitorFromPoint, Rectangle, RoundRect,
    SelectObject, SetBkMode, SetTextColor, StretchDIBits, UpdateWindow, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, DT_CENTER, DT_LEFT, DT_NOPREFIX, DT_SINGLELINE,
    DT_VCENTER, FW_BOLD, FW_NORMAL, FW_SEMIBOLD, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    PAINTSTRUCT, PS_SOLID, SRCCOPY, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetCursorPos, KillTimer, PostMessageW,
    RegisterClassW, SetLayeredWindowAttributes, SetTimer, SetWindowPos, ShowWindow,
    SystemParametersInfoW, CS_HREDRAW, CS_VREDRAW, HWND_TOPMOST, LWA_ALPHA, SPI_GETWORKAREA,
    SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_HIDE, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, WM_APP,
    WM_DESTROY, WM_PAINT, WM_TIMER, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

pub const WM_OSD_SHOW: u32 = WM_APP + 10;
const OSD_HIDE_TIMER_ID: usize = 100;
const OSD_WIDTH: i32 = 340;
const OSD_HEIGHT: i32 = 72;
const OSD_ICON_SIZE: i32 = 76;

const BG_R: u8 = 0x0F;
const BG_G: u8 = 0x14;
const BG_B: u8 = 0x1E;

#[derive(Clone, Default)]
struct OsdIconBitmap {
    width: u32,
    height: u32,
    bgra: Vec<u8>,
}

#[derive(Clone, Default)]
struct OsdMessage {
    title: String,
    subtitle: String,
    duration_ms: u32,
    icon_bitmap: Option<OsdIconBitmap>,
}

#[derive(Clone)]
pub struct OsdHandle {
    hwnd: Arc<AtomicIsize>,
    mode: Arc<AtomicU8>,
    pending: Arc<Mutex<OsdMessage>>,
}

impl OsdHandle {
    pub fn noop() -> Self {
        Self {
            hwnd: Arc::new(AtomicIsize::new(0)),
            mode: Arc::new(AtomicU8::new(2)),
            pending: Arc::new(Mutex::new(OsdMessage::default())),
        }
    }

    pub fn show(&self, title: &str, subtitle: &str, duration_ms: u32) {
        self.show_with_icon(title, subtitle, None, duration_ms);
    }

    pub fn show_with_icon(
        &self,
        title: &str,
        subtitle: &str,
        icon_path: Option<PathBuf>,
        duration_ms: u32,
    ) {
        if self.mode.load(Ordering::Relaxed) == 2 {
            return; // Disabled
        }
        let raw_hwnd = self.hwnd.load(Ordering::Acquire);
        if raw_hwnd == 0 {
            return;
        }
        let icon_bitmap = icon_path.and_then(|p| load_icon_bgra(&p));
        {
            let mut lock = self.pending.lock();
            lock.title = title.to_string();
            lock.subtitle = subtitle.to_string();
            lock.duration_ms = duration_ms.max(400);
            lock.icon_bitmap = icon_bitmap;
        }
        unsafe {
            let _ = PostMessageW(HWND(raw_hwnd as *mut _), WM_OSD_SHOW, WPARAM(0), LPARAM(0));
        }
    }

    pub fn set_mode(&self, mode: NotificationMode) {
        let code = match mode {
            NotificationMode::Text => 0,
            NotificationMode::Icon => 1,
            NotificationMode::Disabled => 2,
        };
        self.mode.store(code, Ordering::Relaxed);
    }
}

/// Decode a PNG/ICO into premultiplied-over-OSD-background top-down 32-bit BGRA pixels for GDI.
fn load_icon_bgra(path: &PathBuf) -> Option<OsdIconBitmap> {
    let bytes = std::fs::read(path).ok()?;
    let img = image::load_from_memory(&bytes).ok()?.to_rgba8();
    let (w, h) = (img.width(), img.height());
    if w == 0 || h == 0 {
        return None;
    }
    let mut bgra = Vec::with_capacity((w * h * 4) as usize);
    for px in img.pixels() {
        let [r, g, b, a] = px.0;
        let af = a as f32 / 255.0;
        let out_r = (r as f32 * af + BG_R as f32 * (1.0 - af)).round() as u8;
        let out_g = (g as f32 * af + BG_G as f32 * (1.0 - af)).round() as u8;
        let out_b = (b as f32 * af + BG_B as f32 * (1.0 - af)).round() as u8;
        bgra.push(out_b);
        bgra.push(out_g);
        bgra.push(out_r);
        bgra.push(255);
    }
    Some(OsdIconBitmap {
        width: w,
        height: h,
        bgra,
    })
}

pub struct OsdWindow {
    hwnd: HWND,
    handle: OsdHandle,
}

struct OsdUserState {
    pending: Arc<Mutex<OsdMessage>>,
    mode: Arc<AtomicU8>,
}

impl OsdWindow {
    pub fn create(mode: NotificationMode) -> Option<Self> {
        let pending = Arc::new(Mutex::new(OsdMessage::default()));
        let hwnd_atom = Arc::new(AtomicIsize::new(0));
        let mode_code = match mode {
            NotificationMode::Text => 0,
            NotificationMode::Icon => 1,
            NotificationMode::Disabled => 2,
        };
        let mode_atom = Arc::new(AtomicU8::new(mode_code));

        let hinstance = unsafe { GetModuleHandleW(None).ok()? };
        let class_name: Vec<u16> = "MMMC_OSD_Window\0".encode_utf16().collect();

        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(osd_wnd_proc),
            hInstance: hinstance.into(),
            lpszClassName: PCWSTR(class_name.as_ptr()),
            ..Default::default()
        };
        unsafe {
            RegisterClassW(&wc);
        }

        let user_state = Box::new(OsdUserState {
            pending: pending.clone(),
            mode: mode_atom.clone(),
        });
        let user_ptr = Box::into_raw(user_state);

        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT,
                PCWSTR(class_name.as_ptr()),
                PCWSTR(class_name.as_ptr()),
                WS_POPUP,
                0,
                0,
                OSD_WIDTH,
                OSD_HEIGHT,
                None,
                None,
                hinstance,
                Some(user_ptr as *const _),
            )
            .ok()?
        };

        unsafe {
            let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 240, LWA_ALPHA);
        }

        hwnd_atom.store(hwnd.0 as isize, Ordering::Release);

        unsafe {
            windows::Win32::UI::WindowsAndMessaging::SetWindowLongPtrW(
                hwnd,
                windows::Win32::UI::WindowsAndMessaging::GWLP_USERDATA,
                user_ptr as isize,
            );
        }

        Some(Self {
            hwnd,
            handle: OsdHandle {
                hwnd: hwnd_atom,
                mode: mode_atom,
                pending,
            },
        })
    }

    pub fn handle(&self) -> OsdHandle {
        self.handle.clone()
    }
}

impl Drop for OsdWindow {
    fn drop(&mut self) {
        self.handle.hwnd.store(0, Ordering::Release);
        unsafe {
            let ptr = windows::Win32::UI::WindowsAndMessaging::GetWindowLongPtrW(
                self.hwnd,
                windows::Win32::UI::WindowsAndMessaging::GWLP_USERDATA,
            ) as *mut OsdUserState;
            let _ = DestroyWindow(self.hwnd);
            if !ptr.is_null() {
                drop(Box::from_raw(ptr));
            }
        }
    }
}

unsafe fn draw_icon_bitmap(
    hdc: windows::Win32::Graphics::Gdi::HDC,
    icon: &OsdIconBitmap,
    dst_x: i32,
    dst_y: i32,
    dst_w: i32,
    dst_h: i32,
) {
    let bi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: icon.width as i32,
            biHeight: -(icon.height as i32), // top-down
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let _ = StretchDIBits(
        hdc,
        dst_x,
        dst_y,
        dst_w,
        dst_h,
        0,
        0,
        icon.width as i32,
        icon.height as i32,
        Some(icon.bgra.as_ptr() as *const _),
        &bi,
        DIB_RGB_COLORS,
        SRCCOPY,
    );
}

unsafe extern "system" fn osd_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_OSD_SHOW => {
            let ptr = windows::Win32::UI::WindowsAndMessaging::GetWindowLongPtrW(
                hwnd,
                windows::Win32::UI::WindowsAndMessaging::GWLP_USERDATA,
            ) as *mut OsdUserState;
            let (duration_ms, mode_code, is_profile_toast) = if !ptr.is_null() {
                let lock = (*ptr).pending.lock();
                (
                    lock.duration_ms,
                    (*ptr).mode.load(Ordering::Relaxed),
                    lock.title.starts_with("Profile: "),
                )
            } else {
                (2000, 0, false)
            };

            let use_icon_only = mode_code == 1 && is_profile_toast;
            let (w, h) = if use_icon_only {
                (OSD_ICON_SIZE, OSD_ICON_SIZE)
            } else {
                (OSD_WIDTH, OSD_HEIGHT)
            };

            // Position on the bottom-right corner of the monitor where the mouse cursor is!
            let mut work = RECT::default();
            let mut pt = POINT::default();
            if GetCursorPos(&mut pt).is_ok() {
                let hmon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
                let mut mi = MONITORINFO {
                    cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                    ..Default::default()
                };
                if GetMonitorInfoW(hmon, &mut mi).as_bool() {
                    work = mi.rcWork;
                }
            }
            if work.right <= work.left || work.bottom <= work.top {
                let _ = SystemParametersInfoW(
                    SPI_GETWORKAREA,
                    0,
                    Some(&mut work as *mut _ as *mut _),
                    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
                );
            }
            let x = work.right - w - 24;
            let y = work.bottom - h - 24;

            let _ = SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                x,
                y,
                w,
                h,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            let _ = InvalidateRect(hwnd, None, true);
            let _ = UpdateWindow(hwnd);
            let _ = SetTimer(hwnd, OSD_HIDE_TIMER_ID, duration_ms, None);
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == OSD_HIDE_TIMER_ID => {
            let _ = KillTimer(hwnd, OSD_HIDE_TIMER_ID);
            let _ = ShowWindow(hwnd, SW_HIDE);
            LRESULT(0)
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);
            if !hdc.is_invalid() {
                let ptr = windows::Win32::UI::WindowsAndMessaging::GetWindowLongPtrW(
                    hwnd,
                    windows::Win32::UI::WindowsAndMessaging::GWLP_USERDATA,
                ) as *mut OsdUserState;
                let (title, subtitle, mode_code, icon_opt) = if !ptr.is_null() {
                    let lock = (*ptr).pending.lock();
                    (
                        lock.title.clone(),
                        lock.subtitle.clone(),
                        (*ptr).mode.load(Ordering::Relaxed),
                        lock.icon_bitmap.clone(),
                    )
                } else {
                    (String::new(), String::new(), 0, None)
                };

                let use_icon_only = mode_code == 1 && title.starts_with("Profile: ");
                let (w, h) = if use_icon_only {
                    (OSD_ICON_SIZE, OSD_ICON_SIZE)
                } else {
                    (OSD_WIDTH, OSD_HEIGHT)
                };

                let is_desktop = title.to_ascii_lowercase().contains("desktop");
                let accent_bgr = if is_desktop {
                    COLORREF(0x0081_B910) // #10B981 green (BGR)
                } else {
                    COLORREF(0x00FF_F000) // #00F0FF cyan (BGR)
                };

                let bg_brush = CreateSolidBrush(COLORREF(
                    ((BG_B as u32) << 16) | ((BG_G as u32) << 8) | (BG_R as u32),
                ));
                let border_pen = CreatePen(PS_SOLID, 2, accent_bgr);
                let rect = RECT {
                    left: 0,
                    top: 0,
                    right: w,
                    bottom: h,
                };
                FillRect(hdc, &rect, bg_brush);
                let old_pen = SelectObject(hdc, border_pen);
                let old_brush = SelectObject(hdc, bg_brush);
                let _ = RoundRect(hdc, 1, 1, w - 1, h - 1, 12, 12);
                SelectObject(hdc, old_pen);
                SelectObject(hdc, old_brush);

                let _ = SetBkMode(hdc, TRANSPARENT);
                let font_name: Vec<u16> = "Segoe UI\0".encode_utf16().collect();

                if use_icon_only {
                    // Icon-Only Mode: draw real app icon centered!
                    if let Some(ref ico) = icon_opt {
                        let sz = 48;
                        draw_icon_bitmap(hdc, ico, (w - sz) / 2, (h - sz) / 2, sz, sz);
                    } else if is_desktop {
                        // Crisp green monitor glyph for Desktop
                        let mon_pen = CreatePen(PS_SOLID, 2, accent_bgr);
                        let op = SelectObject(hdc, mon_pen);
                        let ob = SelectObject(hdc, bg_brush);
                        let _ = Rectangle(hdc, 20, 18, w - 20, h - 26);
                        let _ = Rectangle(hdc, 33, h - 26, w - 33, h - 20);
                        let _ = Rectangle(hdc, 26, h - 20, w - 26, h - 17);
                        SelectObject(hdc, op);
                        SelectObject(hdc, ob);
                        let _ = DeleteObject(mon_pen);
                    } else {
                        let clean = title.strip_prefix("Profile: ").unwrap_or(&title).trim();
                        let ch = clean
                            .chars()
                            .next()
                            .unwrap_or('M')
                            .to_ascii_uppercase()
                            .to_string();
                        let icon_font = CreateFontW(
                            -30,
                            0,
                            0,
                            0,
                            FW_BOLD.0 as i32,
                            0,
                            0,
                            0,
                            0,
                            0,
                            0,
                            0,
                            0,
                            PCWSTR(font_name.as_ptr()),
                        );
                        let old_font = SelectObject(hdc, icon_font);
                        SetTextColor(hdc, accent_bgr);
                        let mut i_rect = RECT {
                            left: 0,
                            top: 0,
                            right: w,
                            bottom: h,
                        };
                        let mut wide: Vec<u16> = ch.encode_utf16().collect();
                        DrawTextW(
                            hdc,
                            &mut wide,
                            &mut i_rect,
                            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                        );
                        SelectObject(hdc, old_font);
                        let _ = DeleteObject(icon_font);
                    }
                } else if !title.is_empty() || !subtitle.is_empty() {
                    let text_left = if let Some(ref ico) = icon_opt {
                        draw_icon_bitmap(hdc, ico, 14, (h - 40) / 2, 40, 40);
                        66
                    } else {
                        16
                    };

                    let title_font = CreateFontW(
                        -15,
                        0,
                        0,
                        0,
                        FW_SEMIBOLD.0 as i32,
                        0,
                        0,
                        0,
                        0,
                        0,
                        0,
                        0,
                        0,
                        PCWSTR(font_name.as_ptr()),
                    );
                    let old_font = SelectObject(hdc, title_font);
                    if !title.is_empty() {
                        SetTextColor(hdc, accent_bgr);
                        let mut t_rect = RECT {
                            left: text_left,
                            top: 14,
                            right: w - 16,
                            bottom: 36,
                        };
                        let mut t_wide: Vec<u16> = title.encode_utf16().collect();
                        if !t_wide.is_empty() {
                            DrawTextW(
                                hdc,
                                &mut t_wide,
                                &mut t_rect,
                                DT_LEFT | DT_SINGLELINE | DT_NOPREFIX,
                            );
                        }
                    }

                    let sub_font = CreateFontW(
                        -12,
                        0,
                        0,
                        0,
                        FW_NORMAL.0 as i32,
                        0,
                        0,
                        0,
                        0,
                        0,
                        0,
                        0,
                        0,
                        PCWSTR(font_name.as_ptr()),
                    );
                    SelectObject(hdc, sub_font);
                    if !subtitle.is_empty() {
                        SetTextColor(hdc, COLORREF(0x00DD_E4EA));
                        let mut s_rect = RECT {
                            left: text_left,
                            top: 38,
                            right: w - 16,
                            bottom: 60,
                        };
                        let mut s_wide: Vec<u16> = subtitle.encode_utf16().collect();
                        if !s_wide.is_empty() {
                            DrawTextW(
                                hdc,
                                &mut s_wide,
                                &mut s_rect,
                                DT_LEFT | DT_SINGLELINE | DT_NOPREFIX,
                            );
                        }
                    }

                    SelectObject(hdc, old_font);
                    let _ = DeleteObject(title_font);
                    let _ = DeleteObject(sub_font);
                }
                let _ = DeleteObject(border_pen);
                let _ = DeleteObject(bg_brush);
            }
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_DESTROY => LRESULT(0),
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
