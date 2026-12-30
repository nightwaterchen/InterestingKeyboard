#![cfg(windows)]
use keycap_appearance::{gpu, render_ink};
use keycap_spec::KeycapStyle;
use serde_json::Value;
use std::{path::Path, time::Instant};

const CATALOG: &str = include_str!("../../profile/data/keycap_catalog.json");
const IDS: [&str; 9] = [
    "opaque_white",
    "frosted_blue",
    "ice_blue",
    "metal_brass",
    "ceramic_jade",
    "wood_walnut",
    "special_jelly",
    "special_yarn",
    "special_lace",
];

#[test]
fn all_materials_share_the_cap_shape_and_keep_the_ink_separate() {
    let catalog: Value = serde_json::from_str(CATALOG).unwrap();
    let mut sheet = image::RgbaImage::from_pixel(1200, 816, image::Rgba([209, 215, 219, 255]));
    let start = Instant::now();
    for (index, id) in IDS.iter().enumerate() {
        let raw = catalog["styles"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["id"] == *id)
            .unwrap();
        let style = KeycapStyle::from(raw);
        let ink = render_ink(&style, "K", [128, 128], Path::new("."));
        assert_eq!(ink[4 * (128 * 30 + 31) + 3], 0, "{id} has baked shading");
        let finish = gpu::Finish::new(&style);
        assert_eq!(
            finish.material[0],
            [0., 2., 1., 3., 4., 5., 6., 7., 8.][index]
        );
        let pixels = gpu::still(&style, "K", [234, 234], Path::new(".")).unwrap();
        let cap = image::RgbaImage::from_raw(234, 234, pixels).unwrap();
        assert_eq!(cap.get_pixel(0, 0)[3], 0);
        let alpha = cap.get_pixel(74, 77)[3];
        if matches!(index, 1 | 2 | 6) {
            assert!(alpha > 10 && alpha < 245, "{id} {alpha}");
        }
        if matches!(index, 0 | 3 | 4 | 5 | 7) {
            assert_eq!(alpha, 255, "{id}");
        }
        let x = 25 + index as i64 % 3 * 397;
        let y = 19 + index as i64 / 3 * 270;
        image::imageops::overlay(&mut sheet, &cap, x, y);
        let low = &mut raw.clone();
        low["profile"] = "flat".into();
        let low = KeycapStyle::from(&*low);
        let bytes = gpu::still(&low, "A", [114, 114], Path::new(".")).unwrap();
        let flat = image::RgbaImage::from_raw(114, 114, bytes).unwrap();
        image::imageops::overlay(&mut sheet, &flat, x + 242, y + 4);
        let bytes = gpu::still(&style, "", [114, 102], Path::new(".")).unwrap();
        image::imageops::overlay(
            &mut sheet,
            &image::RgbaImage::from_raw(114, 102, bytes).unwrap(),
            x + 242,
            y + 126,
        );
    }
    eprintln!("27 caps including device startup: {:?}", start.elapsed());
    if let Some(path) = std::env::var_os("KEYCAP_FINISH_CAPTURE") {
        sheet.save(path).unwrap();
    }
}

