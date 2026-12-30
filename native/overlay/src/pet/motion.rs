//! Joint motion uses elapsed time, independent of input rate and cap flight.
use super::{ELEVATION, MAX_YAW, PIVOT, V};
use std::{
    f32::consts::{FRAC_PI_2, PI},
    time::{Duration, Instant},
};

const TICK: Duration = Duration::from_nanos(1_000_000_000 / 60);
const FOLLOW: Duration = Duration::from_nanos(1_000_000_000 / 120);
const TRANSITION: f32 = 0.265;
const SEATED_YAW: f32 = 0.70;
// Fixed model dimensions from model::limbs. The last few units of each
// magnetic jaw wrap around the edge, leaving both ferrules inside.
const SHOULDER: f32 = 72.;
const ARM: f32 = 79.;
const PAD: f32 = 13.;
// Bisect the grey face (y=57..107, z≈65), below the clear switch lid.
const SIDE_INSET: f32 = 52.;
const SIDE_ROLL: f32 = 1.20;
const HANG_ROLL: f32 = 1.04;
const SETTLE: f32 = 0.70;
const CATCH: f32 = 0.17;

fn ease(x: f32) -> f32 {
    let x = x.clamp(0., 1.);
    x * x * (3. - 2. * x)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Dock {
    #[default]
    Free,
    Bottom,
    Left,
    Right,
    Top,
}

impl Dock {
    pub fn name(self) -> &'static str {
        match self {
            Self::Free => "free",
            Self::Bottom => "bottom",
            Self::Left => "left",
            Self::Right => "right",
            Self::Top => "top",
        }
    }
    pub fn read(name: Option<&str>) -> Self {
        match name {
            Some("bottom") => Self::Bottom,
            Some("left") => Self::Left,
            Some("right") => Self::Right,
            Some("top") => Self::Top,
            _ => Self::Free,
        }
    }
    pub fn rest(self) -> Pose {
        let mut p = Pose::default();
        match self {
            Self::Free => {}
            Self::Bottom => {
                p.yaw = -SEATED_YAW;
                p.sit = 1.;
                p.left = -0.51;
                p.right = 0.51;
                p.kick = [1.37; 2];
            }
            Self::Left | Self::Right => {
                let side = if self == Self::Right { 1. } else { -1. };
                p.yaw = 0.;
                p.roll = side * SIDE_ROLL;
                p.grip = [1.; 2];
                p.wrist = side * (FRAC_PI_2 - SIDE_ROLL);
                // Solve the projected shoulder circle at the edge, taking
                // the upper and lower intersection for the respective hands.
                let (s, c) = SIDE_ROLL.sin_cos();
                let z = s * ELEVATION.cos();
                let radius = ARM * c.hypot(z);
                let phase = z.atan2(c);
                let angle = |hand: f32| {
                    let offset = SIDE_INSET - PAD - hand * SHOULDER * c;
                    let a = (offset / radius).asin();
                    side * (if hand > 0. { PI - a } else { a } - phase)
                };
                p.left = angle(-side);
                p.right = angle(side);
            }
            Self::Top => {
                p.yaw = 0.;
                p.roll = HANG_ROLL;
                p.right = PI - HANG_ROLL;
                p.wrist = p.right;
                p.grip = [0., 1.];
                p.left = -HANG_ROLL - 0.16;
                p.legs = [-HANG_ROLL - 0.10, -HANG_ROLL + 0.10];
            }
        }
        p
    }

    // Distance from the shoulder pivot to the first point touching the edge.
    pub fn contact(self) -> f32 {
        match self {
            Self::Left | Self::Right => SIDE_INSET,
            Self::Top => {
                let (s, c) = HANG_ROLL.sin_cos();
                SHOULDER * s + ARM * (s * s + c * c * ELEVATION.cos()) + PAD
            }
            Self::Bottom => (PIVOT - 57.) * ELEVATION.cos() + 70. * ELEVATION.sin(),
            Self::Free => 0.,
        }
    }

    pub fn release_distance(self) -> f32 {
        match self {
            Self::Left | Self::Right => 176.,
            _ => self.contact() + 112.,
        }
    }

    // Project a cuff just like switch.hlsl, including the depth from yaw.
    fn project(roll: f32, yaw: f32, hand: f32, arm: f32) -> V {
        let (s, c) = roll.sin_cos();
        let x = hand * SHOULDER + ARM * arm.sin();
        let down = ARM * arm.cos() * ELEVATION.cos() - x * yaw.sin() * ELEVATION.sin();
        let x = x * yaw.cos();
        V::new(x * c + down * s, down * c - x * s)
    }

    // Normal to and along the edge, mirrored for a left grip.
    fn cuff(self, pose: Pose) -> V {
        let p = if self == Self::Left {
            Self::project(-pose.roll, -pose.yaw, 1., -pose.left)
        } else if self == Self::Top && pose.grip[0] > pose.grip[1] {
            Self::project(pose.roll, pose.yaw, -1., pose.left)
        } else {
            Self::project(pose.roll, pose.yaw, 1., pose.right)
        };
        if self == Self::Top {
            V::new(-p.y, p.x)
        } else {
            p
        }
    }

    fn idle_grip(self, t: f32) -> Pose {
        let mut p = self.rest();
        let envelope = (PI * t).sin().powi(2);
        let phase = 4. * PI * t;
        let wave = phase.sin() * envelope;
        let trail = (phase - 0.65).sin() * envelope;
        if self == Self::Top {
            // Small pendulum arc about one fixed hand. The other hand trails.
            let tilt = 0.055 * wave;
            p.roll += tilt;
            p.wrist -= tilt;
            p.right += 0.065 * trail - tilt;
            p.left += 0.14 * trail - tilt;
            p.legs = [p.legs[0] + 0.09 * trail, p.legs[1] + 0.07 * trail];
            return p;
        }

        // Work in a right-hand grip. Unproject the fixed vertical distance
        // between both hands into the turned shoulder plane.
        let side = if self == Self::Right { 1. } else { -1. };
        let lower = if side > 0. { p.left } else { -p.right };
        let span = Self::project(SIDE_ROLL, 0., -1., lower).y - self.cuff(p).y;
        let roll = SIDE_ROLL - 0.145 * wave;
        let yaw = 0.31 * wave - 0.065 * phase.cos() * envelope;
        let (s, c) = roll.sin_cos();
        let (sy, cy) = yaw.sin_cos();
        let (se, ce) = ELEVATION.sin_cos();
        let dx = -span * s / cy;
        let dy = (span * c + dx * sy * se) / ce;
        // Remove the shoulder spacing. The two equal arm vectors share
        // a midpoint perpendicular to their difference.
        let x = dx + 2. * SHOULDER;
        let k = (ARM * ARM / (x * x + dy * dy) - 0.25).max(0.).sqrt();
        let angle = |hand: f32| side * (dy * k - hand * x * 0.5).atan2(-x * k - hand * dy * 0.5);
        p.left = angle(-side);
        p.right = angle(side);
        p.roll = side * roll;
        p.yaw = side * yaw;
        p.wrist = side * (c * ce).atan2(s * cy + c * sy * se);
        p
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Pose {
    pub yaw: f32,
    pub press: f32,
    pub left: f32,
    pub right: f32,
    pub roll: f32,
    pub legs: [f32; 2],
    pub kick: [f32; 2],
    pub sit: f32,
    pub grip: [f32; 2],
    pub wrist: f32,
}

impl Default for Pose {
    fn default() -> Self {
        Self {
            yaw: -0.19,
            press: 0.,
            left: -0.32,
            right: 0.32,
            roll: 0.,
            legs: [0.; 2],
            kick: [0.; 2],
            sit: 0.,
            grip: [0.; 2],
            wrist: 0.,
        }
    }
}

impl Pose {
    // Reflect the joints in model space, leaving the cap and its legend intact.
    pub(super) fn mirrored(self) -> Self {
        Self {
            yaw: -self.yaw,
            roll: -self.roll,
            left: -self.right,
            right: -self.left,
            wrist: -self.wrist,
            grip: [self.grip[1], self.grip[0]],
            legs: [-self.legs[1], -self.legs[0]],
            kick: [self.kick[1], self.kick[0]],
            ..self
        }
    }

    pub fn resting(mut self) -> bool {
        if self.press != 0. && self.press != 1. {
            return false;
        }
        self.press = 0.;
        if self.sit == 1. {
            return Self {
                yaw: -self.yaw.abs(),
                ..self
            } == Dock::Bottom.rest();
        }
        if self.grip == [1., 0.] {
            return self == Dock::Top.rest().mirrored();
        }
        [Dock::Free, Dock::Top, Dock::Left, Dock::Right]
            .iter()
            .any(|dock| self == dock.rest())
    }

    fn transition(self, end: Self, t: f32) -> Self {
        if t >= 1. {
            return end;
        }
        let a = ease(t);
        let blend = |x: f32, y: f32| x + (y - x) * a;
        let roll_delta = (end.roll - self.roll + PI).rem_euclid(2. * PI) - PI;
        let arm = if end.grip != [0.; 2] {
            ease(t * 1.2)
        } else {
            a
        };
        Self {
            yaw: blend(self.yaw, end.yaw),
            press: 0.,
            roll: self.roll + roll_delta * a,
            left: self.left + (end.left - self.left) * arm,
            right: self.right + (end.right - self.right) * arm,
            legs: std::array::from_fn(|i| blend(self.legs[i], end.legs[i])),
            kick: std::array::from_fn(|i| blend(self.kick[i], end.kick[i])),
            sit: blend(self.sit, end.sit),
            grip: std::array::from_fn(|i| self.grip[i] + (end.grip[i] - self.grip[i]) * arm),
            wrist: blend(self.wrist, end.wrist),
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Pendulum {
    angle: f32,
    velocity: f32,
}
impl Pendulum {
    fn step(&mut self, impulse: f32, dt: f32, frequency: f32, limit: f32) -> f32 {
        self.velocity = (self.velocity + impulse).clamp(-22., 22.);
        let steps = (dt * 160.).ceil().max(1.) as u32;
        let h = dt / steps as f32;
        for _ in 0..steps {
            self.velocity -= (frequency * frequency * self.angle + 9.2 * self.velocity) * h;
            self.angle = (self.angle + self.velocity * h).clamp(-limit, limit);
        }
        if self.angle.abs() < 0.001 && self.velocity.abs() < 0.025 {
            *self = Self::default();
        }
        self.angle
    }
}

// The stem moves independently of the body's idle or drag gesture.
struct Stroke {
    start: Instant,
    next: Instant,
    from: f32,
    down: bool,
}

pub struct Motion {
    pub pose: Pose,
    pub bare_until: Option<Instant>,
    stroke: Option<Stroke>,
    press: f32,
    held: bool,
    start: Instant,
    next: Instant,
    action: usize,
    pub dock: Dock,
    pub hang_left: bool,
    approach_x: f32,
    from: Pose,
    transition: Option<Instant>,
    dragging: bool,
    greeting: bool,
    facing_right: bool,
    horizontal: f32,
    look_after: Instant,
    rng: fastrand::Rng,
    stretch: f32,
    closing: f32,
    // Distances from the resting pivot, in model units.
    preview_gap: f32,
    pull: f32,
    last: Instant,
    travel: V,
    velocity: V,
    swing: [Pendulum; 4],
    tick: Duration,
    follow: Duration,
}

impl Motion {
    pub fn new(now: Instant) -> Self {
        let start = now + Duration::from_millis(2600);
        Self {
            pose: Pose::default(),
            start,
            next: start,
            action: 0,
            bare_until: None,
            stroke: None,
            press: 0.,
            held: false,
            dock: Dock::Free,
            hang_left: false,
            approach_x: 0.,
            from: Pose::default(),
            transition: None,
            dragging: false,
            greeting: false,
            facing_right: false,
            horizontal: 0.,
            look_after: now,
            rng: fastrand::Rng::new(),
            stretch: 0.,
            closing: 0.,
            preview_gap: 0.,
            pull: 0.,
            last: now,
            travel: V::default(),
            velocity: V::default(),
            swing: [Pendulum::default(); 4],
            tick: TICK,
            follow: FOLLOW,
        }
    }

    /// Match the active monitor's refresh cadence so gestures do not beat against it.
    pub fn set_refresh(&mut self, hz: u32) {
        let hz = hz.clamp(60, 160);
        let idle_hz = if hz > 90 { hz / 2 } else { hz };
        self.follow = Duration::from_nanos(1_000_000_000 / u64::from(hz));
        self.tick = Duration::from_nanos(1_000_000_000 / u64::from(idle_hz));
    }

    pub fn deadline(&self) -> Instant {
        let next = self.bare_until.map_or(self.next, |t| t.min(self.next));
        self.stroke.as_ref().map_or(next, |s| next.min(s.next))
    }

    pub fn drawn_pose(&self) -> Pose {
        Pose {
            press: self.press,
            ..self.pose
        }
    }

    /// Keep one arm up and waving until told to stop.
    pub fn greet(&mut self, on: bool, now: Instant) {
        if on == self.greeting || on && (self.dock != Dock::Free || self.dragging || self.moving()) {
            return;
        }
        self.greeting = on;
        if on {
            self.start = now;
        } else {
            self.from = self.pose;
            self.transition = Some(now);
            self.last = now;
        }
        self.next = now;
    }

    pub fn press(&mut self, now: Instant) {
        self.bare_until = None;
        self.held = true;
        self.press = 0.;
        self.stroke = Some(Stroke {
            start: now,
            next: now + self.follow,
            from: 0.,
            down: true,
        });
    }

    pub fn eject(&mut self, now: Instant, held: bool) {
        self.bare_until = Some(now + super::BARE);
        self.release_stem(now, held);
    }

    pub fn release_stem(&mut self, now: Instant, held: bool) {
        self.held = held;
        self.stroke = (self.press != 0.).then_some(Stroke {
            start: now,
            next: now + self.follow,
            from: self.press,
            down: false,
        });
    }

    fn advance_stem(&mut self, now: Instant) {
        if let Some(stroke) = &mut self.stroke
            && now >= stroke.next
        {
            let t = now.saturating_duration_since(stroke.start).as_secs_f32()
                / if stroke.down { 0.053 } else { 0.112 };
            if t >= 1. {
                self.press = f32::from(stroke.down);
                self.stroke = None;
            } else {
                self.press = if stroke.down {
                    t * t * (3. - 2. * t)
                } else {
                    // The spring crosses rest once, then stops at the upper detent.
                    stroke.from * (1. - t).powi(2) * (1. - 3.2 * t)
                };
                stroke.next = keycap_workbench::frame_clock::advance(
                    stroke.next,
                    now,
                    self.follow,
                );
            }
        }
        if self.bare_until.is_some_and(|t| now >= t) {
            self.bare_until = None;
            if self.held {
                self.press(now);
            }
        }
    }

    fn orient(&self, mut target: Pose) -> Pose {
        if self.dock == Dock::Top && self.hang_left {
            return target.mirrored();
        }
        if self.dock == Dock::Bottom && self.facing_right {
            target.yaw = SEATED_YAW;
        }
        target
    }

    fn target(&self) -> Pose {
        self.orient(self.dock.rest())
    }

    pub fn turn_to(&mut self, right: bool, now: Instant) {
        if self.dock == Dock::Bottom && self.facing_right != right {
            self.facing_right = right;
            self.from = self.pose;
            self.transition = Some(now);
            self.next = now + self.follow;
            self.look_after = now + Duration::from_millis(1350);
        }
    }

    pub fn notice_cursor(&mut self, right: bool, now: Instant) {
        if self.dock == Dock::Bottom
            && !self.dragging
            && self.pose.sit == 1.
            && now >= self.look_after
            && self.rng.bool()
        {
            self.turn_to(right, now);
        }
    }

    pub fn place(&mut self, dock: Dock) {
        self.dock = dock;
        self.pose = self.target();
        self.stretch = 0.;
        self.closing = 0.;
        self.preview_gap = 0.;
        self.pull = 0.;
        self.transition = None;
    }

    pub fn drag(&mut self, delta: V, now: Instant) {
        if !self.dragging {
            if self.stretch == 0. {
                // Sliding along an already gripped edge keeps the pad there.
                self.preview_gap = 0.;
                self.pull = 0.;
            }
            self.last = now;
            self.dragging = true;
            self.greeting = false;
            self.horizontal = 0.;
            self.approach_x = 0.;
            if self.transition.is_none() && self.pose != self.target() {
                self.from = self.pose;
                self.transition = Some(now);
            }
        }
        self.next = self.next.min(now + self.follow);
        // Weight the last stretch of pointer travel by distance, not event rate.
        // A pause or a tiny reversal at the lip must not change the leading hand.
        let distance = delta.x.hypot(delta.y);
        if distance > 0. && self.dock != Dock::Top {
            let weight = 1. - (-distance / 64.).exp();
            self.approach_x += (delta.x / distance - self.approach_x) * weight;
        }
        if self.dock == Dock::Bottom {
            // Measure from the latest reversal, independent of mouse event rate.
            let reverse = if self.facing_right { -delta.x } else { delta.x };
            self.horizontal = (self.horizontal + reverse).max(0.);
            if self.horizontal >= 14. {
                self.horizontal = 0.;
                if self.pose.sit == 1. {
                    self.turn_to(!self.facing_right, now);
                } else {
                    // Change the landing pose without restarting the sit animation.
                    self.facing_right = !self.facing_right;
                }
            }
        }
        self.travel = self.travel + delta;
    }

    pub fn aim(&mut self, dock: Dock, now: Instant) {
        if self.dock != dock {
            self.horizontal = 0.;
            if dock == Dock::Top {
                if self.approach_x.abs() > 0.12 {
                    self.hang_left = self.approach_x < 0.;
                }
                self.approach_x = 0.;
            }
            self.from = self.pose;
            self.preview_gap = match dock {
                Dock::Left | Dock::Right => 40.,
                Dock::Top => 20.,
                _ => 0.,
            };
            self.pull = 0.;
            self.closing = 0.;
            self.dock = dock;
            self.transition = Some(now);
            self.next = self.next.min(now + self.follow);
        }
    }

    // Fade out the attraction as the pointer pulls inwards. At release
    // distance the pivot already follows the pointer, avoiding a snap.
    pub fn pull_from_edge(&mut self, distance: f32) {
        let start = self.dock.contact() + self.preview_gap;
        let pull = (distance - start).max(0.);
        self.pull = if self.preview_gap == 0. {
            // An existing grip follows the pointer directly. Starting a new
            // preview ramp here would skip the catch on a quick tug and drop.
            if pull > 0. {
                self.stretch = 1.;
                self.closing = 0.;
            }
            pull
        } else {
            pull * pull / (self.dock.release_distance() - start)
        };
    }

    pub fn release(&mut self, now: Instant) {
        self.dragging = false;
        self.last = self.last.max(now);
        self.look_after = now + Duration::from_secs(2);
        self.next = self.next.min(now + self.follow);
    }

    pub fn pinned(&self) -> bool {
        matches!(self.dock, Dock::Left | Dock::Right | Dock::Top)
            && ((self.stretch == 0. && self.transition.is_none())
                || (self.preview_gap == 0. && self.pull == 0.))
    }

    // The leading hand meets the edge first. From then on the pivot follows
    // its projected arc, so the hand stays put even while the body swings.
    pub fn edge_offset(&self) -> V {
        let ramp = self.stretch * (2. - self.stretch);
        if self.dock == Dock::Bottom {
            return V::new(18. * ramp, 0.);
        }
        let gap = (self.preview_gap + self.pull) * ramp;
        if self.pinned() {
            let delta = self.dock.cuff(self.pose) - self.dock.cuff(self.target());
            return V::new(delta.x, -delta.y);
        }
        if self.closing == 0. || self.stretch == 0. {
            return V::new(gap, 0.);
        }
        let hold = ease(self.closing / CATCH);
        let delta = self.dock.cuff(self.pose) - self.dock.cuff(self.target());
        V::new(gap + (delta.x - gap) * hold, -delta.y * hold)
    }

    fn reach(&self, elapsed: f32) -> Pose {
        let mut end = self.dock.rest();
        let top = self.dock == Dock::Top;
        let side = if self.dock == Dock::Left { -1. } else { 1. };
        // The fingers approach in short, staggered, diminishing arcs.
        // A quick release lets the first reversal finish before contact.
        let open = 1. - ease(self.closing / CATCH);
        let wave = |delay: f32| {
            let t = (elapsed - delay).max(0.);
            let envelope = 1. - ease(t / 0.80);
            if envelope == 0. {
                return 0.;
            }
            (t * 16.).sin() * (-2.5 * t).exp() * envelope * open
        };
        let preview = f32::from(self.preview_gap > 0.);
        if self.preview_gap > 0. || self.pull > 0. {
            let since_contact = self.closing - CATCH;
            let t = since_contact.max(0.);
            // A fresh reach on release, even after the preview has gone
            // to sleep. Peak just before contact so the shoulder is already
            // yielding as the cuff pins. The rods never change length.
            let peak = CATCH - 0.04;
            let lead = self.closing - peak;
            // A short pull from an existing grip only needs a small catch.
            let strength = preview.max(ease(self.pull / (ARM * 0.6)));
            let reach = strength * ease(self.closing / peak);
            if top {
                // Let the weight swing underneath the pinned hand. The loose
                // arm and feet follow gravity with a little lag.
                let weight = 1. - ease(t / (SETTLE - CATCH));
                let arc = -0.17 * preview * (t * 12.).cos() * weight;
                end.roll += arc;
                // Let the arm pass through vertical under the body's weight.
                let swing = 0.19 * reach * (lead * 12.).cos() * weight;
                end.right += swing - arc - 0.39 * wave(0.14);
                end.wrist -= arc;
                let trail = 0.14 * reach * (since_contact * 14.).sin() * weight;
                end.left += trail - arc;
                end.legs[0] += trail - arc;
                end.legs[1] += 0.7 * trail - arc;
            } else {
                let lean = 0.16 * preview * (1. - ease((since_contact + 0.06) / 0.32));
                end.roll -= side * lean;
                end.wrist += side * lean;
                // The feet lag the automatic turn even if the pointer stops.
                end.legs = [-side * 0.48 * wave(0.10), -side * 0.43 * wave(0.08)];
                if self.dock == Dock::Left {
                    end.legs.swap(0, 1);
                }
                let (upper, lower) = if self.dock == Dock::Right {
                    (&mut end.right, &mut end.left)
                } else {
                    (&mut end.left, &mut end.right)
                };
                let take_weight = reach * (1. - ease(lead / 0.23));
                let lag = strength * (1. - open) * (1. - ease(t / 0.23));
                let tuck = 0.14 * preview * (1. - ease(t / 0.29));
                *upper -= side * (0.30 * wave(0.185) + 0.18 * take_weight);
                *lower += side * (0.37 * wave(0.245) - 0.17 * lag - tuck);
            }
        }
        // Start uncurling on the way out. Finish the turn after undocking
        // so the raised hand has room to swing past the edge.
        let travel = self.dock.release_distance() - self.dock.contact() - self.preview_gap;
        end = self
            .orient(end)
            .transition(Pose::default(), 0.54 * open * self.pull / travel);
        let mut pose = self.from.transition(end, elapsed / TRANSITION);
        if !top && elapsed < 0.325 {
            // Turn the shoulder into the screen before lifting the upper arm.
            let raise = ease((elapsed - 0.145) / 0.18);
            let i = usize::from(self.dock == Dock::Right);
            if i == 1 {
                pose.right = self.from.right + (end.right - self.from.right) * raise;
            } else {
                pose.left = self.from.left + (end.left - self.from.left) * raise;
            }
            pose.grip[i] = self.from.grip[i]
                + (end.grip[i] - self.from.grip[i]) * ease((elapsed - 0.105) / 0.135);
        }
        pose
    }

    pub fn attraction(&self, now: Instant) -> f32 {
        if self.preview_gap == 0. && matches!(self.dock, Dock::Left | Dock::Right | Dock::Top) {
            return 1.;
        }
        if self.dock == Dock::Bottom && self.from.sit == 1. {
            // Turning in place must not interpolate the seat back to the drag anchor.
            return 1.;
        }
        if self.dock == Dock::Free {
            return 0.;
        }
        self.transition.map_or(1., |s| {
            let t = now.saturating_duration_since(s).as_secs_f32();
            if matches!(self.dock, Dock::Left | Dock::Right) {
                ease((t - 0.19) / 0.17)
            } else {
                ease(t / TRANSITION)
            }
        })
    }

    fn moving(&self) -> bool {
        self.transition.is_some() || self.swing.iter().any(|p| p.velocity != 0. || p.angle != 0.)
    }

    pub fn advance(&mut self, now: Instant) {
        self.advance_stem(now);
        if now < self.next {
            return;
        }
        if self.dragging
            || self.stretch > 0.
            || self.travel.x != 0.
            || self.travel.y != 0.
            || self.moving()
        {
            let dt = now
                .saturating_duration_since(self.last)
                .as_secs_f32()
                .clamp(0.001, 0.06);
            self.last = now;
            let elapsed = self.transition.map_or(f32::INFINITY, |s| {
                now.saturating_duration_since(s).as_secs_f32()
            });
            let reaching = match self.dock {
                Dock::Free => false,
                Dock::Bottom => self.dragging && (self.stretch > 0. || self.pose.sit < 1.),
                // A quick release still shows the first full swing.
                _ => self.dragging || elapsed < 0.47,
            };
            let gripping = matches!(self.dock, Dock::Left | Dock::Right | Dock::Top);
            let rate = if reaching {
                7.
            } else if gripping {
                -1. / SETTLE
            } else {
                -6.5
            };
            self.stretch = (self.stretch + dt * rate).clamp(0., 1.);
            self.closing = if gripping && !reaching {
                (1. - self.stretch) * SETTLE
            } else {
                0.
            };
            let speed = self.travel * (1. / dt);
            self.travel = V::default();
            let impulse = (speed - self.velocity) * (1. - (-dt * 35.).exp());
            self.velocity = self.velocity + impulse;
            let mut pose = if gripping {
                self.reach(elapsed)
            } else {
                self.from.transition(self.target(), elapsed / TRANSITION)
            };
            let duration = if gripping { 1.05 } else { TRANSITION };
            if elapsed >= duration {
                self.transition = None;
            }
            let (s, c) = pose.roll.sin_cos();
            let across = (impulse.x * c - impulse.y * s).clamp(-2600., 2600.);
            let vertical = (impulse.y * c + impulse.x * s).clamp(-2400., 2400.);
            let free = 1. - pose.grip[0].max(pose.grip[1]);
            let legs = (1. - pose.sit) * (1. - pose.grip[0].min(pose.grip[1]));
            let left = self.swing[0].step((-across + vertical * 0.38) * 0.0054, dt, 13.4, 0.97);
            let right = self.swing[1].step((-across - vertical * 0.38) * 0.0052, dt, 14.7, 0.97);
            pose.left += left.min(0.25) * (1. - pose.grip[0]);
            pose.right += right.max(-0.25) * (1. - pose.grip[1]);
            pose.legs[0] +=
                self.swing[2].step((-across + vertical * 0.16) * 0.0054, dt, 15.6, 0.62) * legs;
            pose.legs[1] +=
                self.swing[3].step((-across - vertical * 0.16) * 0.0049, dt, 16.8, 0.62) * legs;
            pose.kick[0] += left.abs() * 0.70 * legs;
            pose.kick[1] += right.abs() * 0.70 * legs;
            pose.roll -= (left + right) * 0.072 * free * legs;
            self.pose = pose;
            let pulling = if reaching {
                self.stretch < 1.
            } else {
                self.stretch > 0.
            };
            if pulling || self.moving() {
                self.next = keycap_workbench::frame_clock::advance(
                    self.next,
                    now,
                    self.follow,
                );
            } else {
                if !self.dragging {
                    self.pose = self.target();
                }
                self.velocity = V::default();
                self.start = now + Duration::from_secs(4);
                self.next = self.start;
            }
            return;
        }
        if self.greeting {
            let t = now.saturating_duration_since(self.start).as_secs_f32();
            let raise = ease(t / 0.30);
            self.pose = Pose::default();
            self.pose.yaw -= 0.14 * raise;
            self.pose.left -= 0.13 * raise;
            self.pose.right += raise * (2.16 + 0.30 * (t * 11.).sin());
            self.next = self.start
                + self.follow
                    * (1 + (now.saturating_duration_since(self.start).as_nanos()
                        / self.follow.as_nanos()) as u32);
            return;
        }
        if self.dock == Dock::Bottom && self.next == self.start && self.rng.u8(0..3) == 0 {
            self.turn_to(!self.facing_right, now);
            return;
        }
        const LENGTHS: [f32; 6] = [1.8, 2.2, 1.6, 2., 1.85, 2.42];
        const REST: [u64; 6] = [11, 14, 9, 13, 8, 12];
        let elapsed = now.saturating_duration_since(self.start).as_secs_f32();
        let length = match self.dock {
            Dock::Left | Dock::Right => 2.25,
            Dock::Top => 2.8,
            _ => LENGTHS[self.action],
        };
        if elapsed >= length {
            self.pose = self.target();
            let pause = match self.dock {
                Dock::Left | Dock::Right => self.rng.u64(7..14),
                Dock::Top => self.rng.u64(13..23),
                _ => REST[self.action],
            };
            self.start = now + Duration::from_secs(pause);
            self.next = self.start;
            self.action = (self.action + 1) % LENGTHS.len();
        } else {
            let t = elapsed / length;
            self.pose = match self.dock {
                Dock::Left | Dock::Right | Dock::Top => self.orient(self.dock.idle_grip(t)),
                _ => Self::sample(self.action, t),
            };
            if self.dock == Dock::Bottom {
                let mut p = self.target();
                let wave = (t * PI * 4.).sin() * (t * PI).sin().powi(2);
                p.yaw += (self.pose.yaw + 0.19) * 0.54;
                p.left += self.pose.left + 0.32;
                p.right += self.pose.right - 0.32;
                p.kick = [1.37 + wave * 0.12, 1.37 - wave * 0.12];
                self.pose = p;
            }
            self.next = self.start
                + self.tick
                    * (1 + (now.saturating_duration_since(self.start).as_nanos()
                        / self.tick.as_nanos()) as u32);
        }
    }

    pub fn sample(action: usize, t: f32) -> Pose {
        let mut pose = Pose::default();
        let smooth = |x: f32| {
            let x = x.clamp(0.0, 1.0);
            x * x * (3.0 - 2.0 * x)
        };
        let move_out = smooth(t / 0.34) * smooth((1.0 - t) / 0.39);
        let sway = (t * std::f32::consts::TAU).sin() * move_out;
        match action {
            0 => {
                pose.yaw += 0.54 * move_out;
                pose.left -= 0.11 * sway;
                pose.right -= 0.12 * sway;
            }
            1 => {
                pose.yaw -= 0.14 * move_out;
                pose.right += move_out * (1.63 + 0.24 * (t * 24.0 - 2.0).sin());
                pose.left -= 0.13 * move_out;
            }
            2 => {
                pose.left -= 0.40 * move_out + 0.17 * sway;
                pose.right += 0.40 * move_out - 0.17 * sway;
            }
            4 => {
                pose.right += 1.06 * move_out;
                pose.left -= 1.06 * move_out;
                pose.legs = [-0.18 * move_out, 0.18 * move_out];
                pose.roll = 0.10 * sway;
            }
            5 => {
                pose.yaw += 0.24 * sway;
                pose.kick = [
                    0.65 * move_out * (0.5 + 0.5 * sway),
                    0.65 * move_out * (0.5 - 0.5 * sway),
                ];
                pose.left -= 0.38 * move_out;
                pose.right += 0.41 * move_out;
            }
            _ => {
                pose.yaw -= (MAX_YAW + pose.yaw) * move_out;
                pose.left -= 0.22 * move_out;
                pose.right += 0.11 * sway;
            }
        }
        pose
    }
}

#[test]
fn greeting_waves_at_once_and_lowers_the_arm_from_wherever_it_is() {
    let start = Instant::now();
    let mut pet = Motion::new(start);
    pet.greet(true, start);
    let mut now = start;
    let mut run = |pet: &mut Motion, millis: u64| {
        let until = now + Duration::from_millis(millis);
        let (mut low, mut high) = (f32::MAX, f32::MIN);
        while pet.deadline() <= until {
            now = pet.deadline();
            pet.advance(now);
            low = low.min(pet.pose.right);
            high = high.max(pet.pose.right);
        }
        now = until;
        (low, high)
    };
    assert!(run(&mut pet, 350).1 > 2.);
    let (low, high) = run(&mut pet, 6000);
    assert!(low > 2.1 && high < 2.85 && high - low > 0.5, "{low} {high}");
    // Speech ejects caps without lowering the arm.
    pet.eject(start + Duration::from_millis(6350), false);
    assert!(run(&mut pet, 200).0 > 2.1);
    let raised = pet.pose.right;
    pet.greet(false, start + Duration::from_millis(6550));
    let (low, high) = run(&mut pet, 60);
    assert!(high <= raised && low > 0.32, "手臂不应突然落下");
    run(&mut pet, 400);
    assert!(pet.pose == Pose::default());
    // Catching the pet mid-wave stops it, and it stays stopped while held.
    pet.greet(true, start + Duration::from_millis(7010));
    run(&mut pet, 500);
    pet.drag(V::new(8., 0.), start + Duration::from_millis(7510));
    pet.greet(true, start + Duration::from_millis(7510));
    run(&mut pet, 600);
    assert!(pet.pose.right < 1.2);
}

#[test]
fn sitting_can_follow_a_cursor_or_turn_at_rest_without_always_turning() {
    let now = Instant::now();
    for trigger in 0..2 {
        let mut turned = 0;
        for seed in 1..=48 {
            let mut pet = Motion::new(now);
            pet.rng = fastrand::Rng::with_seed(seed);
            pet.place(Dock::Bottom);
            match trigger {
                0 => pet.notice_cursor(true, now),
                _ => pet.advance(pet.deadline()),
            }
            turned += usize::from(pet.facing_right);
            if pet.facing_right {
                pet.notice_cursor(false, now + Duration::from_millis(30));
                assert!(pet.facing_right);
                assert_eq!(pet.pose.sit, 1.);
            }
        }
        assert!(
            turned > 0 && turned < 48,
            "trigger {trigger} turned {turned} times"
        );
    }
}

#[test]
fn seated_drag_follows_each_reversal_without_randomly_ignoring_a_gesture() {
    let now = Instant::now();
    let mut followed = 0;
    for seed in 1..=48 {
        let mut pet = Motion::new(now);
        pet.rng = fastrand::Rng::with_seed(seed);
        pet.place(Dock::Bottom);
        let mut matched = true;
        for dx in [1., -1., 1., -1.] {
            pet.drag(V::new(dx * 4., 0.), now);
            let before = pet.facing_right;
            pet.drag(V::new(dx * 10., 0.), now);
            matched &= before != pet.facing_right && pet.facing_right == (dx > 0.);
        }
        pet.release(now);
        followed += usize::from(matched);
    }
    assert_eq!(followed, 48);
}
