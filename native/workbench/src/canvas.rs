use crate::Rect;
use std::{collections::HashMap, f32::consts::PI, io, ptr, result::Result::Ok, sync::Arc};
use windows_sys::Win32::Graphics::GdiPlus::{Ok as GDI_PLUS_OK, *};

const PARGB32: i32 = 0x000E_200B;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum IconId {
    Mark,
    Tray,
    Switch,
    MaterialTool,
    EffectTool,
    TypeTool,
    PatternTool,
    SprayTool,
    Layout,
    Caps,
    Icons,
    Custom,
    Presets,
    Settings,
    Save,
    Eraser,
}

impl IconId {
    fn svg_source(self) -> &'static str {
        match self {
            Self::Mark => include_str!("art/mark.svg"),
            Self::Tray => include_str!("art/tray.svg"),
            Self::Switch => include_str!("art/switch.svg"),
            Self::MaterialTool => include_str!("art/material.svg"),
            Self::EffectTool => include_str!("art/hammer.svg"),
            Self::TypeTool => include_str!("art/type.svg"),
            Self::PatternTool => include_str!("art/pattern.svg"),
            Self::SprayTool => include_str!("art/spray.svg"),
            Self::Layout => include_str!("art/layout.svg"),
            Self::Caps => include_str!("art/caps.svg"),
            Self::Icons => include_str!("art/icons.svg"),
            Self::Custom => include_str!("art/custom.svg"),
            Self::Presets => include_str!("art/presets.svg"),
            Self::Settings => include_str!("art/settings.svg"),
            Self::Save => include_str!("art/save.svg"),
            Self::Eraser => include_str!("art/eraser.svg"),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Start,
    Center,
    End,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Bitmap {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u32>,
}

impl Bitmap {
    pub fn empty() -> Self {
        Self {
            width: 0,
            height: 0,
            data: Vec::new(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.width == 0 || self.height == 0 || self.data.is_empty()
    }

    pub fn from_rgba8(width: u32, height: u32, rgba: &[u8]) -> Self {
        let mut data = Vec::with_capacity((width * height) as usize);
        for px in rgba.chunks_exact(4) {
            let a = u32::from(px[3]);
            let r = (u32::from(px[0]) * a + 127) / 255;
            let g = (u32::from(px[1]) * a + 127) / 255;
            let b = (u32::from(px[2]) * a + 127) / 255;
            data.push((a << 24) | (r << 16) | (g << 8) | b);
        }
        Self {
            width,
            height,
            data,
        }
    }

    pub fn rotate90(&self) -> Self {
        if self.is_empty() {
            return Self::empty();
        }
        let (w, h) = (self.width, self.height);
        let (ow, oh) = (h, w);
        let mut out = vec![0u32; (ow * oh) as usize];
        for y in 0..h {
            for x in 0..w {
                let nx = h - 1 - y;
                let ny = x;
                out[(ny * ow + nx) as usize] = self.data[(y * w + x) as usize];
            }
        }
        Self {
            width: ow,
            height: oh,
            data: out,
        }
    }

    pub fn rotate_degrees(&self, degrees: u32) -> Self {
        if self.is_empty() || degrees % 360 == 0 {
            return self.clone();
        }
        if degrees == 90 {
            return self.rotate90();
        }
        let (w, h) = (self.width, self.height);
        let (sin, cos) = (degrees as f32).to_radians().sin_cos();
        let ow = ((w as f32 * cos.abs() + h as f32 * sin.abs()).ceil() as u32).max(1);
        let oh = ((w as f32 * sin.abs() + h as f32 * cos.abs()).ceil() as u32).max(1);
        let mut out = vec![0u32; (ow * oh) as usize];
        for y in 0..oh {
            let ly = y as f32 + 0.5 - oh as f32 * 0.5;
            for x in 0..ow {
                let lx = x as f32 + 0.5 - ow as f32 * 0.5;
                let sx = (lx * cos + ly * sin + w as f32 * 0.5).floor() as i32;
                let sy = (-lx * sin + ly * cos + h as f32 * 0.5).floor() as i32;
                if sx >= 0 && sy >= 0 && sx < w as i32 && sy < h as i32 {
                    out[(y * ow + x) as usize] = self.data[(sy as u32 * w + sx as u32) as usize];
                }
            }
        }
        Self {
            width: ow,
            height: oh,
            data: out,
        }
    }

    pub fn rotate_padded(&self, degrees: i32, logical_w: f32, logical_h: f32) -> (Self, f32, f32) {
        if self.is_empty() || degrees == 0 || logical_w <= 0.0 || logical_h <= 0.0 {
            return (self.clone(), 0.0, 0.0);
        }
        let (w, h) = (self.width, self.height);
        let (sin, cos) = (degrees as f32).to_radians().sin_cos();
        let sx_scale = w as f32 / logical_w;
        let sy_scale = h as f32 / logical_h;
        let ow = w
            + 2 * (((logical_w * cos.abs() + logical_h * sin.abs() - logical_w).max(0.0)
                * sx_scale
                * 0.5)
                .ceil() as u32);
        let oh = h
            + 2 * (((logical_w * sin.abs() + logical_h * cos.abs() - logical_h).max(0.0)
                * sy_scale
                * 0.5)
                .ceil() as u32);
        let mut out = vec![0u32; (ow * oh) as usize];
        for y in 0..oh {
            let ry = (y as f32 + 0.5 - oh as f32 * 0.5) / sy_scale;
            for x in 0..ow {
                let rx = (x as f32 + 0.5 - ow as f32 * 0.5) / sx_scale;
                let sx = ((cos * rx + sin * ry) * sx_scale + w as f32 * 0.5).floor() as i32;
                let sy = ((cos * ry - sin * rx) * sy_scale + h as f32 * 0.5).floor() as i32;
                if sx >= 0 && sy >= 0 && sx < w as i32 && sy < h as i32 {
                    out[(y * ow + x) as usize] = self.data[(sy as u32 * w + sx as u32) as usize];
                }
            }
        }
        let pad_x = (ow - w) as f32 / (2.0 * sx_scale);
        let pad_y = (oh - h) as f32 / (2.0 * sy_scale);
        (
            Self {
                width: ow,
                height: oh,
                data: out,
            },
            pad_x,
            pad_y,
        )
    }

    #[cfg(test)]
    pub fn crop(&self, x: u32, y: u32, w: u32, h: u32) -> Option<Self> {
        if w == 0 || h == 0 || x + w > self.width || y + h > self.height {
            return None;
        }
        let mut out = vec![0u32; (w * h) as usize];
        for row in 0..h {
            let src_off = ((y + row) * self.width + x) as usize;
            let dst_off = (row * w) as usize;
            out[dst_off..dst_off + w as usize]
                .copy_from_slice(&self.data[src_off..src_off + w as usize]);
        }
        Some(Self {
            width: w,
            height: h,
            data: out,
        })
    }

    #[cfg(test)]
    pub fn to_rgb8(&self) -> Vec<u8> {
        let mut rgb = Vec::with_capacity(self.data.len() * 3);
        for &px in &self.data {
            let r = ((px >> 16) & 0xFF) as u8;
            let g = ((px >> 8) & 0xFF) as u8;
            let b = (px & 0xFF) as u8;
            rgb.extend_from_slice(&[r, g, b]);
        }
        rgb
    }
}

pub fn parse_hex_color(hex: &str, alpha: u8) -> Option<u32> {
    let s = hex.trim().trim_start_matches('#');
    if !s.is_ascii() {
        return None;
    }
    let (r, g, b, a) = match s.len() {
        3 => (
            u8::from_str_radix(&s[0..1], 16).ok()? * 17,
            u8::from_str_radix(&s[1..2], 16).ok()? * 17,
            u8::from_str_radix(&s[2..3], 16).ok()? * 17,
            alpha,
        ),
        6 => (
            u8::from_str_radix(&s[0..2], 16).ok()?,
            u8::from_str_radix(&s[2..4], 16).ok()?,
            u8::from_str_radix(&s[4..6], 16).ok()?,
            alpha,
        ),
        8 => (
            u8::from_str_radix(&s[0..2], 16).ok()?,
            u8::from_str_radix(&s[2..4], 16).ok()?,
            u8::from_str_radix(&s[4..6], 16).ok()?,
            u8::from_str_radix(&s[6..8], 16).ok()?,
        ),
        _ => return None,
    };
    Some((u32::from(a) << 24) | (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b))
}

pub fn with_alpha(argb: u32, opacity: f32) -> u32 {
    let base_a = ((argb >> 24) & 0xFF) as f32;
    let a = (base_a * opacity.clamp(0.0, 1.0)).round() as u32;
    (argb & 0x00FF_FFFF) | (a << 24)
}

fn check(status: Status, op: &'static str) -> io::Result<()> {
    if status == GDI_PLUS_OK {
        Ok(())
    } else {
        Err(io::Error::other(format!("{op}: GDI+ {status}")))
    }
}

struct Resource<T>(*mut T, unsafe extern "system" fn(*mut T) -> Status);

impl<T> Resource<T> {
    fn new(
        create: impl FnOnce(*mut *mut T) -> Status,
        delete: unsafe extern "system" fn(*mut T) -> Status,
        op: &'static str,
    ) -> io::Result<Self> {
        let mut ptr = ptr::null_mut();
        check(create(&mut ptr), op)?;
        Ok(Self(ptr, delete))
    }
}

impl<T> Drop for Resource<T> {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { (self.1)(self.0) };
        }
    }
}

pub struct GdiRuntime {
    token: usize,
    font_family: *mut GpFontFamily,
    icons: HashMap<(IconId, u32, Option<u32>), Arc<Bitmap>>,
    grain: Option<Grain>,
}

// Paper fibre tile shared by every cut sheet. Fields drop in order: the brush,
// then the image, then the pixels the image borrows.
struct Grain {
    brush: Resource<GpBrush>,
    _image: Resource<GpImage>,
    _pixels: Vec<u32>,
}

impl Grain {
    fn new() -> io::Result<Self> {
        const SIDE: usize = 96;
        let mut pixels = vec![0u32; SIDE * SIDE];
        let mut rng = 0x9E37_79B9u32;
        let mut next = || {
            rng ^= rng << 13;
            rng ^= rng >> 17;
            rng ^= rng << 5;
            rng
        };
        // Fine speckle: light and dark flecks, premultiplied.
        for px in &mut pixels {
            let n = next();
            let a = n & 0x0F;
            *px = if n & 0x100 == 0 {
                let a = a * 3 / 4;
                (a << 24) | (a << 16) | (a << 8) | a
            } else {
                (a / 2) << 24
            };
        }
        // Short fibres in random directions, wrapped so the tile repeats.
        for _ in 0..40 {
            let (x0, y0) = ((next() % SIDE as u32) as f32, (next() % SIDE as u32) as f32);
            let ang = (next() % 628) as f32 / 100.0;
            let len = 4.0 + (next() % 9) as f32;
            let light = next() & 1 == 0;
            for s in 0..(len as usize) {
                let x = (x0 + ang.cos() * s as f32).rem_euclid(SIDE as f32) as usize;
                let y = (y0 + ang.sin() * s as f32).rem_euclid(SIDE as f32) as usize;
                pixels[y * SIDE + x] = if light { 0x1010_1010 } else { 0x0A00_0000 };
            }
        }
        unsafe {
            let image = Resource::new(
                |out| {
                    GdipCreateBitmapFromScan0(
                        SIDE as i32,
                        SIDE as i32,
                        (SIDE * 4) as i32,
                        PARGB32,
                        pixels.as_mut_ptr().cast(),
                        out.cast(),
                    )
                },
                GdipDisposeImage,
                "纸纹贴图",
            )?;
            let brush = Resource::new(
                |out| GdipCreateTexture(image.0, WrapModeTile, out.cast()),
                GdipDeleteBrush,
                "纸纹画刷",
            )?;
            Ok(Self {
                brush,
                _image: image,
                _pixels: pixels,
            })
        }
    }
}

impl GdiRuntime {
    pub fn new() -> io::Result<Self> {
        unsafe {
            let mut token = 0;
            let input = GdiplusStartupInput {
                GdiplusVersion: 1,
                SuppressExternalCodecs: 1,
                ..Default::default()
            };
            check(
                GdiplusStartup(&mut token, &input, ptr::null_mut()),
                "GdiplusStartup",
            )?;
            let mut family = ptr::null_mut();
            if GdipCreateFontFamilyFromName(
                windows_sys::w!("Microsoft YaHei UI"),
                ptr::null_mut(),
                &mut family,
            ) != GDI_PLUS_OK
            {
                check(
                    GdipCreateFontFamilyFromName(
                        windows_sys::w!("Segoe UI"),
                        ptr::null_mut(),
                        &mut family,
                    ),
                    "加载界面字体",
                )?;
            }
            Ok(Self {
                token,
                font_family: family,
                icons: HashMap::new(),
                grain: Grain::new().ok(),
            })
        }
    }

    pub fn icon(&mut self, id: IconId, px_size: u32, colorize: Option<u32>) -> Arc<Bitmap> {
        let px_size = px_size.clamp(8, 256);
        let key = (id, px_size, colorize);
        if let Some(bmp) = self.icons.get(&key) {
            return bmp.clone();
        }
        let mut bmp = render_svg_icon(id.svg_source(), px_size).unwrap_or_else(|_| Bitmap::empty());
        if let Some(tint) = colorize {
            let tr = (tint >> 16) & 0xFF;
            let tg = (tint >> 8) & 0xFF;
            let tb = tint & 0xFF;
            let ta = (tint >> 24) & 0xFF;
            for px in &mut bmp.data {
                let src_a = (*px >> 24) & 0xFF;
                if src_a == 0 {
                    *px = 0;
                    continue;
                }
                let sr = (((*px >> 16) & 0xFF) * 255 / src_a).min(255);
                let sg = (((*px >> 8) & 0xFF) * 255 / src_a).min(255);
                let sb = ((*px & 0xFF) * 255 / src_a).min(255);
                let luma = (sr * 77 + sg * 150 + sb * 29) >> 8;
                let ink = (250u32.saturating_sub(luma) * 255 / (250 - 52)).min(255);
                let a = (src_a * ink / 255) * ta / 255;
                let r = (tr * a + 127) / 255;
                let g = (tg * a + 127) / 255;
                let b = (tb * a + 127) / 255;
                *px = (a << 24) | (r << 16) | (g << 8) | b;
            }
        } else {
            paste_shadow(&mut bmp);
        }
        let shared = Arc::new(bmp);
        self.icons.insert(key, shared.clone());
        shared
    }
}

impl Drop for GdiRuntime {
    fn drop(&mut self) {
        // GDI+ objects must go before the shutdown below.
        self.grain = None;
        unsafe {
            if !self.font_family.is_null() {
                GdipDeleteFontFamily(self.font_family);
            }
            if self.token != 0 {
                GdiplusShutdown(self.token);
            }
        }
    }
}

pub struct PaintSurface<'a> {
    pub runtime: &'a mut GdiRuntime,
    pub colors: &'static crate::theme::Palette,
    graphics: Resource<GpGraphics>,
    _bitmap: Resource<GpImage>,
    pub scale: f32,
    clip_stack: Vec<Option<Rect>>,
}

impl<'a> PaintSurface<'a> {
    pub fn new(
        runtime: &'a mut GdiRuntime,
        buffer: &'a mut Bitmap,
        scale: f32,
        dark: bool,
    ) -> io::Result<Self> {
        let (w, h) = (buffer.width as i32, buffer.height as i32);
        unsafe {
            let bitmap = Resource::new(
                |out| {
                    GdipCreateBitmapFromScan0(
                        w,
                        h,
                        w * 4,
                        PARGB32,
                        buffer.data.as_mut_ptr().cast(),
                        out.cast(),
                    )
                },
                GdipDisposeImage,
                "绑定窗口双缓冲表面",
            )?;
            let g = Resource::new(
                |out| GdipGetImageGraphicsContext(bitmap.0, out),
                GdipDeleteGraphics,
                "创建窗口绘制上下文",
            )?;
            check(GdipSetPageUnit(g.0, UnitPixel), "设置像素单位")?;
            check(
                GdipSetSmoothingMode(g.0, SmoothingModeAntiAlias),
                "抗锯齿模式",
            )?;
            check(
                GdipSetPixelOffsetMode(g.0, PixelOffsetModeHalf),
                "半像素对齐",
            )?;
            check(
                GdipSetTextRenderingHint(g.0, TextRenderingHintClearTypeGridFit),
                "ClearType 文字渲染",
            )?;
            Ok(Self {
                runtime,
                colors: if dark { &crate::theme::DARK } else { &crate::theme::LIGHT },
                graphics: g,
                _bitmap: bitmap,
                scale,
                clip_stack: Vec::new(),
            })
        }
    }