#[test]
fn knit_keeps_visible_loose_fibers_and_spray_coordinates_on_both_profiles() {
    let catalog: Value = serde_json::from_str(CATALOG).unwrap();
    let mut raw = catalog["styles"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == "special_yarn")
        .unwrap()
        .clone();
    for profile in ["standard", "flat"] {
        raw["profile"] = profile.into();
        let mesh = gpu::Mesh::knit(profile == "flat");
        eprintln!(
            "毛线 {profile} 顶点 {} 三角面 {} 正面提交 {}",
            mesh.vertices.len(),
            mesh.indices.len() / 3,
            (mesh.indices.len() - mesh.exterior_start as usize) / 3
        );
        let style = KeycapStyle::from(&raw);
        let rgba = gpu::still(&style, "", [256, 256], Path::new(".")).unwrap();
        let alpha = |x: usize, y: usize| rgba[4 * (y * 256 + x) + 3];
        let mut strands = 0;
        for y in 0..256 {
            for x in 0..256 {
                let rim = x.min(y).min(255 - x).min(255 - y);
                if rim == 0 {
                    assert_eq!(alpha(x, y), 0, "clipped {profile} at {x},{y}");
                }
                if rim < 16 && alpha(x, y) > 10 {
                    strands += 1;
                }
            }
        }
        assert!(strands > 12, "missing {profile} fringe: {strands}");
        let mut solid = raw.clone();
        solid["material"] = "opaque".into();
        solid["special_kind"] = Value::Null;
        for ratio in [1., 2.25, 0.5] {
            for (x, y) in [(0.25, 0.25), (0.5, 0.5), (0.75, 0.7)] {
                let uv = keycap_appearance::workbench_ink_uv(&solid, ratio, (x, y));
                let knit = keycap_appearance::workbench_ink_uv(
                    &raw,
                    ratio,
                    (0.5 + 0.89 * (x - 0.5), 0.5 + 0.89 * (y - 0.5)),
                );
                assert!((uv.0 - knit.0).abs() < 1e-5 && (uv.1 - knit.1).abs() < 1e-5);
            }
        }
    }
}

#[test]
fn knit_stays_textured_at_keyboard_and_inspection_sizes() {
    let mut sheet = image::RgbaImage::from_pixel(820, 356, image::Rgba([218, 224, 227, 255]));
    let mut samples = Vec::new();
    for (x, y, w, h, label, profile, dye) in [
        (14, 14, 328, 328, "K", "standard", "#c8b6a6"),
        (365, 30, 166, 166, "A", "flat", "#c8b6a6"),
        (570, 59, 108, 108, "S", "standard", "#c8b6a6"),
        (719, 81, 64, 64, "D", "standard", "#c8b6a6"),
        (361, 208, 433, 126, "", "standard", "#607889"),
    ] {
        let raw = serde_json::json!({
            "material":"special", "special_kind":"yarn", "profile":profile,
            "color":dye, "text_color":"#21170f"
        });
        let pixels = gpu::still(&KeycapStyle::from(&raw), label, [w, h], Path::new(".")).unwrap();
        let cap = image::RgbaImage::from_raw(w, h, pixels).unwrap();
        // Away from the ink, the knitted valleys and yarn peaks must still
        // be distinguishable at layout size. Check a solid row of the crown.
        let row = (w / 4..3 * w / 4).map(|i| cap.get_pixel(i, h * 3 / 10));
        assert!(row.clone().all(|pixel| pixel[3] == 255));
        let tones = row.map(|pixel| pixel[1]);
        samples.push((w, tones.clone().max().unwrap() - tones.min().unwrap()));
        image::imageops::overlay(&mut sheet, &cap, x, y);
    }
    if let Some(path) = std::env::var_os("KEYCAP_KNIT_CAPTURE") {
        sheet.save(path).unwrap();
    }
    eprintln!("针织明暗跨度 {samples:?}");
    for (size, contrast) in samples {
        assert!(contrast > 35, "knit {size}px: {contrast}");
    }
}

