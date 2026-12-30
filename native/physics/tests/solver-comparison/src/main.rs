#[path = "../../support/legacy_scene.rs"]
mod legacy;
#[path = "../../support/scenes.rs"]
#[allow(dead_code)]
mod scenes;
#[path = "../../support/stack.rs"]
mod stack;

use keycap_physics::{Direction, Ground, PhysicsMaterial, PhysicsParams, STEP, V, World};
use rapier2d::prelude::{
    CoefficientCombineRule, ColliderBuilder, PhysicsWorld, RigidBodyBuilder, RigidBodyHandle,
    Vector,
};
use stack::{CAPS, FLOOR, HALF, HEIGHT, Pose, STEPS, TAIL, TOP, WIDTH};
use std::{hint::black_box, time::Instant};

fn new_custom(size: (i32, i32), center: (f32, f32), params: PhysicsParams) -> World {
    World::with_params(
        size.0,
        size.1,
        V::new(center.0, center.1),
        vec![Ground {
            left: 0.0,
            right: size.0 as f32,
            top: TOP,
            floor: FLOOR,
        }],
        params,
    )
}

fn legacy_stack() -> legacy::World {
    let mut world = legacy::scene_world();
    let start = Instant::now();
    for (x, y) in stack::positions() {
        world.spawn(0, (108, 108), "up", 0.0, 1.0, start);
        legacy::park_last(&mut world, x, y);
    }
    world
}

fn custom_stack(iterations: usize) -> World {
    let params = PhysicsParams {
        launch_spin: 0.0,
        resting_iterations: iterations,
        ..PhysicsParams::default()
    };
    let mut world = new_custom((WIDTH, HEIGHT), scenes::CENTER, params);
    let start = Instant::now();
    for (x, y) in stack::positions() {
        world.spawn(
            0,
            (108, 108),
            Direction::Up,
            0.0,
            1.0,
            PhysicsMaterial::default(),
            start,
        );
        world.bodies.back_mut().unwrap().position = V::new(x, y);
    }
    world
}

struct Rapier {
    world: PhysicsWorld,
    handles: Vec<RigidBodyHandle>,
}

impl Rapier {
    fn new(iterations: usize) -> Self {
        let mut world = PhysicsWorld::new();
        world.gravity = Vector::new(0.0, 980.0);
        world.integration_parameters.dt = STEP.as_secs_f32();
        world.integration_parameters.length_unit = HALF * 2.0;
        world.integration_parameters.num_solver_iterations = iterations;
        let border = 100.0;
        for (x, y, half_x, half_y) in [
            (
                WIDTH as f32 * 0.5,
                FLOOR + border,
                WIDTH as f32 * 0.5 + border,
                border,
            ),
            (
                WIDTH as f32 * 0.5,
                TOP - border,
                WIDTH as f32 * 0.5 + border,
                border,
            ),
            (
                -border,
                HEIGHT as f32 * 0.5,
                border,
                HEIGHT as f32 * 0.5 + border,
            ),
            (
                WIDTH as f32 + border,
                HEIGHT as f32 * 0.5,
                border,
                HEIGHT as f32 * 0.5 + border,
            ),
        ] {
            world.insert_collider(
                ColliderBuilder::cuboid(half_x, half_y)
                    .translation(Vector::new(x, y))
                    .restitution(0.16)
                    .restitution_combine_rule(CoefficientCombineRule::Max)
                    .friction(0.5)
                    .friction_combine_rule(CoefficientCombineRule::Max),
                None,
            );
        }
        Self {
            world,
            handles: Vec::with_capacity(CAPS),
        }
    }

    fn spawn(&mut self, init: (f32, f32, f32, f32, f32)) {
        let (x, y, vx, vy, spin) = init;
        let (handle, _) = self.world.insert(
            RigidBodyBuilder::dynamic()
                .translation(Vector::new(x, y))
                .linvel(Vector::new(vx, vy))
                .angvel(spin)
                .linear_damping(0.12)
                .angular_damping(0.2),
            ColliderBuilder::cuboid(HALF, HALF)
                .density(1.0 / (4.0 * HALF * HALF))
                .restitution(0.12)
                .friction(0.4),
        );
        self.handles.push(handle);
    }

    fn stack(iterations: usize) -> Self {
        let mut rapier = Self::new(iterations);
        for (x, y) in stack::positions() {
            rapier.spawn((x, y, 0.0, 0.0, 0.0));
        }
        rapier
    }

    fn step(&mut self) {
        self.world.step();
    }

    fn poses(&self) -> [Pose; CAPS] {
        std::array::from_fn(|i| {
            let body = &self.world.bodies[self.handles[i]];
            let t = body.translation();
            Pose::new(t.x, t.y, body.rotation().angle())
        })
    }
}

