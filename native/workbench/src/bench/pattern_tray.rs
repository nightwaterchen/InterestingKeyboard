use super::{BenchState, Cap, Hit, ProcessingStation, Rect, entries, json, list, new_id};
use crate::{PointerAction, Tool};
use std::{
    sync::atomic::{AtomicUsize, Ordering},
    time::Instant,
};

const GAP: f32 = 3.;
const RESTITUTION: f32 = 0.70;
const MIN_SPEED: f32 = 4.;
const MAX_SPEED: f32 = 1280.;
const RELEASE_MEMORY: f32 = 0.080;

pub(super) type Point = (f32, f32);

#[derive(Clone)]
pub(super) struct Item {
    pub(super) cap: Cap,
    pub(super) center: Point,
    pub(super) deformation: keycap_physics::Deformation,
    pub(super) material: keycap_spec::PhysicsMaterial,
    velocity: Point,
    contact: Point,
    pub(super) angle: f32,
    spin: f32,
    pub(super) selected: bool,
    // Batch keys occupy their original pitch, including the full space bar.
    from_board: bool,
}

impl Item {
    pub(super) fn rect(&self, unit: f32) -> Rect {
        let ratio = self.cap.ratio;
        let height = if self.from_board {
            unit * (1. / ratio).max(1.) * 0.998
        } else {
            (unit * (1. / ratio).max(1.)).min(unit * 4.6 / ratio.max(1.))
        };
        let width = height * ratio;
        Rect::new(
            self.center.0 - width / 2.,
            self.center.1 - height / 2.,
            width,
            height,
        )
    }

    fn extent(&self, unit: f32) -> Point {
        let rect = self.rect(unit);
        let (sin, cos) = self.angle.sin_cos();
        let scale = self.deformation.scale();
        (
            (rect.w * cos.abs() + rect.h * sin.abs()) * scale.x / 2.,
            (rect.w * sin.abs() + rect.h * cos.abs()) * scale.y / 2.,
        )
    }

    fn impact(&mut self, speed: f32, normal: [f32; 2]) {
        if speed <= MIN_SPEED {
            return;
        }
        if self.material.softness > 0. {
            // The knit always stays in one piece. Edits and the cap's
            // return slot stay with a single intact object in the shallow tray.
            self.deformation.impact(speed, self.material, normal);
            if speed > 22. {
                self.contact = (normal[0], normal[1]);
            }
        }
    }

    fn keep_inside(&mut self, bounds: Rect, unit: f32) {
        let before = self.velocity;
        let rebound = if self.material.softness > 0. {
            self.deformation.response(self.material).restitution
        } else {
            RESTITUTION
        };
        let (hw, hh) = self.extent(unit);
        for (pos, speed, low, high) in [
            (
                &mut self.center.0,
                &mut self.velocity.0,
                bounds.x + hw,
                bounds.x + bounds.w - hw,
            ),
            (
                &mut self.center.1,
                &mut self.velocity.1,
                bounds.y + hh,
                bounds.y + bounds.h - hh,
            ),
        ] {
            if low > high {
                *pos = (low + high) * 0.5;
                *speed = 0.;
            } else if *pos < low {
                *pos = low;
                if *speed < 0. {
                    *speed *= -rebound;
                }
            } else if *pos > high {
                *pos = high;
                if *speed > 0. {
                    *speed *= -rebound;
                }
            }
        }
        if self.material.kind == keycap_spec::SpecialKind::Yarn && before != self.velocity {
            self.spin = 0.;
        }
        if before.0 != self.velocity.0 {
            self.impact(before.0.abs(), [-before.0.signum(), 0.]);
        }
        if before.1 != self.velocity.1 {
            self.impact(before.1.abs(), [0., -before.1.signum()]);
        }
    }
}

#[derive(Clone)]
struct Drag {
    index: usize,
    start: Point,
    offset: Point,
    previous: Point,
    last_motion: Instant,
    velocity: Point,
}

impl Drag {
    fn speed_at(&self, now: Instant) -> Point {
        let age = now.duration_since(self.last_motion).as_secs_f32();
        let weight = (1. - age / RELEASE_MEMORY).clamp(0., 1.);
        (self.velocity.0 * weight, self.velocity.1 * weight)
    }
}

#[derive(Clone, Default)]
pub(super) struct PatternTray {
    pub(super) items: Vec<Item>,
    drag: Option<Drag>,
    active_layer: Option<String>,
    // Store the packing bounds with the edit, so restoring at a different
    // window size can fit the batch again without disturbing normal undo.
    fit: Option<(Rect, f32)>,
}

impl PatternTray {
    pub(super) fn caps(&self) -> impl Iterator<Item = &Cap> {
        self.items.iter().map(|item| &item.cap)
    }

    pub(super) fn unit(bounds: Rect) -> f32 {
        (bounds.w / 5.2 - GAP).min(bounds.h / 2.2 - GAP)
    }

    fn scale(&self) -> f32 {
        self.fit.map_or(1., |(_, scale)| scale)
    }

    pub(super) fn fitted_unit(&self, bounds: Rect) -> f32 {
        Self::unit(bounds) * self.scale()
    }

    pub(super) fn moving(&self) -> bool {
        self.items
            .iter()
            .any(|item| item.velocity != (0., 0.) || item.spin != 0. || item.deformation.moving())
    }

    fn at(&self, (x, y): Point, unit: f32) -> Option<usize> {
        self.items.iter().rposition(|item| {
            let scale = item.deformation.scale();
            let (dx, dy) = ((x - item.center.0) / scale.x, (y - item.center.1) / scale.y);
            let (sin, cos) = item.angle.sin_cos();
            let rect = item.rect(unit);
            (cos * dx + sin * dy).abs() <= rect.w / 2. && (cos * dy - sin * dx).abs() <= rect.h / 2.
        })
    }

    pub(super) fn select(&mut self, index: usize, additive: bool) {
        let multiple = self.items.len() > 1;
        for (i, item) in self.items.iter_mut().enumerate() {
            if i == index {
                item.selected = !multiple || !additive || !item.selected;
            } else if !additive {
                item.selected = false;
            }
        }
    }

