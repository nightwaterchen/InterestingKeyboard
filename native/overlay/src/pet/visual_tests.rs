use super::*;
use serde_json::json;
use std::{f32::consts::PI, path::Path, time::Duration};

#[test]
fn pet_mesh_and_caps_share_a_transparent_target() {
    use crate::pet::{Motion, Mounted, Pose};
    let device = gpu::device().unwrap();
    let mut gpu = Gpu::new(&device).unwrap();
    let mut pet = pet::PetGpu::new(&device).unwrap();
    let dir = std::env::var_os("KEYCAP_PET_TEST_DIR");
    let scale = if dir.is_some() { 4.0 } else { 1.0 };
    let mut hanging = Motion::new(std::time::Instant::now());
    hanging.hang_left = true;
    hanging.place(pet::Dock::Top);
    for (index, (name, pose, bare, key, w, h)) in [
        ("idle", Pose::default(), false, "", 108, 108),
        (
            "pressed",
            Pose {
                press: 1.,
                ..Pose::default()
            },
            false,
            "",
            108,
            108,
        ),
        (
            "pressedk",
            Pose {
                press: 1.,
                ..Pose::default()
            },
            false,
            "K",
            108,
            108,
        ),
        ("bare", Pose::default(), true, "", 108, 108),
        (
            "front",
            Pose {
                yaw: 0.,
                ..Pose::default()
            },
            false,
            "",
            108,
            108,
        ),
        (
            "side",
            Pose {
                yaw: -PI * 0.5,
                ..Pose::default()
            },
            false,
            "",
            108,
            108,
        ),
        (
            "back",
            Pose {
                yaw: PI,
                ..Pose::default()
            },
            false,
            "",
            108,
            108,
        ),
        ("wave", Motion::sample(1, 0.4), false, "", 108, 108),
        ("key", Pose::default(), false, "A", 108, 108),
        ("flat", Pose::default(), false, "Q", 108, 108),
        ("glass", Pose::default(), false, "S", 108, 108),
        ("space", Pose::default(), false, "Space", 675, 108),
        (
            "space-turned",
            Motion::sample(3, 0.48),
            false,
            "Space",
            675,
            108,
        ),
        ("enter", Pose::default(), false, "Enter", 108, 221),
        (
            "enter-turned",
            Motion::sample(3, 0.48),
            false,
            "Enter",
            108,
            221,
        ),
        ("idle-again", Pose::default(), false, "", 108, 108),
        ("left", pet::Dock::Left.rest(), false, "", 108, 108),
        ("right", pet::Dock::Right.rest(), false, "R", 108, 108),
        ("ceiling", pet::Dock::Top.rest(), false, "U", 108, 108),
        ("ceiling-left", hanging.pose, false, "U", 108, 108),
        ("seat", pet::Dock::Bottom.rest(), false, "", 108, 108),
        (
            "seat-right",
            Pose {
                yaw: -pet::Dock::Bottom.rest().yaw,
                ..pet::Dock::Bottom.rest()
            },
            false,
            "",
            108,
            108,
        ),
        ("seatkey", pet::Dock::Bottom.rest(), false, "S", 108, 108),
        (
            "leftspace",
            pet::Dock::Left.rest(),
            false,
            "Space",
            675,
            108,
        ),
        ("seattall", pet::Dock::Bottom.rest(), false, "N", 108, 221),
        (
            "turnlong",
            Pose {
                roll: 0.74,
                ..pet::Dock::Left.rest()
            },
            false,
            "Space",
            675,
            108,
        ),
        (
            "reach",
            Pose {
                grip: [0.90; 2],
                roll: -1.29,
                ..pet::Dock::Left.rest()
            },
            false,
            "",
            108,
            108,
        ),
        ("hop", Motion::sample(4, 0.35), false, "", 108, 108),
        ("feet", Motion::sample(5, 0.35), false, "", 108, 108),
    ]
    .into_iter()
    .enumerate()
    {
        let mut value = keycap_profile::default_cap_style(key);
        if name == "flat" {
            value["profile"] = json!("flat");
        }
        if name == "glass" {
            value = json!({"material":"ice","color":"#60cdeb","body_alpha":0.36,"text_color":"#064269"});
        }
        let style = KeycapStyle::from(&value);
        let info = (!key.is_empty()).then_some(Mounted {
            sprite: index as u64,
            size: (w, h),
            material: style.material,
            flat: name == "flat",
        });
        let view = View::new(pose, bare, info, scale);
        let sprite = info.map(|_| {
            let mut pixels =
                keycap_appearance::render_typed(&style, key, w, h, Path::new(".")).unwrap();
            let finish = Finish::new(&style);
            let face = gpu::face_texture(&device, [w, h], &mut pixels, &style, key, Path::new(".")).unwrap();
            Sprite {
                finish,
                face,
                appearance: None,
            }
        });
        let pixels = pet
            .render(
                &device,
                &mut gpu,
                view,
                sprite.as_ref().map(|s| s.mounted(view)),
            )
            .unwrap();
        let w = pixels.width as usize;
        let h = pixels.height as usize;
        if let Some(path) = &dir {
            let bytes: Vec<u8> = pixels.data.iter().flat_map(|p| p.to_le_bytes()).collect();
            std::fs::write(Path::new(path).join(format!("{name}-{w}x{h}.bgra")), bytes).unwrap();
        }
        let colored = pixels.data.iter().filter(|&&p| p >> 24 > 64).count();
        assert!(
            colored > (3200. * scale * scale) as usize,
            "{name} area {colored}"
        );
        for (i, p) in pixels.data.iter().enumerate() {
            let [b, g, r, a] = p.to_le_bytes();
            assert!(b <= a && g <= a && r <= a, "{name} not premultiplied");
            if matches!(name, "flat" | "space" | "space-turned") && i / w < view.center.y as usize {
                assert!(
                    !(r > 170 && g > 95 && b < 75),
                    "{name} exposed switch through cap"
                );
            }
            if i % w == 0 || i % w == w - 1 || i < w || i >= w * (h - 1) {
                assert_eq!(a, 0, "{name} clipped at {},{}", i % w, i / w);
            }
        }
    }
    if scale == 1.0 {
        assert_eq!(pet.hits, 1);
    }
    assert!(pet.cache_pixels() * 4 <= 4 * 1024 * 1024);
}

