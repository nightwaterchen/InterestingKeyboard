use super::{
    BenchState, LAYOUTS, Modal, Preview, Rect, Tab, Value, entries, json, layout, list, new_id,
    storage, text,
};
use keycap_profile::{DeviceKind, template};

pub(super) fn rule<'a>(rules: &'a Value, key: &str, group: &str) -> &'a str {
    text(rules, key, text(rules, group, text(rules, "all", "")))
}

impl BenchState {
    pub(super) fn toggle_saved_presets(&mut self) {
        self.presets.saved_only = !self.presets.saved_only;
        self.presets.selected = None;
        std::mem::swap(&mut self.catalog.page, &mut self.presets.other_page);
    }

    // A snapshot is portable: it contains template IDs, never a hardware path.
    // Resolve the recipient at application time, independent of menu order.
    fn preset_target(&self, kind: DeviceKind) -> Option<usize> {
        self.devices
            .iter()
            .enumerate()
            .filter(|(_, d)| d.kind == kind)
            .min_by_key(|(_, d)| (d.layout != self.layout, d.source))
            .map(|(i, _)| i)
    }

    pub fn save_preset(&mut self, name: &str, mouse: bool, gamepad: bool) {
        let layout = self.layout.clone();
        let keyboard = layout::is_keyboard(&layout);
        let is_mouse = template(&layout) == "mouse_device";
        let is_pad = !keyboard && !is_mouse;
        let target = if keyboard {
            "keyboard"
        } else if is_mouse {
            "mouse"
        } else {
            "gamepad"
        };
        let existing = entries(&self.files.presets["presets"]).len();
        let name = if name.trim().is_empty() {
            format!("自定义预设 {}", existing + 1)
        } else {
            name.trim().to_owned()
        };
        let id = new_id("user_layout_preset");
        let mut preset = json!({
            "id": id, "type": "layout_snapshot", "target": target, "title": name,
            "layout_id": template(&layout), "created_unix": std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs(),
            "custom_styles": {}
        });
        if keyboard {
            preset["assignments"] = self.assignments(&layout);
            for (key, default) in [
                ("extra_keys", json!([])),
                ("instances", json!([])),
                ("bindings", json!({})),
                ("binding_style_suppressions", json!({})),
            ] {
                preset[key] = self.files.library[key]
                    .get(&layout)
                    .cloned()
                    .unwrap_or(default);
            }
            preset["custom_styles"][template(&layout)] = self.preset_styles(&layout);
        }
        if (mouse || is_mouse)
            && let Some(i) = self.preset_target(DeviceKind::Mouse)
        {
            let key = &self.devices[i].layout;
            preset["has_mouse"] = json!(true);
            preset["mouse_assignments"] = self.assignments(key);
            preset["custom_styles"]["mouse_device"] = self.preset_styles(key);
        }
        if (gamepad || is_pad)
            && let Some(i) = self.preset_target(DeviceKind::Gamepad)
        {
            let key = &self.devices[i].layout;
            let base = template(key);
            preset["has_gamepad"] = json!(true);
            preset["gamepad_layout_id"] = json!(base);
            preset["gamepad_assignments"][base] = self.assignments(key);
            preset["custom_styles"][base] = self.preset_styles(key);
        }
        list(&mut self.files.presets["presets"]).push(preset);
        if self.save_file(storage::PRESETS) {
            self.modal = Modal::Hidden;
            if self.tab == Tab::Presets && !self.presets.saved_only {
                self.toggle_saved_presets();
            }
            self.presets.selected = Some(id);
            self.status = format!("已保存预设 · {name}");
        } else {
            list(&mut self.files.presets["presets"]).pop();
        }
    }

    pub(super) fn assignments(&self, layout: &str) -> Value {
        self.profile.data["assignments"]
            .get(layout)
            .cloned()
            .unwrap_or_else(|| json!({}))
    }

    pub(super) fn preset_styles(&self, layout: &str) -> Value {
        let mut styles = serde_json::Map::new();
        let Some(assignments) = self.profile.data["assignments"][layout].as_object() else {
            return json!({});
        };
        for id in assignments.values().filter_map(Value::as_str) {
            if let Some(style) = self.profile.data["layout_custom_styles"][layout].get(id) {
                styles.insert(id.to_owned(), style.clone());
            }
        }
        Value::Object(styles)
    }

