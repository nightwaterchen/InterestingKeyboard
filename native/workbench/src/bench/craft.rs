use super::{
    BenchState, Cap, EFFECTS, Hit, PatternTray, Value, default_text_legend, entries, json,
    list, new_id, number,
    layers::{TextRow, group_id, mark_key, set_font},
    spray::{GRADIENT_END, SprayMode, SprayStroke},
    text,
};
use crate::{Adjustment, Direction, PointerAction, Tool};

impl BenchState {
    pub fn pick_tool(&mut self, tool: Tool) {
        self.return_hand(false);
        if self.hand.held.is_some() {
            return;
        }
        if self.hand.cancel_gesture() {
            self.save_profile();
        }
        self.change_workbench_tool(tool);
        if tool == Tool::Material {
            self.processing.material_sample = self.processing.pattern_cap().map(|cap| {
                let m = keycap_spec::Material::from(&cap.style);
                let idx = self
                    .finishes()
                    .position(|(id, _, kind)| {
                        id == m.base().id() && kind == cap.style["special_kind"].as_str()
                    })
                    .unwrap_or(0);
                (idx, cap.style["color"].as_str().map(str::to_owned))
            });
        }
        if tool == Tool::Color && self.processing.spray_mode == SprayMode::Dye {
            return;
        }
        self.hand.tool = Some(tool);
        self.prepare_box.hovered = None;
    }

    pub fn held_tool(&self) -> Option<Tool> {
        self.hand.tool
    }

    pub(super) fn stop_tool_press(&mut self) -> bool {
        self.hand.tool_down = false;
        self.finish_spray()
    }

    pub(super) fn tool_pointer(
        &mut self,
        kind: PointerAction,
        hit: Hit,
        (x, y): (f32, f32),
    ) -> Option<bool> {
        if self.hand.returning_tool {
            if matches!(kind, PointerAction::SecondaryUp | PointerAction::Cancel) {
                self.hand.returning_tool = false;
                return Some(true);
            }
            if kind == PointerAction::Motion || kind == PointerAction::SecondaryDown {
                return Some(false);
            }
        }
        let tool = self.held_tool()?;
        let at = (x, y);
        Some(match kind {
            PointerAction::PrimaryDown if !self.hand.tool_down => {
                self.hand.tool_down = true;
                match (tool, hit) {
                    (Tool::Text, Hit::PatternItem(i)) => {
                        let draft = self
                            .processing
                            .text_tool_draft()
                            .cloned()
                            .unwrap_or_else(|| self.processing.new_text_draft());
                        self.focus_tray_item(i);
                        self.processing.text_draft = Some(draft);
                        self.stamp_text(self.tray_uv(i, at))
                    }
                    (Tool::Material, Hit::PatternItem(i)) => {
                        let Some((index, color)) = self.processing.material_sample.clone() else {
                            return Some(false);
                        };
                        self.focus_tray_item(i);
                        self.change_material(index);
                        let cap = &mut self.processing.pattern_tray.items[i].cap;
                        if let Some(c) = color {
                            cap.style["color"] = json!(c);
                        } else {
                            cap.style.as_object_mut().unwrap().remove("color");
                        }
                        true
                    }
                    (Tool::Effects, Hit::PatternItem(i)) => {
                        self.focus_tray_item(i);
                        self.apply_surface();
                        true
                    }
                    (Tool::Pattern, Hit::PatternItem(index)) => {
                        self.stamp_tray_pattern(index, at)
                    }
                    (Tool::Color, Hit::PatternItem(_)) => {
                        self.track_spray(at);
                        self.advance_spray(0.)
                    }
                    _ => false,
                }
            }
            PointerAction::Motion if self.hand.tool_down && tool == Tool::Color => {
                let began = !self.spray_active();
                self.track_spray(at);
                began && self.advance_spray(0.)
            }
            PointerAction::PrimaryUp | PointerAction::Cancel => self.stop_tool_press(),
            PointerAction::SecondaryDown => {
                self.stop_tool_press();
                self.hand.cancel_gesture();
                self.hand.tool = None;
                self.hand.returning_tool = true;
                true
            }
            _ => false,
        })
    }

