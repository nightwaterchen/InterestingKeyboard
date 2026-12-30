use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum DeviceKind {
    Gamepad,
    Keyboard,
    Mouse,
}

impl DeviceKind {
    pub fn templates(self) -> &'static [&'static str] {
        match self {
            Self::Keyboard => &["full_104", "tkl_87", "layout_75", "layout_60"],
            Self::Mouse => &["mouse_device"],
            Self::Gamepad => &["gamepad_xbox", "gamepad_ps5", "gamepad_nintendo"],
        }
    }

    pub fn from_layout(layout: &str) -> Self {
        match template(layout) {
            "mouse_device" => Self::Mouse,
            "gamepad_xbox" | "gamepad_ps5" | "gamepad_nintendo" => Self::Gamepad,
            _ => Self::Keyboard,
        }
    }
}

/// A physical source or the legacy catch-all keyboard/mouse. The template
/// describes geometry. The full layout key owns styles, bindings and extras.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub kind: DeviceKind,
    pub layout: String,
    pub source: u64,
}

pub fn template(layout: &str) -> &str {
    layout.split_once('@').map_or(layout, |(base, _)| base)
}

impl Device {
    pub fn new(kind: DeviceKind, id: String, name: String) -> Self {
        // Stable across process starts and list reordering. Reserve zero
        // for the legacy layout keys, which have no device suffix.
        let source = if id == "*" {
            0
        } else {
            id.bytes()
                .fold(0xcbf29ce484222325u64, |h, b| {
                    (h ^ u64::from(b)).wrapping_mul(0x100000001b3)
                })
                .max(1)
        };
        let mut d = Self {
            id,
            name,
            kind,
            source,
            layout: String::new(),
        };
        d.set_template(kind.templates()[0]);
        d
    }

    pub fn set_template(&mut self, base: &str) {
        if self.kind.templates().contains(&base) {
            self.layout = self.storage_key(base);
        }
    }

    pub fn storage_key(&self, base: &str) -> String {
        if self.source == 0 {
            base.to_owned()
        } else {
            format!("{base}@{:016x}", self.source)
        }
    }

    pub fn saved(&self) -> Value {
        json!({"id": self.id, "name": self.name, "layout": template(&self.layout)})
    }
}

pub fn device_rows(data: &Value) -> Vec<Device> {
    use DeviceKind::*;
    let mut rows = Vec::new();
    if let Some(saved) = data["input_devices"].as_array() {
        for row in saved {
            let (Some(id), Some(base)) = (row["id"].as_str(), row["layout"].as_str()) else {
                continue;
            };
            let kind = DeviceKind::from_layout(base);
            if id.is_empty()
                || (kind == Gamepad && id == "*")
                || !kind.templates().contains(&base)
                || rows.iter().any(|d: &Device| d.kind == kind && d.id == id)
            {
                continue;
            }
            let mut device =
                Device::new(kind, id.into(), row["name"].as_str().unwrap_or(id).into());
            device.set_template(base);
            rows.push(device);
        }
        return rows;
    }
    let mut kb = Device::new(Keyboard, "*".into(), String::new());
    kb.set_template(data["current_layout_id"].as_str().unwrap_or("full_104"));
    rows.push(kb);
    rows.push(Device::new(Mouse, "*".into(), String::new()));
    if data["gamepad_input_enabled"] != false
        && let Some(slots) = data["gamepad_devices"].as_array()
    {
        for pad in slots {
            let Some(id) = pad["id"].as_str().filter(|s| !s.is_empty()) else {
                continue;
            };
            let mut d = Device::new(
                Gamepad,
                id.into(),
                pad["name"].as_str().unwrap_or("Gamepad").into(),
            );
            d.set_template(
                data["gamepad_visual_layout_id"]
                    .as_str()
                    .unwrap_or("gamepad_xbox"),
            );
            rows.push(d);
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migrate_selected_pads_without_sharing_styles_or_enabling_empty_slots() {
        let mut legacy = json!({
            "gamepad_input_enabled": false, "gamepad_devices": [null,null,null],
            "gamepad_visual_layout_id": "gamepad_ps5",
            "assignments":{"gamepad_ps5":{"PadFaceSouth":"local"}},
            "layout_custom_styles":{"gamepad_ps5":{"local":{"color":"#123456"}}}
        });
        assert_eq!(device_rows(&legacy).len(), 2);
        legacy["gamepad_input_enabled"] = json!(true);
        legacy["gamepad_devices"] = json!([{"id":"a","name":"Pad"},null,{"id":"b","name":"Pad"}]);
        let mut data = crate::load_data(
            std::path::Path::new("."),
            Some(legacy.to_string().as_bytes()),
        )
        .unwrap();
        let rows = device_rows(&data);
        assert_eq!(rows.len(), 4);
        let a = &rows[2].layout;
        let b = &rows[3].layout;
        assert_ne!(a, b);
        assert_eq!(template(a), "gamepad_ps5");
        assert_eq!(data["assignments"][b]["PadFaceSouth"], "local");
        data["layout_custom_styles"][a]["local"]["color"] = json!("#000000");
        assert_eq!(data["layout_custom_styles"][b]["local"]["color"], "#123456");
        data["input_devices"] = json!([]);
        assert!(device_rows(&data).is_empty());
    }
}