#[test]
fn pet_cache_respects_budget_and_keeps_held_key_across_texture_eviction() {
    use crate::{pet::Pose, window::Window};
    use windows_sys::Win32::Foundation::RECT;
    let window = Window::new(Window::test_instance(), RECT::default(), true).unwrap();
    let mut renderer = Renderer::new(window.0, 800, 600, false).unwrap();
    let world = World::new(800, 600, V::default(), vec![]);
    let mut keys = Keys::default();
    let value = keycap_profile::default_cap_style("A");
    let style = KeycapStyle::from(&value);
    let ctrl = Key::new(0xa2, 29, false);
    let held = renderer
        .sprite(&world, &keys, ctrl, "Ctrl", (80, 64), &style)
        .unwrap();
    keys.press(ctrl, "Ctrl".into());
    keys.mount(held);
    for bare in [false, true] {
        renderer
            .pet_frame(View::new(Pose::default(), bare, None, 1.45))
            .unwrap();
    }
    for n in 0..265 {
        let size = if n % 11 == 0 { (400, 64) } else { (64, 64) };
        let cap = renderer
            .sprite(
                &world,
                &keys,
                Key::new(65, 0, false),
                &n.to_string(),
                size,
                &style,
            )
            .unwrap();
        let view = View::new(Pose::default(), false, Some(cap), 1.45);
        let frame = renderer.pet_frame(view).unwrap();
        assert_eq!([frame.width, frame.height], view.size);
        assert!(renderer.pet.as_ref().unwrap().cache_pixels() * 4 <= 4 * 1024 * 1024);
    }
    assert!(renderer.textures.len() < 20);
    assert!(renderer.textures.contains_key(&held.sprite));
    for bare in [false, true] {
        renderer
            .pet_frame(View::new(Pose::default(), bare, None, 1.45))
            .unwrap();
    }
    assert_eq!(renderer.pet.as_ref().unwrap().hits, 2);
    renderer.invalidate_sprites(&world, &keys);
    assert_eq!(renderer.textures.len(), 1);
    for scale in [1.45, 0.65, 0.70, 1., 1.45] {
        let view = View::new(Pose::default(), false, keys.mounted(), scale);
        assert!(!view.expanded);
        let long = pet::Mounted {
            size: (400, 64),
            ..held
        };
        assert!(View::new(Pose::default(), false, Some(long), scale).expanded);
        let pixels = renderer.pet_frame(view).unwrap();
        assert_eq!([pixels.width, pixels.height], view.size);
    }
    renderer.release_pet();
    assert!(renderer.pet.is_none() && renderer.gpu.is_none());
}

