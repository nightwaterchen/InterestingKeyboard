pub use keycap_spec::layout::LayoutKey as Key;
use serde_json::Value;
use std::sync::{Arc, OnceLock};

pub const LAYOUTS: &[(&str, &str)] = &[
    ("full_104", "104 键"),
    ("tkl_87", "87 键"),
    ("layout_75", "75%"),
    ("layout_60", "60%"),
    ("mouse_device", "鼠标"),
    ("gamepad_xbox", "Xbox"),
    ("gamepad_ps5", "PS5"),
    ("gamepad_nintendo", "Nintendo"),
];

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
    pub fn contains(self, x: f32, y: f32) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }
    pub fn overlaps(self, other: Self) -> bool {
        self.x < other.x + other.w
            && other.x < self.x + self.w
            && self.y < other.y + other.h
            && other.y < self.y + self.h
    }
    pub fn union(self, other: Self) -> Self {
        let x = self.x.min(other.x);
        let y = self.y.min(other.y);
        Self::new(
            x,
            y,
            (self.x + self.w).max(other.x + other.w) - x,
            (self.y + self.h).max(other.y + other.h) - y,
        )
    }
    pub fn translated(self, x: f32, y: f32) -> Self {
        Self::new(self.x + x, self.y + y, self.w, self.h)
    }
}

fn key(layout: &str, id: &str, legend: &str, x: f32, y: f32) -> Key {
    let (w, h) = keycap_spec::layout::key_units(layout, id);
    Key {
        id: id.into(),
        legend: legend.into(),
        group: "other".into(),
        x,
        y,
        w,
        h,
    }
}

#[derive(Clone, Debug)]
pub struct Module {
    #[allow(dead_code)]
    pub id: String,
    #[allow(dead_code)]
    pub title: String,
    pub rect: Rect,
    pub keys: Arc<[Key]>,
}

const UNIT: f32 = 86.4;
const KEYBOARD_COUNT: usize = 4;

fn keyboard_index(layout: &str) -> Option<usize> {
    let layout = keycap_profile::template(layout);
    LAYOUTS[..KEYBOARD_COUNT]
        .iter()
        .position(|(id, _)| *id == layout)
}

pub fn is_keyboard(layout: &str) -> bool {
    keyboard_index(layout).is_some()
}

pub fn key_legend(binding: &str) -> String {
    if let Some(found) = keycap_spec::layout::keyboard("full_104")
        .and_then(|rows| rows.iter().find(|k| k.id == binding))
    {
        return found.legend.clone();
    }
    let short = match binding {
        "RightWin" => "Win",
        "VolumeMute" => "Mute",
        "VolumeDown" => "Vol-",
        "VolumeUp" => "Vol+",
        "MediaPlayPause" => "Play",
        "MediaNext" => "Next",
        "MediaPrevious" => "Prev",
        "MediaStop" => "Stop",
        "BrowserBack" => "Back",
        "BrowserForward" => "Fwd",
        "BrowserRefresh" => "Reload",
        "BrowserStop" => "Stop",
        "BrowserSearch" => "Search",
        "BrowserFavorites" => "Fav",
        "BrowserHome" => "Home",
        _ => return binding.to_owned(),
    };
    short.into()
}

fn keyboard_template(layout: &str) -> Module {
    let keyboard = keycap_spec::layout::keyboard(layout).expect("known keyboard layout");
    let bounds = keyboard
        .iter()
        .map(|k| Rect::new(k.x, k.y, k.w, k.h))
        .reduce(Rect::union)
        .unwrap_or_default();
    let keys: Vec<_> = keyboard
        .iter()
        .map(|k| Key {
            id: k.id.clone(),
            legend: k.legend.clone(),
            group: k.group.clone(),
            x: (k.x - bounds.x) * UNIT,
            y: (k.y - bounds.y) * UNIT,
            w: k.w * UNIT,
            h: k.h * UNIT,
        })
        .collect();
    Module {
        id: layout.into(),
        title: String::new(),
        rect: Rect::new(0., 0., bounds.w * UNIT, bounds.h * UNIT),
        keys: keys.into(),
    }
}

