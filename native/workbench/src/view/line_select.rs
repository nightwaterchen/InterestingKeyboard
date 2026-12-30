use super::{CapTile, PaintSurface, PointerAction, Rect, TOOLBAR_Y, WorkbenchView, tr};

type Point = (f32, f32);
const DRAG: f32 = 5.;

struct Line {
    origin: Point,
    normal: Point,
}

impl Line {
    fn through(a: Point, b: Point) -> Option<Self> {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let length = dx.hypot(dy);
        if length <= DRAG {
            return None;
        }
        // Canonical direction gives a centre exactly on a cut the same owner
        // even when the stroke is drawn backwards.
        let (a, b) = if a < b { (a, b) } else { (b, a) };
        Some(Self {
            origin: a,
            normal: ((a.1 - b.1) / length, (b.0 - a.0) / length),
        })
    }

    fn distance(&self, (x, y): Point) -> f32 {
        (x - self.origin.0) * self.normal.0 + (y - self.origin.1) * self.normal.1
    }

    fn draw(&self, p: &mut PaintSurface<'_>, board: Rect) {
        let (x, y) = self.origin;
        // Mouse capture permits an endpoint well beyond the clipped board.
        let reach = (x - board.x).hypot(y - board.y) + board.w.hypot(board.h);
        let (nx, ny) = self.normal;
        let (dx, dy) = (ny * reach, -nx * reach);
        for (width, color) in [(1.9, 0xcafff8ec), (1., 0xffc9571c)] {
            let (u, v) = (nx * width, ny * width);
            p.fill_polygon(
                &[
                    (x - dx - u, y - dy - v),
                    (x + dx - u, y + dy - v),
                    (x + dx + u, y + dy + v),
                    (x - dx + u, y - dy + v),
                ],
                color,
            );
        }
    }
}

#[derive(Default)]
pub(super) struct Selection {
    lines: Vec<Line>,
    dragging: bool,
    preview: Vec<usize>,
}

impl Selection {
    // Each region is the intersection of the half-planes containing the pointer.
    // Board tiles, including empty switches, follow the order of the physical slots.
    fn region(&self, board: Rect, caps: &[CapTile], at: Point) -> Vec<usize> {
        if self.lines.is_empty()
            || !board.contains(at.0, at.1)
            || self.lines.iter().any(|line| line.distance(at).abs() <= 1.)
        {
            return Vec::new();
        }
        caps.iter()
            .filter(|cap| cap.on_board)
            .enumerate()
            .filter_map(|(i, cap)| {
                let center = (cap.x + cap.w * 0.5, cap.y + cap.h * 0.5);
                (!cap.bare_switch
                    && !cap.hiding
                    && board.contains(center.0, center.1)
                    && self
                        .lines
                        .iter()
                        .all(|l| (l.distance(center) >= 0.) == (l.distance(at) >= 0.)))
                .then_some(i)
            })
            .collect()
    }

    pub(super) fn draw(
        &self,
        p: &mut PaintSurface<'_>,
        board: Rect,
        caps: &[CapTile],
        start: Option<Point>,
        cursor: Point,
    ) {
        p.push_clip(board);
        if !self.preview.is_empty() {
            for (i, cap) in caps.iter().filter(|c| c.on_board).enumerate() {
                if self.preview.binary_search(&i).is_ok() {
                    let unit = cap.w.min(cap.h);
                    let r = Rect::new(cap.x, cap.y + unit * 0.117 * cap.pressure, cap.w, cap.h);
                    p.fill_round_rect(r, unit * 0.14, 0x81ffbc66);
                }
            }
        }
        for line in &self.lines {
            line.draw(p, board);
        }
        if let Some(line) = start.and_then(|a| Line::through(a, cursor)) {
            line.draw(p, board);
        }
        p.pop_clip();
    }

    pub(super) fn hint(&self, en: bool, narrow: bool) -> String {
        let first = if self.lines.is_empty() {
            tr(en, "拖动画直线", "Drag to draw a line").to_owned()
        } else if self.preview.is_empty() {
            tr(en, "继续画线或点选区域", "Draw or click a region").to_owned()
        } else if en {
            format!("Send {} to tray", self.preview.len())
        } else {
            format!("点击送入浅盘 · {} 颗", self.preview.len())
        };
        let second = if self.lines.is_empty() {
            tr(en, "Esc 退出", "Esc to exit")
        } else {
            tr(en, "右键撤线 · Esc 退出", "Right-click undo · Esc exit")
        };
        format!("{first}{}{second}", if narrow { "\n" } else { "    " })
    }
}

impl WorkbenchView {
    pub(crate) fn selecting_lines(&self) -> bool {
        self.line_select.is_some()
    }

    pub(super) fn line_button(&self) -> Rect {
        let board = self.bench.board_rect_public();
        Rect::new(
            board.x,
            TOOLBAR_Y,
            if board.w < super::COMPACT_BOARD_WIDTH {
                38.
            } else {
                74.
            },
            30.,
        )
    }

    pub(super) fn line_pointer(&mut self, kind: PointerAction) -> Option<bool> {
        let board = self.bench.board_rect_public();
        let (x, y) = self.cursor;
        let selection = self.line_select.as_mut()?;
        match kind {
            PointerAction::PrimaryDown if !board.contains(x, y) => {
                self.line_select = None;
                self.primary_down_at = None;
                // A second press of the same button puts the tool away.
                return self.line_button().contains(x, y).then_some(true);
            }
            PointerAction::PrimaryDown => {
                self.primary_down_at = Some(self.cursor);
                selection.dragging = false;
            }
            PointerAction::Motion => {
                if let Some(start) = self.primary_down_at {
                    selection.dragging |= Line::through(start, self.cursor).is_some();
                    if selection.dragging {
                        selection.preview.clear();
                        return Some(true);
                    }
                }
                let region = selection.region(board, &self.bench.caps, self.cursor);
                if selection.preview == region {
                    return Some(false);
                }
                selection.preview = region;
            }
            PointerAction::PrimaryUp => {
                let Some(start) = self.primary_down_at.take() else {
                    return Some(false);
                };
                if let Some(line) = Line::through(start, self.cursor) {
                    selection.lines.push(line);
                    selection.preview.clear();
                } else if !selection.dragging {
                    let region = selection.region(board, &self.bench.caps, self.cursor);
                    if !region.is_empty() && self.bench.send_slots_to_tray(&region) {
                        self.line_select = None;
                        self.finish_bench();
                    }
                }
            }
            PointerAction::SecondaryDown => {
                if self.primary_down_at.take().is_none() && selection.lines.pop().is_none() {
                    self.line_select = None;
                } else {
                    selection.preview = selection.region(board, &self.bench.caps, self.cursor);
                }
            }
            PointerAction::Cancel => {
                self.primary_down_at = None;
                self.line_select = None;
            }
            PointerAction::SecondaryUp => return Some(false),
        }
        Some(true)
    }
}