#[test]
fn flight_matches_the_worn_cap_in_both_canvas_modes() {
    use crate::physics::Direction;
    use keycap_spec::{BaseMaterial, Material};
    let now = Instant::now();
    let mut world = World::new(3840, 2160, V::new(550., 430.), vec![]);
    let material = Material::Standard(BaseMaterial::Opaque);
    for (w, h) in [(108, 108), (675, 108), (108, 221)] {
        for scale in [1., 0.499537] {
            world.spawn(1, (w, h), Direction::Up, 1., 1., material.physics(), now);
            let body = world.bodies.back().unwrap();
            let mut roll = Roll::new(body);
            let mut normal = Roll::new(body);
            let yaw = pet::Motion::sample(1, 0.45).yaw;
            let unit = pet::UNIT * 0.56;
            roll.start = Some(Takeoff {
                at: now,
                roll: 0.,
                yaw,
                scale: unit / (scale * w.min(h) as f32),
            });
            roll.follow(body, now);
            for (actual, wanted) in roll
                .rows
                .into_iter()
                .flatten()
                .zip(pet::crown_rows(yaw).into_iter().flatten())
            {
                assert!((actual - wanted).abs() < 1e-5);
            }
            assert!((roll.scale * w.min(h) as f32 * scale - unit).abs() < 1e-4);
            let later = now + Duration::from_millis(160);
            roll.follow(body, later);
            normal.follow(body, later);
            assert_eq!(roll.rows, normal.rows);
            assert_eq!(roll.scale, 1.);
        }
    }
}

