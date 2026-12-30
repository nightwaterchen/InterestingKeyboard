use super::{BaseMaterial, Material};
use serde_json::Value;

type Color = [f32; 4];
const INK: Color = [17.0 / 255.0, 17.0 / 255.0, 17.0 / 255.0, 1.0];

fn color(value: &Value) -> Option<Color> {
    let hex = value.as_str()?.trim().trim_start_matches('#');
    if !hex.is_ascii() {
        return None;
    }
    let mut rgba = [1.0; 4];
    match hex.len() {
        3 | 4 => {
            for (channel, digit) in rgba.iter_mut().zip(hex.chars()) {
                *channel = digit.to_digit(16)? as f32 / 15.0;
            }
        }
        6 | 8 => {
            for (n, channel) in rgba.iter_mut().take(hex.len() / 2).enumerate() {
                *channel = u8::from_str_radix(&hex[n * 2..n * 2 + 2], 16).ok()? as f32 / 255.0;
            }
        }
        _ => return None,
    }
    Some(rgba)
}

fn number(value: &Value) -> Option<f32> {
    value.as_f64().map(|n| n as f32).filter(|n| n.is_finite())
}

fn ink(color: Option<Color>, opacity: Option<&Value>) -> Color {
    let mut result = color.unwrap_or(INK);
    result[3] = opacity
        .map_or(1.0, |v| number(v).unwrap_or(result[3]))
        .clamp(0.0, 1.0);
    result
}

fn gradient(stops: &Value, angle: &Value) -> Option<(Color, Color, f32)> {
    let stops = stops.as_array()?;
    Some((
        color(stops.first()?)?,
        color(stops.get(1)?)?,
        number(angle).unwrap_or(0.).to_radians(),
    ))
}

fn font(value: &Value) -> &str {
    value["font_model"]
        .as_str()
        .or_else(|| value["font"].as_str())
        .unwrap_or_default()
}

/// A text or stamp record after resolving the legacy names and flag precedence.
/// Relative coordinates stay optional because their defaults depend on the rendered size.
#[derive(Debug)]
pub struct Mark<'a> {
    pub text: &'a str,
    pub mark: &'a str,
    pub font: &'a str,
    pub pattern_path: &'a str,
    pub is_pattern: bool,
    pub original: bool,
    pub hollow: bool,
    pub color: Option<Color>,
    pub ink: Color,
    pub gradient: Option<(Color, Color, f32)>,
    pub opacity: f32,
    pub rotation: f32,
    pub centered_rotation: bool,
    pub font_size: f32,
    pub source_w: Option<f32>,
    pub source_h: Option<f32>,
    pub display_w: Option<f32>,
    pub display_h: Option<f32>,
    pub x: Option<f32>,
    pub y: Option<f32>,
}
impl<'a> From<&'a Value> for Mark<'a> {
    fn from(v: &'a Value) -> Self {
        let original = v["source_mode"] == "original" || v["use_original"] == true;
        let image_path = v["image_path"].as_str().unwrap_or_default();
        let preferred = v[if original {
            "original_path"
        } else {
            "edge_path"
        }]
        .as_str()
        .unwrap_or_default()
        .trim();
        let color = color(&v["color"]);
        Self {
            text: v["text"].as_str().unwrap_or("A"),
            mark: v["mark"].as_str().unwrap_or("印"),
            font: font(v),
            pattern_path: if preferred.is_empty() {
                image_path
            } else {
                preferred
            },
            is_pattern: v["stamp_type"] == "pattern_image" || !image_path.trim().is_empty(),
            original,
            hollow: v["font_effect"] == "hollow",
            color,
            ink: ink(color, v.get("opacity")),
            gradient: gradient(&v["gradient_stops"], &v["gradient_angle"]),
            opacity: number(&v["opacity"]).unwrap_or(1.0),
            rotation: number(&v["rotation"]).unwrap_or(0.0),
            centered_rotation: v["centered_rotation"] == true
                || v["sequence_glyph_rotation"].is_number(),
            font_size: number(&v["font_size"]).unwrap_or(30.0),
            source_w: number(&v["source_w"]),
            source_h: number(&v["source_h"]),
            display_w: number(&v["display_w"]),
            display_h: number(&v["display_h"]),
            x: number(&v["x"]),
            y: number(&v["y"]),
        }
    }
}

