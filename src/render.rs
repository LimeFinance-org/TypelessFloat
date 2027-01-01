use std::mem::size_of;
use std::ptr;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{BOOL, COLORREF, HWND, POINT, SIZE};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC, SelectObject,
    AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS,
    HBITMAP, HDC, HGDIOBJ,
};
use windows::Win32::Graphics::GdiPlus::{
    CompositingModeSourceOver, CompositingQualityHighQuality, FillModeAlternate, FontStyleBold,
    FontStyleRegular, GdipAddPathEllipse, GdipAddPathLine, GdipAddPathString,
    GdipBitmapUnlockBits, GdipCloneBitmapAreaI, GdipCreateBitmapFromScan0, GdipCreateFont,
    GdipCreateFontFamilyFromName, GdipCreateFromHDC, GdipCreateLineBrushFromRect,
    GdipCreatePath, GdipCreatePathGradientFromPath, GdipCreatePen1, GdipCreateSolidFill,
    GdipCreateStringFormat, GdipDeleteBrush, GdipDeleteFont, GdipDeleteFontFamily,
    GdipDeleteGraphics, GdipDeleteMatrix, GdipDeletePath, GdipDeletePen, GdipDeleteStringFormat,
    GdipDisposeImage, GdipDrawArc, GdipDrawEllipse, GdipDrawImageRect, GdipDrawPath,
    GdipDrawString, GdipFillEllipse, GdipFillPath, GdipGetGenericFontFamilySansSerif,
    GdipGetPathWorldBounds, GdipGraphicsClear, GdipMeasureString, GdipScaleWorldTransform,
    GdipSetCompositingMode, GdipSetCompositingQuality, GdipSetInterpolationMode,
    GdipSetPenLineCap197819, GdipSetPathGradientCenterColor, GdipSetPathGradientFocusScales,
    GdipSetPathGradientSurroundColorsWithCount, GdipSetPixelOffsetMode, GdipSetSmoothingMode,
    GdipSetStringFormatAlign, GdipSetStringFormatLineAlign, GdipSetTextRenderingHint,
    GdipTransformPath, GdipTranslateMatrix, GdiplusShutdown, GdiplusStartup, GdiplusStartupInput,
    GpBitmap, GpBrush, GpFont, GpFontFamily, GpGraphics, GpLineGradient, Matrix, GpPath,
    GpPathGradient, GpPen, GpSolidFill, GpStringFormat, InterpolationModeHighQualityBicubic,
    LineCapRound, LinearGradientModeVertical, MatrixOrderAppend, MatrixOrderPrepend,
    PixelOffsetModeHighQuality, RectF, SmoothingModeAntiAlias, StringAlignmentCenter,
    StringAlignmentNear, TextRenderingHintAntiAliasGridFit, UnitPixel, WrapModeTileFlipXY,
    GdipCreateMatrix,
};
use windows::Win32::UI::WindowsAndMessaging::{UpdateLayeredWindow, ULW_ALPHA};

use crate::config::WorkMode;

const BUTTON_PNG_BYTES: &[u8] = include_bytes!("../assets/button.png");

/// PixelFormat32bppPARGB = (11 | (32 << 8) | 0x00040000 | 0x00080000 | 0x00020000) = 0xE200B
const PIXEL_FORMAT_32BPP_ARGB: i32 = 0x0026_200A;

pub struct GdiplusGuard {
    token: usize,
}

impl GdiplusGuard {
    pub fn init() -> Option<Self> {
        let mut token = 0usize;
        let input = GdiplusStartupInput {
            GdiplusVersion: 1,
            DebugEventCallback: 0,
            SuppressBackgroundThread: BOOL(0),
            SuppressExternalCodecs: BOOL(0),
        };
        let status = unsafe { GdiplusStartup(&mut token, &input, ptr::null_mut()) };
        if status.0 == 0 {
            Some(Self { token })
        } else {
            None
        }
    }
}

impl Drop for GdiplusGuard {
    fn drop(&mut self) {
        if self.token != 0 {
            unsafe { GdiplusShutdown(self.token) };
        }
    }
}

/// Top-down 32-bit premultiplied BGRA DIB buffer suitable for `UpdateLayeredWindow`.
pub struct LayeredSurface {
    pub width: i32,
    pub height: i32,
    pub hdc: HDC,
    pub hbmp: HBITMAP,
    old_obj: HGDIOBJ,
    bits: *mut u8,
}

