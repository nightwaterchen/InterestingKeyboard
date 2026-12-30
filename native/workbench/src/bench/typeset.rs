//! Multi-key lettering is a draft until Apply. The stored print is independent
//! of the tray zoom and the original text on each key stays editable.
use super::{Bench, Cap, Rect, Value, json, layers::set_font, new_id, number, text};
use crate::Tool;
use std::collections::HashMap;

pub(crate) use keycap_spec::text_path::{Guide, Point};
use keycap_spec::text_path::{TextPath, canonical, vertical};

#[derive(Clone, Copy)]
pub(crate) enum Grab {
    End(usize),
    Bend,
    Move(Point),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Mode {
    Whole,
    Each,
    Font,
}

#[derive(PartialEq)]
struct Key {
    index: usize,
    slot: String,
    // Where the key belongs on the keyboard, and where it lies in the tray.
    board: Rect,
    tray: Rect,
    // The tray shows an oversized loose cap smaller than its true height.
    height: f32,
    angle: f32,
    flat: bool,
}

struct Placed {
    index: usize,
    area: Rect,
    face: Rect,
    scale: f32,
    angle: f32,
}

fn center(r: Rect) -> Point {
    (r.x + r.w * 0.5, r.y + r.h * 0.5)
}

fn shifted(line: Guide, (dx, dy): Point) -> Guide {
    line.map(|(x, y)| (x + dx, y + dy))
}

fn within(a: &[Key], b: &[Key]) -> bool {
    a.iter().all(|k| b.iter().any(|other| other.slot == k.slot))
}

fn same(a: &[Key], b: &[Key]) -> bool {
    a.len() == b.len() && within(a, b)
}

pub(crate) struct Draft {
    keys: Vec<Key>,
    group: String,
    previous: Option<String>,
    pub mode: Mode,
    pub text: String,
    pub font: Option<usize>,
    pub zoom: f32,
    pub tracking: f32,
    pub leading: f32,
    pub keep: bool,
    pub hollow: bool,
    // In key pitches from the tray's corner, like Key::tray.
    pub line: Option<Guide>,
    // The guide as it was when the current drag began.
    pub handle: Option<(Grab, Guide, f32)>,
    spare: Option<(Guide, f32)>,
    pub bend: f32,
    pub reverse: bool,
    pub follow: Option<bool>,
    pub turn: f32,
    pub dirty: bool,
    touched: bool,
    // The caps do not lie in the tray as they do on the keyboard.
    loose: bool,
    pub saved: bool,
    pub count: usize,
    pub excess: usize,
    pub(crate) preview: HashMap<usize, Cap>,
}

impl Draft {
    pub fn follows_path(&self) -> bool {
        self.follow
            .unwrap_or(self.mode == Mode::Whole && !self.line.is_some_and(vertical))
    }

    pub fn ready(&self) -> bool {
        self.count > 0
            && (self.mode == Mode::Font || !self.text.trim().is_empty())
    }

    // From the tray to the keyboard. Scattered caps have no common offset.
    fn offset(&self) -> Point {
        if self.loose {
            return (0., 0.);
        }
        let (a, b) = (center(self.keys[0].tray), center(self.keys[0].board));
        (b.0 - a.0, b.1 - a.1)
    }

    // One joined print must still meet after the caps return to the keyboard.
    // Letters in turn, and anything along a guide, follow what is on screen.
    fn placed(&self) -> Vec<Placed> {
        let joined = self.mode == Mode::Whole && self.line.is_none();
        let place = |key: &Key| {
            let area = if self.loose && !joined { key.tray } else { key.board };
            let scale = area.h / key.height;
            let scale = if (scale - 1.).abs() < 0.01 { 1. } else { scale };
            let [l, t, r, b] = keycap_spec::face_insets(key.flat).map(|v| v * scale);
            Placed {
                index: key.index,
                area,
                face: Rect::new(area.x + l, area.y + t, area.w - l - r, area.h - t - b),
                scale,
                angle: key.angle,
            }
        };
        self.keys.iter().map(place).collect()
    }

    pub fn unsaved(&self) -> bool {
        self.dirty || self.touched
    }