    pub(super) fn single(&self) -> Option<usize> {
        let mut selected = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, item)| item.selected);
        let (index, _) = selected.next()?;
        selected.next().is_none().then_some(index)
    }

    fn new_item(mut cap: Cap, at: Point) -> Item {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        cap.tag.get_or_insert_with(|| NEXT.fetch_add(1, Ordering::Relaxed));
        Item {
            material: keycap_spec::Material::from(&cap.style).physics(),
            cap,
            center: at,
            deformation: Default::default(),
            velocity: (0., 0.),
            contact: (0., 0.),
            angle: 0.,
            spin: 0.,
            selected: false,
            from_board: false,
        }
    }

    pub(super) fn insert(&mut self, cap: Cap, at: Point, bounds: Rect) {
        let unit = self.fitted_unit(bounds);
        let mut item = Self::new_item(cap, at);
        item.keep_inside(bounds, unit);
        if self.fit.is_some() || self.items.len() >= 16 {
            let (hw, hh) = item.extent(unit);
            let gap = GAP * self.scale();
            if self.items.iter().any(|other| {
                let (ow, oh) = other.extent(unit);
                (item.center.0 - other.center.0).abs() < hw + ow + gap
                    && (item.center.1 - other.center.1).abs() < hh + oh + gap
            }) {
                self.add_group(vec![item], bounds, false);
                return;
            }
        }
        self.items.push(item);
        self.select(self.items.len() - 1, false);
        self.active_layer = None;
        self.step(bounds, 0., (0., 0.));
    }

    // Work in units of key pitch until the very last transform. This keeps
    // staggered rows and holes intact, even when the tray changes size.
    fn fit_group(&mut self, bounds: Rect) {
        let area = footprint(&self.items);
        let unit = Self::unit(bounds).min(bounds.w / area.w).min(bounds.h / area.h);
        let (cx, cy) = center(bounds);
        let (ax, ay) = center(area);
        for item in &mut self.items {
            item.center = (cx + (item.center.0 - ax) * unit, cy + (item.center.1 - ay) * unit);
        }
        self.fit = Some((bounds, unit / Self::unit(bounds)));
    }

    fn add_group(&mut self, mut incoming: Vec<Item>, bounds: Rect, aligned: bool) {
        let unit = self.fitted_unit(bounds);
        for item in &mut self.items {
            item.selected = false;
            item.velocity = (0., 0.);
            item.spin = 0.;
        }
        for item in &mut incoming {
            item.selected = true;
        }
        self.active_layer = None;
        if !self.items.is_empty() && !aligned {
            // Keep manually arranged caps together. First try the free space
            // on each side without disturbing any of the previous positions.
            for item in &mut self.items {
                item.center = ((item.center.0 - bounds.x) / unit, (item.center.1 - bounds.y) / unit);
            }
            let a = footprint(&self.items);
            let b = footprint(&incoming);
            let gap = (GAP + 0.1) / Self::unit(bounds);
            let (w, h) = (bounds.w / unit, bounds.h / unit);
            let x = (center(a).0 - b.w / 2.).clamp(0., (w - b.w).max(0.));
            let y = (center(a).1 - b.h / 2.).clamp(0., (h - b.h).max(0.));
            let free = [
                (a.x + a.w + gap, y), (a.x - gap - b.w, y),
                (x, a.y + a.h + gap), (x, a.y - gap - b.h),
            ].into_iter().find(|&(x,y)| x >= 0. && y >= 0. && x + b.w <= w && y + b.h <= h);
            let (x, y) = free.unwrap_or_else(|| {
                let across = (w / (a.w + gap + b.w)).min(h / a.h.max(b.h));
                let down = (h / (a.h + gap + b.h)).min(w / a.w.max(b.w));
                if across >= down {
                    (a.x + a.w + gap, center(a).1 - b.h / 2.)
                } else {
                    (center(a).0 - b.w / 2., a.y + a.h + gap)
                }
            });
            for item in &mut incoming {
                item.center = (x + (item.center.0 - b.x), y + (item.center.1 - b.y));
            }
            if free.is_some() {
                self.items.extend(incoming);
                for item in &mut self.items {
                    item.center = (bounds.x + item.center.0 * unit, bounds.y + item.center.1 * unit);
                }
                self.fit = Some((bounds, self.scale()));
                return;
            }
        }
        self.items.extend(incoming);
        self.fit_group(bounds);
    }

    fn remove(&mut self, index: usize) -> Cap {
        let cap = self.items.remove(index).cap;
        if self.items.is_empty() {
            self.fit = None;
        }
        if !self.items.iter().any(|item| item.selected) && !self.items.is_empty() {
            self.select(index.min(self.items.len() - 1), false);
        }
        self.active_layer = None;
        cap
    }

    fn begin(&mut self, index: usize, at: Point, additive: bool, now: Instant) {
        self.select(index, additive);
        let item = &mut self.items[index];
        item.angle = 0.;
        item.spin = 0.;
        item.contact = (0., 0.);
        item.deformation.rest();
        item.velocity = (0., 0.);
        self.drag = Some(Drag {
            index,
            start: item.center,
            previous: at,
            last_motion: now,
            velocity: (0., 0.),
            offset: (at.0 - item.center.0, at.1 - item.center.1),
        });
    }

    fn track(&mut self, at: Point, now: Instant) -> Point {
        let drag = self.drag.as_mut().unwrap();
        let item = &mut self.items[drag.index];
        item.center = (at.0 - drag.offset.0, at.1 - drag.offset.1);
        if drag.previous != at {
            let dt = now
                .duration_since(drag.last_motion)
                .as_secs_f32()
                .max(0.004);
            let velocity = ((at.0 - drag.previous.0) / dt, (at.1 - drag.previous.1) / dt);
            let scale = MAX_SPEED / velocity.0.hypot(velocity.1).max(MAX_SPEED);
            drag.velocity = (velocity.0 * scale, velocity.1 * scale);
            drag.previous = at;
            drag.last_motion = now;
        }
        drag.speed_at(now)
    }

    fn cancel(&mut self, bounds: Rect) -> bool {
        let Some(drag) = self.drag.take() else {
            return false;
        };
        self.items[drag.index].center = drag.start;
        self.step(bounds, 0., (0., 0.));
        true
    }

    fn step(&mut self, bounds: Rect, dt: f32, drag_velocity: Point) {
        let unit = self.fitted_unit(bounds);
        let gap = GAP * self.scale();
        let held = self.drag.as_ref().map(|drag| drag.index);
        let friction = (-1.05 * dt).exp();
        let angular_friction = (-1.35 * dt).exp();
        for (i, item) in self.items.iter_mut().enumerate() {
            if item.deformation.moving() {
                // Match the rotated preview: squeeze about the point of
                // contact so a flat cap does not hover away from the rim.
                let anchor = held != Some(i) && item.contact != (0., 0.) && dt > 0.;
                let before = anchor.then(|| item.extent(unit));
                item.deformation.advance(dt);
                if let Some((w, h)) = before {
                    let (new_w, new_h) = item.extent(unit);
                    let (nx, ny) = item.contact;
                    let shrink = (w - new_w) * nx.abs() + (h - new_h) * ny.abs();
                    if shrink > 0. {
                        item.center.0 -= nx * shrink;
                        item.center.1 -= ny * shrink;
                    } else {
                        item.contact = (0., 0.);
                    }
                }
            } else if item.velocity == (0., 0.) && item.spin == 0. {
                item.deformation.rest();
            }
            if held == Some(i) {
                continue;
            }
            item.center.0 += item.velocity.0 * dt;
            item.center.1 += item.velocity.1 * dt;
            item.angle = (item.angle + item.spin * dt + std::f32::consts::PI)
                .rem_euclid(std::f32::consts::TAU)
                - std::f32::consts::PI;
            item.velocity.0 *= friction;
            item.velocity.1 *= friction;
            item.spin *= angular_friction;
            if item.velocity.0.hypot(item.velocity.1) < MIN_SPEED {
                item.velocity = (0., 0.);
            }
            if item.spin.abs() < 0.04 {
                item.spin = 0.;
            }
            item.keep_inside(bounds, unit);
        }
        for left in 0..self.items.len() {
            let (before, after) = self.items.split_at_mut(left + 1);
            for (offset, b) in after.iter_mut().enumerate() {
                let a = &mut before[left];
                let a_held = held == Some(left);
                let b_held = held == Some(left + 1 + offset);
                let (aw, ah) = a.extent(unit);
                let (bw, bh) = b.extent(unit);
                let (dx, dy) = (b.center.0 - a.center.0, b.center.1 - a.center.1);
                let gap = if a.from_board && b.from_board { 0. } else { gap };
                let (ox, oy) = (aw + bw + gap - dx.abs(), ah + bh + gap - dy.abs());
                if ox <= 0. || oy <= 0. {
                    continue;
                }
                let (nx, ny, overlap) = if ox <= oy {
                    (dx.signum(), 0., ox)
                } else {
                    (0., dy.signum(), oy)
                };
                let av = if a_held { drag_velocity } else { a.velocity };
                let bv = if b_held { drag_velocity } else { b.velocity };
                let relative = (bv.0 - av.0) * nx + (bv.1 - av.1) * ny;
                let soft = a.material.softness > 0. || b.material.softness > 0.;
                let factor = if soft {
                    let left = a.deformation.response(a.material);
                    let right = b.deformation.response(b.material);
                    0.5 * (1. + left.pair_restitution(right))
                } else {
                    RESTITUTION
                };
                let impulse = (-relative * factor).max(0.);
                let spin = (impulse * 0.004).min(2.6) * (nx + 0.2).signum();
                for (item, held, other_held, sign) in
                    [(a, a_held, b_held, -1.), (b, b_held, a_held, 1.)]
                {
                    item.impact(impulse, [nx * sign, ny * sign]);
                    if held {
                        continue;
                    }
                    let push = sign * overlap * if other_held { 1. } else { 0.5 };
                    item.center.0 += nx * push;
                    item.center.1 += ny * push;
                    item.velocity.0 += nx * impulse * sign;
                    item.velocity.1 += ny * impulse * sign;
                    item.spin = if item.material.kind == keycap_spec::SpecialKind::Yarn {
                        0.
                    } else {
                        (item.spin + spin * sign).clamp(-4.6, 4.6)
                    };
                    item.keep_inside(bounds, unit);
                }
            }
        }
    }
}