impl LayeredSurface {
    pub fn new(width: i32, height: i32) -> Option<Self> {
        let w = width.max(1);
        let h = height.max(1);
        unsafe {
            let screen_dc = GetDC(None);
            let mem_dc = CreateCompatibleDC(screen_dc);
            ReleaseDC(None, screen_dc);
            if mem_dc.is_invalid() {
                return None;
            }

            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h, // top-down DIB
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };

            let mut bits: *mut std::ffi::c_void = ptr::null_mut();
            let hbmp = CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut bits, None, 0)
                .ok()?;
            if hbmp.is_invalid() || bits.is_null() {
                let _ = DeleteDC(mem_dc);
                return None;
            }
            let old_obj = SelectObject(mem_dc, HGDIOBJ(hbmp.0));
            Some(Self {
                width: w,
                height: h,
                hdc: mem_dc,
                hbmp,
                old_obj,
                bits: bits as *mut u8,
            })
        }
    }

    pub fn clear(&mut self) {
        let len = (self.width as usize) * (self.height as usize) * 4;
        unsafe {
            ptr::write_bytes(self.bits, 0, len);
        }
    }

    pub fn alpha_at(&self, x: i32, y: i32) -> u8 {
        if x < 0 || y < 0 || x >= self.width || y >= self.height {
            return 0;
        }
        let idx = ((y as usize) * (self.width as usize) + (x as usize)) * 4 + 3;
        unsafe { *self.bits.add(idx) }
    }

    pub fn present(&self, hwnd: HWND, x: i32, y: i32, global_alpha: u8) -> bool {
        unsafe {
            let screen_dc = GetDC(None);
            let dst = POINT { x, y };
            let src = POINT { x: 0, y: 0 };
            let sz = SIZE {
                cx: self.width,
                cy: self.height,
            };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: global_alpha,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            let ok = UpdateLayeredWindow(
                hwnd,
                screen_dc,
                Some(&dst),
                Some(&sz),
                self.hdc,
                Some(&src),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            )
            .is_ok();
            ReleaseDC(None, screen_dc);
            ok
        }
    }
}

impl Drop for LayeredSurface {
    fn drop(&mut self) {
        unsafe {
            if !self.hdc.is_invalid() {
                if !self.old_obj.is_invalid() {
                    SelectObject(self.hdc, self.old_obj);
                }
                let _ = DeleteDC(self.hdc);
            }
            if !self.hbmp.is_invalid() {
                let _ = DeleteObject(HGDIOBJ(self.hbmp.0));
            }
        }
    }
}

/// Decoded RGBA icon buffers + GDI+ `GpBitmap` handles for all 3 modes.
pub struct IconSet {
    _dictation_buf: Vec<u8>,
    _translation_buf: Vec<u8>,
    _ask_buf: Vec<u8>,
    dictation_bmp: *mut GpBitmap,
    translation_bmp: *mut GpBitmap,
    ask_bmp: *mut GpBitmap,
}

impl IconSet {
    pub fn load_embedded() -> Option<Self> {
        let (w, h, rgba) = decode_png_rgba(BUTTON_PNG_BYTES)?;
        let bgra_dict = rgba_to_bgra(&rgba);
        let bgra_trans = tint_bgra_hsl(&bgra_dict, 122.0, 1.02, 0.96);
        let bgra_ask = tint_bgra_hsl(&bgra_dict, 186.0, 1.04, 0.95);

        // Keep owned buffers alive for the lifetime of the GpBitmap (GdipCreateBitmapFromScan0 borrows scan0)
        let mut set = Self {
            _dictation_buf: bgra_dict,
            _translation_buf: bgra_trans,
            _ask_buf: bgra_ask,
            dictation_bmp: ptr::null_mut(),
            translation_bmp: ptr::null_mut(),
            ask_bmp: ptr::null_mut(),
        };

        let stride = (w as i32) * 4;
        unsafe {
            let mut b1 = ptr::null_mut();
            let mut b2 = ptr::null_mut();
            let mut b3 = ptr::null_mut();
            GdipCreateBitmapFromScan0(
                w as i32,
                h as i32,
                stride,
                PIXEL_FORMAT_32BPP_ARGB,
                Some(set._dictation_buf.as_ptr()),
                &mut b1,
            );
            GdipCreateBitmapFromScan0(
                w as i32,
                h as i32,
                stride,
                PIXEL_FORMAT_32BPP_ARGB,
                Some(set._translation_buf.as_ptr()),
                &mut b2,
            );
            GdipCreateBitmapFromScan0(
                w as i32,
                h as i32,
                stride,
                PIXEL_FORMAT_32BPP_ARGB,
                Some(set._ask_buf.as_ptr()),
                &mut b3,
            );
            set.dictation_bmp = b1;
            set.translation_bmp = b2;
            set.ask_bmp = b3;
        }
        Some(set)
    }