    fn stamp_text(&mut self, (x, y): (f32, f32)) -> bool {
        let Some(cap) = self.processing.pattern_cap() else {
            return false;
        };
        let mut record = self
            .processing
            .text_tool_draft()
            .cloned()
            .unwrap_or_else(|| self.processing.new_text_draft());
        if text(&record, "text", "").trim().is_empty() && record["text_logic"].is_null() {
            return false;
        }
        let (w, h) = (86.4 * cap.ratio.max(1.), 86.4 * (1. / cap.ratio).max(1.));
        record["source_w"] = json!(w);
        record["source_h"] = json!(h);
        record["x"] = json!(x * w);
        record["y"] = json!(y * h);
        record["manual_offset"] = json!(true);
        record["placement"] = json!("cap");
        let cap = self.processing.pattern_cap_mut().unwrap();
        let unique = cap.style["font_mode"] == "unique";
        let prior_marks = ["text_layers", "arrange_marks", "type_marks"]
            .iter()
            .any(|name| entries(&cap.style[*name]).iter().any(Value::is_object));
        if cap.style["blank"] != true
            && (unique || !prior_marks)
            && (!text(&cap.style, "font_text", "").trim().is_empty()
                || entries(&cap.style["stamps"]).is_empty())
        {
            cap.style["keep_base_legend"] = json!(true);
        }
        if !unique {
            cap.style["font_mode"] = json!("text_layers");
        }
        cap.style["font_text_custom"] = json!(true);
        cap.style["blank"] = json!(false);
        let layers = list(&mut cap.style["text_layers"]);
        let index = layers.len();
        record["text_group_index"] = json!(index);
        record["text_group_number"] = json!(index + 1);
        layers.push(record);
        cap.edited = true;
        cap.style
            .as_object_mut()
            .unwrap()
            .remove("workbench_reuse_id");
        self.processing.layer[0] = index;
        true
    }

    pub(super) fn text_controls_record(&mut self) -> Option<&mut Value> {
        if self.held_tool() == Some(Tool::Text) {
            return Some(self.processing.text_tool_draft_mut());
        }
        self.processing.text_draft = None;
        self.processing.ensure_text();
        self.processing.active_record_mut()
    }

    pub(super) fn choose_text_font(&mut self, index: usize) {
        let Some(font) = self.processing.fonts.get(index).cloned() else {
            return;
        };
        if self.held_tool() != Some(Tool::Text) {
            let index = self.processing.layer[0];
            if let Some(cap) = self.processing.pattern_cap_mut()
                && let Some(&row) = cap.text_rows().get(index)
                && matches!(row, TextRow::Group(_))
            {
                cap.edit_text_row(row, |m| set_font(m, &font));
                return;
            }
        }
        if let Some(record) = self.text_controls_record() {
            set_font(record, &font);
        }
    }

    pub fn import_pattern(&mut self, path: &std::path::Path) {
        match self.files.import_image(path) {
            Ok(_) => {
                let count = entries(&self.files.patterns["patterns"]).len();
                self.choose_pattern(count - 1);
            }
            Err(err) => self.status = format!("图案导入失败 · {err}"),
        }
    }

    pub(super) fn load_font(&mut self, path: &std::path::Path) -> Option<usize> {
        match crate::fonts::import(&self.files.dir, path) {
            Ok(id) => {
                self.refresh_fonts();
                self.processing.fonts.iter().position(|(key, _)| *key == id)
            }
            Err(err) => {
                self.status = format!("字体导入失败 · {err}");
                None
            }
        }
    }

    pub(super) fn refresh_fonts(&mut self) {
        match crate::fonts::titles_in(&self.files.dir) {
            Ok(fonts) => self.processing.fonts = fonts,
            Err(err) => self.status = format!("字体库读取失败 · {err}"),
        }
    }

    pub(super) fn available_effects(&self) -> Vec<(&'static str, &'static str)> {
        let mut choices = EFFECTS.to_vec();
        let mut any = false;
        let mut include = |style: &Value| {
            any = true;
            let material = text(style, "base_material", text(style, "material", "opaque"));
            choices.retain(|&(_, code)| {
                code == "print"
                    || match material {
                        "metal" => matches!(
                            code,
                            "metal_blue" | "metal_hammer" | "metal_anodized" | "electro_etch"
                        ),
                        "wood" => matches!(code, "wood_carve" | "electro_etch"),
                        "stone" | "ceramic" => code == "wood_carve",
                        _ => false,
                    }
            });
        };
        for item in &self.processing.pattern_tray.items {
            if item.selected {
                include(&item.cap.style);
            }
        }
        if !any {
            choices.truncate(1);
        }
        if self.processing.tool == Tool::Pattern {
            choices.extend_from_slice(super::IMAGE_EFFECTS);
        }
        choices
    }

    pub(super) fn set_effect(&mut self, index: usize) {
        let Some(&(_, effect)) = self.available_effects().get(index) else {
            return;
        };
        self.processing.effect = effect;
        if self.processing.tool == Tool::Effects {
            return;
        }
        self.apply_layer_effect();
    }