    /// Leaving the guide keeps it at hand for the next switch back.
    pub fn set_path(&mut self, on: bool) {
        if on == self.line.is_some() {
            return;
        }
        if let Some(line) = self.line.take() {
            self.spare = Some((line, std::mem::take(&mut self.bend)));
            return;
        }
        let (line, bend) = self.spare.take().unwrap_or_else(|| (self.default_line(), 0.));
        self.line = Some(line);
        self.bend = bend;
    }

    // Two caps are joined directly. A larger group gets a level line through
    // the row nearest its middle, so the guide always meets some keys.
    fn default_line(&self) -> Guide {
        if let [a, b] = &self.keys[..] {
            // Start in the normal reading direction, also from top to bottom.
            let ([a, b], ..) = canonical([center(a.tray), center(b.tray)], 0.);
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let s = 0.3 / dx.hypot(dy).max(0.0001);
            return [(a.0 - dx * s, a.1 - dy * s), (b.0 + dx * s, b.1 + dy * s)];
        }
        let area = self.keys.iter().map(|k| k.tray).reduce(Rect::union).unwrap();
        let middle = area.y + area.h * 0.5;
        let y = self
            .keys
            .iter()
            .map(|k| center(k.tray).1)
            .min_by(|a, b| (a - middle).abs().total_cmp(&(b - middle).abs()))
            .unwrap();
        [(area.x + 0.2, y), (area.x + area.w - 0.2, y)]
    }

    pub fn cancel_grab(&mut self) -> bool {
        let Some((_, line, bend)) = self.handle.take() else {
            return false;
        };
        self.line = Some(line);
        self.bend = bend;
        self.dirty = true;
        true
    }

    // Fitting another cap can move the whole group. Carry the guide along with
    // most of the caps, so dragging one of them away leaves the guide behind.
    fn rekey(&mut self, keys: Vec<Key>, loose: bool) {
        if self.keys == keys {
            return;
        }
        if self.unsaved() {
            self.dirty = true;
        } else {
            self.preview.clear();
        }
        let moves: Vec<_> = self
            .keys
            .iter()
            .filter_map(|old| {
                let new = keys.iter().find(|new| new.slot == old.slot)?;
                let (a, b) = (center(old.tray), center(new.tray));
                Some((b.0 - a.0, b.1 - a.1))
            })
            .collect();
        let shared = |a: &Point| {
            let near = |b: &&Point| (a.0 - b.0).hypot(a.1 - b.1) < 0.02;
            moves.iter().filter(near).count()
        };
        let common = moves.iter().max_by(|a, b| {
            let size = |p: &Point| p.0.hypot(p.1);
            shared(a).cmp(&shared(b)).then(size(b).total_cmp(&size(a)))
        });
        if let Some(&by) = common {
            self.line = self.line.map(|line| shifted(line, by));
            self.spare = self.spare.map(|(line, bend)| (shifted(line, by), bend));
        }
        self.keys = keys;
        self.loose = loose;
    }

