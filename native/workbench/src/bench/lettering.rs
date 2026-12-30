use super::{
    Bench, Cap, default_text_legend,
    craft::ProcessingStation,
    entries,
    layers::{TextRow, group_id, group_ids, mark_key, marks, set_font},
    list, number, text,
};
use crate::{PointerAction, Tool};
use serde_json::{Value, json};
use std::f32::consts::{FRAC_PI_2, TAU};

#[derive(Clone, Debug, PartialEq)]
pub struct LetteringState {
    pub group: i32,
    pub arrangement: i32,
    pub tokens: String,
    pub primary: String,
    pub secondary: String,
    pub mix: f32,
    pub saturation: f32,
    pub opacity: f32,
    pub gradient_angle: i32,
    pub rotation: i32,
    pub group_rotation: i32,
    pub font_size: i32,
    pub hollow: bool,
    pub error: String,
    pub editing_layer: bool,
    pub offset_x: f32,
    pub offset_y: f32,
    pub dirty: bool,
    pub pending: bool,
}

impl Default for LetteringState {
    fn default() -> Self {
        Self {
            group: 0,
            arrangement: 0,
            tokens: String::new(),
            primary: "#db2e21".into(),
            secondary: "#1457eb".into(),
            mix: 0.0,
            saturation: 1.0,
            opacity: 1.0,
            gradient_angle: 0,
            rotation: 0,
            group_rotation: 0,
            font_size: 30,
            hollow: false,
            error: String::new(),
            editing_layer: true,
            offset_x: 0.0,
            offset_y: 0.0,
            dirty: false,
            pending: false,
        }
    }
}

impl LetteringState {
    pub fn edit(&mut self) {
        self.pending = true;
        self.dirty = true;
    }

    pub fn move_by(&mut self, dx: f32, dy: f32) {
        self.offset_x += dx;
        self.offset_y += dy;
        self.edit();
    }

    pub fn reset(&mut self) {
        self.pending = false;
        self.dirty = false;
        self.group = 0;
        self.editing_layer = true;
        self.error.clear();
    }
}

fn rgb(value: &str) -> Option<[f32; 3]> {
    let digits = value.trim().trim_start_matches('#');
    if !digits.is_ascii() || !matches!(digits.len(), 3 | 6 | 8) {
        return None;
    }
    let mut out = [0.; 3];
    for (i, c) in out.iter_mut().enumerate() {
        let byte = if digits.len() == 3 {
            u8::from_str_radix(&digits[i..i + 1], 16).ok()? * 17
        } else {
            u8::from_str_radix(&digits[2 * i..2 * i + 2], 16).ok()?
        };
        *c = byte as f32 / 255.;
    }
    Some(out)
}

struct Ink {
    a: [f32; 3],
    b: [f32; 3],
    mix: f32,
    saturation: f32,
    angle: f32,
    opacity: f32,
}

impl Ink {
    fn at(&self, x: f32, y: f32, w: f32, h: f32) -> String {
        let (sin, cos) = self.angle.to_radians().sin_cos();
        let pos = (0.5 + ((x - w / 2.) * cos + (y - h / 2.) * sin) / (w.hypot(h) / 2.).max(1.))
            .clamp(0., 1.);
        self.stop(pos)
    }

    fn stop(&self, pos: f32) -> String {
        let t = self.mix + (2. * pos - 1.) * self.mix.min(1. - self.mix);
        let mut channels = [0.; 3];
        for (i, c) in channels.iter_mut().enumerate() {
            *c = self.a[i] + (self.b[i] - self.a[i]) * t;
        }
        let peak = channels.iter().copied().fold(0., f32::max);
        let low = channels.iter().copied().fold(1., f32::min);
        let factor = if peak > low {
            self.saturation.min(peak / (peak - low))
        } else {
            0.
        };
        let [r, g, b] = channels.map(|c| {
            ((peak - (peak - c) * factor) * 255.)
                .round()
                .clamp(0., 255.) as u8
        });
        format!("#{r:02x}{g:02x}{b:02x}")
    }
}

