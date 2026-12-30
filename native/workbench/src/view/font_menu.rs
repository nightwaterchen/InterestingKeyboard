use super::*;
use std::collections::HashMap;

const MIN_ROW: f32 = 29.;
const PAD: f32 = 5.;

#[derive(Default)]
pub(super) struct Picker {
    pub(super) menu: Option<Menu>,
    background: Option<FramePatch>,
    labels: HashMap<(String, u32, [u32; 2]), Bitmap>,
}

#[derive(Clone, Copy)]
pub(super) struct Menu {
    area: Rect,
    rows: usize,
    row_height: f32,
    count: usize,
    first: usize,
    focus: Option<usize>,
    keyboard: bool,
    grab: Option<f32>,
}

impl Menu {
    fn item(&self, x: f32, y: f32) -> Option<usize> {
        let r = self.area;
        let at = (y - r.y - PAD) / self.row_height;
        (x >= r.x + PAD && x < r.x + r.w - 14. && at >= 0. && at < self.rows as f32)
            .then(|| self.first + at as usize)
    }

    fn thumb(&self) -> Rect {
        let r = self.area;
        let height = r.h - 2. * PAD;
        let h = (height * self.rows as f32 / self.count as f32).max(16.);
        let top = (height - h) * self.first as f32 / (self.count - self.rows).max(1) as f32;
        Rect::new(r.x + r.w - 10., r.y + PAD + top, 5., h)
    }

    fn drag_to(&mut self, y: f32, offset: f32) {
        let top = y - self.area.y - PAD - offset;
        let travel = self.area.h - 2. * PAD - self.thumb().h;
        self.first =
            ((top / travel).clamp(0., 1.) * (self.count - self.rows) as f32).round() as usize;
        self.focus = None;
    }

    pub(super) fn scroll(&mut self, dy: f32, x: f32, y: f32) -> bool {
        if self.grab.is_some() || dy == 0. {
            return false;
        }
        let step = (dy / 14.).round() as isize;
        let step = if step == 0 {
            dy.signum() as isize
        } else {
            step
        };
        let first = self
            .first
            .saturating_add_signed(-step)
            .min(self.count - self.rows);
        if self.first == first {
            return false;
        }
        self.first = first;
        self.keyboard = false;
        self.focus = self.item(x, y);
        true
    }
}

impl WorkbenchView {
    pub(crate) fn fonts_open(&self) -> bool {
        self.fonts.menu.is_some()
    }

    pub(crate) fn leave_font_list(&mut self) -> bool {
        self.fonts
            .menu
            .as_mut()
            .is_some_and(|menu| menu.focus.take().is_some())
    }

    pub(super) fn update_font_preview(&mut self) {
        let focus = self.fonts.menu.and_then(|menu| menu.focus);
        self.bench.preview_font(focus);
    }

    pub(super) fn capture_font_background(&mut self, buffer: &Bitmap, scale: f32) {
        self.fonts.background = self.fonts.menu.map(|menu| {
            let r = menu.area;
            // Include the paper shadow so repeated hovers cannot darken it.
            FramePatch::capture(
                buffer,
                Rect::new(r.x - 12., r.y - 12., r.w + 24., r.h + 24.),
                scale,
            )
        });
    }

    pub(crate) fn render_font_preview(
        &mut self,
        runtime: &mut GdiRuntime,
        buffer: &mut Bitmap,
        scale: f32,
    ) -> bool {
        if !self.fonts_open() || self.animating() {
            return false;
        }
        let (Some(tray), Some(background)) = (&self.pattern_patch, &self.fonts.background) else {
            return false;
        };
        tray.restore(buffer);
        background.restore(buffer);
        self.update_font_preview();
        let Ok(mut p) = PaintSurface::new(runtime, buffer, scale, self.settings.dark) else {
            return false;
        };
        self.draw_tray_caps(&mut p);
        self.draw_font_menu(&mut p);
        true
    }

    pub(super) fn open_fonts(&mut self, field: Rect) {
        let count = self.bench.font_choices().len();
        if count == 0 {
            return;
        }
        let y = field.y + field.h + 3.;
        let height = self.height - y - 2. * PAD - 24.;
        let rows = ((height / MIN_ROW) as usize).clamp(1, count);
        let row_height = (height / rows as f32).min(34.);
        let selected = self.bench.font_index.unwrap_or(0);
        self.flip = None;
        self.fonts.menu = Some(Menu {
            area: Rect::new(field.x, y, field.w, rows as f32 * row_height + 2. * PAD),
            rows,
            row_height,
            count,
            first: selected.saturating_sub(rows / 2).min(count - rows),
            focus: None,
            keyboard: false,
            grab: None,
        });
    }

    fn choose_font(&mut self, index: usize) {
        self.fonts.menu = None;
        if self.bench.font_index != Some(index) && self.commit_with_font(Some(index)) {
            self.finish_bench();
        }
    }