fn footprint(items: &[Item]) -> Rect {
    items.iter().map(|item| {
        let (w, h) = item.extent(1.);
        Rect::new(item.center.0 - w, item.center.1 - h, 2. * w, 2. * h)
    }).reduce(Rect::union).unwrap()
}

pub(super) fn center(rect: Rect) -> Point {
    (rect.x + rect.w / 2., rect.y + rect.h / 2.)
}

fn virtual_range(rects: &[Rect], unit: f32) -> Option<Rect> {
    if rects.len() <= 2 {
        return rects.iter().copied().reduce(Rect::union);
    }
    let mut furthest = -1.;
    let mut pair = (center(rects[0]), center(rects[0]));
    for (i, rect) in rects.iter().enumerate() {
        let a = center(*rect);
        for other in &rects[i + 1..] {
            let b = center(*other);
            let distance = (a.0 - b.0).powi(2) + (a.1 - b.1).powi(2);
            if distance > furthest {
                furthest = distance;
                pair = (a, b);
            }
        }
    }
    // Godot uses the farthest pair's centers plus half a 1U cap on each side.
    let (a, b) = pair;
    Some(Rect::new(
        a.0.min(b.0) - unit / 2.,
        a.1.min(b.1) - unit / 2.,
        (a.0 - b.0).abs() + unit,
        (a.1 - b.1).abs() + unit,
    ))
}

impl BenchState {
    #[cfg(test)]
    pub(super) fn fixture_cap(&mut self, cap: Cap) -> Rect {
        let bounds = self.pattern_bounds();
        self.processing
            .pattern_tray
            .insert(cap, center(bounds), bounds);
        self.fixture_face()
    }

    #[cfg(test)]
    pub(super) fn fixture_face(&self) -> Rect {
        let t = &self.processing.pattern_tray;
        self.board_state.tray_project(
            t.items[t.single().unwrap()].rect(t.fitted_unit(self.pattern_bounds())),
        )
    }

    pub(super) fn pattern_bounds(&self) -> Rect {
        let rect = self.board_state.station_rect();
        Rect::new(rect.x + 10., rect.y + 10., rect.w - 20., rect.h - 20.)
    }

    pub(super) fn pattern_hit(&self, at: Point) -> Hit {
        self.processing
            .pattern_tray
            .at(
                self.board_state.tray_point(at),
                self.processing.pattern_tray.fitted_unit(self.pattern_bounds()),
            )
            .map_or(Hit::PatternSurface, Hit::PatternItem)
    }

