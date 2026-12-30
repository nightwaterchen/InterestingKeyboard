use std::{env, fs, path::PathBuf};

use image::RgbaImage;
use keycap_appearance::{render, render_typed};
use keycap_spec::KeycapStyle;

fn samples() -> impl Iterator<Item = (String, RgbaImage)> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let samples: Vec<(String, String, u32, u32, serde_json::Value)> =
        serde_json::from_str(include_str!("fixtures/samples.json")).unwrap();
    assert_eq!(samples.len(), 16);
    samples
        .into_iter()
        .map(move |(name, legend, width, height, style)| {
            let pixels = render(&style, &legend, width, height, &root).unwrap();
            let typed =
                render_typed(&KeycapStyle::from(&style), &legend, width, height, &root).unwrap();
            assert_eq!(typed, pixels, "{name}: typed and JSON entry points");
            (name, RgbaImage::from_raw(width, height, pixels).unwrap())
        })
}

#[test]
fn matches_reviewed_surface_and_legacy_crystal_pixels() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests");
    for (name, actual) in samples() {
        let baseline = match name.as_str() {
            "04-custom-crystal"
            | "05-visual-crystal"
            | "09-original-pattern"
            | "10-crystal-space" => "baseline",
            _ => "surface-baseline",
        };
        let path = root.join(baseline).join(format!("{name}.png"));
        let expected = image::open(&path)
            .unwrap_or_else(|err| panic!("{}: {err}", path.display()))
            .into_rgba8();
        assert_eq!(actual.dimensions(), expected.dimensions(), "{name}");
        let width = actual.width() as usize;
        if let Some((index, (actual, expected))) = actual
            .pixels()
            .zip(expected.pixels())
            .enumerate()
            .find(|(_, (actual, expected))| actual != expected)
        {
            panic!(
                "{name} ({}, {}): actual {actual:?}, expected {expected:?}",
                index % width,
                index / width
            );
        }
    }
}

#[test]
#[ignore = "exports current render output for manual comparison"]
fn export_render_samples() {
    let root = env::var_os("KEYCAP_APPEARANCE_SAMPLE_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            env::var_os("CARGO_TARGET_DIR")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target"))
                .join("appearance-samples")
        });
    fs::create_dir_all(&root).unwrap();
    for (name, pixels) in samples() {
        pixels.save(root.join(format!("{name}.png"))).unwrap();
    }
}
