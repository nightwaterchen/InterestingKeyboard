//! Render through the desktop shader and actual physics in an isolated test.
//! KEYCAP_MOTION_DIR selects an output directory for 60 Hz BGRA frame streams.
use super::*;
use crate::physics::{Direction, STEP};
use serde_json::{Value, json};
use std::{f32::consts::TAU, fs::File, path::PathBuf};

#[test]
fn moving_caps_do_not_move_the_previous_frame_on_the_desktop() {
    use crate::{App, CanvasMode, window::Window};
    let profile = keycap_profile::Profile::load_in(
        std::env::temp_dir().join(format!("keycap-viewport-{}", std::process::id())),
    )
    .unwrap();
    let mut app = App::new(
        Window::test_instance(),
        profile,
        Some(CanvasMode::Bounded),
        true,
    )
    .unwrap();
    let now = Instant::now();
    let key = Key::new(65, 0x1e, false);
    app.input(key, true, now).unwrap();
    app.input(key, false, now).unwrap();
    let monitor = app.desktop.screens[0].work;
    let near = app.desktop.local(monitor.left, monitor.top);
    let end = app.desktop.local(monitor.right, monitor.bottom);
    let mut previous: Option<(i32, i32)> = None;
    let mut jumps = 0;
    let mut worst = 0;
    for frame in 0..90 {
        // Same path even if the monitor has a negative desktop origin.
        let t = frame as f32 / 89.;
        let p = near + (end - near) * (0.1 + 0.8 * t);
        app.world.bodies[0].position = p;
        app.draw(now + STEP * (2 * frame)).unwrap();
        let (host, _) = app.canvas.snapshot().unwrap();
        if let Some((x, y)) = previous {
            // Before a new frame is ready, moving the host would translate
            // every pixel of the previously presented frame as well.
            let delta = (host.left - x).abs().max((host.top - y).abs());
            worst = worst.max(delta);
            jumps += usize::from(delta != 0);
        }
        previous = Some((host.left, host.top));
    }
    eprintln!("90 帧中旧帧原点移动 {jumps} 次，最大位移 {worst} 像素");
    assert_eq!(jumps, 0);
}

#[test]
fn rolling_jelly_keeps_its_mold_and_recovers_after_contact() {
    let start = Instant::now();
    let raw = json!({"material":"custom","base_material":"special","special_kind":"jelly"});
    let style = KeycapStyle::from(&raw);
    let mut world = World::new(900, 1400, V::new(440., 1140.), vec![]);
    world.spawn(
        0,
        (180, 120),
        Direction::Down,
        1.,
        0.,
        style.material.physics(),
        start,
    );
    let mut roll = Roll::new(&world.bodies[0]);
    let (mut low, mut high) = (1f32, 1f32);
    for _ in 0..220 {
        world.step();
        let body = &world.bodies[0];
        roll.follow(body, start);
        let finish = Finish::new(&style);
        roll.seat(&world, body, finish, start);
        let pose = roll.constants(body, finish, start, 0, [900, 1400], None);
        let support = gpu::silhouette(
            finish,
            [body.width, body.height],
            roll.rows,
            pose[7],
            [0.; 2],
            [0., -1.],
        );
        assert_eq!(support.reach, support.bounds[3]);
        let floor = body.position.y + roll.shift.y + support.bounds[3];
        assert!(floor <= 1400.001);
        if body.position.y + body.extent().y >= 1399.999 {
            assert!((floor - 1400.).abs() < 0.001);
            assert!(pose[8][3] > 0. && (pose[8][1] + 1.).abs() < 0.001);
        }
        assert_eq!(
            pose[5][0..2],
            [0.5, 0.],
            "impact changed the mold or ink coordinates"
        );
        low = low.min(pose[7][1]);
        high = high.max(pose[7][1]);
    }
    assert!(low < 0.88 && high > 1.005, "min={low}, max={high}");
    assert!(!world.bodies.is_empty());
    assert_eq!(world.bodies[0].deformation_scale().y, 1.);
    eprintln!("果冻碰撞的纵向比例 {low:.3} 至 {high:.3}，已归位");
}

fn sprite(device: &ID3D11Device, raw: &Value, legend: &str, unit: u32) -> Sprite {
    let style = KeycapStyle::from(raw);
    let mut pixels =
        gpu::ink_pixels(&style, legend, [unit; 2], &keycap_profile::user_dir());
    Sprite {
        appearance: None,
        face: gpu::face_texture(device, [unit; 2], &mut pixels, &style, legend, &keycap_profile::user_dir()).unwrap(),
        finish: Finish::new(&style),
    }
}

