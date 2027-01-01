use std::mem::size_of;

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

use crate::config::WorkMode;
use crate::gesture::ScreenPt;
use crate::render::{render_countdown_ring, LayeredSurface};

const RING_CLASS_NAME: &str = "TypelessFloatRingOverlay";
const LOGICAL_CANVAS: f32 = 36.0;
const OFFSET_X_LOGICAL: f32 = 17.0;
const OFFSET_Y_LOGICAL: f32 = 19.0;
const FLIP_HYST_X_LOGICAL: f32 = 45.0;
const FLIP_HYST_Y_LOGICAL: f32 = 36.0;

pub struct CursorRingOverlay {
    hwnd: HWND,
    surface: Option<LayeredSurface>,
    visible: bool,
    left_side: bool,
    above: bool,
    last_px: i32,
}

impl CursorRingOverlay {
    pub fn new(hinst: HINSTANCE) -> Option<Self> {
        let cls: Vec<u16> = RING_CLASS_NAME
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        unsafe {
            let wc = WNDCLASSW {
                lpfnWndProc: Some(ring_wndproc),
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
                36,
                36,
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
                left_side: false,
                above: false,
                last_px: 0,
            })
        }
    }

    pub fn update(&mut self, cursor: ScreenPt, progress: f64, mode: WorkMode) {
        let (scale, work_area) = monitor_metrics_at(cursor);
        let px = (LOGICAL_CANVAS * scale).round().max(24.0) as i32;

        if self.surface.is_none() || self.last_px != px {
            self.surface = LayeredSurface::new(px, px);
            self.last_px = px;
        }

        let off_x = (OFFSET_X_LOGICAL * scale).round() as i32;
        let off_y = (OFFSET_Y_LOGICAL * scale).round() as i32;
        let hyst_x = (FLIP_HYST_X_LOGICAL * scale).round() as i32;
        let hyst_y = (FLIP_HYST_Y_LOGICAL * scale).round() as i32;
        let margin = (6.0 * scale).round() as i32;

        let box_left = work_area.0 + margin;
        let box_top = work_area.1 + margin;
        let box_right = work_area.2 - margin;
        let box_bottom = work_area.3 - margin;

        // Match talpo/HUD.swift hysteresis flip so the ring never flickers near screen edges.
        if cursor.x + off_x + px > box_right {
            self.left_side = true;
        } else if cursor.x + off_x + px + hyst_x < box_right {
            self.left_side = false;
        }
        if cursor.y + off_y + px > box_bottom {
            self.above = true;
        } else if cursor.y + off_y + px + hyst_y < box_bottom {
            self.above = false;
        }

        let raw_x = if self.left_side {
            cursor.x - px - off_x
        } else {
            cursor.x + off_x
        };
        let raw_y = if self.above {
            cursor.y - px - off_y
        } else {
            cursor.y + off_y
        };

        let x = raw_x.clamp(box_left, (box_right - px).max(box_left));
        let y = raw_y.clamp(box_top, (box_bottom - px).max(box_top));

        if let Some(ref mut surf) = self.surface {
            render_countdown_ring(surf, LOGICAL_CANVAS, scale, progress, mode);
            surf.present(self.hwnd, x, y, 255);
        }

        if !self.visible {
            self.visible = true;
            unsafe {
                let _ = SetWindowPos(
                    self.hwnd,
                    HWND_TOPMOST,
                    x,
                    y,
                    px,
                    px,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
            }
        } else {
            // Keep countdown ring above other TopMost windows (e.g. scrcpy / Typeless)
            unsafe {
                let _ = SetWindowPos(
                    self.hwnd,
                    HWND_TOPMOST,
                    x,
                    y,
                    px,
                    px,
                    SWP_NOACTIVATE,
                );
            }
        }
    }

    pub fn hide(&mut self) {
        if !self.visible {
            return;
        }
        self.visible = false;
        self.left_side = false;
        self.above = false;
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
    }
}

impl Drop for CursorRingOverlay {
    fn drop(&mut self) {
        if !self.hwnd.0.is_null() {
            unsafe {
                let _ = DestroyWindow(self.hwnd);
            }
        }
    }
}

fn monitor_metrics_at(pt: ScreenPt) -> (f32, (i32, i32, i32, i32)) {
    unsafe {
        let mon = MonitorFromPoint(POINT { x: pt.x, y: pt.y }, MONITOR_DEFAULTTONEAREST);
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

unsafe extern "system" fn ring_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    DefWindowProcW(hwnd, msg, wparam, lparam)
}
