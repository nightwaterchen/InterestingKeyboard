use std::{cell::RefCell, io, ptr, result::Result::Ok};
use windows_sys::Win32::Graphics::GdiPlus::{Ok as GDI_PLUS_OK, *};

const PARGB32: i32 = 0x000E_200B;

#[derive(Clone)]
pub struct Pixels {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u32>,
}

fn check(status: Status, operation: &'static str) -> io::Result<()> {
    if status == GDI_PLUS_OK {
        return Ok(());
    }
    Err(io::Error::other(format!("{operation}: GDI+ {status}")))
}

struct Resource<T>(*mut T, unsafe extern "system" fn(*mut T) -> Status);

impl<T> Resource<T> {
    fn new(
        create: impl FnOnce(*mut *mut T) -> Status,
        delete: unsafe extern "system" fn(*mut T) -> Status,
        name: &'static str,
    ) -> io::Result<Self> {
        let mut value = ptr::null_mut();
        check(create(&mut value), name)?;
        Ok(Self(value, delete))
    }
}

impl<T> Drop for Resource<T> {
    fn drop(&mut self) {
        unsafe { (self.1)(self.0) };
    }
}

struct GdiPlus(usize);

impl Drop for GdiPlus {
    fn drop(&mut self) {
        unsafe { GdiplusShutdown(self.0) };
    }
}

fn rounded_rect_path(x: f32, y: f32, w: f32, h: f32, radius: f32) -> io::Result<Resource<GpPath>> {
    let path = Resource::new(
        |out| unsafe { GdipCreatePath(FillModeAlternate, out) },
        GdipDeletePath,
        "创建 HUD 圆角路径",
    )?;
    let d = (radius * 2.0).min(w).min(h).max(0.5);
    unsafe {
        check(
            GdipAddPathArc(path.0, x, y, d, d, 180.0, 90.0),
            "左上圆角",
        )?;
        check(
            GdipAddPathArc(path.0, x + w - d, y, d, d, 270.0, 90.0),
            "右上圆角",
        )?;
        check(
            GdipAddPathArc(path.0, x + w - d, y + h - d, d, d, 0.0, 90.0),
            "右下圆角",
        )?;
        check(
            GdipAddPathArc(path.0, x, y + h - d, d, d, 90.0, 90.0),
            "左下圆角",
        )?;
        check(GdipClosePathFigure(path.0), "闭合圆角路径")?;
    }
    Ok(path)
}

struct HudMeasure {
    format: Resource<GpStringFormat>,
    measure_font: Resource<GpFont>,
    segoe_family: Resource<GpFontFamily>,
    symbol_family: Option<Resource<GpFontFamily>>,
    graphics: Resource<GpGraphics>,
    _bitmap: Resource<GpImage>,
    _gdi_plus: GdiPlus,
}

impl HudMeasure {
    fn new() -> io::Result<Self> {
        unsafe {
            let mut token = 0;
            let input = GdiplusStartupInput {
                GdiplusVersion: 1,
                SuppressExternalCodecs: 1,
                ..Default::default()
            };
            check(
                GdiplusStartup(&mut token, &input, ptr::null_mut()),
                "初始化 HUD GDI+",
            )?;
            let gdi_plus = GdiPlus(token);
            let bitmap = Resource::new(
                |out| GdipCreateBitmapFromScan0(1, 1, 0, PARGB32, ptr::null(), out.cast()),
                GdipDisposeImage,
                "创建 HUD 测宽位图",
            )?;
            let graphics = Resource::new(
                |out| GdipGetImageGraphicsContext(bitmap.0, out),
                GdipDeleteGraphics,
                "创建 HUD 测宽上下文",
            )?;
            check(GdipSetPageUnit(graphics.0, UnitPixel), "设置测宽像素单位")?;
            check(
                GdipSetTextRenderingHint(graphics.0, TextRenderingHintAntiAliasGridFit),
                "设置 HUD 测宽字体度量",
            )?;
            let segoe_family = Resource::new(
                |out| {
                    GdipCreateFontFamilyFromName(windows_sys::w!("Segoe UI"), ptr::null_mut(), out)
                },
                GdipDeleteFontFamily,
                "加载 Segoe UI",
            )?;
            let symbol_family = Resource::new(
                |out| {
                    GdipCreateFontFamilyFromName(
                        windows_sys::w!("Segoe UI Symbol"),
                        ptr::null_mut(),
                        out,
                    )
                },
                GdipDeleteFontFamily,
                "加载 Segoe UI Symbol",
            )
            .ok();
            let measure_font = Resource::new(
                |out| GdipCreateFont(segoe_family.0, 32.0, FontStyleBold, UnitPixel, out),
                GdipDeleteFont,
                "创建 HUD 测宽字体",
            )?;
            let format = Resource::new(
                |out| {
                    GdipCreateStringFormat(
                        StringFormatFlagsNoWrap | StringFormatFlagsNoClip,
                        0,
                        out,
                    )
                },
                GdipDeleteStringFormat,
                "创建 HUD 测宽格式",
            )?;
            check(
                GdipSetStringFormatAlign(format.0, StringAlignmentCenter),
                "设置横向居中",
            )?;
            check(
                GdipSetStringFormatLineAlign(format.0, StringAlignmentCenter),
                "设置纵向居中",
            )?;
            Ok(Self {
                format,
                measure_font,
                segoe_family,
                symbol_family,
                graphics,
                _bitmap: bitmap,
                _gdi_plus: gdi_plus,
            })
        }
    }