    pub(super) fn apply_surface(&mut self) {
        let effect = self.processing.effect;
        if !self
            .available_effects()
            .iter()
            .any(|&(_, code)| code == effect)
        {
            self.status = "所选材质不支持这项工艺。".into();
            return;
        }
        let seed = if effect == "print" {
            None
        } else {
            let mut seed = fastrand::u32(..);
            while self.processing.pattern_tray.items.iter().any(|item| {
                item.selected
                    && item.cap.style["surface_finish"]["seed"].as_u64() == Some(u64::from(seed))
            }) {
                seed = fastrand::u32(..);
            }
            Some(seed)
        };
        for item in self
            .processing
            .pattern_tray
            .items
            .iter_mut()
            .filter(|i| i.selected)
        {
            let cap = &mut item.cap;
            if let Some(seed) = seed {
                cap.style["surface_finish"] = json!({"effect":effect,"seed":seed});
            } else if cap
                .style
                .as_object_mut()
                .unwrap()
                .remove("surface_finish")
                .is_none()
            {
                continue;
            }
            cap.style
                .as_object_mut()
                .unwrap()
                .remove("workbench_reuse_id");
            cap.edited = true;
        }
        self.processing.spray_snapshot = None;
    }

    fn apply_layer_effect(&mut self) {
        let effect = self.processing.effect;
        if self.held_tool() == Some(Tool::Pattern) {
            return;
        }
        let index = self.processing.layer[1];
        let current = if let Some(cap) = self.processing.pattern_cap() {
            entries(&cap.style["stamps"]).get(index)
        } else {
            self.processing.shared_layers().get(index).copied()
        };
        let Some(id) = current.and_then(|r| r["pattern_id"].as_str()) else {
            return;
        };
        let pattern = if id.starts_with("print://") {
            json!({ "id": id, "image_path": id })
        } else if let Some(pattern) = entries(&self.files.patterns["patterns"])
            .iter()
            .find(|p| p["id"] == id)
        {
            pattern.clone()
        } else {
            self.status = "未找到这一层的原图。".into();
            return;
        };
        let Some(pattern) = self.pattern_for_effect(pattern) else {
            return;
        };
        self.processing.edit_pattern_tray_layers(|record| {
            ProcessingStation::apply_effect(record, &pattern, effect);
        });
    }

    pub(super) fn pattern_for_effect(&mut self, pattern: Value) -> Option<Value> {
        if !self
            .available_effects()
            .iter()
            .any(|&(_, code)| code == self.processing.effect)
        {
            self.processing.effect = "print";
            self.status = "所选键帽不支持这项工艺，请重新选择后落印。".into();
            return None;
        }
        if self.processing.effect == "print" {
            return Some(pattern);
        }
        match self
            .files
            .process_pattern(pattern, self.processing.effect)
        {
            Ok(value) => Some(value),
            Err(error) => {
                self.status = format!("生成工艺图案失败 · {error}");
                None
            }
        }
    }

    pub(super) fn choose_pattern(&mut self, index: usize) {
        let Some(pattern) = entries(&self.files.patterns["patterns"])
            .get(index)
            .cloned()
        else {
            return;
        };
        self.processing.pattern = Some(pattern);
        self.choose_tray_pattern();
    }

    pub(super) fn fit_image(pattern: &Value, w: f32, h: f32, zoom: f32) -> (f32, f32) {
        let rw = number(pattern, "width", 1.).max(1.);
        let rh = number(pattern, "height", 1.).max(1.);
        let fit = (w / rw).max(h / rh) * zoom;
        (rw * fit, rh * fit)
    }

    pub fn nudge(&mut self, direction: Direction) {
        if self.held_tool() == Some(Tool::Text)
            && self
                .processing
                .pattern_cap()
                .is_none_or(|cap| entries(&cap.style["text_layers"]).is_empty())
        {
            return;
        }
        self.processing
            .nudge(direction, self.held_tool() != Some(Tool::Pattern));
    }

    pub fn adjust(&mut self, field: Adjustment, value: f32) {
        if self.processing.tool == Tool::Color {
            match field {
                Adjustment::SprayRadius => self.processing.spray_radius = value.clamp(6., 48.),
                Adjustment::SpraySoftness => self.processing.spray_softness = value.clamp(0.05, 1.),
                Adjustment::SprayFlow => self.processing.spray_flow = value.clamp(0.1, 1.),
                Adjustment::SpraySaturation => {
                    self.processing.spray_saturation = value.clamp(0., 2.)
                }
                Adjustment::SprayOpacity => self.processing.spray_opacity = value.clamp(0.05, 1.),
                _ => {}
            }
            return;
        }
        if self.held_tool() == Some(Tool::Text) {
            let record = self.processing.text_tool_draft_mut();
            match field {
                Adjustment::FontSize => record["font_size"] = json!(value.round() as i32),
                Adjustment::Rotation => record["rotation"] = json!(value.to_radians()),
                Adjustment::Opacity => record["opacity"] = json!(value),
                _ => {}
            }
            return;
        }
        if self.processing.tool == Tool::Text {
            self.processing.text_draft = None;
        }
        self.processing
            .adjust(field, value, self.held_tool() != Some(Tool::Pattern));
    }