    fn sr(&self, r: Rect) -> (f32, f32, f32, f32) {
        (
            r.x * self.scale,
            r.y * self.scale,
            r.w * self.scale,
            r.h * self.scale,
        )
    }

    pub fn clear(&mut self, argb: u32) {
        unsafe {
            GdipGraphicsClear(self.graphics.0, argb);
        }
    }

    pub fn push_clip(&mut self, rect: Rect) {
        let current = self.clip_stack.last().copied().flatten();
        let next = match current {
            Some(prev) => intersect_rect(prev, rect),
            None => Some(rect),
        };
        self.clip_stack.push(next);
        self.apply_clip(next);
    }

    pub fn pop_clip(&mut self) {
        self.clip_stack.pop();
        let current = self.clip_stack.last().copied().flatten();
        self.apply_clip(current);
    }

    fn apply_clip(&mut self, clip: Option<Rect>) {
        unsafe {
            match clip {
                Some(r) => {
                    let (x, y, w, h) = self.sr(r);
                    GdipSetClipRect(self.graphics.0, x, y, w.max(0.0), h.max(0.0), CombineModeReplace);
                }
                None => {
                    GdipResetClip(self.graphics.0);
                }
            }
        }
    }

    pub fn fill_rect(&mut self, rect: Rect, argb: u32) {
        if rect.w <= 0.0 || rect.h <= 0.0 || (argb >> 24) == 0 {
            return;
        }
        let (x, y, w, h) = self.sr(rect);
        unsafe {
            if let Ok(brush) = Resource::new(
                |out| GdipCreateSolidFill(argb, out.cast()),
                GdipDeleteBrush,
                "fill_rect",
            ) {
                GdipFillRectangle(self.graphics.0, brush.0, x, y, w, h);
            }
        }
    }

