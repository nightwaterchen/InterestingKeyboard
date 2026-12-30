//! Shared native 3D caps and material lighting, ink rasterization and legacy previews.
mod assets;
mod base;
#[cfg(windows)]
mod cap_mesh;
mod face;
mod finish;
#[cfg(windows)]
pub mod gpu;
mod legend;
mod preview;
mod surface;

use std::path::Path;

use keycap_spec::KeycapStyle;
use serde_json::Value;

pub use assets::bundled_fonts;
pub use legend::render_font_name;
pub use preview::{write_base_previews, write_scaled_base_previews};

/// Amount of the recessed switch visible through the shell on the plate.
pub fn switch_transmission(style: &Value) -> f32 {
    use keycap_spec::{BaseMaterial, Material, SpecialKind};
    match Material::from(style).base() {
        BaseMaterial::Ice => 0.48,
        BaseMaterial::Frosted => 0.19,
        BaseMaterial::Special(SpecialKind::Jelly) => 0.27,
        BaseMaterial::Special(SpecialKind::Lace) => 0.22,
        _ if style["visual_material"] == "transparent_crystal" => 0.48,
        _ => 0.,
    }
}

// Orthographic workbench camera, shared by the still renderer and tool hit testing.
pub(crate) const STUDIO_TILT: f32 = -0.215;
const STUDIO_SCALE: [f32; 2] = [1.945, 1.916];

fn studio_scale(style: &KeycapStyle<'_>) -> [f32; 2] {
    // Leave a narrow border for loose yarn without moving the ink hit target.
    if style.material.base() == keycap_spec::BaseMaterial::Special(keycap_spec::SpecialKind::Yarn) {
        STUDIO_SCALE.map(|v| v * 0.89)
    } else {
        STUDIO_SCALE
    }
}

/// Map a normalized point on the rendered cap back into the saved ink canvas.
/// Use the actual crown height and the same long-key stretch as desktop_cap.hlsl.
pub fn workbench_ink_uv(style: &Value, ratio: f32, at: (f32, f32)) -> (f32, f32) {
    let style = KeycapStyle::from(style);
    let flat = surface::is_flat(&style);
    let scale = studio_scale(&style);
    let (half, dx, dy, shift, offset) = if flat {
        (0.422, 0.053, 0.0795, 0.015, 0.0375)
    } else {
        (0.343, 0.112, 0.13, 0.045, 0.085)
    };
    let w = ratio.max(1.);
    let h = ratio.recip().max(1.);
    let hx = half + (w - 1.) * 0.5;
    let hy = half + (h - 1.) * 0.5;
    let (sin, cos) = STUDIO_TILT.sin_cos();
    let x = (at.0 - 0.5) * 2. * w / scale[0];
    let mold_x = half * x / hx;
    let z = if flat {
        (0.197 + 0.035 * mold_x * mold_x) * 0.43
    } else {
        0.197 + 0.26 * mold_x * mold_x
    };
    let y = ((0.5 - at.1) * 2. * h / scale[1] - shift + sin * z) / cos;
    (
        0.5 - if flat { 0.001 / w } else { 0. } + x * (0.5 - dx / w) / hx,
        0.5 - offset / h - y * (0.5 - dy / h) / hy,
    )
}

type Color = [f32; 4];
const WHITE: Color = [1.0; 4];

/// Compatibility entry point for callers that still store styles as JSON.
pub fn render(
    style: &Value,
    fallback_legend: &str,
    width: u32,
    height: u32,
    user_dir: &Path,
) -> Result<Vec<u8>, String> {
    render_typed(
        &KeycapStyle::from(style),
        fallback_legend,
        width,
        height,
        user_dir,
    )
}

/// Renders an unrotated keycap as top-down, tightly packed, straight-alpha RGBA8.
/// The caller owns the keycap node's transform.
pub fn render_typed(
    style: &KeycapStyle<'_>,
    fallback_legend: &str,
    width: u32,
    height: u32,
    user_dir: &Path,
) -> Result<Vec<u8>, String> {
    render_with_base(style, fallback_legend, width, height, user_dir, None)
}

/// Renders a tactile 3D sculpted keycap for the workbench UI with soft contact
/// shadow, concave dish lighting, bevel speculars, and crisp legend fitting.
pub fn render_workbench(
    style: &Value,
    fallback_legend: &str,
    width: u32,
    height: u32,
    user_dir: &Path,
) -> Result<Vec<u8>, String> {
    render_workbench_typed(
        &KeycapStyle::from(style),
        fallback_legend,
        width,
        height,
        user_dir,
    )
}

