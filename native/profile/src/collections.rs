//! Native additions to the original catalog. Preset palettes are addressable
//! style IDs so changing a theme never replaces a user's bindings or layouts.
use serde_json::{Value, json};

pub(super) fn extend(catalog: &mut Value) {
    let samples: Vec<Value> = serde_json::from_str(include_str!("../data/samples.json")).unwrap();
    let sets: Vec<Value> = serde_json::from_str(include_str!("../data/reference-sets.json")).unwrap();
    let prints: Vec<Value> = serde_json::from_str(include_str!(
        "../../appearance/assets/prints/index.json"
    )).unwrap();

    let styles = catalog["styles"].as_array_mut().unwrap();
    for mut sample in samples {
        sample["text_color"] = json!("#000000");
        if let Some(style) = styles.iter_mut().find(|s| s["id"] == sample["id"]) {
            // Keep the physical key's legend live, including on the old glass variants.
            style.as_object_mut().unwrap().remove("font");
            style.as_object_mut().unwrap().extend(sample.as_object().unwrap().clone());
        } else {
            styles.push(sample);
        }
    }
    for print in prints {
        let name = print["id"].as_str().unwrap();
        let path = format!("print://{name}.png");
        styles.push(json!({
            "id": format!("paint_{name}"), "material":"icon", "title":print["title"],
            "color":print["color"], "font_text_custom":true,
            "stamps":[{
                "stamp_type":"pattern_image", "pattern_id":path, "title":print["title"], "layer_number":1,
                "source_mode":"original", "image_path":path, "original_path":path,
                "source_w":74, "source_h":74, "display_w":68, "display_h":68,
                "x":37, "y":37, "opacity":1.0, "effect":"print"
            }]
        }));
    }

    let mut presets = Vec::new();
    for mut set in sets {
        let id = format!("ref_{}", set["id"].as_str().unwrap());
        let palette = set["palette"].take();
        let mut ids = Vec::new();
        for (i, entry) in palette.as_array().unwrap().iter().enumerate() {
            let mut style = entry.clone();
            let name = format!("{id}_{i}");
            style["id"] = json!(name);
            style["title"] = set["title"].clone();
            style["font_model"] = set["font_model"].clone();
            style["preset_only"] = json!(true);
            if style["material"] == "ice" {
                style["body_alpha"] = json!(0.31);
                style["tint_strength"] = json!(0.54);
            }
            styles.push(style);
            ids.push(name);
        }
        let mut rules = set["rules"].take();
        for index in rules.as_object_mut().unwrap().values_mut() {
            *index = json!(ids[index.as_u64().unwrap() as usize]);
        }
        presets.push(json!({
            "id":id, "title":set["title"], "hint":set["hint"], "rules":rules
        }));
    }
    catalog["presets"].as_array_mut().unwrap().splice(..0, presets);
}