#[test]
#[ignore = "导出桌面 3D 旋转与果冻落地逐帧画面"]
fn desktop_motion() {
    let dir = PathBuf::from(std::env::var_os("KEYCAP_MOTION_DIR").unwrap());
    std::fs::create_dir_all(&dir).unwrap();
    let device = gpu::device().unwrap();
    let mut gpu = Gpu::new(&device).unwrap();
    let catalog: Value = serde_json::from_str(include_str!(
        "../../../profile/data/keycap_catalog.json"
    ))
    .unwrap();
    let ids = [
        "opaque_white",
        "frosted_blue",
        "ice_blue",
        "metal_brass",
        "ceramic_jade",
        "wood_walnut",
        "special_jelly",
        "special_yarn",
        "special_lace",
    ];
    let styles = ids.map(|id| {
        catalog["styles"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["id"] == id)
            .unwrap()
    });
    let sprites = styles.map(|raw| sprite(&device, raw, "K", 268));
    let preview = std::env::var_os("KEYCAP_MOTION_STILLS").is_some();
    let size = [1200, 1080];
    let reader = gpu::Readback::new(&device, size).unwrap();
    let mut file = File::create(dir.join("rotation.bgra")).unwrap();
    for frame in 0..240 {
        if preview && ![0, 33, 70, 116].contains(&frame) {
            continue;
        }
        let t = frame as f32 * TAU / 240.;
        let rows = orientation(-0.29 - t, 0.29 + 0.73 * t.sin(), 0.16 * (2. * t).sin());
        let caps = sprites
            .iter()
            .enumerate()
            .map(|(i, s)| DrawCap {
                constants: constants(
                    V::new(200. + (i % 3) as f32 * 400., 180. + (i / 3) as f32 * 360.),
                    V::new(252., 252.),
                    rows,
                    s.finish,
                    1.,
                    i,
                    size,
                    None,
                ),
                face: &s.face,
                flat: s.finish.flat,
            })
            .collect::<Vec<_>>();
        file.write_all(&reader.capture(&mut gpu, &caps).unwrap())
            .unwrap();
    }
    let size = [960, 640];
    let reader = gpu::Readback::new(&device, size).unwrap();
    let mut file = File::create(dir.join("collision.bgra")).unwrap();
    // Same drop height, launch direction, floor, size and gravity for both samples.
    let now = Instant::now();
    let mut world = World::new(size[0] as i32, size[1] as i32, V::new(0., 0.), vec![]);
    for (i, index) in [0, 6].into_iter().enumerate() {
        world.spawn(
            index as u64,
            (208, 208),
            Direction::Down,
            0.28,
            1.,
            KeycapStyle::from(styles[index]).material.physics(),
            now,
        );
        world.bodies[i].position = V::new(234. + i as f32 * 484., 154.);
    }
    let mut rolls = world.bodies.iter().map(Roll::new).collect::<Vec<_>>();
    let mut min = 1f32;
    for frame in 0..150 {
        for _ in 0..2 {
            world.step();
        }
        let caps = world
            .bodies
            .iter()
            .zip(&mut rolls)
            .enumerate()
            .map(|(i, (body, roll))| {
                roll.follow(body, now + STEP * (frame + 1) * 2);
                let s = &sprites[body.sprite as usize];
                roll.seat(&world, body, s.finish, now + STEP * (frame + 1) * 2);
                let constants =
                    roll.constants(body, s.finish, now + STEP * (frame + 1) * 2, i, size, None);
                if i == 0 {
                    assert_eq!(&constants[7][0..2], &[1., 1.]);
                } else {
                    min = min.min(constants[7][1]);
                }
                DrawCap {
                    constants,
                    face: &s.face,
                    flat: s.finish.flat,
                }
            })
            .collect::<Vec<_>>();
        if !preview || [0, 27, 33, 36, 41, 50, 70, 140].contains(&frame) {
            file.write_all(&reader.capture(&mut gpu, &caps).unwrap())
                .unwrap();
        }
    }
    assert!(min < 0.88);
    eprintln!("两颗键帽落地，果冻最短 {:.1}%", min * 100.);
    if let Ok(profile) = keycap_profile::Profile::load()
        && let Some(style) = profile.style("full_104", "A")
    {
        let s = sprite(&device, &style, "A", 168);
        let size = [840, 200];
        let caps = (0..5)
            .map(|i| DrawCap {
                constants: constants(
                    V::new(84. + 168. * i as f32, 100.),
                    V::new(118., 118.),
                    orientation(-0.19 - 0.66 * i as f32, 0.08 + 0.13 * i as f32, 0.0),
                    s.finish,
                    1.,
                    i,
                    size,
                    None,
                ),
                face: &s.face,
                flat: s.finish.flat,
            })
            .collect::<Vec<_>>();
        std::fs::write(
            dir.join("current.bgra"),
            gpu::capture(&device, size, &caps).unwrap(),
        )
        .unwrap();
    }
}