// Optional deterministic preview, using the same input, pose, mesh, projection,
// flight and material code as the native desktop. No keyboard hooks or screen capture.
#[test]
#[ignore = "指定 KEYCAP_PET_MOVIE 后导出 1280 × 1040、30 帧的 BGRA 预览"]
fn export_pet_motion() {
    use crate::{App, CanvasMode, window::Window};
    use keycap_profile::Profile;
    use std::{fs::File, io::BufWriter};
    use windows_sys::Win32::Foundation::POINT;

    let path = std::env::var_os("KEYCAP_PET_MOVIE").unwrap();
    let mut movie = BufWriter::new(File::create(path).unwrap());
    // The default fixture is safe to publish. An explicit private sample is
    // read only. Neither path writes any changes back to the profile.
    let mut profile = if let Some(sample) = std::env::var_os("KEYCAP_USER_DIR") {
        Profile::load_in(sample).unwrap()
    } else {
        let empty = std::env::temp_dir().join(format!("keycap-pet-replay-{}", std::process::id()));
        let mut fixture = Profile::load_in(empty).unwrap();
        fixture.set_custom_style(
            "full_104",
            "aqua",
            json!({"color":"#7fc9c7","material":"opaque","text_color":"#143e43"}),
        );
        fixture.assign("full_104", "K", "aqua");
        fixture
    };
    profile.data["overlay_floating"] = json!("pet");
    profile.data["keycap_ui_scale"] = json!(1.35);
    profile.data["keycap_launch_force_scale"] = json!(0.72);
    profile.data["taskbar_intercept_mode"] = json!("off");
    let mut app = App::new(
        Window::test_instance(),
        profile,
        Some(CanvasMode::Bounded),
        true,
    )
    .unwrap();
    let work = app.desktop.screens[app.hud.screen].work;
    let anchor = POINT {
        x: (work.left + work.right) / 2 - 100,
        y: (work.top + work.bottom) / 2,
    };
    app.hud.anchor = Some(anchor);
    let motion = app.hud.pet.as_mut().unwrap();
    // Start just before the wave, after the first idle interval.
    let first_end = motion.deadline() + Duration::from_millis(1850);
    motion.advance(first_end);
    let start = motion.deadline() - Duration::from_millis(550);
    app.update_hud(false, start).unwrap();
    const W: usize = 1280;
    const H: usize = 1040;
    let left = app.hud.rect.left - 240;
    let top = app.hud.rect.top - 248;
    let crop = app.desktop.local(left, top);
    let projection = Projection {
        rect: Default::default(),
        scale: 2.,
        offset: crop * (-2.),
    };
    let k = Key::new(b'K' as u32, 0, false);
    let enter = Key::new(13, 0, false);
    let over = |dst: &mut [u8], src: [u8; 4]| {
        for j in 0..3 {
            dst[j] = src[j]
                .saturating_add(((u16::from(dst[j]) * u16::from(255 - src[3]) + 127) / 255) as u8);
        }
    };
    for frame in 0..196 {
        let now = start + Duration::from_secs_f64(frame as f64 / 30.);
        for _ in 0..4 {
            app.world.step();
        }
        let motion = app.hud.pet.as_mut().unwrap();
        if now >= motion.deadline() {
            motion.advance(now);
        }
        match frame {
            32 => app.input(k, true, now).unwrap(),
            55 => app.input(k, false, now).unwrap(),
            109 => app.input(enter, true, now).unwrap(),
            131 => app.input(enter, false, now).unwrap(),
            _ => (),
        }
        let motion = app.hud.pet.as_ref().unwrap();
        let view = View::new(
            motion.drawn_pose(),
            motion.bare_until.is_some(),
            app.keys.mounted().or(app.renderer.last),
            2. * app.launch_settings.scale,
        );
        let mut image = [240, 244, 248, 255u8].repeat(W * H);
        let (dx, dy) = view.offset();
        let (x, y) = (
            (app.hud.rect.left - left) * 2 + dx,
            (app.hud.rect.top - top) * 2 + dy,
        );
        let pixels = app.renderer.pet_frame(view).unwrap();
        for (row, line) in pixels.data.chunks_exact(pixels.width as usize).enumerate() {
            for (col, p) in line.iter().enumerate() {
                let i = ((row + y as usize) * W + col + x as usize) * 4;
                over(&mut image[i..i + 4], p.to_le_bytes());
            }
        }
        let renderer = &mut app.renderer;
        renderer.prepare(&app.world, now);
        if !app.world.bodies.is_empty() {
            let size = [W as u32, H as u32];
            let caps = renderer
                .roll
                .iter()
                .zip(&app.world.bodies)
                .enumerate()
                .map(|(i, ((_, roll), body))| {
                    renderer.textures[&body.sprite].flying(
                        body,
                        roll,
                        now,
                        i,
                        size,
                        Some(projection),
                    )
                })
                .collect::<Vec<_>>();
            let flight = gpu::capture(&renderer.device, size, &caps).unwrap();
            for (dst, src) in image
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(flight.as_chunks::<4>().0)
            {
                if src[3] > 0 {
                    over(dst, *src);
                }
            }
        }
        movie.write_all(&image).unwrap();
    }
    movie.flush().unwrap();
    assert_eq!(app.world.spawned, 2);
}