    pub fn change_workbench_tool(&mut self, tool: Tool) {
        self.stop_tool_press();
        self.processing.pattern_tray.cancel(self.pattern_bounds());
        self.hand.tool = None;
        if tool != self.processing.tool {
            self.processing.highlight_layer = false;
            self.processing.effect = if tool == Tool::Effects {
                let current = self
                    .processing
                    .pattern_cap()
                    .and_then(|cap| cap.style["surface_finish"]["effect"].as_str());
                self.available_effects()
                    .into_iter()
                    .map(|(_, code)| code)
                    .find(|&code| Some(code) == current)
                    .unwrap_or("print")
            } else {
                "print"
            };
            self.processing.spray_snapshot = None;
        }
        self.processing.tool = tool;
    }

    pub(super) fn focus_tray_item(&mut self, index: usize) {
        if self.processing.pattern_tray.single() != Some(index) {
            self.processing.pattern_tray.select(index, false);
            self.processing.select_pattern_layer();
        }
    }

    // Unproject the cursor onto the individual cap, including its rotation.
    pub(super) fn tray_uv(&self, index: usize, at: Point) -> Point {
        let item = &self.processing.pattern_tray.items[index];
        let rect = item.rect(self.processing.pattern_tray.fitted_unit(self.pattern_bounds()));
        let (x, y) = self.board_state.tray_point(at);
        let scale = item.deformation.scale();
        let dx = (x - item.center.0) / scale.x;
        let dy = (y - item.center.1) / scale.y;
        let (sin, cos) = item.angle.sin_cos();
        (
            0.5 + (cos * dx + sin * dy) / rect.w,
            0.5 + (cos * dy - sin * dx) / rect.h,
        )
    }

    pub(super) fn original_frame(&self, cap: &Cap) -> Option<Rect> {
        if cap.layout != self.layout {
            return None;
        }
        let origin = cap.origin.as_ref()?;
        let slots = &self.board_state.slots;
        let first = slots.first()?.fitted;
        let pitch = first.w.min(first.h);
        let r = slots
            .iter()
            .find(|s| s.id == origin.slot && s.binding == origin.key)?
            .fitted;
        Some(Rect::new(
            (r.x - first.x) / pitch,
            (r.y - first.y) / pitch,
            r.w / pitch,
            r.h / pitch,
        ))
    }

    // Keep the guide and the physical caps aligned when adding an original
    // key to a cut. A user's manual rearrangement still takes precedence.
    fn aligned_tray_positions(&self, bounds: Rect) -> Option<Vec<Point>> {
        let tray = &self.processing.pattern_tray;
        let unit = tray.fitted_unit(bounds);
        let mut offset = None;
        tray.items
            .iter()
            .map(|item| {
                let p = center(self.original_frame(&item.cap)?);
                let dx = item.center.0 - p.0 * unit;
                let dy = item.center.1 - p.1 * unit;
                let (x, y) = *offset.get_or_insert((dx, dy));
                (item.from_board
                    && item.angle == 0.
                    && (x - dx).abs() < 0.01
                    && (y - dy).abs() < 0.01)
                    .then_some(p)
            })
            .collect()
    }

    #[cfg(feature = "ui")]
    pub(crate) fn send_slots_to_tray(&mut self, indices: &[usize]) -> bool {
        let incoming: Vec<_> = indices
            .iter()
            .filter_map(|&i| {
                let slot = self.board_state.slots.get(i)?;
                if self.is_lifted(&slot.id) {
                    return None;
                }
                let cap = self.cap_for_slot(slot)?;
                let p = center(self.original_frame(&cap)?);
                let mut item = PatternTray::new_item(cap, p);
                item.from_board = true;
                Some(item)
            })
            .collect();
        if incoming.is_empty() {
            return false;
        }
        let bounds = self.pattern_bounds();
        let aligned = self.aligned_tray_positions(bounds);
        self.stop_tool_press();
        self.cancel_pattern_drag();
        let tray = &mut self.processing.pattern_tray;
        if let Some(positions) = &aligned {
            for (item, &p) in tray.items.iter_mut().zip(positions) {
                item.center = p;
            }
        }
        tray.add_group(incoming, bounds, aligned.is_some());
        self.board_state.reset_tray_zoom();
        self.processing.select_pattern_layer();
        true
    }

    pub(super) fn drop_on_pattern_tray(&mut self, cap: Cap) -> bool {
        let bounds = self.pattern_bounds();
        let tray = &self.processing.pattern_tray;
        // On the text page a new cap joins the keys already being edited.
        let extend = self.processing.tool == Tool::Text && tray.items.iter().any(|i| i.selected);
        let original = tray
            .items
            .iter()
            .filter(|i| i.selected)
            .all(|i| self.original_frame(&i.cap).is_some());
        let area = self.original_frame(&cap).filter(|_| extend && original);
        if let Some(area) = area
            && let Some(positions) = self.aligned_tray_positions(bounds)
        {
            let mut item = PatternTray::new_item(cap, center(area));
            item.from_board = true;
            item.selected = true;
            let tray = &mut self.processing.pattern_tray;
            for (old, p) in tray.items.iter_mut().zip(positions) {
                old.center = p;
            }
            tray.items.push(item);
            tray.fit_group(bounds);
            tray.active_layer = None;
            self.board_state.reset_tray_zoom();
        } else {
            let selected = extend.then(|| tray.items.iter().map(|i| i.selected).collect::<Vec<_>>());
            let at = self.board_state.tray_point(self.hand.cursor);
            let tray = &mut self.processing.pattern_tray;
            tray.insert(cap, at, bounds);
            if let Some(previous) = selected {
                for (old, active) in tray.items.iter_mut().zip(previous) {
                    old.selected = active;
                }
            }
        }
        self.processing.select_pattern_layer();
        true
    }

    pub(super) fn resize_pattern_tray(&mut self) {
        let bounds = self.pattern_bounds();
        let tray = &mut self.processing.pattern_tray;
        if let Some((old, scale)) = tray.fit.filter(|(old, _)| *old != bounds) {
            let unit = PatternTray::unit(old) * scale;
            for item in &mut tray.items {
                item.center = ((item.center.0 - old.x) / unit, (item.center.1 - old.y) / unit);
            }
            tray.fit_group(bounds);
        }
        tray.step(bounds, 0., (0., 0.));
    }