pub fn render_workbench_typed(
    style: &KeycapStyle<'_>,
    fallback_legend: &str,
    width: u32,
    height: u32,
    user_dir: &Path,
) -> Result<Vec<u8>, String> {
    if width == 0 || height == 0 {
        return Ok(Vec::new());
    }
    let area = u64::from(width) * u64::from(height);
    if area > 16_777_216 {
        return Err(format!(
            "keycap dimensions are too large: {width} x {height}"
        ));
    }
    #[cfg(windows)]
    if let Ok(pixels) = gpu::still(style, fallback_legend, [width, height], user_dir) {
        return Ok(pixels);
    }
    // Keep the editor usable if hardware D3D11 is unavailable.
    let mut canvas = face::Canvas::draw_base_3d(style, width, height);
    canvas.apply_surface(style, user_dir);
    canvas.apply_patterns(style, user_dir, None);
    legend::draw(&mut canvas, style, fallback_legend, user_dir);
    Ok(canvas.into_rgba())
}

/// Transparent ink only. The shader lights the underlying surface exactly once.
pub fn render_ink(
    style: &KeycapStyle<'_>,
    fallback: &str,
    [w, h]: [u32; 2],
    dir: &Path,
) -> Vec<u8> {
    assert!(w > 0 && h > 0 && u64::from(w) * u64::from(h) <= 16_777_216);
    let mut canvas = face::Canvas::ink(style, w, h);
    canvas.apply_spray(style);
    canvas.apply_patterns(style, dir, None);
    legend::draw(&mut canvas, style, fallback, dir);
    canvas.into_rgba()
}

fn render_with_base(
    style: &KeycapStyle<'_>,
    fallback_legend: &str,
    width: u32,
    height: u32,
    user_dir: &Path,
    candidate: Option<&base::Base>,
) -> Result<Vec<u8>, String> {
    if width == 0 || height == 0 {
        return Ok(Vec::new());
    }
    let area = u64::from(width) * u64::from(height);
    if area > 16_777_216 {
        return Err(format!(
            "keycap dimensions are too large: {width} x {height}"
        ));
    }
    let mut canvas = face::Canvas::draw_base(style, width, height, candidate);
    canvas.apply_surface(style, user_dir);
    canvas.apply_patterns(style, user_dir, candidate);
    legend::draw(&mut canvas, style, fallback_legend, user_dir);
    Ok(canvas.into_rgba())
}

fn over(bottom: Color, top: Color) -> Color {
    let keep = bottom[3] * (1.0 - top[3]);
    let alpha = top[3] + keep;
    if alpha <= 0.0001 {
        return [0.0; 4];
    }
    [
        (bottom[0] * keep + top[0] * top[3]) / alpha,
        (bottom[1] * keep + top[1] * top[3]) / alpha,
        (bottom[2] * keep + top[2] * top[3]) / alpha,
        alpha,
    ]
}

fn mix<const N: usize>(a: [f32; N], b: [f32; N], t: f32) -> [f32; N] {
    std::array::from_fn(|channel| a[channel] + (b[channel] - a[channel]) * t)
}