#[test]
fn spoken_letters_pop_from_the_stem_in_reading_order() {
    use crate::{App, CanvasMode, devices::Apartment, window::Window};

    let _apartment = Apartment::start().unwrap();
    let mut profile = keycap_profile::Profile::load_in(
        std::env::temp_dir().join(format!("keycap-pop-{}", std::process::id())),
    )
    .unwrap();
    profile.data["overlay_floating"] = json!("pet");
    let mut app = App::new(
        Window::test_instance(),
        profile,
        Some(CanvasMode::Bounded),
        true,
    )
    .unwrap();
    let start = Instant::now();
    app.update_hud(false, start).unwrap();
    app.say("键帽|Hello", start).unwrap();
    let mut labels = String::new();
    for frame in 0..=70 {
        let now = start + Duration::from_secs_f64(frame as f64 / 60.);
        app.world.step();
        app.world.step();
        if app.speech.as_ref().is_some_and(|s| now >= s.next) {
            app.speak_beat(now).unwrap();
        }
        let count = labels.chars().count();
        if app.world.bodies.len() != count {
            // Future letters must not exist in the solver before their turn.
            assert_eq!(app.world.bodies.len(), count + 1);
            let body = app.world.bodies.back().unwrap();
            assert_eq!(body.age(now), Duration::ZERO);
            app.renderer.prepare(&app.world, now);
            let roll = &app.renderer.roll.back().unwrap().1;
            assert_eq!(roll.scale, 1.);
            assert_eq!(roll.position, body.position);
            assert_eq!(roll.rows, orientation(0., 0., 0.));
            let sprite = &app.renderer.textures[&body.sprite];
            labels.push_str(&sprite.appearance.as_ref().unwrap().label);
        }
        if frame == 20 {
            assert_eq!(labels, "键帽");
        }
    }
    assert_eq!(labels, "键帽Hello");
}

