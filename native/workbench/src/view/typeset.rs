use super::{
    Align, BenchAction, ClickOp, DialTarget, FieldId, PaintSurface, PointerAction, Rect,
    WorkbenchView, tr, with_alpha,
};
use crate::bench::typeset::{Draft, Grab, Mode, Point};
use keycap_spec::text_path::TextPath;

#[derive(Clone, Copy, Debug)]
pub(super) enum Action {
    Mode(Mode),
    Path(bool),
    Reverse,
    Follow,
    ClearText,
    Keep,
    Hollow,
    Remove,
    Reset,
    Apply,
}

impl WorkbenchView {
    pub(super) fn typeset_action(&mut self, action: Action) {
        let Some(d) = &mut self.bench.typeset else {
            return;
        };
        match action {
            Action::Mode(mode) => d.mode = mode,
            Action::Path(on) => d.set_path(on),
            Action::Keep => d.keep = !d.keep,
            Action::Reverse => d.reverse = !d.reverse,
            Action::Follow => {
                d.follow = Some(!d.follows_path());
                d.turn = 0.;
            }
            Action::Hollow => d.hollow = !d.hollow,
            Action::ClearText => {
                d.text.clear();
                self.active_field = Some(FieldId::BatchText);
            }
            Action::Reset | Action::Remove | Action::Apply => {
                match action {
                    Action::Reset => self.bench.drop_typeset(),
                    Action::Remove => self.bench.apply_typeset(true),
                    _ => self.bench.apply_typeset(false),
                }
                self.finish_bench();
                return;
            }
        }
        d.dirty = true;
    }

    pub(super) fn typeset_pointer(&mut self, kind: PointerAction, at: Point) -> bool {
        // The guide is always live. Anything off the line belongs to the caps.
        let ready = |d: &Draft| {
            d.handle.is_some()
                || kind == PointerAction::PrimaryDown && d.mode != Mode::Font && d.line.is_some()
        };
        if self.bench.holding_cap() || !self.bench.typeset.as_ref().is_some_and(ready) {
            return false;
        }
        let bounds = self.bench.station_rect_public();
        let ((x, y), unit) = self.bench.type_projection();
        let d = self.bench.typeset.as_mut().unwrap();
        let here = (
            (at.0.clamp(bounds.x, bounds.x + bounds.w) - x) / unit,
            (at.1.clamp(bounds.y, bounds.y + bounds.h) - y) / unit,
        );
        match kind {
            PointerAction::SecondaryDown | PointerAction::Cancel => {
                d.cancel_grab();
                self.primary_down_at = None;
                true
            }
            PointerAction::PrimaryDown if bounds.contains(at.0, at.1) => {
                let line = d.line.unwrap();
                let path = TextPath::new(line, d.bend);
                let near = |p: Point| (p.0 - here.0).hypot(p.1 - here.1) * unit;
                let radius = (path.length() * unit * 0.22).clamp(3., 9.);
                let grab = if let Some(i) = line.iter().position(|&p| near(p) < radius) {
                    Grab::End(i)
                } else if near(path.midpoint()) < radius {
                    Grab::Bend
                } else if path.distance_to(here) * unit < 6. {
                    Grab::Move(here)
                } else {
                    return false;
                };
                d.handle = Some((grab, line, d.bend));
                self.active_field = None;
                self.primary_down_at = Some(at);
                true
            }
            PointerAction::Motion | PointerAction::PrimaryUp if d.handle.is_some() => {
                let line = d.line.as_mut().unwrap();
                let (grab, original, _) = d.handle.unwrap();
                match grab {
                    Grab::End(i) => line[i] = here,
                    Grab::Bend => {
                        let [a, b] = *line;
                        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
                        let height =
                            ((here.1 - a.1) * dx - (here.0 - a.0) * dy) / dx.hypot(dy).max(0.0001);
                        d.bend = if height.abs() * unit < 2. { 0. } else { height };
                    }
                    Grab::Move(start) => {
                        *line = original.map(|(u, v)| (u + here.0 - start.0, v + here.1 - start.1));
                    }
                }
                if kind == PointerAction::PrimaryUp {
                    // Both ends on one spot leave nothing to grab. Undo the drag.
                    if (line[0].0 - line[1].0).hypot(line[0].1 - line[1].1) * unit < 4. {
                        d.cancel_grab();
                    }
                    d.handle = None;
                    self.primary_down_at = None;
                }
                d.dirty = true;
                true
            }
            _ => false,
        }
    }

