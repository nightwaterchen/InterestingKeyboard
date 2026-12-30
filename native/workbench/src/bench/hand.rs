use super::{
    BenchState, Cap, Hit, LONG_CAP_RATIO, Modal, Origin, Rect, Shortcut, Slot, Tab, Value, json,
    layout, new_id, storage, text,
};
use crate::{Direction, PointerAction, Tool};
use std::collections::HashSet;

impl Cap {
    fn in_copy_mode(&self) -> bool {
        self.home.is_some_and(|slot| slot < super::COPY_SLOTS)
    }

    // The original stays in hand, including its literal text and physical origin.
    // Only the assigned style should resolve its lettering against the target.
    fn copy_style(&self) -> Value {
        let mut style = self.style.clone();
        let fields = style.as_object_mut().unwrap();
        for key in [
            "origin_layout_id", "origin_key_id", "origin_slot_id", "origin_key_legend",
            "origin_key_width_units", "origin_key_height_units", "width_units", "height_units",
            "workbench_reuse_id", "manual_saved", "preview_ratio",
        ] {
            fields.remove(key);
        }
        // As with an edited physical key, copying doesn't add to the custom catalogue.
        style["single_keycap"] = json!(true);
        if style["blank"] != true {
            if !text(&style, "font_text", "").is_empty() {
                style.as_object_mut().unwrap().remove("font_text");
                style["font_text_custom"] = json!(false);
                if text(&style, "font_text_logic", "").is_empty() {
                    style["font_text_logic"] = json!("upper");
                }
            }
            for layer in ["text_layers", "arrange_marks", "type_marks"] {
                if let Some(records) = style.get_mut(layer).and_then(Value::as_array_mut) {
                    for record in records.iter_mut().filter(|r| r.is_object()) {
                        if text(record, "text_logic", "").is_empty() {
                            record["text_logic"] = json!("upper");
                        }
                        let fields = record.as_object_mut().unwrap();
                        fields.remove("text");
                        fields.remove("arrangement_tokens");
                    }
                }
            }
        }
        style
    }
}

impl BenchState {
    pub(super) fn new_cap(&self, mut style: Value, slot: &Slot) -> Cap {
        let ratio = (slot.rect.w / slot.rect.h).clamp(0.45, 7.);
        style["width_units"] = json!(ratio.max(1.));
        style["origin_key_width_units"] = json!(ratio.max(1.));
        style["height_units"] = json!((1. / ratio).max(1.));
        style["origin_key_height_units"] = json!((1. / ratio).max(1.));
        Cap {
            style,
            layout: self.layout.clone(),
            legend: slot.legend.clone(),
            home: None,
            ratio,
            edited: false,
            tag: None,
            origin: Some(Origin {
                slot: slot.id.clone(),
                key: slot.binding.clone(),
            }),
        }
    }

    pub(super) fn suppressed(&self, slot: &Slot) -> bool {
        self.files.library["binding_style_suppressions"][&self.layout][&slot.id] == slot.binding
            || self.files.library["binding_style_suppressions"][&self.layout][&slot.id] == true
    }

    pub(super) fn style_on_slot(&self, slot: &Slot) -> Option<Value> {
        if slot.binding.is_empty() {
            return None;
        }
        if self.suppressed(slot) {
            return None;
        }
        self.profile.style(&self.layout, &slot.binding)
    }

    pub(super) fn cap_for_slot(&self, slot: &Slot) -> Option<Cap> {
        if slot.binding.is_empty() || self.suppressed(slot) {
            return None;
        }
        let style = self
            .style_on_slot(slot)
            .unwrap_or_else(|| keycap_profile::default_cap_style(&slot.binding));
        Some(self.new_cap(style, slot))
    }