    pub(super) fn cancel_pattern_drag(&mut self) -> bool {
        self.processing.pattern_tray.cancel(self.pattern_bounds())
    }

    pub(super) fn pattern_pointer(
        &mut self,
        kind: PointerAction,
        hit: Hit,
        at: Point,
        additive: bool,
    ) -> bool {
        let screen = at;
        let at = self.board_state.tray_point(screen);
        let now = Instant::now();
        let bounds = self.pattern_bounds();
        if self.processing.pattern_tray.drag.is_some() {
            match kind {
                PointerAction::Motion => {
                    let velocity = self.processing.pattern_tray.track(at, now);
                    self.processing.pattern_tray.step(bounds, 0., velocity);
                }
                PointerAction::PrimaryUp => {
                    let velocity = self.processing.pattern_tray.track(at, now);
                    let drag = self.processing.pattern_tray.drag.take().unwrap();
                    if self.board_state.station_rect().contains(screen.0, screen.1) {
                        let item = &mut self.processing.pattern_tray.items[drag.index];
                        item.velocity = velocity;
                        item.spin = ((velocity.0 - velocity.1 * 0.28) * 0.0048).clamp(-4.2, 4.2);
                        self.processing.pattern_tray.step(bounds, 0., (0., 0.));
                    } else if !self.extract_pattern_cap(drag.index, hit) {
                        self.processing.pattern_tray.items[drag.index].center = drag.start;
                        self.processing.pattern_tray.step(bounds, 0., (0., 0.));
                    }
                }
                PointerAction::Cancel => {
                    self.cancel_pattern_drag();
                }
                _ => {}
            }
            return true;
        }
        if self.hand.held.is_some() {
            return false;
        }
        match (kind, hit) {
            (PointerAction::PrimaryDown, Hit::PatternItem(index)) => {
                let changed = additive || self.processing.pattern_tray.single() != Some(index);
                self.processing.pattern_tray.begin(index, at, additive, now);
                if changed {
                    self.processing.select_pattern_layer();
                }
                true
            }
            (PointerAction::SecondaryDown, Hit::PatternItem(index)) => {
                self.return_pattern_cap(index)
            }
            _ => false,
        }
    }

    pub(super) fn extract_pattern_cap(&mut self, index: usize, hit: Hit) -> bool {
        let cap = &self.processing.pattern_tray.items[index].cap;
        match hit {
            Hit::Key(_) | Hit::Board if cap.origin.is_some() => self.return_pattern_cap(index),
            Hit::Tray(slot) if self.prepare_box.cells[slot].is_none() => {
                let mut cap = self.processing.pattern_tray.remove(index);
                cap.home = Some(slot);
                self.prepare_box.cells[slot] = Some(cap);
                self.placed += 1;
                self.processing.select_pattern_layer();
                true
            }
            Hit::Key(i)
                if !self.board_state.slots[i].binding.is_empty()
                    && !self.is_lifted(&self.board_state.slots[i].id) =>
            {
                let cap = self.processing.pattern_tray.remove(index);
                let key = self.board_state.slots[i].binding.clone();
                let layout = self.layout.clone();
                self.install(&cap, &layout, &key);
                self.save_profile();
                self.processing.select_pattern_layer();
                true
            }
            _ => false,
        }
    }

    fn return_pattern_cap(&mut self, index: usize) -> bool {
        let item = &self.processing.pattern_tray.items[index];
        if item.cap.origin.is_none() && self.prepare_box.cells.iter().all(Option::is_some) {
            self.status = "准备盒已满，腾出一格即可归位。".into();
            return true;
        }
        let start = self
            .board_state
            .tray_project(item.rect(self.processing.pattern_tray.fitted_unit(self.pattern_bounds())));
        let cap = self.processing.pattern_tray.remove(index);
        self.return_cap(cap, Some(start));
        self.processing.select_pattern_layer();
        true
    }

    pub(super) fn return_pattern_selection(&mut self) {
        if let Some(index) = self.processing.pattern_tray.single() {
            self.return_pattern_cap(index);
            return;
        }
        // Commit a set of original caps together, retaining loose catalogue samples.
        let mut dirty = false;
        let selected: Vec<_> = self
            .processing
            .pattern_tray
            .items
            .iter()
            .enumerate()
            .filter_map(|(i, item)| (item.selected && item.cap.origin.is_some()).then_some(i))
            .collect();
        for i in selected.into_iter().rev() {
            let cap = self.processing.pattern_tray.remove(i);
            let origin = cap.origin.as_ref().unwrap();
            if cap.edited {
                self.install(&cap, &cap.layout, &origin.key);
                dirty = true;
            }
        }
        if dirty {
            self.save_profile();
        }
        self.processing.select_pattern_layer();
    }

    pub(super) fn return_pattern_origins(&mut self) {
        self.cancel_pattern_drag();
        for index in (0..self.processing.pattern_tray.items.len()).rev() {
            if self.processing.pattern_tray.items[index]
                .cap
                .origin
                .is_some()
            {
                let cap = self.processing.pattern_tray.remove(index);
                self.return_cap(cap, None);
            }
        }
    }

    pub(super) fn pattern_has_selection(&self) -> bool {
        self.processing.pattern_tray.items.iter().any(|item| item.selected)
    }

    pub(super) fn choose_tray_pattern(&mut self) {
        self.processing.pattern_tray.active_layer = None;
    }

    pub(super) fn print_pattern_tray(&mut self) {
        self.apply_tray_pattern(None);
    }

    pub(super) fn stamp_tray_pattern(&mut self, index: usize, at: Point) -> bool {
        let tray = &mut self.processing.pattern_tray;
        if !tray.items[index].selected {
            tray.select(index, false);
        }
        self.apply_tray_pattern(Some(self.board_state.tray_point(at)));
        true
    }