#[test]
fn offscreen_culling_preserves_every_edge_pixel_including_textiles_and_long_keys() {
    let device = gpu::device().unwrap();
    let mut gpu = Gpu::new(&device).unwrap();
    let size = [360, 240];
    let read = gpu::Readback::new(&device, size).unwrap();
    let catalog: Value = serde_json::from_str(include_str!(
        "../../../profile/data/keycap_catalog.json"
    ))
    .unwrap();
    let now = Instant::now();
    let mut world = World::new(1600, 1200, V::default(), vec![]);
    let mut sprites = Vec::new();
    for (id, w, h) in [
        ("special_yarn", 108, 108),
        ("special_lace", 108, 216),
        ("special_jelly", 108, 108),
        ("opaque_white", 675, 108),
    ] {
        let raw = catalog["styles"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["id"] == id)
            .unwrap();
        world.spawn(
            sprites.len() as u64,
            (w, h),
            Direction::Up,
            1.,
            1.,
            KeycapStyle::from(raw).material.physics(),
            now,
        );
        sprites.push(sprite(&device, raw, "K", 128));
    }
    let mut rolls = world.bodies.iter().map(Roll::new).collect::<Vec<_>>();
    let mut omitted = 0;
    for frame in 0..32 {
        let scale = if frame < 16 { 1. } else { 0.5 };
        let offset = V::new(-137., -28.);
        let proj = Some(Projection {
            rect: Default::default(),
            scale,
            offset,
        });
        let mut full = vec![];
        let mut visible = vec![];
        for (i, ((body, s), roll)) in world
            .bodies
            .iter()
            .zip(&sprites)
            .zip(&mut rolls)
            .enumerate()
        {
            let d = 24. * (frame % 16) as f32;
            let p = [
                V::new(0., 80.),
                V::new(320., 244.),
                V::new(359., 50.),
                V::new(10., 190.),
            ][i];
            let outward = [
                V::new(-1., 0.),
                V::new(0., 1.),
                V::new(1., 0.),
                V::new(0., -4.),
            ][i];
            roll.position = (p + outward * d - offset) * (1. / scale);
            roll.rows = orientation(0.13 * frame as f32, 0.31, -0.19);
            roll.shift = V::new(12., 4.);
            full.push(s.flying(body, roll, now, i, size, proj));
            if roll.in_view(body, scale, offset, size) {
                visible.push(s.flying(body, roll, now, i, size, proj));
            } else {
                omitted += 1;
            }
        }
        let a = read.capture(&mut gpu, &full).unwrap();
        let b = read.capture(&mut gpu, &visible).unwrap();
        assert!(a == b, "changed pixels at frame {frame}");
    }
    assert!(omitted > 40);
    eprintln!("屏外省去 {omitted}/128 颗绘制，32 帧逐像素一致");
}

#[test]
#[ignore = "导出三种特殊材质碰撞，使用正式物理与着色器"]
fn textile_motion() {
    export_textiles(false);
}

#[test]
#[ignore = "同一高度释放，固定观察角度以量取受压厚度和连续弹高"]
fn textile_drop() {
    export_textiles(true);
}

