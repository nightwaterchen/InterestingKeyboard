use std::{fs, path::Path};

use image::{RgbaImage, imageops};
use serde::Deserialize;

use crate::{Color, WHITE, face::Rect, mix, over};

#[derive(Clone, Copy, Deserialize)]
struct CornerRadius {
    ratio: f32,
    min: f32,
    max: f32,
}

#[derive(Clone, Copy, Deserialize)]
pub(crate) struct Geometry {
    corner_radius: CornerRadius,
    legend_safe_insets: [f32; 4],
}

impl Geometry {
    pub const LEGACY: Self = Self {
        corner_radius: CornerRadius {
            ratio: 0.16,
            min: 6.0,
            max: 18.0,
        },
        legend_safe_insets: [2.0; 4],
    };

    fn scaled(mut self, scale: f32) -> Self {
        self.corner_radius.min *= scale;
        self.corner_radius.max *= scale;
        self.legend_safe_insets = self.legend_safe_insets.map(|v| v * scale);
        self
    }

    pub fn clip(self, width: u32, height: u32) -> (Rect, f32) {
        let [left, top, right, bottom] = self.legend_safe_insets;
        let short = (width as f32 - (left + right))
            .min(height as f32 - (top + bottom))
            .max(1.0);
        let CornerRadius { ratio, min, max } = self.corner_radius;
        (
            Rect {
                left,
                top,
                right: (width as f32 - right).max(left + 1.0),
                bottom: (height as f32 - bottom).max(top + 1.0),
            },
            (short * ratio).clamp(min, max).min(short / 2.0),
        )
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Tint {
    Multiply,
    None,
}

#[derive(Deserialize)]
struct Config {
    unit_px: Option<u32>,
    nine_slice: [u32; 4],
    #[serde(flatten)]
    geometry: Geometry,
    tint: Tint,
    shadow: Option<String>,
    highlight: Option<String>,
}

pub(crate) struct Base {
    config: Config,
    unit_px: u32,
    image: RgbaImage,
    shadow: Option<RgbaImage>,
    highlight: Option<RgbaImage>,
}

impl Base {
    fn new(
        config: Config,
        image: RgbaImage,
        load_layer: impl Fn(&str) -> Result<RgbaImage, String>,
    ) -> Result<Self, String> {
        let [left, top, right, bottom] = config.nine_slice;
        if u64::from(left) + u64::from(right) >= u64::from(image.width())
            || u64::from(top) + u64::from(bottom) >= u64::from(image.height())
        {
            return Err("nine_slice must leave a non-empty center in the source PNG".into());
        }
        let unit_px = config
            .unit_px
            .unwrap_or_else(|| image.width().min(image.height()));
        if unit_px == 0 || left + right >= unit_px || top + bottom >= unit_px {
            return Err("unit_px must leave a non-empty center on a 1U cap".into());
        }
        let CornerRadius { ratio, min, max } = config.geometry.corner_radius;
        if [ratio, min, max]
            .into_iter()
            .chain(config.geometry.legend_safe_insets)
            .any(|value| !value.is_finite() || value < 0.0)
            || min > max
        {
            return Err("invalid corner_radius or legend_safe_insets".into());
        }
        let layer = |name: &str| {
            if name.contains(['/', '\\']) || !name.ends_with(".png") {
                return Err(format!("layer must be a PNG filename: {name}"));
            }
            let layer = load_layer(name)?;
            if layer.dimensions() != image.dimensions() {
                return Err(format!("{name} must have the same dimensions as base.png"));
            }
            Ok(layer)
        };
        let shadow = config.shadow.as_deref().map(&layer).transpose()?;
        let highlight = config.highlight.as_deref().map(layer).transpose()?;
        Ok(Self {
            config,
            unit_px,
            image,
            shadow,
            highlight,
        })
    }

    pub fn candidate(image_path: &Path, metadata: Option<&Path>) -> Result<Self, String> {
        let read =
            |path: &Path| fs::read(path).map_err(|error| format!("{}: {error}", path.display()));
        let image = decode(&read(image_path)?)?;
        let sidecar = image_path.with_extension("json");
        let metadata = metadata.or_else(|| sidecar.is_file().then_some(sidecar.as_path()));
        let config = match metadata {
            Some(path) => serde_json::from_slice(&read(path)?)
                .map_err(|error| format!("{}: {error}", path.display()))?,
            None => {
                let x = image.width().min(image.height()) / 4;
                Config {
                    unit_px: Some(image.width().min(image.height())),
                    nine_slice: [x; 4],
                    geometry: Geometry::LEGACY
                        .scaled(image.width().min(image.height()) as f32 / 74.),
                    tint: Tint::Multiply,
                    shadow: None,
                    highlight: None,
                }
            }
        };
        let layer_directory = metadata
            .unwrap_or(image_path)
            .parent()
            .unwrap_or(Path::new("."));
        Self::new(config, image, |name| {
            decode(&read(&layer_directory.join(name))?)
        })
    }

    fn scale(&self, width: u32, height: u32) -> f32 {
        // All keyboard slots have a 1U short side, including the double-height keys.
        width.min(height) as f32 / self.unit_px as f32
    }

    pub fn geometry(&self, width: u32, height: u32) -> Geometry {
        if self.uses_legacy_sampling() {
            self.config.geometry
        } else {
            self.config.geometry.scaled(self.scale(width, height))
        }
    }

    pub fn uses_legacy_sampling(&self) -> bool {
        self.config.nine_slice == [0; 4]
    }

    pub fn draw_pixels(
        &self,
        pixels: &mut Vec<Color>,
        width: u32,
        height: u32,
        tint: Color,
        pattern: bool,
    ) {
        let tint = match self.config.tint {
            Tint::Multiply => tint,
            Tint::None => WHITE,
        };
        pixels.clear();
        pixels.reserve((width * height) as usize);
        if !self.uses_legacy_sampling() {
            let scale = self.scale(width, height);
            let [left, top, right, bottom] = self.config.nine_slice;
            let xs = spans(self.image.width(), width, left, right, scale);
            let ys = spans(self.image.height(), height, top, bottom, scale);
            for y in ys {
                for &x in &xs {
                    let mut pixel = sample(&self.image, x, y);
                    for layer in [&self.shadow, &self.highlight].into_iter().flatten() {
                        pixel = over(pixel, sample(layer, x, y));
                    }
                    pixels.push(std::array::from_fn(|c| pixel[c] * tint[c]));
                }
            }
            return;
        }
        // The old renderer used Lanczos3 when a pattern was successfully baked.
        let baked = pattern
            .then(|| imageops::resize(&self.image, width, height, imageops::FilterType::Lanczos3));
        for y in 0..height {
            let v = (y as f32 + 0.5) / height as f32 * self.image.height() as f32 - 0.5;
            for x in 0..width {
                let u = (x as f32 + 0.5) / width as f32 * self.image.width() as f32 - 0.5;
                let mut pixel = if let Some(baked) = &baked {
                    baked.get_pixel(x, y).0.map(|c| f32::from(c) / 255.0)
                } else {
                    bilinear(&self.image, u, v)
                };
                for layer in [&self.shadow, &self.highlight].into_iter().flatten() {
                    pixel = over(pixel, bilinear(layer, u, v));
                }
                pixels.push(std::array::from_fn(|channel| {
                    pixel[channel] * tint[channel]
                }));
            }
        }
    }
}

fn decode(bytes: &[u8]) -> Result<RgbaImage, String> {
    image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
        .map(|image| image.into_rgba8())
        .map_err(|error| error.to_string())
}

// A source interval for one destination pixel. Use the full footprint for
// minification, or a one-pixel box centered on the bilinear sample for enlargement.
#[derive(Clone, Copy)]
struct Span {
    start: f32,
    end: f32,
}

impl Span {
    fn weights(self) -> impl Iterator<Item = (u32, f32)> {
        (self.start as u32..self.end.ceil() as u32)
            .map(move |i| (i, self.end.min(i as f32 + 1.) - self.start.max(i as f32)))
    }
}

fn spans(src: u32, dst: u32, first: u32, last: u32, scale: f32) -> Vec<Span> {
    let left = (first as f32 * scale).round() as u32;
    let right = ((last as f32 * scale).round() as u32).min(dst - left);
    let mut spans = Vec::with_capacity(dst as usize);
    for (offset, source, target) in [
        (0, first, left),
        (first, src - first - last, dst - left - right),
        (src - last, last, right),
    ] {
        if target == 0 {
            continue;
        }
        let step = source as f32 / target as f32;
        for i in 0..target {
            let (start, end) = if target < source {
                (i as f32 * step, ((i + 1) as f32 * step).min(source as f32))
            } else {
                let x = ((i as f32 + 0.5) * step - 0.5).clamp(0., source as f32 - 1.);
                (x, x + 1.)
            };
            spans.push(Span {
                start: offset as f32 + start,
                end: offset as f32 + end,
            });
        }
    }
    spans
}

// Weight RGB by alpha so transparent padding cannot darken the silhouette.
fn sample(image: &RgbaImage, x: Span, y: Span) -> Color {
    let mut rgba = [0.; 4];
    for (v, dy) in y.weights() {
        for (u, dx) in x.weights() {
            let p = image.get_pixel(u, v).0;
            let alpha = f32::from(p[3]) * dx * dy;
            for c in 0..3 {
                rgba[c] += f32::from(p[c]) * alpha;
            }
            rgba[3] += alpha;
        }
    }
    let alpha = rgba[3];
    if alpha > 0. {
        for channel in &mut rgba[..3] {
            *channel /= alpha * 255.;
        }
        rgba[3] = (alpha / (255. * (x.end - x.start) * (y.end - y.start))).min(1.);
    }
    rgba
}

pub(crate) fn bilinear(image: &RgbaImage, x: f32, y: f32) -> Color {
    let x = x.clamp(0.0, (image.width() - 1) as f32);
    let y = y.clamp(0.0, (image.height() - 1) as f32);
    let (x0, y0) = (x as u32, y as u32);
    let (x1, y1) = (
        (x0 + 1).min(image.width() - 1),
        (y0 + 1).min(image.height() - 1),
    );
    let read = |px, py| image.get_pixel(px, py).0.map(|c| f32::from(c) / 255.0);
    let top = mix(read(x0, y0), read(x1, y0), x - x0 as f32);
    let bottom = mix(read(x0, y1), read(x1, y1), x - x0 as f32);
    mix(top, bottom, y - y0 as f32)
}

#[cfg(test)]
mod tests {
    use image::Rgba;
    use keycap_spec::KeycapStyle;
    use serde_json::json;

    use super::*;
    use crate::render_with_base;

    #[test]
    fn large_base_scales_corners_and_clip_in_units_on_both_axes() {
        let source = RgbaImage::from_fn(1254, 1254, |x, y| {
            let corner = !(209..1045).contains(&x) && !(209..1045).contains(&y);
            Rgba([if corner { 255 } else { 0 }, 0, 0, 255])
        });
        let config = Config {
            unit_px: Some(1254),
            nine_slice: [209; 4],
            geometry: Geometry {
                corner_radius: CornerRadius {
                    ratio: 0.5,
                    min: 0.,
                    max: 209.,
                },
                legend_safe_insets: [104.5; 4],
            },
            tint: Tint::None,
            shadow: None,
            highlight: None,
        };
        let base = Base::new(config, source, |_| unreachable!()).unwrap();
        let style = json!({"blank":true});
        for unit in [54, 108, 216] {
            for (w, h) in [(unit, unit), (unit * 25 / 4, unit), (unit, 2 * unit)] {
                let (clip, radius) = base.geometry(w, h).clip(w, h);
                assert!((radius - unit as f32 / 6.).abs() < 0.001);
                assert!((clip.left - unit as f32 / 12.).abs() < 0.001);
                assert!((clip.bottom - (h as f32 - clip.left)).abs() < 0.001);
                let pixels = render_with_base(
                    &KeycapStyle::from(&style),
                    "",
                    w,
                    h,
                    Path::new("."),
                    Some(&base),
                )
                .unwrap();
                let edge = unit / 6;
                for (i, pixel) in pixels.chunks_exact(4).enumerate() {
                    let (x, y) = (i as u32 % w, i as u32 / w);
                    let corner = x.min(w - 1 - x) < edge && y.min(h - 1 - y) < edge;
                    assert_eq!(pixel[0], if corner { 255 } else { 0 }, "{w}×{h} at {x},{y}");
                }
            }
        }
    }

    #[test]
    fn area_filter_counts_fractional_pixels_and_ignores_transparent_rgb() {
        let image = RgbaImage::from_fn(5, 1, |x, _| match x {
            0 => Rgba([255, 0, 0, 255]),
            2 => Rgba([0, 0, 255, 255]),
            _ => Rgba([0, 255, 0, 0]),
        });
        let x = spans(5, 2, 0, 0, 1.);
        let y = Span { start: 0., end: 1. };
        assert_eq!(sample(&image, x[0], y).map(crate::byte), [170, 0, 85, 153]);
        assert_eq!(sample(&image, x[1], y).map(crate::byte), [0, 0, 255, 51]);
    }

    #[test]
    fn nine_slice_keeps_all_four_corners_on_wide_and_tall_caps() {
        let source = RgbaImage::from_fn(23, 17, |x, y| {
            Rgba([(x * 11) as u8, (y * 15) as u8, (x * y) as u8, 255])
        });
        let config = Config {
            unit_px: Some(74),
            nine_slice: [6, 4, 8, 5],
            geometry: Geometry::LEGACY,
            tint: Tint::Multiply,
            shadow: None,
            highlight: None,
        };
        let base = Base::new(config, source, |_| unreachable!()).unwrap();
        let raw = json!({"material": "opaque", "blank": true, "color": "#bcf"});
        let style = KeycapStyle::from(&raw);
        let render = |w, h| {
            let pixels = render_with_base(&style, "", w, h, Path::new("."), Some(&base)).unwrap();
            RgbaImage::from_raw(w, h, pixels).unwrap()
        };
        let one = render(74, 74);
        for (width, height) in [(148, 74), (463, 74), (74, 148)] {
            let other = render(width, height);
            for (x1, y1, x2, y2, w, h) in [
                (0, 0, 0, 0, 6, 4),
                (74 - 8, 0, width - 8, 0, 8, 4),
                (0, 74 - 5, 0, height - 5, 6, 5),
                (74 - 8, 74 - 5, width - 8, height - 5, 8, 5),
            ] {
                for y in 0..h {
                    for x in 0..w {
                        assert_eq!(
                            one.get_pixel(x1 + x, y1 + y),
                            other.get_pixel(x2 + x, y2 + y),
                            "{width}x{height}: corner ({x2}, {y2}), offset ({x}, {y})",
                        );
                    }
                }
            }
            assert_eq!(other.get_pixel(0, 0).0, [0, 0, 0, 255]);
            assert_ne!(other.get_pixel(5, 3), other.get_pixel(0, 0));
        }
    }

    #[test]
    fn candidate_uses_both_layers_and_configured_tint() {
        let config = serde_json::from_str(
            r#"{
                "unit_px": 20,
                "nine_slice": [1, 1, 1, 1],
                "corner_radius": {"ratio": 0.2, "min": 1, "max": 3},
                "legend_safe_insets": [2, 3, 4, 5],
                "tint": "none",
                "shadow": "shadow.png", "highlight": "highlight.png"
            }"#,
        )
        .unwrap();
        let image = RgbaImage::from_pixel(3, 3, Rgba([80, 80, 80, 255]));
        let base = Base::new(config, image, |name| {
            let rgba = match name {
                "shadow.png" => [0, 0, 0, 255],
                "highlight.png" => [180, 120, 60, 128],
                _ => unreachable!(),
            };
            Ok(RgbaImage::from_pixel(3, 3, Rgba(rgba)))
        })
        .unwrap();
        let mut pixels = Vec::new();
        base.draw_pixels(&mut pixels, 4, 5, [0.0; 4], false);
        assert_eq!(pixels[0].map(crate::byte), [90, 60, 30, 255]);
        let (clip, radius) = base.geometry(20, 30).clip(20, 30);
        assert_eq!(
            [clip.left, clip.top, clip.right, clip.bottom, radius],
            [2.0, 3.0, 16.0, 25.0, 2.8]
        );
    }
}