    pub fn fill_round_rect(&mut self, rect: Rect, radius: f32, argb: u32) {
        if rect.w <= 0.0 || rect.h <= 0.0 || (argb >> 24) == 0 {
            return;
        }
        if radius <= 0.2 {
            self.fill_rect(rect, argb);
            return;
        }
        let (x, y, w, h) = self.sr(rect);
        if let Ok(path) = rounded_path(x, y, w, h, radius * self.scale) {
            unsafe {
                if let Ok(brush) = Resource::new(
                    |out| GdipCreateSolidFill(argb, out.cast()),
                    GdipDeleteBrush,
                    "fill_round_rect",
                ) {
                    GdipFillPath(self.graphics.0, brush.0, path.0);
                }
            }
        }
    }

    pub fn fill_gradient_round_rect(
        &mut self,
        rect: Rect,
        radius: f32,
        angle_deg: f32,
        c0: u32,
        c1: u32,
    ) {
        if rect.w <= 0.0 || rect.h <= 0.0 {
            return;
        }
        let (x, y, w, h) = self.sr(rect);
        let rad = (angle_deg - 90.0).to_radians();
        let (sin, cos) = rad.sin_cos();
        let cx = x + w * 0.5;
        let cy = y + h * 0.5;
        let half = (w.hypot(h) * 0.5).max(1.0);
        let p1 = PointF {
            X: cx - cos * half,
            Y: cy - sin * half,
        };
        let p2 = PointF {
            X: cx + cos * half,
            Y: cy + sin * half,
        };
        unsafe {
            let Ok(brush) = Resource::new(
                |out| GdipCreateLineBrush(&p1, &p2, c0, c1, WrapModeTileFlipXY, out.cast()),
                GdipDeleteBrush,
                "gradient_brush",
            ) else {
                return;
            };
            if radius <= 0.2 {
                GdipFillRectangle(self.graphics.0, brush.0, x, y, w, h);
            } else if let Ok(path) = rounded_path(x, y, w, h, radius * self.scale) {
                GdipFillPath(self.graphics.0, brush.0, path.0);
            }
        }
    }

    pub fn draw_chevron(&mut self, x: f32, y: f32, up: bool, argb: u32) {
        let (sx, sy, s) = (x * self.scale, y * self.scale, self.scale);
        let pts = if up {
            [
                PointF { X: sx + 4.0 * s, Y: sy },
                PointF { X: sx + 8.0 * s, Y: sy + 5.0 * s },
                PointF { X: sx, Y: sy + 5.0 * s },
            ]
        } else {
            [
                PointF { X: sx, Y: sy },
                PointF { X: sx + 8.0 * s, Y: sy },
                PointF { X: sx + 4.0 * s, Y: sy + 5.0 * s },
            ]
        };
        unsafe {
            if let Ok(brush) = Resource::new(
                |out| GdipCreateSolidFill(argb, out.cast()),
                GdipDeleteBrush,
                "chevron",
            ) {
                GdipFillPolygon(
                    self.graphics.0,
                    brush.0,
                    pts.as_ptr(),
                    3,
                    FillModeAlternate,
                );
            }
        }
    }

    pub fn draw_text(
        &mut self,
        rect: Rect,
        text: &str,
        font_size: f32,
        bold: bool,
        argb: u32,
        h_align: Align,
        v_align: Align,
        wrap: bool,
    ) {
        if text.is_empty() || rect.w <= 1.0 || rect.h <= 1.0 || (argb >> 24) == 0 {
            return;
        }
        let (x, y, w, h) = self.sr(rect);
        let style = if bold { FontStyleBold } else { FontStyleRegular };
        let flags = if wrap { 0 } else { StringFormatFlagsNoWrap };
        unsafe {
            let Ok(font) = Resource::new(
                |out| {
                    GdipCreateFont(
                        self.runtime.font_family,
                        (font_size * self.scale).max(6.0),
                        style,
                        UnitPixel,
                        out,
                    )
                },
                GdipDeleteFont,
                "draw_text_font",
            ) else {
                return;
            };
            let Ok(fmt) = Resource::new(
                |out| GdipCreateStringFormat(flags, 0, out),
                GdipDeleteStringFormat,
                "draw_text_format",
            ) else {
                return;
            };
            GdipSetStringFormatAlign(
                fmt.0,
                match h_align {
                    Align::Start => StringAlignmentNear,
                    Align::Center => StringAlignmentCenter,
                    Align::End => StringAlignmentFar,
                },
            );
            GdipSetStringFormatLineAlign(
                fmt.0,
                match v_align {
                    Align::Start => StringAlignmentNear,
                    Align::Center => StringAlignmentCenter,
                    Align::End => StringAlignmentFar,
                },
            );
            if !wrap {
                GdipSetStringFormatTrimming(fmt.0, StringTrimmingEllipsisCharacter);
            }
            let Ok(brush) = Resource::new(
                |out| GdipCreateSolidFill(argb, out.cast()),
                GdipDeleteBrush,
                "draw_text_brush",
            ) else {
                return;
            };
            let utf16: Vec<u16> = text.encode_utf16().collect();
            let layout = RectF {
                X: x,
                Y: y,
                Width: w,
                Height: h,
            };
            GdipDrawString(
                self.graphics.0,
                utf16.as_ptr(),
                utf16.len() as i32,
                font.0,
                &layout,
                fmt.0,
                brush.0,
            );
        }
    }

