use super::Files;
use image::{Luma, Rgba, RgbaImage, imageops::FilterType};
use serde_json::{Value, json};
use std::{fs, io, path::Path};

impl Files {
    pub fn pattern_source(&self, path: &str) -> std::path::PathBuf {
        keycap_spec::print_path(path)
            .unwrap_or_else(|| self.dir.join(path.strip_prefix("user://").unwrap_or(path)))
    }

    /// Keep the original import and legacy edge mask intact. Both renderers read
    /// the per-stamp path, so a split print samples the same texture on every key.
    pub fn process_pattern(&self, mut record: Value, effect: &str) -> io::Result<Value> {
        let path = record["image_path"]
            .as_str()
            .ok_or_else(|| io::Error::other("此图案没有原图路径"))?;
        let source = self.pattern_source(path);
        let name = Path::new(&source)
            .file_stem()
            .and_then(|s| s.to_str())
            .ok_or_else(|| io::Error::other("图案文件名无效"))?;
        let relative = format!("keycap_patterns/{name}_{effect}_v1.png");
        let out = self.dir.join(&relative);
        if !out.is_file() {
            let image = image::open(&source).map_err(io::Error::other)?;
            let image = if image.width().max(image.height()) > 768 {
                image.resize(768, 768, FilterType::Lanczos3)
            } else {
                image
            }
            .into_rgba8();
            fs::create_dir_all(self.dir.join("keycap_patterns"))?;
            surface(&image, effect)
                .save(out)
                .map_err(io::Error::other)?;
        }
        record["edge_path"] = json!(format!("user://{relative}"));
        Ok(record)
    }
}

fn edge_mask(source: &RgbaImage) -> RgbaImage {
    let (w, h) = source.dimensions();
    let luminance = image::ImageBuffer::from_fn(w, h, |x, y| {
        let [r, g, b, a] = source.get_pixel(x, y).0.map(|v| f32::from(v) / 255.);
        Luma([a * (0.3 + 0.7 * (1.0 - (0.299 * r + 0.587 * g + 0.114 * b)))])
    });
    let at = |x: i32, y: i32| {
        luminance.get_pixel(
            x.clamp(0, w as i32 - 1) as u32,
            y.clamp(0, h as i32 - 1) as u32,
        )[0]
    };
    RgbaImage::from_fn(w, h, |x, y| {
        let (x, y) = (x as i32, y as i32);
        let (tl, tc, tr) = (at(x - 1, y - 1), at(x, y - 1), at(x + 1, y - 1));
        let (ml, mr) = (at(x - 1, y), at(x + 1, y));
        let (bl, bc, br) = (at(x - 1, y + 1), at(x, y + 1), at(x + 1, y + 1));
        let gx = -tl - 2. * ml - bl + tr + 2. * mr + br;
        let gy = -tl - 2. * tc - tr + bl + 2. * bc + br;
        let t = ((gx.hypot(gy) - 0.16) / 0.26).clamp(0., 1.);
        let alpha = t * t * (3. - 2. * t);
        Rgba([
            255,
            255,
            255,
            if alpha < 0.05 {
                0
            } else {
                (alpha * 255.).round() as u8
            },
        ])
    })
}

// Use a stable, jittered Voronoi cell per hammer blow. The slope of the
// nearest depression determines the reflected light, not the screen position.
fn hammer(x: f32, y: f32) -> f32 {
    let mut distance = f32::MAX;
    let mut slope = 0.;
    for j in -1..=1 {
        for i in -1..=1 {
            let (u, v) = (x.floor() + i as f32, y.floor() + j as f32);
            let seed = ((u as i32 as u32).wrapping_mul(73856093)
                ^ (v as i32 as u32).wrapping_mul(19349663))
            .wrapping_mul(2654435761);
            let dx = x - u - 0.15 - 0.7 * (seed & 255) as f32 / 255.;
            let dy = y - v - 0.15 - 0.7 * ((seed >> 12) & 255) as f32 / 255.;
            let d = dx * dx + dy * dy;
            if d < distance {
                distance = d;
                slope = dx * 0.55 + dy * 0.85;
            }
        }
    }
    (0.48 + slope * 0.85 + distance * 0.38).clamp(0., 1.)
}