fn smooth(start: f32, end: f32, value: f32) -> f32 {
    let t = ((value - start) / (end - start)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn byte(value: f32) -> u8 {
    (value.clamp(0.0, 1.0) * 255.0).round() as u8
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn crystal_is_straight_alpha_and_keeps_its_bottom_shadow() {
        let style = json!({"material":"ice", "blank":true, "color":"#70b7d9"});
        let pixels = render(&style, "Space", 420, 72, Path::new(".")).unwrap();
        assert_eq!(pixels.len(), 420 * 72 * 4);
        assert_eq!(&pixels[..4], &[0, 0, 0, 0]);
        let center = &pixels[4 * (36 * 420 + 210)..][..4];
        let bottom = &pixels[4 * (67 * 420 + 210)..][..4];
        assert!(center[0] > center[3] && center[3] > 0);
        assert!(bottom[0] < center[0] && bottom[3] > center[3]);
    }

    #[test]
    fn flat_alias_and_standard_default_use_the_same_shape_at_any_size() {
        let render = |profile, width, height| {
            let style = json!({"profile": profile, "blank":true});
            render(&style, "", width, height, Path::new(".")).unwrap()
        };
        for (width, height) in [(1, 1), (30, 30), (446, 72), (72, 144)] {
            let standard = render("standard", width, height);
            assert_eq!(standard, render("future-profile", width, height));
            let flat = render("flat", width, height);
            assert_eq!(flat, render("membrane", width, height));
            assert_ne!(standard, flat);
        }
    }

    #[test]
    fn spray_uses_full_cap_coordinates_and_preserves_the_skirt() {
        let path = Path::new(".");
        let mut style = json!({"blank": true});
        let plain = render(&style, "", 74, 74, path).unwrap();
        style["spray"] = json!({"width": 2, "height": 1, "rgba": "ba1234ff00000000"});
        let painted = render(&style, "", 74, 74, path).unwrap();
        let pixel = |x: usize, y: usize| 4 * (y * 74 + x);
        assert_eq!(&painted[pixel(12, 30)..][..4], &[186, 18, 52, 255]);
        assert_eq!(&painted[pixel(60, 30)..][..4], &plain[pixel(60, 30)..][..4]);
        assert_eq!(&painted[pixel(12, 69)..][..4], &plain[pixel(12, 69)..][..4]);
        style["spray"]["rgba"] = json!("invalid-this-hex");
        assert_eq!(plain, render(&style, "", 74, 74, path).unwrap());
    }

    #[test]
    fn batch_text_bend_moves_ink_and_turn_is_independent_of_reading_order() {
        let ink = |v: &Value| render_ink(&KeycapStyle::from(v), "", [160, 160], Path::new("."));
        let center_y = |image: &[u8]| {
            let (y, mass) = image.chunks_exact(4).enumerate().fold(
                (0., 0.),
                |(sum, count), (i, pixel)| {
                    let alpha = pixel[3] as f32;
                    (sum + (i / 160) as f32 * alpha, count + alpha)
                },
            );
            assert!(mass > 0.);
            y / mass
        };
        let mut style = json!({"batch_text":{
            "label":"F", "frame":[0.5,0.5,0.6,0.34,0.], "line":[[0.,0.5],[1.,0.5]]
        }});
        let old = ink(&style);
        style["batch_text"]["follow"] = json!(true);
        assert_eq!(ink(&style), old);
        style["batch_text"]["bend"] = json!(-0.2);
        let curved = ink(&style);
        assert!(center_y(&old) - center_y(&curved) > 18.);
        style["batch_text"]["line"] = json!([[1.,0.5],[0.,0.5]]);
        style["batch_text"]["bend"] = json!(0.2);
        assert_eq!(ink(&style), curved);
        style["batch_text"]["turn"] = json!(90.);
        assert_ne!(ink(&style), curved);
    }

    #[test]
    fn batch_text_ink_reaches_both_key_faces_and_can_reveal_the_original() {
        let ink = |value: &Value| {
            render_ink(&KeycapStyle::from(value), "A", [160, 160], Path::new("."))
        };
        let mut style = json!({"batch_text":{"label":"F", "frame":[1.,0.5,1.8,0.96,0.]}});
        let left = ink(&style);
        style["batch_text"]["frame"][0] = json!(0.);
        let right = ink(&style);
        for slice in [&left, &right] {
            assert!(slice.chunks_exact(4).filter(|px| px[3] > 128).count() > 100);
        }
        assert_ne!(left, right);
        style["batch_text"]["frame"][0] = json!(4.);
        assert!(ink(&style).chunks_exact(4).all(|px| px[3] == 0));
        style["batch_text"]["keep"] = json!(true);
        assert_eq!(ink(&style), ink(&json!({})));
    }

    #[test]
    fn old_legends_follow_the_face_and_new_impressions_follow_the_pointer() {
        let path = Path::new(".");
        let blank = render(&json!({"blank": true}), "", 74, 74, path).unwrap();
        let mut style = json!({
            "text_layers": [{"text": "+", "x": 20, "y": 37, "source_w": 74, "source_h": 74}]
        });
        let anchor = |style: &Value| {
            let output = render(style, "", 74, 74, path).unwrap();
            let points: Vec<_> = output
                .chunks_exact(4)
                .zip(blank.chunks_exact(4))
                .enumerate()
                .filter_map(|(i, (after, before))| (after != before).then_some(i % 74))
                .collect();
            points.iter().sum::<usize>() as f32 / points.len() as f32
        };
        let old = anchor(&style);
        style["text_layers"][0]["placement"] = json!("cap");
        let placed = anchor(&style);
        assert!((18.0..22.0).contains(&placed), "placed: {placed}");
        assert!(
            (3.0..5.0).contains(&(old - placed)),
            "old: {old}; placed: {placed}"
        );
    }

    #[test]
    fn gradient_changes_across_one_letter_and_respects_angle() {
        let mut style = json!({"text_layers":[{"text":"H","font_size":44,
            "gradient_stops":["#ff0000","#0000ff"],"gradient_angle":0}]});
        let draw = |s: &Value| render(s, "", 96, 96, Path::new(".")).unwrap();
        let left = draw(&style);
        style["text_layers"][0]["gradient_angle"] = json!(180);
        let right = draw(&style);
        assert!(
            left.chunks_exact(4)
                .zip(right.chunks_exact(4))
                .any(|(a, b)| a[0] > a[2] && b[0] < b[2])
        );
        style["text_layers"][0]["opacity"] = json!(0.);
        assert_eq!(draw(&style), draw(&json!({"blank":true})));
    }

    #[test]
    fn unique_mode_ignores_stale_layers_and_blank_hides_legend() {
        let user_dir = Path::new(".");
        let mut style = json!({
            "material":"ice", "font_mode":"unique", "font_text":"Q",
            "text_layers":[{"text":"A", "font_size":70}]
        });
        let before = render(&style, "A", 74, 74, user_dir).unwrap();
        style.as_object_mut().unwrap().remove("text_layers");
        let after = render(&style, "B", 74, 74, user_dir).unwrap();
        assert_eq!(before, after);
        style["blank"] = json!(true);
        let blank = render(&style, "A", 74, 74, user_dir).unwrap();
        assert_ne!(after, blank);
        style["font_text"] = json!("A different marking");
        assert_eq!(blank, render(&style, "B", 74, 74, user_dir).unwrap());
    }
}