fn position(
    rng: &mut fastrand::Rng,
    mode: &str,
    i: usize,
    count: usize,
    w: f32,
    h: f32,
    rot: f32,
) -> (f32, f32, f32) {
    match mode {
        "ring" => {
            let angle = TAU * i as f32 / count as f32;
            let radius = w.min(h) * 0.32;
            (
                w / 2. + angle.cos() * radius,
                h / 2. + angle.sin() * radius,
                angle + FRAC_PI_2 + rot,
            )
        }
        "random" => (
            12. + rng.f32() * (w - 24.).max(0.),
            12. + rng.f32() * (h - 24.).max(0.),
            rot + (rng.f32() - 0.5) * 1.1,
        ),
        _ => (
            w / 2. + (i as f32 / (count - 1).max(1) as f32 - 0.5) * (w - 18.).min(62.),
            h / 2.,
            rot,
        ),
    }
}

// Prior versions called glyph tilt "group rotation" for lines and scatter.
// For rings the old angle was already the phase of the whole arrangement.
fn rotations(m: &Value) -> (f32, f32) {
    let angle = number(m, "sequence_group_rotation", 0.);
    if m["sequence_glyph_rotation"].is_number() {
        (number(m, "sequence_glyph_rotation", 0.), angle)
    } else if m["arrangement_mode"] == "ring" {
        (0., angle)
    } else {
        (angle, 0.)
    }
}

fn token_for(mark: &Value) -> &str {
    match mark["text_logic"].as_str() {
        Some("upper") => "{A}",
        Some("lower") => "{a}",
        Some("symbol") => "{!}",
        _ => text(mark, "text", ""),
    }
}

fn token_logic(token: &str) -> Option<&'static str> {
    match token {
        "{A}" => Some("upper"),
        "{a}" => Some("lower"),
        "{!}" => Some("symbol"),
        _ => None,
    }
}

fn selected_group(cap: &Cap, layer: usize) -> usize {
    match cap.text_rows().get(layer) {
        Some(TextRow::Group(_)) => layer + 1 - entries(&cap.style["text_layers"]).len(),
        _ => 0,
    }
}

fn load_controls(
    bridge: &mut LetteringState,
    cap: &Cap,
    layer: usize,
    pick: usize,
    pending: Option<&Value>,
) {
    let style = &cap.style;
    let ids = group_ids(style);
    let pick = pick.min(ids.len());
    bridge.group = pick as i32;
    let selected: Vec<_> = marks(style)
        .iter()
        .filter(|r| pick > 0 && group_id(r) == ids[pick - 1])
        .collect();
    let base = selected
        .first()
        .copied()
        .or(pending)
        .or_else(|| match cap.text_rows().get(layer) {
            Some(TextRow::Text(i)) => Some(&style["text_layers"][*i]),
            _ => None,
        });
    let default_legend = base.is_none();
    let base = base.unwrap_or(style);
    let mode = text(base, "arrangement_mode", "line");
    bridge.arrangement = match mode {
        "ring" => 1,
        "random" => 2,
        _ => 0,
    };
    let default_legend_text = default_text_legend(&cap.legend);
    let tokens = if default_legend {
        text(style, "font_text", &default_legend_text).to_owned()
    } else if let Some(tokens) = base["arrangement_tokens"].as_str() {
        tokens.to_owned()
    } else if selected.is_empty() {
        token_for(base).to_owned()
    } else {
        let tokens: Vec<_> = selected.iter().map(|m| token_for(m)).collect();
        let period = (1..=tokens.len().min(10))
            .find(|n| tokens.iter().enumerate().all(|(i, t)| *t == tokens[i % n]))
            .unwrap_or(tokens.len().min(10));
        tokens[..period].join(" ")
    };
    bridge.tokens = if tokens.is_empty() {
        cap.legend.clone()
    } else {
        tokens
    };
    let size = number(base, "font_size", 30.).round() as i32;
    bridge.font_size = size;
    let (glyph, group) = if selected.is_empty() {
        (number(base, "rotation", 0.).to_degrees(), 0.)
    } else {
        rotations(base)
    };
    bridge.rotation = glyph.round() as i32;
    bridge.group_rotation = group.round() as i32;
    bridge.offset_x = number(base, "arrangement_offset_x", 0.);
    bridge.offset_y = number(base, "arrangement_offset_y", 0.);
    bridge.hollow = base["font_effect"] == "hollow";
    let original = text(
        style,
        "text_primary_color",
        text(style, "text_color", "#111111"),
    );
    let primary = if default_legend {
        original
    } else {
        text(base, "primary_color", text(base, "color", original))
    };
    bridge.primary = primary.into();
    bridge.secondary = text(
        base,
        "secondary_color",
        text(style, "text_secondary_color", "#1457eb"),
    )
    .into();
    bridge.mix = number(base, "color_mix", number(style, "text_color_mix", 0.));
    bridge.saturation = number(base, "saturation", number(style, "text_saturation", 1.));
    bridge.opacity = number(base, "opacity", number(style, "text_opacity", 1.));
    bridge.gradient_angle = number(
        base,
        "gradient_angle",
        number(style, "text_gradient_angle", 0.),
    )
    .round() as i32;
    bridge.error.clear();
    bridge.pending = false;
    bridge.dirty = false;
}