    pub fn bitmap_for(&self, mode: WorkMode) -> *mut GpBitmap {
        match mode {
            WorkMode::Dictation => self.dictation_bmp,
            WorkMode::Translation => self.translation_bmp,
            WorkMode::AskAnything => self.ask_bmp,
        }
    }
}

impl Drop for IconSet {
    fn drop(&mut self) {
        unsafe {
            if !self.dictation_bmp.is_null() {
                GdipDisposeImage(self.dictation_bmp as *mut _);
            }
            if !self.translation_bmp.is_null() {
                GdipDisposeImage(self.translation_bmp as *mut _);
            }
            if !self.ask_bmp.is_null() {
                GdipDisposeImage(self.ask_bmp as *mut _);
            }
        }
    }
}

fn decode_png_rgba(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0u8; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    let raw = &buf[..info.buffer_size()];
    let rgba = match info.color_type {
        png::ColorType::Rgba => raw.to_vec(),
        png::ColorType::Rgb => {
            let mut out = Vec::with_capacity((info.width * info.height * 4) as usize);
            for chunk in raw.chunks_exact(3) {
                out.extend_from_slice(&[chunk[0], chunk[1], chunk[2], 255]);
            }
            out
        }
        png::ColorType::GrayscaleAlpha => {
            let mut out = Vec::with_capacity((info.width * info.height * 4) as usize);
            for chunk in raw.chunks_exact(2) {
                out.extend_from_slice(&[chunk[0], chunk[0], chunk[0], chunk[1]]);
            }
            out
        }
        png::ColorType::Grayscale => {
            let mut out = Vec::with_capacity((info.width * info.height * 4) as usize);
            for &g in raw {
                out.extend_from_slice(&[g, g, g, 255]);
            }
            out
        }
        _ => return None,
    };
    Some((info.width, info.height, rgba))
}

fn rgba_to_bgra(rgba: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; rgba.len()];
    for (dst, src) in out.chunks_exact_mut(4).zip(rgba.chunks_exact(4)) {
        dst[0] = src[2]; // B
        dst[1] = src[1]; // G
        dst[2] = src[0]; // R
        dst[3] = src[3]; // A
    }
    out
}

fn tint_bgra_hsl(src: &[u8], hue_shift_deg: f32, sat_scale: f32, lit_scale: f32) -> Vec<u8> {
    let mut out = src.to_vec();
    for px in out.chunks_exact_mut(4) {
        let a = px[3];
        if a == 0 {
            continue;
        }
        let b = px[0] as f32 / 255.0;
        let g = px[1] as f32 / 255.0;
        let r = px[2] as f32 / 255.0;

        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let delta = max - min;
        if delta < 0.002 {
            continue;
        }
        let l = (max + min) * 0.5;
        let s = if l > 0.5 {
            delta / (2.0 - max - min)
        } else {
            delta / (max + min)
        };
        let mut hue = if (max - r).abs() < 1e-6 {
            (g - b) / delta + if g < b { 6.0 } else { 0.0 }
        } else if (max - g).abs() < 1e-6 {
            (b - r) / delta + 2.0
        } else {
            (r - g) / delta + 4.0
        };
        hue *= 60.0;

        let mut new_hue = (hue + hue_shift_deg) % 360.0;
        if new_hue < 0.0 {
            new_hue += 360.0;
        }
        let new_sat = (s * sat_scale).min(1.0);
        let new_lit = (l * lit_scale).clamp(0.0, 1.0);

        let (nr, ng, nb) = hsl_to_rgb(new_hue, new_sat, new_lit);
        px[0] = (nb * 255.0).round().clamp(0.0, 255.0) as u8;
        px[1] = (ng * 255.0).round().clamp(0.0, 255.0) as u8;
        px[2] = (nr * 255.0).round().clamp(0.0, 255.0) as u8;
    }
    out
}