fn surface(source: &RgbaImage, effect: &str) -> RgbaImage {
    let (w, h) = source.dimensions();
    if matches!(effect, "duotone" | "halftone") {
        // Work in the original image's coordinates. The screen and ink
        // coverage must continue through the gaps between adjacent caps.
        let pitch = (w.min(h) as f32 / 16.).max(4.);
        let luminance = |[r, g, b, _]: [u8; 4]| {
            (0.299 * r as f32 + 0.587 * g as f32 + 0.114 * b as f32) / 255.
        };
        // Spread both inks over the visible tones of a light or dark image.
        // Flat-colour marks keep a stable palette instead of amplifying noise.
        let mut low = 1_f32;
        let mut high = 0_f32;
        if effect == "duotone" {
            for p in source.pixels().filter(|p| p[3] >= 128) {
                let light = luminance(p.0);
                low = low.min(light);
                high = high.max(light);
            }
        }
        return RgbaImage::from_fn(w, h, |x, y| {
            let pixel = source.get_pixel(x, y).0;
            let a = pixel[3];
            let luma = luminance(pixel);
            if effect == "halftone" {
                let (u, v) = ((x as f32 + 0.5) / pitch, (y as f32 + 0.5) / pitch);
                let dx = (0.8660254 * u + 0.5 * v).rem_euclid(1.) - 0.5;
                let dy = (0.8660254 * v - 0.5 * u).rem_euclid(1.) - 0.5;
                let radius = (1. - luma).sqrt() * 0.62;
                let coverage = ((radius - dx.hypot(dy)) * pitch + 0.5).clamp(0., 1.);
                return Rgba([34, 27, 55, (a as f32 * coverage).round() as u8]);
            }
            // Overprint indigo shadows on vermilion midtones and warm paper.
            let tone = if high - low > 0.15 { (luma - low) / (high - low) } else { luma };
            let indigo = ((0.58 - tone) / 0.38).clamp(0., 1.);
            let red = ((1. - tone) / 0.38).clamp(0., 1.);
            let [r, g, b] = std::array::from_fn(|i| {
                let paper = [255., 240., 205.][i];
                let warm = paper + ([242., 85., 53.][i] - paper) * red;
                (warm + ([26., 31., 80.][i] - warm) * indigo).round() as u8
            });
            Rgba([r, g, b, a])
        });
    }
    let edges = edge_mask(source);
    if effect == "edge" {
        return RgbaImage::from_fn(w, h, |x, y| {
            let alpha = edges.get_pixel(x, y)[3].min(source.get_pixel(x, y)[3]);
            Rgba([30, 42, 60, alpha])
        });
    }
    let cutout = source.pixels().any(|p| p[3] < 32);
    let depth = |x: u32, y: u32| {
        let [r, g, b, a] = source.get_pixel(x, y).0.map(|v| v as f32 / 255.);
        let ink = 1. - (0.299 * r + 0.587 * g + 0.114 * b);
        a * if cutout { 0.42 + ink * 0.58 } else { ink }
    };
    let cell = (w.min(h) as f32 / 13.).max(4.);
    let step = (cell / 5.).round().max(1.) as u32;
    RgbaImage::from_fn(w, h, |x, y| {
        let alpha = source.get_pixel(x, y)[3] as f32 / 255.;
        let edge = edges.get_pixel(x, y)[3] as f32 / 255.;
        let d = depth(x, y);
        let relief = depth(x.saturating_sub(step), y.saturating_sub(step))
            - depth((x + step).min(w - 1), (y + step).min(h - 1));
        let (dark, light, t, opacity) = match effect {
            "metal_blue" => (
                [18., 35., 76.],
                [93., 168., 208.],
                0.33 + relief * 0.7,
                edge,
            ),
            "metal_anodized" => {
                let stops = [
                    [24., 81., 127.],
                    [39., 172., 184.],
                    [75., 89., 187.],
                    [148., 73., 155.],
                    [222., 128., 92.],
                    [229., 193., 103.],
                ];
                let t = ((x as f32 / w as f32) * 0.72 + (y as f32 / h as f32) * 0.28) * 5.;
                let i = (t as usize).min(4);
                (stops[i], stops[i + 1], t - i as f32, 0.78 * d.max(edge))
            }
            "metal_hammer" => (
                [55., 53., 55.],
                [230., 218., 199.],
                hammer(x as f32 / cell, y as f32 / cell),
                d.max(edge * 0.7),
            ),
            "electro_etch" => {
                let grain = (x.wrapping_mul(171941) ^ y.wrapping_mul(53233)) % 97;
                (
                    [32., 18., 13.],
                    [141., 72., 34.],
                    grain as f32 / 150.,
                    (edge + d * d * 0.87).min(1.),
                )
            }
            // Translucent recess and a directional lip retain the wood or stone below.
            _ => (
                [28., 20., 16.],
                [255., 237., 205.],
                0.23 + relief * 0.9,
                (d * 0.56).max(relief.abs()).max(edge * 0.45),
            ),
        };
        let [r, g, b] =
            std::array::from_fn(|i| (dark[i] + (light[i] - dark[i]) * t.clamp(0., 1.)) as u8);
        Rgba([r, g, b, (255. * opacity.min(alpha)) as u8])
    })
}