pub fn extra_slot_ids(extra_keys: &Value, instances: &Value) -> Vec<String> {
    let mut ids = Vec::new();
    if let Some(items) = extra_keys.as_array() {
        for item in items {
            let id = item.as_str().or_else(|| item["id"].as_str()).unwrap_or("");
            if !id.is_empty() && !ids.iter().any(|s| s == id) {
                ids.push(id.to_owned());
            }
        }
    }
    if let Some(items) = instances.as_array() {
        for instance in items {
            let Some(id) = instance["id"].as_str().filter(|id| !id.is_empty()) else {
                continue;
            };
            let definition = &instance["definition"];
            let cols = definition["cols"].as_u64().unwrap_or(4).clamp(1, 20) as usize;
            let rows = definition["rows"].as_u64().unwrap_or(2).clamp(1, 12) as usize;
            for row in 0..rows {
                for col in 0..cols {
                    let slot_id = format!("{id}_slot_{row}_{col}");
                    if !ids.iter().any(|s| s == &slot_id) {
                        ids.push(slot_id);
                    }
                }
            }
        }
    }
    ids
}

pub fn modules(layout: &str, extra_keys: &Value, instances: &Value) -> Vec<Module> {
    let layout = keycap_profile::template(layout);
    if layout.is_empty() { return Vec::new(); }
    // Share immutable standard key geometry across snapshots; user-added extension
    // keys are appended onto a cloned vector only when present.
    static KEYBOARDS: [OnceLock<Module>; KEYBOARD_COUNT] =
        [const { OnceLock::new() }; KEYBOARD_COUNT];
    let Some(index) = keyboard_index(layout) else {
        return vec![device(layout)];
    };
    let mut module = KEYBOARDS[index]
        .get_or_init(|| keyboard_template(layout))
        .clone();
    let extras = extra_slot_ids(extra_keys, instances);
    if !extras.is_empty() {
        let base_w = module.rect.w / UNIT;
        let base_h = module.rect.h / UNIT;
        let cols = (base_w.floor() as usize).max(1);
        let mut keys = module.keys.to_vec();
        let mut max_w = module.rect.w;
        let mut max_h = module.rect.h;
        for (idx, slot_id) in extras.into_iter().enumerate() {
            let ux = (idx % cols) as f32;
            let uy = base_h + 0.35 + (idx / cols) as f32 * 1.05;
            let slot = Key {
                id: slot_id,
                legend: String::new(),
                group: "other".into(),
                x: ux * UNIT,
                y: uy * UNIT,
                w: UNIT,
                h: UNIT,
            };
            max_w = max_w.max(slot.x + slot.w);
            max_h = max_h.max(slot.y + slot.h);
            keys.push(slot);
        }
        module.rect.w = max_w;
        module.rect.h = max_h;
        module.keys = keys.into();
    }
    vec![module]
}

