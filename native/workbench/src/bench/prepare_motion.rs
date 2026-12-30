use super::{BenchState, Cap, LONG_CAP_RATIO, Rect, TRAY_CUT};
use std::f32::consts::{FRAC_PI_2, PI};

const ALIGN: f32 = 0.10;
const INSERT_LIFT: f32 = 0.18;
const INSERT: f32 = 0.26;
const EXTRACT_LIFT: f32 = 0.14;
const FOLLOW: f32 = 0.18;
const HOVER: f32 = 0.15;
const CLEARANCE: f32 = 2.0;

#[derive(Clone, Copy)]
struct Pose {
    center: (f32, f32),
    size: (f32, f32),
    angle: f32,
}

impl Pose {
    fn horizontal(rect: Rect) -> Self {
        Self {
            center: (rect.x + rect.w * 0.5, rect.y + rect.h * 0.5),
            size: (rect.w, rect.h),
            angle: 0.0,
        }
    }

    fn upright(rect: Rect) -> Self {
        let mut pose = Self::horizontal(rect);
        pose.size = (rect.h, rect.w);
        pose.angle = 90.0;
        pose
    }

    fn held(rect: Rect, cursor: (f32, f32), degrees: f32) -> Self {
        // Rotate about the point actually grabbed, including off-centre drags.
        let mut pose = Self::horizontal(rect);
        pose.angle = degrees.round();
        let (s, c) = pose.angle.to_radians().sin_cos();
        let dx = pose.center.0 - cursor.0;
        let dy = pose.center.1 - cursor.1;
        pose.center = (cursor.0 + dx * c - dy * s, cursor.1 + dx * s + dy * c);
        pose
    }

    fn lerp(self, target: Self, t: f32) -> Self {
        let lerp = |a, b| a + (b - a) * t;
        Self {
            center: (
                lerp(self.center.0, target.center.0),
                lerp(self.center.1, target.center.1),
            ),
            size: (
                lerp(self.size.0, target.size.0),
                lerp(self.size.1, target.size.1),
            ),
            angle: lerp(self.angle, target.angle),
        }
    }

    fn rect(self) -> Rect {
        let (sin, cos) = self.angle.to_radians().sin_cos();
        let (w, h) = (
            self.size.0 * cos.abs() + self.size.1 * sin.abs(),
            self.size.0 * sin.abs() + self.size.1 * cos.abs(),
        );
        Rect::new(self.center.0 - w * 0.5, self.center.1 - h * 0.5, w, h)
    }
}

fn ease_out(t: f32) -> f32 {
    (t.clamp(0.0, 1.0) * FRAC_PI_2).sin()
}
fn ease_in_out(t: f32) -> f32 {
    0.5 - (t.clamp(0.0, 1.0) * PI).cos() * 0.5
}

/// Geometry for one frame; bitmap generation belongs to the view.
pub struct Frame {
    pub source: Rect,
    pub rect: Rect,
    pub degrees: u32,
    pub clipped: bool,
}

impl Frame {
    fn new(source: Rect, pose: Pose, clipped: bool) -> Self {
        let degrees = pose.angle.round().clamp(0.0, 90.0) as u32;
        Self {
            source,
            rect: Pose {
                angle: degrees as f32,
                ..pose
            }
            .rect(),
            degrees,
            clipped,
        }
    }
}

struct Insertion {
    slot: usize,
    from: Pose,
    elapsed: f32,
    bitmap_rect: Rect,
}

impl Insertion {
    fn frame(&self, destination: Rect) -> Frame {
        let end = Pose::upright(destination);
        let above = Pose {
            center: (end.center.0, TRAY_CUT - end.size.0 * 0.5),
            ..end
        };
        let aligned = Pose {
            center: (end.center.0, self.from.center.1),
            ..end
        };
        let t = self.elapsed;
        if t < ALIGN {
            Frame::new(
                self.bitmap_rect,
                self.from.lerp(aligned, ease_out(t / ALIGN)),
                false,
            )
        } else if t < ALIGN + INSERT_LIFT {
            Frame::new(
                self.bitmap_rect,
                aligned.lerp(above, ease_out((t - ALIGN) / INSERT_LIFT)),
                false,
            )
        } else {
            let pose = above.lerp(end, ease_in_out((t - ALIGN - INSERT_LIFT) / INSERT));
            Frame::new(self.bitmap_rect, pose, true)
        }
    }
}

#[derive(Clone, Copy)]
enum ExtractPhase {
    Manual,
    Lift { from: Pose, elapsed: f32 },
    Follow { elapsed: f32 },
}

struct Extraction {
    source: Pose,
    press_y: f32,
    current: Pose,
    phase: ExtractPhase,
    pending_drop: Option<(f32, f32)>,
    bitmap_rect: Rect,
}