fn write_marks(style: &mut Value, records: Vec<Value>) {
    let migrated_type_marks = mark_key(style) == "type_marks";
    style["arrange_marks"] = Value::Array(records);
    if migrated_type_marks || style["font_mode"] == "multi" {
        style.as_object_mut().unwrap().remove("type_marks");
    }
}

fn ink_from(bridge: &LetteringState) -> Result<Ink, &'static str> {
    let ink = Ink {
        a: rgb(&bridge.primary).ok_or("主色需要十六进制颜色，例如 #db2e21。")?,
        b: rgb(&bridge.secondary).ok_or("次色需要十六进制颜色，例如 #1457eb。")?,
        mix: bridge.mix,
        saturation: bridge.saturation,
        angle: bridge.gradient_angle as f32,
        opacity: bridge.opacity,
    };
    Ok(ink)
}

impl Bench {
    pub fn import_font(&mut self, path: &std::path::Path) {
        // The new font moves the ones after it. Drafts refer to them by place.
        let kept = self.typeset_stash.as_ref().and_then(|d| d.font);
        let kept = kept.and_then(|i| self.font_choices().get(i)).map(|f| f.0.clone());
        let loaded = self.load_font(path);
        let kept = kept.and_then(|id| self.font_choices().iter().position(|f| f.0 == id));
        if let Some(draft) = &mut self.typeset_stash {
            draft.font = kept;
        }
        if let Some(index) = loaded {
            if let Some(d) = &mut self.typeset {
                d.font = Some(index);
                d.dirty = true;
            } else {
                self.choose_text_font(index);
            }
        }
    }

    // Sample the last hovered row once per paint, even when several mouse
    // events arrive together. Keep the input draft and history untouched.
    pub(crate) fn preview_font(&mut self, index: Option<usize>) {
        let index = index.filter(|&i| Some(i) != self.font_index);
        if self.hovered_font == index {
            return;
        }
        self.hovered_font = index;
        if self.typeset.is_some() {
            self.preview_typeset();
            return;
        }
        if (index.is_some() || self.lettering.pending)
            && apply(&mut self.lettering.clone(), self, "preview", None).is_ok()
        {
            return;
        }
        self.sync_station_face();
    }

    pub(crate) fn dyeing(&self) -> bool {
        self.processing.tool == Tool::Color && self.processing.spray_mode == super::SprayMode::Dye
    }

    // Only change ink. Re-running the arrangement generator here would
    // change legacy spacing, fonts and random placements while dragging.
    pub(crate) fn flush_dye(&mut self) {
        if !self.dyeing() || !self.lettering.dirty {
            return;
        }
        let bridge = &mut self.lettering;
        bridge.dirty = false;
        bridge.pending = false;
        let ink = match ink_from(bridge) {
            Ok(ink) => ink,
            Err(message) => {
                bridge.error = message.into();
                return;
            }
        };
        bridge.error.clear();
        let primary = bridge.primary.clone();
        let secondary = bridge.secondary.clone();
        let Some(index) = self.layer_index else {
            return;
        };
        let Some(cap) = self.processing.pattern_cap_mut() else {
            return;
        };
        let Some(&row) = cap.text_rows().get(index) else {
            return;
        };
        let prefix = if row == TextRow::Legend { "text_" } else { "" };
        cap.edit_text_row(row, |r| {
            let color = if matches!(row, TextRow::Group(_)) {
                let w = number(r, "source_w", 86.4);
                let h = number(r, "source_h", 86.4);
                ink.at(
                    number(r, "x", w / 2.) - number(r, "arrangement_offset_x", 0.),
                    number(r, "y", h / 2.) - number(r, "arrangement_offset_y", 0.),
                    w,
                    h,
                )
            } else {
                ink.stop(0.5)
            };
            for (name, value) in [
                ("primary_color", json!(primary)),
                ("secondary_color", json!(secondary)),
                ("color", json!(color)),
                ("color_mix", json!(ink.mix)),
                ("saturation", json!(ink.saturation)),
                ("opacity", json!(ink.opacity)),
                ("gradient_angle", json!(ink.angle)),
            ] {
                r[format!("{prefix}{name}")] = value;
            }
            if matches!(row, TextRow::Group(_)) || ink.mix == 0. {
                r.as_object_mut()
                    .unwrap()
                    .remove(&format!("{prefix}gradient_stops"));
            } else {
                r[format!("{prefix}gradient_stops")] = json!([ink.stop(0.), ink.stop(1.)]);
            }
        });
        self.sync_station_face();
    }
}