fn device(layout: &str) -> Module {
    let mut keys = Vec::new();
    if layout == "mouse_device" {
        for (id, legend, x, y) in [
            ("MouseLeft", "左键", 0.8, 1.3),
            ("MouseRight", "右键", 4.6, 1.3),
            ("MouseWheelUp", "上滑", 2.7, 0.15),
            ("MouseMiddle", "中键", 2.7, 1.3),
            ("MouseWheelDown", "下滑", 2.7, 2.45),
        ] {
            keys.push(key(layout, id, legend, x, y));
        }
        return Module {
            id: layout.into(),
            title: "鼠标 · 按键映射".into(),
            rect: Rect::new(0., 0., 6.4, 3.7),
            keys: keys.into(),
        };
    }
    let (face, shoulders) = match layout {
        "gamepad_ps5" => (["△", "□", "○", "✕"], ["L2", "L1", "R2", "R1"]),
        "gamepad_nintendo" => (["X", "Y", "A", "B"], ["ZL", "L", "ZR", "R"]),
        _ => (["Y", "X", "B", "A"], ["LT", "LB", "RT", "RB"]),
    };
    let (left_y, dpad_y) = if layout == "gamepad_ps5" {
        (3.9, 0.25)
    } else {
        (0.25, 3.9)
    };
    for (prefix, label, x, y) in [
        ("PadLeftStick", "LS", 1.65, left_y),
        ("PadRightStick", "RS", 5.5, 3.9),
    ] {
        for (i, (suffix, arrow)) in [
            ("UpLeft", "↖"),
            ("Up", "↑"),
            ("UpRight", "↗"),
            ("Left", "←"),
            ("Click", label),
            ("Right", "→"),
            ("DownLeft", "↙"),
            ("Down", "↓"),
            ("DownRight", "↘"),
        ]
        .into_iter()
        .enumerate()
        {
            keys.push(key(
                layout,
                &format!("{prefix}{suffix}"),
                arrow,
                x + (i % 3) as f32 * 1.04,
                y + (i / 3) as f32 * 1.04,
            ));
        }
    }
    for (i, (di, fi, col, row, arrow)) in [
        ("Up", "North", 1., 0., "↑"),
        ("Left", "West", 0., 1., "←"),
        ("Right", "East", 2., 1., "→"),
        ("Down", "South", 1., 2., "↓"),
    ]
    .into_iter()
    .enumerate()
    {
        keys.push(key(
            layout,
            &format!("PadDpad{di}"),
            arrow,
            1.65 + col * 1.04,
            dpad_y + row * 1.04,
        ));
        keys.push(key(
            layout,
            &format!("PadFace{fi}"),
            face[i],
            5.5 + col * 1.04,
            0.25 + row * 1.04,
        ));
    }
    for (i, (id, x, y)) in [
        ("PadL2", 0.1, 1.0),
        ("PadL1", 0.1, 2.25),
        ("PadR2", 9.05, 1.0),
        ("PadR1", 9.05, 2.25),
    ]
    .into_iter()
    .enumerate()
    {
        keys.push(key(layout, id, shoulders[i], x, y));
    }
    Module {
        id: layout.into(),
        title: "手柄 · 按键映射".into(),
        rect: Rect::new(0., 0., 10.2, 7.1),
        keys: keys.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn fixed_keyboard_shares_standard_keys_and_appends_extra_keys_cleanly() {
        for (layout, _) in &LAYOUTS[..KEYBOARD_COUNT] {
            let initial = modules(layout, &Value::Null, &Value::Null);
            assert_eq!(initial.len(), 1);
            let extended = modules(
                layout,
                &json!(["extra_1", "extra_2"]),
                &json!([{"id":"legacy","definition":{"cols":2,"rows":1}}]),
            );
            let restored = modules(layout, &Value::Null, &Value::Null);
            assert!(Arc::ptr_eq(&initial[0].keys, &restored[0].keys));
            assert_eq!(extended[0].keys.len(), initial[0].keys.len() + 4);
        }
        let full = &modules("full_104", &json!(["k1", "k2", "k3", "k4", "k5"]), &Value::Null)[0];
        let f12 = full.keys.iter().find(|k| k.id == "F12").unwrap();
        let prt = full.keys.iter().find(|k| k.id == "Prt").unwrap();
        let k1 = full.keys.iter().find(|k| k.id == "k1").unwrap();
        let k5 = full.keys.iter().find(|k| k.id == "k5").unwrap();
        assert_eq!(f12.y, prt.y);
        assert_eq!(k1.x, 0.);
        assert!(k1.y > full.keys.iter().find(|k| k.id == "Space").unwrap().y);
        assert_eq!(k5.y, k1.y);
        assert_eq!(k5.x, 4. * UNIT);
    }
}