    pub(super) fn draw_type_guide(&self, p: &mut PaintSurface<'_>) {
        let Some(d) = self.bench.typeset.as_ref().filter(|d| d.mode != Mode::Font) else {
            return;
        };
        let Some(line) = d.line else {
            return;
        };
        let ((x, y), unit) = self.bench.type_projection();
        let ends = line.map(|(u, v)| (x + unit * u, y + unit * v));
        let path = TextPath::new(ends, d.bend * unit);
        let orange = 0xffdb6623;
        let paper = 0xfffff8ed;
        for (w, color) in [(1.6, 0xdffff6e6), (0.8, 0xffdc6624)] {
            for seg in path.points.windows(2) {
                let (a, b) = (seg[0], seg[1]);
                let (dx, dy) = (b.0 - a.0, b.1 - a.1);
                let scale = w / dx.hypot(dy).max(0.001);
                let (u, v) = (-dy * scale, dx * scale);
                p.fill_polygon(
                    &[
                        (a.0 + u, a.1 + v),
                        (b.0 + u, b.1 + v),
                        (b.0 - u, b.1 - v),
                        (a.0 - u, a.1 - v),
                    ],
                    color,
                );
            }
        }
        for (u, v) in ends {
            p.paper_disc(u, v, 5.1, paper, 1.);
            p.paper_disc(u, v, 3.3, orange, 0.);
        }
        if path.length() > 12. {
            let (u, v) = path.midpoint();
            p.paper_disc(u, v, 5.6, orange, 1.);
            p.paper_disc(u, v, 3.6, paper, 0.);
        }
        if path.length() > 34. {
            let (tip, t) = path.at(if d.reverse { 7. } else { path.length() - 7. });
            let (dy, dx) = (t + if d.reverse { std::f32::consts::PI } else { 0. }).sin_cos();
            p.fill_polygon(
                &[
                    tip,
                    (tip.0 - 7. * dx + 4. * dy, tip.1 - 7. * dy - 4. * dx),
                    (tip.0 - 7. * dx - 4. * dy, tip.1 - 7. * dy + 4. * dx),
                ],
                orange,
            );
        }
    }