fn export_textiles(fixed_view: bool) {
    let dir = PathBuf::from(std::env::var_os("KEYCAP_MOTION_DIR").unwrap());
    std::fs::create_dir_all(&dir).unwrap();
    let device = gpu::device().unwrap();
    let mut gpu = Gpu::new(&device).unwrap();
    let catalog: Value = serde_json::from_str(include_str!(
        "../../../profile/data/keycap_catalog.json"
    ))
    .unwrap();
    let styles = [
        "special_jelly",
        "special_yarn",
        "special_lace",
        "opaque_black",
    ]
    .map(|id| {
        catalog["styles"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["id"] == id)
            .unwrap()
    });
    let sprites = styles.map(|raw| sprite(&device, raw, "K", 240));
    let size = [1440, 620];
    let reader = gpu::Readback::new(&device, size).unwrap();
    let name = if fixed_view { "drop" } else { "textile" };
    let mut file = File::create(dir.join(format!("{name}.bgra"))).unwrap();
    let start = Instant::now();
    let mut worlds = [0, 1, 2].map(|i| {
        let mut params = crate::physics::PhysicsParams::default();
        if fixed_view {
            params.launch_spin = 0.;
        }
        let mut world = World::with_params(480, 620, V::new(240., 126.), vec![], params);
        for (k, at, force) in [(3, 537., 0.), (i, 132., 0.48)] {
            if fixed_view && k == 3 {
                continue;
            }
            world.spawn(
                k as u64,
                (164, 164),
                Direction::Down,
                if fixed_view { 0. } else { force },
                1.,
                KeycapStyle::from(styles[k]).material.physics(),
                start,
            );
            world.bodies.back_mut().unwrap().position = V::new(240., at);
        }
        world
    });
    let mut rolls = worlds
        .iter()
        .flat_map(|world| world.bodies.iter().map(Roll::new))
        .collect::<Vec<_>>();
    let mut metrics = File::create(dir.join(format!("{name}.csv"))).unwrap();
    writeln!(metrics, "frame,kind,x,y,sx,sy,air").unwrap();
    for frame in 0..210 {
        let mut caps = Vec::with_capacity(6);
        let now = start + STEP * (frame + 1) * 2;
        for (i, world) in worlds.iter_mut().enumerate() {
            world.step();
            world.step();
            let proj = Projection {
                rect: Default::default(),
                scale: 1.,
                offset: V::new(480. * i as f32, 0.),
            };
            for (j, body) in world.bodies.iter().enumerate() {
                let index = i * world.bodies.len() + j;
                let roll = &mut rolls[index];
                roll.follow(body, now);
                if fixed_view {
                    // Use the production mold, text, deformation and contact shadow,
                    // with a fixed camera to remove perspective from the measurement.
                    roll.rows = orientation(-0.52, 0., 0.);
                }
                let s = &sprites[body.sprite as usize];
                roll.seat(world, body, s.finish, now);
                if fixed_view || j == 1 {
                    let d = body.deformation_scale();
                    writeln!(
                        metrics,
                        "{frame},{i},{:.2},{:.2},{:.3},{:.3},{:.3}",
                        body.position.x, body.position.y, d.x, d.y, body.airflow
                    )
                    .unwrap();
                }
                caps.push(s.flying(body, roll, now, index, size, Some(proj)));
            }
        }
        file.write_all(&reader.capture(&mut gpu, &caps).unwrap())
            .unwrap();
    }
}

