use std::{
    collections::VecDeque,
    ops::{Add, Mul, Sub},
    time::{Duration, Instant},
};

pub use keycap_spec::{PhysicsMaterial, SpecialKind};

mod resting;

const MAX_CAPS: usize = 80;
pub const STEP: Duration = Duration::from_nanos(8_333_333);
const REFERENCE_AREA: f32 = 108.0 * 108.0;
const DEFAULT_RESTITUTION: f32 = 0.12;
const DEFAULT_FRICTION: f32 = 0.4;
const REST_ENTRY_SPEED: f32 = 90.0;
const REST_ENTRY_STEPS: u16 = 8;
const SLEEP_SPEED: f32 = 18.0;
const SLEEP_TRAVEL: f32 = 0.18;
const FABRIC_CONTACT_GRACE: f32 = 0.055;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Direction {
    #[default]
    Up,
    Down,
    Left,
    Right,
}

impl From<&str> for Direction {
    fn from(value: &str) -> Self {
        match value {
            "down" => Self::Down,
            "left" => Self::Left,
            "right" => Self::Right,
            _ => Self::Up,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct PhysicsParams {
    pub life: Duration,
    pub launch_speed: f32,
    pub launch_spin: f32,
    pub gravity_acceleration: f32,
    pub linear_drag: f32,
    pub angular_drag: f32,
    pub wall_restitution: f32,
    pub wall_friction: f32,
    pub wall_bounce_speed: f32,
    pub iterations: usize,
    /// Zero disables the near-rest passes and sleeping.
    pub resting_iterations: usize,
}

impl Default for PhysicsParams {
    fn default() -> Self {
        Self {
            life: Duration::from_secs(8),
            launch_speed: 850.0,
            launch_spin: 600.0,
            gravity_acceleration: 980.0,
            linear_drag: 0.12,
            angular_drag: 0.2,
            wall_restitution: 0.16,
            wall_friction: 0.5,
            wall_bounce_speed: 75.0,
            iterations: 2,
            resting_iterations: 36,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct V {
    pub x: f32,
    pub y: f32,
}

impl V {
    pub fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    fn dot(self, other: Self) -> f32 {
        self.x * other.x + self.y * other.y
    }

    fn cross(self, other: Self) -> f32 {
        self.x * other.y - self.y * other.x
    }

    fn perp(self) -> Self {
        Self::new(-self.y, self.x)
    }
}

impl Add for V {
    type Output = Self;
    fn add(self, rhs: Self) -> Self {
        Self::new(self.x + rhs.x, self.y + rhs.y)
    }
}

impl Sub for V {
    type Output = Self;
    fn sub(self, rhs: Self) -> Self {
        Self::new(self.x - rhs.x, self.y - rhs.y)
    }
}

impl Mul<f32> for V {
    type Output = Self;
    fn mul(self, rhs: f32) -> Self {
        Self::new(self.x * rhs, self.y * rhs)
    }
}

const MAX_YARN_COMPRESSION: f32 = 0.40;

/// The desktop and shallow tray share the same 120 Hz contact response.
/// Wool retains peak strain. Only resilient materials use the springs.
#[derive(Clone, Default)]
pub struct Deformation {
    compression: [f32; 2],
    packed: [f32; 2],
    speed: [f32; 2],
    kind: SpecialKind,
    rebounds: u8,
    since_hit: f32,
}

impl Deformation {
    pub fn scale(&self) -> V {
        let [x, y] = self.compression;
        let spread = match self.kind {
            SpecialKind::Yarn => 0.,
            SpecialKind::Lace => 0.21,
            SpecialKind::Jelly => 0.82,
            _ => 0.5,
        };
        V::new(1. - x + y * spread, 1. - y + x * spread)
    }

    pub fn moving(&self) -> bool {
        if self.kind == SpecialKind::Yarn {
            return self.compression != self.packed;
        }
        self.compression != [0.; 2] || self.speed != [0.; 2]
    }

    // A new drop gets the full coefficient and shape kick. Keep the same
    // history across free flight, even if the next landing is seconds away.
    fn resilience(&self) -> f32 {
        match self.rebounds {
            0 => 1.,
            1 => 0.60,
            2 => 0.28,
            _ => 0.10,
        }
    }

    pub fn response(&self, mut material: PhysicsMaterial) -> PhysicsMaterial {
        if material.kind == SpecialKind::Jelly {
            material.restitution *= self.resilience();
        }
        material
    }

    pub fn rest(&mut self) {
        self.rebounds = 0;
        self.since_hit = 0.;
    }

    /// The normal is expressed in the same frame as the strain. Textiles on
    /// the desktop use the contact's tangent and normal even while spinning.
    pub fn impact(&mut self, speed: f32, material: PhysicsMaterial, normal: [f32; 2]) {
        self.kind = material.kind;
        if speed <= 22. {
            return;
        }
        if self.kind == SpecialKind::Yarn {
            // Repeated contacts do not accumulate damage or store spring energy.
            let peak = ((speed - 22.) * material.softness * 0.00084).min(MAX_YARN_COMPRESSION);
            for (packed, axis) in self.packed.iter_mut().zip(normal) {
                *packed = packed.max(peak * axis.powi(2).min(1.));
            }
            return;
        }
        let (gain, limit) = match self.kind {
            SpecialKind::Jelly => (0.057, 21.),
            SpecialKind::Lace => (0.075, 21.9),
            _ => (0.040, 16.),
        };
        let mut kick = (material.softness * (speed - 22.) * gain).min(limit);
        let mut ceiling = limit;
        if self.kind == SpecialKind::Jelly {
            // A cluster of solver impulses is one impact. A second kick
            // must not saturate at the same amplitude as the first one.
            let strength = self.resilience();
            kick *= strength;
            ceiling = 16. * strength;
            if speed > 55. && (self.rebounds == 0 || self.since_hit >= 0.05) {
                self.rebounds = (self.rebounds + 1).min(3);
                self.since_hit = 0.;
            }
        }
        for (v, axis) in self.speed.iter_mut().zip(normal) {
            *v = (*v + kick * axis.powi(2)).min(ceiling.max(*v));
        }
    }

    pub fn advance(&mut self, dt: f32) {
        self.advance_loaded(dt, 0., f32::INFINITY);
    }

    fn advance_loaded(&mut self, dt: f32, load: f32, max_gain: f32) {
        self.since_hit += dt;
        if self.kind == SpecialKind::Yarn {
            self.packed[1] = self.packed[1].max(load.min(MAX_YARN_COMPRESSION));
            for i in 0..2 {
                // Compact over a few frames, then stay exactly at that thickness.
                let rate = (self.packed[i] * 14.).max(1.).min(self.speed[i] + max_gain);
                self.compression[i] = (self.compression[i] + rate * dt).min(self.packed[i]);
                self.speed[i] = if self.compression[i] < self.packed[i] {
                    rate
                } else {
                    0.
                };
            }
            return;
        }
        let (stiffness, damping, lower, upper) = match self.kind {
            SpecialKind::Jelly => {
                // Preserve the original squeeze and first overshoot, then
                // dissipate the residual oscillation before the next contact.
                let tail = self.rebounds > 1 || self.since_hit > 0.235;
                (265., if tail { 25. } else { 8.8 }, -0.23, 0.46)
            }
            SpecialKind::Lace => (74., 16., 0., 0.84),
            _ => (260., 18., -0.12, 0.28),
        };
        for i in 0..2 {
            let target = if i == 1 { load.min(upper) } else { 0. };
            let amount = &mut self.compression[i];
            let speed = &mut self.speed[i];
            let mut drag = damping;
            if *speed < 0. && *amount > 0.5 {
                let fold = ((*amount - 0.5) / 0.30).min(1.);
                drag += 46. * fold * fold;
            }
            let gain = -(stiffness * (*amount - target) + drag * *speed) * dt;
            *speed += gain.min(max_gain);
            *amount = (*amount + *speed * dt).clamp(lower, upper);
            if *amount == upper && *speed > 0. {
                *speed = 0.;
            }
            if (*amount - target).abs() < 0.00055 && speed.abs() < 0.012 {
                *amount = target;
                *speed = 0.0;
            }
        }
    }
}

/// A spoken character shares the ordinary rigid body after two distinct
/// impacts. Contact solver iterations and sustained pressure count only once.
pub struct Letter {
    impacts: u8,
    separated: u8,
    spread: f32,
    turning: f32,
}

impl Letter {
    pub fn impacts(&self) -> u8 {
        self.impacts
    }
    pub fn turn(&self) -> f32 {
        self.turning
    }
}

pub struct Body {
    pub id: u64,
    pub sprite: u64,
    pub width: f32,
    pub height: f32,
    gravity: f32,
    pub position: V,
    pub angle: f32,
    /// Last completed fixed step for the renderer. No change to solver time.
    pub previous: Option<(V, f32)>,
    previous_shape: (V, V),
    pub letter: Option<Letter>,
    pub axes: [V; 2],
    velocity: V,
    spin: f32,
    half: V,
    extent: V,
    mass: f32,
    /// Inverse inertia per unit of mass. The contact solver applies the mass ratio separately.
    shape_inertia_inv: f32,
    material: PhysicsMaterial,
    deformation: Deformation,
    pub flutter: f32,
    pub airflow: f32,
    fabric_normal: V,
    weight_step: f32,
    free_height: f32,
    load: f32,
    pressure: f32,
    sinking: f32,
    grounded: bool,
    at_ceiling: bool,
    // Zero inside the launcher. After clearing it, let the renderer ease
    // into contact alignment over the next few fixed physics steps.
    pet_clear_steps: u8,
    /// A slow face contact can settle the remaining out-of-plane tumble.
    pub resting_on_pet: bool,
    // Only older caps already inside this cap when it starts ejecting.
    launch_overlaps: u128,
    compression_axis: Option<(V, bool)>,
    born: Instant,
    life: Duration,
}

impl Body {
    /// Apply the word's launch vector relative to the configured speed.
    /// Only the second distinct impact starts the cap spinning.
    pub fn mark_spoken(&mut self, launch: V) {
        self.velocity = launch * self.velocity.x.hypot(self.velocity.y);
        let spread = 0.5 * self.spin.signum();
        self.spin = 0.;
        self.letter = Some(Letter {
            impacts: 0,
            separated: 255,
            spread,
            turning: 0.,
        });
    }

    pub fn age(&self, now: Instant) -> Duration {
        now.saturating_duration_since(self.born)
    }

    pub fn opacity(&self, now: Instant) -> f32 {
        self.life
            .saturating_sub(self.age(now))
            .as_secs_f32()
            .min(1.0)
    }

    /// Mass relative to a 108 × 108 cap of density 1.
    pub fn mass(&self) -> f32 {
        self.mass
    }

    /// Multipliers along the two axes of the current strain frame.
    pub fn deformation_scale(&self) -> V {
        self.deformation.scale()
    }

    /// Interpolate the two projected sizes on the same clock as the center.
    pub fn render_shape(&self, phase: f32) -> (V, V) {
        let scale = self.deformation_scale();
        if self.material.softness <= 0. || self.previous.is_none() || phase >= 1. {
            return (scale, self.extent);
        }
        let (old_scale, old_extent) = self.previous_shape;
        (
            old_scale + (scale - old_scale) * phase,
            old_extent + (self.extent - old_extent) * phase,
        )
    }

    fn projection(&self, axis: V) -> f32 {
        self.half.x * axis.dot(self.axes[0]).abs() + self.half.y * axis.dot(self.axes[1]).abs()
    }

    pub fn material_kind(&self) -> SpecialKind {
        self.material.kind
    }

    pub fn is_lace(&self) -> bool {
        self.material.kind == SpecialKind::Lace
    }

    pub fn extent(&self) -> V {
        self.extent
    }

    fn textile(&self) -> bool {
        matches!(self.material.kind, SpecialKind::Yarn | SpecialKind::Lace)
    }

    /// First strain axis in screen coordinates, shared with the 3D mesh.
    pub fn strain_axis(&self) -> V {
        if self.textile() {
            V::new(self.fabric_normal.y, -self.fabric_normal.x)
        } else {
            self.axes[0]
        }
    }

    // A rotating rectangle compressed along an arbitrary contact normal is
    // a parallelogram. Its two separating axes are perpendicular to its edges.
    fn face_normals(&self) -> [V; 2] {
        [V::new(self.axes[1].y, -self.axes[1].x), self.axes[0].perp()]
    }

    fn rotate(&mut self) {
        let (sin, cos) = self.angle.sin_cos();
        self.axes = [V::new(cos, sin), V::new(-sin, cos)];
        if self.textile() {
            self.free_height = self.width * sin.abs() + self.height * cos.abs();
            self.half = V::new(self.width, self.height) * 0.5;
            if self.deformation.compression != [0.; 2] {
                let normal = self.fabric_normal;
                let scale = self.deformation_scale();
                for (axis, half) in self
                    .axes
                    .iter_mut()
                    .zip([&mut self.half.x, &mut self.half.y])
                {
                    let edge = *axis * scale.x + normal * ((scale.y - scale.x) * axis.dot(normal));
                    let stretch = edge.dot(edge).sqrt();
                    *half *= stretch;
                    *axis = edge * stretch.recip();
                }
            }
        }
        self.extent = V::new(
            self.projection(V::new(1.0, 0.0)),
            self.projection(V::new(0.0, 1.0)),
        );
    }

    fn support(&self, direction: V) -> V {
        if self.textile() {
            // A fabric rim gives over a patch. Moving the whole impulse from
            // one corner to the other as the face levels creates a false hit.
            let depth =
                self.width.min(self.height) * (0.20 + 0.30 * self.deformation.compression[1]);
            let edge = |axis: V, half: f32| {
                let h = axis.dot(direction) * half;
                let t = (h.abs() / depth).min(1.);
                axis * (h.signum() * half * t * t * (3. - 2. * t))
            };
            let point = edge(self.axes[0], self.half.x) + edge(self.axes[1], self.half.y);
            return point + direction * (self.projection(direction) - point.dot(direction));
        }
        let side = |dot: f32| if dot.abs() < 0.05 { 0.0 } else { dot.signum() };
        self.axes[0] * (self.half.x * side(self.axes[0].dot(direction)))
            + self.axes[1] * (self.half.y * side(self.axes[1].dot(direction)))
    }

    fn velocity_at(&self, r: V) -> V {
        let mut v = self.velocity + r.perp() * self.spin;
        // Under a weight, the contact face sinks with the changing height.
        // Do not arrest the upper cap against a stationary plane in midair.
        if self.sinking > 0. && r.y * self.gravity < 0. {
            v.y += self.gravity.signum() * self.sinking;
        }
        v
    }

    fn apply_impulse(&mut self, r: V, velocity_delta: V) {
        self.velocity = self.velocity + velocity_delta;
        if !self
            .letter
            .as_ref()
            .is_some_and(|letter| letter.impacts < 2)
        {
            self.spin += r.cross(velocity_delta) * self.shape_inertia_inv;
        }
    }

    fn compress(&mut self, speed: f32, delta: f32, inward: V) {
        if self.material.softness <= 0. {
            return;
        }
        if self.textile() {
            // Keep the crease in one direction through a squeeze, including
            // when the cap continues to tumble or grazes a second object.
            // Rolling onto the same face keeps a load, but a cap arriving
            // from the opposite side must still produce a fresh impact.
            let creased = self.deformation.compression != [0.; 2] || self.deformation.moving();
            let rolling = creased
                && self.fabric_normal.dot(inward) > 0.9
                && self.deformation.since_hit < FABRIC_CONTACT_GRACE;
            if !rolling
                && (!creased
                    || (self.is_lace() && speed > 80. && self.deformation.compression[1] < 0.15))
            {
                self.fabric_normal = inward;
            }
            let dot = self.fabric_normal.dot(inward);
            let alignment = dot.abs();
            let weighted = self.pressure > 0.04 && speed < 260. && alignment > 0.9;
            if speed > 22. && !rolling && !weighted {
                if self.is_lace() {
                    self.deformation
                        .impact(delta * alignment, self.material, [0., 1.]);
                } else {
                    // A later side impact must not turn a retained dent upright.
                    let axes = [self.fabric_normal.cross(inward), dot];
                    self.deformation.impact(delta, self.material, axes);
                }
            }
            if dot > 0.9 {
                self.deformation.since_hit = 0.;
            }
            // Support and weight above the cap are sustained loads, never
            // fresh kicks. A single cap keeps a little loft under its own weight.
            if self.weight_step > 0. && speed < REST_ENTRY_SPEED {
                let weight = delta / self.weight_step;
                let force = weight * alignment * inward.y.abs();
                if inward.y * self.gravity > 0. {
                    // Integrate the weight above over several ticks. As the
                    // fabric settles a resting cap follows under gravity and
                    // can briefly leave the contact manifold between steps.
                    self.pressure =
                        (self.pressure + force * 0.33 * STEP.as_secs_f32() * 10.).min(1.25);
                } else {
                    let loft = if self.is_lace() { 0.14 } else { 0.055 };
                    self.load = self.load.max(loft * force.min(1.));
                }
            }
        } else if speed > 22. {
            let axes = self.axes.map(|axis| axis.dot(inward));
            self.deformation.impact(delta, self.material, axes);
        } else if self.material.kind == SpecialKind::Jelly
            && !self.deformation.moving()
            && self.surface_speed() < SLEEP_SPEED
        {
            // A cap can settle on the pet or on another cap with walls off.
            // Contact distinguishes real rest from the apex of a high bounce.
            self.deformation.rest();
        }
    }

    fn hit(&mut self, speed: f32, delta: f32, inward: V, rounded: bool, backed: bool) {
        // The support impulse opposing gravity is not a new impact and
        // must not stop a resting letter from noticing a later hit.
        if let Some(letter) = &mut self.letter
            && letter.impacts < 2
            && speed >= 24.
            && delta >= 4.
        {
            if letter.separated >= 3 {
                letter.impacts += 1;
                if letter.impacts == 1 {
                    let tangent = inward.perp();
                    self.velocity =
                        self.velocity + tangent * (letter.spread * speed.min(800.) * 0.21);
                } else {
                    self.spin = if letter.spread < 0. { -4.3 } else { 4.3 };
                }
            }
            letter.separated = 0;
        }
        if self.material.softness <= 0. {
            return;
        }
        // A slanted, backed wool cap also compresses as the contact patch
        // widens. The first corner's impulse alone undercounts that load.
        let squeeze = if self.material.kind == SpecialKind::Yarn && backed && speed > 80. {
            delta.max(speed * 0.75)
        } else {
            delta
        };
        self.compress(speed, squeeze, inward);
        // Free fabrics fold about their own centre. A flying key is not
        // a stationary surface that can pull another cap along with it.
        if speed > 80. && delta > 32. && (backed || !self.textile()) {
            self.compression_axis = Some((inward, rounded));
        }
    }

    fn advance_deformation(&mut self, dt: f32) {
        if self.material.softness <= 0. {
            return;
        }
        if !self.deformation.moving() && self.load == 0. && self.pressure == 0. {
            if self.material.kind == SpecialKind::Yarn {
                self.compression_axis = None;
            }
            return;
        }
        let contact = self
            .compression_axis
            .map(|(n, rounded)| (n, rounded, self.contact_radius(n, rounded)));
        let supported = self.textile() && self.load > 0.;
        if supported {
            self.spin *= 1. - 12. * dt;
        }
        let max_gain =
            if (supported || self.material.kind == SpecialKind::Yarn) && self.pressure > 0. {
                // Slow compression due to weight cannot outrun free fall.
                let fraction = if self.is_lace() { 0.8 } else { 0.55 };
                self.weight_step * fraction / self.free_height
            } else {
                f32::INFINITY
            };
        self.deformation.advance_loaded(
            dt,
            if supported {
                self.load.max(self.pressure)
            } else {
                0.
            },
            max_gain,
        );
        self.sinking = if supported && self.pressure > 0. {
            // A passing cap cannot transfer its high-speed fabric collapse
            // to a second body. A resting load can only accelerate by gravity.
            (self.deformation.speed[1] * self.free_height)
                .clamp(0., self.sinking + self.weight_step)
        } else {
            0.
        };
        self.load = 0.;
        self.pressure *= 1. - dt * 10.;
        if self.pressure < 0.0005 {
            self.pressure = 0.;
        }
        if self.material.kind != SpecialKind::Other {
            if !self.textile() {
                let scale = self.deformation_scale();
                self.half = V::new(self.width * scale.x, self.height * scale.y) * 0.5;
            }
            self.rotate();
            // Keep the struck face planted while the other side collapses.
            if let Some((inward, rounded, radius)) = contact {
                let shrink = radius - self.contact_radius(inward, rounded);
                if shrink > 0.001 {
                    let lift = if (rounded && !self.textile()) || self.deformation.rebounds > 1 {
                        0.
                    } else {
                        (self.velocity.dot(inward).max(0.) * dt).min(shrink)
                    };
                    self.position = self.position - inward * (shrink + lift);
                } else {
                    if supported && inward.y * self.gravity < 0. {
                        self.position = self.position - inward * shrink;
                    }
                    self.compression_axis = None;
                }
            }
        }
    }

    fn surface_speed(&self) -> f32 {
        self.velocity.x.abs()
            + self.velocity.y.abs()
            + self.spin.abs() * (self.half.x + self.half.y)
    }

    fn skirt_radius(&self) -> f32 {
        self.half.x.min(self.half.y) * 0.36
    }

    // The hard skirt has flat sides and rounded corners. Fabric folds over
    // a local patch, so keep its stretched centreline and directional radius.
    fn pet_core(&self) -> ([V; 2], V) {
        if self.textile() {
            let vertical = self.height > self.width;
            let axis = self.axes[usize::from(vertical)];
            let half = if vertical { self.half.y } else { self.half.x };
            let fraction = self.width.min(self.height) / self.width.max(self.height);
            return ([axis, axis.perp()], V::new(half * (1. - fraction), 0.));
        }
        let r = self.skirt_radius();
        (self.axes, self.half - V::new(r, r))
    }

    fn pet_radius(&self, normal: V) -> f32 {
        if !self.textile() {
            return self.skirt_radius();
        }
        let scale = self.deformation_scale();
        let n = self.fabric_normal;
        let stretch =
            ((scale.x * n.cross(normal)).powi(2) + (scale.y * n.dot(normal)).powi(2)).sqrt();
        0.5 * self.width.min(self.height) * stretch
    }

    fn contact_radius(&self, normal: V, rounded: bool) -> f32 {
        if !rounded {
            return self.projection(normal);
        }
        let radius = self.pet_radius(normal);
        if self.textile() {
            // Folding the far end of a space bar must not move its middle into the pet.
            return radius;
        }
        let ([x, y], core) = self.pet_core();
        radius + core.x * x.dot(normal).abs() + core.y * y.dot(normal).abs()
    }

    pub fn pet_contact(&self, parts: &[PetPart], position: V, margin: f32) -> Option<PetContact> {
        let ([x, y], core) = self.pet_core();
        let mut closest = None;
        let mut gap = margin;
        for part in parts {
            let d = position - part.center;
            let span = self.extent + part.half;
            if d.x.abs() >= span.x + margin || d.y.abs() >= span.y + margin {
                continue;
            }
            let other_radius = part.half.x.min(part.half.y);
            let spine = part.half - V::new(other_radius, other_radius);
            // Separate the oriented inner rectangle from the pet's centre
            // segment. The closest pair is on a face, or a tip and a corner.
            let mut normal = V::default();
            let mut distance = f32::NEG_INFINITY;
            let project = |axis: V| core.x * x.dot(axis).abs() + core.y * y.dot(axis).abs();
            let mut test_axis = |axis: V| {
                let side = d.dot(axis);
                let separation = side.abs() - spine.dot(axis).abs() - project(axis);
                if separation > distance {
                    distance = separation;
                    normal = if side < 0. { axis * -1. } else { axis };
                }
            };
            test_axis(x);
            test_axis(y);
            test_axis(if spine.y > 0. {
                V::new(1., 0.)
            } else {
                V::new(0., 1.)
            });
            for delta in [d - spine, d + spine] {
                let u = delta.dot(x);
                let v = delta.dot(y);
                if u.abs() > core.x && v.abs() > core.y {
                    let corner = x * (u - u.signum() * core.x) + y * (v - v.signum() * core.y);
                    test_axis(corner * corner.dot(corner).sqrt().recip());
                }
            }
            // A slight tilt over a broad, level patch can load both ends in
            // one tick. Use the shared plane instead of kicking off one end.
            let flat = !self.textile()
                && d.x.abs() < spine.x
                && normal.x.abs() < 0.08
                && x.y.abs().min(y.y.abs()) < 0.08;
            if flat {
                normal = V::new(0., normal.y.signum());
            }
            let radius = self.pet_radius(normal);
            // Once the centrelines cross, depth is capped by the two radii.
            // A new mounted space bar must not count its span as penetration.
            let separation = distance.max(-core.x.min(core.y)) - radius - other_radius;
            if separation >= gap {
                continue;
            }
            gap = separation;
            let reach = radius + project(normal);
            // On parallel faces use the point in the shared span nearest
            // the centre of mass. A protruding end pivots on the pet's rim.
            let tangent = normal.perp();
            let edge = |axis: V, half: f32| {
                let dot = axis.dot(normal);
                if dot.abs() * half < 0.25 {
                    0.
                } else {
                    -dot.signum() * half * axis.dot(tangent)
                }
            };
            let along = spine.dot(normal);
            let mut arm = if flat {
                0.
            } else if along.abs() < 0.25 {
                let span = spine.dot(tangent).abs();
                let center = -d.dot(tangent);
                (edge(x, core.x) + edge(y, core.y)).clamp(center - span, center + span)
            } else {
                (spine * along.signum() - d).dot(tangent)
            };
            // At the exact tip of a diagonal the support is unstable. Resolve
            // a subpixel tie towards the nearer face, never on a flat patch.
            let corner = (x.dot(normal) * core.x)
                .abs()
                .min((y.dot(normal) * core.y).abs())
                > 0.5;
            if !flat && corner && arm.abs() < 0.5 {
                let side = if arm == 0. {
                    x.dot(normal) * y.dot(normal)
                } else {
                    arm
                };
                arm = 0.5_f32.copysign(side);
            }
            closest = Some(PetContact {
                normal,
                gap,
                reach,
                arm,
                flat,
            });
        }
        closest
    }

    fn touch_pet(&mut self, parts: &[PetPart; 2], mut params: PhysicsParams) {
        // Test the rounded crown and housing as one silhouette. Shared seams must not
        // generate a second impact, especially for front-facing letters.
        let contact = self.pet_contact(parts, self.position, 0.);
        if self.pet_clear_steps == 0 && contact.is_some() {
            return;
        }
        self.pet_clear_steps = self.pet_clear_steps.saturating_add(1);
        let Some(PetContact {
            normal,
            gap,
            reach,
            arm,
            flat,
        }) = contact
        else {
            return;
        };
        // Keep the grazing component of the motion. Instant changes to the
        // mounted cap must not eject departing bodies or push them sideways.
        let r = normal * -reach + normal.perp() * arm;
        let closing = -self.velocity_at(r).dot(normal);
        if closing <= 0. {
            return;
        }
        let penetration =
            (-gap).min(closing * STEP.as_secs_f32() + 0.03 * self.width.min(self.height));
        params.wall_restitution = 0.60;
        params.wall_friction *= 0.28;
        self.surface(normal, penetration, r, params, true);
        if flat && self.surface_speed() < REST_ENTRY_SPEED && normal.y * self.gravity < 0. {
            let [x, y] = self.axes;
            let level = if x.y.abs() < y.y.abs() { x } else { y };
            self.spin = -level.y * level.x * 12.;
            self.resting_on_pet = self.surface_speed() < SLEEP_SPEED;
        }
    }

    fn wall(&mut self, inward: V, distance: f32, params: PhysicsParams) {
        let penetration = self.projection(inward) - distance;
        if penetration <= 0.0 {
            // A corner can lift by a pixel as the rest of a soft face lands.
            // Re-arm only when the cap has actually cleared that surface.
            if self.textile()
                && -penetration < self.width.min(self.height) * 0.025
                && self.deformation.since_hit < FABRIC_CONTACT_GRACE
                && self.fabric_normal.dot(inward) > 0.9
            {
                self.deformation.since_hit = 0.;
            }
            return;
        }
        let r = self.support(inward * -1.0);
        self.surface(inward, penetration, r, params, false);
    }

    fn surface(&mut self, inward: V, penetration: f32, r: V, params: PhysicsParams, rounded: bool) {
        self.position = self.position + inward * penetration;
        if self.textile() && self.fabric_normal.dot(inward).abs() > 0.85 {
            self.compression_axis = Some((inward, rounded));
        }
        // A broad wool contact absorbs spin instead of levering a corner
        // back up. Side walls still allow motion along the wall under gravity.
        let yarn = self.material.kind == SpecialKind::Yarn;
        let r = if yarn && !rounded { V::default() } else { r };
        let speed = self.velocity_at(r).dot(inward);
        if speed >= 0.0 {
            return;
        }
        let normal_arm = r.cross(inward);
        let rebound = if speed < -params.wall_bounce_speed {
            if self.material.kind == SpecialKind::Other {
                (params.wall_restitution * (self.material.restitution / DEFAULT_RESTITUTION))
                    .min(1.0)
            } else {
                self.deformation.response(self.material).restitution
            }
        } else {
            0.0
        };
        let impulse =
            -(1.0 + rebound) * speed / (1.0 + normal_arm.powi(2) * self.shape_inertia_inv);
        self.apply_impulse(r, inward * impulse);

        let tangent = inward.perp();
        let tangent_arm = r.cross(tangent);
        let friction = -self.velocity_at(r).dot(tangent)
            / (1.0 + tangent_arm.powi(2) * self.shape_inertia_inv);
        let limit = params.wall_friction * (self.material.friction / DEFAULT_FRICTION) * impulse;
        self.apply_impulse(r, tangent * friction.clamp(-limit, limit));
        if yarn {
            self.spin = 0.;
            if !rounded && inward.y * self.gravity < 0. {
                self.velocity = V::default();
            } else {
                self.velocity = self.velocity - inward * self.velocity.dot(inward).max(0.);
            }
        }
        self.hit(-speed, impulse, inward, rounded, true);
    }
}

#[derive(Clone, Copy, PartialEq)]
pub struct Ground {
    pub left: f32,
    pub right: f32,
    pub top: f32,
    pub floor: f32,
}

/// One projected part of the desktop pet, in the same coordinates as the caps.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct PetPart {
    pub center: V,
    pub half: V,
}

/// Outward normal and signed distance to the nearer rounded support.
/// Reach is the cap's physical radius along that normal.
#[derive(Clone, Copy)]
pub struct PetContact {
    pub normal: V,
    pub gap: f32,
    pub reach: f32,
    arm: f32,
    flat: bool,
}

pub struct World {
    pub bodies: VecDeque<Body>,
    pub spawned: u64,
    pub hud_center: V,
    extent: V,
    pub walls: bool,
    floors: Vec<Ground>,
    // Physical screens paired with work areas only for taskbar-only contact.
    open_screens: Vec<Ground>,
    local_ground: Option<Ground>,
    pet: Option<[PetPart; 2]>,
    random: u32,
    params: PhysicsParams,
    previous_walls: bool,
    slow_steps: u16,
    quiet_steps: u16,
}

impl World {
    pub fn new(width: i32, height: i32, hud_center: V, floors: Vec<Ground>) -> Self {
        Self::with_params(width, height, hud_center, floors, PhysicsParams::default())
    }

    pub fn with_params(
        width: i32,
        height: i32,
        hud_center: V,
        floors: Vec<Ground>,
        params: PhysicsParams,
    ) -> Self {
        Self {
            bodies: VecDeque::with_capacity(MAX_CAPS),
            spawned: 0,
            hud_center,
            extent: V::new(width as f32, height as f32),
            floors,
            open_screens: Vec::new(),
            local_ground: None,
            pet: None,
            walls: true,
            random: 0x98af01c3,
            params,
            previous_walls: true,
            slow_steps: 0,
            quiet_steps: 0,
        }
    }

    /// The renderer uses the same monitor and taskbar limits as the contact solver.
    pub fn bounds_for(&self, body: &Body) -> Option<Ground> {
        contact_bounds(
            body,
            self.walls,
            self.local_ground,
            &self.floors,
            &self.open_screens,
            self.extent,
        )
    }

    pub fn pet_for(&self, body: &Body) -> Option<(&[PetPart; 2], f32)> {
        let parts = self.pet.as_ref().filter(|_| body.pet_clear_steps > 0)?;
        // A newly cleared stem can still be inside the alignment band.
        // Applying the full silhouette correction here would teleport the cap.
        let t = ((body.pet_clear_steps - 1) as f32 * STEP.as_secs_f32() / 0.18).min(1.);
        Some((parts, t * t * (3. - 2. * t)))
    }

    pub fn set_pet(&mut self, parts: Option<[PetPart; 2]>) {
        if self.pet != parts {
            self.pet = parts;
            self.wake();
        }
    }

    pub fn set_boundaries(&mut self, floors: Vec<Ground>, walls: bool, open_screens: Vec<Ground>) {
        self.walls = walls;
        if self.floors != floors || self.open_screens != open_screens {
            self.floors = floors;
            self.open_screens = open_screens;
            self.wake();
        }
    }

    pub fn set_local_ground(&mut self, next: Option<Ground>) {
        if self.local_ground == next {
            return;
        }
        self.wake();
        if let Some(target) = next {
            let source = self.local_ground.unwrap_or(Ground {
                left: 0.0,
                right: self.extent.x,
                top: 8.0,
                floor: self.extent.y,
            });
            // Keep live bodies when entering local mode or moving it to another monitor.
            // The same solver continues with the new screen's physical boundaries.
            let rebase = |value: f32, from: (f32, f32), to: (f32, f32), half: f32| {
                let t = ((value - from.0) / (from.1 - from.0).max(1.0)).clamp(0.0, 1.0);
                let center = (to.0 + to.1) * 0.5;
                let lo = (to.0 + half).min(center);
                let hi = (to.1 - half).max(center);
                (to.0 + t * (to.1 - to.0)).clamp(lo, hi)
            };
            for body in &mut self.bodies {
                let extent = body.extent();
                body.previous = None;
                body.position.x = rebase(
                    body.position.x,
                    (source.left, source.right),
                    (target.left, target.right),
                    extent.x,
                );
                body.position.y = rebase(
                    body.position.y,
                    (source.top, source.floor),
                    (target.top, target.floor),
                    extent.y,
                );
            }
        }
        self.local_ground = next;
    }

    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        self.random ^= self.random << 13;
        self.random ^= self.random >> 17;
        self.random ^= self.random << 5;
        lo + (hi - lo) * (self.random as f32 / u32::MAX as f32)
    }

    pub fn spawn(
        &mut self,
        sprite: u64,
        size: (u32, u32),
        direction: Direction,
        force: f32,
        gravity: f32,
        material: PhysicsMaterial,
        now: Instant,
    ) {
        self.wake();
        let (width, height) = (size.0 as f32, size.1 as f32);
        let half = V::new(width * 0.5, height * 0.5);
        let shape_inertia_inv = 3.0 / (half.x.powi(2) + half.y.powi(2));
        let mass = width * height * material.density / REFERENCE_AREA;
        let position = self.hud_center + V::new(self.range(-15.0, 15.0), -10.0);
        let scatter = self.range(-180.0, 180.0);
        let launch_speed = self.params.launch_speed;
        let velocity = match direction {
            Direction::Down => V::new(scatter, launch_speed),
            Direction::Left => V::new(-launch_speed, scatter),
            Direction::Right => V::new(launch_speed, scatter),
            Direction::Up => V::new(scatter * 0.85 - 117.0, -launch_speed),
        } * force;
        let launch_spin = self.params.launch_spin;
        let spin = self.range(-launch_spin, launch_spin) * shape_inertia_inv;
        if self.bodies.len() == MAX_CAPS {
            self.bodies.pop_front();
        }
        self.bodies.push_back(Body {
            id: self.spawned + 1,
            sprite,
            width,
            height,
            gravity,
            position,
            velocity,
            angle: 0.0,
            previous: None,
            previous_shape: (V::new(1., 1.), half),
            letter: None,
            axes: [V::new(1.0, 0.0), V::new(0.0, 1.0)],
            spin,
            half,
            extent: half,
            mass,
            shape_inertia_inv,
            material,
            deformation: Deformation {
                kind: material.kind,
                ..Default::default()
            },
            flutter: 0.,
            airflow: 0.,
            fabric_normal: V::new(0., 1.),
            free_height: height,
            weight_step: gravity.abs() * self.params.gravity_acceleration * STEP.as_secs_f32(),
            load: 0.,
            pressure: 0.,
            sinking: 0.,
            grounded: false,
            at_ceiling: false,
            pet_clear_steps: if self.pet.is_none() { u8::MAX } else { 0 },
            resting_on_pet: false,
            launch_overlaps: 0,
            compression_axis: None,
            born: now,
            life: self.params.life,
        });
        self.spawned += 1;
    }

    /// Call once after positioning the new cap on the actual switch.
    /// Only pairs touching at birth need gradual separation. They still
    /// exchange momentum on contact, including an old cap resting above us.
    pub fn start_ejection(&mut self) {
        // FIFO lifetimes leave at most MAX_CAPS consecutive ids alive.
        const {
            assert!(MAX_CAPS <= u128::BITS as usize);
        }
        let mut bodies = self.bodies.iter_mut().rev();
        let Some(new) = bodies.next() else {
            return;
        };
        for older in bodies {
            if separating_axis(older, new, 0.).is_some() {
                new.launch_overlaps |= 1u128 << (older.id % 128);
            }
        }
    }

    pub fn expire(&mut self, now: Instant) {
        while self
            .bodies
            .front()
            .is_some_and(|body| body.opacity(now) == 0.0)
        {
            self.bodies.pop_front();
            self.wake();
        }
    }

    const QUIET_STEPS: u16 = 30;

    fn wake(&mut self) {
        self.slow_steps = 0;
        self.quiet_steps = 0;
    }

    pub fn step(&mut self) {
        for body in &mut self.bodies {
            body.previous = Some((body.position, body.angle));
            if body.material.softness > 0. {
                body.previous_shape = (body.deformation_scale(), body.extent);
            }
            if let Some(letter) = &mut body.letter {
                letter.separated = letter.separated.saturating_add(1);
                if letter.impacts >= 2 {
                    letter.turning = (letter.turning + STEP.as_secs_f32() / 0.14).min(1.);
                }
            }
        }
        if self.walls != self.previous_walls {
            self.wake();
            self.previous_walls = self.walls;
        }
        let dt = STEP.as_secs_f32();
        if self.quiet_steps >= Self::QUIET_STEPS {
            for body in &mut self.bodies {
                if !body.textile() {
                    body.advance_deformation(dt);
                    body.deformation.rest();
                }
            }
            return;
        }
        if self.params.resting_iterations != 0
            && self.walls
            && self.bodies.len() > 1
            && self
                .bodies
                .iter()
                .all(|body| body.surface_speed() < REST_ENTRY_SPEED)
        {
            self.slow_steps = self.slow_steps.saturating_add(1);
        } else {
            self.wake();
        }
        let resting = self.slow_steps >= REST_ENTRY_STEPS;
        let params = self.params;
        let mut previous = [V::default(); MAX_CAPS];
        let mut previous_angles = [0.0; MAX_CAPS];
        for (i, body) in self.bodies.iter_mut().enumerate() {
            if resting {
                previous[i] = body.position;
                previous_angles[i] = body.angle;
            }
            if body.material.kind == SpecialKind::Yarn {
                let speed = body.velocity.dot(body.velocity).sqrt();
                body.airflow += ((speed / 350.).min(1.) - body.airflow) * (dt * 14.);
                body.flutter += dt * (10. + speed * 0.012) * body.airflow;
            }
            if body.material.kind == SpecialKind::Lace {
                // Flutter is a function of relative air speed, and stops at rest.
                let speed = body.velocity.dot(body.velocity).sqrt();
                body.airflow += ((speed / 225.).min(1.) - body.airflow) * (dt * 9.);
                body.flutter += dt * (5.2 + 0.008 * speed) * body.airflow;
                let gust = (body.flutter + (body.id % 41) as f32).sin() * body.airflow;
                body.velocity.x += gust * 185. * dt;
                body.velocity = body.velocity * (1. / (1. + dt * (0.46 + 0.0034 * speed)));
                body.spin = (body.spin + gust * 1.35 * dt) * (1. - dt * 1.9);
            }
            body.velocity.y += body.gravity * params.gravity_acceleration * dt;
            body.velocity = body.velocity * (1.0 - params.linear_drag * dt);
            body.spin *= 1.0 - params.angular_drag * dt;
            body.position = body.position + body.velocity * dt;
            body.angle += body.spin * dt;
            body.rotate();
            body.resting_on_pet = false;
            if let Some(parts) = &self.pet {
                body.touch_pet(parts, params);
            }
        }

        let supported = if resting {
            self.solve_resting()
        } else {
            self.solve_moving();
            false
        };
        for body in &mut self.bodies {
            body.advance_deformation(dt);
        }
        if supported
            && self.bodies.iter().enumerate().all(|(i, body)| {
                let delta = body.position - previous[i];
                let rotation =
                    (body.angle - previous_angles[i]).abs() * (body.half.x + body.half.y);
                body.surface_speed() < SLEEP_SPEED
                    && (!body.textile() || body.deformation.speed[1].abs() < 0.04)
                    && delta.x.abs() + delta.y.abs() + rotation < SLEEP_TRAVEL
            })
        {
            self.quiet_steps += 1;
            if self.quiet_steps == Self::QUIET_STEPS {
                for body in &mut self.bodies {
                    body.velocity = V::default();
                    body.spin = 0.0;
                }
            }
        } else {
            self.quiet_steps = 0;
        }
    }

    fn solve_moving(&mut self) {
        let bodies = self.bodies.make_contiguous();
        let limits = |body: &Body| {
            contact_bounds(
                body,
                self.walls,
                self.local_ground,
                &self.floors,
                &self.open_screens,
                self.extent,
            )
        };
        // Only soft caps need a backed-contact check.
        if bodies.iter().any(|b| b.material.softness > 0.) {
            for body in bodies.iter_mut() {
                let bounds = limits(body);
                body.grounded = body.velocity.y >= -20.
                    && bounds.is_some_and(|g| body.position.y + body.extent.y >= g.floor - 0.5);
                body.at_ceiling = body.velocity.y <= 20.
                    && bounds.is_some_and(|g| body.position.y - body.extent.y <= g.top + 0.5);
            }
        }
        let params = self.params;
        for _ in 0..params.iterations {
            for i in 0..bodies.len() {
                let (checked, remaining) = bodies.split_at_mut(i + 1);
                let a = &mut checked[i];
                for b in remaining {
                    collide(a, b);
                }
                let Some(Ground {
                    left,
                    right,
                    top,
                    floor,
                }) = limits(a)
                else {
                    continue;
                };
                a.wall(V::new(0.0, 1.0), a.position.y - top, params);
                a.wall(V::new(0.0, -1.0), floor - a.position.y, params);
                a.wall(V::new(1.0, 0.0), a.position.x - left, params);
                a.wall(V::new(-1.0, 0.0), right - a.position.x, params);
            }
        }
    }
}

fn contact_bounds(
    body: &Body,
    walls: bool,
    local: Option<Ground>,
    floors: &[Ground],
    screens: &[Ground],
    extent: V,
) -> Option<Ground> {
    let p = body.position;
    if walls {
        return Some(bounds_at(p, local, floors, extent));
    }
    // A taskbar only covers its own monitor. Unreserved edges must not stop
    // a cap or produce a shadow once it flies past the screen.
    let (r, w) = screens
        .iter()
        .zip(floors)
        .find(|(r, _)| p.x >= r.left && p.x < r.right && p.y >= r.top && p.y < r.floor)?;
    (r != w).then(|| Ground {
        left: if w.left > r.left {
            w.left
        } else {
            f32::NEG_INFINITY
        },
        right: if w.right < r.right {
            w.right
        } else {
            f32::INFINITY
        },
        top: if w.top > r.top {
            w.top
        } else {
            f32::NEG_INFINITY
        },
        floor: if w.floor < r.floor {
            w.floor
        } else {
            f32::INFINITY
        },
    })
}

fn bounds_at(position: V, local: Option<Ground>, floors: &[Ground], extent: V) -> Ground {
    if let Some(local) = local {
        return local;
    }
    if floors.is_empty() {
        return Ground {
            left: 0.0,
            right: extent.x,
            top: 8.0,
            floor: extent.y,
        };
    }
    if floors.len() == 1 {
        return floors[0];
    }
    // Use the nearest rectangle, not simply the screen sharing the same X.
    // On offset monitors crossing a missing corner must hit the side wall,
    // never translate a flying cap vertically into another monitor.
    let distance = |g: &Ground| {
        let dx = (g.left - position.x).max(position.x - g.right).max(0.);
        let dy = (g.top - position.y).max(position.y - g.floor).max(0.);
        dx * dx + dy * dy
    };
    let mut span = *floors
        .iter()
        .min_by(|a, b| distance(a).total_cmp(&distance(b)))
        .unwrap();
    loop {
        let before = span;
        for g in floors {
            if g.left <= span.right
                && g.right >= span.left
                && position.y >= g.top
                && position.y <= g.floor
            {
                span.left = span.left.min(g.left);
                span.right = span.right.max(g.right);
            }
        }
        if span == before {
            return span;
        }
    }
}

fn separating_axis(a: &Body, b: &Body, margin: f32) -> Option<(V, f32, usize)> {
    let delta = b.position - a.position;
    let bounds = a.extent() + b.extent();
    if delta.x.abs() >= bounds.x + margin || delta.y.abs() >= bounds.y + margin {
        return None;
    }
    let mut penetration = f32::INFINITY;
    let mut normal = V::default();
    let mut index = 0;
    for (i, axis) in a
        .face_normals()
        .into_iter()
        .chain(b.face_normals())
        .enumerate()
    {
        let distance = axis.dot(delta);
        let overlap = a.projection(axis) + b.projection(axis) - distance.abs();
        if overlap <= -margin {
            return None;
        }
        if overlap < penetration {
            penetration = overlap;
            normal = if distance < 0.0 { axis * -1.0 } else { axis };
            index = i;
        }
    }
    Some((normal, penetration, index))
}

fn collide(a: &mut Body, b: &mut Body) {
    let bit = 1u128 << (a.id % 128);
    let at_stem = b.launch_overlaps != 0 && b.launch_overlaps & bit != 0;
    let Some((normal, penetration, _)) = separating_axis(a, b, 0.0) else {
        if at_stem {
            b.launch_overlaps &= !bit;
        }
        return;
    };
    // Let two successive presses finish leaving the same switch together.
    // An incoming or settled body is never covered by this exception.
    if at_stem
        && a.pet_clear_steps == 0
        && a.velocity.dot(b.velocity) > 0.
        && a.velocity.dot(a.velocity) > REST_ENTRY_SPEED.powi(2)
    {
        return;
    }
    let light_mass = a.mass.min(b.mass);
    let mut a_weight = light_mass / a.mass;
    let mut b_weight = light_mass / b.mass;
    // A cap backed by a floor transfers the jelly impact into the floor,
    // instead of absorbing most of the bounce as impossible downward travel.
    if a.grounded && b.material.kind == SpecialKind::Jelly && normal.y < -0.7 {
        a_weight *= 0.09;
    } else if b.grounded && a.material.kind == SpecialKind::Jelly && normal.y > 0.7 {
        b_weight *= 0.09;
    }
    let weight = a_weight + b_weight;
    let mut correction = (penetration - 0.3).max(0.0);
    if at_stem {
        // Transfer the full impulse immediately, but pay off an initial
        // overlap in small steps. Never teleport either body out of the stem.
        let speed = (b.velocity - a.velocity).dot(normal).abs();
        correction = correction.min(speed * STEP.as_secs_f32() * 0.42).min(2.0);
    }
    if a.textile() || b.textile() {
        // An unfolding textile can be pushed by many neighbours at once.
        // Remove their closing movement, but share the extra separation
        // across the whole tick, including all the solver's iterations.
        let room = |body: &Body, axis: V| {
            let travel = body.position - body.previous.map_or(body.position, |p| p.0);
            (body.width.min(body.height) * 0.06 - travel.dot(axis)).max(0.)
        };
        correction = correction
            .min(room(a, normal * -1.) * weight / (0.8 * a_weight))
            .min(room(b, normal) * weight / (0.8 * b_weight));
    }
    a.position = a.position - normal * ((0.8 * a_weight / weight) * correction);
    b.position = b.position + normal * ((0.8 * b_weight / weight) * correction);

    // While a cap lifts off it sits flush on a broad face. Using a single
    // spinning corner here can kick it back into the bare switch.
    let yarn_a = a.material.kind == SpecialKind::Yarn;
    let yarn_b = b.material.kind == SpecialKind::Yarn;
    let (ra, rb) = if yarn_a || yarn_b {
        // Spread the impulse through the knit. Conserve linear momentum
        // without converting an off-centre impact into a second kick.
        (
            normal * a.projection(normal),
            normal * -b.projection(normal),
        )
    } else {
        let point = if at_stem {
            (a.position + b.position) * 0.5
        } else {
            (a.position + a.support(normal) + b.position + b.support(normal * -1.0)) * 0.5
        };
        (point - a.position, point - b.position)
    };
    let approach = (b.velocity_at(rb) - a.velocity_at(ra)).dot(normal);
    if approach >= 0.0 {
        return;
    }
    let restitution = a
        .deformation
        .response(a.material)
        .pair_restitution(b.deformation.response(b.material));
    let impulse = -(1.0 + restitution) * approach
        / (weight
            + ra.cross(normal).powi(2) * a.shape_inertia_inv * a_weight
            + rb.cross(normal).powi(2) * b.shape_inertia_inv * b_weight);
    a.apply_impulse(ra, normal * (-impulse * a_weight));
    b.apply_impulse(rb, normal * (impulse * b_weight));

    let tangent = normal.perp();
    let slip = (b.velocity_at(rb) - a.velocity_at(ra)).dot(tangent);
    let friction = -slip
        / (weight
            + ra.cross(tangent).powi(2) * a.shape_inertia_inv * a_weight
            + rb.cross(tangent).powi(2) * b.shape_inertia_inv * b_weight);
    let limit = (a.material.friction + b.material.friction) * 0.5 * impulse;
    let friction = tangent * friction.clamp(-limit, limit);
    a.apply_impulse(ra, friction * -a_weight);
    b.apply_impulse(rb, friction * b_weight);
    if yarn_a {
        a.spin = 0.;
    }
    if yarn_b {
        b.spin = 0.;
    }
    a.hit(
        -approach,
        impulse * a_weight,
        normal * -1.,
        false,
        (b.grounded && normal.y > 0.7) || (yarn_a && b.at_ceiling && normal.y < -0.7),
    );
    b.hit(
        -approach,
        impulse * b_weight,
        normal,
        false,
        (a.grounded && normal.y < -0.7) || (yarn_b && a.at_ceiling && normal.y > 0.7),
    );
}

#[cfg(test)]
#[path = "../tests/support/stack.rs"]
mod stack;

#[cfg(test)]
mod tests {
    use super::*;

    const DEFAULT: PhysicsMaterial = PhysicsMaterial {
        density: 1.0,
        restitution: DEFAULT_RESTITUTION,
        friction: DEFAULT_FRICTION,
        softness: 0.0,
        kind: SpecialKind::Other,
    };

    #[test]
    fn taskbar_and_outer_edges_stop_flying_caps_independently() {
        let screen = Ground {
            left: 0.,
            right: 800.,
            top: 0.,
            floor: 600.,
        };
        let work = Ground {
            floor: 550.,
            ..screen
        };
        for taskbar in [false, true] {
            for fall_off in [false, true] {
                let mut world = World::new(800, 600, V::default(), vec![]);
                world.set_boundaries(
                    vec![if taskbar { work } else { screen }],
                    !fall_off,
                    if taskbar && fall_off {
                        vec![screen]
                    } else {
                        vec![]
                    },
                );
                for (position, velocity) in [
                    (V::new(400., 460.), V::new(0., 800.)),
                    (V::new(680., 220.), V::new(800., 0.)),
                ] {
                    world.spawn(
                        1,
                        (60, 60),
                        Direction::Down,
                        1.,
                        0.,
                        DEFAULT,
                        Instant::now(),
                    );
                    let cap = world.bodies.back_mut().unwrap();
                    cap.position = position;
                    cap.velocity = velocity;
                    cap.spin = 0.;
                }
                let (mut bottom, mut right) = (0_f32, 0_f32);
                for _ in 0..60 {
                    world.step();
                    let a = &world.bodies[0];
                    let b = &world.bodies[1];
                    bottom = bottom.max(a.position.y + a.extent.y);
                    right = right.max(b.position.x + b.extent.x);
                }
                if taskbar || !fall_off {
                    let floor = if taskbar { work.floor } else { screen.floor };
                    assert!((bottom - floor).abs() < 1., "{bottom} vs {floor}");
                } else {
                    assert!(bottom > 660.);
                }
                if fall_off {
                    assert!(right > 860.);
                } else {
                    assert!((right - screen.right).abs() < 1., "{right}");
                }
            }
        }
    }

    #[test]
    fn taskbar_only_ignores_other_monitors_and_unreserved_edges() {
        let a = Ground {
            left: 0.,
            right: 800.,
            top: 0.,
            floor: 600.,
        };
        let b = Ground {
            left: 800.,
            right: 1600.,
            ..a
        };
        let mut world = World::new(1600, 600, V::default(), vec![]);
        world.set_boundaries(vec![Ground { left: 48., ..a }, b], false, vec![a, b]);
        world.spawn(
            1,
            (60, 60),
            Direction::Left,
            1.,
            0.,
            DEFAULT,
            Instant::now(),
        );
        world.bodies[0].position = V::new(60., 300.);
        let limits = world.bounds_for(&world.bodies[0]).unwrap();
        assert_eq!(limits.left, 48.);
        assert!(
            limits.floor.is_infinite() && limits.right.is_infinite() && limits.top.is_infinite()
        );
        for p in [V::new(850., 300.), V::new(500., 610.)] {
            world.bodies[0].position = p;
            assert!(world.bounds_for(&world.bodies[0]).is_none());
        }
    }

    #[test]
    fn speech_has_two_impacts_even_with_many_solver_iterations() {
        let now = Instant::now();
        let mut world = World::new(1200, 900, V::default(), vec![]);
        world.params.iterations = 6;
        world.walls = true;
        world.spawn(1, (96, 96), Direction::Up, 1., 1., DEFAULT, now);
        world.bodies[0].position = V::new(450., 600.);
        world.bodies[0].velocity = V::new(0., 650.);
        world.bodies[0].mark_spoken(V::new(0., 1.));
        let mut impacts = Vec::new();
        for tick in 0..240 {
            world.step();
            let b = &world.bodies[0];
            let count = b.letter.as_ref().unwrap().impacts();
            if count < 2 {
                assert_eq!(b.angle, 0.);
                assert_eq!(b.spin, 0.);
            }
            if impacts.len() < count as usize {
                impacts.push(tick);
            }
            if count == 2 && b.angle.abs() > 0.08 {
                break;
            }
        }
        assert_eq!(impacts.len(), 2, "{impacts:?}");
        assert!(impacts[1] > impacts[0] + 3);
        assert!(world.bodies[0].angle.abs() > 0.08);
    }

    #[test]
    fn speaking_on_the_floor_waits_for_a_new_impact() {
        let now = Instant::now();
        let mut world = World::new(1200, 900, V::default(), vec![]);
        world.walls = true;
        world.spawn(1, (96, 96), Direction::Up, 1., 1., DEFAULT, now);
        world.bodies[0].position = V::new(530., 851.);
        world.bodies[0].velocity = V::new(0., 58.);
        world.bodies[0].mark_spoken(V::new(0., 1.));
        for _ in 0..80 {
            world.step();
        }
        assert_eq!(world.bodies[0].letter.as_ref().unwrap().impacts(), 1);
        // A cap striking it sideways while the first one is still on the
        // floor is a second impact even if the ground solver ran this step.
        world.spawn(2, (96, 96), Direction::Up, 1., 1., DEFAULT, now);
        world.bodies[1].position = V::new(430., 851.);
        world.bodies[1].velocity = V::new(480., 0.);
        world.bodies[1].mark_spoken(V::new(1., 0.));
        for _ in 0..6 {
            world.step();
        }
        assert_eq!(world.bodies[0].letter.as_ref().unwrap().impacts(), 2);
        assert_eq!(world.bodies[1].letter.as_ref().unwrap().impacts(), 1);
    }

    #[test]
    fn cap_limit_lifetime_and_fade() {
        let mut world = World::new(1920, 1080, V::new(960.0, 64.0), vec![]);
        let start = Instant::now();
        for i in 0..90 {
            world.spawn(
                0,
                (108, 108),
                Direction::Up,
                1.0,
                1.0,
                DEFAULT,
                start + Duration::from_millis(i),
            );
        }
        assert_eq!(world.spawned, 90);
        assert_eq!(world.bodies.len(), 80);
        assert_eq!(world.bodies[0].born, start + Duration::from_millis(10));
        let fading = world.bodies[0].opacity(start + Duration::from_millis(7510));
        assert!((fading - 0.5).abs() < 0.001);
        world.expire(start + Duration::from_secs(9));
        assert!(world.bodies.is_empty());
    }

    #[test]
    fn rotation_and_floor_contact() {
        let mut world = World::new(1920, 1080, V::new(960.0, 64.0), vec![]);
        world.spawn(
            0,
            (108, 108),
            Direction::Up,
            1.0,
            1.0,
            DEFAULT,
            Instant::now(),
        );
        let mut reached_floor = false;
        let mut rotated = false;
        for _ in 0..840 {
            world.step();
            let body = &world.bodies[0];
            let bottom = body.position.y + body.extent().y;
            assert!(bottom <= 1080.1);
            reached_floor |= bottom > 1079.0;
            rotated |= body.angle.abs() > 0.05;
        }
        assert!(reached_floor && rotated);
    }

    #[test]
    fn cap_crosses_monitor_seam_and_hits_destination_floor() {
        let mut world = World::new(
            1800,
            1100,
            V::new(825.0, 400.0),
            vec![
                Ground {
                    left: 0.0,
                    right: 900.0,
                    top: 8.0,
                    floor: 820.0,
                },
                Ground {
                    left: 900.0,
                    right: 1800.0,
                    top: 210.0,
                    floor: 1032.0,
                },
            ],
        );
        world.spawn(
            0,
            (108, 108),
            Direction::Right,
            0.7,
            1.0,
            DEFAULT,
            Instant::now(),
        );
        let mut reached_floor = false;
        for _ in 0..360 {
            world.step();
            let cap = &world.bodies[0];
            if cap.position.x >= 900.0 {
                let bottom = cap.position.y + cap.extent().y;
                assert!(bottom <= 1032.1);
                reached_floor |= bottom > 1031.0;
            }
        }
        assert!(reached_floor);
    }

    #[test]
    fn no_vertical_teleport_into_the_missing_corner_of_a_lower_monitor() {
        let mut world = World::new(
            5760,
            2160,
            V::new(3700., 355.),
            vec![
                Ground {
                    left: 0.,
                    right: 3840.,
                    top: 0.,
                    floor: 2064.,
                },
                Ground {
                    left: 3840.,
                    right: 5760.,
                    top: 1071.,
                    floor: 2067.,
                },
            ],
        );
        world.spawn(
            0,
            (108, 108),
            Direction::Right,
            1.,
            0.,
            DEFAULT,
            Instant::now(),
        );
        let b = &mut world.bodies[0];
        b.velocity = V::new(850., 0.);
        b.spin = 0.;
        let mut max_jump = 0f32;
        for _ in 0..75 {
            let previous = world.bodies[0].position;
            world.step();
            let body = &world.bodies[0];
            max_jump = max_jump.max((body.position.y - previous.y).abs());
        }
        eprintln!("高低屏空白区纵向最大单步跳变 {max_jump:.2}px");
        assert!(max_jump < 1.);
        assert!(world.bodies[0].position.x < 3840.);
    }

    #[test]
    fn moving_caps_separate_and_exchange_impulse() {
        let mut world = World::new(1920, 1080, V::new(960.0, 64.0), vec![]);

        world.spawn(
            0,
            (108, 108),
            Direction::Up,
            1.0,
            1.0,
            DEFAULT,
            Instant::now(),
        );
        world.spawn(
            0,
            (108, 108),
            Direction::Up,
            1.0,
            1.0,
            DEFAULT,
            Instant::now(),
        );
        let (a, b) = world.bodies.make_contiguous().split_at_mut(1);
        let (a, b) = (&mut a[0], &mut b[0]);
        a.position = V::new(100.0, 150.0);
        b.position = V::new(200.0, 150.0);
        a.velocity = V::new(100.0, 0.0);
        b.velocity = V::new(-100.0, 0.0);
        a.spin = 0.0;
        b.spin = 0.0;
        collide(a, b);
        assert!(b.position.x - a.position.x > 105.0);
        assert!(a.velocity.x < 0.0 && b.velocity.x > 0.0);
    }

    #[test]
    fn changing_local_monitor_keeps_live_caps_and_bounds_their_trajectories() {
        let mut world = World::new(6400, 2160, V::new(2560.0 + 96.0, 128.0), vec![]);
        let right = Ground {
            left: 2560.0,
            right: 6400.0,
            top: 8.0,
            floor: 2056.0,
        };
        let left = Ground {
            left: 0.0,
            right: 2560.0,
            top: 8.0,
            floor: 1432.0,
        };
        world.set_local_ground(Some(right));
        world.spawn(
            42,
            (108, 108),
            Direction::Left,
            1.0,
            1.0,
            DEFAULT,
            Instant::now(),
        );
        for _ in 0..180 {
            world.step();
        }
        let cap = &world.bodies[0];
        assert!(cap.position.x - cap.extent().x >= right.left - 0.01);
        world.set_local_ground(Some(left));
        for _ in 0..180 {
            world.step();
        }
        let cap = &world.bodies[0];
        assert_eq!(cap.sprite, 42);
        assert_eq!(world.spawned, 1);
        assert!(cap.position.x - cap.extent().x >= left.left - 0.01);
        assert!(cap.position.x + cap.extent().x <= left.right + 0.01);
    }

    #[test]
    fn long_caps_land_with_their_full_rotated_extents() {
        for (width, height) in [(675, 108), (108, 216)] {
            let mut world = World::new(1920, 1080, V::new(960.0, 180.0), vec![]);
            world.spawn(
                0,
                (width, height),
                Direction::Up,
                1.0,
                1.0,
                DEFAULT,
                Instant::now(),
            );
            let mut contacts = 0;
            for _ in 0..1200 {
                world.step();
                let cap = &world.bodies[0];
                let extent = cap.extent();
                let bottom = cap.position.y + extent.y;
                assert!(bottom <= 1080.001);
                assert!(cap.position.x - extent.x >= -0.001);
                assert!(cap.position.x + extent.x <= 1920.001);
                assert!(cap.position.y - extent.y >= 7.999);
                contacts += usize::from(bottom > 1079.999);
            }
            assert!(
                contacts > 500,
                "{width} x {height}: {contacts} floor contacts"
            );
        }
    }

    #[test]
    fn contact_conserves_linear_momentum_and_moves_the_lighter_cap_more() {
        let mut world = World::new(1920, 1080, V::new(960.0, 180.0), vec![]);
        let now = Instant::now();
        world.spawn(0, (108, 108), Direction::Up, 0.0, 0.0, DEFAULT, now);
        world.spawn(
            0,
            (216, 108),
            Direction::Up,
            0.0,
            0.0,
            PhysicsMaterial {
                density: 2.0,
                ..DEFAULT
            },
            now,
        );
        let [a, b] = world.bodies.make_contiguous() else {
            unreachable!()
        };
        a.position = V::new(100.0, 100.0);
        b.position = V::new(260.0, 100.0);
        a.velocity = V::new(100.0, 0.0);
        b.velocity = V::new(-100.0, 0.0);
        a.spin = 0.0;
        b.spin = 0.0;
        let momentum = a.mass() * a.velocity.x + b.mass() * b.velocity.x;
        collide(a, b);
        assert_eq!(a.mass(), 1.0);
        assert_eq!(b.mass(), 4.0);
        let a_change = (a.velocity.x - 100.0).abs();
        let b_change = (b.velocity.x + 100.0).abs();
        assert!((a_change / b_change - 4.0).abs() < 0.0001);
        assert!((momentum - (a.mass() * a.velocity.x + b.mass() * b.velocity.x)).abs() < 0.0001);
    }

    fn special(kind: SpecialKind) -> PhysicsMaterial {
        keycap_spec::Material::Standard(keycap_spec::BaseMaterial::Special(kind)).physics()
    }

    const PET: [PetPart; 2] = [
        PetPart {
            center: V { x: 400., y: 380. },
            half: V { x: 66., y: 36. },
        },
        PetPart {
            center: V { x: 400., y: 464. },
            half: V { x: 58., y: 54. },
        },
    ];

    #[test]
    fn pet_bounces_falling_caps_using_their_existing_finish_with_walls_off() {
        for material in [
            DEFAULT,
            special(SpecialKind::Jelly),
            special(SpecialKind::Yarn),
            special(SpecialKind::Lace),
        ] {
            let mut world = World::new(800, 600, V::default(), vec![]);
            world.walls = false;
            world.set_pet(Some(PET));
            world.spawn(
                1,
                (80, 80),
                Direction::Down,
                0.,
                0.,
                material,
                Instant::now(),
            );
            let cap = &mut world.bodies[0];
            cap.position = V::new(400., 282.);
            cap.velocity = V::new(0., 840.);
            cap.spin = 0.;
            for _ in 0..5 {
                world.step();
            }
            let b = &world.bodies[0];
            let vy = b.velocity.y;
            let dy = b.deformation_scale().y;
            match material.kind {
                SpecialKind::Jelly => assert!(vy < -630. && dy < 0.85),
                SpecialKind::Yarn | SpecialKind::Lace => assert!(vy.abs() < 23. && dy < 0.96),
                _ => assert!(vy < -440. && dy == 1.),
            }
            eprintln!("桌宠接触 {:?} vy={vy:.1}, sy={dy:.3}", material.kind);
            if b.textile() {
                for _ in 0..10 {
                    world.step();
                }
                let b = &world.bodies[0];
                let pressed = b.deformation_scale().y;
                let gap = b.pet_contact(&PET, b.position, 40.).unwrap().gap;
                eprintln!(
                    "织物 {:?} 桌宠受压 {pressed:.3}，间距 {gap:.3}",
                    material.kind
                );
                let expected = if b.is_lace() { 0.16 } else { 0.60 };
                assert!((pressed - expected).abs() < 0.02 && gap.abs() < 2.);
            }
            world.set_pet(None);
            let cap = &mut world.bodies[0];
            cap.velocity = V::new(0., 480.);
            for _ in 0..35 {
                world.step();
            }
            assert!(world.bodies[0].position.y > 380.);
        }
    }

    // 1x desktop pet seated on the taskbar. The 82 px mounted cap is
    // narrower and shallower than a 108 px airborne 1U.
    const SEATED: [PetPart; 2] = [
        PetPart {
            center: V { x: 400., y: 470. },
            half: V { x: 34., y: 24. },
        },
        PetPart {
            center: V { x: 400., y: 528. },
            half: V { x: 42., y: 30. },
        },
    ];

    #[test]
    fn corners_and_overhanging_ends_cannot_balance_on_the_seated_pet() {
        for side in [-1., 1.] {
            for (width, tilt, offset) in [
                (108, 30_f32, 0.),
                (108, 44., 0.),
                (108, 45., 0.),
                (216, 0., 82.),
                (675, 0., 236.),
            ] {
                let mut world = World::new(800, 600, SEATED[0].center, vec![]);
                world.walls = false;
                world.set_pet(Some(SEATED));
                world.spawn(
                    1,
                    (width, 108),
                    Direction::Down,
                    0.,
                    1.,
                    DEFAULT,
                    Instant::now(),
                );
                let b = &mut world.bodies[0];
                b.position = V::new(400. + side * offset, 356.);
                b.angle = side * tilt.to_radians();
                b.spin = 0.;
                let mut pivoted = false;
                for _ in 0..360 {
                    world.step();
                    pivoted |= world.bodies[0].spin.abs() > 0.01;
                }
                let b = &world.bodies[0];
                let degrees = b.angle.to_degrees();
                eprintln!(
                    "坐姿 {width} 偏移 {offset} 初角 {tilt}×{side}，3 秒后 {degrees:.2}°，位置 {:?}",
                    b.position
                );
                assert!(pivoted, "未受到支点的力矩");
                if b.position.y < 470. {
                    assert!(width == 108 && b.resting_on_pet && (b.angle * 2.).sin().abs() < 0.07);
                }
            }
        }
    }

    #[test]
    fn an_ejected_cap_hits_a_cap_already_resting_above_the_seated_pet() {
        for size in [(108, 108), (162, 108), (675, 108)] {
            let mut world = World::new(800, 600, SEATED[0].center, vec![]);
            world.set_pet(Some(SEATED));
            world.walls = false;
            let start = Instant::now();
            world.spawn(1, (108, 108), Direction::Down, 0., 1., DEFAULT, start);
            let older = &mut world.bodies[0];
            older.position = V::new(400., 367.);
            older.spin = 0.;
            for _ in 0..240 {
                world.step();
            }
            let old_y = world.bodies[0].position.y;
            assert!((old_y - 392.).abs() < 0.2);
            assert!(world.bodies[0].velocity.y.abs() < 1.);
            let now = start + STEP * 240;
            world.spawn(2, size, Direction::Up, 0.99, 1., DEFAULT, now);
            let new = world.bodies.back_mut().unwrap();
            new.position = SEATED[0].center + V::new(0., 10.);
            new.velocity.x = 0.;
            new.spin = 0.;
            world.start_ejection();
            let mut jump = 0f32;
            for _ in 0..18 {
                world.step();
                for b in &world.bodies {
                    let delta = b.position - b.previous.unwrap().0;
                    jump = jump.max(delta.x.hypot(delta.y));
                }
            }
            let travel = old_y - world.bodies[0].position.y;
            let gap = world.bodies[1].position.y - world.bodies[0].position.y;
            eprintln!(
                "停稳再喷 {size:?}，旧帽上移 {travel:.2}，前后间距 {gap:.2}，最大单步 {jump:.2}"
            );
            assert!(travel > 35. && gap > 98. && jump < 10.);
        }
    }

    #[test]
    fn glancing_hits_slide_away_from_either_shoulder_of_the_seated_pet() {
        for side in [-1., 1.] {
            for offset in [60., 76., 85.] {
                let mut world = World::new(800, 600, SEATED[0].center, vec![]);
                world.walls = false;
                world.set_pet(Some(SEATED));
                world.spawn(
                    1,
                    (108, 108),
                    Direction::Down,
                    0.,
                    1.,
                    DEFAULT,
                    Instant::now(),
                );
                let b = &mut world.bodies[0];
                b.position = V::new(400. + offset * side, 346.);
                b.velocity = V::new(0., 380.);
                b.spin = 0.;
                let mut inward = 0f32;
                for _ in 0..120 {
                    world.step();
                    let b = &world.bodies[0];
                    let dx = b.position.x - b.previous.unwrap().0.x;
                    inward = inward.min(dx * side);
                }
                let b = &world.bodies[0];
                let x = (b.position.x - 400.) * side;
                eprintln!(
                    "坐姿擦边 {side}×{offset}，横距 {x:.2}，高度 {:.2}，最大倒退 {:.2}",
                    b.position.y, -inward
                );
                assert!(x > 105. && b.position.y > 576. && inward > -0.2);
            }
        }
    }

    #[test]
    fn sleeping_caps_wake_and_receive_a_fresh_impact() {
        let mut world = World::new(960, 600, V::default(), vec![]);
        let now = Instant::now();
        for x in [300., 670.] {
            world.spawn(1, (108, 108), Direction::Down, 0., 1., DEFAULT, now);
            let b = world.bodies.back_mut().unwrap();
            b.position = V::new(x, 546.);
            b.spin = 0.;
        }
        for _ in 0..240 {
            world.step();
        }
        assert_eq!(world.quiet_steps, World::QUIET_STEPS);
        world.spawn(
            2,
            (108, 108),
            Direction::Right,
            1.,
            1.,
            DEFAULT,
            now + STEP * 240,
        );
        let b = world.bodies.back_mut().unwrap();
        b.position = V::new(164., 546.);
        b.velocity = V::new(480., 0.);
        b.spin = 0.;
        world.start_ejection();
        for _ in 0..24 {
            world.step();
        }
        let target = &world.bodies[0];
        eprintln!(
            "休眠被撞唤醒，旧帽移动 {:.2} 像素",
            target.position.x - 300.
        );
        assert!(target.position.x > 310.);
        assert!(world.bodies[2].position.x < target.position.x - 100.);
    }

    #[test]
    fn a_long_cap_uses_its_rotated_axis_across_a_wide_head() {
        let mut world = World::new(1200, 800, V::default(), vec![]);
        world.spawn(
            1,
            (675, 108),
            Direction::Down,
            0.,
            1.,
            DEFAULT,
            Instant::now(),
        );
        let b = &mut world.bodies[0];
        let wide = [PetPart {
            center: V::new(600., 400.),
            half: V::new(226., 24.),
        }];
        b.angle = std::f32::consts::FRAC_PI_2;
        b.rotate();
        let central = b.pet_contact(&wide, wide[0].center, 0.).unwrap();
        assert!((central.gap + 78.).abs() < 0.1);
        let graze = b.pet_contact(&wide, V::new(869., 400.), 0.).unwrap();
        assert!(graze.normal.x > 0.999);
        assert!(b.pet_contact(&wide, V::new(881., 400.), 0.).is_none());
        b.angle = std::f32::consts::FRAC_PI_4;
        b.rotate();
        // The cap's bounding rectangle overlaps, its actual tip misses.
        assert!(b.pet_contact(&wide, V::new(1000., 212.), 0.).is_none());
    }

    #[test]
    fn only_pairs_touching_at_birth_use_gradual_separation() {
        let mut world = World::new(900, 900, V::new(450., 450.), vec![]);
        for size in [(108, 108), (675, 108)] {
            world.spawn(1, size, Direction::Up, 0., 0., DEFAULT, Instant::now());
            let b = world.bodies.back_mut().unwrap();
            b.position = world.hud_center;
            b.spin = 0.;
            world.start_ejection();
        }
        world.step();
        assert_eq!(world.bodies[0].position.y, 450.);
        assert_eq!(world.bodies[1].position.y, 450.);
        world.bodies[0].position.y = 340.;
        world.step();
        assert_eq!(world.bodies[1].launch_overlaps, 0);
        world.bodies[0].velocity.y = 810.;
        world.step();
        assert!(world.bodies[1].velocity.y > 0.);
    }

    #[test]
    fn caps_can_leave_the_stem_before_hitting_it_again() {
        let mut world = World::new(800, 600, V::new(400., 380.), vec![]);
        world.set_pet(Some(PET));
        world.spawn(1, (92, 92), Direction::Up, 0., 1., DEFAULT, Instant::now());
        let b = &mut world.bodies[0];
        b.position = world.hud_center;
        b.velocity = V::new(0., -490.);
        b.spin = 0.;
        let mut top = f32::MAX;
        let mut falling = false;
        let mut alignment = 0.;
        for _ in 0..150 {
            world.step();
            let b = &world.bodies[0];
            let next = world.pet_for(b).map_or(0., |(_, weight)| weight);
            assert!((0.0..0.075).contains(&(next - alignment)));
            alignment = next;
            assert!((b.position.y - b.previous.unwrap().0.y).abs() < 5.);
            top = top.min(b.position.y);
            if falling && b.velocity.y < -100. {
                assert!((b.position.y - 298.).abs() < 0.1);
                assert!(top < 280.);
                assert_eq!(alignment, 1.);
                return;
            }
            falling |= b.velocity.y > 0.;
        }
        panic!("没有触发回落碰撞");
    }

    #[test]
    fn jelly_pushes_off_another_cap_and_recovers_in_the_collision_frame() {
        let mut world = World::new(1920, 1080, V::default(), vec![]);
        for (i, material) in [special(SpecialKind::Jelly), DEFAULT]
            .into_iter()
            .enumerate()
        {
            world.spawn(
                i as u64,
                (108, 108),
                Direction::Right,
                0.,
                0.,
                material,
                Instant::now(),
            );
            let b = &mut world.bodies[i];
            b.position = V::new(800. + 107. * i as f32, 540.);
            b.velocity = V::new(if i == 0 { 360. } else { -360. }, 0.);
            b.spin = 0.;
        }
        world.step();
        assert!(world.bodies[0].velocity.x < -240. && world.bodies[1].velocity.x > 240.);
        let mut low = 1f32;
        let mut high = 1f32;
        for _ in 0..215 {
            let d = world.bodies[0].deformation_scale();
            low = low.min(d.x);
            high = high.max(d.x);
            if d.x < 0.8 {
                assert!(d.y > 1.1);
            }
            assert_eq!(world.bodies[1].deformation_scale().x, 1.);
            world.step();
        }
        eprintln!("果冻正碰时水平比例 {low:.3} 到 {high:.3}");
        assert!(low < 0.72 && high > 1.07);
        assert!((world.bodies[0].deformation_scale().x - 1.).abs() < 0.003);
    }

    #[test]
    fn jelly_keeps_the_first_peak_but_loses_energy_on_followup_landings() {
        let mut world = World::new(480, 620, V::default(), vec![]);
        world.spawn(
            0,
            (164, 164),
            Direction::Down,
            0.,
            1.,
            special(SpecialKind::Jelly),
            Instant::now(),
        );
        let b = &mut world.bodies[0];
        b.position = V::new(240., 132.);
        b.spin = 0.;
        let mut peaks = [0f32; 3];
        let mut squash = [0f32; 3];
        let mut landings = 0;
        let mut stretch = 1f32;
        for _ in 0..480 {
            let falling = world.bodies[0].velocity.y > 0.;
            world.step();
            let b = &world.bodies[0];
            if falling && b.velocity.y < -1. {
                landings += 1;
            }
            if landings > 0 {
                let idx = (landings - 1).min(2);
                peaks[idx] = peaks[idx].max(538. - b.position.y);
                squash[idx] = squash[idx].max(1. - b.deformation_scale().y);
                stretch = stretch.max(b.deformation_scale().y);
            }
        }
        let b = &world.bodies[0];
        eprintln!("果冻连跳峰高 {peaks:.2?}，压缩 {squash:.3?}，伸展 {stretch:.3}");
        // The first two values were measured on the previous build with this drop.
        assert!((171.8..172.8).contains(&peaks[0]) && (1.18..1.20).contains(&stretch));
        assert!((12.0..30.).contains(&peaks[1]) && peaks[2] < 5.);
        assert!(squash[0] > 0.45 && squash[1] < 0.26 && squash[2] < 0.10);
        assert!(!b.deformation.moving() && b.surface_speed() < 0.01);
        assert_eq!(
            b.deformation.response(b.material),
            b.material,
            "fresh hit after settling"
        );
    }

    #[test]
    fn jelly_rearms_on_the_pet_even_if_monitor_walls_are_disabled() {
        let mut world = World::new(800, 600, V::default(), vec![]);
        world.walls = false;
        world.set_pet(Some(PET));
        let material = special(SpecialKind::Jelly);
        world.spawn(
            0,
            (108, 108),
            Direction::Down,
            0.,
            1.,
            material,
            Instant::now(),
        );
        let b = &mut world.bodies[0];
        b.position = V::new(400., 90.);
        b.spin = 0.;
        let mut damped = false;
        for _ in 0..540 {
            world.step();
            let b = &world.bodies[0];
            damped |= b.deformation.response(material).restitution < 0.3;
        }
        let b = &world.bodies[0];
        assert!(damped && b.surface_speed() < 0.01);
        assert_eq!(b.deformation.response(material), material);
    }

    #[test]
    fn tilted_textiles_flatten_normal_to_the_floor_without_a_second_kick() {
        for (kind, expected) in [(SpecialKind::Yarn, 0.60), (SpecialKind::Lace, 0.16)] {
            for (size, angle) in [((108, 108), 0.05), ((216, 108), 0.78), ((108, 216), 1.25)] {
                let mut world = World::new(1600, 900, V::default(), vec![]);
                world.spawn(
                    1,
                    size,
                    Direction::Down,
                    0.,
                    1.,
                    special(kind),
                    Instant::now(),
                );
                let b = &mut world.bodies[0];
                b.angle = angle;
                b.spin = 0.;
                b.rotate();
                b.position = V::new(800., 899. - b.extent.y);
                b.velocity = V::new(0., 840.);
                let mut low = 1f32;
                let mut settled = 1f32;
                let mut compressed = 0;
                for step in 0..300 {
                    world.step();
                    let b = &world.bodies[0];
                    let (s, c) = b.angle.sin_cos();
                    let height = b.width * s.abs() + b.height * c.abs();
                    let ratio = 2. * b.extent.y / height;
                    assert!((ratio - b.deformation_scale().y).abs() < 0.001);
                    low = low.min(ratio);
                    if ratio < expected + 0.09 {
                        compressed += 1;
                    }
                    if step > 144 {
                        settled = settled.min(ratio);
                    }
                }
                eprintln!(
                    "织物 {kind:?} {size:?} 斜撞最薄 {low:.3}，深压 {compressed} 步，后段最小 {settled:.3}"
                );
                assert!((low - expected).abs() < 0.015 && compressed >= 9);
                if kind == SpecialKind::Yarn {
                    assert!((settled - low).abs() < 0.001);
                } else {
                    assert!(settled > 0.78, "resting contact retriggered the impact");
                }
            }
        }
    }

    #[test]
    fn unloading_a_stack_releases_lace_but_preserves_the_knit_dent() {
        for (kind, expected) in [(SpecialKind::Yarn, 0.60), (SpecialKind::Lace, 0.16)] {
            let mut world = World::new(1200, 720, V::default(), vec![]);
            for (i, m) in [special(kind), DEFAULT].into_iter().enumerate() {
                world.spawn(
                    i as u64,
                    (108, 108),
                    Direction::Down,
                    0.,
                    1.,
                    m,
                    Instant::now(),
                );
                let b = &mut world.bodies[i];
                b.position = V::new(600., 666. - i as f32 * 108.);
                b.spin = 0.;
            }
            let mut worst_gap = 0f32;
            for _ in 0..480 {
                world.step();
                let b = &world.bodies[0];
                let top = &world.bodies[1];
                let gap = b.position.y - b.extent.y - top.position.y - top.extent.y;
                worst_gap = worst_gap.max(gap);
            }
            let pressed = world.bodies[0].deformation_scale().y;
            let top = world.bodies[1].position.y;
            eprintln!(
                "织物 {kind:?} 持续承重 {pressed:.3} 上帽高度 {top:.2} 最远间距 {worst_gap:.2} 静止步数 {}",
                world.quiet_steps
            );
            assert!((pressed - expected).abs() < 0.015 && worst_gap < 2.);
            assert_eq!(world.quiet_steps, World::QUIET_STEPS);
            assert!((666. - 108. * pressed - top).abs() < 2.);
            world.bodies.pop_back();
            world.wake();
            for _ in 0..240 {
                world.step();
            }
            if kind == SpecialKind::Yarn {
                assert_eq!(world.bodies[0].deformation_scale().y, pressed);
            } else {
                assert!(world.bodies[0].deformation_scale().y > 0.83);
            }
            world.walls = false;
            for _ in 0..240 {
                world.step();
            }
            let retained = if kind == SpecialKind::Yarn {
                pressed
            } else {
                1.
            };
            assert_eq!(world.bodies[0].deformation_scale(), V::new(1., retained));
        }
    }

    #[test]
    fn textiles_squash_across_a_flying_cap_with_no_floor() {
        for kind in [SpecialKind::Yarn, SpecialKind::Lace] {
            let mut world = World::new(1200, 720, V::default(), vec![]);
            world.walls = false;
            for (i, m) in [special(kind), DEFAULT].into_iter().enumerate() {
                world.spawn(
                    i as u64,
                    (108, 108),
                    Direction::Right,
                    0.,
                    0.,
                    m,
                    Instant::now(),
                );
                let b = &mut world.bodies[i];
                b.position = V::new(400. + i as f32 * 108., 360.);
                b.spin = 0.;
                b.velocity.x = if i == 0 { 640. } else { -160. };
            }
            for _ in 0..12 {
                world.step();
            }
            let b = &world.bodies[0];
            eprintln!(
                "织物 {kind:?} 空中水平碰撞半宽 {:.2} 半高 {:.2}",
                b.extent.x, b.extent.y
            );
            let expected = if kind == SpecialKind::Yarn {
                32.4
            } else {
                8.64
            };
            assert!((b.extent.x - expected).abs() < 2.);
            if kind == SpecialKind::Yarn {
                assert_eq!(b.extent.y, 54.);
                assert!((b.velocity.x - world.bodies[1].velocity.x).abs() < 0.01);
            } else {
                assert!(b.extent.y > 55.);
            }
            assert!(b.strain_axis().x.abs() < 0.01);
            assert!(world.bodies[1].velocity.x > -160.);
        }
    }

    #[test]
    fn overlapping_soft_space_bars_do_not_fling_neighbours_during_a_burst() {
        // Use the replay cadence, one shared launch point and a seated pet.
        // A space bar can fold across several newly ejected 1U caps at once.
        let keys = b"THE QUICK BROWN FOX JUMPS OVER THE LAZY DOG ";
        let start = Instant::now();
        for rate in [8, 16, 30] {
            let mut world = World::new(800, 600, SEATED[0].center, vec![]);
            world.walls = false;
            world.set_pet(Some(SEATED));
            let mut count = 0;
            let mut peak = 0f32;
            for tick in 0..720 {
                if count * 120 <= tick * rate {
                    let key = keys[count as usize % keys.len()];
                    let (width, kind) = if key == b' ' {
                        (675, SpecialKind::Lace)
                    } else {
                        let kinds = [SpecialKind::Jelly, SpecialKind::Yarn, SpecialKind::Lace];
                        (108, kinds[((key - b'A') % 3) as usize])
                    };
                    world.spawn(
                        count as u64,
                        (width, 108),
                        Direction::Up,
                        1.,
                        1.,
                        special(kind),
                        start + STEP * tick,
                    );
                    world.bodies.back_mut().unwrap().position = SEATED[0].center + V::new(0., 10.);
                    world.start_ejection();
                    count += 1;
                }
                world.step();
                for b in &world.bodies {
                    if b.position.y - b.extent.y <= 600. {
                        let travel = b.position - b.previous.unwrap().0;
                        peak = peak.max(travel.x.hypot(travel.y));
                    }
                }
            }
            eprintln!("软材质连喷 {rate} 键/秒，最大单步 {peak:.2}");
            assert!(peak < 22., "{rate}: {peak}");
        }
    }

    #[test]
    fn yarn_stops_and_keeps_the_dent_even_after_losing_support() {
        for (angle, spin, gravity) in [(0., 0., 1.), (0.32, 4., 1.), (0.72, -6., -1.)] {
            let mut world = World::new(1200, 720, V::default(), vec![]);
            world.spawn(
                1,
                (108, 108),
                Direction::Down,
                0.,
                gravity,
                special(SpecialKind::Yarn),
                Instant::now(),
            );
            let bounds = bounds_at(
                world.bodies[0].position,
                world.local_ground,
                &world.floors,
                world.extent,
            );
            let surface = if gravity > 0. {
                bounds.floor
            } else {
                bounds.top
            };
            let b = &mut world.bodies[0];
            b.spin = spin;
            b.angle = angle;
            b.rotate();
            b.position = V::new(600., surface - gravity * (1. + b.extent.y));
            b.velocity = V::new(-170., gravity * 840.);
            let mut rise = 0.0f32;
            let mut thickness = [0.; 4];
            let mut low = 1.0f32;
            for i in 1..=240 {
                world.step();
                let b = &world.bodies[0];
                assert_eq!(b.velocity, V::default());
                assert_eq!(b.spin, 0.);
                let gap = gravity * (surface - b.position.y) - b.extent.y;
                rise = rise.max(gap);
                let h = b.deformation_scale().y;
                low = low.min(h);
                if let Some(j) = [12, 30, 60, 180].iter().position(|&k| i == k) {
                    thickness[j] = h;
                }
            }
            eprintln!(
                "毛线 angle={angle} g={gravity} 最薄={low:.3} 离面={rise:.3}px 100/250/500/1500ms={thickness:.3?}"
            );
            assert_eq!(thickness, [0.6; 4]);
            assert!(low >= 0.60 && rise < 0.01);
            let extent = world.bodies[0].extent;
            world.walls = false;
            for _ in 0..180 {
                world.step();
                let b = &world.bodies[0];
                assert_eq!(b.deformation_scale().y, low);
                assert_eq!(b.extent, extent);
            }
            assert!(gravity * (world.bodies[0].position.y - surface) > 100.);
        }
    }

    #[test]
    fn yarn_hits_either_side_and_then_the_floor_without_losing_the_first_dent() {
        for sign in [-1., 1.] {
            let mut world = World::new(1200, 720, V::default(), vec![]);
            world.spawn(
                1,
                (108, 108),
                Direction::Down,
                0.,
                1.,
                special(SpecialKind::Yarn),
                Instant::now(),
            );
            let b = &mut world.bodies[0];
            b.position = V::new(600. + sign * 545., 120.);
            b.velocity = V::new(sign * 840., 170.);
            b.spin = sign * 4.;
            let mut rise = 0f32;
            for step in 0..240 {
                world.step();
                let b = &world.bodies[0];
                let gap = 600. - sign * (b.position.x - 600.) - b.extent.x;
                rise = rise.max(gap);
                assert_eq!(b.velocity.x, 0.);
                assert_eq!(b.spin, 0.);
                if step >= 12 {
                    assert_eq!(b.deformation_scale().y, 0.6);
                }
            }
            let b = &world.bodies[0];
            eprintln!(
                "毛线侧撞 sign={sign} 离面={rise:.3}px 最后尺寸={:?}",
                b.deformation_scale()
            );
            assert!(rise < 0.01);
            assert_eq!(b.deformation_scale(), V::new(0.6, 0.6));
            assert!((720. - b.position.y - b.extent.y).abs() < 0.01);
        }
    }

    #[test]
    fn yarn_lands_on_a_backed_cap_without_a_second_kick() {
        for gravity in [1., -1.] {
            for angle in [0., 0.34] {
                let mut world = World::new(1200, 720, V::default(), vec![]);
                let surface = if gravity > 0. { 720. } else { 8. };
                for (i, material) in [DEFAULT, special(SpecialKind::Yarn)]
                    .into_iter()
                    .enumerate()
                {
                    world.spawn(
                        i as u64,
                        (108, 108),
                        Direction::Down,
                        0.,
                        gravity,
                        material,
                        Instant::now(),
                    );
                    let b = &mut world.bodies[i];
                    b.angle = if i == 0 { 0. } else { angle };
                    b.spin = 0.;
                    b.rotate();
                    b.position = V::new(600., surface - gravity * (b.extent.y + i as f32 * 109.));
                    b.velocity = V::new(0., gravity * i as f32 * 840.);
                }
                let mut rise = 0f32;
                let mut rebound = 0f32;
                for _ in 0..240 {
                    world.step();
                    let b = &world.bodies[1];
                    let support = &world.bodies[0];
                    let gap = gravity * (support.position.y - b.position.y)
                        - support.extent.y
                        - b.extent.y;
                    rise = rise.max(gap);
                    rebound = rebound.max(-gravity * b.velocity.y);
                }
                let b = &world.bodies[1];
                eprintln!(
                    "毛线落硬帽 g={gravity} angle={angle} 离面={rise:.3}px 反向速度={rebound:.3} 厚度={:.3} 旋转={:.3}",
                    b.deformation_scale().y,
                    b.angle
                );
                assert!(rise < 0.01 && rebound < 0.01);
                assert_eq!(b.deformation_scale().y, 0.6);
                assert!((b.angle - angle).abs() < 0.001);
            }
        }
    }

    #[test]
    fn repeated_impacts_only_compact_yarn_to_the_strongest_hit() {
        let yarn = special(SpecialKind::Yarn);
        let mut d = Deformation::default();
        let mut thickness = 1.;
        for speed in [215., 215., 90., 840., 10000., 120.] {
            d.impact(speed, yarn, [0., 1.]);
            let mut last = thickness;
            for _ in 0..120 {
                d.advance(STEP.as_secs_f32());
                assert!((0.6..=last).contains(&d.scale().y));
                last = d.scale().y;
            }
            assert!(!d.moving());
            if thickness < 1. && speed != 840. {
                assert_eq!(d.scale().y, thickness);
            }
            thickness = d.scale().y;
            d.rest();
        }
        assert_eq!(thickness, 0.6);
    }

    #[test]
    fn yarn_keeps_light_and_heavy_dents_without_rebound() {
        let now = Instant::now();
        for speed in [215., 840.] {
            let mut world = World::new(1200, 720, V::default(), vec![]);
            world.spawn(
                1,
                (108, 108),
                Direction::Down,
                0.,
                1.,
                special(SpecialKind::Yarn),
                now,
            );
            let b = &mut world.bodies[0];
            b.position = V::new(600., 665.);
            b.velocity = V::new(0., speed);
            b.spin = 0.;
            let mut low = 1f32;
            let mut rebound = 0f32;
            for _ in 0..240 {
                world.step();
                let b = &world.bodies[0];
                low = low.min(b.deformation_scale().y);
                rebound = rebound.min(b.velocity.y);
            }
            assert!(rebound > -0.1, "{speed}: {rebound}");
            let b = &world.bodies[0];
            let expected = if speed > 500. {
                0.599..0.61
            } else {
                0.76..0.88
            };
            assert!(expected.contains(&low), "knit thickness: {low}");
            assert_eq!(b.deformation_scale().y, low);
            assert_eq!(b.sprite, 1);
            world.expire(now + Duration::from_secs(8));
            assert!(world.bodies.is_empty());
            eprintln!("毛线撞击速度 {speed} 回弹 {rebound:.1} 最小比例 {low:.2}");
        }
    }

    #[test]
    fn lace_keeps_its_volume_in_flight_and_under_load() {
        let mut world = World::new(1200, 900, V::new(600., 100.), vec![]);
        world.spawn(
            1,
            (108, 108),
            Direction::Down,
            1.,
            1.,
            special(SpecialKind::Lace),
            Instant::now(),
        );
        for _ in 0..120 {
            world.step();
        }
        let lace = &world.bodies[0];
        assert!(lace.airflow > 0.9 && lace.flutter > 4.0 && lace.position.y < 810.);
        for _ in 0..480 {
            world.step();
        }
        let lace = &world.bodies[0];
        let scale = lace.deformation_scale();
        eprintln!("蕾丝落地气流 {:.3} 受压比例 {scale:?}", lace.airflow);
        assert!((0.81..0.91).contains(&scale.x.min(scale.y)) && lace.airflow < 0.13);
    }

    #[test]
    fn floor_impact_compresses_the_world_vertical_axis_at_both_orientations() {
        for angle in [0.0, std::f32::consts::FRAC_PI_2] {
            let mut world = World::new(1920, 1080, V::default(), vec![]);
            world.spawn(
                0,
                (216, 108),
                Direction::Down,
                1.0,
                0.0,
                PhysicsMaterial {
                    softness: 0.8,
                    ..DEFAULT
                },
                Instant::now(),
            );
            let body = &mut world.bodies[0];
            body.angle = angle;
            body.rotate();
            body.spin = 0.0;
            body.velocity = V::new(0.0, 600.0);
            body.position = V::new(960.0, 1080.0 - body.extent().y - 1.0);
            world.step();
            let body = &world.bodies[0];
            let scale = body.deformation_scale();
            let (across, down) = if angle == 0.0 {
                (scale.x, scale.y)
            } else {
                (scale.y, scale.x)
            };
            assert!(across > 1.01 && down < 0.98, "{angle}: {scale:?}");
        }
    }

    #[test]
    fn impact_drives_softness_and_rigid_caps_keep_a_unit_visual_scale() {
        for softness in [0.0, 0.8] {
            let mut world = World::new(1920, 1080, V::new(960.0, 800.0), vec![]);
            world.spawn(
                0,
                (108, 108),
                Direction::Down,
                1.0,
                0.0,
                PhysicsMaterial {
                    softness,
                    ..DEFAULT
                },
                Instant::now(),
            );
            let mut compressed = false;
            for _ in 0..480 {
                world.step();
                let cap = &world.bodies[0];
                let scale = cap.deformation_scale();
                if softness == 0.0 {
                    assert_eq!((scale.x, scale.y), (1.0, 1.0));
                }
                compressed |= scale.x > 1.01 && scale.y < 0.98;
                assert!(cap.position.y + cap.extent().y <= 1080.001);
            }
            assert_eq!(compressed, softness > 0.0);
            let scale = world.bodies[0].deformation_scale();
            assert_eq!((scale.x, scale.y), (1.0, 1.0));
        }
    }

    #[test]
    fn eighty_caps_settle_for_ten_seconds_and_wake_on_changes() {
        use crate::stack::{self, CAPS, Pose};
        let now = Instant::now();
        let mut world = World::new(
            stack::WIDTH,
            stack::HEIGHT,
            V::new(960.0, 180.0),
            vec![Ground {
                left: 0.0,
                right: stack::WIDTH as f32,
                top: stack::TOP,
                floor: stack::FLOOR,
            }],
        );
        for (x, y) in stack::positions() {
            world.spawn(0, (108, 108), Direction::Up, 0.0, 1.0, DEFAULT, now);
            let body = world.bodies.back_mut().unwrap();
            body.position = V::new(x, y);
            body.spin = 0.0;
        }
        let sample = |world: &World| -> [Pose; CAPS] {
            std::array::from_fn(|i| {
                let b = &world.bodies[i];
                Pose::new(b.position.x, b.position.y, b.angle)
            })
        };
        let mut previous = sample(&world);
        let mut penetration = 0.0f32;
        let mut tail_penetration = 0.0f32;
        let mut jitter = 0.0f32;
        for step in 0..stack::STEPS {
            // Suppress desktop expiration for this solver-only soak.
            world.step();
            let current = sample(&world);
            let depth = stack::max_penetration(&current);
            penetration = penetration.max(depth);
            if step >= stack::STEPS - stack::TAIL {
                tail_penetration = tail_penetration.max(depth);
                for (a, b) in previous.into_iter().zip(current) {
                    jitter = jitter.max(a.corner_travel_bound(b));
                }
            }
            previous = current;
        }
        println!(
            "stack: max {penetration:.6} px, last two seconds {tail_penetration:.6} px, jitter {jitter:.6} px, quiet {}",
            world.quiet_steps
        );
        assert_eq!(world.bodies.len(), CAPS);
        assert!(penetration < 8.0);
        assert!(tail_penetration < 2.0);
        assert!(jitter < 0.15);
        assert_eq!(world.quiet_steps, World::QUIET_STEPS);
        world.hud_center = V::new(1600.0, 180.0);
        world.spawn(0, (108, 108), Direction::Down, 1.0, 1.0, DEFAULT, now);
        assert_eq!(world.quiet_steps, 0);
        let before = world.bodies.back().unwrap().position.y;
        world.step();
        assert!(world.bodies.back().unwrap().position.y > before);
    }
}
