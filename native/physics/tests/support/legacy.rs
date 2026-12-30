use std::{
    collections::VecDeque,
    ops::{Add, Mul, Sub},
    time::{Duration, Instant},
};

const MAX_CAPS: usize = 80;
const LIFE: Duration = Duration::from_secs(8);
pub const STEP: Duration = Duration::from_nanos(8_333_333);

#[derive(Clone, Copy, Debug, Default)]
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

pub struct Body {
    pub id: u64,
    pub sprite: u64,
    pub width: f32,
    pub height: f32,
    gravity: f32,
    pub position: V,
    pub angle: f32,
    pub axes: [V; 2],
    velocity: V,
    spin: f32,
    half: V,
    inertia_inv: f32,
    born: Instant,
}

impl Body {
    pub fn opacity(&self, now: Instant) -> f32 {
        LIFE.saturating_sub(now.saturating_duration_since(self.born))
            .as_secs_f32()
            .min(1.0)
    }

    fn projection(&self, axis: V) -> f32 {
        self.half.x * axis.dot(self.axes[0]).abs() + self.half.y * axis.dot(self.axes[1]).abs()
    }

    pub fn extent(&self) -> V {
        V::new(
            self.projection(V::new(1.0, 0.0)),
            self.projection(V::new(0.0, 1.0)),
        )
    }

    fn support(&self, direction: V) -> V {
        let side = |dot: f32| if dot.abs() < 0.05 { 0.0 } else { dot.signum() };
        self.axes[0] * (self.half.x * side(self.axes[0].dot(direction)))
            + self.axes[1] * (self.half.y * side(self.axes[1].dot(direction)))
    }

    fn velocity_at(&self, r: V) -> V {
        self.velocity + r.perp() * self.spin
    }

    fn apply_impulse(&mut self, r: V, impulse: V) {
        self.velocity = self.velocity + impulse;
        self.spin += r.cross(impulse) * self.inertia_inv;
    }

    fn wall(&mut self, inward: V, distance: f32) {
        let penetration = self.projection(inward) - distance;
        if penetration <= 0.0 {
            return;
        }
        self.position = self.position + inward * penetration;
        let r = self.support(inward * -1.0);
        let speed = self.velocity_at(r).dot(inward);
        if speed >= 0.0 {
            return;
        }
        let normal_arm = r.cross(inward);
        let rebound = if speed < -75.0 { 0.16 } else { 0.0 };
        let impulse = -(1.0 + rebound) * speed / (1.0 + normal_arm.powi(2) * self.inertia_inv);
        self.apply_impulse(r, inward * impulse);

        let tangent = inward.perp();
        let tangent_arm = r.cross(tangent);
        let friction =
            -self.velocity_at(r).dot(tangent) / (1.0 + tangent_arm.powi(2) * self.inertia_inv);
        self.apply_impulse(r, tangent * friction.clamp(-0.5 * impulse, 0.5 * impulse));
    }
}

#[derive(Clone, Copy, PartialEq)]
pub struct Ground {
    pub left: f32,
    pub right: f32,
    pub top: f32,
    pub floor: f32,
}

pub struct World {
    pub bodies: VecDeque<Body>,
    pub spawned: u64,
    pub hud_center: V,
    extent: V,
    pub walls: bool,
    floors: Vec<Ground>,
    local_ground: Option<Ground>,
    random: u32,
}

impl World {
    pub fn new(width: i32, height: i32, hud_center: V, floors: Vec<Ground>) -> Self {
        Self {
            bodies: VecDeque::with_capacity(MAX_CAPS),
            spawned: 0,
            hud_center,
            extent: V::new(width as f32, height as f32),
            floors,
            local_ground: None,
            walls: true,
            random: 0x98af01c3,
        }
    }

