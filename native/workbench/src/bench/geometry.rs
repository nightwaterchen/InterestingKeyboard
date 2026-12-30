use super::{BenchState, Cap, Hand, Rect, Slot};
use crate::{SheetKind, Tab, Tool, layout};

pub(super) const PREVIEW_SIDE: f32 = 52.;

impl LayoutBoard {
    pub(super) fn machine(&self) -> Rect {
        let width = (self.width * 0.355).clamp(354., 740.);
        // No title bar: both housings start at the top margin.
        Rect::new(12., 12., width, self.height - 24.)
    }

    pub(super) fn board(&self) -> Rect {
        let machine = self.machine();
        // A 12 px gap between the housings, then the plate's 12 px inset.
        let x = machine.x + machine.w + 24.;
        // Below the two bars at the top of the right housing: the category
        // tabs with Settings / Save, then the layout toolbar.
        Rect::new(x, 118., self.width - x - 24., self.height - 142.)
    }

    pub(super) fn tray_rect(&self, index: usize) -> Rect {
        let machine = self.machine();
        let pitch = (machine.w - 36.) / 9.;
        let size = pitch.min(70.) - 5.;
        Rect::new(
            machine.x + 18. + index as f32 * pitch + (pitch - size) * 0.5,
            TRAY_CUT - size - 4.,
            size,
            size + 3.,
        )
    }

    pub(super) fn tool_rect(&self, tool: Tool) -> Rect {
        let machine = self.machine();
        let row = match tool {
            Tool::Material => 0.,
            Tool::Text => 1.,
            Tool::Color => 2.,
            Tool::Pattern => 3.,
            Tool::Effects => 4.,
        };
        let h = (self.height - 198. - 24. - 4. * 7.) / 5.;
        Rect::new(machine.x + 12., 198. + row * (h + 7.), machine.w * 0.193, h)
    }

    pub(super) fn station_rect(&self) -> Rect {
        let machine = self.machine();
        let inset = 22. + machine.w * 0.193;
        let height = (154. + (self.height - 650.) * 0.50).clamp(154., 316.);
        Rect::new(machine.x + inset, 198., machine.w - inset - 12., height)
    }

    // Tray physics, print placement and history use unscaled coordinates.
    pub(super) fn tray_project(&self, r: Rect) -> Rect {
        self.station_zoom.project(r)
    }

    pub(super) fn tray_point(&self, (x, y): (f32, f32)) -> (f32, f32) {
        let z = self.station_zoom;
        ((x - z.x) / z.factor, (y - z.y) / z.factor)
    }

    pub(super) fn tray_scale(&self) -> f32 {
        self.station_zoom.factor
    }

    pub(super) fn reset_tray_zoom(&mut self) {
        self.station_zoom = Zoom::FIT;
    }

    pub(super) fn zoom_tray(&mut self, steps: f32, x: f32, y: f32) {
        let old = self.tray_point((x, y));
        let factor = (self.station_zoom.factor * 1.16_f32.powf(steps)).clamp(1., 5.);
        self.station_zoom = Zoom {
            factor,
            x: x - old.0 * factor,
            y: y - old.1 * factor,
        };
        self.pan_tray(0., 0.);
    }

    pub(super) fn pan_tray(&mut self, dx: f32, dy: f32) {
        let r = self.station_rect();
        let z = &mut self.station_zoom;
        let k = 1. - z.factor;
        z.x = (z.x + dx).clamp((r.x + r.w) * k, r.x * k);
        z.y = (z.y + dy).clamp((r.y + r.h) * k, r.y * k);
    }
}

impl Hand {
    pub(super) fn hand_rect(&self, cap: &Cap) -> Rect {
        self.hand_rect_at(cap, self.cursor)
    }