fn apply(
    bridge: &mut LetteringState,
    bench: &mut Bench,
    action: &str,
    chosen_font: Option<usize>,
) -> Result<(), &'static str> {
    let held = bench.held_tool() == Some(Tool::Text);
    let layer = bench.processing.layer[0];
    let cap = bench
        .processing
        .pattern_cap()
        .ok_or("请先把键帽放入加工位。")?;
    let pending = if held {
        bench.processing.text_tool_draft()
    } else {
        None
    };
    let mut pick = bridge.group.max(0) as usize;
    if action == "cancel" {
        let pick = if held { 0 } else { selected_group(cap, layer) };
        bridge.editing_layer = pick == 0;
        load_controls(bridge, cap, layer, pick, pending);
        bench.sync_station_face();
        return Ok(());
    }
    let ids = group_ids(&cap.style);
    let chosen = pick.checked_sub(1).and_then(|i| ids.get(i)).copied();
    let preview = action == "preview";
    let font = if preview { bench.hovered_font } else { chosen_font };
    let action = if !preview {
        action
    } else if font.is_some() && !bridge.pending && !held {
        "font"
    } else if bridge.editing_layer {
        "layer"
    } else {
        "arrange"
    };
    let draft = bridge.tokens.clone();
    let tokens: Vec<_> = draft.split_whitespace().collect();
    if action == "arrange" && !(1..=10).contains(&tokens.len()) {
        return Err("排列需要 1 到 10 个文字块。");
    }
    if action == "arrange" && chosen.is_none() && ids.len() >= 10 {
        return Err("每颗键帽最多保留 10 个排列组。");
    }
    let effect = if bridge.hollow { "hollow" } else { "normal" };
    let mut draft_station = ProcessingStation {
        layer: bench.processing.layer,
        ..Default::default()
    };
    let bounds = bench.pattern_bounds();
    draft_station
        .pattern_tray
        .insert(cap.clone(), (bounds.x, bounds.y), bounds);
    if matches!(action, "font" | "layer") {
        if held {
            let content = pending
                .cloned()
                .unwrap_or_else(|| draft_station.new_text_draft());
            draft_station.add_text("");
            let record = draft_station.active_record_mut().unwrap();
            record
                .as_object_mut()
                .unwrap()
                .extend(content.as_object().unwrap().clone());
            record["x"] = json!(number(record, "source_w", 86.4) * 0.5);
            record["y"] = json!(number(record, "source_h", 86.4) * 0.5);
            record["placement"] = json!("cap");
        } else {
            draft_station.ensure_text();
        }
    }
    let layer = draft_station.layer[0];
    // A one-glyph text layer is the source for the new arrangement. Keeping
    // both records makes the original glyph stay underneath the ring or
    // random placement. Longer custom text remains an independent layer.
    let replaced_text_layer = if chosen.is_none() {
        draft_station
            .pattern_cap()
            .and_then(|cap| match cap.text_rows().get(layer) {
                Some(TextRow::Text(index))
                    if tokens.len() == 1
                        && text(&cap.style["text_layers"][*index], "text", "")
                            .chars()
                            .count()
                            == 1 =>
                {
                    Some(*index)
                }
                _ => None,
            })
    } else {
        None
    };
    let mut cap = draft_station.pattern_tray.items.pop().unwrap().cap;
    let w = 86.4 * cap.ratio.max(1.);
    let h = 86.4 * (1. / cap.ratio).max(1.);
    let key = cap
        .origin
        .as_ref()
        .map_or(cap.legend.as_str(), |origin| origin.key.as_str());
    let style = &mut cap.style;
    match action {
        // A font-only preview leaves saved positions and rotations intact.
        "font" => {}
        "layer" => {
            let record = list(&mut style["text_layers"])
                .get_mut(layer)
                .ok_or("请选择字层。")?;
            record["rotation"] = json!((bridge.rotation as f32).to_radians());
            record["centered_rotation"] = json!(true);
            record["font_size"] = json!(bridge.font_size);
            record["font_effect"] = json!(effect);
            if let Some(logic) = token_logic(&draft) {
                record["text_logic"] = json!(logic);
                record["text"] = json!(keycap_profile::text_for(key, logic));
            } else {
                record.as_object_mut().unwrap().remove("text_logic");
                record["text"] = json!(draft.as_str());
            }
        }
        "arrange" => {
            let ink = ink_from(bridge)?;
            let mode = match bridge.arrangement {
                1 => "ring",
                2 => "random",
                _ => "line",
            };
            let count = if mode == "line" {
                tokens.len() * 3
            } else {
                (tokens.len() * 4).max(6)
            };
            let rotation = bridge.rotation as f32;
            let group_rotation = bridge.group_rotation as f32;
            let id = chosen.unwrap_or_else(|| ids.iter().max().copied().unwrap_or(0) + 1);
            let previous = marks(style);
            let group: Vec<_> = previous.iter().filter(|m| group_id(m) == id).collect();
            let first = group.first().copied().unwrap_or(&Value::Null);
            let (dx, dy) = (bridge.offset_x, bridge.offset_y);
            let (old_tilt, old_group) = rotations(first);
            let seed = first["arrangement_seed"].as_u64().unwrap_or(id as u64);
            let mut rng = fastrand::Rng::with_seed(seed);
            let font = pending
                .or_else(|| entries(&style["text_layers"]).get(layer))
                .unwrap_or(style);
            let mut records = Vec::with_capacity(count);
            for i in 0..count {
                let token = tokens[i % tokens.len()];
                let (x, y, angle) = position(&mut rng, mode, i, count, w, h, rotation.to_radians());
                let (x, y, angle, turn) = if let Some(old) = group
                    .get(i)
                    .filter(|m| mode == "random" && m["arrangement_mode"] == "random")
                {
                    (
                        number(old, "x", x) - number(old, "arrangement_offset_x", 0.),
                        number(old, "y", y) - number(old, "arrangement_offset_y", 0.),
                        number(old, "rotation", angle) + (rotation - old_tilt).to_radians(),
                        group_rotation - old_group,
                    )
                } else {
                    (x, y, angle, group_rotation)
                };
                let (x, y, angle) = if turn == 0. {
                    (x + dx, y + dy, angle)
                } else {
                    let turn = turn.to_radians();
                    let (sin, cos) = turn.sin_cos();
                    let (u, v) = (x - w / 2., y - h / 2.);
                    (
                        w / 2. + dx + u * cos - v * sin,
                        h / 2. + dy + u * sin + v * cos,
                        angle + turn,
                    )
                };
                let mut mark = group
                    .get(i)
                    .map(|m| (*m).clone())
                    .unwrap_or_else(|| json!({}));
                let fields = json!({"text":token,"font":text(first,"font",text(font,"font","默认")),
                    "font_model":text(first,"font_model",text(font,"font_model","")), "font_size":bridge.font_size,
                    "arrangement_seed":seed,"arrangement_tokens":draft.as_str(),
                    "primary_color":bridge.primary.as_str(),"color_mix":ink.mix,"saturation":ink.saturation,
                    "font_effect":effect,"opacity":ink.opacity,"color":ink.at(x-dx,y-dy,w,h),
                    "secondary_color":bridge.secondary.as_str(),"gradient_angle":ink.angle,"source_w":w,"source_h":h,
                    "x":x,"y":y,"rotation":angle,"sequence_group_id":id,"sequence_group_number":chosen.map_or(ids.len()+1,|_| pick),
                    "sequence_group_rotation":group_rotation,"sequence_glyph_rotation":rotation,"arrangement_mode":mode,"arrangement_offset_x":dx,"arrangement_offset_y":dy});
                mark.as_object_mut()
                    .unwrap()
                    .extend(fields.as_object().unwrap().clone());
                if let Some(logic) = token_logic(token) {
                    mark["text_logic"] = json!(logic);
                    mark["text"] = json!(keycap_profile::text_for(key, logic));
                } else {
                    mark.as_object_mut().unwrap().remove("text_logic");
                }
                records.push(mark);
            }
            let insert = previous
                .iter()
                .position(|m| group_id(m) == id)
                .unwrap_or(previous.len());
            let mut new: Vec<_> = previous
                .iter()
                .filter(|m| group_id(m) != id)
                .cloned()
                .collect();
            new.splice(insert..insert, records);
            write_marks(style, new);
            if let Some(index) = replaced_text_layer {
                list(&mut style["text_layers"]).remove(index);
            }
            if !style["text_layers"]
                .as_array()
                .is_some_and(|a| !a.is_empty())
            {
                style["font_mode"] = json!("arrangement");
            } else {
                style["font_mode"] = json!("text_layers");
            }
            if chosen.is_none() {
                pick = ids.len() + 1;
            }
        }
        _ => return Err("未知的文字操作。"),
    }
    style["blank"] = json!(false);
    let target = if action == "arrange" {
        entries(&style["text_layers"]).len() + pick - 1
    } else {
        layer
    };
    if let Some(font) = font.and_then(|i| bench.font_choices().get(i))
        && let Some(&row) = cap.text_rows().get(target)
    {
        cap.edit_text_row(row, |m| set_font(m, font));
    }
    if preview {
        bench.show_station(cap, target);
    } else if held && action == "layer" {
        bench.processing.text_draft = Some(cap.style["text_layers"][layer].take());
        let saved = bench.processing.pattern_cap().unwrap();
        load_controls(
            bridge,
            saved,
            bench.processing.layer[0],
            0,
            bench.processing.text_tool_draft(),
        );
    } else {
        cap.edited = true;
        cap.style.as_object_mut().unwrap().remove("workbench_reuse_id");
        bench.processing.layer[0] = target;
        bench.processing.text_draft = None;
        bridge.editing_layer = action == "layer";
        load_controls(bridge, &cap, layer, pick, None);
        *bench.processing.pattern_cap_mut().unwrap() = cap;
    }
    Ok(())
}