    fn apply_tray_pattern(&mut self, at: Option<Point>) {
        let Some(pattern) = self.processing.pattern.clone() else {
            self.status = "先导入并选择一张图案。".into();
            return;
        };
        let unit = self.processing.pattern_tray.fitted_unit(self.pattern_bounds());
        let selected: Vec<_> = self
            .processing
            .pattern_tray
            .items
            .iter()
            .enumerate()
            .filter(|(_, item)| item.selected)
            .map(|(index, item)| {
                let original = item.cap.origin.as_ref().and_then(|o| {
                    self.board_state.slots.iter().find(|s| {
                        item.cap.layout == self.layout && s.id == o.slot && s.binding == o.key
                    })
                });
                (index, item.rect(unit), original.map(|s| s.fitted))
            })
            .collect();
        if selected.is_empty() {
            self.status = "先选中浅盘里的键帽。".into();
            return;
        }
        let Some(pattern) = self.pattern_for_effect(pattern) else {
            return;
        };
        // A hand stamp follows the tray. Apply only measures original slots,
        // so adding a loose sample never changes the keyboard crop.
        let frame = if at.is_some() {
            let rects: Vec<_> = selected.iter().map(|&(_, r, _)| r).collect();
            virtual_range(&rects, unit)
        } else {
            selected.iter().filter_map(|&(_, _, slot)| slot).reduce(Rect::union)
        };
        let zoom = self.processing.pattern_scale.clamp(0.25, 4.);
        let image = frame.map(|frame| {
            let (cx, cy) = center(frame);
            let (x, y) = at.unwrap_or((
                cx + self.processing.pattern_offset.0,
                cy + self.processing.pattern_offset.1,
            ));
            let (w, h) = Self::fit_image(&pattern, frame.w, frame.h, zoom);
            (x, y, w, h)
        });
        let uid = new_id("pattern_layer");
        let layer_number = 1 + selected
            .iter()
            .flat_map(|&(i, _, _)| entries(&self.processing.pattern_tray.items[i].cap.style["stamps"]))
            .filter_map(|record| record["layer_number"].as_u64())
            .max()
            .unwrap_or(0);
        for &(index, rect, slot) in &selected {
            let item = &self.processing.pattern_tray.items[index];
            let mut record = if let (Some((x, y, w, h)), Some(_)) = (image, at) {
                let (sin, cos) = item.angle.sin_cos();
                let offset = (x - item.center.0, y - item.center.1);
                let mut stamp = self.processing.pattern_record(
                    &pattern,
                    cos * offset.0 + sin * offset.1 + rect.w / 2.,
                    cos * offset.1 - sin * offset.0 + rect.h / 2.,
                    rect.w, rect.h, w, h,
                );
                stamp["rotation"] = json!(self.processing.pattern_rotation.to_radians() - item.angle);
                stamp
            } else if let (Some((x, y, w, h)), Some(r)) = (image, slot) {
                let scale = 86.4 / r.w.min(r.h);
                self.processing.pattern_record(
                    &pattern, (x - r.x) * scale, (y - r.y) * scale,
                    r.w * scale, r.h * scale, w * scale, h * scale,
                )
            } else {
                let scale = 86.4 / rect.w.min(rect.h);
                let (sw, sh) = (rect.w * scale, rect.h * scale);
                let iw = super::number(&pattern, "width", 1.).max(1.);
                let ih = super::number(&pattern, "height", 1.).max(1.);
                let flat = matches!(item.cap.style["profile"].as_str(), Some("flat" | "membrane"));
                let [left, top, right, bottom] = keycap_spec::face_insets(flat).map(|v| v * 86.4);
                // Inset enough to keep the corners of a rectangular print
                // inside the rounded crown, even when the artwork is rotated.
                let (sin, cos) = self.processing.pattern_rotation.to_radians().sin_cos();
                let rw = iw * cos.abs() + ih * sin.abs();
                let rh = ih * cos.abs() + iw * sin.abs();
                let fit = ((sw - left - right - 5.) / rw)
                    .min((sh - top - bottom - 5.) / rh) * zoom;
                self.processing.pattern_record(
                    &pattern,
                    (sw + left - right) * 0.5 + self.processing.pattern_offset.0,
                    (sh + top - bottom) * 0.5 + self.processing.pattern_offset.1,
                    sw, sh, iw * fit, ih * fit,
                )
            };
            let item = &mut self.processing.pattern_tray.items[index];
            item.cap.style["blank"] = json!(false);
            item.cap
                .style
                .as_object_mut()
                .unwrap()
                .remove("workbench_reuse_id");
            let stamps = list(&mut item.cap.style["stamps"]);
            self.processing.layer[1] = stamps.len();
            record["layer_uid"] = json!(uid);
            record["layer_number"] = json!(layer_number);
            record["layer_order"] = json!(stamps.len());
            stamps.push(record);
            item.cap.edited = true;
        }
        self.processing.select_pattern_layer();
    }

    pub fn pattern_dragging(&self) -> bool {
        self.processing.pattern_tray.drag.is_some()
    }

    pub fn advance_pattern_tray(&mut self, dt: f32) -> bool {
        let bounds = self.pattern_bounds();
        let steps = (dt.clamp(0., 0.05) / (1. / 120.)).ceil().max(1.) as usize;
        let step = dt.clamp(0., 0.05) / steps as f32;
        for _ in 0..steps {
            self.processing.pattern_tray.step(bounds, step, (0., 0.));
        }
        self.processing.pattern_tray.moving()
    }

    pub fn dragged_pattern_index(&self) -> Option<usize> {
        self.processing
            .pattern_tray
            .drag
            .as_ref()
            .map(|drag| drag.index)
    }
}

impl ProcessingStation {
    pub(super) fn pattern_cap(&self) -> Option<&Cap> {
        self.pattern_tray
            .single()
            .map(|index| &self.pattern_tray.items[index].cap)
    }

    pub(super) fn pattern_cap_mut(&mut self) -> Option<&mut Cap> {
        let i = self.pattern_tray.single()?;
        let item = &mut self.pattern_tray.items[i];

        Some(&mut item.cap)
    }

    // Multi-selection exposes only the prints present on every selected cap.
    // Their array offsets may differ when a cap also has private decorations.
    pub(super) fn shared_layers(&self) -> Vec<&serde_json::Value> {
        let mut selected = self.pattern_tray.items.iter().filter(|item| item.selected);
        let Some(first) = selected.next() else {
            return vec![];
        };
        let mut layers: Vec<_> = entries(&first.cap.style["stamps"])
            .iter()
            .filter(|r| r["layer_uid"].is_string())
            .collect();
        for item in selected {
            let stamps = entries(&item.cap.style["stamps"]);
            layers.retain(|r| stamps.iter().any(|s| s["layer_uid"] == r["layer_uid"]));
        }
        layers
    }