    pub(super) fn draw_typeset(&mut self, p: &mut PaintSurface<'_>, left: Rect, r: Rect) {
        let en = self.settings.english;
        let d = self.bench.typeset.as_ref().unwrap();
        let mode = d.mode;
        let whole = mode == Mode::Whole;
        let print = mode != Mode::Font;
        let (keep, hollow, line, reverse) = (d.keep, d.hollow, d.line.is_some(), d.reverse);
        let (zoom, tracking, leading) = (d.zoom, d.tracking, d.leading);
        let (follow, turn, excess) = (d.follows_path(), d.turn, d.excess);
        let (ready, saved, unsaved) = (d.ready(), d.saved, d.unsaved());
        let missed = print && line && d.count == 0 && !d.text.trim().is_empty();
        let text = d.text.replace('\n', " ↵ ");
        let rows = Self::lettering_rows(r);

        let hint = if print && excess > 0 {
            if en {
                format!("{excess} left over")
            } else {
                format!("多出 {excess} 个字")
            }
        } else if missed {
            tr(en, "线没碰到键帽", "Line off keys").to_string()
        } else {
            String::new()
        };
        let card = Rect::new(left.x, left.y, left.w, 52.);
        p.paper_sheet(card, 6., 0xffdb6623, 1.5);
        let title = if hint.is_empty() { card } else { Rect::new(card.x, card.y + 6., card.w, 22.) };
        let title_size = if en && left.w < 78. { 11. } else { 13. };
        p.draw_text(
            title,
            tr(en, "多键设置", "Multi-key"),
            title_size,
            true,
            0xffffffff,
            Align::Center,
            Align::Center,
            false,
        );
        p.draw_text(
            Rect::new(card.x, card.y + 27., card.w, 18.),
            &hint,
            10.5,
            false,
            0xffffffff,
            Align::Center,
            Align::Center,
            false,
        );

        let modes = [
            (Mode::Whole, tr(en, "拼成一幅", "One print")),
            (Mode::Each, tr(en, "每键一字", "One each")),
            (Mode::Font, tr(en, "只换字体", "Font only")),
        ];
        let pitch = (left.h - 60. + 8.) / 3.;
        for (i, (m, name)) in modes.into_iter().enumerate() {
            let rect = Rect::new(left.x, left.y + 60. + pitch * i as f32, left.w, pitch - 8.);
            self.typeset_button(p, rect, name, mode == m, true, Action::Mode(m));
        }

        // The first three rows match the single-cap page exactly.
        let side = Self::lettering_side(r);
        let input = Rect::new(r.x, rows[0], r.w - side, 28.);
        let n = ((input.w - 18.) / 12.).max(1.) as usize;
        let start = if self.active_field == Some(FieldId::BatchText) {
            text.chars().count().saturating_sub(n)
        } else {
            0
        };
        let visible: String = text.chars().skip(start).collect();
        self.draw_readout(
            p,
            input,
            tr(en, "输入文字", "Enter text"),
            &visible,
            FieldId::BatchText,
        );
        if !print {
            self.widgets.pop();
            p.fill_rect(input, with_alpha(p.colors.sheet, 0.53));
        }
        self.typeset_button(
            p,
            Rect::new(r.x + r.w - side + 4., rows[0], side - 4., 28.),
            tr(en, "清空", "Clear"),
            false,
            print && !text.is_empty(),
            Action::ClearText,
        );
        self.draw_font_trigger(p, Rect::new(r.x, rows[1], r.w, 28.));
        self.draw_button(
            p,
            Rect::new(r.x + r.w - 27., rows[1], 27., 28.),
            "+",
            None,
            false,
            true,
            false,
            false,
            false,
            ClickOp::Action(BenchAction::ImportFont),
        );
        let hollow_w = Self::lettering_hollow_w(r, en);
        self.draw_dial(
            p,
            Rect::new(r.x, rows[2], r.w - hollow_w - 6., 34.),
            tr(en, "大小", "Size"),
            "%",
            zoom,
            25.,
            200.,
            print,
            DialTarget::TypeZoom,
        );
        self.typeset_button(
            p,
            Rect::new(r.x + r.w - hollow_w, rows[2] + 3., hollow_w, 28.),
            tr(en, "中空", "Hollow"),
            hollow && print,
            print,
            Action::Hollow,
        );

        let label_w = if en { 49. } else { 34. };
        p.draw_text(
            Rect::new(r.x, rows[3], label_w, 28.),
            tr(en, "走向", "Path"),
            11.5,
            true,
            with_alpha(p.colors.ink, if print { 1. } else { 0.5 }),
            Align::Start,
            Align::Center,
            false,
        );
        let cell = (r.w - label_w + 4.) / 3.;
        for (i, (name, active, op)) in [
            (tr(en, "自动", "Auto"), !line, Action::Path(false)),
            (tr(en, "沿线", "Line"), line, Action::Path(true)),
            (tr(en, "反向", "Flip"), reverse, Action::Reverse),
        ]
        .into_iter()
        .enumerate()
        {
            let rect = Rect::new(r.x + label_w + cell * i as f32, rows[3], cell - 4., 28.);
            self.typeset_button(p, rect, name, active && print, print, op);
        }

        let third = (r.w + 4.) / 3.;
        for (i, (name, unit, value, min, max, available, target)) in [
            (tr(en, "旋转", "Turn"), "°", turn, -180., 180., print, DialTarget::TypeTurn),
            (tr(en, "字距", "Kern"), "%", tracking, -15., 90., whole, DialTarget::Tracking),
            (tr(en, "行距", "Lead"), "%", leading, 0., 100., whole, DialTarget::Leading),
        ]
        .into_iter()
        .enumerate()
        {
            let rect = Rect::new(r.x + third * i as f32, rows[4], third - 4., 34.);
            self.draw_dial(p, rect, name, unit, value, min, max, available, target);
        }

        let half = (r.w + 4.) * 0.5;
        for (i, (name, active, op)) in [
            (tr(en, "保留键名", "Keep label"), keep, Action::Keep),
            (tr(en, "字头随线", "Tilt to line"), follow && line, Action::Follow),
        ]
        .into_iter()
        .enumerate()
        {
            let available = print && (i == 0 || line);
            let rect = Rect::new(r.x + half * i as f32, rows[5], half - 4., 28.);
            self.typeset_button(p, rect, name, active && print, available, op);
        }

        let compact = r.w < 244.;
        for (i, (name, active, available, op)) in [
            (
                if compact { tr(en, "清除", "Remove") } else { tr(en, "清除排印", "Remove") },
                false,
                saved,
                Action::Remove,
            ),
            (
                if compact { tr(en, "放弃", "Discard") } else { tr(en, "放弃修改", "Discard") },
                false,
                unsaved,
                Action::Reset,
            ),
            (tr(en, "应用", "Apply"), unsaved && ready, ready, Action::Apply),
        ]
        .into_iter()
        .enumerate()
        {
            let rect = Rect::new(r.x + third * i as f32, rows[6], third - 4., 28.);
            self.typeset_button(p, rect, name, active, available, op);
        }
    }

    fn typeset_button(
        &mut self,
        p: &mut PaintSurface<'_>,
        rect: Rect,
        name: &str,
        active: bool,
        available: bool,
        action: Action,
    ) {
        let op = ClickOp::Typeset(action);
        if !self.settings.english || rect.w >= 68. {
            self.draw_button(p, rect, name, None, active, available, false, false, false, op);
            return;
        }
        let hovered = available && self.control_hover(rect);
        let pressed = hovered
            && self
                .primary_down_at
                .is_some_and(|(px, py)| rect.contains(px, py));
        p.draw_button_shell(rect, active, hovered, pressed, available);
        let color = if !available {
            p.colors.muted
        } else if active {
            p.colors.on_ink
        } else {
            p.colors.label
        };
        let dy = if pressed { 1.0 } else { 0.0 };
        p.draw_text(
            Rect::new(rect.x + 2., rect.y + dy, (rect.w - 4.).max(4.), (rect.h - 2.).max(4.)),
            name,
            10.5,
            active,
            color,
            Align::Center,
            Align::Center,
            false,
        );
        self.push_click(rect, op, available);
    }
}