    pub(super) fn set_spray_mode(&mut self, index: usize) {
        self.stop_tool_press();
        if let Some(&mode) = SprayMode::ALL.get(index) {
            if mode != self.processing.spray_mode {
                self.processing.highlight_layer = false;
            }
            if mode == SprayMode::Dye {
                self.hand.tool = None;
                self.processing.spray_layer_selected = false;
            }
            self.processing.spray_mode = mode;
            self.processing.edit_end = false;
        }
    }

    pub(super) fn revert_tool_edits(&mut self) {
        match self.processing.tool {
            Tool::Color => {
                self.stop_tool_press();
                let snapshot = self.processing.spray_snapshot.take();
                if let Some(cap) = self.processing.pattern_cap_mut() {
                    if let Some(snapshot) = snapshot.filter(|s| !s.is_null()) {
                        cap.style["spray"] = snapshot;
                        cap.edited = true;
                    } else if cap
                        .style
                        .as_object_mut()
                        .and_then(|o| o.remove("spray"))
                        .is_some()
                    {
                        cap.edited = true;
                    }
                }
            }
            Tool::Pattern => {
                self.processing.pattern_scale = 1.;
                self.processing.pattern_rotation = 0.;
                self.processing.pattern_opacity = 1.;
                self.processing.pattern_offset = (0., 0.);
                if self.held_tool() != Some(Tool::Pattern) {
                    self.processing.edit_pattern_tray_layers(|record| {
                        record["scale"] = json!(1.);
                        record["rotation"] = json!(0.);
                        record["opacity"] = json!(1.);
                    });
                }
            }
            Tool::Text | Tool::Material | Tool::Effects => {}
        }
    }

    pub(super) fn set_cap_flat(&mut self, flat: bool) {
        let profile = if flat { "flat" } else { "standard" };
        for item in &mut self.processing.pattern_tray.items {
            if item.selected {
                item.cap.style["profile"] = json!(profile);
                item.cap.edited = true;
                item.cap
                    .style
                    .as_object_mut()
                    .unwrap()
                    .remove("workbench_reuse_id");
            }
        }
    }

    pub(super) fn change_color(&mut self, body: bool, color: &str) {
        let color = color.trim().trim_start_matches('#');
        if !matches!(color.len(), 3 | 6 | 8) || !color.bytes().all(|c| c.is_ascii_hexdigit()) {
            self.status = "颜色需使用十六进制，例如 #A78463。".into();
            return;
        }
        let color = format!("#{color}");
        if self.processing.tool == Tool::Color {
            if self.processing.spray_mode == SprayMode::Dye {
                let index = self.processing.layer[0];
                if let Some(cap) = self.processing.pattern_cap_mut()
                    && let Some(&row) = cap.text_rows().get(index)
                {
                    let prefix = if row == TextRow::Legend { "text_" } else { "" };
                    cap.edit_text_row(row, |r| {
                        r[format!("{prefix}color")] = json!(color);
                        r[format!("{prefix}primary_color")] = json!(color);
                        r[format!("{prefix}color_mix")] = json!(0.);
                        r.as_object_mut()
                            .unwrap()
                            .remove(&format!("{prefix}gradient_stops"));
                    });
                }
            } else if self.processing.spray_mode == SprayMode::Gradient && self.processing.edit_end
            {
                self.processing.gradient_end = color;
            } else {
                self.processing.spray_color = Some(color);
            }
            return;
        }
        if body && self.processing.tool == Tool::Material {
            if self.held_tool() == Some(Tool::Material) {
                if let Some(sample) = self.processing.material_sample.as_mut() {
                    sample.1 = Some(color);
                }
                return;
            }
            for item in self
                .processing
                .pattern_tray
                .items
                .iter_mut()
                .filter(|i| i.selected)
            {
                item.cap.style["color"] = json!(color);
                item.cap
                    .style
                    .as_object_mut()
                    .unwrap()
                    .remove("workbench_reuse_id");
                item.cap.edited = true;
            }
            return;
        }
        if !body && self.held_tool() == Some(Tool::Text) {
            self.processing.text_tool_draft_mut()["color"] = json!(color);
            return;
        }
        if !body && self.processing.tool == Tool::Text {
            self.processing.text_draft = None;
        }
        let layer = self.processing.layer[0];
        let Some(cap) = self.processing.pattern_cap_mut() else {
            return;
        };
        if body {
            cap.style["color"] = json!(color);
        } else {
            cap.style["text_color"] = json!(color);
            if let Some(record) = cap.style["text_layers"]
                .as_array_mut()
                .and_then(|layers| layers.get_mut(layer))
            {
                record["color"] = json!(color);
                record["primary_color"] = json!(color);
                record.as_object_mut().unwrap().remove("gradient_stops");
            }
        }
        cap.edited = true;
        cap.style
            .as_object_mut()
            .unwrap()
            .remove("workbench_reuse_id");
    }