    pub(super) fn choose_layer(&mut self, index: usize) {
        self.layer[1] = index;
        if self.pattern_cap().is_none() {
            self.pattern_tray.active_layer = self
                .shared_layers()
                .get(index)
                .and_then(|r| r["layer_uid"].as_str())
                .map(str::to_owned);
        }
    }

    pub(super) fn select_pattern_layer(&mut self) {
        self.text_draft = None;
        self.spray_snapshot = None;
        self.spray_layer_selected = false;
        self.highlight_layer = false;
        self.layer[0] = self
            .pattern_cap()
            .map_or(0, |c| c.text_rows().len().saturating_sub(1));

        let len = self.pattern_cap().map_or_else(
            || self.shared_layers().len(),
            |c| entries(&c.style["stamps"]).len(),
        );
        self.choose_layer(len.saturating_sub(1));
    }

    pub(super) fn change_shared_layers(&mut self, delta: Option<i32>) {
        let ids: Vec<_> = self
            .shared_layers()
            .iter()
            .map(|s| s["layer_uid"].clone())
            .collect();
        let index = self.layer[1];
        if index >= ids.len() {
            return;
        }
        let target = delta.map_or(index.saturating_sub(1), |n| (index as i32 + n) as usize);
        if target >= ids.len() {
            return;
        }
        for item in self.pattern_tray.items.iter_mut().filter(|i| i.selected) {
            let style = &mut item.cap.style;
            let stamps = style["stamps"].as_array_mut().unwrap();
            let position = |i: usize| {
                stamps
                    .iter()
                    .position(|r| r["layer_uid"] == ids[i])
                    .unwrap()
            };
            let from = position(index);
            if delta.is_some() {
                let to = position(target);
                let record = stamps.remove(from);
                stamps.insert(to, record);
            } else {
                stamps.remove(from);
            }
            for (order, record) in stamps.iter_mut().enumerate().filter(|(_, r)| r.is_object()) {
                record["layer_order"] = json!(order);
            }
            item.cap.edited = true;
            style.as_object_mut().unwrap().remove("workbench_reuse_id");
        }
        self.choose_layer(target);
    }

