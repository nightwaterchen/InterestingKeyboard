#![allow(dead_code)]

include!("legacy.rs");

use crate::scenes::{CENTER, FLOOR, FRAMES, HEIGHT, Scene, WIDTH};

pub fn scene_world() -> World {
    World::new(
        WIDTH,
        HEIGHT,
        V::new(CENTER.0, CENTER.1),
        vec![Ground {
            left: 0.0,
            right: WIDTH as f32,
            top: 8.0,
            floor: FLOOR,
        }],
    )
}

pub fn record(scene: Scene) -> Vec<u8> {
    let start = Instant::now();
    let mut world = scene_world();
    let mut bytes = b"KPB1".to_vec();
    bytes.extend_from_slice(&(FRAMES as u32).to_le_bytes());
    for frame in 0..FRAMES {
        let now = start + STEP * frame as u32;
        if let Some((size, direction)) = scene.launch(frame) {
            world.spawn(0, size, direction, 1.0, 1.0, now);
        }
        world.expire(now);
        world.step();
        bytes.push(world.bodies.len() as u8);
        for cap in &world.bodies {
            bytes.push(cap.id as u8);
            for v in [cap.position.x, cap.position.y, cap.angle] {
                assert!(
                    v.is_finite(),
                    "{} frame {frame}, id {}",
                    scene.name(),
                    cap.id
                );
                bytes.extend_from_slice(&v.to_le_bytes());
            }
        }
    }
    bytes
}

pub fn mixed_first_pair_contact() -> (usize, u64, u64, f32) {
    let mut world = scene_world();
    let start = Instant::now();
    for frame in 0..FRAMES {
        if let Some((size, direction)) = Scene::Mixed.launch(frame) {
            world.spawn(0, size, direction, 1.0, 1.0, start + STEP * frame as u32);
        }
        // Reconstruct poses immediately after the old integrator, before contact resolution.
        // Until the first pair contact, any earlier wall response is included in world.step().
        let dt = STEP.as_secs_f32();
        let predicted: Vec<_> = world
            .bodies
            .iter()
            .map(|body| {
                let velocity =
                    (body.velocity + V::new(0.0, body.gravity * 980.0 * dt)) * (1.0 - 0.12 * dt);
                let position = body.position + velocity * dt;
                let (s, c) = (body.angle + body.spin * (1.0 - 0.2 * dt) * dt).sin_cos();
                (body.id, position, body.half, [V::new(c, s), V::new(-s, c)])
            })
            .collect();
        for (i, &(id_a, a, half_a, axes_a)) in predicted.iter().enumerate() {
            for &(id_b, b, half_b, axes_b) in &predicted[i + 1..] {
                let radius = |axis: V, half: V, axes: [V; 2]| {
                    half.x * axis.dot(axes[0]).abs() + half.y * axis.dot(axes[1]).abs()
                };
                let depth = axes_a
                    .into_iter()
                    .chain(axes_b)
                    .map(|axis| {
                        radius(axis, half_a, axes_a) + radius(axis, half_b, axes_b)
                            - axis.dot(b - a).abs()
                    })
                    .fold(f32::INFINITY, f32::min);
                if depth > 0.0 {
                    return (frame, id_a, id_b, depth);
                }
            }
        }
        world.step();
    }
    panic!("mixed scene had no pair contact");
}

pub fn park_last(world: &mut World, x: f32, y: f32) {
    let body = world.bodies.back_mut().unwrap();
    body.position = V::new(x, y);
    body.velocity = V::default();
    body.spin = 0.0;
}

pub fn last_kinematics(world: &World) -> (f32, f32, f32, f32, f32) {
    let body = world.bodies.back().unwrap();
    (
        body.position.x,
        body.position.y,
        body.velocity.x,
        body.velocity.y,
        body.spin,
    )
}