    pub(super) fn pick(&mut self, hit: Hit, x: f32, y: f32, automatic_lift: bool) -> bool {
        if self.held_tool().is_some() {
            return false;
        }
        let (cap, rect) = match hit {
            Hit::Key(i) => {
                let slot = &self.board_state.slots[i];
                if self.is_lifted(&slot.id) {
                    return false;
                }
                (self.cap_for_slot(slot), slot.rect)
            }
            Hit::Catalog(i) => {
                let Some((_, rect)) = self.catalog.visible.iter().find(|(index, _)| *index == i)
                else {
                    return false;
                };
                (self.catalog.cap(i, &self.layout), *rect)
            }
            Hit::Tray(i) => {
                if self.prepare_box.motion.inserting(i) {
                    return false;
                }
                let cap = self.prepare_box.cells[i].take();
                let rect = if let Some(cap) = cap.as_ref().filter(|cap| cap.ratio > LONG_CAP_RATIO)
                {
                    self.board_state
                        .tray_face(i, cap)
                        .translated(0., -self.prepare_box.motion.lift_at(i))
                } else {
                    self.board_state.tray_rect(i)
                };
                (cap, rect)
            }
            _ => return false,
        };
        let Some(cap) = cap else { return false };
        let upright = matches!(hit, Hit::Tray(_)) && cap.ratio > LONG_CAP_RATIO;
        if upright {
            self.prepare_box.take_long_cap(rect, y, automatic_lift);
        }
        if matches!(hit, Hit::Catalog(_)) || cap.in_copy_mode() {
            self.tab = Tab::Layout;
        }
        self.status = if cap.in_copy_mode() {
            "单击或按住划过键位复制样式，右键或 Esc 放回复制区。".into()
        } else if cap.origin.is_some() {
            "已拔出单键。可放入准备盒或加工位，移回配列会自动归位。".into()
        } else {
            "按住划过配列可连续换装，右键归还手中的键帽。".into()
        };
        self.hand.grasp(cap, rect, (x, y), upright);
        true
    }

    pub(super) fn is_lifted(&self, slot: &str) -> bool {
        self.hand
            .held
            .iter()
            .chain(self.prepare_box.cells.iter().flatten())
            .chain(self.processing.pattern_tray.caps())
            .any(|cap| {
                cap.layout == self.layout && cap.origin.as_ref().is_some_and(|o| o.slot == slot)
            })
    }

    pub(super) fn install(&mut self, cap: &Cap, layout: &str, key: &str) {
        let source = text(&cap.style, "id", "");
        let use_existing =
            !cap.edited && !source.is_empty() && self.profile.style_by_id(layout, source).is_some();
        let id = if use_existing {
            source.to_owned()
        } else {
            let id = if cap.origin.is_some() {
                new_id("layout_custom")
            } else {
                text(&cap.style, "workbench_reuse_id", "").to_owned()
            };
            let id = if id.is_empty() {
                new_id("layout_custom")
            } else {
                id
            };
            if self.profile.style_by_id(layout, &id).is_none() {
                let mut style = cap.style.clone();
                style.as_object_mut().unwrap().remove("workbench_reuse_id");
                if cap.origin.is_some() {
                    style["single_keycap"] = json!(true);
                }
                self.install_style(layout, &id, style);
            }
            id
        };
        self.profile.assign(layout, key, &id);
    }

    pub(super) fn return_cap(&mut self, cap: Cap, from: Option<Rect>) -> bool {
        if let Some(origin) = cap.origin.clone() {
            if cap.edited {
                let layout = cap.layout.clone();
                self.install(&cap, &layout, &origin.key);
                if let Some(suppressions) =
                    self.files.library["binding_style_suppressions"][&layout].as_object_mut()
                {
                    if suppressions.remove(&origin.slot).is_some() {
                        self.save_file(storage::LIBRARY);
                    }
                }
                self.save_profile();
            }
            if let Some(start) = from.filter(|_| cap.layout == self.layout) {
                if let Some(slot) = self.board_state.slots.iter().find(|s| s.id == origin.slot) {
                    self.hand.flight = Some((cap.clone(), start, slot.rect));
                }
            }
            true
        } else {
            self.prepare_box.return_to_cell(cap)
        }
    }

    pub(super) fn return_hand(&mut self, animate: bool) {
        self.prepare_box.motion.cancel_extraction();
        if let Some(cap) = self.hand.held.take() {
            let returned = if cap.in_copy_mode() {
                self.prepare_box.return_to_cell(cap.clone())
            } else {
                self.return_cap(cap.clone(), animate.then(|| self.hand.hand_rect(&cap)))
            };
            if !returned && cap.home.is_some() {
                self.hand.face_changed = true;
                self.hand.held = Some(cap);
                self.status = "准备盒已满，腾出一格即可放回。".into();
            }
        }
    }