impl Extraction {
    fn clear_pose(&self) -> Pose {
        Pose {
            center: (
                self.source.center.0,
                TRAY_CUT - CLEARANCE - self.source.size.0 * 0.5,
            ),
            ..self.source
        }
    }

    fn lift(&mut self) {
        self.phase = ExtractPhase::Lift {
            from: self.current,
            elapsed: 0.0,
        };
    }

    fn frame(&mut self, cursor: (f32, f32), follow: Pose) -> Frame {
        match self.phase {
            ExtractPhase::Manual => {
                let dy = cursor.1 - self.press_y;
                if dy > 4.0 {
                    self.lift();
                } else {
                    let clear = self.clear_pose();
                    self.current.center.1 =
                        (self.source.center.1 + dy.min(0.0)).max(clear.center.1);
                    if self.current.center.1 <= clear.center.1 {
                        self.phase = ExtractPhase::Follow { elapsed: 0.0 };
                    }
                }
            }
            ExtractPhase::Lift { from, elapsed } => {
                self.current = from.lerp(self.clear_pose(), ease_out(elapsed / EXTRACT_LIFT));
            }
            ExtractPhase::Follow { elapsed } => {
                self.current = self
                    .clear_pose()
                    .lerp(follow, ease_in_out(elapsed / FOLLOW));
            }
        }
        Frame::new(
            self.bitmap_rect,
            self.current,
            !matches!(self.phase, ExtractPhase::Follow { .. }),
        )
    }