fn hsl_to_rgb(h: f32, s: f32, l: f32) -> (f32, f32, f32) {
    if s <= 0.0001 {
        return (l, l, l);
    }
    let q = if l < 0.5 {
        l * (1.0 + s)
    } else {
        l + s - l * s
    };
    let p = 2.0 * l - q;
    let hk = h / 360.0;
    (
        hue_to_channel(p, q, hk + 1.0 / 3.0),
        hue_to_channel(p, q, hk),
        hue_to_channel(p, q, hk - 1.0 / 3.0),
    )
}

fn hue_to_channel(p: f32, q: f32, mut t: f32) -> f32 {
    if t < 0.0 {
        t += 1.0;
    }
    if t > 1.0 {
        t -= 1.0;
    }
    if t < 1.0 / 6.0 {
        return p + (q - p) * 6.0 * t;
    }
    if t < 0.5 {
        return q;
    }
    if t < 2.0 / 3.0 {
        return p + (q - p) * (2.0 / 3.0 - t) * 6.0;
    }
    p
}

#[inline]
pub const fn argb(a: u8, r: u8, g: u8, b: u8) -> u32 {
    ((a as u32) << 24) | ((r as u32) << 16) | ((g as u32) << 8) | (b as u32)
}

fn setup_high_quality(g: *mut GpGraphics, scale: f32) {
    unsafe {
        GdipSetCompositingMode(g, CompositingModeSourceOver);
        GdipSetCompositingQuality(g, CompositingQualityHighQuality);
        GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
        GdipSetInterpolationMode(g, InterpolationModeHighQualityBicubic);
        GdipSetPixelOffsetMode(g, PixelOffsetModeHighQuality);
        GdipSetTextRenderingHint(g, TextRenderingHintAntiAliasGridFit);
        GdipGraphicsClear(g, 0);
        GdipScaleWorldTransform(g, scale, scale, MatrixOrderPrepend);
    }
}

/// Renders the desktop floating button (soft shadow + tinted icon + `译`/`问` badge).
pub fn render_float_button(
    surface: &mut LayeredSurface,
    logical_canvas: f32,
    scale: f32,
    visual_size: f32,
    mode: WorkMode,
    icons: Option<&IconSet>,
) {
    surface.clear();
    unsafe {
        let mut g: *mut GpGraphics = ptr::null_mut();
        if GdipCreateFromHDC(surface.hdc, &mut g).0 != 0 || g.is_null() {
            return;
        }
        setup_high_quality(g, scale);

        let cx = logical_canvas / 2.0;
        let cy = logical_canvas / 2.0;

        // 1. Soft radial shadow
        let shadow_color = match mode {
            WorkMode::Translation => argb(68, 16, 42, 82),
            WorkMode::AskAnything => argb(68, 46, 18, 86),
            WorkMode::Dictation => argb(68, 25, 40, 18),
        };
        let radius = (visual_size / 2.0 - 4.0).max(12.0);
        draw_radial_shadow(g, cx - radius, cy - radius + 3.0, radius * 2.0, radius * 2.0, shadow_color, 0.45);

        // 2. Main icon
        let bmp = icons.map(|s| s.bitmap_for(mode)).unwrap_or(ptr::null_mut());
        if !bmp.is_null() {
            let x = cx - visual_size / 2.0;
            let y = cy - visual_size / 2.0;
            GdipDrawImageRect(g, bmp as *mut _, x, y, visual_size, visual_size);
        } else {
            let fallback_color = match mode {
                WorkMode::Translation => argb(255, 46, 125, 232),
                WorkMode::AskAnything => argb(255, 132, 74, 232),
                WorkMode::Dictation => argb(255, 120, 160, 70),
            };
            let mut br: *mut GpSolidFill = ptr::null_mut();
            GdipCreateSolidFill(fallback_color, &mut br);
            if !br.is_null() {
                GdipFillEllipse(
                    g,
                    br as *mut GpBrush,
                    cx - visual_size / 2.0,
                    cy - visual_size / 2.0,
                    visual_size,
                    visual_size,
                );
                GdipDeleteBrush(br as *mut GpBrush);
            }
        }

        // 3. Mode badge for Translation / AskAnything
        match mode {
            WorkMode::Translation => {
                draw_mode_badge(
                    g,
                    cx,
                    cy,
                    visual_size,
                    "译",
                    argb(255, 52, 134, 248),
                    argb(255, 24, 92, 206),
                    argb(95, 10, 30, 70),
                );
            }
            WorkMode::AskAnything => {
                draw_mode_badge(
                    g,
                    cx,
                    cy,
                    visual_size,
                    "问",
                    argb(255, 155, 91, 248),
                    argb(255, 104, 50, 214),
                    argb(95, 42, 14, 80),
                );
            }
            WorkMode::Dictation => {}
        }

        GdipDeleteGraphics(g);
    }
}