/// Deterministic 60 Hz capture of actual mouse poses and word collisions.
/// All fixtures live in a disposable profile, never on the active desktop.
#[test]
#[ignore = "KEYCAP_STORY_DIR 指向空目录，输出 1280×800 BGRA 帧和碰撞记录"]
fn export_edge_and_speech_motion() {
    use crate::{
        App, CanvasMode,
        window::{Desktop, Monitor, Window},
    };
    use std::{
        fs::{self, File},
        io::BufWriter,
        path::PathBuf,
    };
    use windows_sys::Win32::Foundation::{POINT, RECT};
    const W: usize = 1280;
    const H: usize = 800;
    const BAR: usize = 744;
    let dir = PathBuf::from(std::env::var_os("KEYCAP_STORY_DIR").unwrap());
    let mut out = BufWriter::new(File::create(dir.join("frames.bgra")).unwrap());
    let mut events = BufWriter::new(File::create(dir.join("events.csv")).unwrap());
    let mut profile = keycap_profile::Profile::load_in(dir.join("sample")).unwrap();
    fs::create_dir_all(dir.join("sample")).unwrap();
    profile.set_custom_style(
        "full_104",
        "aqua",
        json!({"color":"#7fc9c7","material":"opaque","text_color":"#143e43"}),
    );
    profile.assign("full_104", "K", "aqua");
    // A lower launch lets the first cap land back on the pet in this short viewport.
    profile.data["keycap_effect_auto_enabled"] = json!(false);
    profile.data["keycap_launch_force_scale"] = json!(0.61);
    profile.data["overlay_floating"] = json!("pet");
    profile.data["keycap_ui_scale"] = json!(1.35);
    let mut app = App::new(
        Window::test_instance(),
        profile,
        Some(CanvasMode::Bounded),
        true,
    )
    .unwrap();
    let real = RECT {
        left: 0,
        right: W as i32,
        top: 0,
        bottom: H as i32,
    };
    let work = RECT {
        bottom: BAR as i32,
        ..real
    };
    app.desktop = Desktop {
        rect: real,
        screens: vec![Monitor {
            real,
            work,
            scale: 1.,
        }],
    };
    app.world = World::new(W as i32, H as i32, V::default(), app.desktop.grounds(true));
    let capture = gpu::Readback::new(&app.renderer.device, [W as u32, H as u32]).unwrap();
    let mut gpu = Gpu::new(&app.renderer.device).unwrap();
    let start = Instant::now();
    app.hud.anchor = Some(POINT { x: 540, y: 238 });
    app.hud.pet = Some(pet::Motion::new(start));
    app.update_hud(false, start).unwrap();
    let key = Key::new(75, 37, false);
    let mut room = [222, 218, 209, 255u8].repeat(W * H);
    for (i, px) in room.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let y = i / W;
        let shade = (14. * y as f32 / BAR as f32) as u8;
        px.copy_from_slice(&if y >= BAR {
            [111, 99, 88, 255]
        } else {
            [222 - shade, 218 - shade, 209 - shade, 255]
        });
    }
    let over = |dst: &mut [u8], src: [u8; 4]| {
        if src[3] == 0 {
            return;
        }
        for c in 0..3 {
            dst[c] = src[c]
                .saturating_add(((u16::from(dst[c]) * u16::from(255 - src[3]) + 127) / 255) as u8);
        }
    };
    let mut mouse = POINT::default();
    for frame in 0..1140 {
        let now = start + Duration::from_secs_f64(frame as f64 / 60.);
        app.world.expire(now);
        for _ in 0..2 {
            app.world.step();
        }
        for (begin, end, x, y) in [
            (196, 249, 94, 382),
            (298, 365, 645, 67),
            (417, 478, 1185, 392),
            (526, 599, 631, 684),
        ] {
            if frame == begin {
                mouse = POINT {
                    x: (app.hud.rect.left + app.hud.rect.right) / 2,
                    y: (app.hud.rect.top + app.hud.rect.bottom) / 2,
                };
                app.hud.begin_drag(mouse);
            }
            if frame > begin && frame <= end {
                let t = (frame - begin) as f32 / (end - begin) as f32;
                let q = t * t * (3. - 2. * t);
                let point = POINT {
                    x: mouse.x + ((x - mouse.x) as f32 * q) as i32,
                    y: mouse.y
                        + ((y - mouse.y) as f32 * q + (t * std::f32::consts::TAU).sin() * 57.)
                            as i32,
                };
                if app.hud.drag_to(point, now) {
                    app.update_hud(true, now).unwrap();
                }
            }
            if frame == end {
                app.hud.finish_drag(&app.desktop, &mut app.profile).unwrap();
            }
        }
        match frame {
            19 | 102 => app.input(key, true, now).unwrap(),
            43 | 115 => app.input(key, false, now).unwrap(),
            616 | 775 => app.hud.pet.as_mut().unwrap().turn_to(true, now),
            694 | 921 => app.hud.pet.as_mut().unwrap().turn_to(false, now),
            660 => {
                // Only the earlier landing demo uses a weakened launch.
                app.profile.data["keycap_launch_force_scale"] = json!(1.);
                app.launch_settings = crate::launch::LaunchSettings::from(&app.profile.data);
                app.say(crate::speech::EXAMPLE, now).unwrap();
            }
            _ => {}
        }
        if app.speech.as_ref().is_some_and(|s| now >= s.next) {
            app.speak_beat(now).unwrap();
        }
        app.advance_pet(now).unwrap();
        let motion = app.hud.pet.as_ref().unwrap();
        let view = View::new(
            motion.drawn_pose(),
            motion.bare_until.is_some(),
            app.keys.mounted().or(app.renderer.last),
            app.launch_settings.scale,
        );
        let mut pixels = room.clone();
        let (dx, dy) = view.offset();
        let x = app.hud.rect.left + dx;
        let y = app.hud.rect.top + dy;
        let pet = app.renderer.pet_frame(view).unwrap();
        for (row, line) in pet.data.chunks_exact(pet.width as usize).enumerate() {
            let py = row as i32 + y;
            if !(0..H as i32).contains(&py) {
                continue;
            }
            for (col, p) in line.iter().enumerate() {
                let px = col as i32 + x;
                if !(0..W as i32).contains(&px) {
                    continue;
                }
                let i = (py as usize * W + px as usize) * 4;
                over(&mut pixels[i..i + 4], p.to_le_bytes());
            }
        }
        let renderer = &mut app.renderer;
        renderer.prepare(&app.world, now);
        let mut caps = Vec::new();
        for (i, ((_, roll), body)) in renderer.roll.iter().zip(&app.world.bodies).enumerate() {
            if !roll.in_view(body, 1., V::default(), [W as u32, H as u32]) {
                continue;
            }
            let sprite = &renderer.textures[&body.sprite];
            let label = &sprite.appearance.as_ref().unwrap().label;
            if body.letter.is_none() {
                writeln!(
                    events,
                    "{frame},{},{label},{:.1},{:.1},-",
                    body.id,
                    roll.position.x + roll.shift.x,
                    roll.position.y + roll.shift.y
                )
                .unwrap();
            }
            if let Some(letter) = &body.letter {
                if letter.impacts() < 2 {
                    assert_eq!(roll.rows, orientation(0., 0., 0.));
                }
                writeln!(
                    events,
                    "{frame},{},{label},{:.1},{:.1},{}",
                    body.id,
                    roll.position.x + roll.shift.x,
                    roll.position.y + roll.shift.y,
                    letter.impacts()
                )
                .unwrap();
            }
            caps.push(sprite.flying(body, roll, now, i, [W as u32, H as u32], None));
        }
        if !caps.is_empty() {
            let flight = capture.capture(&mut gpu, &caps).unwrap();
            for (d, s) in pixels
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(flight.as_chunks::<4>().0)
            {
                over(d, *s);
            }
        }
        out.write_all(&pixels).unwrap();
    }
    out.flush().unwrap();
    events.flush().unwrap();
    assert_eq!(app.world.spawned, 17);
}