    fn advance(&mut self, dt: f32) -> bool {
        match &mut self.phase {
            ExtractPhase::Manual => false,
            ExtractPhase::Lift { elapsed, .. } => {
                *elapsed += dt;
                // The clock owns automatic transitions, even when drawing skips a frame.
                if *elapsed >= EXTRACT_LIFT {
                    self.phase = ExtractPhase::Follow { elapsed: 0.0 };
                }
                false
            }
            ExtractPhase::Follow { elapsed } => {
                *elapsed += dt;
                *elapsed >= FOLLOW
            }
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Hover {
    position: f32,
    from: f32,
    target: f32,
    elapsed: f32,
}

impl Hover {
    fn set(&mut self, target: f32) {
        if target == self.target {
            return;
        }
        *self = Self {
            position: self.position,
            from: self.position,
            target,
            elapsed: 0.0,
        };
    }

    fn advance(&mut self, dt: f32) {
        self.elapsed += dt;
        self.position = self.from + (self.target - self.from) * ease_out(self.elapsed / HOVER);
        if self.elapsed >= HOVER {
            self.position = self.target;
        }
    }
}

#[derive(Default)]
pub(super) struct PrepareMotion {
    insertion: Option<Insertion>,
    extraction: Option<Extraction>,
    turn: Hover,
    hover: [Hover; 9],
}

impl PrepareMotion {
    #[cfg(feature = "ui")]
    pub(super) fn drop_pending(&self) -> bool {
        self.extraction.as_ref().is_some_and(|lift| lift.pending_drop.is_some())
    }

    pub(super) fn inserting(&self, slot: usize) -> bool {
        self.insertion
            .as_ref()
            .is_some_and(|insert| insert.slot == slot)
    }

    pub(super) fn lift_at(&self, slot: usize) -> f32 {
        self.hover[slot].position
    }

    pub(super) fn extracting(&self) -> bool {
        self.extraction.is_some()
    }

    pub(super) fn cancel_extraction(&mut self) {
        self.extraction = None;
    }
}

impl PrepareBox {
    pub(super) fn return_to_cell(&mut self, mut cap: Cap) -> bool {
        let Some(slot) = cap
            .home
            .filter(|&i| self.cells[i].is_none())
            .or_else(|| self.cells.iter().position(Option::is_none))
        else {
            return false;
        };
        cap.home = Some(slot);
        self.cells[slot] = Some(cap);
        true
    }

    pub(super) fn insert_long_cap(&mut self, slot: usize, start: Rect, cursor: (f32, f32)) {
        self.motion.hover[slot] = Hover::default();
        let turn = std::mem::take(&mut self.motion.turn);
        self.motion.insertion = Some(Insertion {
            slot,
            from: Pose::held(start, cursor, turn.position),
            elapsed: 0.0,
            bitmap_rect: start,
        });
    }

    pub(super) fn take_long_cap(&mut self, rect: Rect, press_y: f32, automatic: bool) {
        let source = Pose::upright(rect);
        let mut extraction = Extraction {
            source,
            current: source,
            press_y,
            bitmap_rect: Rect::new(0., 0., rect.h, rect.w),
            phase: ExtractPhase::Manual,
            pending_drop: None,
        };
        if automatic {
            extraction.lift();
        }
        self.motion.extraction = Some(extraction);
    }

    pub(super) fn defer_long_drop(&mut self, cursor: (f32, f32)) -> bool {
        let Some(extraction) = self.motion.extraction.as_mut() else {
            return false;
        };
        if matches!(extraction.phase, ExtractPhase::Manual) {
            extraction.lift();
        }
        extraction.pending_drop = Some(cursor);
        true
    }

    fn update_hover(&mut self, board: &super::LayoutBoard) {
        for (i, cap) in self.cells.iter().enumerate() {
            let target = if self.hovered == Some(i) && !self.motion.inserting(i) {
                cap.as_ref()
                    .filter(|cap| cap.ratio > LONG_CAP_RATIO)
                    .map_or(0.0, |cap| board.tray_face(i, cap).h * 0.5)
            } else {
                0.0
            };
            self.motion.hover[i].set(target);
        }
    }

    fn insertion_frame(&self, board: &super::LayoutBoard) -> Option<(usize, Frame)> {
        let insert = self.motion.insertion.as_ref()?;
        let cap = self.cells[insert.slot].as_ref()?;
        Some((insert.slot, insert.frame(board.tray_face(insert.slot, cap))))
    }

    fn moving(&self) -> bool {
        self.motion.insertion.is_some()
            || self.motion.turn.position != self.motion.turn.target
            || self
                .motion
                .extraction
                .as_ref()
                .is_some_and(|take| !matches!(take.phase, ExtractPhase::Manual))
            || self
                .motion
                .hover
                .iter()
                .any(|hover| hover.position != hover.target)
    }

    fn advance(&mut self, dt: f32) -> (bool, Option<(f32, f32)>) {
        if let Some(insert) = self.motion.insertion.as_mut() {
            insert.elapsed += dt;
        }
        let inserted = self
            .motion
            .insertion
            .as_ref()
            .is_some_and(|insert| insert.elapsed >= ALIGN + INSERT_LIFT + INSERT);
        if inserted {
            self.motion.insertion = None;
        }

        let extracted = self
            .motion
            .extraction
            .as_mut()
            .is_some_and(|take| take.advance(dt));
        let pending_drop = if extracted {
            self.motion
                .extraction
                .take()
                .and_then(|take| take.pending_drop)
        } else {
            None
        };
        for hover in self.motion.hover.iter_mut().chain([&mut self.motion.turn]) {
            if hover.position != hover.target {
                hover.advance(dt);
            }
        }
        (inserted, pending_drop)
    }
}

impl BenchState {
    pub fn long_hand_frame(&mut self) -> Option<Frame> {
        let motion = &mut self.prepare_box.motion;
        let Some(cap) = self
            .hand
            .held
            .as_ref()
            .filter(|cap| cap.ratio > LONG_CAP_RATIO)
        else {
            motion.turn = Hover::default();
            return None;
        };
        if let Some(extraction) = motion.extraction.as_mut() {
            let cursor = extraction.pending_drop.unwrap_or(self.hand.cursor);
            let hand = self.hand.hand_rect_at(cap, cursor);
            return Some(extraction.frame(cursor, Pose::horizontal(hand)));
        }
        let (x, y) = self.hand.cursor;
        let near_slot = self.prepare_box.cells.iter().enumerate().any(|(i, cell)| {
            let r = self.board_state.tray_rect(i);
            cell.is_none()
                && x >= r.x - 2.5
                && x <= r.x + r.w + 2.5
                && y >= r.y - 12.
                && y <= TRAY_CUT + 36.
        });
        motion.turn.set(if near_slot { 90. } else { 0. });
        if motion.turn.position == 0. {
            return None;
        }
        let hand = self.hand.hand_rect(cap);
        Some(Frame::new(
            hand,
            Pose::held(hand, (x, y), motion.turn.position),
            false,
        ))
    }

    pub fn update_prepare_hover(&mut self) {
        self.prepare_box.update_hover(&self.board_state);
    }

    pub fn insertion_frame(&self) -> Option<(usize, Frame)> {
        self.prepare_box.insertion_frame(&self.board_state)
    }

    pub fn prepare_moving(&self) -> bool {
        self.prepare_box.moving()
    }

    pub fn advance_prepare_motion(&mut self, dt: f32) -> bool {
        let (inserted, pending_drop) = self.prepare_box.advance(dt);
        let Some(cursor) = pending_drop else {
            return inserted;
        };
        self.finish_long_drop(cursor) || inserted
    }

    #[cfg(feature = "ui")]
    pub(super) fn settle_pending_drop(&mut self) {
        if self.prepare_box.motion.drop_pending() {
            let lift = self.prepare_box.motion.extraction.take().unwrap();
            self.finish_long_drop(lift.pending_drop.unwrap());
        }
    }

    fn finish_long_drop(&mut self, cursor: (f32, f32)) -> bool {
        let previous = std::mem::replace(&mut self.hand.cursor, cursor);
        let hit = self.hit(cursor.0, cursor.1);
        let mut dropped = self.drop_hand(hit);
        if !dropped && self.paint(hit, &mut Default::default()) {
            self.save_profile();
            dropped = true;
        }
        self.hand.cursor = previous;
        dropped
    }
}

pub(super) struct PrepareBox {
    pub(super) cells: [Option<Cap>; 9],
    pub(super) motion: PrepareMotion,
    pub(super) hovered: Option<usize>,
}

impl Default for PrepareBox {
    fn default() -> Self {
        Self {
            cells: Default::default(),
            motion: PrepareMotion::default(),
            hovered: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn releasing_mid_turn_preserves_an_off_center_grab() {
        let mut tray = PrepareBox::default();
        let hand = Rect::new(180., 80., 240., 48.);
        let cursor = (210., 104.);
        tray.motion.turn.set(90.);
        tray.advance(HOVER / 3.);
        let pose = Pose::held(hand, cursor, tray.motion.turn.position);
        assert_eq!(pose.angle, 45.);
        let d = 90. * std::f32::consts::FRAC_1_SQRT_2;
        assert!((pose.center.0 - cursor.0 - d).abs() < 0.001);
        assert!((pose.center.1 - cursor.1 - d).abs() < 0.001);
        tray.insert_long_cap(3, hand, cursor);
        let insert = tray.motion.insertion.as_ref().unwrap();
        let first = insert.frame(Rect::new(188., 88., 44., 220.));
        assert_eq!(first.degrees, 45);
        assert_eq!(first.rect, pose.rect());
    }

    #[test]
    fn insertion_aligns_before_crossing_the_lip_in_the_selected_slot() {
        let mut tray = PrepareBox::default();
        let start = Rect::new(12., 314., 180., 36.);
        let destination = Rect::new(318., 150., 36., 180.);
        tray.insert_long_cap(7, start, (102., 332.));
        let frame = |tray: &PrepareBox| tray.motion.insertion.as_ref().unwrap().frame(destination);
        assert!(tray.motion.inserting(7) && !tray.motion.inserting(0));
        assert_eq!(frame(&tray).degrees, 0);
        tray.advance(ALIGN);
        let aligned = frame(&tray);
        assert_eq!(aligned.degrees, 90);
        assert!(!aligned.clipped && (aligned.rect.x - destination.x).abs() < 0.001);
        tray.advance(INSERT_LIFT);
        let above = frame(&tray);
        assert!((above.rect.y + above.rect.h - TRAY_CUT).abs() < 0.001);
        tray.advance(INSERT * 0.5);
        let inserting = frame(&tray);
        assert!(inserting.clipped && inserting.degrees == 90);
        assert!(inserting.rect.y + inserting.rect.h > TRAY_CUT);
        assert!(tray.advance(INSERT).0);
        assert!(!tray.moving());
    }

    #[test]
    fn downward_drag_lifts_first_and_releases_at_the_original_drop_point() {
        let mut tray = PrepareBox::default();
        tray.take_long_cap(Rect::new(150., 140., 36., 180.), 160., false);
        let cursor = (480., 380.);
        let follow = Pose::horizontal(Rect::new(440., 344., 180., 36.));
        let frame = |tray: &mut PrepareBox| {
            tray.motion
                .extraction
                .as_mut()
                .unwrap()
                .frame(cursor, follow)
        };
        let first = frame(&mut tray);
        assert!(first.clipped && first.degrees == 90);
        assert!(tray.defer_long_drop(cursor));
        assert_eq!(tray.advance(EXTRACT_LIFT), (false, None));
        let free = frame(&mut tray);
        assert_eq!(free.degrees, 90);
        assert!(!free.clipped && free.rect.y + free.rect.h < TRAY_CUT);
        assert_eq!(tray.advance(FOLLOW), (false, Some(cursor)));
        assert_eq!(tray.advance(FOLLOW), (false, None));
    }

    #[test]
    fn return_uses_the_original_empty_cell_then_the_first_free_cell() {
        let mut tray = PrepareBox::default();
        let cap = Cap {
            style: serde_json::json!({}),
            layout: "full_104".into(),
            legend: "A".into(),
            origin: None,
            home: Some(6),
            ratio: 1.,
            edited: false,
            tag: None,
        };
        assert!(tray.return_to_cell(cap.clone()));
        assert_eq!(tray.cells[6].as_ref().unwrap().home, Some(6));
        assert!(tray.return_to_cell(cap));
        assert_eq!(tray.cells[0].as_ref().unwrap().home, Some(0));
        assert_eq!(tray.cells.iter().flatten().count(), 2);
    }
}