    fn load(keys: Vec<Key>, loose: bool, bench: &Bench) -> Self {
        let items = &bench.processing.pattern_tray.items;
        let mut layers = keys
            .iter()
            .map(|k| (k, &items[k.index].cap.style["batch_text"]))
            .filter(|(_, layer)| layer.is_object());
        let (source, first) = layers.next().unwrap_or((&keys[0], &Value::Null));
        let saved = first.is_object();
        let data = if layers.all(|(_, other)| other["group"] == first["group"]) {
            first
        } else {
            &Value::Null
        };
        let style = &items[keys[0].index].cap.style;
        let model = data.get("font").unwrap_or(&style["font_model"]);
        let font = bench
            .font_choices()
            .iter()
            .position(|(id, _)| model == id)
            .or_else(|| (!bench.font_choices().is_empty()).then_some(0));
        // Scattered caps store the guide from their own center. On aligned
        // ones it is part of the keyboard, and has no place once they scatter.
        let line = serde_json::from_value::<Guide>(data["line"].clone()).ok();
        let (line, scale) = if data["loose"] == true {
            let (at, scale) = (center(source.tray), source.tray.h / source.height);
            (line.map(|l| shifted(l.map(|(x, y)| (x * scale, y * scale)), at)), scale)
        } else {
            let (a, b) = (center(source.board), center(source.tray));
            (line.filter(|_| !loose).map(|l| shifted(l, (b.0 - a.0, b.1 - a.1))), 1.)
        };
        let bend = number(data, "bend", 0.) * scale;
        Self {
            count: keys.len(),
            keys,
            saved,
            group: new_id("typeset"),
            previous: data["group"].as_str().map(str::to_owned),
            mode: if data["each"] == true {
                Mode::Each
            } else {
                Mode::Whole
            },
            text: text(data, "content", "").to_owned(),
            font,
            zoom: number(data, "zoom", 100.),
            tracking: number(data, "tracking", 0.),
            leading: number(data, "leading", 20.),
            keep: data["keep"] == true,
            hollow: data["hollow"] == true,
            line,
            handle: None,
            spare: None,
            bend,
            reverse: data["reverse"] == true,
            follow: data["follow"].as_bool(),
            turn: number(data, "turn", 0.),
            dirty: false,
            touched: false,
            loose,
            excess: 0,
            preview: HashMap::new(),
        }
    }