    pub(super) fn paint(&mut self, hit: Hit, visited: &mut HashSet<String>) -> bool {
        let Hit::Key(i) = hit else { return false };
        let slot = self.board_state.slots[i].clone();
        if slot.binding.is_empty()
            || self.is_lifted(&slot.id)
            || !visited.insert(slot.binding.clone())
        {
            return false;
        }
        let Some(cap) = self.hand.held.as_mut() else {
            return false;
        };
        let layout = self.layout.clone();
        if cap.in_copy_mode() {
            if self.hand.copy_style_id.is_none() {
                let id = new_id("layout_custom");
                let style = cap.copy_style();
                self.install_style(&layout, &id, style);
                self.hand.copy_style_id = Some(id);
            }
            self.profile.assign(
                &layout,
                &slot.binding,
                self.hand.copy_style_id.as_deref().unwrap(),
            );
        } else {
            if cap.origin.is_some() {
                return false;
            }
            if cap.style["workbench_reuse_id"].is_null() {
                cap.style["workbench_reuse_id"] = json!(new_id("layout_custom"));
            }
            let cap = cap.clone();
            self.install(&cap, &layout, &slot.binding);
        }
        self.hand.paint_updates.insert(slot.binding.clone());
        if let Some(suppressions) =
            self.files.library["binding_style_suppressions"][&layout].as_object_mut()
        {
            if suppressions.remove(&slot.id).is_some() {
                self.save_file(storage::LIBRARY);
            }
        }
        true
    }

    pub(super) fn drop_hand(&mut self, hit: Hit) -> bool {
        // Painting doesn't release the cap. A fast click during extraction
        // must also start a stroke instead of queuing a drop for later.
        if matches!(hit, Hit::Key(_) | Hit::Board)
            && self.hand.held.as_ref().is_some_and(Cap::in_copy_mode)
        {
            return false;
        }
        if self.prepare_box.defer_long_drop(self.hand.cursor) {
            return true;
        }
        let Some(mut cap) = self.hand.held.take() else {
            return false;
        };
        match hit {
            Hit::PatternSurface | Hit::PatternItem(_) => return self.drop_on_pattern_tray(cap),
            Hit::Tray(i) if self.prepare_box.cells[i].is_none() => {
                cap.home = Some(i);
                if cap.ratio > LONG_CAP_RATIO {
                    let start = self.hand.hand_rect(&cap);
                    self.prepare_box.insert_long_cap(i, start, self.hand.cursor);
                }
                self.prepare_box.cells[i] = Some(cap);
                self.placed += 1;
                return true;
            }
            Hit::Key(_) | Hit::Board if cap.origin.is_some() => {
                let start = self.hand.hand_rect(&cap);
                self.return_cap(cap, Some(start));
                return true;
            }
            _ => self.hand.held = Some(cap),
        }
        false
    }

    fn is_extra_slot(&self, slot_id: &str) -> bool {
        layout::extra_slot_ids(
            &self.files.library["extra_keys"][&self.layout],
            &self.files.library["instances"][&self.layout],
        )
        .iter()
        .any(|id| id == slot_id)
    }

    pub(crate) fn has_extra_keys(&self) -> bool {
        self.board_state.slots.last().is_some_and(|s| self.is_extra_slot(&s.id))
    }

    pub fn add_extra_key(&mut self) {
        if !layout::is_keyboard(&self.layout) {
            return;
        }
        self.stop_tool_press();
        self.hand.tool = None;
        self.hand.returning_tool = false;
        self.tab = Tab::Layout;
        self.board_state.reset_zoom();
        let id = new_id("extra_key");
        super::list(&mut self.files.library["extra_keys"][&self.layout]).push(json!(id));
        self.board_state.waiting_key = Some(id);
        self.status = "请按下要绑定的实体键，Esc 取消".into();
        self.save_file(storage::LIBRARY);
    }

    pub(crate) fn eraser_target(&self, x: f32, y: f32) -> Option<(usize, Rect)> {
        let Hit::Key(i) = self.hit(x, y) else { return None };
        let slot = &self.board_state.slots[i];
        (self.is_extra_slot(&slot.id) && !self.is_lifted(&slot.id)).then_some((i, slot.rect))
    }