    pub fn draw_bitmap(&mut self, rect: Rect, bmp: &Bitmap, opacity: f32) {
        if bmp.is_empty() || rect.w <= 0.0 || rect.h <= 0.0 || opacity <= 0.005 {
            return;
        }
        let (x, y, w, h) = self.sr(rect);
        let scaled;
        let pixels = if opacity >= 0.995 {
            &bmp.data
        } else {
            let factor = (opacity.clamp(0.0, 1.0) * 255.0).round() as u32;
            scaled = bmp
                .data
                .iter()
                .map(|&px| {
                    let a = (((px >> 24) & 0xFF) * factor + 127) / 255;
                    let r = (((px >> 16) & 0xFF) * factor + 127) / 255;
                    let g = (((px >> 8) & 0xFF) * factor + 127) / 255;
                    let b = ((px & 0xFF) * factor + 127) / 255;
                    (a << 24) | (r << 16) | (g << 8) | b
                })
                .collect::<Vec<u32>>();
            &scaled
        };
        unsafe {
            let Ok(img) = Resource::new(
                |out| {
                    GdipCreateBitmapFromScan0(
                        bmp.width as i32,
                        bmp.height as i32,
                        (bmp.width * 4) as i32,
                        PARGB32,
                        pixels.as_ptr().cast_mut().cast(),
                        out.cast(),
                    )
                },
                GdipDisposeImage,
                "draw_bitmap",
            ) else {
                return;
            };
            GdipSetInterpolationMode(self.graphics.0, InterpolationModeHighQualityBicubic);
            GdipDrawImageRect(self.graphics.0, img.0, x, y, w, h);
        }
    }

    pub fn paper_swatch(&mut self, rect: Rect, bmp: &Bitmap) {
        let radius = 6.0;
        let pts = cut_outline(rect, radius, cut_seed(rect), Self::rough_for(rect));
        let Ok(path) = self.cut_path(&pts, 0., 0.) else { return };
        self.cast_shadow(&pts, 1.8, 1.);
        unsafe {
            let mut state = 0;
            GdipSaveGraphics(self.graphics.0, &mut state);
            GdipSetClipPath(self.graphics.0, path.0, CombineModeIntersect);
            // Cover the high points of the cut without leaving a straight edge.
            self.draw_bitmap(Rect::new(rect.x - 1., rect.y - 1., rect.w + 2., rect.h + 2.), bmp, 1.);
            GdipRestoreGraphics(self.graphics.0, state);
        }
        self.grain_path(&path);
    }

    pub fn draw_bitmap_contain(&mut self, rect: Rect, bmp: &Bitmap, opacity: f32) {
        if bmp.is_empty() || rect.w <= 0.0 || rect.h <= 0.0 {
            return;
        }
        let fit = (rect.w / bmp.width as f32).min(rect.h / bmp.height as f32);
        let dw = bmp.width as f32 * fit;
        let dh = bmp.height as f32 * fit;
        let dst = Rect::new(
            rect.x + (rect.w - dw) * 0.5,
            rect.y + (rect.h - dh) * 0.5,
            dw,
            dh,
        );
        self.draw_bitmap(dst, bmp, opacity);
    }

    pub fn draw_icon(&mut self, rect: Rect, id: IconId, colorize: Option<u32>, opacity: f32) {
        let side = (rect.w.min(rect.h) * self.scale).ceil().max(8.0) as u32;
        let bmp = self.runtime.icon(id, side, colorize);
        self.draw_bitmap_contain(rect, &bmp, opacity);
    }

    // --- Cut-paper kit: every non-keycap object is a sheet, a hole cut through
    // a sheet, or a paper disc. No pen outlines: edges come from the cut and
    // the shadow each layer casts on the one below.

    fn cut_path(&self, pts: &[(f32, f32)], dx: f32, dy: f32) -> io::Result<Resource<GpPath>> {
        let s = self.scale;
        let pf: Vec<PointF> = pts
            .iter()
            .map(|&(x, y)| PointF {
                X: (x + dx) * s,
                Y: (y + dy) * s,
            })
            .collect();
        let path = Resource::new(
            |out| unsafe { GdipCreatePath(FillModeAlternate, out) },
            GdipDeletePath,
            "cut_path",
        )?;
        unsafe {
            check(
                GdipAddPathPolygon(path.0, pf.as_ptr(), pf.len() as i32),
                "cut_polygon",
            )?;
        }
        Ok(path)
    }

    fn fill_path(&mut self, path: &Resource<GpPath>, argb: u32) {
        if (argb >> 24) == 0 {
            return;
        }
        unsafe {
            if let Ok(brush) = Resource::new(
                |out| GdipCreateSolidFill(argb, out.cast()),
                GdipDeleteBrush,
                "fill_cut",
            ) {
                GdipFillPath(self.graphics.0, brush.0, path.0);
            }
        }
    }

    fn grain_path(&mut self, path: &Resource<GpPath>) {
        if let Some(grain) = &self.runtime.grain {
            unsafe {
                // This texture is already one texel per device pixel. Half-pixel
                // offsets send GDI+ through a resampler even for a 1:1 tile.
                GdipSetPixelOffsetMode(self.graphics.0, PixelOffsetModeNone);
                GdipSetInterpolationMode(self.graphics.0, InterpolationModeNearestNeighbor);
                GdipFillPath(self.graphics.0, grain.brush.0, path.0);
                GdipSetPixelOffsetMode(self.graphics.0, PixelOffsetModeHalf);
            }
        }
    }

    fn cast_shadow(&mut self, pts: &[(f32, f32)], lift: f32, opacity: f32) {
        if lift <= 0.05 || opacity <= 0.02 {
            return;
        }
        for (k, a) in [(1.45, 0.05), (0.9, 0.09), (0.45, 0.16)] {
            if let Ok(path) = self.cut_path(pts, lift * k * 0.32, lift * k) {
                self.fill_path(&path, with_alpha(self.colors.shadow, a * opacity));
            }
        }
    }

    fn rough_for(rect: Rect) -> f32 {
        (rect.w.min(rect.h) / 40.0).clamp(0.45, 1.3)
    }

    /// A sheet of paper resting `lift` logical pixels above the layer below.
    pub fn paper_sheet(&mut self, rect: Rect, radius: f32, argb: u32, lift: f32) {
        self.paper_sheet_cut(rect, radius, argb, lift, cut_seed(rect), Self::rough_for(rect));
    }

    pub fn paper_sheet_cut(
        &mut self,
        rect: Rect,
        radius: f32,
        argb: u32,
        lift: f32,
        seed: u32,
        rough: f32,
    ) {
        if rect.w <= 0.5 || rect.h <= 0.5 || (argb >> 24) == 0 {
            return;
        }
        let pts = cut_outline(rect, radius, seed, rough);
        let opacity = (argb >> 24) as f32 / 255.0;
        self.cast_shadow(&pts, lift, opacity);
        if let Ok(path) = self.cut_path(&pts, 0.0, 0.0) {
            self.fill_path(&path, argb);
            if opacity > 0.9 {
                self.grain_path(&path);
            }
        }
    }