/// Read-only drawing/physics view of a resolved style. The editor owns the source
/// document, including unknown extensions, absent fields and unrecognized values.
#[derive(Debug)]
pub struct KeycapStyle<'a> {
    source: &'a Value,
    pub material: Material,
    pub crystal: bool,
    pub unstyled: bool,
    pub blank: bool,
    pub unique: bool,
    pub color: Option<Color>,
    pub body_tint: Color,
    pub body_alpha: f32,
    pub edge_alpha: f32,
    pub fog_amount: f32,
    pub highlight_amount: f32,
    pub tint_strength: f32,
    pub text_ink: Color,
    pub text_gradient: Option<(Color, Color, f32)>,
    pub font: &'a str,
    pub font_text: &'a str,
    pub font_size: f32,
    pub font_source_w: f32,
    pub font_source_h: f32,
    pub font_x: f32,
    pub font_y: f32,
    pub hollow: bool,
    pub text_layers: Vec<Mark<'a>>,
    pub arrange_marks: Vec<Mark<'a>>,
    pub type_marks: Vec<Mark<'a>>,
    pub stamps: Vec<Mark<'a>>,
}

impl<'a> KeycapStyle<'a> {
    pub fn source(&self) -> &'a Value {
        self.source
    }
}

impl<'a> From<&'a Value> for KeycapStyle<'a> {
    fn from(v: &'a Value) -> Self {
        let material = Material::from(v);
        let marks = |key: &str| {
            v[key]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|r| r.is_object())
                .map(Mark::from)
                .collect()
        };
        Self {
            source: v,
            material,
            crystal: material.base() == BaseMaterial::Ice
                || v["visual_material"] == "transparent_crystal",
            unstyled: v.as_object().is_none_or(|m| m.is_empty()),
            blank: v["blank"] == true,
            unique: v["font_mode"] == "unique",
            color: color(&v["color"]),
            body_tint: color(&v["body_tint"]).unwrap_or([0.918, 0.957, 1.0, 1.0]),
            body_alpha: number(&v["body_alpha"]).unwrap_or(0.26),
            edge_alpha: number(&v["edge_alpha"]).unwrap_or(0.72),
            fog_amount: number(&v["fog_amount"]).unwrap_or(0.20),
            highlight_amount: number(&v["highlight_amount"]).unwrap_or(0.58),
            tint_strength: number(&v["tint_strength"]).unwrap_or(0.42),
            text_gradient: gradient(&v["text_gradient_stops"], &v["text_gradient_angle"]),
            text_ink: ink(color(&v["text_color"]), v.get("text_opacity")),
            font: font(v),
            font_text: v["font_text"].as_str().unwrap_or_default().trim(),
            font_size: number(&v["font_size"]).unwrap_or(30.0),
            font_source_w: number(&v["font_source_w"]).unwrap_or(74.0),
            font_source_h: number(&v["font_source_h"]).unwrap_or(74.0),
            font_x: number(&v["font_x"]).unwrap_or(37.0),
            font_y: number(&v["font_y"]).unwrap_or(37.0),
            hollow: v["font_effect"] == "hollow",
            text_layers: marks("text_layers"),
            arrange_marks: marks("arrange_marks"),
            type_marks: marks("type_marks"),
            stamps: marks("stamps"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SpecialKind;
    use serde_json::json;
    #[test]
    fn explicit_special_kind_wins_and_unknown_extensions_survive() {
        let mut v = json!({"material":"custom", "base_material":"special", "source_id":"local",
            "copied_from":"special_jelly"});
        for (name, expected) in [
            ("", SpecialKind::Jelly),
            ("yarn", SpecialKind::Yarn),
            ("lace", SpecialKind::Lace),
            ("future", SpecialKind::Other),
        ] {
            v["special_kind"] = json!(name);
            SpecialKind::preserve(&mut v);
            assert_eq!(
                KeycapStyle::from(&v).material.base(),
                BaseMaterial::Special(expected)
            );
            assert_eq!(
                v["special_kind"],
                if name.is_empty() { "jelly" } else { name }
            );
        }
    }

    #[test]
    fn custom_finish_and_nested_extensions_survive_round_trip() {
        let v = json!({"id":"mine","material":"custom","base_material":"special","copied_from":"special_jelly",
            "extra":[false,42], "text_layers":[null,{"text":"A","unknown":42}], "unknown_material_field":"v2"});
        let resolved = KeycapStyle::from(&v);
        assert_eq!(
            resolved.material,
            Material::Custom {
                base: BaseMaterial::Special(SpecialKind::Jelly)
            }
        );
        assert_eq!(resolved.text_layers.len(), 1);
        assert_eq!(serde_json::to_value(resolved.source()).unwrap(), v);
    }
}