    pub(crate) fn erase_extra_at(&mut self, x: f32, y: f32) -> bool {
        let Some((i, _)) = self.eraser_target(x, y) else { return false };
        let slot = &self.board_state.slots[i];
        if !slot.binding.is_empty() && !self.suppressed(slot) {
            // Different slots can share a physical binding. Only uncover this socket.
            self.files.library["binding_style_suppressions"][&self.layout][&slot.id] =
                json!(slot.binding);
            self.save_file(storage::LIBRARY);
        } else {
            let id = slot.id.clone();
            self.remove_extra_key(&id);
        }
        true
    }

    fn remove_extra_key(&mut self, slot_id: &str) {
        let mut extras = layout::extra_slot_ids(
            &self.files.library["extra_keys"][&self.layout],
            &self.files.library["instances"][&self.layout],
        );
        extras.retain(|id| id != slot_id);
        self.files.library["extra_keys"][&self.layout] =
            Value::Array(extras.into_iter().map(Value::from).collect());
        if let Some(instances) = self.files.library["instances"].as_object_mut() {
            instances.remove(&self.layout);
        }
        for field in ["bindings", "binding_style_suppressions"] {
            if let Some(map) = self.files.library[field][&self.layout].as_object_mut() {
                map.remove(slot_id);
            }
        }
        if self.board_state.waiting_key.as_deref() == Some(slot_id) {
            self.board_state.waiting_key = None;
        }
        self.status = "已删除扩展键位。".into();
        self.save_file(storage::LIBRARY);
    }

    pub fn bind_waiting_key(&mut self, binding: &str) -> bool {
        let Some(slot) = self.board_state.waiting_key.take() else {
            return false;
        };
        self.files.library["bindings"][&self.layout][&slot] = json!(binding);
        if let Some(map) =
            self.files.library["binding_style_suppressions"][&self.layout].as_object_mut()
        {
            map.remove(&slot);
        }
        self.status = format!("已绑定按键 · {}", layout::key_legend(binding));
        self.save_file(storage::LIBRARY);
        true
    }

    pub fn cancel_waiting_key(&mut self) -> bool {
        if self.board_state.waiting_key.take().is_some() {
            self.status = "左键点击空轴重新绑定，拖动橡皮擦删除扩展键。".into();
            true
        } else {
            false
        }
    }

