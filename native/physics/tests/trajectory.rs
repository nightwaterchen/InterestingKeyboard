#[path = "support/legacy_scene.rs"]
mod legacy;
#[path = "support/scenes.rs"]
mod scenes;

use keycap_physics::{Direction, Ground, PhysicsMaterial, STEP, V, World};
use scenes::{CENTER, FLOOR, FRAMES, HEIGHT, SCENES, Scene, WIDTH};
use std::{
    env,
    fs::{self, File},
    io::{BufWriter, Write},
    time::Instant,
};

const POSITION_TOLERANCE: f32 = 0.001;
const ANGLE_TOLERANCE: f32 = 0.0001;
const WINDOWS_MSVC: bool = cfg!(all(
    target_os = "windows",
    target_arch = "x86_64",
    target_env = "msvc"
));
const CANONICAL_BUILD: bool = WINDOWS_MSVC && !cfg!(debug_assertions);

#[test]
fn default_material_replays_legacy_trajectories() {
    let baselines = [
        include_bytes!("baselines/single.bin").as_slice(),
        include_bytes!("baselines/burst.bin").as_slice(),
        include_bytes!("baselines/mixed.bin").as_slice(),
    ];
    let start = Instant::now();
    let baseline_out = env::var_os("KEYCAP_PHYSICS_MIXED_BASELINE_OUT");
    assert!(
        baseline_out.is_none() || CANONICAL_BUILD,
        "regenerate the mixed baseline on optimized MSVC x64"
    );
    let (first_contact, a, b, depth) = legacy::mixed_first_pair_contact();
    println!(
        "mixed first pair contact: frame {first_contact}, IDs {a}/{b}, input penetration {depth:.6} px"
    );
    assert_eq!((first_contact, a, b), (8, 1, 2));
    for (scene, committed) in SCENES.into_iter().zip(baselines) {
        // Use the optimized Windows capture on matching builds. In other builds both
        // solvers use the same local floating-point implementation for their comparison.
        let local;
        let baseline = if CANONICAL_BUILD {
            committed
        } else {
            local = legacy::record(scene);
            &local
        };
        assert_eq!(&baseline[..4], b"KPB1");
        assert_eq!(
            u32::from_le_bytes(baseline[4..8].try_into().unwrap()),
            FRAMES as u32
        );
        let mut input = &baseline[8..];
        let mut world = World::new(
            WIDTH,
            HEIGHT,
            V::new(CENTER.0, CENTER.1),
            vec![Ground {
                left: 0.0,
                right: WIDTH as f32,
                top: 8.0,
                floor: FLOOR,
            }],
        );
        let mut position_errors = Vec::new();
        let mut angle_errors = Vec::new();
        let mut first_difference = None;
        let mut floor_frames = 0;
        let mut old_floor_frames = 0;
        let mixed = matches!(scene, Scene::Mixed);
        let agreement_end = if mixed { first_contact } else { FRAMES };
        let mut recorded = (mixed && baseline_out.is_some()).then(|| baseline[..8].to_vec());
        let mut approved = (mixed && WINDOWS_MSVC && baseline_out.is_none()).then(|| {
            let fixture = include_bytes!("baselines/mixed-area-mass.bin");
            assert_eq!(&fixture[..8], &baseline[..8]);
            &fixture[8..]
        });
        let mut agreement_max = (0.0f32, 0.0f32);
        let mut csv = if mixed {
            env::var_os("KEYCAP_PHYSICS_COMPARE_OUT").map(|path| {
                let mut out = BufWriter::new(File::create(path).unwrap());
                writeln!(out, "frame,id,old_x,new_x,old_y,new_y,old_rad,new_rad,position_delta_px,wrapped_angle_delta_rad").unwrap();
                out
            })
        } else {
            None
        };
        for frame in 0..FRAMES {
            let now = start + STEP * frame as u32;
            if let Some((size, direction)) = scene.launch(frame) {
                world.spawn(
                    0,
                    size,
                    Direction::from(direction),
                    1.0,
                    1.0,
                    PhysicsMaterial::default(),
                    now,
                );
            }
            world.expire(now);
            world.step();
            let (count, remaining) = input.split_first().unwrap();
            input = remaining;
            assert_eq!(
                world.bodies.len(),
                *count as usize,
                "{} step {frame}",
                scene.name()
            );
            if let Some(recorded) = &mut recorded {
                recorded.push(*count);
            }
            if let Some(approved) = &mut approved {
                let (expected, rest) = approved.split_first().unwrap();
                assert_eq!(count, expected, "approved mixed body count, frame {frame}");
                *approved = rest;
            }
            for body in &world.bodies {
                let (pose, remaining) = input.split_at(13);
                input = remaining;
                assert_eq!(body.id, pose[0] as u64, "{} step {frame}", scene.name());
                let [x, y, angle] =
                    [1, 5, 9].map(|i| f32::from_le_bytes(pose[i..i + 4].try_into().unwrap()));
                let position_error = (body.position.x - x).hypot(body.position.y - y);
                let angle_error = (body.angle - angle + std::f32::consts::PI)
                    .rem_euclid(std::f32::consts::TAU)
                    - std::f32::consts::PI;
                assert!(position_error.is_finite() && angle_error.is_finite());
                let values = [body.position.x, body.position.y, body.angle];
                if let Some(recorded) = &mut recorded {
                    recorded.push(body.id as u8);
                    for value in values {
                        recorded.extend_from_slice(&value.to_le_bytes());
                    }
                }
                if let Some(approved) = &mut approved {
                    let (expected, rest) = approved.split_at(13);
                    *approved = rest;
                    assert_eq!(
                        body.id, expected[0] as u64,
                        "approved mixed ID, frame {frame}"
                    );
                    for (axis, value) in values.into_iter().enumerate() {
                        let i = 1 + 4 * axis;
                        let reference = f32::from_le_bytes(expected[i..i + 4].try_into().unwrap());
                        let tolerance = if CANONICAL_BUILD {
                            0.0
                        } else if axis == 2 {
                            ANGLE_TOLERANCE
                        } else {
                            POSITION_TOLERANCE
                        };
                        assert!(
                            (value - reference).abs() <= tolerance,
                            "approved mixed frame {frame}, ID {}, coordinate {axis}: {value} vs {reference}",
                            body.id,
                        );
                    }
                }
                if position_error > POSITION_TOLERANCE || angle_error.abs() > ANGLE_TOLERANCE {
                    first_difference.get_or_insert((frame, body.id));
                }
                if frame < agreement_end {
                    agreement_max.0 = agreement_max.0.max(position_error);
                    agreement_max.1 = agreement_max.1.max(angle_error.abs());
                    assert!(
                        position_error <= POSITION_TOLERANCE
                            && angle_error.abs() <= ANGLE_TOLERANCE,
                        "{} frame {frame}, ID {}: {position_error:.6} px and {angle_error:.6} rad",
                        scene.name(),
                        body.id,
                    );
                }
                position_errors.push(position_error);
                angle_errors.push(angle_error.abs());
                if let Some(out) = &mut csv {
                    writeln!(
                        out,
                        "{frame},{},{x},{},{y},{},{angle},{},{position_error},{angle_error}",
                        body.id, body.position.x, body.position.y, body.angle
                    )
                    .unwrap();
                }
                let extent = body.extent();
                assert!(body.position.y + extent.y <= FLOOR + 2.0);
                assert!(body.position.y - extent.y >= 6.0);
                assert!(body.position.x - extent.x >= -2.0);
                assert!(body.position.x + extent.x <= WIDTH as f32 + 2.0);
                floor_frames += usize::from(body.position.y + extent.y > FLOOR - 1.0);
                let (sin, cos) = angle.sin_cos();
                let old_bottom = y + body.width * 0.5 * sin.abs() + body.height * 0.5 * cos.abs();
                old_floor_frames += usize::from(old_bottom > FLOOR - 1.0);
            }
        }
        assert!(input.is_empty());
        if let Some(approved) = approved {
            assert!(approved.is_empty());
        }
        if let Some(recorded) = recorded {
            fs::write(baseline_out.as_ref().unwrap(), recorded).unwrap();
        }
        if let Some(out) = &mut csv {
            out.flush().unwrap();
        }
        position_errors.sort_unstable_by(f32::total_cmp);
        angle_errors.sort_unstable_by(f32::total_cmp);
        let p95 = (position_errors.len() - 1) * 95 / 100;
        let max_position = *position_errors.last().unwrap();
        let max_angle = *angle_errors.last().unwrap();
        println!(
            "{}: agreement through frame {}, maxima {:.6} px / {:.6} rad; first > tolerance {first_difference:?}; position p95/max {:.6}/{max_position:.6} px; angle p95/max {:.6}/{max_angle:.6} rad; floor poses {old_floor_frames} -> {floor_frames}",
            scene.name(),
            agreement_end - 1,
            agreement_max.0,
            agreement_max.1,
            position_errors[p95],
            angle_errors[p95],
        );
        assert!(floor_frames > 0);
    }
}