    pub(super) fn finishes(&self) -> impl Iterator<Item = (&str, &str, Option<&'static str>)> {
        self.profile
            .materials()
            .iter()
            .filter(|m| !matches!(text(m, "id", ""), "custom" | "icon" | "special"))
            .map(|m| {
                let id = text(m, "id", "opaque");
                let title = match id {
                    "ice" => "水晶",
                    "frosted" => "磨砂",
                    _ => text(m, "title", ""),
                };
                (id, title, None)
            })
            .chain([
                ("special", "果冻", Some("jelly")),
                ("special", "毛线", Some("yarn")),
                ("special", "蕾丝", Some("lace")),
            ])
    }

    pub(super) fn choose_material(&mut self, index: usize) {
        if self.held_tool() == Some(Tool::Material) {
            if let Some(sample) = self.processing.material_sample.as_mut() {
                sample.0 = index;
            }
        } else {
            self.change_material(index);
        }
    }

    pub(super) fn change_material(&mut self, index: usize) {
        let Some((material, _, kind)) = self.finishes().nth(index) else {
            return;
        };
        let material = material.to_owned();
        let apply_to = |cap: &mut Cap| {
            if text(
                &cap.style,
                "base_material",
                text(&cap.style, "material", "opaque"),
            ) != material
            {
                cap.style.as_object_mut().unwrap().remove("surface_finish");
            }
            cap.style["material"] = json!(material);
            cap.style["base_material"] = json!(material);
            let fields = cap.style.as_object_mut().unwrap();
            if let Some(kind) = kind {
                fields.insert("special_kind".into(), json!(kind));
            } else {
                fields.remove("special_kind");
            }
            if material == "ice" {
                fields.insert("visual_material".into(), json!("transparent_crystal"));
                fields.entry("body_alpha").or_insert(json!(0.24));
                fields.entry("edge_alpha").or_insert(json!(0.76));
            } else {
                for field in [
                    "visual_material",
                    "body_alpha",
                    "edge_alpha",
                    "fog_amount",
                    "highlight_amount",
                    "tint_strength",
                ] {
                    fields.remove(field);
                }
            }
            fields.remove("workbench_reuse_id");
            cap.edited = true;
        };
        for item in self
            .processing
            .pattern_tray
            .items
            .iter_mut()
            .filter(|i| i.selected)
        {
            apply_to(&mut item.cap);
            let material = keycap_spec::Material::from(&item.cap.style).physics();
            if material.kind != keycap_spec::SpecialKind::Yarn || material.kind != item.material.kind {
                item.deformation = Default::default();
            }
            item.material = material;
        }
        self.processing.spray_snapshot = None;
    }
}

#[derive(Clone)]
pub(super) struct ProcessingStation {
    pub(super) material_sample: Option<(usize, Option<String>)>,
    pub(super) tool: Tool,
    pub(super) text_draft: Option<Value>,
    pub(super) spray_color: Option<String>,
    pub(super) spray: Option<SprayStroke>,
    pub(super) spray_mode: SprayMode,
    pub(super) gradient_end: String,
    pub(super) edit_end: bool,
    pub(super) spray_radius: f32,
    pub(super) spray_softness: f32,
    pub(super) spray_flow: f32,
    pub(super) spray_saturation: f32,
    pub(super) spray_opacity: f32,
    pub(super) spray_snapshot: Option<Value>,
    pub(super) spray_layer_selected: bool,
    pub(super) highlight_layer: bool,
    pub(super) layer: [usize; 2],
    pub(super) pattern: Option<Value>,
    pub(super) pattern_tray: PatternTray,
    pub(super) pattern_scale: f32,
    pub(super) pattern_rotation: f32,
    pub(super) pattern_opacity: f32,
    pub(super) pattern_offset: (f32, f32),
    pub(super) effect: &'static str,
    pub(super) fonts: Vec<(String, String)>,
}

