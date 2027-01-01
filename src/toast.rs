use std::mem::size_of;
use std::time::{Duration, Instant};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, RegisterClassW, SetWindowPos, ShowWindow,
    HWND_TOPMOST, SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_HIDE, WNDCLASSW, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

use crate::render::{measure_toast_logical, render_toast, LayeredSurface};

const TOAST_CLASS_NAME: &str = "TypelessFloatToastOverlay";

pub struct ToastOverlay {
    hwnd: HWND,
    surface: Option<LayeredSurface>,
    visible: bool,
    hide_at: Option<Instant>,
}

impl ToastOverlay {
    pub fn new(hinst: HINSTANCE) -> Option<Self> {
        let cls: Vec<u16> = TOAST_CLASS_NAME
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        unsafe {
            let wc = WNDCLASSW {
                lpfnWndProc: Some(toast_wndproc),
                hInstance: hinst,
                lpszClassName: PCWSTR(cls.as_ptr()),
                ..Default::default()
            };
            let _ = RegisterClassW(&wc);

            let hwnd = CreateWindowExW(
                WS_EX_NOACTIVATE
                    | WS_EX_TOOLWINDOW
                    | WS_EX_LAYERED
                    | WS_EX_TRANSPARENT
                    | WS_EX_TOPMOST,
                PCWSTR(cls.as_ptr()),
                PCWSTR::null(),
                WS_POPUP,
                0,
                0,
                120,
                34,
                None,
                None,
                hinst,
                None,
            )
            .ok()?;

            Some(Self {
                hwnd,
                surface: None,
                visible: false,
                hide_at: None,
            })
        }
    }

    /// Shows a non-activating rounded toast beside the floating button anchor `(left, top, width, height)`.
    pub fn show(
        &mut self,
        anchor: (i32, i32, i32, i32),
        text: &str,
        is_warning: bool,
        duration_ms: u64,
    ) {
        let (ax, ay, aw, ah) = anchor;
        let center_x = ax + aw / 2;
        let center_y = ay + ah / 2;
        let (scale, work) = monitor_metrics(center_x, center_y);

        let (lw, lh) = measure_toast_logical(text);
        let pw = (lw * scale).round().max(64.0) as i32;
        let ph = (lh * scale).round().max(28.0) as i32;

        let need_new = self
            .surface
            .as_ref()
            .map_or(true, |s| s.width != pw || s.height != ph);
        if need_new {
            self.surface = LayeredSurface::new(pw, ph);
        }

        let gap = (8.0 * scale).round() as i32;
        let margin = (8.0 * scale).round() as i32;
        // Prefer placing to the left of the floating button if near right edge, otherwise right.
        let mut x = ax + aw + gap;
        if x + pw > work.2 - margin {
            x = ax - pw - gap;
        }
        x = x.clamp(work.0 + margin, (work.2 - margin - pw).max(work.0 + margin));
        let y = (center_y - ph / 2).clamp(work.1 + margin, (work.3 - margin - ph).max(work.1 + margin));

        if let Some(ref mut surf) = self.surface {
            render_toast(surf, lw, lh, scale, text, is_warning);
            surf.present(self.hwnd, x, y, 255);
        }

        self.visible = true;
        self.hide_at = Some(Instant::now() + Duration::from_millis(duration_ms));
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                x,
                y,
                pw,
                ph,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }
    }

    pub fn poll_auto_hide(&mut self) {
        if let Some(deadline) = self.hide_at {
            if Instant::now() >= deadline {
                self.hide();
            }
        }
    }

    pub fn is_visible(&self) -> bool {
        self.visible
    }

    pub fn hide(&mut self) {
        self.hide_at = None;
        if !self.visible {
            return;
        }
        self.visible = false;
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
    }
}

impl Drop for ToastOverlay {
    fn drop(&mut self) {
        if !self.hwnd.0.is_null() {
            unsafe {
                let _ = DestroyWindow(self.hwnd);
            }
        }
    }
}

fn monitor_metrics(x: i32, y: i32) -> (f32, (i32, i32, i32, i32)) {
    unsafe {
        let mon = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
        let mut scale = 1.0f32;
        let mut dx = 96u32;
        let mut dy = 96u32;
        if GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy).is_ok()
            && (72..=768).contains(&dx)
        {
            scale = dx as f32 / 96.0;
        }
        let mut mi = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(mon, &mut mi).as_bool() {
            let r = mi.rcWork;
            return (scale, (r.left, r.top, r.right, r.bottom));
        }
        (scale, (0, 0, 1920, 1080))
    }
}

unsafe extern "system" fn toast_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    DefWindowProcW(hwnd, msg, wparam, lparam)
}
