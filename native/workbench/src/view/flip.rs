//! The text page has one console for a single cap and another for several.
//! Shared controls stay put. The other slots roll to the new page as pixels,
//! so every control is drawn and hit-tested only at its final position.
use super::*;

// Seconds each slot waits after the first one when the batch page arrives.
const LAG: [f32; 7] = [0., 0., 0.018, 0.036, 0.054, 0.072, 0.090];
// Let a dropped cap settle before the panel moves, but never for long.
const SETTLE: f32 = 0.2;

pub(super) struct Flip {
    batch: bool,
    scale: f32,
    from: Vec<FramePatch>,
    live: Vec<FramePatch>,
    // How much of each slot shows the batch page.
    shown: [f32; 7],
    elapsed: f32,
    settle: f32,
}

impl Flip {
    fn advance(&mut self, dt: f32, moving: bool) -> bool {
        // The clock starts with the first painted frame of the transition.
        if self.live.is_empty() {
            return false;
        }
        let dt = dt.min(0.05);
        if moving && self.settle > 0. {
            self.settle -= dt;
            return false;
        }
        self.elapsed += dt;
        let (rate, target) = if self.batch { (23., 1.) } else { (34., 0.) };
        for (shown, lag) in self.shown.iter_mut().zip(LAG) {
            if !self.batch || self.elapsed > lag {
                *shown += (target - *shown) * (1. - (-rate * dt).exp());
            }
        }
        self.shown.iter().all(|s| (target - s).abs() < 0.004)
    }
}

// The batch page sits above the single one, like two faces of one paper strip.
fn roll(dst: &mut Bitmap, batch: &FramePatch, single: &FramePatch, shown: f32) {
    let width = batch.width;
    if width == 0 || batch.clean.len() != single.clean.len() || width != single.width {
        return;
    }
    let height = batch.clean.len() / width;
    let split = (height as f32 * shown).round() as usize;
    let strip = batch.clean[(height - split) * width..]
        .chunks_exact(width)
        .chain(single.clean.chunks_exact(width));
    let rows = dst.data.chunks_exact_mut(dst.width as usize).skip(batch.y);
    for (row, src) in rows.take(height).zip(strip) {
        row[batch.x..batch.x + width].copy_from_slice(src);
    }
}

impl WorkbenchView {
    pub(super) fn console_columns(&self) -> (Rect, Rect) {
        let station = self.bench.station_rect_public();
        let y = station.y + station.h + 15.;
        let h = self.height - y - 24.;
        let w = (station.w * 0.22).clamp(66., 104.);
        (
            Rect::new(station.x, y, w, h),
            Rect::new(station.x + w + 10., y, station.w - w - 10., h),
        )
    }

    // Both text pages place their rows here, so shared controls line up.
    pub(super) fn lettering_rows(r: Rect) -> [f32; 7] {
        let gap = ((r.h - 212.) / 6.).clamp(3., 12.);
        let mut y = r.y;
        let mut rows = [28., 28., 34., 28., 34., 28., 28.].map(|h| {
            let top = y;
            y += h + gap;
            top
        });
        rows[6] = r.y + r.h - 28.;
        rows
    }

    /// The space beside the text field: token buttons, or Clear.
    pub(super) fn lettering_side(r: Rect) -> f32 {
        3. * (if r.w < 244. { 22. } else { 28. } + 4.)
    }

    /// Shared width of the Hollow toggle so both text pages stay aligned.
    pub(super) fn lettering_hollow_w(r: Rect, en: bool) -> f32 {
        if r.w < 244. {
            if en { 54. } else { 42. }
        } else {
            62.
        }
    }

    fn flip_slots(&self) -> [Rect; 7] {
        let (left, r) = self.console_columns();
        let rows = Self::lettering_rows(r);
        let side = Self::lettering_side(r) - 4.;
        [
            Rect::new(left.x, left.y, left.w, 52.),
            Rect::new(r.x + r.w - side, rows[0], side, 28.),
            Rect::new(left.x, left.y + 60., left.w, left.h - 60.),
            Rect::new(r.x, rows[3], r.w, 28.),
            Rect::new(r.x, rows[4], r.w, 34.),
            Rect::new(r.x, rows[5], r.w, 28.),
            Rect::new(r.x, rows[6], r.w, 28.),
        ]
        // Include the paper edge and its shadow, within the row gap.
        .map(|s| Rect::new(s.x - 2., s.y - 1., s.w + 4., s.h + 3.))
    }

