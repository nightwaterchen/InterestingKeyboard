use std::path::Path;

use image::RgbaImage;
use keycap_spec::KeycapStyle;

use crate::{
    Color, WHITE, assets,
    base::{Base, Geometry, bilinear},
    byte, mix, over, smooth, surface,
};

const INK: Color = [17.0 / 255.0, 17.0 / 255.0, 17.0 / 255.0, 1.0];

#[derive(Clone, Copy)]
pub(crate) struct Rect {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl Rect {
    pub fn inset(self, amount: f32) -> Self {
        Self {
            left: self.left + amount,
            top: self.top + amount,
            right: self.right - amount,
            bottom: self.bottom - amount,
        }
    }

    pub fn mask(self, [x, y]: [f32; 2], radius: f32, feather: f32) -> f32 {
        if x < self.left - feather
            || x >= self.right + feather
            || y < self.top - feather
            || y >= self.bottom + feather
        {
            return 0.0;
        }
        let cx = (x.max(self.left + radius)).min(self.right - radius);
        let cy = (y.max(self.top + radius)).min(self.bottom - radius);
        (1.0 - ((x - cx).hypot(y - cy) - radius) / feather).clamp(0.0, 1.0)
    }

    fn line(self, [x, y]: [f32; 2], width: f32, feather: f32) -> f32 {
        if x < self.left - feather
            || x > self.right + feather
            || y < self.top - feather
            || y > self.bottom + feather
        {
            return 0.0;
        }
        let distance = (x - self.left)
            .abs()
            .min((x - self.right).abs())
            .min((y - self.top).abs())
            .min((y - self.bottom).abs());
        (1.0 - (distance - width).max(0.0) / feather).clamp(0.0, 1.0)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Transform {
    origin: [f32; 2],
    scale: [f32; 2],
    sin: f32,
    cos: f32,
}

impl Transform {
    pub fn new(origin: [f32; 2], rotation: f32) -> Self {
        let (sin, cos) = rotation.sin_cos();
        Self { origin, sin, cos, scale: [1., 1.] }
    }

    // Shrink a complete cell of a continuous print into the raised face.
    pub fn on_face(mut self, face: Rect, [w, h]: [f32; 2]) -> Self {
        self.scale = [(face.right - face.left) / w, (face.bottom - face.top) / h];
        self.origin[0] = face.left + self.origin[0] * self.scale[0];
        self.origin[1] = face.top + self.origin[1] * self.scale[1];
        self
    }

    fn local(self, [x, y]: [f32; 2]) -> [f32; 2] {
        let dx = (x - self.origin[0]) / self.scale[0];
        let dy = (y - self.origin[1]) / self.scale[1];
        [dx * self.cos + dy * self.sin, dy * self.cos - dx * self.sin]
    }

    fn bounds(self, rect: Rect) -> Rect {
        let mut bounds = Rect {
            left: f32::INFINITY,
            top: f32::INFINITY,
            right: f32::NEG_INFINITY,
            bottom: f32::NEG_INFINITY,
        };
        for x in [rect.left, rect.right] {
            for y in [rect.top, rect.bottom] {
                let px = self.origin[0] + (x * self.cos - y * self.sin) * self.scale[0];
                let py = self.origin[1] + (x * self.sin + y * self.cos) * self.scale[1];
                bounds.left = bounds.left.min(px);
                bounds.right = bounds.right.max(px);
                bounds.top = bounds.top.min(py);
                bounds.bottom = bounds.bottom.max(py);
            }
        }
        bounds
    }
}

pub(crate) struct Canvas {
    width: u32,
    height: u32,
    pixels: Vec<Color>,
    clip: Rect,
    clip_radius: f32,
    pub surface_bounds: Option<Rect>,
    pub workbench: bool,
}

impl Canvas {
    pub fn ink(style: &KeycapStyle<'_>, width: u32, height: u32) -> Self {
        let (clip, clip_radius) =
            surface::Shape::new(width, height, surface::is_flat(style)).face();
        Self {
            clip,
            clip_radius,
            surface_bounds: Some(clip),
            ..Self::transparent(width, height)
        }
    }

    pub fn transparent(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            pixels: vec![[0.; 4]; (width * height) as usize],
            clip: Rect {
                left: 0.,
                top: 0.,
                right: width as f32,
                bottom: height as f32,
            },
            clip_radius: 0.,
            surface_bounds: None,
            workbench: true,
        }
    }

    pub fn draw_base(
        style: &KeycapStyle<'_>,
        width: u32,
        height: u32,
        sprite: Option<&Base>,
    ) -> Self {
        let (pixels, (clip, clip_radius), surface_bounds) = if let Some(base) = sprite {
            let mut pixels = Vec::new();
            base.draw_pixels(
                &mut pixels,
                width,
                height,
                style.color.unwrap_or(WHITE),
                false,
            );
            (
                pixels,
                base.geometry(width, height).clip(width, height),
                None,
            )
        } else if style.crystal && !surface::is_flat(style) {
            (
                crystal_pixels(style, width, height),
                Geometry::LEGACY.clip(width, height),
                None,
            )
        } else {
            let shape = surface::Shape::new(width, height, surface::is_flat(style));
            let face = shape.face();
            (shape.draw(style, width, height), face, Some(face.0))
        };
        Self {
            width,
            height,
            pixels,
            clip,
            clip_radius,
            surface_bounds,
            workbench: false,
        }
    }

    pub fn draw_base_3d(style: &KeycapStyle<'_>, width: u32, height: u32) -> Self {
        let shape = surface::Shape::new(width, height, surface::is_flat(style));
        let (clip, clip_radius) = shape.face();
        let pixels = shape.draw_3d(style, width, height);
        Self {
            width,
            height,
            pixels,
            clip,
            clip_radius,
            surface_bounds: Some(clip),
            workbench: true,
        }
    }

    pub fn size(&self) -> [f32; 2] {
        [self.width as f32, self.height as f32]
    }

    #[cfg(windows)]
    pub fn wool_dye(self, letters: Self, yarn: Color) -> Vec<u8> {
        self.pixels
            .into_iter()
            .zip(letters.pixels)
            .flat_map(|(base, text)| {
                let mut color = over(over(yarn, base), text);
                color[3] = text[3];
                color.map(byte)
            })
            .collect()
    }

    pub fn into_rgba(self) -> Vec<u8> {
        self.pixels
            .into_iter()
            .flat_map(|pixel| {
                let rgba = pixel.map(byte);
                if rgba[3] == 0 { [0; 4] } else { rgba }
            })
            .collect()
    }

    fn clip_at(&self, point: [f32; 2]) -> f32 {
        if self.surface_bounds.is_some() {
            return self
                .clip
                .inset(0.5)
                .mask(point, (self.clip_radius - 0.5).max(0.0), 1.0);
        }
        self.clip.mask(point, self.clip_radius, 1.25)
    }

    pub fn paint(
        &mut self,
        transform: Transform,
        bounds: Rect,
        sample: impl Fn([f32; 2]) -> Color,
    ) {
        self.paint_with_mask(
            transform,
            bounds,
            |canvas, point, _| canvas.clip_at(point),
            sample,
        );
    }

    fn paint_with_mask(
        &mut self,
        transform: Transform,
        bounds: Rect,
        mask: impl Fn(&Self, [f32; 2], usize) -> f32,
        sample: impl Fn([f32; 2]) -> Color,
    ) -> bool {
        let bounds = transform.bounds(bounds);
        let min_x = bounds.left.floor().max(0.0) as u32;
        let max_x = (bounds.right.ceil() as u32).min(self.width);
        let min_y = bounds.top.floor().max(0.0) as u32;
        let max_y = (bounds.bottom.ceil() as u32).min(self.height);
        let mut wrote_pixel = false;
        for y in min_y..max_y {
            for x in min_x..max_x {
                let point = [x as f32 + 0.5, y as f32 + 0.5];
                let index = (y * self.width + x) as usize;
                let coverage = mask(self, point, index);
                if coverage <= 0.0 {
                    continue;
                }
                let mut top = sample(transform.local(point));
                top[3] *= coverage;
                if top[3] > 0.001 {
                    self.pixels[index] = over(self.pixels[index], top);
                    wrote_pixel = true;
                }
            }
        }
        wrote_pixel
    }

    pub fn apply_surface(&mut self, style: &KeycapStyle<'_>, dir: &Path) {
        if let Some(image) = assets::finish(dir, &style.source()["surface_finish"]) {
            let [width, height] = self.size();
            // Software preview uses the whole silhouette, keeping edge coverage.
            for (i, pixel) in self.pixels.iter_mut().enumerate() {
                if pixel[3] == 0. {
                    continue;
                }
                let top = bilinear(
                    &image,
                    ((i as u32 % self.width) as f32 + 0.5) / width * (image.width() - 1) as f32,
                    ((i as u32 / self.width) as f32 + 0.5) / height * (image.height() - 1) as f32,
                );
                for c in 0..3 {
                    pixel[c] += (top[c] - pixel[c]) * top[3];
                }
            }
        }
        self.apply_spray(style);
    }

    // Local paint covers the finish and stays below printed images and text.
    pub fn apply_spray(&mut self, style: &KeycapStyle<'_>) {
        let Some(image) = spray_image(&style.source()["spray"]) else {
            return;
        };
        let [width, height] = self.size();
        self.paint(
            Transform::new([0.0, 0.0], 0.0),
            Rect {
                left: 0.0,
                top: 0.0,
                right: width,
                bottom: height,
            },
            |[x, y]| {
                let mut color = bilinear(
                    &image,
                    x / width * image.width() as f32 - 0.5,
                    y / height * image.height() as f32 - 0.5,
                );
                let alpha = color[3];
                if alpha > 0.0 {
                    for channel in &mut color[..3] {
                        *channel /= alpha;
                    }
                }
                color
            },
        );
    }

    pub fn apply_patterns(
        &mut self,
        style: &KeycapStyle<'_>,
        user_dir: &Path,
        sprite: Option<&Base>,
    ) {
        let patterns: Vec<_> = style
            .stamps
            .iter()
            .filter(|record| record.is_pattern)
            .filter_map(|record| Some((record, assets::pattern(user_dir, record.pattern_path)?)))
            .collect();
        if patterns.is_empty() {
            return;
        }
        let [width, height] = self.size();
        let legacy = sprite.filter(|base| base.uses_legacy_sampling());
        let tint = style.color.unwrap_or(WHITE);
        if let Some(base) = legacy {
            base.draw_pixels(&mut self.pixels, self.width, self.height, tint, true);
        }
        let base_alpha =
            (!self.workbench).then(|| self.pixels.iter().map(|p| p[3]).collect::<Vec<_>>());
        let mut baked_any = false;
        for (record, image) in patterns {
            let sw = record.source_w.unwrap_or(width).max(1.0);
            let sh = record.source_h.unwrap_or(height).max(1.0);
            let w = record.display_w.unwrap_or(sw) * (width / sw);
            let h = record.display_h.unwrap_or(sh) * (height / sh);
            if !w.is_finite() || !h.is_finite() || w <= 0.0 || h <= 0.0 {
                continue;
            }
            let center = [
                record.x.unwrap_or(sw * 0.5) / sw * width,
                record.y.unwrap_or(sh * 0.5) / sh * height,
            ];
            let transform = Transform::new(center, record.rotation);
            let mut tint = if record.original {
                WHITE
            } else {
                record.color.unwrap_or(INK)
            };
            tint[3] = record.opacity.clamp(0.0, 1.0);
            let rect = Rect {
                left: -w * 0.5,
                top: -h * 0.5,
                right: w * 0.5,
                bottom: h * 0.5,
            };
            baked_any |= self.paint_with_mask(
                transform,
                rect,
                |canvas, point, index| {
                    let a = base_alpha.as_ref().map_or(1., |alpha| alpha[index]);
                    if a <= 0.001 {
                        0.0
                    } else {
                        smooth(0.01, 0.12, a).max(a) * canvas.clip_at(point)
                    }
                },
                |[x, y]| {
                    let u = x / w + 0.5;
                    let v = y / h + 0.5;
                    if !(0.0..1.0).contains(&u) || !(0.0..1.0).contains(&v) {
                        return [0.0; 4];
                    }
                    let sample = bilinear(
                        &image,
                        u * (image.width() - 1) as f32,
                        v * (image.height() - 1) as f32,
                    );
                    std::array::from_fn(|i| sample[i] * tint[i])
                },
            );
        }
        if !baked_any && let Some(base) = legacy {
            base.draw_pixels(&mut self.pixels, self.width, self.height, tint, false);
        }
    }
}

pub(crate) fn spray_pixels(
    spray: &serde_json::Value,
    field: &str,
    channels: u32,
) -> Option<([u32; 2], Vec<u8>)> {
    let width = spray["width"].as_u64().filter(|n| (1..=224).contains(n))? as u32;
    let height = spray["height"].as_u64().filter(|n| (1..=224).contains(n))? as u32;
    let bytes = spray[field].as_str()?.as_bytes();
    if bytes.len() != (width * height * channels * 2) as usize {
        return None;
    }
    let digit = |byte| match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    };
    let mut pixels = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.chunks_exact(2) {
        pixels.push(digit(pair[0])? * 16 + digit(pair[1])?);
    }
    Some(([width, height], pixels))
}

fn spray_image(spray: &serde_json::Value) -> Option<RgbaImage> {
    let ([width, height], mut pixels) = spray_pixels(spray, "rgba", 4)?;
    // Interpolate premultiplied samples so transparent cells cannot put a dark fringe on the paint.
    for pixel in pixels.chunks_exact_mut(4) {
        let alpha = u16::from(pixel[3]);
        for channel in &mut pixel[..3] {
            *channel = ((u16::from(*channel) * alpha + 127) / 255) as u8;
        }
    }
    RgbaImage::from_raw(width, height, pixels)
}

fn crystal_pixels(style: &KeycapStyle<'_>, width: u32, height: u32) -> Vec<Color> {
    // Godot generates the crystal texture at no less than 12 pixels per axis.
    let w = width.max(12);
    let h = height.max(12);
    let min_side = w.min(h) as f32;
    let mut tint = style.color.unwrap_or(style.body_tint);
    tint[3] = 1.0;
    let body = style.body_alpha;
    let edge = style.edge_alpha;
    let fog = style.fog_amount;
    let highlight = style.highlight_amount;
    let strength = style.tint_strength;
    let base = mix([0.88, 0.96, 1.0, 1.0], tint, strength.clamp(0.0, 1.0));
    let rim = mix(WHITE, tint, (strength * 0.42).clamp(0.0, 1.0));
    let refraction = mix(
        [0.66, 0.82, 0.92, 1.0],
        tint,
        (strength * 0.52).clamp(0.0, 1.0),
    );
    let outer = Rect {
        left: 2.0,
        top: 2.0,
        right: w as f32 - 2.0,
        bottom: h as f32 - 2.0,
    };
    let radius = (min_side * 0.16).clamp(6.0, 18.0);
    let edge_width = (min_side * 0.105).clamp(4.0, 12.0);
    let inner = outer.inset(edge_width);
    let well = outer.inset(edge_width * 1.85);
    let inner_radius = (radius - edge_width * 0.55).max(3.0);
    let well_radius = (radius - edge_width * 1.25).max(2.0);
    let pixel = |x: u32, y: u32| {
        let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
        let point = [px, py];
        let oa = outer.mask(point, radius, 1.15);
        if oa <= 0.0 {
            return [0.0; 4];
        }
        let ia = inner.mask(point, inner_radius, 1.0);
        let wa = well.mask(point, well_radius, 1.0);
        let edge_mask = (oa - ia * 0.70).clamp(0.0, 1.0);
        let inner_line = inner.line(point, 1.3, 2.0) * ia;
        let well_line = well.line(point, 1.5, 2.5) * wa;
        let n = i64::from(x) * 374761393 + i64::from(y) * 668265263;
        let n = (n ^ (n >> 13)).wrapping_mul(1274126177);
        let noise = ((n ^ (n >> 16)) & 1023) as f32 / 1023.0;
        let haze = (noise - 0.5) * 0.18 * fog;
        let mut out = base.map(|c| (c + haze).clamp(0.0, 1.0));
        out[3] = oa * (body + edge_mask * edge).clamp(0.0, 0.95);
        let row = py / h as f32;
        let top = (1.0 - smooth(0.02, 0.50, row)) * 0.32;
        let left = (1.0 - smooth(0.02, 0.34, px / w as f32)) * 0.16;
        let corner_distance = (px - 2.0 - radius).hypot(py - 2.0 - radius);
        let corner = (1.0 - smooth(0.0, 0.58, corner_distance / min_side)) * 0.30;
        let glint = ((top + left + corner) * highlight * oa).clamp(0.0, 0.55);
        let bottom = smooth(0.58, 1.0, row) * 0.12 * oa;
        for (rgb, alpha, active) in [
            (rim, edge_mask * 0.38 * highlight, edge_mask > 0.02),
            (refraction, inner_line * 0.28, inner_line > 0.02),
            (WHITE, well_line * 0.32 * highlight, well_line > 0.02),
            (WHITE, glint, glint > 0.01),
            ([0.02, 0.03, 0.04, 1.0], bottom, bottom > 0.01),
        ] {
            if active {
                out = over(out, [rgb[0], rgb[1], rgb[2], alpha.clamp(0.0, 1.0)]);
            }
        }
        out.map(|v| (v.clamp(0.0, 1.0) * 255.0) as u8 as f32 / 255.0)
    };
    if (w, h) == (width, height) {
        return (0..h)
            .flat_map(|y| (0..w).map(move |x| pixel(x, y)))
            .collect();
    }
    let image = RgbaImage::from_fn(w, h, |x, y| image::Rgba(pixel(x, y).map(byte)));
    (0..height)
        .flat_map(|y| {
            (0..width).map({
                let image = &image;
                move |x| {
                    bilinear(
                        image,
                        (x as f32 + 0.5) * w as f32 / width as f32 - 0.5,
                        (y as f32 + 0.5) * h as f32 / height as f32 - 0.5,
                    )
                }
            })
        })
        .collect()
}