    /// A window cut through the top sheet: the floor shows through and the
    /// cut edge throws a shadow onto it from the upper left.
    pub fn paper_hole(&mut self, rect: Rect, radius: f32, floor: u32, depth: f32) {
        if rect.w <= 0.5 || rect.h <= 0.5 {
            return;
        }
        let pts = cut_outline(rect, radius, cut_seed(rect), Self::rough_for(rect));
        let Ok(hole) = self.cut_path(&pts, 0.0, 0.0) else {
            return;
        };
        self.fill_path(&hole, floor);
        self.grain_path(&hole);
        let s = self.scale;
        let big = (
            (rect.x - 40.0) * s,
            (rect.y - 40.0) * s,
            (rect.w + 80.0) * s,
            (rect.h + 80.0) * s,
        );
        unsafe {
            let mut state = 0;
            GdipSaveGraphics(self.graphics.0, &mut state);
            GdipSetClipPath(self.graphics.0, hole.0, CombineModeIntersect);
            for (k, a) in [(1.0, 0.13), (0.55, 0.12), (0.22, 0.12)] {
                let pf: Vec<PointF> = pts
                    .iter()
                    .map(|&(x, y)| PointF {
                        X: (x + depth * k * 0.35) * s,
                        Y: (y + depth * k) * s,
                    })
                    .collect();
                if let Ok(ring) = Resource::new(
                    |out| GdipCreatePath(FillModeAlternate, out),
                    GdipDeletePath,
                    "hole_ring",
                ) {
                    GdipAddPathRectangle(ring.0, big.0, big.1, big.2, big.3);
                    GdipAddPathPolygon(ring.0, pf.as_ptr(), pf.len() as i32);
                    self.fill_path(&ring, with_alpha(self.colors.shadow, a));
                }
            }
            GdipRestoreGraphics(self.graphics.0, state);
        }
        // The cut face of the sheet: barely darker where it meets the floor,
        // and catching the light along the lower right, outside the hole.
        unsafe {
            if let Ok(pen) = Resource::new(
                |out| GdipCreatePen1(0x1C1B2128, 1.0 * s, UnitPixel, out),
                GdipDeletePen,
                "hole_edge",
            ) {
                GdipDrawPath(self.graphics.0, pen.0, hole.0);
            }
            if let (Ok(lit), Ok(pen)) = (
                self.cut_path(&pts, 0.35, 0.75),
                Resource::new(
                    |out| GdipCreatePen1(self.colors.inner_rim, 1.0 * s, UnitPixel, out),
                    GdipDeletePen,
                    "hole_lip",
                ),
            ) {
                let mut state = 0;
                GdipSaveGraphics(self.graphics.0, &mut state);
                GdipSetClipPath(self.graphics.0, hole.0, CombineModeExclude);
                GdipDrawPath(self.graphics.0, pen.0, lit.0);
                GdipRestoreGraphics(self.graphics.0, state);
            }
        }
    }

    /// Trace the same cut as `paper_sheet`/`paper_hole` on this rectangle,
    /// for selection and focus rims.
    pub fn paper_outline(&mut self, rect: Rect, radius: f32, width: f32, argb: u32) {
        if rect.w <= 0.5 || rect.h <= 0.5 || (argb >> 24) == 0 {
            return;
        }
        let pts = cut_outline(rect, radius, cut_seed(rect), Self::rough_for(rect));
        let Ok(path) = self.cut_path(&pts, 0.0, 0.0) else {
            return;
        };
        if let Ok(pen) = Resource::new(
            |out| unsafe { GdipCreatePen1(argb, width * self.scale, UnitPixel, out) },
            GdipDeletePen,
            "cut_outline",
        ) {
            unsafe {
                GdipSetPenLineJoin(pen.0, LineJoinRound);
                GdipDrawPath(self.graphics.0, pen.0, path.0);
            }
        }
    }

    pub fn paper_disc(&mut self, cx: f32, cy: f32, r: f32, argb: u32, lift: f32) {
        if r <= 0.3 || (argb >> 24) == 0 {
            return;
        }
        let seed = cut_seed(Rect::new(cx, cy, r, r));
        let pts = disc_outline(cx, cy, r, seed, (r / 14.0).clamp(0.2, 0.6));
        let opacity = (argb >> 24) as f32 / 255.0;
        self.cast_shadow(&pts, lift, opacity);
        if let Ok(path) = self.cut_path(&pts, 0.0, 0.0) {
            self.fill_path(&path, argb);
            if r > 5.0 && opacity > 0.9 {
                self.grain_path(&path);
            }
        }
    }

    pub fn fill_polygon(&mut self, pts: &[(f32, f32)], argb: u32) {
        if pts.len() < 3 {
            return;
        }
        if let Ok(path) = self.cut_path(pts, 0.0, 0.0) {
            self.fill_path(&path, argb);
        }
    }

    /// Flat colour plus fibre grain, for the desk the sheets lie on.
    pub fn paper_backdrop(&mut self, rect: Rect, argb: u32) {
        self.fill_rect(rect, argb);
        if let Some(grain) = &self.runtime.grain {
            let (x, y, w, h) = self.sr(rect);
            unsafe {
                GdipSetPixelOffsetMode(self.graphics.0, PixelOffsetModeNone);
                GdipSetInterpolationMode(self.graphics.0, InterpolationModeNearestNeighbor);
                GdipFillRectangle(self.graphics.0, grain.brush.0, x, y, w, h);
                GdipSetPixelOffsetMode(self.graphics.0, PixelOffsetModeHalf);
            }
        }
    }

    // Shared four-tone housing: a grey backing card with the light top sheet
    // pasted slightly off-register, so both cut edges show.
    pub fn draw_housing(&mut self, rect: Rect) {
        let back = Rect::new(rect.x + 2.0, rect.y + 2.5, rect.w, rect.h);
        self.paper_sheet(back, 11.0, self.colors.backing, 1.6);
        self.paper_sheet(rect, 11.0, self.colors.sheet, 2.2);
    }

    // A paper brad fastener holding the layers together.
    pub fn draw_bolt(&mut self, x: f32, y: f32) {
        self.paper_disc(x + 4.0, y + 4.0, 4.3, 0xFFC9CFD4, 1.3);
        self.paper_disc(x + 3.6, y + 3.6, 2.9, 0xFFEEF0EF, 0.0);
        self.fill_polygon(
            &[(x + 2.2, y + 3.4), (x + 5.8, y + 3.9), (x + 5.7, y + 4.7), (x + 2.1, y + 4.3)],
            0xFF6B747C,
        );
    }

    /// Buttons are paper tabs: they lift on hover, press flat onto the board,
    /// and the active tab swaps its paper and ink.
    pub fn draw_button_shell(
        &mut self,
        rect: Rect,
        active: bool,
        hovered: bool,
        pressed: bool,
        available: bool,
    ) {
        if !available {
            self.paper_sheet(rect, 6.0, with_alpha(self.colors.disabled, 0.75), 0.0);
            self.paper_outline(rect, 6.0, 1.0, self.colors.edge);
            return;
        }
        let lift = if pressed {
            0.35
        } else if hovered {
            2.7
        } else {
            1.5
        };
        let color = if active {
            self.colors.ink
        } else if pressed {
            self.colors.pressed
        } else if hovered {
            self.colors.hover
        } else {
            self.colors.button
        };
        let seed = cut_seed(rect);
        let r = if pressed {
            Rect::new(rect.x, rect.y + 1.0, rect.w, rect.h - 1.0)
        } else {
            rect
        };
        self.paper_sheet_cut(r, 6.0, color, lift, seed, Self::rough_for(rect) * 0.8);
    }