fn stack_quality<S>(mut state: S, step: fn(&mut S), sample: fn(&S) -> [Pose; CAPS]) {
    let mut previous = sample(&state);
    let mut max_depth = 0.0f32;
    let mut tail_depth = 0.0f32;
    let mut tail_jitter = 0.0f32;
    for frame in 0..STEPS {
        step(&mut state);
        let current = sample(&state);
        assert!(
            current
                .iter()
                .all(|p| p.x.is_finite() && p.y.is_finite() && p.angle.is_finite())
        );
        let depth = stack::max_penetration(&current);
        max_depth = max_depth.max(depth);
        if frame >= STEPS - TAIL {
            tail_depth = tail_depth.max(depth);
            for (a, b) in previous.into_iter().zip(current) {
                tail_jitter = tail_jitter.max(a.corner_travel_bound(b));
            }
        }
        previous = current;
    }
    print!(
        "max depth {max_depth:.6} px, tail depth {tail_depth:.6} px, tail jitter {tail_jitter:.6} px; "
    );
}

fn time_steps<S>(
    make: impl Fn() -> S,
    setup: impl Fn(&mut S, usize),
    step: fn(&mut S),
    frames: usize,
    span: std::ops::Range<usize>,
) -> (f64, f64, f64) {
    const REPEATS: usize = 9;
    let mut samples = Vec::with_capacity(REPEATS * span.len());
    for repeat in 0..=REPEATS {
        let mut state = make();
        for frame in 0..frames {
            setup(&mut state, frame);
            let start = Instant::now();
            step(black_box(&mut state));
            let elapsed = start.elapsed().as_secs_f64() * 1_000_000.0;
            if repeat > 0 && span.contains(&frame) {
                samples.push(elapsed);
            }
        }
    }
    samples.sort_unstable_by(f64::total_cmp);
    let percentile = |p| samples[(samples.len() - 1) * p / 100];
    (
        samples.iter().sum::<f64>() / samples.len() as f64,
        percentile(50),
        percentile(95),
    )
}

fn stack_case<S>(
    name: &str,
    make: impl Fn() -> S,
    step: fn(&mut S),
    sample: fn(&S) -> [Pose; CAPS],
) {
    print!("{name}: ");
    stack_quality(make(), step, sample);
    let (mean, median, p95) = time_steps(&make, |_, _| {}, step, STEPS, 0..STEPS);
    let (_, _, first_p95) = time_steps(&make, |_, _| {}, step, STEPS - TAIL, 0..120);
    let (_, _, tail_p95) = time_steps(make, |_, _| {}, step, STEPS, STEPS - TAIL..STEPS);
    println!(
        "step mean/p50/p95 {mean:.3}/{median:.3}/{p95:.3} us, first 120 p95 {first_p95:.3} us, tail p95 {tail_p95:.3} us"
    );
}

fn burst_case<S>(
    name: &str,
    make: impl Fn() -> S,
    setup: impl Fn(&mut S, usize),
    step: fn(&mut S),
) {
    let (mean, median, p95) = time_steps(make, setup, step, 480, 320..480);
    println!("{name}: active 80-body step mean/p50/p95 {mean:.3}/{median:.3}/{p95:.3} us");
}

fn main() {
    let params = PhysicsParams::default();
    println!("Stationary stack: {STEPS} steps, final {TAIL} steps for jitter, no lifetime expiry");
    stack_case("legacy", legacy_stack, legacy::World::step, |w| {
        std::array::from_fn(|i| {
            let b = &w.bodies[i];
            Pose::new(b.position.x, b.position.y, b.angle)
        })
    });
    for (label, iterations) in [
        ("custom two passes, rest disabled", 0),
        ("custom", params.resting_iterations),
    ] {
        stack_case(
            label,
            || custom_stack(iterations),
            World::step,
            |w| {
                std::array::from_fn(|i| {
                    let b = &w.bodies[i];
                    Pose::new(b.position.x, b.position.y, b.angle)
                })
            },
        );
    }
    for (label, iterations) in [("rapier 4 passes", 4), ("rapier 8 passes", 8)] {
        stack_case(
            label,
            || Rapier::stack(iterations),
            Rapier::step,
            Rapier::poses,
        );
    }

    println!("Burst, steps 320 through 479 (80 caps in flight or in contact)");
    let start = Instant::now();
    let burst = scenes::Scene::Burst;
    burst_case(
        "legacy",
        legacy::scene_world,
        |world, frame| {
            if let Some((size, direction)) = burst.launch(frame) {
                world.spawn(0, size, direction, 1.0, 1.0, start + STEP * frame as u32);
            }
        },
        legacy::World::step,
    );
    burst_case(
        "custom",
        || new_custom((WIDTH, HEIGHT), scenes::CENTER, params),
        |world, frame| {
            if let Some((size, direction)) = burst.launch(frame) {
                world.spawn(
                    0,
                    size,
                    direction.into(),
                    1.0,
                    1.0,
                    PhysicsMaterial::default(),
                    start + STEP * frame as u32,
                );
            }
        },
        World::step,
    );
    let mut seed = legacy::scene_world();
    let launches: Vec<_> = (0..480)
        .map(|frame| {
            burst.launch(frame).map(|(size, direction)| {
                seed.spawn(0, size, direction, 1.0, 1.0, start + STEP * frame as u32);
                legacy::last_kinematics(&seed)
            })
        })
        .collect();
    for (label, iterations) in [("rapier 4 passes", 4), ("rapier 8 passes", 8)] {
        burst_case(
            label,
            || Rapier::new(iterations),
            |rapier, frame| {
                if let Some(init) = launches[frame] {
                    rapier.spawn(init);
                }
            },
            Rapier::step,
        );
    }
}