pub fn request(bridge: &mut LetteringState, bench: &mut Bench, action: &str) -> bool {
    bridge.dirty = false;
    if action == "preview" {
        bridge.pending = true;
    }
    bridge.error.clear();
    match apply(bridge, bench, action, None) {
        Ok(()) => matches!(action, "layer" | "arrange"),
        Err(error) => {
            bench.sync_station_face();
            bridge.error = error.into();
            false
        }
    }
}

pub fn sync(bridge: &mut LetteringState, bench: &mut Bench, new_context: bool) {
    if new_context {
        bridge.reset();
    }
    if bench.processing.tool != Tool::Text && !bench.dyeing() {
        return;
    }
    let Some(cap) = bench.processing.pattern_cap() else {
        return;
    };
    if bridge.pending {
        if let Err(error) = apply(bridge, bench, "preview", None) {
            bridge.error = error.into();
        }
    } else {
        let pending = if bench.held_tool() == Some(Tool::Text) {
            bench.processing.text_tool_draft()
        } else {
            None
        };
        let layer = bench.processing.layer[0];
        let pick = if bench.held_tool() == Some(Tool::Text) {
            0
        } else {
            selected_group(cap, layer)
        };
        bridge.editing_layer = pick == 0;
        load_controls(bridge, cap, layer, pick, pending);
    }
}