    pub(super) fn hand_rect_at(&self, cap: &Cap, cursor: (f32, f32)) -> Rect {
        let h = if cap.origin.is_some() { 54. } else { 49. };
        Rect::new(
            cursor.0 - self.grab.0 * h * cap.ratio,
            cursor.1 - self.grab.1 * h,
            h * cap.ratio,
            h,
        )
    }
}

impl BenchState {
    pub(super) fn hit(&self, x: f32, y: f32) -> Hit {
        for i in 0..9 {
            let rect = self.board_state.tray_rect(i);
            if rect.contains(x, y) {
                return Hit::Tray(i);
            }
            if let Some(cap) = &self.prepare_box.cells[i] {
                if cap.ratio > LONG_CAP_RATIO
                    && !self.prepare_box.motion.inserting(i)
                    && y < TRAY_CUT
                {
                    let long = self
                        .board_state
                        .tray_face(i, cap)
                        .translated(0., -self.prepare_box.motion.lift_at(i));
                    if long.contains(x, y) {
                        return Hit::Tray(i);
                    }
                }
            }
        }
        if self.board_state.station_rect().contains(x, y) {
            return self.pattern_hit((x, y));
        }
        if !self.board_state.board().contains(x, y) {
            return Hit::None;
        }
        if self.tab != Tab::Layout {
            if let Some((i, _)) = self.catalog.visible.iter().find(|(_, r)| r.contains(x, y)) {
                return Hit::Catalog(*i);
            }
            if let Some((i, _)) = self.presets.visible.iter().find(|(_, r)| r.contains(x, y)) {
                return Hit::Card(*i);
            }
            return Hit::None;
        }
        self.board_state
            .slots
            .iter()
            .rposition(|slot| slot.rect.contains(x, y))
            .map_or(Hit::Board, Hit::Key)
    }
}

impl LayoutBoard {
    pub(super) fn tray_face(&self, i: usize, cap: &Cap) -> Rect {
        let mut face = self.tray_rect(i);
        if cap.ratio > LONG_CAP_RATIO {
            // The pocket hides the excess length. Its width is always one slot.
            face.h = face.w * cap.ratio;
        }
        face
    }