    // Keep the legacy Win32 window bounds, including the 800px measurement cap.
    fn measure<'a>(&self, combo: &'a str) -> io::Result<(f32, &'a str)> {
        if combo.is_empty() {
            return Ok((96.0, combo));
        }
        let mut text = [0u16; 144];
        let mut count = 0;
        for unit in combo.encode_utf16() {
            if count < text.len() {
                text[count] = unit;
                count += 1;
            }
        }
        let measure = |width| {
            let bounds = RectF {
                Width: width,
                Height: 76.0,
                ..Default::default()
            };
            let mut measured = RectF::default();
            let mut fitted = 0;
            check(
                unsafe {
                    GdipMeasureString(
                        self.graphics.0,
                        text.as_ptr(),
                        count as i32,
                        self.measure_font.0,
                        &bounds,
                        self.format.0,
                        &mut measured,
                        &mut fitted,
                        ptr::null_mut(),
                    )
                },
                "测量组合键文字",
            )?;
            Ok::<_, io::Error>((measured.Width, fitted as usize))
        };
        let (measured, fitted) = measure(800.0)?;
        let width = (measured.ceil() + 48.0).max(96.0);
        let mut visible = combo;
        if fitted < count {
            let (_, mut units) = measure(width)?;
            for (index, ch) in combo.char_indices() {
                if ch.len_utf16() > units {
                    visible = &combo[..index];
                    break;
                }
                units -= ch.len_utf16();
            }
        }
        Ok((width, visible))
    }

    fn render_into(&self, visible: &str, scale: f32, pixels: &mut Pixels) -> io::Result<()> {
        let (w, h) = (pixels.width as i32, pixels.height as i32);
        pixels.data.resize(w as usize * h as usize, 0);
        pixels.data.fill(0);
        unsafe {
            let bitmap = Resource::new(
                |out| {
                    GdipCreateBitmapFromScan0(
                        w,
                        h,
                        w * 4,
                        PARGB32,
                        pixels.data.as_mut_ptr().cast(),
                        out.cast(),
                    )
                },
                GdipDisposeImage,
                "创建 HUD 绘制表面",
            )?;
            let g = Resource::new(
                |out| GdipGetImageGraphicsContext(bitmap.0, out),
                GdipDeleteGraphics,
                "创建 HUD 绘制上下文",
            )?;
            check(GdipSetPageUnit(g.0, UnitPixel), "设置像素单位")?;
            check(
                GdipSetSmoothingMode(g.0, SmoothingModeAntiAlias),
                "设置几何抗锯齿",
            )?;
            check(
                GdipSetPixelOffsetMode(g.0, PixelOffsetModeHalf),
                "设置半像素对齐",
            )?;
            check(
                GdipSetTextRenderingHint(g.0, TextRenderingHintAntiAliasGridFit),
                "设置文字抗锯齿",
            )?;

            let (wf, hf) = (w as f32, h as f32);
            let outer = rounded_rect_path(0.0, 0.0, wf, hf, 16.0 * scale)?;
            let border_brush = Resource::new(
                |out| GdipCreateSolidFill(0xDC5A_5C60, out.cast()),
                GdipDeleteBrush,
                "创建外框画刷",
            )?;
            check(
                GdipFillPath(g.0, border_brush.0, outer.0),
                "绘制 HUD 外框",
            )?;

            let inset = (2.0 * scale).min(wf * 0.25).min(hf * 0.25);
            if wf > inset * 2.0 && hf > inset * 2.0 {
                let inner = rounded_rect_path(
                    inset,
                    inset,
                    wf - inset * 2.0,
                    hf - inset * 2.0,
                    (14.0 * scale).max(1.0),
                )?;
                let fill_brush = Resource::new(
                    |out| GdipCreateSolidFill(0xE51A_1C21, out.cast()),
                    GdipDeleteBrush,
                    "创建内底画刷",
                )?;
                check(GdipFillPath(g.0, fill_brush.0, inner.0), "绘制 HUD 内底")?;
            }

            if !visible.is_empty() {
                let use_symbol = visible
                    .chars()
                    .any(|ch| matches!(ch, '✕' | '△' | '⟵' | '↖'..='↙'));
                let family = if use_symbol {
                    self.symbol_family
                        .as_ref()
                        .map_or(self.segoe_family.0, |f| f.0)
                } else {
                    self.segoe_family.0
                };
                let style = if use_symbol {
                    FontStyleRegular
                } else {
                    FontStyleBold
                };
                let font = Resource::new(
                    |out| GdipCreateFont(family, (32.0 * scale).max(6.0), style, UnitPixel, out),
                    GdipDeleteFont,
                    "创建 HUD 缩放字体",
                )?;
                let text_brush = Resource::new(
                    |out| GdipCreateSolidFill(0xFFF9_F9FA, out.cast()),
                    GdipDeleteBrush,
                    "创建 HUD 文字画刷",
                )?;
                let utf16: Vec<u16> = visible.encode_utf16().collect();
                let layout = RectF {
                    X: 0.0,
                    Y: 0.0,
                    Width: wf,
                    Height: hf,
                };
                check(
                    GdipDrawString(
                        g.0,
                        utf16.as_ptr(),
                        utf16.len() as i32,
                        font.0,
                        &layout,
                        self.format.0,
                        text_brush.0,
                    ),
                    "绘制 HUD 组合键文字",
                )?;
            }
        }
        Ok(())
    }
}