unsafe fn draw_radial_shadow(
    g: *mut GpGraphics,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    center_color: u32,
    focus_scale: f32,
) {
    let mut path: *mut GpPath = ptr::null_mut();
    GdipCreatePath(FillModeAlternate, &mut path);
    if path.is_null() {
        return;
    }
    GdipAddPathEllipse(path, x, y, w, h);

    let mut brush: *mut GpPathGradient = ptr::null_mut();
    GdipCreatePathGradientFromPath(path, &mut brush);
    if !brush.is_null() {
        GdipSetPathGradientCenterColor(brush, center_color);
        let mut surround = center_color & 0x00FF_FFFF;
        let mut count = 1i32;
        GdipSetPathGradientSurroundColorsWithCount(brush, &mut surround, &mut count);
        GdipSetPathGradientFocusScales(brush, focus_scale, focus_scale);
        GdipFillPath(g, brush as *mut GpBrush, path);
        GdipDeleteBrush(brush as *mut GpBrush);
    }
    GdipDeletePath(path);
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_mode_badge(
    g: *mut GpGraphics,
    cx: f32,
    cy: f32,
    icon_size: f32,
    label: &str,
    top_color: u32,
    bottom_color: u32,
    shadow_color: u32,
) {
    let diameter = (icon_size * 0.40).max(16.0);
    let radius = diameter / 2.0;
    let bx = cx + icon_size * 0.27;
    let by = cy + icon_size * 0.27;
    let rx = bx - radius;
    let ry = by - radius;

    draw_radial_shadow(
        g,
        rx - 1.0,
        ry + 0.8,
        diameter + 2.0,
        diameter + 2.0,
        shadow_color,
        0.55,
    );

    let rect = RectF {
        X: rx,
        Y: ry,
        Width: diameter,
        Height: diameter,
    };
    let mut grad: *mut GpLineGradient = ptr::null_mut();
    GdipCreateLineBrushFromRect(
        &rect,
        top_color,
        bottom_color,
        LinearGradientModeVertical,
        WrapModeTileFlipXY,
        &mut grad,
    );
    if !grad.is_null() {
        GdipFillEllipse(g, grad as *mut GpBrush, rx, ry, diameter, diameter);
        GdipDeleteBrush(grad as *mut GpBrush);
    }

    let rim_w = (diameter * 0.085).max(1.4);
    let mut pen: *mut GpPen = ptr::null_mut();
    GdipCreatePen1(argb(245, 255, 255, 255), rim_w, UnitPixel, &mut pen);
    if !pen.is_null() {
        GdipDrawEllipse(g, pen, rx, ry, diameter, diameter);
        GdipDeletePen(pen);
    }

    // Vector glyph outline centered strictly by actual ink bounds
    let family = create_ui_font_family();
    if !family.is_null() {
        let mut fmt: *mut GpStringFormat = ptr::null_mut();
        GdipCreateStringFormat(0, 0, &mut fmt);
        let mut glyph: *mut GpPath = ptr::null_mut();
        GdipCreatePath(FillModeAlternate, &mut glyph);
        if !glyph.is_null() {
            let label_w: Vec<u16> = label.encode_utf16().collect();
            let layout = RectF {
                X: 0.0,
                Y: 0.0,
                Width: 0.0,
                Height: 0.0,
            };
            GdipAddPathString(
                glyph,
                PCWSTR(label_w.as_ptr()),
                label_w.len() as i32,
                family,
                FontStyleBold.0,
                diameter * 0.56,
                &layout,
                fmt,
            );
            let mut bounds = RectF::default();
            GdipGetPathWorldBounds(glyph, &mut bounds, ptr::null(), ptr::null());
            if bounds.Width > 0.0 && bounds.Height > 0.0 {
                let tx = bx - (bounds.X + bounds.Width / 2.0);
                let ty = by - (bounds.Y + bounds.Height / 2.0);
                let mut mat: *mut Matrix = ptr::null_mut();
                GdipCreateMatrix(&mut mat);
                if !mat.is_null() {
                    GdipTranslateMatrix(mat, tx, ty, MatrixOrderAppend);
                    GdipTransformPath(glyph, mat);
                    GdipDeleteMatrix(mat);
                }
                let mut white: *mut GpSolidFill = ptr::null_mut();
                GdipCreateSolidFill(argb(255, 255, 255, 255), &mut white);
                if !white.is_null() {
                    GdipFillPath(g, white as *mut GpBrush, glyph);
                    GdipDeleteBrush(white as *mut GpBrush);
                }
            }
            GdipDeletePath(glyph);
        }
        if !fmt.is_null() {
            GdipDeleteStringFormat(fmt);
        }
        GdipDeleteFontFamily(family);
    }
}

/// Renders talpo-inspired 30×30 dark circular countdown ring inside a 36×36 logical canvas.
pub fn render_countdown_ring(
    surface: &mut LayeredSurface,
    logical_canvas: f32,
    scale: f32,
    progress: f64,
    mode: WorkMode,
) {
    surface.clear();
    let p = progress.clamp(0.0, 1.0) as f32;
    let (ar, ag, ab) = mode.ring_accent_rgb();

    unsafe {
        let mut g: *mut GpGraphics = ptr::null_mut();
        if GdipCreateFromHDC(surface.hdc, &mut g).0 != 0 || g.is_null() {
            return;
        }
        setup_high_quality(g, scale);

        let cx = logical_canvas / 2.0;
        let cy = logical_canvas / 2.0;
        let disc_d = 30.0f32;
        let disc_r = disc_d / 2.0;

        // Subtle drop shadow
        draw_radial_shadow(
            g,
            cx - disc_r - 1.5,
            cy - disc_r + 0.5,
            disc_d + 3.0,
            disc_d + 3.0,
            argb(95, 0, 0, 0),
            0.55,
        );

        // Dark circular disc (#181818 @ 96.5% alpha, matching talpo)
        let mut disc_br: *mut GpSolidFill = ptr::null_mut();
        GdipCreateSolidFill(argb(246, 24, 24, 24), &mut disc_br);
        if !disc_br.is_null() {
            GdipFillEllipse(
                g,
                disc_br as *mut GpBrush,
                cx - disc_r,
                cy - disc_r,
                disc_d,
                disc_d,
            );
            GdipDeleteBrush(disc_br as *mut GpBrush);
        }

        // Subtle outer rim
        let mut rim_pen: *mut GpPen = ptr::null_mut();
        GdipCreatePen1(argb(38, 255, 255, 255), 0.85, UnitPixel, &mut rim_pen);
        if !rim_pen.is_null() {
            GdipDrawEllipse(g, rim_pen, cx - disc_r + 0.5, cy - disc_r + 0.5, disc_d - 1.0, disc_d - 1.0);
            GdipDeletePen(rim_pen);
        }

        // Track ring (radius 10, width 2.2)
        let arc_r = 10.0f32;
        let arc_d = arc_r * 2.0;
        let mut track_pen: *mut GpPen = ptr::null_mut();
        GdipCreatePen1(argb(64, 255, 255, 255), 2.2, UnitPixel, &mut track_pen);
        if !track_pen.is_null() {
            GdipDrawEllipse(g, track_pen, cx - arc_r, cy - arc_r, arc_d, arc_d);
            GdipDeletePen(track_pen);
        }

        // Smooth clockwise progress arc from 12 o'clock (-90 deg)
        let sweep = (360.0 * p).max(1.0);
        let mut arc_pen: *mut GpPen = ptr::null_mut();
        GdipCreatePen1(argb(255, ar, ag, ab), 2.2, UnitPixel, &mut arc_pen);
        if !arc_pen.is_null() {
            GdipSetPenLineCap197819(arc_pen, LineCapRound, LineCapRound, windows::Win32::Graphics::GdiPlus::DashCapRound);
            GdipDrawArc(g, arc_pen, cx - arc_r, cy - arc_r, arc_d, arc_d, -90.0, sweep);
            GdipDeletePen(arc_pen);
        }

        GdipDeleteGraphics(g);
    }
}

/// Measures and renders a crisp rounded toast pill for notifications/warnings near the float button.
pub fn measure_toast_logical(text: &str) -> (f32, f32) {
    let mut result = (160.0f32, 34.0f32);
    unsafe {
        let screen_dc = GetDC(None);
        let mem_dc = CreateCompatibleDC(screen_dc);
        ReleaseDC(None, screen_dc);
        if mem_dc.is_invalid() {
            return result;
        }
        let mut g: *mut GpGraphics = ptr::null_mut();
        if GdipCreateFromHDC(mem_dc, &mut g).0 == 0 && !g.is_null() {
            let family = create_ui_font_family();
            if !family.is_null() {
                let mut font: *mut GpFont = ptr::null_mut();
                GdipCreateFont(family, 13.0, FontStyleRegular.0, UnitPixel, &mut font);
                let mut fmt: *mut GpStringFormat = ptr::null_mut();
                GdipCreateStringFormat(0, 0, &mut fmt);
                if !font.is_null() && !fmt.is_null() {
                    let wtext: Vec<u16> = text.encode_utf16().collect();
                    let layout = RectF {
                        X: 0.0,
                        Y: 0.0,
                        Width: 320.0,
                        Height: 160.0,
                    };
                    let mut bounds = RectF::default();
                    let mut chars = 0i32;
                    let mut lines = 0i32;
                    GdipMeasureString(
                        g,
                        PCWSTR(wtext.as_ptr()),
                        wtext.len() as i32,
                        font,
                        &layout,
                        fmt,
                        &mut bounds,
                        &mut chars,
                        &mut lines,
                    );
                    let w = (bounds.Width.ceil() + 26.0).clamp(80.0, 350.0);
                    let h = (bounds.Height.ceil() + 18.0).clamp(32.0, 140.0);
                    result = (w, h);
                }
                if !fmt.is_null() {
                    GdipDeleteStringFormat(fmt);
                }
                if !font.is_null() {
                    GdipDeleteFont(font);
                }
                GdipDeleteFontFamily(family);
            }
            GdipDeleteGraphics(g);
        }
        let _ = DeleteDC(mem_dc);
    }
    result
}

pub fn render_toast(
    surface: &mut LayeredSurface,
    logical_w: f32,
    logical_h: f32,
    scale: f32,
    text: &str,
    is_warning: bool,
) {
    surface.clear();
    unsafe {
        let mut g: *mut GpGraphics = ptr::null_mut();
        if GdipCreateFromHDC(surface.hdc, &mut g).0 != 0 || g.is_null() {
            return;
        }
        setup_high_quality(g, scale);

        let pad = 2.0f32;
        let rw = (logical_w - pad * 2.0).max(12.0);
        let rh = (logical_h - pad * 2.0).max(12.0);
        let radius = 10.0f32.min(rh / 2.0);

        let path = create_rounded_rect_path(pad, pad, rw, rh, radius);
        if !path.is_null() {
            let bg_color = if is_warning {
                argb(244, 42, 30, 28)
            } else {
                argb(244, 28, 30, 28)
            };
            let border_color = if is_warning {
                argb(120, 245, 130, 110)
            } else {
                argb(65, 255, 255, 255)
            };

            let mut fill: *mut GpSolidFill = ptr::null_mut();
            GdipCreateSolidFill(bg_color, &mut fill);
            if !fill.is_null() {
                GdipFillPath(g, fill as *mut GpBrush, path);
                GdipDeleteBrush(fill as *mut GpBrush);
            }

            let mut pen: *mut GpPen = ptr::null_mut();
            GdipCreatePen1(border_color, 1.0, UnitPixel, &mut pen);
            if !pen.is_null() {
                GdipDrawPath(g, pen, path);
                GdipDeletePen(pen);
            }
            GdipDeletePath(path);
        }

        let family = create_ui_font_family();
        if !family.is_null() {
            let mut font: *mut GpFont = ptr::null_mut();
            GdipCreateFont(family, 13.0, FontStyleRegular.0, UnitPixel, &mut font);
            let mut fmt: *mut GpStringFormat = ptr::null_mut();
            GdipCreateStringFormat(0, 0, &mut fmt);
            let mut txt_br: *mut GpSolidFill = ptr::null_mut();
            GdipCreateSolidFill(argb(250, 248, 248, 248), &mut txt_br);
            if !font.is_null() && !fmt.is_null() && !txt_br.is_null() {
                GdipSetStringFormatAlign(fmt, StringAlignmentNear);
                GdipSetStringFormatLineAlign(fmt, StringAlignmentCenter);
                let wtext: Vec<u16> = text.encode_utf16().collect();
                let layout = RectF {
                    X: pad + 11.0,
                    Y: pad + 2.0,
                    Width: (rw - 22.0).max(10.0),
                    Height: (rh - 4.0).max(10.0),
                };
                GdipDrawString(
                    g,
                    PCWSTR(wtext.as_ptr()),
                    wtext.len() as i32,
                    font,
                    &layout,
                    fmt,
                    txt_br as *mut GpBrush,
                );
            }
            if !txt_br.is_null() {
                GdipDeleteBrush(txt_br as *mut GpBrush);
            }
            if !fmt.is_null() {
                GdipDeleteStringFormat(fmt);
            }
            if !font.is_null() {
                GdipDeleteFont(font);
            }
            GdipDeleteFontFamily(family);
        }

        GdipDeleteGraphics(g);
    }
}

unsafe fn create_rounded_rect_path(x: f32, y: f32, w: f32, h: f32, r: f32) -> *mut GpPath {
    use windows::Win32::Graphics::GdiPlus::GdipAddPathArc;
    use windows::Win32::Graphics::GdiPlus::GdipClosePathFigure;

    let mut path: *mut GpPath = ptr::null_mut();
    GdipCreatePath(FillModeAlternate, &mut path);
    if path.is_null() {
        return ptr::null_mut();
    }
    let d = r * 2.0;
    GdipAddPathArc(path, x, y, d, d, 180.0, 90.0);
    GdipAddPathLine(path, x + r, y, x + w - r, y);
    GdipAddPathArc(path, x + w - d, y, d, d, 270.0, 90.0);
    GdipAddPathLine(path, x + w, y + r, x + w, y + h - r);
    GdipAddPathArc(path, x + w - d, y + h - d, d, d, 0.0, 90.0);
    GdipAddPathLine(path, x + w - r, y + h, x + r, y + h);
    GdipAddPathArc(path, x, y + h - d, d, d, 90.0, 90.0);
    GdipClosePathFigure(path);
    path
}

unsafe fn create_ui_font_family() -> *mut GpFontFamily {
    let name: Vec<u16> = "Microsoft YaHei UI\0".encode_utf16().collect();
    let mut fam: *mut GpFontFamily = ptr::null_mut();
    if GdipCreateFontFamilyFromName(PCWSTR(name.as_ptr()), ptr::null_mut(), &mut fam).0 == 0
        && !fam.is_null()
    {
        return fam;
    }
    GdipGetGenericFontFamilySansSerif(&mut fam);
    fam
}

// Keep unused GDI+ imports clean if needed.
#[allow(dead_code)]
fn _suppress_unused() {
    let _ = (GdipBitmapUnlockBits, GdipCloneBitmapAreaI);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_float_button_ring_and_toast_via_gdiplus() {
        let _gdip = GdiplusGuard::init().expect("GdiplusStartup must succeed");
        let icons = IconSet::load_embedded().expect("Embedded button.png must decode");
        assert!(!icons.bitmap_for(WorkMode::Dictation).is_null());
        assert!(!icons.bitmap_for(WorkMode::Translation).is_null());
        assert!(!icons.bitmap_for(WorkMode::AskAnything).is_null());

        // 1. Float button in all 3 modes
        let mut btn_surf = LayeredSurface::new(104, 104).expect("DIB surface must allocate");
        for mode in [WorkMode::Dictation, WorkMode::Translation, WorkMode::AskAnything] {
            render_float_button(&mut btn_surf, 104.0, 1.0, 42.0, mode, Some(&icons));
            assert_eq!(btn_surf.alpha_at(0, 0), 0, "Corner must remain click-through transparent");
            assert!(
                btn_surf.alpha_at(52, 52) > 200,
                "Center of {:?} button must be opaque",
                mode
            );
        }

        // 2. Countdown ring
        let mut ring_surf = LayeredSurface::new(36, 36).expect("Ring surface must allocate");
        render_countdown_ring(&mut ring_surf, 36.0, 1.0, 0.65, WorkMode::Dictation);
        assert_eq!(ring_surf.alpha_at(0, 0), 0, "Ring corner must remain transparent");
        assert!(ring_surf.alpha_at(18, 18) > 220, "Ring dark disc center must be opaque");

        // 3. Chinese toast
        let (tw, th) = measure_toast_logical("已切换为翻译（右 Alt + 右 Shift）");
        assert!(tw >= 100.0 && th >= 30.0);
        let mut toast_surf =
            LayeredSurface::new(tw.ceil() as i32, th.ceil() as i32).expect("Toast surface");
        render_toast(&mut toast_surf, tw, th, 1.0, "已切换为翻译（右 Alt + 右 Shift）", false);
        assert!(toast_surf.alpha_at((tw / 2.0) as i32, (th / 2.0) as i32) > 200);
    }
}