#[test]
fn whole_finishes_follow_the_cap_in_studio_and_flight() {
    use serde_json::json;
    let device = gpu::device().unwrap();
    let mut gpu = gpu::Gpu::new(&device).unwrap();
    let size = [200, 200];
    let target = gpu::Readback::new(&device, size).unwrap();
    let mut sheet = image::RgbaImage::from_pixel(1050, 492, image::Rgba([48, 51, 55, 255]));
    for (i, effect) in ["metal_blue", "metal_hammer", "metal_anodized", "electro_etch", "wood_carve"]
        .into_iter().enumerate()
    {
        let mut raw = if effect == "wood_carve" {
            json!({"material":"wood", "color":"#b07a4c"})
        } else {
            json!({"material":"metal", "color":"#c6bbac"})
        };
        let render = |value: &Value| {
            gpu::still(&KeycapStyle::from(value), "", [54, 54], Path::new(".")).unwrap()
        };
        let plain = render(&raw);
        raw["surface_finish"] = json!({"effect":effect, "seed":42});
        let small = render(&raw);
        assert_eq!(small, render(&raw));
        let difference = |a: &[u8], b: &[u8]| {
            a.iter().zip(b).map(|(x, y)| u32::from(x.abs_diff(*y))).sum::<u32>()
        };
        assert!(difference(&small, &plain) > 54 * 54 * 10, "{effect}");
        for (column, seed) in [42, 715, 12345].into_iter().enumerate() {
            let mut sample = raw.clone();
            sample["surface_finish"]["seed"] = seed.into();
            let pixels = render(&sample);
            if column != 0 {
                assert!(difference(&pixels, &small) > 54 * 54 * 4, "{effect}");
            }
            let image = image::RgbaImage::from_raw(54, 54, pixels).unwrap();
            image::imageops::overlay(&mut sheet, &image, 12 + i as i64 * 210 + column as i64 * 66, 430);
        }
        let style = KeycapStyle::from(&raw);
        let finish = gpu::Finish::new(&style);
        let mut ink = gpu::ink_pixels(&style, "", size, Path::new("."));
        let face = gpu::face_texture(&device, size, &mut ink, &style, "", Path::new(".")).unwrap();
        let mut previous = Vec::new();
        for (row, angle) in [-0.215_f32, 0.58].into_iter().enumerate() {
            let (s, c) = angle.sin_cos();
            let cap = gpu::DrawCap {
                flat: finish.flat, face: &face,
                constants: [
                    [1.88, 0., 0., 0.], [0., c * 1.85, -s * 1.85, 0.],
                    [0., s, c, 0.], finish.tint, finish.material,
                    [0., 0., 0.5, 1.], finish.optics, [1., 1., 0., 1.], [0.; 4], [0.; 4],
                ],
            };
            let mut rgba = target.capture(&mut gpu, &[cap]).unwrap();
            for pixel in rgba.chunks_exact_mut(4) { pixel.swap(0, 2); }
            let image = image::RgbaImage::from_raw(200, 200, rgba).unwrap();
            let center = image::imageops::crop_imm(&image, 62, 80, 76, 40).to_image();
            if row > 0 {
                assert!(difference(center.as_raw(), &previous) > 76 * 40 * 20, "{effect}");
            }
            previous = center.into_raw();
            image::imageops::overlay(&mut sheet, &image, 5 + i as i64 * 210, 10 + row as i64 * 210);
        }
    }
    if let Some(path) = std::env::var_os("KEYCAP_SURFACE_CAPTURE") {
        sheet.save(path).unwrap();
    }
}

#[test]
fn wide_cap_is_pixel_stable_across_studio_reuse() {
    let raw = serde_json::json!({"material":"opaque","color":"#efe9da","text_color":"#222321"});
    let style = KeycapStyle::from(&raw);
    for legend in ["", "Space", "WORKBENCH"] {
        let render = || gpu::still(&style, legend, [1000, 160], Path::new(".")).unwrap();
        let expected = render();
        for _ in 0..6 {
            assert!(
                render() == expected,
                "wide key {legend:?} changed without edits"
            );
        }
    }
}

#[test]
fn spray_changes_local_reflections_without_replacing_ink() {
    let mut raw = serde_json::json!({"material":"metal", "color":"#c7a85c"});
    let render =
        |raw: &Value| gpu::still(&KeycapStyle::from(raw), "", [160, 160], Path::new(".")).unwrap();
    let plain = render(&raw);
    raw["spray"] = serde_json::json!({"width":8,"height":1,"finish":"ffffbroken"});
    assert_eq!(plain, render(&raw));
    raw["spray"]["finish"] = "ff00ff00ff000000000000ff00ff00ff".into();
    let graded = render(&raw);
    let difference = |x: usize| {
        let offset = (70 * 160 + x) * 4;
        (0..3)
            .map(|i| graded[offset + i].abs_diff(plain[offset + i]) as usize)
            .sum::<usize>()
    };
    assert_eq!(difference(80), 0);
    assert!(difference(41) > 6 && difference(119) > 6);
    assert_eq!(difference(151), 0);
    assert_eq!(
        render_ink(&KeycapStyle::from(&raw), "", [160, 160], Path::new("."))
            .iter()
            .copied()
            .max(),
        Some(0)
    );
}