    pub(super) fn edit_pattern_tray_layers(
        &mut self,
        mut edit: impl FnMut(&mut serde_json::Value),
    ) {
        let single = self.pattern_tray.single();
        let uid = self.pattern_tray.active_layer.as_deref();
        for (i, item) in self
            .pattern_tray
            .items
            .iter_mut()
            .enumerate()
            .filter(|(_, item)| item.selected)
        {
            let Some(stamps) = item.cap.style["stamps"].as_array_mut() else {
                continue;
            };
            let record = if single == Some(i) {
                stamps.get_mut(self.layer[1])
            } else {
                stamps
                    .iter_mut()
                    .find(|record| uid.is_some() && record["layer_uid"].as_str() == uid)
            };
            if let Some(record) = record {
                edit(record);
                item.cap.edited = true;
                item.cap
                    .style
                    .as_object_mut()
                    .unwrap()
                    .remove("workbench_reuse_id");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    fn sample_cap() -> Cap {
        Cap {
            style: json!({}),
            layout: "full_104".into(),
            legend: "A".into(),
            origin: None,
            home: None,
            ratio: 1.,
            edited: false,
            tag: None,
        }
    }

    #[test]
    fn batch_fit_preserves_small_caps_and_packs_a_full_mixed_keyboard() {
        let bounds = Rect::new(0., 0., 270., 135.);
        let mut tray = PatternTray::default();
        tray.insert(sample_cap(), (100., 70.), bounds);
        let existing = tray.items[0].center;
        tray.add_group(vec![PatternTray::new_item(sample_cap(), (0., 0.))], bounds, false);
        assert_eq!(tray.items[0].center, existing);
        assert_eq!(tray.fitted_unit(bounds), PatternTray::unit(bounds));
        assert!(!tray.items[0].selected);
        assert!(tray.items[1].selected);

        let mut long = sample_cap();
        long.ratio = 6.25;
        let mut vertical = sample_cap();
        vertical.ratio = 0.5;
        let mut caps: Vec<_> = (0..100).map(|i| PatternTray::new_item(
            sample_cap(), ((i % 10) as f32 * 1.1, (i / 10) as f32 * 1.1)
        )).collect();
        caps.push(PatternTray::new_item(long, (2., 11.)));
        caps.push(PatternTray::new_item(vertical, (6., 11.6)));
        tray.add_group(caps, bounds, false);
        assert_eq!(tray.items.len(), 104);
        assert!(tray.items[..2].iter().all(|item| !item.selected));
        assert!(tray.items[2..].iter().all(|item| item.selected));

        tray.insert(sample_cap(), center(bounds), bounds);
        assert_eq!(tray.items.len(), 105);
        let unit = tray.fitted_unit(bounds);
        assert!(unit < PatternTray::unit(bounds));
        let gap = GAP * tray.scale();
        for (i, item) in tray.items.iter().enumerate() {
            let (hw, hh) = item.extent(unit);
            let (x, y) = item.center;
            assert!(x - hw >= -0.01 && x + hw <= bounds.w + 0.01);
            assert!(y - hh >= -0.01 && y + hh <= bounds.h + 0.01);
            assert_eq!(tray.at(item.center, unit), Some(i));
            for other in &tray.items[..i] {
                let (ow, oh) = other.extent(unit);
                assert!((x - other.center.0).abs() >= hw + ow + gap - 0.01
                    || (y - other.center.1).abs() >= hh + oh + gap - 0.01);
            }
        }
        while !tray.items.is_empty() {
            tray.remove(0);
        }
        assert_eq!(tray.fitted_unit(bounds), PatternTray::unit(bounds));
    }

    #[test]
    fn virtual_print_range_uses_the_farthest_pair_at_three_caps() {
        let a = Rect::new(10., 20., 40., 20.);
        let b = Rect::new(130., 20., 40., 20.);
        let c = Rect::new(75., 65., 30., 30.);
        let bounds = |rects: &[Rect]| virtual_range(rects, 30.).map(|r| (r.x, r.y, r.w, r.h));
        assert_eq!(bounds(&[]), None);
        assert_eq!(bounds(&[a]), Some((10., 20., 40., 20.)));
        assert_eq!(bounds(&[a, b]), Some((10., 20., 160., 20.)));
        assert_eq!(bounds(&[a, b, c]), Some((15., 15., 150., 30.)));
    }

    #[test]
    fn collision_transfers_motion_and_stops_after_friction() {
        let bounds = Rect::new(0., 0., 270., 135.);
        let mut tray = PatternTray::default();
        tray.insert(sample_cap(), (60., 67.5), bounds);
        tray.insert(sample_cap(), (115., 67.5), bounds);
        tray.items[0].velocity = (600., 0.);
        for _ in 0..6 {
            tray.step(bounds, 1. / 120., (0., 0.));
        }
        assert!(tray.items[1].velocity.0 > 250., "impact transfers velocity");
        assert_ne!(tray.items[1].angle, 0.);
        let mut bounced = false;
        for _ in 0..1200 {
            tray.step(bounds, 1. / 120., (0., 0.));
            bounced |= tray.items[1].velocity.0 < 0.;
            let unit = PatternTray::unit(bounds);
            for item in &tray.items {
                let (hw, hh) = item.extent(unit);
                assert!(item.center.0 - hw >= -0.001 && item.center.0 + hw <= 270.001);
                assert!(item.center.1 - hh >= -0.001 && item.center.1 + hh <= 135.001);
            }
        }
        assert!(bounced, "cap bounces off the far wall");
        assert!(!tray.moving(), "translation and rotation both settle");
    }

    #[test]
    fn jelly_squashes_on_tray_contacts_and_springs_back() {
        let bounds = Rect::new(0., 0., 270., 135.);
        let mut tray = PatternTray::default();
        let mut soft = sample_cap();
        soft.style = json!({"material":"custom","base_material":"special","special_kind":"jelly"});
        tray.insert(soft, (60., 67.5), bounds);
        tray.insert(sample_cap(), (115., 67.5), bounds);
        tray.items[0].velocity = (600., 0.);
        for _ in 0..8 {
            tray.step(bounds, 1. / 120., (0., 0.));
        }
        let scale = tray.items[0].deformation.scale();
        assert!(scale.x < 0.94 && scale.y > 1.02, "{scale:?}");
        assert!(!tray.items[1].deformation.moving());
        for _ in 0..1200 {
            tray.step(bounds, 1. / 120., (0., 0.));
        }
        assert!(!tray.moving());
    }

    #[test]
    fn tray_jelly_loses_energy_across_walls_and_rearms_on_pickup() {
        let bounds = Rect::new(0., 0., 270., 135.);
        let mut tray = PatternTray::default();
        let mut cap = sample_cap();
        cap.style = json!({"material":"special","special_kind":"jelly"});
        tray.insert(cap, (238., 67.), bounds);
        tray.items[0].velocity = (MAX_SPEED, 0.);
        let mut ratios = vec![];
        for _ in 0..600 {
            let before = tray.items[0].velocity.0;
            tray.step(bounds, 1. / 120., (0., 0.));
            let after = tray.items[0].velocity.0;
            if before * after < 0. {
                ratios.push(-after / before);
            }
            if ratios.len() == 2 {
                break;
            }
        }
        eprintln!("浅盘果冻两次回弹速度比 {ratios:?}");
        assert_eq!(ratios.len(), 2);
        assert!((0.80..0.83).contains(&ratios[0]));
        assert!((0.45..0.50).contains(&ratios[1]));
        tray.begin(0, tray.items[0].center, false, Instant::now());
        let item = &tray.items[0];
        assert_eq!(item.deformation.response(item.material), item.material);
    }

    #[test]
    fn soft_textiles_stay_editable_even_at_maximum_throw_speed() {
        let bounds = Rect::new(0., 0., 270., 135.);
        for (kind, range) in [("yarn", 0.599..0.61), ("lace", 0.15..0.18)] {
            let mut tray = PatternTray::default();
            let mut cap = sample_cap();
            cap.style = json!({"material":"special","special_kind":kind,"stamps":[{"id":"print"}]});
            let style = cap.style.clone();
            cap.origin = Some(super::super::Origin {
                slot: "A".into(),
                key: "A".into(),
            });
            tray.insert(cap, (221., 67.), bounds);
            tray.items[0].velocity = (MAX_SPEED, 0.);
            let mut min = 1f32;
            for _ in 0..1200 {
                tray.step(bounds, 1. / 120., (0., 0.));
                let bounce = if kind == "yarn" { 0. } else { 0.03 * MAX_SPEED };
                assert!(tray.items[0].velocity.0 >= -bounce);
                let item = &tray.items[0];
                let width = item.deformation.scale().x;
                if width < min {
                    let unit = PatternTray::unit(bounds);
                    let rim = item.center.0 + item.extent(unit).0;
                    assert!((rim - bounds.w).abs() < 4., "gap at the rim: {rim}");
                    assert_eq!(tray.at(item.center, unit), Some(0));
                    if width < range.end {
                        assert_eq!(
                            tray.at((item.center.0 - unit * (width * 0.5 + 0.06), item.center.1), unit),
                            None
                        );
                    }
                    min = width;
                }
            }
            assert!(range.contains(&min), "{kind}: {min}");
            if kind == "yarn" {
                assert!(!tray.moving());
                let center = tray.items[0].center;
                tray.begin(0, center, false, Instant::now());
                assert_eq!(tray.items[0].deformation.scale().x, min);
            }
            assert_eq!(tray.items.len(), 1);
            assert_eq!(tray.items[0].cap.style, style);
            let origin = tray.items[0].cap.origin.as_ref().unwrap();
            assert_eq!((&*origin.slot, &*origin.key), ("A", "A"));
            assert!(!tray.moving());
        }
    }

    #[test]
    fn release_velocity_expires_when_pointer_pauses() {
        let bounds = Rect::new(0., 0., 270., 135.);
        let mut tray = PatternTray::default();
        tray.insert(sample_cap(), (80., 50.), bounds);
        tray.items[0].angle = 0.6;
        let start = Instant::now();
        tray.begin(0, (78., 46.), false, start);
        assert_eq!(tray.items[0].angle, 0.);
        let motion = start + Duration::from_millis(20);
        assert_eq!(tray.track((90., 46.), motion), (600., 0.));
        assert_eq!(tray.items[0].center, (92., 50.));
        assert_eq!(
            tray.track((90., 46.), motion + Duration::from_millis(100)),
            (0., 0.)
        );
        assert!(tray.cancel(bounds));
        assert_eq!(tray.items[0].center, (80., 50.));
    }
}