struct Frame {
    combo: String,
    visible: String,
    logical_width: f32,
    scale: f32,
    pixels: Pixels,
}

pub struct Sprites {
    painter: HudMeasure,
    frame: RefCell<Frame>,
}

impl Sprites {
    pub fn new() -> io::Result<Self> {
        Ok(Self {
            painter: HudMeasure::new()?,
            frame: RefCell::new(Frame {
                combo: String::new(),
                visible: String::new(),
                logical_width: 96.0,
                scale: 0.0,
                pixels: Pixels {
                    width: 0,
                    height: 0,
                    data: Vec::new(),
                },
            }),
        })
    }

    pub fn hud(
        &self,
        combo: &str,
        base_scale: f32,
        pop_factor: f32,
    ) -> io::Result<(Pixels, (i32, i32))> {
        let combo = combo
            .char_indices()
            .nth(72)
            .map_or(combo, |(end, _)| &combo[..end]);
        let scale = (base_scale * pop_factor).max(0.2);
        let mut frame = self.frame.borrow_mut();
        if frame.combo == combo && (frame.scale - scale).abs() < 0.0005 {
            let base_w = (frame.logical_width * base_scale).ceil() as i32;
            let base_h = (76.0 * base_scale).ceil() as i32;
            return Ok((frame.pixels.clone(), (base_w, base_h)));
        }

        if frame.combo != combo || frame.scale == 0.0 {
            let (width, visible) = self.painter.measure(combo)?;
            frame.logical_width = width;
            frame.combo.clear();
            frame.combo.push_str(combo);
            frame.visible.clear();
            frame.visible.push_str(visible);
        }

        let base_w = (frame.logical_width * base_scale).ceil() as i32;
        let base_h = (76.0 * base_scale).ceil() as i32;
        frame.pixels.width = (frame.logical_width * scale).ceil().max(1.0) as u32;
        frame.pixels.height = (76.0 * scale).ceil().max(1.0) as u32;
        let visible = frame.visible.clone();
        self.painter
            .render_into(&visible, scale, &mut frame.pixels)?;
        frame.scale = scale;
        Ok((frame.pixels.clone(), (base_w, base_h)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_hud_renders_premultiplied_rounded_panel_and_symbols() {
        let sprites = Sprites::new().unwrap();
        let (empty, base) = sprites.hud("", 1.0, 1.0).unwrap();
        assert_eq!(base, (96, 76));
        assert_eq!((empty.width, empty.height), (96, 76));
        // Exterior corner is transparent; center has premultiplied translucent dark fill.
        assert_eq!(empty.data[0], 0);
        let center = empty.data[(38 * 96 + 48) as usize].to_le_bytes();
        assert!(center[3] > 200);
        for pixel in &empty.data {
            let [b, g, r, a] = pixel.to_le_bytes();
            assert!(b <= a && g <= a && r <= a);
        }

        let (popped, popped_base) = sprites.hud("Ctrl + Shift + A", 1.0, 0.7).unwrap();
        assert!(popped_base.0 > 180 && popped_base.1 == 76);
        assert!(popped.width < popped_base.0 as u32 && popped.height == 54);
        let has_bright_glyph = popped.data.iter().any(|p| {
            let [b, g, r, a] = p.to_le_bytes();
            a > 240 && r > 200 && g > 200 && b > 200
        });
        assert!(has_bright_glyph, "HUD text glyph should render bright ink");

        let (pad, _) = sprites.hud("✕ + ↖", 1.25, 1.0).unwrap();
        assert!(pad.width >= 120 && pad.height == 95);
    }
}