#[test]
fn rapid_typing_does_not_teleport_flying_caps_when_the_head_changes_width() {
    use crate::physics::STEP;
    use crate::{App, CanvasMode, window::Window};
    for (rate, edge) in [(8, "free"), (16, "bottom")] {
        let dir = std::env::temp_dir().join(format!("pet-typing-{edge}-{}", std::process::id()));
        let mut profile = keycap_profile::Profile::load_in(dir).unwrap();
        profile.data["overlay_floating"] = json!("pet");
        profile.data["overlay_pet_edge"] = json!(edge);
        profile.data["keycap_effect_auto_enabled"] = json!(false);
        profile.data["taskbar_intercept_mode"] = json!("off");
        profile.data["keycap_ui_scale"] = json!(1.);
        profile.data["overlay_hud_has_saved_position"] = json!(false);
        let mut app = App::new(
            Window::test_instance(),
            profile,
            Some(CanvasMode::Bounded),
            true,
        )
        .unwrap();
        let start = Instant::now();
        let keys = [
            Key::new(75, 37, false),
            Key::new(32, 57, false),
            Key::new(13, 28, false),
            Key::new(65, 30, false),
        ];
        let mut previous = std::collections::HashMap::new();
        let mut worst = (0., 0, 0, V::default());
        for i in 0..240 {
            let now = start + STEP * i;
            app.world.step();
            let count = (i * rate) / 120;
            let k = keys[count as usize % keys.len()];
            let pressed = (count * 120).div_ceil(rate);
            match i - pressed {
                0 => app.input(k, true, now).unwrap(),
                n if n == 64 / rate => app.input(k, false, now).unwrap(),
                _ => {}
            }
            app.advance_pet(now).unwrap();
            app.renderer.prepare(&app.world, now);
            for (id, roll) in &app.renderer.roll {
                let pos = roll.position + roll.shift;
                if let Some(old) = previous.insert(*id, pos) {
                    let d = pos - old;
                    let distance = d.x.hypot(d.y);
                    if distance > worst.0 {
                        worst = (distance, i, *id, d);
                    }
                }
            }
        }
        assert_eq!(app.world.spawned, u64::from(rate * 2));
        eprintln!(
            "{rate} 键/秒，连续换帽最大位移 {:.1} 像素，步骤 {}，飞帽 {}，增量 {:.1}, {:.1}",
            worst.0, worst.1, worst.2, worst.3.x, worst.3.y
        );
        // Maximum normal takeoff is about 7 px per tick here. A cap must not
        // jump a significant fraction of one key just because the head changed.
        assert!(worst.0 < 15.);
    }
}