    pub fn pointer(
        &mut self,
        kind: PointerAction,
        x: f32,
        y: f32,
        shift: bool,
        ctrl: bool,
    ) -> bool {
        self.hand.cursor = (x, y);
        let hit = self.hit(x, y);
        if let Some(changed) = self.tool_pointer(kind, hit, (x, y)) {
            self.prepare_box.hovered = None;
            return changed;
        }
        let hover = if let Hit::Tray(i) = hit {
            Some(i)
        } else {
            None
        };
        // Only a long cap lifts on hover. Crossing empty sockets needs no layout sync.
        let hover_changed = hover != self.prepare_box.hovered
            && [hover, self.prepare_box.hovered]
                .into_iter()
                .flatten()
                .any(|i| {
                    self.prepare_box.cells[i]
                        .as_ref()
                        .is_some_and(|c| c.ratio > LONG_CAP_RATIO)
                });
        self.prepare_box.hovered = hover;
        if self.pattern_pointer(kind, hit, (x, y), shift || ctrl) {
            return true;
        }
        match kind {
            PointerAction::Motion => {
                let mut gesture = self.hand.gesture.take();
                let mut picked = false;
                if let Some(Gesture::Candidate { hit: source, x: sx, y: sy }) = gesture
                    && (x - sx).hypot(y - sy) > 5.
                {
                    picked = self.pick(source, sx, sy, false);
                    gesture = picked.then_some(Gesture::Pickup);
                }
                match gesture {
                    Some(Gesture::Pickup) if matches!(hit, Hit::Key(_))
                        && self.hand.held.as_ref().is_some_and(Cap::in_copy_mode) =>
                    {
                        let mut visited = HashSet::new();
                        if self.paint(hit, &mut visited) {
                            self.hand.gesture = Some(Gesture::Paint(visited));
                            return true;
                        }
                        self.hand.gesture = Some(Gesture::Pickup);
                    }
                    Some(Gesture::Paint(mut visited)) => {
                        let changed = self.paint(hit, &mut visited);
                        self.hand.gesture = Some(Gesture::Paint(visited));
                        return hover_changed || changed;
                    }
                    other => self.hand.gesture = other,
                }
                picked || hover_changed
            }
            PointerAction::PrimaryDown => {
                if self.hand.held.is_some() {
                    if self.drop_hand(hit) {
                        return true;
                    }
                    let mut visited = HashSet::new();
                    if self.paint(hit, &mut visited) {
                        self.hand.gesture = Some(Gesture::Paint(visited));
                        return true;
                    }
                } else if let Hit::Card(i) = hit {
                    let preview = &self.presets.previews[i];
                    self.presets.selected = Some(text(&preview.data, "id", "").into());
                    return true;
                } else {
                    self.hand.gesture = Some(Gesture::Candidate { hit, x, y });
                }
                hover_changed
            }
            PointerAction::PrimaryUp => {
                match self.hand.gesture.take() {
                    Some(Gesture::Candidate { hit: original, .. }) if original == hit => {
                        if matches!(hit, Hit::Catalog(_) | Hit::Tray(_)) {
                            return self.pick(hit, x, y, true);
                        }
                        if let Hit::Key(i) = hit {
                            let slot = &self.board_state.slots[i];
                            if (slot.binding.is_empty() || self.suppressed(slot))
                                && self.is_extra_slot(&slot.id)
                            {
                                self.board_state.waiting_key = Some(slot.id.clone());
                                self.status =
                                    "请按下要绑定的实体键，Esc 取消".into();
                                return true;
                            }
                        }
                    }
                    Some(Gesture::Pickup) => {
                        if !self.drop_hand(hit) && self.paint(hit, &mut HashSet::new()) {
                            self.save_profile();
                        }
                        return true;
                    }
                    Some(Gesture::Paint(mut visited)) => {
                        self.paint(hit, &mut visited);
                        self.save_profile();
                        return true;
                    }
                    _ => {}
                }
                hover_changed
            }
            PointerAction::SecondaryDown => {
                if self.hand.held.is_some() {
                    self.return_hand(true);
                    true
                } else if let Hit::Catalog(i) = hit {
                    let id = text(&self.catalog.styles[i], "id", "");
                    if self.profile.is_global_custom(id) {
                        self.context_style = Some((
                            id.into(),
                            (x + 5.).min(self.board_state.width - 141.),
                            y.min(self.board_state.height - 84.),
                        ));
                        self.modal = Modal::CatalogContext;
                        return true;
                    }
                    false
                } else if let Hit::Tray(i) = hit {
                    if self.prepare_box.motion.inserting(i) {
                        return false;
                    }
                    if let Some(cap) = self.prepare_box.cells[i].take() {
                        if cap.origin.is_some() {
                            self.return_cap(cap, Some(self.board_state.tray_rect(i)));
                        }
                    }
                    true
                } else {
                    hover_changed
                }
            }
            PointerAction::SecondaryUp => false,
            PointerAction::Cancel => {
                if self.prepare_box.motion.extracting() {
                    self.return_hand(true);
                }
                if self.hand.cancel_gesture() {
                    self.save_profile();
                }
                true
            }
        }
    }

    pub fn scroll(&mut self, dy: f32, x: f32, y: f32) {
        if dy == 0. || self.modal != Modal::Hidden || !self.board_state.board().contains(x, y) {
            return;
        }
        if self.tab != Tab::Layout {
            self.action(if dy < 0. {
                super::BenchAction::NextPage
            } else {
                super::BenchAction::PreviousPage
            });
        } else if layout::is_keyboard(&self.layout) && self.hand.gesture.is_none() {
            self.board_state.zoom_at(dy / 28., x, y);
        }
    }