pub fn commit(bridge: &mut LetteringState, bench: &mut Bench, font: Option<usize>) -> bool {
    if !bridge.pending {
        if let Some(index) = font {
            bench.index_action(crate::BenchIndexAction::Font, index);
        }
        return true;
    }
    let action = if bridge.editing_layer {
        "layer"
    } else {
        "arrange"
    };
    if let Err(error) = apply(bridge, bench, action, font) {
        bridge.error = error.into();
        return false;
    }
    true
}

pub fn before_pointer(
    bridge: &mut LetteringState,
    bench: &mut Bench,
    kind: PointerAction,
    x: f32,
    y: f32,
) -> (bool, bool) {
    // Returns (allow_pointer, needs_full_sync)
    // A drag from the keyboard or the storage box first reaches the tray
    // on release. Finish the old cap's draft before the drop changes focus.
    let dropping = kind == PointerAction::PrimaryUp && bench.hand.held.is_some();
    if (!dropping
        && !matches!(
            kind,
            PointerAction::PrimaryDown | PointerAction::SecondaryDown
        ))
        || bench.processing.tool != Tool::Text
        || bench.processing.pattern_cap().is_none()
        || !bench.board_state.station_rect().contains(x, y)
    {
        return (true, false);
    }
    if kind == PointerAction::PrimaryDown
        && !bridge.editing_layer
        && bench.held_tool() == Some(Tool::Text)
    {
        let ok = commit(bridge, bench, None);
        return (false, ok);
    }
    (commit(bridge, bench, None), false)
}