#[test]
#[ignore = "关闭拦截，三种软帽落到任务栏坐姿桌宠；导出原生帧与位置"]
fn textile_pet() {
    use crate::{App, CanvasMode, physics::Direction, window::Window};
    let dir = PathBuf::from(std::env::var_os("KEYCAP_MOTION_DIR").unwrap());
    std::fs::create_dir_all(&dir).unwrap();
    let mut profile = keycap_profile::Profile::load_in(dir.join("sample")).unwrap();
    profile.data["overlay_floating"] = json!("pet");
    profile.data["overlay_pet_edge"] = json!("bottom");
    profile.data["keycap_effect_auto_enabled"] = json!(false);
    profile.data["taskbar_intercept_mode"] = json!("off");
    profile.data["keycap_ui_scale"] = json!(1.);
    profile.data["hud_scale"] = json!(1.);
    let styles = ["special_jelly", "special_yarn", "special_lace"];
    for (name, style) in ["A", "B", "C"].into_iter().zip(styles) {
        profile.assign("full_104", name, style);
    }
    let mut app = App::new(
        Window::test_instance(),
        profile,
        Some(CanvasMode::Bounded),
        true,
    )
    .unwrap();
    let size = [480, 620];
    let read = gpu::Readback::new(&app.renderer.device, size).unwrap();
    let mut gpu = Gpu::new(&app.renderer.device).unwrap();
    let mut events = File::create(dir.join("pet.csv")).unwrap();
    writeln!(events, "frame,kind,x,y,sx,sy,air,gap,shift").unwrap();
    for (i, name) in styles.into_iter().enumerate() {
        let mut output = File::create(dir.join(format!("{name}.bgra"))).unwrap();
        let start = Instant::now();
        app.world.bodies.clear();
        app.hud.pet.as_mut().unwrap().place(pet::Dock::Bottom);
        app.update_hud(false, start).unwrap();
        let center = app.world.hud_center;
        let crop = V::new(center.x.round() - 240., center.y.round() - 440.);
        let projection = Some(Projection {
            rect: Default::default(),
            scale: 1.,
            offset: crop * (-1.),
        });
        let cap = app.resolve_cap(Key::new(65 + i as u32, 0, false)).unwrap();
        app.world.spawn(
            cap.sprite,
            cap.size,
            Direction::Down,
            0.,
            1.,
            cap.material.physics(),
            start,
        );
        app.world.bodies[0].position = center + V::new(0., -358.);
        assert!(
            !app.world.walls
                && app.world.bodies[0].material_kind() != keycap_spec::SpecialKind::Other
        );
        for frame in 0..180 {
            let now = start + STEP * (frame + 1) * 2;
            app.world.step();
            app.world.step();
            app.advance_pet(now).unwrap();
            let motion = app.hud.pet.as_ref().unwrap();
            let view = View::new(motion.drawn_pose(), false, app.renderer.last, 1.);
            let (dx, dy) = view.offset();
            let p = app
                .desktop
                .local(app.hud.rect.left + dx, app.hud.rect.top + dy)
                - crop;
            let renderer = &mut app.renderer;
            renderer.phase = 1.;
            renderer.prepare(&app.world, now);
            let b = &app.world.bodies[0];
            let roll = &renderer.roll[0].1;
            let sprite = &renderer.textures[&b.sprite];
            let mut pixels = read
                .capture(
                    &mut gpu,
                    &[sprite.flying(b, roll, now, 0, size, projection)],
                )
                .unwrap();
            let d = b.deformation_scale();
            let gap = app
                .world
                .pet_for(b)
                .and_then(|(parts, _)| b.pet_contact(parts, b.position, 100.))
                .map_or(999., |v| v.gap);
            writeln!(
                events,
                "{frame},{i},{:.2},{:.2},{:.3},{:.3},{:.3},{gap:.3},{:.3}",
                roll.position.x + roll.shift.x - crop.x,
                roll.position.y + roll.shift.y - crop.y,
                d.x,
                d.y,
                b.airflow,
                roll.shift.y
            )
            .unwrap();
            let pet = renderer.pet_frame(view).unwrap();
            for (row, line) in pet.data.chunks_exact(pet.width as usize).enumerate() {
                let y = p.y as i32 + row as i32;
                if !(0..620).contains(&y) {
                    continue;
                }
                for (col, px) in line.iter().enumerate() {
                    let x = p.x as i32 + col as i32;
                    if !(0..480).contains(&x) {
                        continue;
                    }
                    let index = ((y * 480 + x) * 4) as usize;
                    let a = 255 - u16::from(pixels[index + 3]);
                    for (c, channel) in px.to_le_bytes().iter().enumerate() {
                        pixels[index + c] = pixels[index + c]
                            .saturating_add(((a * u16::from(*channel) + 127) / 255) as u8);
                    }
                }
            }
            output.write_all(&pixels).unwrap();
        }
    }
}