    pub fn shortcut(&mut self, key: &str) -> Shortcut {
        let key_code = key.chars().next().unwrap_or('\0');
        if key_code == '\u{1b}' {
            if self.modal != Modal::Hidden {
                self.modal = Modal::Hidden;
                self.context_style = None;
            } else if self.cancel_waiting_key() {
            } else if self.cancel_pattern_drag() {
            } else if self.hand.held.is_some() {
                self.return_hand(true);
            } else {
                return Shortcut::Close;
            }
            return Shortcut::Handled;
        }
        if self.board_state.waiting_key.is_some() {
            let binding: String = match key_code {
                '\u{8}' => "Backspace".into(),
                '\u{9}' => "Tab".into(),
                '\r' | '\n' => "Enter".into(),
                ' ' => "Space".into(),
                '\u{f700}' => "ArrowUp".into(),
                '\u{f701}' => "ArrowDown".into(),
                '\u{f702}' => "ArrowLeft".into(),
                '\u{f703}' => "ArrowRight".into(),
                '\u{f704}'..='\u{f70f}' => format!("F{}", key_code as u32 - 0xf703),
                '\u{7f}' => "Del".into(),
                '-' => "Minus".into(),
                '=' => "Equal".into(),
                '[' => "BracketLeft".into(),
                ']' => "BracketRight".into(),
                '\\' => "Backslash".into(),
                '\'' => "Quote".into(),
                ';' => "Semicolon".into(),
                ',' => "Comma".into(),
                '.' => "Period".into(),
                '/' => "Slash".into(),
                '`' => "Backquote".into(),
                value if value.is_ascii_alphanumeric() => value.to_ascii_uppercase().to_string(),
                _ => return Shortcut::Ignored,
            };
            self.bind_waiting_key(&binding);
            return Shortcut::Handled;
        }
        if self.pattern_has_selection() {
            let direction = match key_code {
                '\u{f702}' | 'a' => Some(Direction::Left),
                '\u{f700}' | 'w' => Some(Direction::Up),
                '\u{f701}' | 's' => Some(Direction::Down),
                '\u{f703}' | 'd' => Some(Direction::Right),
                _ => None,
            };
            if let Some(direction) = direction {
                self.nudge(direction);
                return Shortcut::Handled;
            }
        }
        Shortcut::Ignored
    }

    pub(super) fn binding<'a>(&'a self, key: &'a layout::Key) -> &'a str {
        if let Some(binding) = self.files.library["bindings"][&self.layout][&key.id].as_str() {
            binding
        } else if key.legend.is_empty() {
            ""
        } else {
            &key.id
        }
    }
}

pub(super) enum Gesture {
    Candidate {
        hit: Hit,
        x: f32,
        y: f32,
    },
    Pickup,
    Paint(HashSet<String>),
}

pub(super) struct Hand {
    pub(super) held: Option<Cap>,
    pub(super) copy_style_id: Option<String>,
    pub(super) tool: Option<Tool>,
    pub(super) tool_down: bool,
    pub(super) returning_tool: bool,
    pub(super) face_changed: bool,
    pub(super) gesture: Option<Gesture>,
    pub(super) grab: (f32, f32),
    pub(super) cursor: (f32, f32),
    pub(super) paint_updates: HashSet<String>,
    pub(super) flight: Option<(Cap, Rect, Rect)>,
}

impl Hand {
    /// Candidate keys belong to the layout that received the press.
    /// A partially painted stroke must be saved even when there is no release event.
    pub(super) fn cancel_gesture(&mut self) -> bool {
        self.paint_updates.clear();
        matches!(self.gesture.take(), Some(Gesture::Paint(_)))
    }

    fn grasp(&mut self, cap: Cap, rect: Rect, (x, y): (f32, f32), upright: bool) {
        let u = ((x - rect.x) / rect.w).clamp(0., 1.);
        let v = ((y - rect.y) / rect.h).clamp(0., 1.);
        self.grab = if upright { (v, 1. - u) } else { (u, v) };
        self.face_changed = true;
        self.copy_style_id = None;
        self.held = Some(cap);
    }
}

impl Default for Hand {
    fn default() -> Self {
        Self {
            held: None,
            copy_style_id: None,
            tool: None,
            tool_down: false,
            returning_tool: false,
            face_changed: false,
            gesture: None,
            grab: (0.5, 0.5),
            cursor: (0., 0.),
            paint_updates: HashSet::new(),
            flight: None,
        }
    }
}
