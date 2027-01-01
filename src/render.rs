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
    CompositingModeSourceOver, CompositingQualityHighQuality, DashCapRound, FillModeAlternate,
    FontStyleBold, FontStyleRegular, GdipAddPathArc, GdipAddPathEllipse, GdipAddPathLine,
    GdipAddPathString, GdipClosePathFigure, GdipCreateBitmapFromScan0, GdipCreateFont,
    GdipCreateFontFamilyFromName, GdipCreateFromHDC, GdipCreateImageAttributes,
    GdipCreateLineBrushFromRect, GdipCreateMatrix, GdipCreatePath, GdipCreatePathGradientFromPath,
    GdipCreatePen1, GdipCreateSolidFill, GdipCreateStringFormat, GdipDeleteBrush, GdipDeleteFont,
    GdipDeleteFontFamily, GdipDeleteGraphics, GdipDeleteMatrix, GdipDeletePath, GdipDeletePen,
    GdipDeleteStringFormat, GdipDisposeImage, GdipDisposeImageAttributes, GdipDrawArc,
    GdipDrawEllipse, GdipDrawImageRectRect, GdipDrawPath, GdipDrawString, GdipFillEllipse,
    GdipFillPath, GdipGetGenericFontFamilySansSerif, GdipGetImageGraphicsContext,
    GdipGetPathWorldBounds, GdipGraphicsClear, GdipMeasureString, GdipScaleWorldTransform,
    GdipSetCompositingMode, GdipSetCompositingQuality, GdipSetImageAttributesWrapMode,
    GdipSetInterpolationMode, GdipSetPathGradientCenterColor, GdipSetPathGradientFocusScales,
    GdipSetPathGradientSurroundColorsWithCount, GdipSetPenLineCap197819, GdipSetPixelOffsetMode,
    GdipSetSmoothingMode, GdipSetStringFormatAlign, GdipSetStringFormatLineAlign,
    GdipSetTextRenderingHint, GdipTransformPath, GdipTranslateMatrix, GdiplusShutdown,
    GdiplusStartup, GdiplusStartupInput, GpBitmap, GpBrush, GpFont, GpFontFamily, GpGraphics,
    GpImageAttributes, GpLineGradient, GpPath, GpPathGradient, GpPen, GpSolidFill, GpStringFormat,
    InterpolationModeHighQualityBicubic, LineCapRound, LinearGradientModeVertical, Matrix,
    MatrixOrderAppend, MatrixOrderPrepend, PixelOffsetModeHighQuality, RectF,
    SmoothingModeAntiAlias, StringAlignmentCenter, StringAlignmentNear,
    TextRenderingHintAntiAliasGridFit, UnitPixel, WrapModeTileFlipXY,
};
use windows::Win32::UI::WindowsAndMessaging::{UpdateLayeredWindow, ULW_ALPHA};

use crate::config::WorkMode;

const BUTTON_PNG_BYTES: &[u8] = include_bytes!("../assets/button.png");