    pub fn draw_recess(&mut self, rect: Rect, focused: bool) {
        self.paper_hole(rect, 5.0, self.colors.recess, 2.4);
        if focused {
            self.paper_outline(rect, 5.0, 1.6, self.colors.ink);
        }
    }
}

fn intersect_rect(a: Rect, b: Rect) -> Option<Rect> {
    let x = a.x.max(b.x);
    let y = a.y.max(b.y);
    let w = (a.x + a.w).min(b.x + b.w) - x;
    let h = (a.y + a.h).min(b.y + b.h) - y;
    (w > 0.0 && h > 0.0).then(|| Rect::new(x, y, w, h))
}

fn rounded_path(x: f32, y: f32, w: f32, h: f32, radius: f32) -> io::Result<Resource<GpPath>> {
    let path = Resource::new(
        |out| unsafe { GdipCreatePath(FillModeAlternate, out) },
        GdipDeletePath,
        "rounded_path",
    )?;
    let d = (radius * 2.0).min(w).min(h).max(0.5);
    unsafe {
        check(GdipAddPathArc(path.0, x, y, d, d, 180.0, 90.0), "arc_tl")?;
        check(
            GdipAddPathArc(path.0, x + w - d, y, d, d, 270.0, 90.0),
            "arc_tr",
        )?;
        check(
            GdipAddPathArc(path.0, x + w - d, y + h - d, d, d, 0.0, 90.0),
            "arc_br",
        )?;
        check(
            GdipAddPathArc(path.0, x, y + h - d, d, d, 90.0, 90.0),
            "arc_bl",
        )?;
        check(GdipClosePathFigure(path.0), "close_round")?;
    }
    Ok(path)
}

/// A full-colour cut-paper illustration sits on the sheet below it: lay a soft
/// shadow of its silhouette down and to the right, under the existing pixels.
fn paste_shadow(bmp: &mut Bitmap) {
    let (w, h) = (bmp.width as usize, bmp.height as usize);
    if w < 8 || h < 8 {
        return;
    }
    let off = (w as f32 / 40.0).max(0.8);
    let (ox, oy) = ((off * 0.45).round() as isize, off.round().max(1.0) as isize);
    let mut mask: Vec<u32> = bmp.data.iter().map(|px| px >> 24).collect();
    // Two box passes per axis give a soft penumbra.
    let radius = ((w as f32 / 64.0).round() as usize).max(1);
    let mut tmp = vec![0u32; w * h];
    for _ in 0..2 {
        for y in 0..h {
            for x in 0..w {
                let (lo, hi) = (x.saturating_sub(radius), (x + radius).min(w - 1));
                let sum: u32 = mask[y * w + lo..=y * w + hi].iter().sum();
                tmp[y * w + x] = sum / (hi - lo + 1) as u32;
            }
        }
        for y in 0..h {
            for x in 0..w {
                let (lo, hi) = (y.saturating_sub(radius), (y + radius).min(h - 1));
                let sum: u32 = (lo..=hi).map(|yy| tmp[yy * w + x]).sum();
                mask[y * w + x] = sum / (hi - lo + 1) as u32;
            }
        }
    }
    for y in 0..h {
        for x in 0..w {
            let (sx, sy) = (x as isize - ox, y as isize - oy);
            if sx < 0 || sy < 0 || sx >= w as isize || sy >= h as isize {
                continue;
            }
            let shadow_a = mask[sy as usize * w + sx as usize] * 72 / 255;
            if shadow_a == 0 {
                continue;
            }
            let px = &mut bmp.data[y * w + x];
            let src_a = *px >> 24;
            // Premultiplied "source over shadow"; the shadow is near-black.
            let under = shadow_a * (255 - src_a) / 255;
            let a = src_a + under;
            let tone = under * 0x1A / 255;
            let r = ((*px >> 16) & 0xFF) + tone;
            let g = ((*px >> 8) & 0xFF) + tone;
            let b = (*px & 0xFF) + tone;
            *px = (a.min(255) << 24) | (r.min(255) << 16) | (g.min(255) << 8) | b.min(255);
        }
    }
}

/// Small deterministic hash for scissor wobble: the same rectangle always gets
/// the same cut, so nothing shimmers between frames.
fn cut_hash(mut v: u32) -> f32 {
    v ^= v >> 16;
    v = v.wrapping_mul(0x7FEB_352D);
    v ^= v >> 15;
    v = v.wrapping_mul(0x846C_A68B);
    v ^= v >> 16;
    (v & 0xFFFF) as f32 / 65535.0
}

pub fn cut_seed(r: Rect) -> u32 {
    let q = |v: f32| (v * 2.0).round() as i32 as u32;
    q(r.x).wrapping_mul(0x9E37_79B1)
        ^ q(r.y).wrapping_mul(0x85EB_CA77)
        ^ q(r.w).wrapping_mul(0xC2B2_AE3D)
        ^ q(r.h).wrapping_mul(0x27D4_EB2F)
}

/// Outline of a hand-cut sheet in logical units. Each corner gets its own
/// radius and offset, each side leans a little and wanders between them, so
/// the sheet reads as scissor-cut paper rather than a ruled rectangle.
fn cut_outline(r: Rect, radius: f32, seed: u32, rough: f32) -> Vec<(f32, f32)> {
    let h = |i: u32| cut_hash(seed.wrapping_add(i.wrapping_mul(0x632B_E5AB)));
    let max_r = (r.w.min(r.h) * 0.5).max(0.0);
    let radii: [f32; 4] = std::array::from_fn(|i| (radius * (0.55 + 0.9 * h(i as u32))).min(max_r));
    // Outward offset at each corner; sides ramp between neighbours.
    let lean: [f32; 4] = std::array::from_fn(|i| (h(10 + i as u32) - 0.5) * 1.6 * rough);
    // Corners clockwise from top-left: centre of the arc and the arc's start angle.
    let corners = [
        (r.x + radii[0], r.y + radii[0], PI, radii[0]),
        (r.x + r.w - radii[1], r.y + radii[1], PI * 1.5, radii[1]),
        (r.x + r.w - radii[2], r.y + r.h - radii[2], 0.0, radii[2]),
        (r.x + radii[3], r.y + r.h - radii[3], PI * 0.5, radii[3]),
    ];
    let step = 7.0f32;
    let mut pts = Vec::with_capacity(64);
    for i in 0..4 {
        let (cx, cy, a0, cr) = corners[i];
        let l = lean[i];
        let arc_steps = if cr > 1.5 { 4 } else { 1 };
        for s in 0..=arc_steps {
            let a = a0 + PI * 0.5 * s as f32 / arc_steps as f32;
            let (sa, ca) = a.sin_cos();
            pts.push((cx + ca * (cr + l), cy + sa * (cr + l)));
        }
        // Straight side to the next corner.
        let (nx, ny, na0, nr) = corners[(i + 1) % 4];
        let end_a = a0 + PI * 0.5;
        let (sa, ca) = end_a.sin_cos();
        let (x0, y0) = (cx + ca * cr, cy + sa * cr);
        let (sb, cb) = na0.sin_cos();
        let (x1, y1) = (nx + cb * nr, ny + sb * nr);
        let len = (x1 - x0).hypot(y1 - y0);
        let n = ((len / step) as usize).max(1);
        let (nxv, nyv) = (ca, sa); // outward normal of this side
        let l1 = lean[(i + 1) % 4];
        let phase = h(20 + i as u32) * 6.28;
        let freq = 1.0 + (h(30 + i as u32) * 2.0).floor();
        for s in 1..n {
            let t = s as f32 / n as f32;
            let wander = (t * PI * freq + phase).sin() * (t * PI).sin() * 0.7 * rough;
            let nick = (h(1000 + i as u32 * 97 + s as u32) - 0.5) * 0.18 * rough;
            let d = l + (l1 - l) * t + wander + nick;
            pts.push((x0 + (x1 - x0) * t + nxv * d, y0 + (y1 - y0) * t + nyv * d));
        }
    }
    pts
}

fn disc_outline(cx: f32, cy: f32, r: f32, seed: u32, rough: f32) -> Vec<(f32, f32)> {
    let n = ((r * 1.6) as usize).clamp(14, 48);
    let phase = cut_hash(seed) * 6.28;
    (0..n)
        .map(|i| {
            let a = i as f32 / n as f32 * PI * 2.0;
            let wob = (a * 3.0 + phase).sin() * 0.45 * rough
                + (cut_hash(seed.wrapping_add(i as u32 * 31)) - 0.5) * 0.35 * rough;
            let rr = r + wob;
            (cx + a.cos() * rr, cy + a.sin() * rr)
        })
        .collect()
}

// --- Minimal zero-dependency SVG rasterizer for bundled hand-drawn icons ---

#[derive(Clone, Copy)]
struct SvgStyle {
    fill: Option<u32>,
    stroke: Option<u32>,
    stroke_width: f32,
    round_cap: bool,
    round_join: bool,
    rotate: Option<(f32, f32, f32)>,
}

impl Default for SvgStyle {
    fn default() -> Self {
        Self {
            fill: Some(0xFF000000),
            stroke: None,
            stroke_width: 1.0,
            round_cap: false,
            round_join: false,
            rotate: None,
        }
    }
}

fn attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let bytes = tag.as_bytes();
    let pat = format!("{name}=\"");
    let mut pos = 0;
    while let Some(idx) = tag[pos..].find(&pat) {
        let abs = pos + idx;
        if abs == 0 || matches!(bytes[abs - 1], b' ' | b'\t' | b'\r' | b'\n') {
            let start = abs + pat.len();
            let end = tag[start..].find('"')? + start;
            return Some(&tag[start..end]);
        }
        pos = abs + 1;
    }
    None
}