#[test]
fn graphic_prints_preserve_cutouts_and_use_different_ink_coverage() {
    let src = RgbaImage::from_fn(96, 64, |x, _| {
        let gray = if x < 28 { 0 } else if x < 66 { 128 } else { 255 };
        Rgba([gray, gray, gray, if x < 8 { 0 } else { 212 }])
    });
    let [edges, dual, dots] = ["edge", "duotone", "halftone"].map(|e| surface(&src, e));
    for img in [&edges, &dual, &dots] {
        assert!(img.pixels().zip(src.pixels()).all(|(dst, src)| dst[3] <= src[3]));
    }
    assert_eq!(edges.get_pixel(16, 32)[3], 0);
    assert!(edges.get_pixel(28, 32)[3] > 0);
    assert_eq!(dual.get_pixel(16, 32).0, [26, 31, 80, 212]);
    assert_eq!(dual.get_pixel(90, 32).0, [255, 240, 205, 212]);
    let area = |x0: u32| dots.enumerate_pixels()
        .filter(|(x, _, _)| (x0..x0 + 16).contains(x))
        .map(|(_, _, p)| p[3] as u32).sum::<u32>();
    assert!(area(10) > area(40) && area(40) > area(72));
}

#[test]
fn processes_preserve_cutouts_and_have_distinct_relief() {
    let src = RgbaImage::from_fn(48, 32, |x, y| {
        if (7..40).contains(&x) && (4..27).contains(&y) {
            Rgba([66, 73, 80, 255])
        } else {
            Rgba([255, 255, 255, 0])
        }
    });
    let images =
        ["metal_blue", "metal_hammer", "wood_carve", "electro_etch"].map(|e| surface(&src, e));
    for (i, image) in images.iter().enumerate() {
        assert!(image.get_pixel(7, 12)[3] > 0);
        assert_eq!(image.get_pixel(6, 12)[3], 0);
        for previous in &images[..i] {
            assert!(
                image
                    .pixels()
                    .zip(previous.pixels())
                    .any(|(a, b)| a[3] != b[3])
            );
        }
    }
    assert_eq!(images[0].get_pixel(20, 12)[3], 0);
    assert!(images[1].get_pixel(20, 12)[3] > 0);
    assert_ne!(images[1].get_pixel(19, 12), images[1].get_pixel(20, 12));
    assert_ne!(images[2].get_pixel(7, 12), images[2].get_pixel(39, 12));
    assert_eq!(images[1], surface(&src, "metal_hammer"));
}

#[test]
fn only_visible_edges_make_a_mask() {
    let image = RgbaImage::from_fn(9, 6, |x, _| {
        if x >= 4 {
            Rgba([0, 0, 0, 255])
        } else {
            Rgba([10, 0, 0, 0])
        }
    });
    let mask = edge_mask(&image);
    for (x, _, pixel) in mask.enumerate_pixels() {
        assert_eq!(pixel[3], if x == 3 || x == 4 { 255 } else { 0 });
    }
}