    pub fn set_local_ground(&mut self, next: Option<Ground>) {
        if self.local_ground == next {
            return;
        }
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
        direction: &str,
        force: f32,
        gravity: f32,
        now: Instant,
    ) {
        let (width, height) = (size.0 as f32, size.1 as f32);
        let half = V::new(width * 0.5, height * 0.5);
        let inertia_inv = 3.0 / (half.x.powi(2) + half.y.powi(2));
        let position = self.hud_center + V::new(self.range(-15.0, 15.0), -10.0);
        let scatter = self.range(-180.0, 180.0);
        let velocity = match direction {
            "down" => V::new(scatter, 850.0),
            "left" => V::new(-850.0, scatter),
            "right" => V::new(850.0, scatter),
            _ => V::new(scatter * 0.85 - 117.0, -850.0),
        } * force;
        let spin = self.range(-600.0, 600.0) * inertia_inv;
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
            axes: [V::new(1.0, 0.0), V::new(0.0, 1.0)],
            spin,
            half,
            inertia_inv,
            born: now,
        });
        self.spawned += 1;
    }

    pub fn expire(&mut self, now: Instant) {
        while self
            .bodies
            .front()
            .is_some_and(|body| body.opacity(now) == 0.0)
        {
            self.bodies.pop_front();
        }
    }

    pub fn step(&mut self) {
        let dt = STEP.as_secs_f32();
        for body in &mut self.bodies {
            body.velocity.y += body.gravity * 980.0 * dt;
            body.velocity = body.velocity * (1.0 - 0.12 * dt);
            body.spin *= 1.0 - 0.2 * dt;
            body.position = body.position + body.velocity * dt;
            body.angle += body.spin * dt;
            let (sin, cos) = body.angle.sin_cos();
            body.axes[0] = V::new(cos, sin);
            body.axes[1] = V::new(-sin, cos);
        }

        let bodies = self.bodies.make_contiguous();
        for _ in 0..2 {
            for i in 0..bodies.len() {
                let (checked, remaining) = bodies.split_at_mut(i + 1);
                let a = &mut checked[i];
                for b in remaining {
                    collide(a, b);
                }
                if !self.walls {
                    continue;
                }
                // Choose the containing or closest vertical span for stacked monitors.
                let usable = self.local_ground.as_ref().or_else(|| {
                    self.floors
                        .iter()
                        .filter(|ground| a.position.x >= ground.left && a.position.x < ground.right)
                        .min_by(|a_ground, b_ground| {
                            let distance = |ground: &Ground| {
                                (ground.top - a.position.y)
                                    .max(a.position.y - ground.floor)
                                    .max(0.0)
                            };
                            distance(a_ground).total_cmp(&distance(b_ground))
                        })
                });
                let (top, floor) =
                    usable.map_or((8.0, self.extent.y), |ground| (ground.top, ground.floor));
                a.wall(V::new(0.0, 1.0), a.position.y - top);
                a.wall(V::new(0.0, -1.0), floor - a.position.y);
                let (left, right) = self
                    .local_ground
                    .map_or((0.0, self.extent.x), |ground| (ground.left, ground.right));
                a.wall(V::new(1.0, 0.0), a.position.x - left);
                a.wall(V::new(-1.0, 0.0), right - a.position.x);
            }
        }
    }
}

fn collide(a: &mut Body, b: &mut Body) {
    let delta = b.position - a.position;
    let bounds = a.extent() + b.extent();
    if delta.x.abs() >= bounds.x || delta.y.abs() >= bounds.y {
        return;
    }
    let mut penetration = f32::INFINITY;
    let mut normal = V::default();
    for axis in a.axes.into_iter().chain(b.axes) {
        let distance = axis.dot(delta);
        let overlap = a.projection(axis) + b.projection(axis) - distance.abs();
        if overlap <= 0.0 {
            return;
        }
        if overlap < penetration {
            penetration = overlap;
            normal = if distance < 0.0 { axis * -1.0 } else { axis };
        }
    }

    let correction = normal * (0.4 * (penetration - 0.3).max(0.0));
    a.position = a.position - correction;
    b.position = b.position + correction;

    let point = (a.position + a.support(normal) + b.position + b.support(normal * -1.0)) * 0.5;
    let ra = point - a.position;
    let rb = point - b.position;
    let approach = (b.velocity_at(rb) - a.velocity_at(ra)).dot(normal);
    if approach >= 0.0 {
        return;
    }
    let impulse = -1.12 * approach
        / (2.0
            + ra.cross(normal).powi(2) * a.inertia_inv
            + rb.cross(normal).powi(2) * b.inertia_inv);
    a.apply_impulse(ra, normal * -impulse);
    b.apply_impulse(rb, normal * impulse);

    let tangent = normal.perp();
    let slip = (b.velocity_at(rb) - a.velocity_at(ra)).dot(tangent);
    let friction = -slip
        / (2.0
            + ra.cross(tangent).powi(2) * a.inertia_inv
            + rb.cross(tangent).powi(2) * b.inertia_inv);
    let friction = tangent * friction.clamp(-0.4 * impulse, 0.4 * impulse);
    a.apply_impulse(ra, friction * -1.0);
    b.apply_impulse(rb, friction);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cap_limit_lifetime_and_fade() {
        let mut world = World::new(1920, 1080, V::new(960.0, 64.0), vec![]);
        let start = Instant::now();
        for i in 0..90 {
            world.spawn(
                0,
                (108, 108),
                "up",
                1.0,
                1.0,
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
        world.spawn(0, (108, 108), "up", 1.0, 1.0, Instant::now());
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
        world.spawn(0, (108, 108), "right", 0.7, 1.0, Instant::now());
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
    fn moving_caps_separate_and_exchange_impulse() {
        let mut world = World::new(1920, 1080, V::new(960.0, 64.0), vec![]);

        world.spawn(0, (108, 108), "up", 1.0, 1.0, Instant::now());
        world.spawn(0, (108, 108), "up", 1.0, 1.0, Instant::now());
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
        world.spawn(42, (108, 108), "left", 1.0, 1.0, Instant::now());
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
}