fn apply_svg_style(tag: &str, mut base: SvgStyle) -> SvgStyle {
    if let Some(fill) = attr(tag, "fill") {
        base.fill = if fill == "none" {
            None
        } else {
            parse_hex_color(fill, 255)
        };
    }
    if let Some(stroke) = attr(tag, "stroke") {
        base.stroke = if stroke == "none" {
            None
        } else {
            parse_hex_color(stroke, 255)
        };
    }
    if let Some(sw) = attr(tag, "stroke-width").and_then(|v| v.parse::<f32>().ok()) {
        base.stroke_width = sw;
    }
    if attr(tag, "stroke-linecap") == Some("round") {
        base.round_cap = true;
    }
    if attr(tag, "stroke-linejoin") == Some("round") {
        base.round_join = true;
    }
    if let Some(tr) = attr(tag, "transform")
        && let Some(inner) = tr.strip_prefix("rotate(").and_then(|s| s.strip_suffix(')'))
    {
        let nums: Vec<f32> = inner
            .split(|c: char| c.is_whitespace() || c == ',')
            .filter_map(|t| t.parse::<f32>().ok())
            .collect();
        if nums.len() == 3 {
            base.rotate = Some((nums[0], nums[1], nums[2]));
        }
    }
    base
}

fn render_svg_icon(svg: &str, px_size: u32) -> io::Result<Bitmap> {
    let mut data = vec![0u32; (px_size * px_size) as usize];
    let mut view_size = 24.0f32;
    if let Some(vb_pos) = svg.find("viewBox=\"") {
        let rest = &svg[vb_pos + 9..];
        if let Some(end) = rest.find('"') {
            let parts: Vec<f32> = rest[..end]
                .split_whitespace()
                .filter_map(|s| s.parse().ok())
                .collect();
            if parts.len() == 4 {
                view_size = parts[2].max(parts[3]).max(1.0);
            }
        }
    }
    let scale = px_size as f32 / view_size;
    unsafe {
        let bitmap = Resource::new(
            |out| {
                GdipCreateBitmapFromScan0(
                    px_size as i32,
                    px_size as i32,
                    (px_size * 4) as i32,
                    PARGB32,
                    data.as_mut_ptr().cast(),
                    out.cast(),
                )
            },
            GdipDisposeImage,
            "svg_bmp",
        )?;
        let g = Resource::new(
            |out| GdipGetImageGraphicsContext(bitmap.0, out),
            GdipDeleteGraphics,
            "svg_g",
        )?;
        GdipSetPageUnit(g.0, UnitPixel);
        GdipSetSmoothingMode(g.0, SmoothingModeAntiAlias);
        GdipSetPixelOffsetMode(g.0, PixelOffsetModeHalf);

        let mut stack = vec![SvgStyle::default()];
        let mut cursor = 0;
        while let Some(open) = svg[cursor..].find('<') {
            let start = cursor + open;
            let Some(close) = svg[start..].find('>') else {
                break;
            };
            let tag = svg[start + 1..start + close].trim();
            cursor = start + close + 1;
            if tag.starts_with('?') || tag.starts_with('!') || tag.starts_with("svg") || tag.starts_with("/svg") {
                continue;
            }
            if tag.starts_with("/g") {
                if stack.len() > 1 {
                    stack.pop();
                }
                continue;
            }
            let parent = *stack.last().unwrap();
            if tag.starts_with('g') && !tag.ends_with('/') {
                stack.push(apply_svg_style(tag, parent));
                continue;
            }
            let style = apply_svg_style(tag, parent);
            GdipResetWorldTransform(g.0);
            if let Some((deg, cx, cy)) = style.rotate {
                GdipTranslateWorldTransform(g.0, -cx, -cy, MatrixOrderAppend);
                GdipRotateWorldTransform(g.0, deg, MatrixOrderAppend);
                GdipTranslateWorldTransform(g.0, cx, cy, MatrixOrderAppend);
            }
            GdipScaleWorldTransform(g.0, scale, scale, MatrixOrderAppend);

            let path = if tag.starts_with("rect") {
                let x = attr(tag, "x").and_then(|v| v.parse().ok()).unwrap_or(0.0);
                let y = attr(tag, "y").and_then(|v| v.parse().ok()).unwrap_or(0.0);
                let w = attr(tag, "width").and_then(|v| v.parse().ok()).unwrap_or(0.0);
                let h = attr(tag, "height").and_then(|v| v.parse().ok()).unwrap_or(0.0);
                let rx = attr(tag, "rx").and_then(|v| v.parse().ok()).unwrap_or(0.0);
                if rx > 0.0 {
                    rounded_path(x, y, w, h, rx).ok()
                } else {
                    let p = Resource::new(
                        |out| GdipCreatePath(FillModeAlternate, out),
                        GdipDeletePath,
                        "rect_path",
                    )
                    .ok();
                    if let Some(ref p) = p {
                        GdipAddPathRectangle(p.0, x, y, w, h);
                    }
                    p
                }
            } else if tag.starts_with("circle") {
                let cx: f32 = attr(tag, "cx").and_then(|v| v.parse().ok()).unwrap_or(0.0);
                let cy: f32 = attr(tag, "cy").and_then(|v| v.parse().ok()).unwrap_or(0.0);
                let r: f32 = attr(tag, "r").and_then(|v| v.parse().ok()).unwrap_or(0.0);
                let p = Resource::new(
                    |out| GdipCreatePath(FillModeAlternate, out),
                    GdipDeletePath,
                    "circle_path",
                )
                .ok();
                if let Some(ref p) = p {
                    GdipAddPathEllipse(p.0, cx - r, cy - r, r * 2.0, r * 2.0);
                }
                p
            } else if tag.starts_with("path") {
                attr(tag, "d").and_then(|d| build_svg_path(d).ok())
            } else {
                None
            };

            if let Some(path) = path {
                if let Some(fill) = style.fill
                    && let Ok(brush) = Resource::new(
                        |out| GdipCreateSolidFill(fill, out.cast()),
                        GdipDeleteBrush,
                        "svg_fill",
                    )
                {
                    GdipFillPath(g.0, brush.0, path.0);
                }
                if let Some(stroke) = style.stroke
                    && let Ok(pen) = Resource::new(
                        |out| GdipCreatePen1(stroke, style.stroke_width, UnitPixel, out),
                        GdipDeletePen,
                        "svg_pen",
                    )
                {
                    if style.round_cap {
                        GdipSetPenStartCap(pen.0, LineCapRound);
                        GdipSetPenEndCap(pen.0, LineCapRound);
                    }
                    if style.round_join {
                        GdipSetPenLineJoin(pen.0, LineJoinRound);
                    }
                    GdipDrawPath(g.0, pen.0, path.0);
                }
            }
        }
    }
    Ok(Bitmap {
        width: px_size,
        height: px_size,
        data,
    })
}

fn tokenize_path(d: &str) -> Vec<Token> {
    let mut tokens = Vec::new();
    let bytes = d.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i] as char;
        if c.is_ascii_whitespace() || c == ',' {
            i += 1;
            continue;
        }
        if c.is_ascii_alphabetic() {
            tokens.push(Token::Cmd(c));
            i += 1;
            continue;
        }
        let start = i;
        if c == '-' || c == '+' {
            i += 1;
        }
        let mut seen_dot = false;
        while i < bytes.len() {
            let b = bytes[i] as char;
            if b.is_ascii_digit() {
                i += 1;
            } else if b == '.' && !seen_dot {
                seen_dot = true;
                i += 1;
            } else {
                break;
            }
        }
        if let Ok(num) = d[start..i].parse::<f32>() {
            tokens.push(Token::Num(num));
        } else {
            i += 1;
        }
    }
    tokens
}

#[derive(Clone, Copy)]
enum Token {
    Cmd(char),
    Num(f32),
}

