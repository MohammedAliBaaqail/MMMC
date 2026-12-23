use crate::config::NotificationMode;
use parking_lot::Mutex;
use std::sync::atomic::{AtomicIsize, AtomicU8, Ordering};
use std::sync::Arc;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateFontW, CreatePen, CreateSolidBrush, DeleteObject, DrawTextW, EndPaint,
    FillRect, InvalidateRect, Rectangle, SelectObject, SetBkMode, SetTextColor, DT_LEFT,
    DT_NOPREFIX, DT_SINGLELINE, FW_NORMAL, FW_SEMIBOLD, PAINTSTRUCT, PS_SOLID, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, KillTimer, PostMessageW, RegisterClassW,
    SetLayeredWindowAttributes, SetTimer, SetWindowPos, ShowWindow, SystemParametersInfoW,
    CS_HREDRAW, CS_VREDRAW, HWND_TOPMOST, LWA_ALPHA, SPI_GETWORKAREA, SWP_NOACTIVATE,
    SWP_SHOWWINDOW, SW_HIDE, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, WM_APP, WM_DESTROY, WM_PAINT,
    WM_TIMER, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_EX_TRANSPARENT, WS_POPUP,
};

pub const WM_OSD_SHOW: u32 = WM_APP + 10;
const OSD_HIDE_TIMER_ID: usize = 100;
const OSD_WIDTH: i32 = 340;
const OSD_HEIGHT: i32 = 68;

#[derive(Clone, Default)]
struct OsdMessage {
    title: String,
    subtitle: String,
    duration_ms: u32,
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
        if self.mode.load(Ordering::Relaxed) == 2 {
            return; // Disabled
        }
        let raw_hwnd = self.hwnd.load(Ordering::Acquire);
        if raw_hwnd == 0 {
            return;
        }
        {
            let mut lock = self.pending.lock();
            lock.title = title.to_string();
            lock.subtitle = subtitle.to_string();
            lock.duration_ms = duration_ms.max(400);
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

pub struct OsdWindow {
    hwnd: HWND,
    handle: OsdHandle,
}

struct OsdUserState {
    pending: Arc<Mutex<OsdMessage>>,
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
            let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 235, LWA_ALPHA);
        }

        hwnd_atom.store(hwnd.0 as isize, Ordering::Release);

        // Stash pointer via window long ptr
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
            let duration_ms = if !ptr.is_null() {
                (*ptr).pending.lock().duration_ms
            } else {
                2000
            };

            let mut work = RECT::default();
            let _ = SystemParametersInfoW(
                SPI_GETWORKAREA,
                0,
                Some(&mut work as *mut _ as *mut _),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            );
            let x = work.right - OSD_WIDTH - 24;
            let y = work.bottom - OSD_HEIGHT - 24;

            let _ = SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                x,
                y,
                OSD_WIDTH,
                OSD_HEIGHT,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            let _ = InvalidateRect(hwnd, None, true);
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
                let bg_brush = CreateSolidBrush(COLORREF(0x001E_140F)); // #0F141E (BGR)
                let border_pen = CreatePen(PS_SOLID, 2, COLORREF(0x00FF_F000)); // #00F0FF (BGR)
                let rect = RECT {
                    left: 0,
                    top: 0,
                    right: OSD_WIDTH,
                    bottom: OSD_HEIGHT,
                };
                FillRect(hdc, &rect, bg_brush);
                let old_pen = SelectObject(hdc, border_pen);
                let old_brush = SelectObject(hdc, bg_brush);
                let _ = Rectangle(hdc, 1, 1, OSD_WIDTH - 1, OSD_HEIGHT - 1);
                SelectObject(hdc, old_pen);
                SelectObject(hdc, old_brush);

                let ptr = windows::Win32::UI::WindowsAndMessaging::GetWindowLongPtrW(
                    hwnd,
                    windows::Win32::UI::WindowsAndMessaging::GWLP_USERDATA,
                ) as *mut OsdUserState;
                let (title, subtitle) = if !ptr.is_null() {
                    let lock = (*ptr).pending.lock();
                    (lock.title.clone(), lock.subtitle.clone())
                } else {
                    (String::new(), String::new())
                };

                let _ = SetBkMode(hdc, TRANSPARENT);
                if !title.is_empty() || !subtitle.is_empty() {
                    let font_name: Vec<u16> = "Segoe UI\0".encode_utf16().collect();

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
                        SetTextColor(hdc, COLORREF(0x00FF_F000)); // Cyan title
                        let mut t_rect = RECT {
                            left: 16,
                            top: 12,
                            right: OSD_WIDTH - 16,
                            bottom: 34,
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
                        SetTextColor(hdc, COLORREF(0x00DD_E4EA)); // Soft white subtitle
                        let mut s_rect = RECT {
                            left: 16,
                            top: 36,
                            right: OSD_WIDTH - 16,
                            bottom: 58,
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
