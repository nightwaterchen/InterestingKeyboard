use std::{fs, path::Path};

use image::RgbaImage;
use keycap_spec::KeycapStyle;
use serde_json::json;

use crate::{base::Base, render_with_base};

const PREVIEW_SIZES: [(&str, f32, f32); 4] = [
    ("1u.png", 1., 1.),
    ("2u.png", 2., 1.),
    ("6.25u.png", 6.25, 1.),
    ("2-row.png", 1., 2.),
];

/// Previews a candidate PNG with the renderer used by the workbench and overlay.
/// The candidate is used for previews even if the installed material is procedural.
pub fn write_base_previews(
    image: &Path,
    material: &str,
    output: &Path,
    metadata: Option<&Path>,
) -> Result<(), String> {
    write_scaled_base_previews(image, material, output, metadata, 1.)
}

pub fn write_scaled_base_previews(
    image: &Path,
    material: &str,
    output: &Path,
    metadata: Option<&Path>,
    scale: f32,
) -> Result<(), String> {
    let unit = (74. * scale).round();
    if !unit.is_finite() || unit < 1. || unit * unit * 6.25 > 16_777_216. {
        return Err("缩放后 1U 至少为 1 像素，且最长键不能超过 16,777,216 像素".into());
    }
    let raw = json!({"material": material, "blank": true});
    let style = KeycapStyle::from(&raw);
    if style.material.base().id() != material {
        return Err(format!("未知的基础材质 {material}"));
    }
    let base = Base::candidate(image, metadata)?;
    fs::create_dir_all(output).map_err(|error| format!("{}: {error}", output.display()))?;
    for (name, width, height) in PREVIEW_SIZES {
        let (width, height) = (
            (unit * width).round() as u32,
            (unit * height).round() as u32,
        );
        let pixels = render_with_base(&style, "", width, height, Path::new("."), Some(&base))?;
        let image = RgbaImage::from_raw(width, height, pixels).expect("renderer pixel count");
        let path = output.join(name);
        image
            .save(&path)
            .map_err(|error| format!("{}: {error}", path.display()))?;
    }
    Ok(())
}