/// PixelFormat32bppPARGB = (11 | (32 << 8) | 0x00040000 | 0x00080000 | 0x00020000) = 0x000E200B
const PIXEL_FORMAT_32BPP_PARGB: i32 = 0x000E_200B;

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
            let hbmp = CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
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

    /// Renders directly into a true `PixelFormat32bppPARGB` GDI+ bitmap backed by `self.bits`,
    /// preserving full premultiplied alpha anti-aliasing and smooth shadows for `UpdateLayeredWindow`.
    pub fn with_graphics<F: FnOnce(*mut GpGraphics)>(&mut self, scale: f32, draw: F) {
        self.clear();
        unsafe {
            let mut target_bmp: *mut GpBitmap = ptr::null_mut();
            let status = GdipCreateBitmapFromScan0(
                self.width,
                self.height,
                self.width * 4,
                PIXEL_FORMAT_32BPP_PARGB,
                Some(self.bits as *const u8),
                &mut target_bmp,
            );
            if status.0 != 0 || target_bmp.is_null() {
                return;
            }
            let mut g: *mut GpGraphics = ptr::null_mut();
            if GdipGetImageGraphicsContext(target_bmp as *mut _, &mut g).0 == 0 && !g.is_null() {
                setup_high_quality(g, scale);
                draw(g);
                GdipDeleteGraphics(g);
            }
            GdipDisposeImage(target_bmp as *mut _);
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

struct MipLevel {
    size: u32,
    _pargb_buf: Vec<u8>,
    bmp: *mut GpBitmap,
}

impl MipLevel {
    fn from_pargb(size: u32, buf: Vec<u8>) -> Self {
        let mut level = Self {
            size,
            _pargb_buf: buf,
            bmp: ptr::null_mut(),
        };
        unsafe {
            let mut b: *mut GpBitmap = ptr::null_mut();
            GdipCreateBitmapFromScan0(
                size as i32,
                size as i32,
                (size as i32) * 4,
                PIXEL_FORMAT_32BPP_PARGB,
                Some(level._pargb_buf.as_ptr()),
                &mut b,
            );
            level.bmp = b;
        }
        level
    }
}

impl Drop for MipLevel {
    fn drop(&mut self) {
        if !self.bmp.is_null() {
            unsafe {
                GdipDisposeImage(self.bmp as *mut _);
            }
        }
    }
}

struct ModeMips {
    mip_128: MipLevel,
    mip_256: MipLevel,
}

impl ModeMips {
    fn from_rgba_256_128(rgba_256: &[u8], rgba_128: &[u8]) -> Self {
        Self {
            mip_128: MipLevel::from_pargb(128, rgba_to_pargb(rgba_128)),
            mip_256: MipLevel::from_pargb(256, rgba_to_pargb(rgba_256)),
        }
    }

    fn pick(&self, target_physical_px: f32) -> (*mut GpBitmap, f32) {
        if target_physical_px <= 128.0 {
            (self.mip_128.bmp, self.mip_128.size as f32)
        } else {
            (self.mip_256.bmp, self.mip_256.size as f32)
        }
    }
}

/// Premultiplied Lanczos3 mipmap icon sets for all 3 modes (crisp downscaling & low RAM).
pub struct IconSet {
    dictation: ModeMips,
    translation: ModeMips,
    ask: ModeMips,
}

impl IconSet {
    pub fn load_embedded() -> Option<Self> {
        let (w, h, rgba_src) = decode_png_rgba(BUTTON_PNG_BYTES)?;
        // High-precision premultiplied Lanczos3 downsampling: 1254 -> 256 -> 128
        let dict_256 = resample_lanczos3_rgba(&rgba_src, w, h, 256, 256);
        let dict_128 = resample_lanczos3_rgba(&dict_256, 256, 256, 128, 128);

        let trans_256 = tint_rgba_hsl(&dict_256, 122.0, 1.02, 0.96);
        let trans_128 = tint_rgba_hsl(&dict_128, 122.0, 1.02, 0.96);

        let ask_256 = tint_rgba_hsl(&dict_256, 186.0, 1.04, 0.95);
        let ask_128 = tint_rgba_hsl(&dict_128, 186.0, 1.04, 0.95);

        Some(Self {
            dictation: ModeMips::from_rgba_256_128(&dict_256, &dict_128),
            translation: ModeMips::from_rgba_256_128(&trans_256, &trans_128),
            ask: ModeMips::from_rgba_256_128(&ask_256, &ask_128),
        })
    }

    pub fn pick_bitmap(&self, mode: WorkMode, target_physical_px: f32) -> (*mut GpBitmap, f32) {
        match mode {
            WorkMode::Dictation => self.dictation.pick(target_physical_px),
            WorkMode::Translation => self.translation.pick(target_physical_px),
            WorkMode::AskAnything => self.ask.pick(target_physical_px),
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

#[inline]
fn sinc(x: f64) -> f64 {
    if x.abs() < 1e-8 {
        1.0
    } else {
        let px = std::f64::consts::PI * x;
        px.sin() / px
    }
}

#[inline]
fn lanczos3(x: f64) -> f64 {
    let ax = x.abs();
    if ax >= 3.0 {
        0.0
    } else {
        sinc(ax) * sinc(ax / 3.0)
    }
}

/// Separable premultiplied-alpha Lanczos3 resampler (straight RGBA -> straight RGBA).
fn resample_lanczos3_rgba(src_rgba: &[u8], sw: u32, sh: u32, dw: u32, dh: u32) -> Vec<u8> {
    let sw = sw as usize;
    let sh = sh as usize;
    let dw = dw as usize;
    let dh = dh as usize;

    let mut src_pm = vec![0.0f32; sw * sh * 4];
    for i in 0..(sw * sh) {
        let a = src_rgba[i * 4 + 3] as f32 / 255.0;
        src_pm[i * 4] = (src_rgba[i * 4] as f32 / 255.0) * a;
        src_pm[i * 4 + 1] = (src_rgba[i * 4 + 1] as f32 / 255.0) * a;
        src_pm[i * 4 + 2] = (src_rgba[i * 4 + 2] as f32 / 255.0) * a;
        src_pm[i * 4 + 3] = a;
    }

    // Horizontal pass: sw x sh -> dw x sh
    let mut tmp = vec![0.0f32; dw * sh * 4];
    let scale_x = (sw as f64) / (dw as f64);
    let support_x = 3.0 * scale_x.max(1.0);
    let inv_scale_x = 1.0 / scale_x.max(1.0);
    let mut weights = Vec::with_capacity(64);

    for dx in 0..dw {
        let center = (dx as f64 + 0.5) * scale_x - 0.5;
        let left = (center - support_x).floor().max(0.0) as usize;
        let right = ((center + support_x).ceil() as isize).min((sw - 1) as isize).max(0) as usize;
        weights.clear();
        let mut wsum = 0.0;
        for sx in left..=right {
            let w = lanczos3((sx as f64 - center) * inv_scale_x);
            weights.push(w as f32);
            wsum += w;
        }
        if wsum > 0.0 {
            let inv = (1.0 / wsum) as f32;
            for w in &mut weights {
                *w *= inv;
            }
        }
        for y in 0..sh {
            let mut r = 0.0f32;
            let mut g = 0.0f32;
            let mut b = 0.0f32;
            let mut a = 0.0f32;
            let row = y * sw * 4;
            for (i, &w) in weights.iter().enumerate() {
                let idx = row + (left + i) * 4;
                r += src_pm[idx] * w;
                g += src_pm[idx + 1] * w;
                b += src_pm[idx + 2] * w;
                a += src_pm[idx + 3] * w;
            }
            let out = (y * dw + dx) * 4;
            tmp[out] = r;
            tmp[out + 1] = g;
            tmp[out + 2] = b;
            tmp[out + 3] = a;
        }
    }

    // Vertical pass: dw x sh -> dw x dh
    let mut out_rgba = vec![0u8; dw * dh * 4];
    let scale_y = (sh as f64) / (dh as f64);
    let support_y = 3.0 * scale_y.max(1.0);
    let inv_scale_y = 1.0 / scale_y.max(1.0);

    for dy in 0..dh {
        let center = (dy as f64 + 0.5) * scale_y - 0.5;
        let top = (center - support_y).floor().max(0.0) as usize;
        let bot = ((center + support_y).ceil() as isize).min((sh - 1) as isize).max(0) as usize;
        weights.clear();
        let mut wsum = 0.0;
        for sy in top..=bot {
            let w = lanczos3((sy as f64 - center) * inv_scale_y);
            weights.push(w as f32);
            wsum += w;
        }
        if wsum > 0.0 {
            let inv = (1.0 / wsum) as f32;
            for w in &mut weights {
                *w *= inv;
            }
        }
        for x in 0..dw {
            let mut r = 0.0f32;
            let mut g = 0.0f32;
            let mut b = 0.0f32;
            let mut a = 0.0f32;
            for (i, &w) in weights.iter().enumerate() {
                let idx = ((top + i) * dw + x) * 4;
                r += tmp[idx] * w;
                g += tmp[idx + 1] * w;
                b += tmp[idx + 2] * w;
                a += tmp[idx + 3] * w;
            }
            let a = a.clamp(0.0, 1.0);
            let out = (dy * dw + x) * 4;
            if a <= 1e-4 {
                out_rgba[out..out + 4].fill(0);
            } else {
                out_rgba[out] = ((r / a).clamp(0.0, 1.0) * 255.0).round() as u8;
                out_rgba[out + 1] = ((g / a).clamp(0.0, 1.0) * 255.0).round() as u8;
                out_rgba[out + 2] = ((b / a).clamp(0.0, 1.0) * 255.0).round() as u8;
                out_rgba[out + 3] = (a * 255.0).round() as u8;
            }
        }
    }

    out_rgba
}

/// Converts straight RGBA to GDI+ premultiplied BGRA (`PixelFormat32bppPARGB`).
fn rgba_to_pargb(rgba: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; rgba.len()];
    for (dst, src) in out.chunks_exact_mut(4).zip(rgba.chunks_exact(4)) {
        let a = src[3] as u16;
        dst[0] = ((src[2] as u16 * a + 127) / 255) as u8; // B * A
        dst[1] = ((src[1] as u16 * a + 127) / 255) as u8; // G * A
        dst[2] = ((src[0] as u16 * a + 127) / 255) as u8; // R * A
        dst[3] = src[3]; // A
    }
    out
}

fn tint_rgba_hsl(src: &[u8], hue_shift_deg: f32, sat_scale: f32, lit_scale: f32) -> Vec<u8> {
    let mut out = src.to_vec();
    for px in out.chunks_exact_mut(4) {
        let a = px[3];
        if a == 0 {
            continue;
        }
        let r = px[0] as f32 / 255.0;
        let g = px[1] as f32 / 255.0;
        let b = px[2] as f32 / 255.0;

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
        px[0] = (nr * 255.0).round().clamp(0.0, 255.0) as u8;
        px[1] = (ng * 255.0).round().clamp(0.0, 255.0) as u8;
        px[2] = (nb * 255.0).round().clamp(0.0, 255.0) as u8;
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

/// Renders the desktop floating button (silky radial shadow + Lanczos3 mipmap icon + `译`/`问` badge).
pub fn render_float_button(
    surface: &mut LayeredSurface,
    logical_canvas: f32,
    scale: f32,
    visual_size: f32,
    mode: WorkMode,
    icons: Option<&IconSet>,
) {
    let target_phys_px = visual_size * scale;
    surface.with_graphics(scale, |g| unsafe {
        let cx = logical_canvas / 2.0;
        let cy = logical_canvas / 2.0;

        // 1. Soft radial shadow (true PARGB compositing!)
        let shadow_color = match mode {
            WorkMode::Translation => argb(68, 16, 42, 82),
            WorkMode::AskAnything => argb(68, 46, 18, 86),
            WorkMode::Dictation => argb(68, 25, 40, 18),
        };
        let radius = (visual_size / 2.0 - 4.0).max(12.0);
        draw_radial_shadow(
            g,
            cx - radius,
            cy - radius + 3.0,
            radius * 2.0,
            radius * 2.0,
            shadow_color,
            0.45,
        );

        // 2. Main icon from nearest Lanczos3 mipmap with WrapModeTileFlipXY (zero edge dark halo!)
        let picked = icons.map(|s| s.pick_bitmap(mode, target_phys_px));
        if let Some((bmp, src_sz)) = picked.filter(|(b, _)| !b.is_null()) {
            let x = cx - visual_size / 2.0;
            let y = cy - visual_size / 2.0;
            let mut attr: *mut GpImageAttributes = ptr::null_mut();
            GdipCreateImageAttributes(&mut attr);
            if !attr.is_null() {
                GdipSetImageAttributesWrapMode(attr, WrapModeTileFlipXY, 0, BOOL(0));
            }
            GdipDrawImageRectRect(
                g,
                bmp as *mut _,
                x,
                y,
                visual_size,
                visual_size,
                0.0,
                0.0,
                src_sz,
                src_sz,
                UnitPixel,
                attr,
                0,
                ptr::null_mut(),
            );
            if !attr.is_null() {
                GdipDisposeImageAttributes(attr);
            }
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
    });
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
    let p = progress.clamp(0.0, 1.0) as f32;
    let (ar, ag, ab) = mode.ring_accent_rgb();

    surface.with_graphics(scale, |g| unsafe {
        let cx = logical_canvas / 2.0;
        let cy = logical_canvas / 2.0;
        let disc_d = 30.0f32;
        let disc_r = disc_d / 2.0;

        draw_radial_shadow(
            g,
            cx - disc_r - 1.5,
            cy - disc_r + 0.5,
            disc_d + 3.0,
            disc_d + 3.0,
            argb(95, 0, 0, 0),
            0.55,
        );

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

        let mut rim_pen: *mut GpPen = ptr::null_mut();
        GdipCreatePen1(argb(38, 255, 255, 255), 0.85, UnitPixel, &mut rim_pen);
        if !rim_pen.is_null() {
            GdipDrawEllipse(
                g,
                rim_pen,
                cx - disc_r + 0.5,
                cy - disc_r + 0.5,
                disc_d - 1.0,
                disc_d - 1.0,
            );
            GdipDeletePen(rim_pen);
        }

        let arc_r = 10.0f32;
        let arc_d = arc_r * 2.0;
        let mut track_pen: *mut GpPen = ptr::null_mut();
        GdipCreatePen1(argb(64, 255, 255, 255), 2.2, UnitPixel, &mut track_pen);
        if !track_pen.is_null() {
            GdipDrawEllipse(g, track_pen, cx - arc_r, cy - arc_r, arc_d, arc_d);
            GdipDeletePen(track_pen);
        }

        let sweep = (360.0 * p).max(1.0);
        let mut arc_pen: *mut GpPen = ptr::null_mut();
        GdipCreatePen1(argb(255, ar, ag, ab), 2.2, UnitPixel, &mut arc_pen);
        if !arc_pen.is_null() {
            GdipSetPenLineCap197819(arc_pen, LineCapRound, LineCapRound, DashCapRound);
            GdipDrawArc(g, arc_pen, cx - arc_r, cy - arc_r, arc_d, arc_d, -90.0, sweep);
            GdipDeletePen(arc_pen);
        }
    });
}

/// Measures a rounded toast pill in logical pixels.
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
    surface.with_graphics(scale, |g| unsafe {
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
    });
}

unsafe fn create_rounded_rect_path(x: f32, y: f32, w: f32, h: f32, r: f32) -> *mut GpPath {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_float_button_ring_and_toast_via_gdiplus() {
        let _gdip = GdiplusGuard::init().expect("GdiplusStartup must succeed");
        let icons = IconSet::load_embedded().expect("Embedded button.png must decode");
        assert!(!icons.pick_bitmap(WorkMode::Dictation, 74.0).0.is_null());
        assert!(!icons.pick_bitmap(WorkMode::Translation, 147.0).0.is_null());
        assert!(!icons.pick_bitmap(WorkMode::AskAnything, 74.0).0.is_null());

        let mut btn_surf = LayeredSurface::new(104, 104).expect("DIB surface must allocate");
        for mode in [WorkMode::Dictation, WorkMode::Translation, WorkMode::AskAnything] {
            render_float_button(&mut btn_surf, 104.0, 1.0, 42.0, mode, Some(&icons));
            assert_eq!(
                btn_surf.alpha_at(0, 0),
                0,
                "Corner must remain click-through transparent"
            );
            assert!(
                btn_surf.alpha_at(52, 52) > 200,
                "Center of {:?} button must be opaque",
                mode
            );
        }

        let mut ring_surf = LayeredSurface::new(36, 36).expect("Ring surface must allocate");
        render_countdown_ring(&mut ring_surf, 36.0, 1.0, 0.65, WorkMode::Dictation);
        assert_eq!(ring_surf.alpha_at(0, 0), 0);
        assert!(ring_surf.alpha_at(18, 18) > 220);

        let (tw, th) = measure_toast_logical("已切换为翻译（右 Alt + 右 Shift）");
        assert!(tw >= 100.0 && th >= 30.0);
        let mut toast_surf =
            LayeredSurface::new(tw.ceil() as i32, th.ceil() as i32).expect("Toast surface");
        render_toast(&mut toast_surf, tw, th, 1.0, "已切换为翻译（右 Alt + 右 Shift）", false);
        assert!(toast_surf.alpha_at((tw / 2.0) as i32, (th / 2.0) as i32) > 200);
    }
}