impl Default for ProcessingStation {
    fn default() -> Self {
        Self {
            material_sample: None,
            tool: Tool::Text,
            text_draft: None,
            spray_color: None,
            spray: None,
            spray_mode: SprayMode::Paint,
            gradient_end: GRADIENT_END.into(),
            edit_end: false,
            spray_radius: 24.,
            spray_softness: 0.65,
            spray_flow: 0.80,
            spray_saturation: 1.0,
            spray_opacity: 1.0,
            spray_snapshot: None,
            spray_layer_selected: false,
            highlight_layer: false,
            layer: [0, 0],
            pattern: None,
            pattern_tray: PatternTray::default(),
            pattern_scale: 1.,
            pattern_rotation: 0.,
            pattern_opacity: 1.,
            pattern_offset: (0., 0.),
            effect: "print",
            fonts: vec![],
        }
    }
}

impl ProcessingStation {
    pub(super) fn text_tool_draft(&self) -> Option<&Value> {
        self.text_draft.as_ref()
    }

    pub(super) fn text_tool_draft_mut(&mut self) -> &mut Value {
        if self.text_draft.is_none() {
            self.text_draft = Some(self.new_text_draft());
        }
        self.text_draft.as_mut().unwrap()
    }

    pub(super) fn new_text_draft(&self) -> Value {
        let Some(cap) = self.pattern_cap() else {
            return json!({"text": ""});
        };
        let selected = cap
            .text_rows()
            .get(self.layer[0])
            .copied()
            .filter(|r| *r != TextRow::Legend)
            .map(|r| cap.text_record(r));
        if let Some(layer) = selected.filter(|layer| {
            layer.is_object() && (cap.style["font_mode"] != "unique" || layer["placement"] == "cap")
        }) {
            return layer.clone();
        }
        let fallback = if cap.style["blank"] == true {
            ""
        } else {
            &default_text_legend(&cap.legend)
        };
        let font = text(&cap.style, "font_id", text(&cap.style, "font_model", ""));
        json!({"text": text(&cap.style, "font_text", fallback), "font": "默认", "font_id": font,
            "font_model": font, "font_size": number(&cap.style, "font_size", 30.),
            "color": text(&cap.style, "text_color", "#212830"), "rotation": 0, "opacity": 1})
    }