fn build_svg_path(d: &str) -> io::Result<Resource<GpPath>> {
    let path = Resource::new(
        |out| unsafe { GdipCreatePath(FillModeAlternate, out) },
        GdipDeletePath,
        "svg_path",
    )?;
    let tokens = tokenize_path(d);
    let mut idx = 0;
    let mut cmd = 'M';
    let (mut cx, mut cy) = (0.0f32, 0.0f32);
    let (mut sx, mut sy) = (0.0f32, 0.0f32);
    let next_num = |idx: &mut usize| -> Option<f32> {
        if let Some(Token::Num(n)) = tokens.get(*idx) {
            *idx += 1;
            Some(*n)
        } else {
            None
        }
    };
    unsafe {
        while idx < tokens.len() {
            if let Token::Cmd(c) = tokens[idx] {
                cmd = c;
                idx += 1;
            }
            match cmd {
                'M' | 'm' => {
                    let Some(mut x) = next_num(&mut idx) else { break };
                    let Some(mut y) = next_num(&mut idx) else { break };
                    if cmd == 'm' {
                        x += cx;
                        y += cy;
                    }
                    GdipStartPathFigure(path.0);
                    cx = x;
                    cy = y;
                    sx = x;
                    sy = y;
                    cmd = if cmd == 'M' { 'L' } else { 'l' };
                }
                'L' | 'l' => {
                    let Some(mut x) = next_num(&mut idx) else { break };
                    let Some(mut y) = next_num(&mut idx) else { break };
                    if cmd == 'l' {
                        x += cx;
                        y += cy;
                    }
                    GdipAddPathLine(path.0, cx, cy, x, y);
                    cx = x;
                    cy = y;
                }
                'H' | 'h' => {
                    let Some(mut x) = next_num(&mut idx) else { break };
                    if cmd == 'h' {
                        x += cx;
                    }
                    GdipAddPathLine(path.0, cx, cy, x, cy);
                    cx = x;
                }
                'V' | 'v' => {
                    let Some(mut y) = next_num(&mut idx) else { break };
                    if cmd == 'v' {
                        y += cy;
                    }
                    GdipAddPathLine(path.0, cx, cy, cx, y);
                    cy = y;
                }
                'C' | 'c' => {
                    let (Some(mut x1), Some(mut y1), Some(mut x2), Some(mut y2), Some(mut x), Some(mut y)) = (
                        next_num(&mut idx),
                        next_num(&mut idx),
                        next_num(&mut idx),
                        next_num(&mut idx),
                        next_num(&mut idx),
                        next_num(&mut idx),
                    ) else {
                        break;
                    };
                    if cmd == 'c' {
                        x1 += cx;
                        y1 += cy;
                        x2 += cx;
                        y2 += cy;
                        x += cx;
                        y += cy;
                    }
                    GdipAddPathBezier(path.0, cx, cy, x1, y1, x2, y2, x, y);
                    cx = x;
                    cy = y;
                }
                'Q' | 'q' => {
                    let (Some(mut qx), Some(mut qy), Some(mut x), Some(mut y)) = (
                        next_num(&mut idx),
                        next_num(&mut idx),
                        next_num(&mut idx),
                        next_num(&mut idx),
                    ) else {
                        break;
                    };
                    if cmd == 'q' {
                        qx += cx;
                        qy += cy;
                        x += cx;
                        y += cy;
                    }
                    let c1x = cx + (2.0 / 3.0) * (qx - cx);
                    let c1y = cy + (2.0 / 3.0) * (qy - cy);
                    let c2x = x + (2.0 / 3.0) * (qx - x);
                    let c2y = y + (2.0 / 3.0) * (qy - y);
                    GdipAddPathBezier(path.0, cx, cy, c1x, c1y, c2x, c2y, x, y);
                    cx = x;
                    cy = y;
                }
                'A' | 'a' => {
                    // Notice boolean flags in compact SVG arcs like `a10 10 0 0 1 16-2` are tokenized as numbers.
                    let (Some(rx), Some(ry), Some(rot), Some(large), Some(sweep), Some(mut x), Some(mut y)) = (
                        next_num(&mut idx),
                        next_num(&mut idx),
                        next_num(&mut idx),
                        next_num(&mut idx),
                        next_num(&mut idx),
                        next_num(&mut idx),
                        next_num(&mut idx),
                    ) else {
                        break;
                    };
                    if cmd == 'a' {
                        x += cx;
                        y += cy;
                    }
                    add_svg_arc(
                        path.0,
                        (cx, cy),
                        (rx.abs(), ry.abs()),
                        rot.to_radians(),
                        large != 0.0,
                        sweep != 0.0,
                        (x, y),
                    );
                    cx = x;
                    cy = y;
                }
                'Z' | 'z' => {
                    GdipClosePathFigure(path.0);
                    cx = sx;
                    cy = sy;
                }
                _ => break,
            }
        }
    }
    Ok(path)
}

unsafe fn add_svg_arc(
    path: *mut GpPath,
    (x1, y1): (f32, f32),
    (mut rx, mut ry): (f32, f32),
    phi: f32,
    large_arc: bool,
    sweep: bool,
    (x2, y2): (f32, f32),
) {
    if (x1 - x2).abs() < 1e-4 && (y1 - y2).abs() < 1e-4 {
        return;
    }
    if rx < 1e-4 || ry < 1e-4 {
        unsafe { GdipAddPathLine(path, x1, y1, x2, y2) };
        return;
    }
    let (sin_phi, cos_phi) = phi.sin_cos();
    let dx2 = (x1 - x2) * 0.5;
    let dy2 = (y1 - y2) * 0.5;
    let x1p = cos_phi * dx2 + sin_phi * dy2;
    let y1p = -sin_phi * dx2 + cos_phi * dy2;
    let lambda = (x1p * x1p) / (rx * rx) + (y1p * y1p) / (ry * ry);
    if lambda > 1.0 {
        let s = lambda.sqrt();
        rx *= s;
        ry *= s;
    }
    let rx2 = rx * rx;
    let ry2 = ry * ry;
    let x1p2 = x1p * x1p;
    let y1p2 = y1p * y1p;
    let num = (rx2 * ry2 - rx2 * y1p2 - ry2 * x1p2).max(0.0);
    let den = (rx2 * y1p2 + ry2 * x1p2).max(1e-6);
    let sign = if large_arc == sweep { -1.0 } else { 1.0 };
    let coef = sign * (num / den).sqrt();
    let cxp = coef * (rx * y1p / ry);
    let cyp = coef * -(ry * x1p / rx);
    let cx = cos_phi * cxp - sin_phi * cyp + (x1 + x2) * 0.5;
    let cy = sin_phi * cxp + cos_phi * cyp + (y1 + y2) * 0.5;

    let vec_angle = |ux: f32, uy: f32, vx: f32, vy: f32| -> f32 {
        let dot = ux * vx + uy * vy;
        let len = ((ux * ux + uy * uy) * (vx * vx + vy * vy)).sqrt().max(1e-6);
        let a = (dot / len).clamp(-1.0, 1.0).acos();
        if ux * vy - uy * vx < 0.0 { -a } else { a }
    };
    let ux = (x1p - cxp) / rx;
    let uy = (y1p - cyp) / ry;
    let vx = (-x1p - cxp) / rx;
    let vy = (-y1p - cyp) / ry;
    let theta1 = vec_angle(1.0, 0.0, ux, uy);
    let mut dtheta = vec_angle(ux, uy, vx, vy);
    if !sweep && dtheta > 0.0 {
        dtheta -= 2.0 * PI;
    } else if sweep && dtheta < 0.0 {
        dtheta += 2.0 * PI;
    }

    let segs = ((dtheta.abs() / (PI * 0.5)).ceil() as usize).max(1);
    let delta = dtheta / segs as f32;
    let alpha = (4.0 / 3.0) * (delta * 0.25).tan();
    let mut t = theta1;
    let pt = |ang: f32| -> (f32, f32, f32, f32) {
        let (s, c) = ang.sin_cos();
        let px = cx + cos_phi * rx * c - sin_phi * ry * s;
        let py = cy + sin_phi * rx * c + cos_phi * ry * s;
        let dx = -cos_phi * rx * s - sin_phi * ry * c;
        let dy = -sin_phi * rx * s + cos_phi * ry * c;
        (px, py, dx, dy)
    };
    let (mut px1, mut py1, mut dx1, mut dy1) = pt(t);
    for _ in 0..segs {
        t += delta;
        let (px2, py2, dx2, dy2) = pt(t);
        unsafe {
            GdipAddPathBezier(
                path,
                px1,
                py1,
                px1 + alpha * dx1,
                py1 + alpha * dy1,
                px2 - alpha * dx2,
                py2 - alpha * dy2,
                px2,
                py2,
            );
        }
        px1 = px2;
        py1 = py2;
        dx1 = dx2;
        dy1 = dy2;
    }
}
