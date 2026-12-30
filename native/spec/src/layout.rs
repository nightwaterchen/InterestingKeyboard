use serde::Deserialize;
use std::{collections::BTreeMap, sync::LazyLock};

#[derive(Clone, Debug, Deserialize)]
pub struct LayoutKey {
    pub id: String,
    pub legend: String,
    pub group: String,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

static KEYBOARDS: LazyLock<BTreeMap<String, Vec<LayoutKey>>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../data/layouts.json")).expect("valid bundled keyboards")
});

pub fn keyboard(layout: &str) -> Option<&'static [LayoutKey]> {
    KEYBOARDS.get(layout).map(Vec::as_slice)
}

/// Size in keyboard units, before workbench zoom or display DPI. Device slots and
/// unlisted keys have a square face. Keys absent from compact layouts retain
/// their full-keyboard size when supplied by a physical keyboard or macro pad.
pub fn key_units(layout: &str, id: &str) -> (f32, f32) {
    if layout == "mouse_device" || layout.starts_with("gamepad_") {
        return (1.0, 1.0);
    }
    // The reference board labels the right-hand system key Fn.
    let id = if id == "RightWin" { "Fn" } else { id };
    let find = |rows: &'static [LayoutKey]| rows.iter().find(|k| k.id == id);
    keyboard(layout)
        .and_then(find)
        .or_else(|| find(&KEYBOARDS["full_104"]))
        .map_or((1.0, 1.0), |k| (k.w, k.h))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_slots_and_all_keyboard_faces_match_layouts() {
        for (layout, rows) in &*KEYBOARDS {
            for key in rows {
                assert_eq!(key_units(layout, &key.id), (key.w, key.h));
            }
        }
        for (id, size) in [
            ("Backspace", (2.0, 1.0)),
            ("Enter", (2.25, 1.0)),
            ("RightShift", (2.75, 1.0)),
            ("NumEnter", (1.0, 2.05)),
            ("NumPlus", (1.0, 2.05)),
            ("Menu", (1.25, 1.0)),
            ("Backslash", (1.5, 1.0)),
            ("RightWin", (1.25, 1.0)),
        ] {
            assert_eq!(key_units("full_104", id), size);
        }
        assert_eq!(key_units("layout_60", "Num0"), (2.0, 1.0));
        assert_eq!(key_units("mouse_device", "MouseMiddle"), (1.0, 1.0));
        assert_eq!(key_units("gamepad_ps5", "PadL2"), (1.0, 1.0));
        assert_eq!(key_units("historical_layout", "VK_FF"), (1.0, 1.0));
    }
}