    pub(super) fn font_pointer(&mut self, kind: PointerAction, x: f32, y: f32) -> bool {
        let menu = self.fonts.menu.as_mut().unwrap();
        let item = menu.item(x, y);
        match kind {
            PointerAction::Motion => {
                menu.keyboard = false;
                if let Some(grab) = menu.grab {
                    let first = menu.first;
                    menu.drag_to(y, grab);
                    return menu.first != first;
                }
                if menu.focus == item {
                    return false;
                }
                menu.focus = item;
            }
            PointerAction::PrimaryDown => {
                if let Some(index) = item {
                    self.choose_font(index);
                } else if !menu.area.contains(x, y) {
                    self.fonts.menu = None;
                } else if menu.count > menu.rows && x >= menu.area.x + menu.area.w - 14. {
                    let t = menu.thumb();
                    let offset = if (t.y..t.y + t.h).contains(&y) {
                        y - t.y
                    } else {
                        t.h / 2.
                    };
                    menu.grab = Some(offset);
                    menu.drag_to(y, offset);
                }
            }
            PointerAction::PrimaryUp => menu.grab = None,
            PointerAction::SecondaryDown | PointerAction::Cancel => self.fonts.menu = None,
            PointerAction::SecondaryUp => return false,
        }
        true
    }

    pub(super) fn font_key(&mut self, key: &str) -> bool {
        let menu = self.fonts.menu.as_mut().unwrap();
        let at = menu.focus.or(self.bench.font_index).unwrap_or(0);
        match key {
            "\u{1b}" => self.fonts.menu = None,
            "\r" | "\n" if menu.keyboard => self.choose_font(at),
            "\u{f700}" | "\u{f701}" => {
                let next = if key == "\u{f700}" {
                    at.saturating_sub(1)
                } else {
                    (at + 1).min(menu.count - 1)
                };
                menu.keyboard = true;
                menu.focus = Some(next);
                menu.first = menu
                    .first
                    .min(next)
                    .max((next + 1).saturating_sub(menu.rows));
            }
            _ => return false,
        }
        true
    }

    fn draw_font_name(&mut self, p: &mut PaintSurface<'_>, r: Rect, index: usize, ink: u32) {
        let Some((id, title)) = self.bench.font_choices().get(index) else {
            return;
        };
        let size = [
            (r.w * p.scale).round() as u32,
            (21. * p.scale).round() as u32,
        ];
        // Rasterize only the visible names. The id survives insertions into the font library.
        let label = self
            .fonts
            .labels
            .entry((id.clone(), ink, size))
            .or_insert_with(|| {
                let [_, r, g, b] = ink.to_be_bytes();
                let rgba = keycap_appearance::render_font_name(
                    &self.bench.files.dir,
                    id,
                    title,
                    size,
                    [r, g, b],
                );
                Bitmap::from_rgba8(size[0], size[1], &rgba)
            });
        let x = (r.x * p.scale).round();
        let y = ((r.y + r.h * 0.5) * p.scale - label.height as f32 * 0.5).round();
        p.draw_bitmap(
            Rect::new(
                x / p.scale,
                y / p.scale,
                label.width as f32 / p.scale,
                label.height as f32 / p.scale,
            ),
            label,
            1.,
        );
    }

    pub(super) fn draw_font_trigger(&mut self, p: &mut PaintSurface<'_>, field: Rect) {
        let r = Rect::new(field.x, field.y, field.w - 31., field.h);
        let open = self.fonts.menu.is_some();
        p.draw_button_shell(r, open, self.control_hover(r), false, true);
        let ink = if open {
            p.colors.on_ink
        } else {
            p.colors.label
        };
        let name = Rect::new(r.x + 8., r.y, r.w - 28., r.h);
        if let Some(index) = self.bench.font_index {
            self.draw_font_name(p, name, index, ink);
        } else {
            p.draw_text(
                name,
                tr(self.settings.english, "字体", "Font"),
                12.,
                true,
                ink,
                Align::Start,
                Align::Center,
                false,
            );
        }
        p.draw_chevron(r.x + r.w - 15., r.y + (r.h - 5.) * 0.5, open, ink);
        self.push_click(r, ClickOp::OpenFonts(field), true);
    }

    pub(super) fn draw_font_menu(&mut self, p: &mut PaintSurface<'_>) {
        let menu = self.fonts.menu.unwrap();
        let r = menu.area;
        p.paper_sheet(r, 7., p.colors.sheet, 4.5);
        for i in 0..menu.rows {
            let idx = menu.first + i;
            let row = Rect::new(
                r.x + PAD,
                r.y + PAD + menu.row_height * i as f32,
                r.w - PAD - 14.,
                menu.row_height - 1.,
            );
            let selected = self.bench.font_index == Some(idx);
            if selected || menu.focus == Some(idx) {
                p.draw_button_shell(row, selected, !selected, false, true);
            }
            let ink = if selected {
                p.colors.on_ink
            } else {
                p.colors.label
            };
            self.draw_font_name(p, Rect::new(r.x + 9., row.y, r.w - 28., row.h), idx, ink);
        }
        if menu.count > menu.rows {
            let t = menu.thumb();
            p.paper_hole(
                Rect::new(t.x, r.y + PAD, t.w, r.h - 2. * PAD),
                2.5,
                p.colors.well,
                1.,
            );
            p.paper_sheet(t, 2.5, p.colors.secondary, 1.);
        }
    }
}