    fn compose(&mut self, bench: &Bench) {
        self.preview.clear();
        self.excess = 0;
        self.count = 0;
        self.touched |= self.dirty;
        self.dirty = false;
        let font = bench
            .hovered_font
            .or(self.font)
            .and_then(|i| bench.font_choices().get(i));
        let items = &bench.processing.pattern_tray.items;
        if self.mode == Mode::Font {
            let Some(font) = font else { return };
            for key in &self.keys {
                let mut cap = items[key.index].cap.clone();
                set_font(&mut cap.style, font);
                cap.style["batch_font"] = json!(true);
                for group in ["text_layers", "arrange_marks", "type_marks"] {
                    if let Some(records) = cap.style.get_mut(group).and_then(Value::as_array_mut) {
                        for record in records.iter_mut().filter(|r| r.is_object()) {
                            set_font(record, font);
                        }
                    }
                }
                if cap.style["batch_text"].is_object() {
                    cap.style["batch_text"]["font"] = json!(font.0);
                }
                self.preview.insert(key.index, cap);
            }
            self.count = self.preview.len();
            return;
        }
        let placed = self.placed();
        let mut targets: Vec<_> = placed.iter().collect();
        let area = targets.iter().map(|k| k.area).reduce(Rect::union).unwrap();
        let mut center = (area.x + area.w * 0.5, area.y + area.h * 0.5);
        let mut extent = (area.w * 0.96, area.h * 0.94);
        let mut angle = 0.;
        let mut content = self.text.trim().to_string();
        let each = self.mode == Mode::Each;
        let mut angles = HashMap::new();
        let mut reverse = self.reverse;
        let line = self.line.map(|line| shifted(line, self.offset()));
        if let Some(line) = line {
            let ([a, b], bend, flip) = canonical(line, self.bend);
            reverse ^= flip;
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            if dx.hypot(dy) < 0.05 {
                return;
            }
            let path = TextPath::new([a, b], bend);
            // A long key or a bend can meet the path more than once. Use the
            // first crossing for order and the local chord for its orientation.
            let mut hits = Vec::new();
            for &k in &targets {
                // A tossed cap can rest at an angle. Turn the path instead.
                let (sin, cos) = k.angle.sin_cos();
                let (x, y) = self::center(k.area);
                let turned = |p: Point| {
                    let (u, v) = (p.0 - x, p.1 - y);
                    (x + u * cos + v * sin, y + v * cos - u * sin)
                };
                let mut segments = path.points.windows(2).enumerate().filter_map(|(i, seg)| {
                    let (p, q) = (seg[0], seg[1]);
                    let (a, b) = (turned(p), turned(q));
                    crossing(k.area, a, (b.0 - a.0, b.1 - a.1)).map(|t| (i as f32 + t, p, q))
                });
                if let Some((order, p, q)) = segments.next() {
                    hits.push((order, k));
                    if each && self.follows_path() {
                        let end = segments.last().map_or(q, |(_, _, end)| end);
                        angles.insert(k.index, (end.1 - p.1).atan2(end.0 - p.0));
                    }
                }
            }
            if each {
                hits.sort_by(|l, r| l.0.total_cmp(&r.0));
                targets = hits.into_iter().map(|(_, k)| k).collect();
            } else {
                if hits.is_empty() {
                    return;
                }
                center = ((a.0 + b.0) * 0.5, (a.1 + b.1) * 0.5);
                if vertical(line) {
                    content = content
                        .chars()
                        .filter(|&c| c != '\n')
                        .map(|c| c.to_string())
                        .collect::<Vec<_>>()
                        .join("\n");
                    extent = (area.w, path.length());
                } else {
                    angle = dy.atan2(dx);
                    extent = (path.length(), area.h.max(area.w * angle.sin().abs()));
                }
            }
        } else if each {
            // Caps placed by hand are never exactly level. Half a key apart
            // still reads as the same row.
            targets.sort_by(|l, r| l.area.y.total_cmp(&r.area.y));
            let (mut row, mut top) = (0, f32::NEG_INFINITY);
            let mut rows = Vec::with_capacity(targets.len());
            for k in targets {
                if k.area.y - top > 0.5 {
                    row += 1;
                    top = k.area.y;
                }
                rows.push((row, k));
            }
            rows.sort_by(|l, r| l.0.cmp(&r.0).then(l.1.area.x.total_cmp(&r.1.area.x)));
            targets = rows.into_iter().map(|(_, k)| k).collect();
        } else {
            // A staggered row starts inside the previous one. Keep the ends
            // of the first and last glyph on caps instead of printing in air.
            let mut left = area.x;
            let mut right = area.x + area.w;
            for key in &targets {
                let row = targets
                    .iter()
                    .filter(|k| k.area.y == key.area.y)
                    .map(|k| k.area)
                    .reduce(Rect::union)
                    .unwrap();
                left = left.max(row.x);
                right = right.min(row.x + row.w);
            }
            if right - left >= 0.75 * area.w {
                center.0 = (left + right) * 0.5;
                extent.0 = (right - left) * 0.97;
            }
            content = wrap(&content, extent.0 / extent.1);
        }
        if each && reverse {
            targets.reverse();
        } else if !each && reverse {
            if line.is_some_and(vertical) {
                content = content.split('\n').rev().collect::<Vec<_>>().join("\n");
            } else {
                content = content
                    .split('\n')
                    .map(|s| s.chars().rev().collect::<String>())
                    .collect::<Vec<_>>()
                    .join("\n");
            }
        }
        let mut letters = content.chars().filter(|c| !c.is_whitespace());
        let available = targets.len();
        if each {
            self.excess = letters.clone().count().saturating_sub(available);
        }
        self.count = if each {
            letters.clone().count().min(available)
        } else {
            available
        };
        if content.is_empty() {
            return;
        }
        let common = json!({
            "group":self.group, "content":self.text, "each":each, "line":line,
            "font":font.map_or("", |f| f.0.as_str()), "keep":self.keep, "hollow":self.hollow,
            "tracking":self.tracking, "leading":self.leading, "zoom":self.zoom,
            "bend":self.bend, "turn":self.turn, "follow":self.follows_path(), "reverse":self.reverse, "loose":self.loose,
        });
        for k in targets {
            let mut record = common.clone();
            let mut cap = items[k.index].cap.clone();
            let (cx, cy, w, h) = if each {
                let Some(ch) = letters.next() else { break };
                record["label"] = json!(ch);
                angle = self.turn.to_radians() + angles.get(&k.index).copied().unwrap_or(0.);
                let r = k.face;
                (r.x + 0.5 * r.w, r.y + 0.5 * r.h, r.w * 0.82, r.h * 0.79)
            } else {
                record["label"] = json!(content);
                (center.0, center.1, extent.0, extent.1)
            };
            // The record is in true key pitches, whatever size the tray shows.
            let s = k.scale;
            record["frame"] = json!([(cx - k.area.x) / s, (cy - k.area.y) / s, w / s, h / s, angle]);
            if self.loose && let Some(line) = line {
                let (x, y) = self::center(k.area);
                record["line"] = json!(line.map(|p| ((p.0 - x) / s, (p.1 - y) / s)));
                record["bend"] = json!(self.bend / s);
            }
            cap.style["batch_text"] = record;
            self.preview.insert(k.index, cap);
        }
        // A shortened run replaces just the previous print in this selection.
        if let Some(group) = &self.previous {
            for k in &self.keys {
                let cap = &items[k.index].cap;
                if !self.preview.contains_key(&k.index)
                    && cap.style["batch_text"]["group"] == *group
                {
                    let mut restored = cap.clone();
                    restored.style.as_object_mut().unwrap().remove("batch_text");
                    self.preview.insert(k.index, restored);
                }
            }
        }
    }
}

// Clip a finite segment to the inside of the key. Corner grazing must not
// consume an extra letter on the neighbouring row.
fn crossing(r: Rect, a: Point, d: Point) -> Option<f32> {
    let (mut enter, mut leave) = (0_f32, 1_f32);
    for (pos, delta, start, len) in [(a.0, d.0, r.x, r.w), (a.1, d.1, r.y, r.h)] {
        let lo = start + 0.045 - pos;
        let hi = start + len - 0.045 - pos;
        if delta.abs() < 0.0001 {
            if lo > 0. || hi < 0. {
                return None;
            }
        } else {
            enter = enter.max((lo / delta).min(hi / delta));
            leave = leave.min((lo / delta).max(hi / delta));
        }
    }
    (enter < leave).then_some(enter)
}

fn wrap(text: &str, aspect: f32) -> String {
    if text.contains('\n') {
        return text.to_owned();
    }
    let chars: Vec<_> = text.chars().collect();
    let n = chars.len();
    if n < 5 {
        return text.to_owned();
    }
    let width = chars
        .iter()
        .map(|c| if c.is_ascii() { 0.55 } else { 1. })
        .sum::<f32>();
    let rows = (width / aspect.max(0.1)).sqrt().round().max(1.) as usize;
    let columns = n.div_ceil(rows);
    let mut lines = Vec::new();
    let mut rest = chars.as_slice();
    while rest.len() > columns {
        let end = rest[..=columns]
            .iter()
            .rposition(|c| c.is_whitespace())
            .filter(|&i| i > columns / 2)
            .unwrap_or(columns);
        lines.push(rest[..end].iter().collect::<String>());
        rest = &rest[end..];
        while rest.first().is_some_and(|c| c.is_whitespace()) {
            rest = &rest[1..];
        }
    }
    lines.push(rest.iter().collect());
    lines.join("\n")
}

impl Bench {
    // The cap's original binding survives hand drops and the preparation box.
    // Tray positions are in key pitches from the corner of the tray.
    fn typeset_keys(&self) -> (Vec<Key>, bool) {
        let tray = &self.processing.pattern_tray;
        let selected = || tray.items.iter().enumerate().filter(|(_, item)| item.selected);
        let foreign = selected().any(|(_, item)| self.original_frame(&item.cap).is_none());
        let bounds = self.pattern_bounds();
        let unit = tray.fitted_unit(bounds);
        let keys: Vec<_> = selected()
            .map(|(index, item)| {
                let cap = &item.cap;
                let r = item.rect(unit);
                let tray = Rect::new(
                    (r.x - bounds.x) / unit,
                    (r.y - bounds.y) / unit,
                    r.w / unit,
                    r.h / unit,
                );
                Key {
                    index,
                    slot: match &cap.origin {
                        Some(origin) => format!("{}/{}", cap.layout, origin.slot),
                        None => format!("#{}", cap.tag.unwrap_or_default()),
                    },
                    board: self.original_frame(cap).filter(|_| !foreign).unwrap_or(tray),
                    tray,
                    height: (1. / cap.ratio).max(1.),
                    angle: item.angle,
                    flat: matches!(cap.style["profile"].as_str(), Some("flat" | "membrane")),
                }
            })
            .collect();
        let offset = |k: &Key| {
            let (a, b) = (center(k.board), center(k.tray));
            (a.0 - b.0, a.1 - b.1)
        };
        let scattered = keys.iter().any(|k| {
            let (a, b) = (offset(k), offset(&keys[0]));
            (a.0 - b.0).abs().max((a.1 - b.1).abs()) > 0.01
                || k.angle.abs() > 0.01
                || k.tray.h < k.height * 0.99
        });
        (keys, foreign || scattered)
    }