#[test]
fn dyed_letters_keep_their_own_yarn_relief() {
    let mut sheet = image::RgbaImage::from_pixel(936, 380, image::Rgba([223, 226, 223, 255]));
    for (x, y, w, h, label, base, yarn) in [
        (12, 10, 356, 356, "K", "#304859", "#ffead4"),
        (373, 12, 186, 186, "A", "#b54037", "#ffeaca"),
        (559, 12, 186, 186, "B", "#e6d9c4", "#b03629"),
        (745, 12, 176, 176, "R", "#508a79", "#382119"),
        (382, 208, 344, 145, "Shift", "#314e6b", "#e7c888"),
        (751, 222, 130, 130, "S", "#d4b09c", "#543245"),
    ] {
        let raw = serde_json::json!({
            "material":"special","special_kind":"yarn","profile":"standard",
            "color":base,"text_color":yarn
        });
        let pixels = gpu::still(&KeycapStyle::from(&raw), label, [w, h], Path::new(".")).unwrap();
        let cap = image::RgbaImage::from_raw(w, h, pixels).unwrap();
        if label == "K" {
            // Inspect the lit thread inside solid strokes, excluding the glyph edge.
            let ink = render_ink(&KeycapStyle::from(&raw), label, [w, h], Path::new("."));
            let mut samples = Vec::new();
            for j in h / 3..h * 2 / 3 {
                for i in w / 3..w * 2 / 3 {
                    let (u, v) = keycap_appearance::workbench_ink_uv(
                        &raw,
                        1.,
                        ((i as f32 + 0.5) / w as f32, (j as f32 + 0.5) / h as f32),
                    );
                    let n = (((v * h as f32) as i32) * w as i32 + (u * w as f32) as i32) * 4;
                    let dy = 4 * w as i32;
                    if [-8, 0, 8, -2 * dy, 2 * dy]
                        .iter()
                        .all(|d| ink[(n + d) as usize + 3] > 240)
                    {
                        samples.push(cap.get_pixel(i, j)[0]);
                    }
                }
            }
            samples.sort_unstable();
            let count = samples.len();
            assert!(count > 150);
            let (dark, bright) = (samples[count / 20], samples[count * 19 / 20]);
            eprintln!("织字内部 {count} 个像素，红色通道 P5={dark} P95={bright}");
            assert!(dark > 65 && bright - dark > 22);
        }
        image::imageops::overlay(&mut sheet, &cap, x, y);
    }
    if let Some(path) = std::env::var_os("KEYCAP_KNIT_CAPTURE") {
        sheet
            .save(Path::new(&path).with_extension("dye.png"))
            .unwrap();
    }
}

#[test]
fn wool_paint_and_letter_dyes_have_distinct_coverage() {
    let raw = serde_json::json!({
        "material":"special","special_kind":"yarn","color":"#eff1ef","text_color":"#d52820",
        "spray":{"width":1,"height":1,"rgba":"285ca0ff"}
    });
    let style = KeycapStyle::from(&raw);
    let canvas = gpu::ink_pixels(&style, "H", [128, 128], Path::new("."));
    let count = |color: [u8; 4]| canvas.chunks_exact(4).filter(|p| *p == color).count();
    assert!(count([40, 92, 160, 0]) > 1000);
    assert!(count([213, 40, 32, 255]) > 50);
    let cap = gpu::still(&style, "H", [128, 128], Path::new(".")).unwrap();
    assert!(
        cap.chunks_exact(4)
            .filter(|p| p[0] > 140 && p[2] < 80)
            .count()
            > 50
    );
    assert!(
        cap.chunks_exact(4)
            .filter(|p| p[2] > 100 && p[0] < 90)
            .count()
            > 1000
    );
}