    pub(super) fn apply_preset(&mut self) {
        let Some(id) = &self.presets.selected else {
            return;
        };
        let Some(preset) = self
            .presets
            .previews
            .iter()
            .find(|p| p.data["id"] == *id)
            .map(|p| p.data.clone())
        else {
            return;
        };
        self.return_hand(false);
        self.return_pattern_origins();
        self.board_state.refresh_images = true;
        self.catalog.cache_key = None;
        if preset["type"] == "layout_snapshot" {
            let base = text(&preset, "layout_id", "");
            if !LAYOUTS.iter().any(|(known, _)| *known == base) {
                return;
            }
            let Some(index) = self.preset_target(DeviceKind::from_layout(base)) else {
                self.status = "请先在配列菜单中添加对应设备".into();
                return;
            };
            let mouse = self.preset_target(DeviceKind::Mouse);
            let gamepad = self.preset_target(DeviceKind::Gamepad);
            let keyboard = self.preset_target(DeviceKind::Keyboard);
            self.devices[index].set_template(base);
            let layout = self.devices[index].layout.clone();
            if layout::is_keyboard(&layout) {
                storage::replace_assignments(&mut self.profile, &layout, &preset["assignments"]);
                for (field, default) in [
                    ("extra_keys", json!([])),
                    ("instances", json!([])),
                    ("bindings", json!({})),
                    ("binding_style_suppressions", json!({})),
                ] {
                    self.files.library[field][&layout] =
                        preset.get(field).cloned().unwrap_or(default);
                }
                self.save_file(storage::LIBRARY);
            }
            if (preset["has_mouse"] == true || base == "mouse_device")
                && let Some(i) = mouse
            {
                storage::replace_assignments(
                    &mut self.profile,
                    &self.devices[i].layout,
                    &preset["mouse_assignments"],
                );
            }
            if let Some(gamepads) = preset["gamepad_assignments"].as_object()
                && let Some(i) = gamepad
            {
                let d = &mut self.devices[i];
                d.set_template(text(&preset, "gamepad_layout_id", ""));
                for (pad, _) in &LAYOUTS[5..] {
                    if let Some(styles) = gamepads.get(*pad) {
                        storage::replace_assignments(
                            &mut self.profile,
                            &d.storage_key(pad),
                            styles,
                        );
                    }
                }
            }
            if let Some(layouts) = preset["custom_styles"].as_object() {
                for (layout_id, styles) in layouts {
                    if let Some(styles) = styles.as_object()
                        && let Some(i) = (match DeviceKind::from_layout(layout_id) {
                            DeviceKind::Keyboard => keyboard,
                            DeviceKind::Mouse => mouse,
                            DeviceKind::Gamepad => gamepad,
                        })
                    {
                        let key = self.devices[i].storage_key(layout_id);
                        for (id, value) in styles {
                            self.install_style(&key, id, value.clone());
                        }
                    }
                }
            }
            self.sync_devices();
            self.switch_to(&layout);
        } else {
            let Some(i) = self.preset_target(DeviceKind::Keyboard) else {
                return;
            };
            let layout = self.devices[i].layout.clone();
            self.switch_to(&layout);
            let modules = layout::modules(
                &layout,
                &self.files.library["extra_keys"][&layout],
                &self.files.library["instances"][&layout],
            );
            let rules = &preset["rules"];
            for key in modules.iter().flat_map(|m| m.keys.iter()) {
                let binding = self.binding(key).to_owned();
                if !binding.is_empty() {
                    let style = rule(rules, &key.id, &key.group);
                    self.profile.assign(&layout, &binding, style);
                }
            }
        }
        self.save_profile();
    }

    pub(super) fn delete_preset(&mut self) {
        if let Some(id) = self.presets.selected.take() {
            let presets = list(&mut self.files.presets["presets"]);
            if let Some(index) = presets.iter().position(|p| p["id"] == id) {
                let removed = presets.remove(index);
                if !self.save_file(storage::PRESETS) {
                    list(&mut self.files.presets["presets"]).insert(index, removed);
                    self.presets.selected = Some(id);
                }
            }
        }
        self.modal = Modal::Hidden;
    }
}

impl BenchState {
    pub fn prepare_preview_page(&mut self) -> &[Preview] {
        self.presets.refresh(&self.profile, &self.files);
        let board = self.board_state.board();
        let columns = ((board.w - 8.) / 284.).floor().max(1.) as usize;
        let rows = ((board.h - 8.) / 158.).floor().max(1.) as usize;
        let per_page = columns * rows;
        self.catalog.pages = self.presets.previews.len().div_ceil(per_page).max(1);
        if let Some(selected) = &self.presets.selected
            && let Some(index) = self
                .presets
                .previews
                .iter()
                .position(|p| p.data["id"] == *selected)
        {
            self.catalog.page = index / per_page;
        }
        self.catalog.page = self.catalog.page.min(self.catalog.pages - 1);
        let first = self.catalog.page * per_page;
        let w = (board.w - 8.) / columns as f32;
        let h = (board.h - 8.) / rows as f32;
        for (i, index) in (first..(first + per_page).min(self.presets.previews.len())).enumerate() {
            let rect = Rect::new(
                board.x + 12. + (i % columns) as f32 * w,
                board.y + 12. + (i / columns) as f32 * h,
                w - 16.,
                h - 16.,
            );
            self.presets.visible.push((index, rect));
        }
        &self.presets.previews
    }
}

impl PresetBrowser {
    fn refresh(&mut self, profile: &super::Profile, files: &super::Files) {
        self.visible.clear();
        self.previews.clear();
        let presets = if self.saved_only {
            entries(&files.presets["presets"])
        } else {
            profile.presets()
        };
        for preset in presets {
            if preset["id"].is_string() {
                self.previews.push(Preview {
                    data: preset.clone(),
                    title: text(preset, "title", "预设").into(),
                    saved: self.saved_only,
                });
            }
        }
    }
}

#[derive(Default)]
pub(super) struct PresetBrowser {
    pub(super) saved_only: bool,
    other_page: usize,
    pub(super) selected: Option<String>,
    pub(super) previews: Vec<Preview>,
    pub(super) visible: Vec<(usize, Rect)>,
}