    fn stash_typeset(&mut self) {
        if let Some(mut draft) = self.typeset.take().filter(Draft::unsaved) {
            draft.preview.clear();
            draft.handle = None;
            draft.dirty = true;
            self.typeset_stash = Some(draft);
        }
    }

    pub(crate) fn drop_typeset(&mut self) {
        self.typeset = None;
        self.typeset_stash = None;
    }

    pub(super) fn sync_typeset(&mut self) {
        let (keys, loose) = if self.tool_public() == Tool::Text && self.held_tool().is_none() {
            self.typeset_keys()
        } else {
            Default::default()
        };
        if keys.len() < 2 {
            self.stash_typeset();
            return;
        }
        // Adding or removing a cap keeps the unfinished text and guide. Other
        // selections load their own print, or the draft they were left with.
        let keep = self.typeset.as_ref().is_some_and(|d| {
            let (grown, shrunk) = (within(&d.keys, &keys), within(&keys, &d.keys));
            grown && shrunk || d.unsaved() && (grown || shrunk)
        });
        let known = self.typeset_stash.take_if(|d| same(&d.keys, &keys));
        // What is being edited now replaces an older draft of the same caps.
        if !keep {
            self.stash_typeset();
            self.typeset = known;
        }
        let saved = keys.iter().any(|k| {
            self.processing.pattern_tray.items[k.index].cap.style["batch_text"].is_object()
        });
        if let Some(draft) = &mut self.typeset {
            draft.rekey(keys, loose);
            draft.saved = saved;
        } else {
            self.typeset = Some(Draft::load(keys, loose, self));
        }
        self.font_index = self.typeset.as_ref().and_then(|d| d.font);
    }