#[test]
fn a_seated_pet_deflects_grazes_and_ejects_into_a_settled_cap() {
    use crate::physics::Direction;
    use crate::{App, CanvasMode, window::Window};
    let dir = std::env::temp_dir().join(format!("pet-contact-{}", std::process::id()));
    let mut profile = keycap_profile::Profile::load_in(dir).unwrap();
    profile.data["overlay_floating"] = json!("pet");
    profile.data["overlay_pet_edge"] = json!("bottom");
    profile.data["keycap_effect_auto_enabled"] = json!(false);
    profile.data["keycap_launch_force_scale"] = json!(0.99);
    profile.data["taskbar_intercept_mode"] = json!("off");
    profile.data["keycap_ui_scale"] = json!(1.);
    let mut app = App::new(
        Window::test_instance(),
        profile,
        Some(CanvasMode::Bounded),
        true,
    )
    .unwrap();
    let mut now = Instant::now();
    let key = Key::new(75, 37, false);
    let a = app.resolve_cap(Key::new(65, 30, false)).unwrap();
    let mut previous = std::collections::HashMap::new();
    for offset in [-76., 76., 0.] {
        app.world.bodies.clear();
        app.hud.pet.as_mut().unwrap().place(pet::Dock::Bottom);
        app.update_hud(false, now).unwrap();
        let center = app.world.hud_center;
        app.world.spawn(
            a.sprite,
            a.size,
            Direction::Down,
            0.,
            1.,
            a.material.physics(),
            now,
        );
        app.world.bodies[0].position = center + V::new(offset, -176.);
        let mut worst = 0f32;
        let mut reverse = 0f32;
        let mut fixed = 0;
        let mut rest_y = 0.;
        for i in 0..if offset == 0. { 360 } else { 160 } {
            now += Duration::from_micros(6250);
            while fixed < (i + 1) * 3 / 4 {
                app.world.step();
                fixed += 1;
            }
            app.renderer.phase = (((i + 1) * 3) % 4) as f32 * 0.25;
            if i == 320 {
                rest_y = app.world.bodies[0].position.y;
                assert!((center.y - rest_y - 78.).abs() < 4.);
                // A level 2D box must also present a resting edge in the 3D view.
                let up = app.renderer.roll[0].1.rows[1];
                assert!(up[1].abs() > 0.995, "停稳的帽底仍然倾斜 {up:?}");
                app.input(key, true, now).unwrap();
            } else if i == 332 {
                app.input(key, false, now).unwrap();
            }
            app.advance_pet(now).unwrap();
            app.renderer.prepare(&app.world, now);
            for (id, roll) in &app.renderer.roll {
                let pos = roll.position + roll.shift;
                if let Some(old) = previous.insert(*id, pos) {
                    let d = pos - old;
                    worst = worst.max(d.x.hypot(d.y));
                    if offset != 0. {
                        reverse = reverse.max(-d.x * offset.signum());
                    }
                }
            }
        }
        let pos = app.world.bodies[0].position;
        if offset == 0. {
            let gap = app.world.bodies[1].position.y - pos.y;
            eprintln!(
                "坐姿停稳后出帽，旧帽上移 {:.1}，间距 {:.1}，画面最大单帧 {:.2}",
                rest_y - pos.y,
                gap,
                worst
            );
            assert!(rest_y - pos.y > 34. && gap > 93.);
            assert!(app.hud.pet.as_ref().unwrap().bare_until.is_some());
            for _ in 0..70 {
                now += crate::physics::STEP;
                app.world.step();
                app.advance_pet(now).unwrap();
            }
            assert!(app.hud.pet.as_ref().unwrap().bare_until.is_none());
        } else {
            eprintln!(
                "坐姿擦边显示 {offset}，离轴 {:.1}，最大倒退 {:.2}，画面最大单帧 {:.2}",
                pos.x - center.x,
                reverse,
                worst
            );
            assert!(
                (pos.x - center.x) * offset.signum() > 100. && pos.y > center.y && reverse < 0.7
            );
        }
        assert!(worst < 10.);
    }
}