    /// Runs after every sync. Only a change of selection turns the page.
    /// Tabs, tools and undo show the new one at once.
    pub(super) fn track_page(&mut self) {
        let text = self.bench.tool_public() == Tool::Text && self.bench.held_tool().is_none();
        let page = text.then_some(self.bench.typeset.is_some());
        let before = std::mem::replace(&mut self.page, page);
        // Typing must not reach a field that is no longer on screen.
        if self.active_field == Some(FieldId::BatchText) && page != Some(true)
            || self.active_field == Some(FieldId::LetteringTokens) && page == Some(true)
        {
            self.active_field = None;
        }
        if before == page {
            return;
        }
        let last = self.flip.take();
        let (Some(_), Some(batch)) = (before, page) else {
            return;
        };
        if self.settings_open || self.bench.pattern_count == 0 {
            return;
        }
        let mut flip = Flip {
            batch,
            scale: 0.,
            from: Vec::new(),
            live: Vec::new(),
            shown: [if batch { 0. } else { 1. }; 7],
            elapsed: 0.,
            settle: SETTLE,
        };
        if let Some(last) = last {
            // Turned back before the first frame: the page never left.
            if last.live.is_empty() {
                return;
            }
            flip.scale = last.scale;
            flip.from = last.live;
            flip.shown = last.shown;
            flip.settle = 0.;
        }
        self.flip = Some(flip);
    }

    pub(super) fn tick_flip(&mut self, dt: f32) -> bool {
        let moving = self.bench.pattern_moving;
        let Some(flip) = &mut self.flip else {
            return false;
        };
        if flip.advance(dt, moving) {
            self.flip = None;
        }
        // The console lies outside the caps' own repaint area.
        self.caps_only = false;
        true
    }

    /// Before a repaint, keep the page that is still in the buffer.
    pub(super) fn capture_flip(&mut self, buffer: &mut Bitmap, scale: f32) {
        let slots = self.flip_slots();
        let Some(flip) = &mut self.flip else {
            return;
        };
        if flip.from.is_empty() {
            if let Some((_, clean)) = self.cap_patch.take() {
                clean.restore(buffer);
            }
            flip.scale = scale;
            flip.from = slots.map(|s| FramePatch::capture(buffer, s, scale)).into();
        } else if flip.scale != scale {
            self.flip = None;
        }
    }

    pub(super) fn paint_flip(&mut self, buffer: &mut Bitmap, scale: f32) {
        let slots = self.flip_slots();
        let Some(flip) = &mut self.flip else {
            return;
        };
        flip.live = slots.map(|s| FramePatch::capture(buffer, s, scale)).into();
        for (i, slot) in slots.iter().enumerate() {
            let (batch, single) = if flip.batch {
                (&flip.live[i], &flip.from[i])
            } else {
                (&flip.from[i], &flip.live[i])
            };
            let shown = flip.shown[i];
            roll(buffer, batch, single, shown);
            // A click meant for the old control must not reach the new one.
            if (shown > 0.5) != flip.batch {
                self.widgets.retain(|w| {
                    let r = w.rect;
                    !slot.contains(r.x + r.w * 0.5, r.y + r.h * 0.5)
                });
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn flipping(&self) -> bool {
        self.flip.is_some()
    }

    #[cfg(test)]
    pub(crate) fn finish_flip(&mut self) {
        self.flip = None;
    }

    /// Center of a control in the last painted frame, by its debug name.
    #[cfg(test)]
    pub(crate) fn control(&self, name: &str) -> Option<(f32, f32)> {
        let found = self.widgets.iter().rev().find(|w| match &w.kind {
            WidgetKind::Click { op, available } => *available && format!("{op:?}").starts_with(name),
            WidgetKind::Dial { target, available, .. } => *available && format!("{target:?}").starts_with(name),
            _ => false,
        })?;
        let r = found.rect;
        Some((r.x + r.w * 0.5, r.y + r.h * 0.5))
    }
}