    pub(super) fn layer_key(&self) -> &'static str {
        if matches!(self.tool, Tool::Pattern | Tool::Effects) {
            "stamps"
        } else {
            "text_layers"
        }
    }

    pub(super) fn active_record_mut(&mut self) -> Option<&mut Value> {
        if !matches!(self.tool, Tool::Pattern | Tool::Text) {
            return None;
        }
        let field = self.layer_key();
        let index = self.layer[self.tool.layer_index()];
        let cap = self.pattern_cap_mut()?;
        let records = cap.style.get_mut(field)?.as_array_mut()?;
        records.get(index)?;
        cap.edited = true;
        cap.style
            .as_object_mut()
            .unwrap()
            .remove("workbench_reuse_id");
        cap.style.get_mut(field)?.as_array_mut()?.get_mut(index)
    }

    pub(super) fn add_text(&mut self, content: &str) {
        let Some(cap) = self.pattern_cap_mut() else {
            return;
        };
        let style = &mut cap.style;
        let (w, h) = (86.4 * cap.ratio.max(1.), 86.4 * (1. / cap.ratio).max(1.));
        let color = text(style, "text_color", "#212830").to_owned();
        let old_font = text(style, "font_model", "").to_owned();
        style["font_mode"] = json!("text_layers");
        style["font_text_custom"] = json!(true);
        style["blank"] = json!(false);
        let records = list(&mut style["text_layers"]);
        let idx = records.len();
        records.push(
            json!({"text": content, "font": "默认", "font_id": old_font, "font_model": old_font,
            "font_size": 30, "source_w": w, "source_h": h, "x": w / 2.,
            "y": (h / 2. + idx as f32 * 9.).min(h - 5.), "color": color,
            "opacity": 1., "rotation": 0., "text_group_index": idx,
            "text_group_number": idx + 1, "manual_offset": true}),
        );
        cap.edited = true;
        cap.style
            .as_object_mut()
            .unwrap()
            .remove("workbench_reuse_id");
        self.layer[0] = idx;
    }

    pub(super) fn ensure_text(&mut self) {
        let Some(cap) = self.pattern_cap() else {
            return;
        };
        if !matches!(
            cap.text_rows().get(self.layer[0]),
            Some(TextRow::Legend) | None
        ) {
            return;
        }
        let initial = text(&cap.style, "font_text", "");
        let default_legend = default_text_legend(&cap.legend);
        let initial = if initial.is_empty() {
            default_legend.as_str()
        } else {
            initial
        }
        .to_owned();
        let original = &cap.style;
        let mut fields = serde_json::Map::new();
        for name in [
            "primary_color",
            "secondary_color",
            "color_mix",
            "saturation",
            "opacity",
            "gradient_angle",
            "gradient_stops",
        ] {
            if let Some(value) = original.get(format!("text_{name}")) {
                fields.insert(name.to_owned(), value.clone());
            }
        }
        for name in ["font_size", "font_effect", "font_model", "font_id", "font"] {
            if let Some(value) = original.get(name) {
                fields.insert(name.to_owned(), value.clone());
            }
        }
        if !text(original, "font_text", "").is_empty() {
            for (name, default) in [("source_w", 74.), ("source_h", 74.), ("x", 37.), ("y", 37.)] {
                fields.insert(
                    name.to_owned(),
                    json!(number(original, &format!("font_{name}"), default)),
                );
            }
        }
        self.add_text(&initial);
        if let Some(record) = self.active_record_mut() {
            record.as_object_mut().unwrap().extend(fields);
        }
    }

    pub(super) fn move_layer(&mut self, delta: i32, in_tray: bool) {
        if in_tray
            && matches!(self.tool, Tool::Pattern | Tool::Effects)
            && self.pattern_cap().is_none()
        {
            return self.change_shared_layers(Some(delta));
        }
        if self.tool == Tool::Color && self.spray_layer_selected {
            return;
        }
        let slot_idx = if self.tool == Tool::Color {
            0
        } else {
            self.tool.layer_index()
        };
        let index = self.layer[slot_idx];
        let field = if self.tool == Tool::Color {
            "text_layers"
        } else {
            self.layer_key()
        };
        let cap = self.pattern_cap_mut();
        if let Some(cap) = cap {
            let next = index as i32 + delta;
            if field == "text_layers" {
                let rows = cap.text_rows();
                if let Some(TextRow::Group(_)) = rows.get(index) {
                    if !matches!(rows.get(next as usize), Some(TextRow::Group(_))) {
                        return;
                    }
                    let mut order = rows;
                    let moved = order.remove(index);
                    order.insert(next as usize, moved);
                    let key = mark_key(&cap.style);
                    list(&mut cap.style[key]).sort_by_key(|m| {
                        order.iter().position(|r| *r == TextRow::Group(group_id(m)))
                    });
                    cap.edited = true;
                    cap.style
                        .as_object_mut()
                        .unwrap()
                        .remove("workbench_reuse_id");
                    self.layer[0] = next as usize;
                    return;
                }
            }
            let records = list(&mut cap.style[field]);
            if index < records.len() && (0..records.len() as i32).contains(&next) {
                let moved = records.remove(index);
                records.insert(next as usize, moved);
                if in_tray {
                    for (i, record) in records
                        .iter_mut()
                        .enumerate()
                        .filter(|(_, r)| r.is_object())
                    {
                        record["layer_order"] = json!(i);
                    }
                }
                cap.edited = true;
                cap.style
                    .as_object_mut()
                    .unwrap()
                    .remove("workbench_reuse_id");
                self.layer[slot_idx] = next as usize;
            }
        }
    }

    pub(super) fn delete_layer(&mut self) {
        if matches!(self.tool, Tool::Pattern | Tool::Effects) && self.pattern_cap().is_none() {
            return self.change_shared_layers(None);
        }
        if self.tool == Tool::Color && self.spray_layer_selected {
            if let Some(cap) = self.pattern_cap_mut() {
                cap.style.as_object_mut().unwrap().remove("spray");
                cap.style
                    .as_object_mut()
                    .unwrap()
                    .remove("workbench_reuse_id");
                cap.edited = true;
            }
            self.spray_layer_selected = false;
            return;
        }
        let slot_idx = if self.tool == Tool::Color {
            0
        } else {
            self.tool.layer_index()
        };
        let field = if self.tool == Tool::Color {
            "text_layers"
        } else {
            self.layer_key()
        };
        let index = self.layer[slot_idx];
        let cap = self.pattern_cap_mut();
        if let Some(cap) = cap {
            if field == "text_layers" {
                if let Some(&row) = cap.text_rows().get(index) {
                    cap.remove_text_row(row);
                    self.layer[0] = index.saturating_sub(1);
                    self.highlight_layer = false;
                }
                return;
            }
            let records = list(&mut cap.style[field]);
            if index < records.len() {
                records.remove(index);
                cap.edited = true;
                cap.style
                    .as_object_mut()
                    .unwrap()
                    .remove("workbench_reuse_id");
                self.layer[slot_idx] = index.saturating_sub(1);
            }
        }
    }

    pub(super) fn apply_effect(record: &mut Value, pattern: &Value, effect: &str) {
        let original = text(pattern, "image_path", "");
        let edge = if effect == "print" {
            ""
        } else {
            text(pattern, "edge_path", "")
        };
        record["image_path"] = json!(if edge.is_empty() { original } else { edge });
        record["original_path"] = json!(original);
        record["edge_path"] = json!(edge);
        record["source_mode"] = json!(if effect == "print" {
            "original"
        } else {
            "effect"
        });
        record["use_original"] = json!(effect == "print");
        record["effect"] = json!(effect);
        // The cached texture already contains the full process colour.
        record["color"] = json!("#ffffff");
        record["primary_color"] = json!("#ffffff");
    }

    pub(super) fn pattern_record(
        &self,
        pattern: &Value,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        image_w: f32,
        image_h: f32,
    ) -> Value {
        let mut record = json!({
            "stamp_type": "pattern_image", "pattern_id": pattern["id"], "title": pattern["title"],
            "x": x, "y": y, "source_w": w, "source_h": h,
            "display_w": image_w, "display_h": image_h, "scale": self.pattern_scale,
            "rotation": self.pattern_rotation.to_radians(), "opacity": self.pattern_opacity,
            "texture_w": number(pattern, "width", 1.), "texture_h": number(pattern, "height", 1.),
            "color": "#7086b4", "primary_color": "#7086b4", "secondary_color": "#293048",
            "layer_uid": new_id("pattern_layer")
        });
        Self::apply_effect(&mut record, pattern, self.effect);
        record
    }

    pub(super) fn nudge(&mut self, direction: Direction, edit_placed: bool) {
        let (x, y) = match direction {
            Direction::Left => (-2., 0.),
            Direction::Up => (0., -2.),
            Direction::Down => (0., 2.),
            Direction::Right => (2., 0.),
        };
        if self.tool == Tool::Pattern {
            self.pattern_offset.0 += x;
            self.pattern_offset.1 += y;
            if edit_placed {
                self.edit_pattern_tray_layers(|record| {
                    record["x"] = json!(number(record, "x", 43.2) + x);
                    record["y"] = json!(number(record, "y", 43.2) + y);
                    record["manual_offset"] = json!(true);
                });
            }
        } else {
            if self.tool == Tool::Text {
                self.ensure_text();
            }
            if let Some(layer) = self.active_record_mut() {
                layer["x"] = json!(number(layer, "x", 43.2) + x);
                layer["y"] = json!(number(layer, "y", 43.2) + y);
                layer["manual_offset"] = json!(true);
            }
        }
    }

    pub(super) fn adjust(&mut self, field: Adjustment, value: f32, edit_placed: bool) {
        if self.tool == Tool::Pattern {
            match field {
                Adjustment::Scale => self.pattern_scale = value,
                Adjustment::Rotation => self.pattern_rotation = value,
                Adjustment::Opacity => self.pattern_opacity = value,
                _ => {}
            }
            if edit_placed {
                self.edit_pattern_tray_layers(|record| match field {
                    Adjustment::Rotation => record["rotation"] = json!(value.to_radians()),
                    Adjustment::Opacity => record["opacity"] = json!(value),
                    Adjustment::Scale => {
                        let relative =
                            value.clamp(0.25, 4.) / number(record, "scale", 1.).clamp(0.25, 4.);
                        record["display_w"] = json!(number(record, "display_w", 86.4) * relative);
                        record["display_h"] = json!(number(record, "display_h", 86.4) * relative);
                        record["scale"] = json!(value);
                    }
                    _ => {}
                });
            }
            return;
        }
        if self.tool == Tool::Text {
            self.ensure_text();
        }
        if let Some(record) = self.active_record_mut() {
            match field {
                Adjustment::FontSize => record["font_size"] = json!(value.round() as i32),
                Adjustment::Rotation => record["rotation"] = json!(value.to_radians()),
                Adjustment::Opacity => record["opacity"] = json!(value),
                Adjustment::Scale => {
                    let relative = value / number(record, "scale", 1.).max(0.01);
                    record["display_w"] = json!(number(record, "display_w", 86.4) * relative);
                    record["display_h"] = json!(number(record, "display_h", 86.4) * relative);
                    record["scale"] = json!(value);
                }
                _ => {}
            }
        }
    }
}