    fn module_bounds(&self) -> Rect {
        self.modules
            .iter()
            .map(|m| m.rect)
            .reduce(Rect::union)
            .unwrap_or_default()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Hit {
    Key(usize),
    Tray(usize),
    PatternSurface,
    PatternItem(usize),
    Catalog(usize),
    Card(usize),
    Board,
    None,
}
pub(super) const TRAY_CUT: f32 = 138.;
pub(super) const LONG_CAP_RATIO: f32 = 1.05;

pub struct BoardPanel {
    pub rect: Rect,
    pub title: String,
    pub kind: SheetKind,
    pub selected: bool,
    pub invalid: bool,
}

impl BenchState {
    pub fn rebuild_board(&mut self) -> Vec<BoardPanel> {
        self.board_state.modules = layout::modules(
            &self.layout,
            &self.files.library["extra_keys"][&self.layout],
            &self.files.library["instances"][&self.layout],
        );
        let board = self.board_state.board();
        let keyboard = layout::is_keyboard(&self.layout);
        if self.board_state.modules.is_empty() {
            self.board_state.slots.clear();
            return Vec::new();
        }
        let bounds = self.board_state.module_bounds();
        let available = Rect::new(board.x + 21., board.y + 13., board.w - 42., board.h - 37.);
        let mut fit = (available.w / bounds.w).min(available.h / bounds.h);
        if !keyboard {
            let cap_max = if keycap_profile::template(&self.layout) == "mouse_device" {
                68.
            } else {
                56.
            };
            fit = fit.min(cap_max);
        }
        self.board_state.scale = fit * self.board_state.zoom.factor;
        let scale = fit;
        let offset = (
            available.x + (available.w - bounds.w * scale) * 0.5,
            available.y + (available.h - bounds.h * scale) * 0.5,
        );
        let transform = |rect: Rect| {
            Rect::new(
                offset.0 + (rect.x - bounds.x) * scale,
                offset.1 + (rect.y - bounds.y) * scale,
                rect.w * scale,
                rect.h * scale,
            )
        };
        let mut panels = Vec::new();
        self.board_state.slots.clear();
        for module in &self.board_state.modules {
            if !keyboard {
                let frame = transform(module.rect);
                if let Some(clipped) = intersect(frame, board) {
                    panels.push(BoardPanel {
                        rect: clipped,
                        title: String::new(),
                        kind: SheetKind::Module,
                        selected: false,
                        invalid: false,
                    });
                    // Add subtle hand-drawn functional zones for mouse and gamepads.
                    let zones: &[(&str, Rect)] = if keycap_profile::template(&self.layout) == "mouse_device" {
                        &[
                            ("主按键区", Rect::new(0.45, 0.95, 5.5, 1.7)),
                            ("滚轮", Rect::new(2.45, 0.0, 1.5, 3.6)),
                        ]
                    } else if keycap_profile::template(&self.layout) == "gamepad_ps5" {
                        &[
                            ("方向键", Rect::new(1.45, 0.08, 3.45, 3.45)),
                            ("左摇杆", Rect::new(1.45, 3.73, 3.45, 3.30)),
                            ("动作键", Rect::new(5.30, 0.08, 3.45, 3.45)),
                            ("右摇杆", Rect::new(5.30, 3.73, 3.45, 3.30)),
                        ]
                    } else {
                        &[
                            ("左摇杆", Rect::new(1.45, 0.08, 3.45, 3.45)),
                            ("方向键", Rect::new(1.45, 3.73, 3.45, 3.30)),
                            ("动作键", Rect::new(5.30, 0.08, 3.45, 3.45)),
                            ("右摇杆", Rect::new(5.30, 3.73, 3.45, 3.30)),
                        ]
                    };
                    for &(_label, zone) in zones {
                        let zr = transform(zone);
                        if let Some(clipped) = intersect(zr, board) {
                            panels.push(BoardPanel {
                                rect: clipped,
                                title: String::new(),
                                kind: SheetKind::Socket,
                                selected: false,
                                invalid: false,
                            });
                        }
                    }
                }
            }
            for key in module.keys.iter() {
                let rect = transform(Rect::new(
                    module.rect.x + key.x,
                    module.rect.y + key.y,
                    key.w,
                    key.h,
                ));
                let binding = self.binding(key).to_owned();
                let legend = if binding == key.id && !key.legend.is_empty() {
                    key.legend.clone()
                } else if binding.is_empty() {
                    "+".into()
                } else {
                    layout::key_legend(&binding)
                };
                self.board_state.slots.push(Slot {
                    id: key.id.clone(),
                    binding,
                    legend,
                    fitted: rect,
                    rect: self.board_state.zoom.project(rect),
                });
            }
        }
        panels
    }
}

fn intersect(a: Rect, b: Rect) -> Option<Rect> {
    let x = a.x.max(b.x);
    let y = a.y.max(b.y);
    let w = (a.x + a.w).min(b.x + b.w) - x;
    let h = (a.y + a.h).min(b.y + b.h) - y;
    (w > 0. && h > 0.).then(|| Rect::new(x, y, w, h))
}

pub(super) struct LayoutBoard {
    pub(super) refresh_images: bool,
    pub(super) width: f32,
    pub(super) height: f32,
    pub(super) slots: Vec<Slot>,
    pub(super) modules: Vec<layout::Module>,
    pub(super) waiting_key: Option<String>,
    pub(super) scale: f32,
    zoom: Zoom,
    destination: Zoom,
    station_zoom: Zoom,
}

#[derive(Clone, Copy, PartialEq)]
struct Zoom {
    factor: f32,
    x: f32,
    y: f32,
}

impl Zoom {
    const FIT: Self = Self {
        factor: 1.,
        x: 0.,
        y: 0.,
    };

    fn project(self, rect: Rect) -> Rect {
        Rect::new(
            self.x + rect.x * self.factor,
            self.y + rect.y * self.factor,
            rect.w * self.factor,
            rect.h * self.factor,
        )
    }
}

impl LayoutBoard {
    pub(super) fn reset_zoom(&mut self) {
        self.zoom = Zoom::FIT;
        self.destination = Zoom::FIT;
    }

    pub(super) fn zoom_at(&mut self, steps: f32, x: f32, y: f32) {
        let old = self.destination;
        let mut factor = (old.factor * 1.16_f32.powf(steps)).clamp(0.72, 3.2);
        if (factor - 1.).abs() < 0.0001 || (factor - 1.) * (old.factor - 1.) < 0. {
            factor = 1.;
        }
        if factor == old.factor {
            return;
        }
        self.destination = if factor == 1. {
            Zoom::FIT
        } else {
            self.constrained(Zoom {
                factor,
                x: x - (x - old.x) * factor / old.factor,
                y: y - (y - old.y) * factor / old.factor,
            })
        };
    }

    fn constrained(&self, mut zoom: Zoom) -> Zoom {
        let Some(keys) = self.slots.iter().map(|s| s.fitted).reduce(Rect::union) else {
            return zoom;
        };
        // Even at fit, allow panning in both axes. Keep a strip of keys in reach.
        let board = self.board();
        let keep = |offset: f32, start: f32, len: f32, origin: f32, span: f32| {
            let inset = (len * 0.2).min(span * zoom.factor * 0.5);
            offset.clamp(
                start + inset - (origin + span) * zoom.factor,
                start + len - inset - origin * zoom.factor,
            )
        };
        zoom.x = keep(zoom.x, board.x, board.w, keys.x, keys.w);
        zoom.y = keep(zoom.y, board.y, board.h, keys.y, keys.h);
        zoom
    }

    pub(super) fn pan_by(&mut self, dx: f32, dy: f32) {
        self.destination = self.constrained(Zoom {
            x: self.zoom.x + dx,
            y: self.zoom.y + dy,
            ..self.zoom
        });
        self.project_slots(self.destination);
    }

    pub(super) fn zooming(&self) -> bool {
        self.zoom != self.destination
    }

    pub(super) fn advance_zoom(&mut self, dt: f32) {
        if !self.zooming() {
            return;
        }
        let old = self.zoom;
        let end = self.destination;
        let ease = 1. - (-24. * dt).exp();
        let next = if (old.factor - end.factor).abs() < 0.0002
            && (old.x - end.x).abs().max((old.y - end.y).abs()) < 0.25
        {
            end
        } else {
            Zoom {
                factor: old.factor + (end.factor - old.factor) * ease,
                x: old.x + (end.x - old.x) * ease,
                y: old.y + (end.y - old.y) * ease,
            }
        };
        self.project_slots(next);
    }

    fn project_slots(&mut self, next: Zoom) {
        self.scale *= next.factor / self.zoom.factor;
        self.zoom = next;
        for slot in &mut self.slots {
            slot.rect = self.zoom.project(slot.fitted);
        }
    }
}

/// A long key rides a single switch. Contact with either end depresses the whole cap.
pub(super) fn edge_pressure(r: Rect, board: Rect) -> f32 {
    let penetration = (board.x - r.x)
        .max(board.y - r.y)
        .max(r.x + r.w - board.x - board.w)
        .max(r.y + r.h - board.y - board.h);
    let t = (penetration / (0.30 * r.w.min(r.h)).max(1.)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

impl Default for LayoutBoard {
    fn default() -> Self {
        Self {
            refresh_images: false,
            width: 1410.,
            height: 700.,
            slots: vec![],
            modules: vec![],
            waiting_key: None,
            scale: 1.,
            zoom: Zoom::FIT,
            destination: Zoom::FIT,
            station_zoom: Zoom::FIT,
        }
    }
}