    // Where the guide's key pitch coordinates start on screen, and their scale.
    pub(crate) fn type_projection(&self) -> (Point, f32) {
        let bounds = self.pattern_bounds();
        let p = self.board_state.tray_project(Rect::new(bounds.x, bounds.y, 0., 0.));
        let unit = self.processing.pattern_tray.fitted_unit(bounds);
        ((p.x, p.y), unit * self.board_state.tray_scale())
    }

    pub(crate) fn preview_typeset(&mut self) {
        if let Some(mut draft) = self.typeset.take() {
            if draft.unsaved() || self.hovered_font.is_some() {
                draft.compose(self);
            } else {
                // Only looked at a font. Show the caps as they are printed.
                draft.preview.clear();
            }
            self.typeset = Some(draft);
            self.sync_pattern_tray();
        }
    }

    pub(crate) fn apply_typeset(&mut self, remove: bool) {
        // A tossed cap may still be sliding. Print where it is now.
        self.sync_typeset();
        let Some(mut draft) = self.typeset.take() else {
            return;
        };
        if remove {
            for item in self
                .processing
                .pattern_tray
                .items
                .iter_mut()
                .filter(|item| item.selected)
            {
                if item
                    .cap
                    .style
                    .as_object_mut()
                    .and_then(|s| s.remove("batch_text"))
                    .is_some()
                {
                    item.cap.edited = true;
                }
            }
        } else {
            draft.compose(self);
            if !draft.ready() {
                self.typeset = Some(draft);
                return;
            }
            for (index, mut cap) in draft.preview.drain() {
                cap.edited = true;
                self.processing.pattern_tray.items[index].cap = cap;
            }
        }
        self.sync_typeset();
        if !remove && draft.mode == Mode::Font {
            if let Some(saved) = &mut self.typeset {
                saved.mode = Mode::Font;
                saved.font = draft.font;
            }
        }
    }
}