#[test]
fn interpolated_soft_caps_fit_their_projected_redraw_bounds() {
    let device = gpu::device().unwrap();
    let mut gpu = Gpu::new(&device).unwrap();
    let size = [768, 640];
    let read = gpu::Readback::new(&device, size).unwrap();
    let center = V::new(384., 320.);
    let mut frames = 0;
    let (mut old_area, mut used_area, mut flight_area) = (0f32, 0f32, 0f32);
    for kind in ["jelly", "yarn", "lace"] {
        let raw = json!({"material":"special","special_kind":kind});
        let s = sprite(&device, &raw, "K", 128);
        let material = KeycapStyle::from(&raw).material.physics();
        for (w, h) in [(108, 108), (270, 108), (108, 216), (475, 76)] {
            let mut world = World::new(2000, 1200, V::default(), vec![]);
            let start = Instant::now();
            world.spawn(0, (w, h), Direction::Down, 1., 1., material, start);
            world.bodies[0].position = V::new(1000., 1197. - h as f32 * 0.5);
            let mut roll = Roll::new(&world.bodies[0]);
            let mut prev = V::new(1., 1.);
            let mut step = 0;
            for frame in 1..=64 {
                while step < frame * 3 / 4 {
                    prev = world.bodies[0].deformation_scale();
                    world.step();
                    step += 1;
                }
                let now = start + std::time::Duration::from_micros(frame * 6250);
                let b = &world.bodies[0];
                let phase = (frame * 3 % 4) as f32 * 0.25;
                roll.interpolate(b, now, phase);
                roll.seat(&world, b, s.finish, now);
                assert_eq!(roll.strain, prev + (b.deformation_scale() - prev) * phase);
                if frame % 3 != 0 {
                    continue;
                }
                let projection = Projection {
                    rect: Default::default(),
                    scale: 1.,
                    offset: center - roll.position,
                };
                let pixels = read
                    .capture(
                        &mut gpu,
                        &[s.flying(b, &roll, now, 0, size, Some(projection))],
                    )
                    .unwrap();
                let e = roll.extent(b);
                roll.outline = None;
                let airborne = roll.extent(b);
                if roll.strain.x.min(roll.strain.y) < 0.75 {
                    // Compare both paths against the former isotropic margin.
                    let d = roll.strain;
                    let outline = |[x, y, z]: [f32; 3]| {
                        x.abs() * b.width * 0.5
                            + y.abs() * b.height * 0.5
                            + z.abs() * b.width.min(b.height) * 0.24
                    };
                    let (x, y) = (outline(roll.rows[0]), outline(roll.rows[1]));
                    let extra = (x + y) * (d.x - 1.).abs().max((d.y - 1.).abs()) * 1.24;
                    let margin = if kind == "yarn" {
                        b.width.min(b.height) * 0.22
                    } else {
                        0.
                    };
                    old_area += (x + extra + margin + roll.shift.x.abs())
                        * (y + extra + margin + roll.shift.y.abs());
                    used_area += e.x * e.y;
                    flight_area += airborne.x * airborne.y;
                }
                for (i, p) in pixels.as_chunks::<4>().0.iter().enumerate() {
                    if p[3] == 0 {
                        continue;
                    }
                    let x = (i % 768) as f32 + 0.5 - center.x;
                    let y = (i / 768) as f32 + 0.5 - center.y;
                    assert!(
                        x.abs() <= e.x.min(airborne.x) + 1. && y.abs() <= e.y.min(airborne.y) + 1.,
                        "{kind} {w}x{h} frame {frame} at ({x},{y}) outside {e:?} or {airborne:?}"
                    );
                }
                frames += 1;
            }
        }
    }
    eprintln!(
        "软帽 160 Hz 插帧，{frames} 张渲染逐像素检查，受压时重绘包围面积相对原估算，接触 {:.1}%，空中 {:.1}%",
        used_area / old_area * 100.,
        flight_area / old_area * 100.
    );
    assert!(used_area < old_area * 0.60 && flight_area < old_area * 0.60);
}

#[test]
fn a_new_neighbour_does_not_snap_an_edge_on_lace_cap_to_its_outline() {
    let raw = json!({"material":"special","special_kind":"lace"});
    let style = KeycapStyle::from(&raw);
    let finish = Finish::new(&style);
    let mut world = World::new(800, 600, V::default(), vec![]);
    world.walls = false;
    let now = Instant::now();
    let start = now + pet::BARE;
    for (t, y) in [(now, 300.), (start, 408.)] {
        world.spawn(
            0,
            (108, 108),
            Direction::Up,
            1.,
            1.,
            style.material.physics(),
            t,
        );
        world.bodies.back_mut().unwrap().position = V::new(400., y);
    }
    let b = &world.bodies[0];
    let mut roll = Roll::new(b);
    roll.rows = orientation(std::f32::consts::FRAC_PI_2, 0., 0.);
    roll.seat(&world, b, finish, start);
    assert_eq!(roll.shift, V::default());
    let mut last = 0.;
    for tick in 1..=18 {
        roll.seat(&world, b, finish, start + STEP * tick);
        assert!((roll.shift.y - last).abs() < 4.);
        last = roll.shift.y;
    }
    // Still align the two shells once the new cap has lifted off.
    assert!(last.abs() > 15.);
}
