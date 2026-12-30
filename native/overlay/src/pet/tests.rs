use super::*;
use crate::{
    App, CanvasMode,
    input::Key,
    window::{self, Event, Window},
};
use keycap_profile::Profile;
use serde_json::json;
use std::time::Instant;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GWLP_USERDATA, GetWindowLongPtrW, SendMessageW, WM_COMMAND,
};

#[test]
fn stroke_moves_only_the_head_and_stem_towards_the_feet_and_sleeps_after_return() {
    for edge in [Dock::Free, Dock::Bottom, Dock::Left, Dock::Right, Dock::Top] {
        let start = Instant::now();
        let mut m = Motion::new(start);
        m.place(edge);
        let frame = |m: &Motion| View::new(m.drawn_pose(), m.bare_until.is_some(), None, 1.);
        let rest = frame(&m);
        m.press(start);
        m.advance(start + Duration::from_millis(25));
        let mid = frame(&m);
        assert!(mid.lift > 0. && mid.lift < rest.lift && !mid.pose.resting());
        m.advance(start + Duration::from_millis(65));
        let down = frame(&m);
        assert_eq!(down.lift, 0.);
        assert_eq!(down.size, rest.size);
        assert_eq!(down.origin, rest.origin);
        assert_eq!(down.pivot(), rest.pivot());
        assert!(down.pose.resting());
        let travel = down.anchor() - rest.anchor();
        let (s, c) = down.pose.roll.sin_cos();
        assert!((travel.x * s + travel.y * c - TRAVEL * rest.px * ELEVATION.cos()).abs() < 0.001);
        let up = start + Duration::from_millis(200);
        m.eject(up, false);
        m.advance(up + Duration::from_millis(60));
        let bare = frame(&m);
        assert_eq!(bare.head, Head::Bare);
        assert!(bare.lift > rest.lift);
        m.advance(up + BARE);
        assert_eq!(frame(&m).anchor(), rest.anchor());
        assert_eq!(m.drawn_pose(), edge.rest());
        assert!(m.deadline() > start + Duration::from_secs(2));
    }
}

#[test]
fn idle_turns_keep_both_side_grips_and_the_single_top_grip_fixed() {
    for (edge, left) in [
        (Dock::Left, false),
        (Dock::Right, false),
        (Dock::Top, false),
        (Dock::Top, true),
    ] {
        let mut m = Motion::new(Instant::now());
        m.hang_left = left;
        m.place(edge);
        let rest = m.pose;
        let start = m.deadline();
        let mut range = [0_f32; 2];
        let mut turn = 0_f32;
        let mut grips = [V::default(); 2];
        for step in 0..=90 {
            let now = start + Duration::from_secs_f64(step as f64 / 30.);
            if step == 23 {
                m.press(now);
            }
            m.advance(now);
            let p = m.pose;
            let offset = m.edge_offset();
            let pivot = match edge {
                Dock::Top => V::new(offset.y, offset.x),
                Dock::Left => offset,
                _ => V::new(-offset.x, offset.y),
            };
            let (s, c) = p.roll.sin_cos();
            let head_y = pivot.y - 100. * (c - edge.rest().roll.cos());
            range = [range[0].min(head_y), range[1].max(head_y)];
            turn = turn.max(p.yaw.abs());
            assert_eq!(p.grip, rest.grip);
            for (i, angle) in [p.left, p.right].into_iter().enumerate() {
                if p.grip[i] == 0. {
                    continue;
                }
                let local = (if i == 0 { -72. } else { 72. }) + 79. * angle.sin();
                let x = local * p.yaw.cos();
                let y = 79. * angle.cos() * ELEVATION.cos() - local * p.yaw.sin() * ELEVATION.sin();
                let hand = pivot + V::new(x * c + y * s, y * c - x * s);
                if step == 0 {
                    grips[i] = hand;
                }
                assert!((hand.x - grips[i].x).abs() < 0.01 && (hand.y - grips[i].y).abs() < 0.01);
            }
        }
        if edge == Dock::Top {
            assert!(range[1] - range[0] > 1. && range[1] - range[0] < 12.);
        } else {
            assert!(
                range[0] < -8. && range[1] > 4. && turn > 0.21,
                "{range:?} {turn}"
            );
        }
        assert_eq!(m.pose, rest);
        assert!(m.pose.resting());
        assert!(m.deadline() > start + Duration::from_secs(8));
    }
}

#[test]
fn motion_deadlines_skip_quiet_periods_and_ignore_key_timing() {
    let t = Instant::now();
    let mut motion = Motion::new(t);
    let first = motion.deadline();
    assert!(first > t + Duration::from_secs(2));
    motion.bare_until = Some(t + BARE);
    assert_eq!(motion.deadline(), t + BARE);
    motion.advance(t + BARE);
    assert_eq!(motion.deadline(), first);
    let middle = first + Duration::from_millis(510);
    motion.advance(middle);
    let current = motion.pose;
    assert_ne!(current, Pose::default());
    let deadline = motion.deadline();
    motion.bare_until = Some(middle + BARE);
    assert_eq!(motion.deadline(), deadline);
    let mut reference = Motion::new(t);
    reference.advance(middle);
    for i in 1..=180 {
        let now = middle + Duration::from_millis(10 * i);
        if now >= motion.deadline() {
            motion.advance(now);
        }
        if now >= reference.deadline() {
            reference.advance(now);
        }
        assert_eq!(motion.pose, reference.pose);
    }
    assert!(motion.bare_until.is_none());
    assert_eq!(motion.pose, Pose::default());
    assert!(motion.deadline() > first + Duration::from_secs(10));
}

#[test]
fn chords_keep_their_own_faces_through_reload_and_switches() {
    let dir = std::env::temp_dir().join(format!("keycap-switch-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut profile = Profile::load_in(&dir).unwrap();
    profile.data["overlay_floating"] = json!("hud");
    profile.data["desktop_pet_simple_mode"] = json!(false);
    profile.data["mouse_input_enabled"] = json!(true);
    profile.data["gamepad_input_enabled"] = json!(true);
    profile.data["overlay_hud_has_saved_position"] = json!(false);
    profile.set_custom_style("full_104","local-k",json!({"material":"ice","profile":"flat","color":"#5ff2cf","font_mode":"unique","font_text":"K"}));
    profile.assign("full_104", "K", "local-k");
    profile.save().unwrap();
    let mut app = App::new(
        Window::test_instance(),
        profile,
        Some(CanvasMode::LocalComposite),
        true,
    )
    .unwrap();
    assert!(app.hud.pet.is_none());
    assert_eq!(app.hud.rect.bottom - app.hud.rect.top, 76);
    let t = Instant::now();
    unsafe {
        SendMessageW(app.canvas.0, WM_COMMAND, window::SHOW_PET, 0);
    }
    assert!(
        std::iter::from_fn(window::next_event)
            .any(|e| matches!(e, Event::Show(window::Floating::Pet)))
    );
    app.show_mode(window::Floating::Pet, t).unwrap();
    assert_eq!(
        unsafe { GetWindowLongPtrW(app.canvas.0, GWLP_USERDATA) },
        window::Floating::Pet as isize
    );
    assert!(Profile::load_in(&dir).unwrap().data["overlay_floating"] == "pet");
    let limit = Instant::now() + Duration::from_secs(3);
    while app.hud.pet_retry.is_some() {
        assert!(Instant::now() < limit, "pet readback stalled");
        std::thread::sleep(Duration::from_millis(2));
        app.hud.finish_pet(&mut app.renderer).unwrap();
    }
    let (rect, visible) = app.hud.window.snapshot().unwrap();
    assert!(!visible);
    assert!(rect.bottom - rect.top > 100);
    let gesture_start = app.hud.pet.as_ref().unwrap().deadline();
    let time = gesture_start + Duration::from_millis(330);
    app.hud.pet.as_mut().unwrap().advance(time);
    let pose = app.hud.pet.as_ref().unwrap().pose;
    let next = app.hud.pet.as_ref().unwrap().deadline();
    let ctrl = Key::new(0xa2, 29, false);
    let key = Key::new(b'K' as u32, 0, false);
    app.input(ctrl, true, time).unwrap();
    let ctrl_cap = app.keys.mounted().unwrap();
    app.input(key, true, time).unwrap();
    let cap = app.keys.mounted().unwrap();
    assert!(cap.flat);
    assert_ne!(cap.sprite, ctrl_cap.sprite);
    assert_eq!(app.keys.combo, "Ctrl + K");
    app.input(key, true, time).unwrap();
    assert_eq!(app.keys.mounted().unwrap().sprite, cap.sprite);
    assert_eq!(app.world.spawned, 0);
    // An editor save before key-up must not replace the cap already on the stem.
    let mut changed = Profile::load_in(&dir).unwrap();
    changed.set_custom_style(
        "full_104",
        "local-k",
        json!({"material":"wood","color":"#794919"}),
    );
    changed.save().unwrap();
    app.reload(Profile::load_in(&dir).unwrap(), time).unwrap();
    let origin = app.world.hud_center;
    app.input(key, false, time).unwrap();
    app.input(key, false, time).unwrap();
    assert_eq!(app.world.spawned, 1);
    assert_eq!(app.world.bodies[0].sprite, cap.sprite);
    let projection = app.local_projection.unwrap();
    let screen = app.desktop.local(projection.rect.left, projection.rect.top)
        + projection.offset
        + app.world.bodies[0].position * projection.scale;
    assert!((origin.x - screen.x).abs() < 0.001 && (origin.y - screen.y).abs() < 0.001);
    assert_eq!(app.keys.mounted().unwrap().sprite, ctrl_cap.sprite);
    let motion = app.hud.pet.as_ref().unwrap();
    assert_eq!(motion.pose, pose);
    assert_eq!(motion.deadline(), next);
    assert_eq!(motion.bare_until, Some(time + BARE));
    assert!(!app.hud.is_animating());
    app.input(key, true, time).unwrap();
    let changed = app.keys.mounted().unwrap();
    assert!(!changed.flat && changed.sprite != cap.sprite);
    assert!(app.hud.pet.as_ref().unwrap().bare_until.is_none());
    app.input(ctrl, false, time).unwrap();
    assert_eq!(app.world.bodies.back().unwrap().sprite, ctrl_cap.sprite);
    assert_eq!(app.keys.mounted().unwrap().sprite, changed.sprite);
    assert!(app.hud.pet.as_ref().unwrap().bare_until.is_none());
    app.input(key, false, time).unwrap();
    assert_eq!(app.world.bodies.back().unwrap().sprite, changed.sprite);
    app.hud.pet.as_mut().unwrap().advance(time + BARE);
    app.update_hud(false, time + BARE).unwrap();
    assert!(app.hud.pet.as_ref().unwrap().bare_until.is_none());
    assert!(app.keys.mounted().is_none());
    app.draw(time + BARE).unwrap();

    let point = windows_sys::Win32::Foundation::POINT {
        x: app.hud.rect.left + 30,
        y: app.hud.rect.top + 70,
    };
    app.hud.begin_drag(point);
    let moved = windows_sys::Win32::Foundation::POINT {
        x: point.x + 55,
        y: point.y + 83,
    };
    assert!(app.hud.drag_to(moved, time + BARE));
    app.update_hud(true, time + BARE).unwrap();
    app.hud.finish_drag(&app.desktop, &mut app.profile).unwrap();
    let anchor = (app.hud.rect.left, app.hud.rect.top);
    let saved = Profile::load_in(&dir).unwrap();
    assert_eq!(saved.data["overlay_hud_has_saved_position"], true);
    drop(app);
    let mut app = App::new(Window::test_instance(), saved, None, true).unwrap();
    assert!(app.hud.pet.is_some());
    assert_eq!(anchor, (app.hud.rect.left, app.hud.rect.top));
    let now = Instant::now();
    for input in [
        Key::mouse(0),
        Key::pad(1),
        Key::new(0x20, 0, false),
        Key::new(0x0d, 0, true),
    ] {
        app.input(input, true, now).unwrap();
        let cap = app.keys.mounted().unwrap();
        assert_eq!(anchor, (app.hud.rect.left, app.hud.rect.top));
        app.input(input, false, now).unwrap();
        let body = app.world.bodies.back().unwrap();
        assert_eq!(body.sprite, cap.sprite);
        assert_eq!((body.width as u32, body.height as u32), cap.size);
    }
    app.draw(now).unwrap();
    app.show_mode(window::Floating::Hud, now).unwrap();
    assert_eq!(
        unsafe { GetWindowLongPtrW(app.canvas.0, GWLP_USERDATA) },
        window::Floating::Hud as isize
    );
    assert!(app.hud.pet.is_none());
    assert_eq!(app.hud.rect.bottom - app.hud.rect.top, 76);
    assert_eq!(app.world.bodies.len(), 4);
    let saved = Profile::load_in(&dir).unwrap();
    assert_eq!(saved.data["overlay_floating"], "hud");
    assert_eq!(saved.data["assignments"]["full_104"]["K"], "local-k");
    drop(app);
    for f in ["keycap_profile.json", "keycap_profile.lock"] {
        std::fs::remove_file(dir.join(f)).unwrap();
    }
    std::fs::remove_dir(dir).unwrap();
}

#[test]
fn loose_limbs_swing_reverse_and_then_sleep() {
    let start = Instant::now();
    let mut motion = Motion::new(start);
    let mut limits = [0_f32; 4];
    let mut swing = Vec::new();
    for i in 0..300 {
        let now = start + Duration::from_millis(10 * i);
        if i < 16 {
            motion.drag(V::new(15., 4.), now);
        }
        if i == 16 {
            motion.release(now);
        }
        motion.advance(now);
        let p = motion.pose;
        swing.push(p.legs[0]);
        for (peak, v) in
            limits
                .iter_mut()
                .zip([p.left + 0.32, p.right - 0.32, p.legs[0], p.legs[1]])
        {
            *peak = (*peak).max(v.abs());
        }
    }
    assert!(
        limits.iter().all(|peak| *peak > 0.08 && *peak < 1.1),
        "{limits:?}"
    );
    assert!(swing[0..16].iter().any(|x| *x < -0.05));
    assert!(swing[16..].iter().any(|x| *x > 0.035));
    assert_eq!(motion.pose, Pose::default());
    assert!(motion.deadline() > start + Duration::from_secs(3));
}

#[test]
fn holding_the_mouse_still_sleeps_and_moving_again_wakes_the_limbs() {
    let start = Instant::now();
    let mut motion = Motion::new(start);
    motion.drag(V::new(16., -8.), start);
    motion.aim(Dock::Right, start);
    for n in 1..=300 {
        motion.advance(start + Duration::from_millis(10 * n));
    }
    let now = start + Duration::from_secs(3);
    assert!(motion.deadline() > now + Duration::from_millis(250));
    let preview = motion.pose;
    assert!(preview.roll > 0. && preview.roll < Dock::Right.rest().roll);
    assert_eq!(preview.grip, [1.; 2]);
    motion.advance(now + Duration::from_millis(2));
    assert_eq!(motion.pose, preview);
    motion.drag(V::new(-12., 6.), now);
    assert!(motion.deadline() <= now + Duration::from_millis(10));
    motion.advance(now + Duration::from_millis(10));
    assert_eq!(motion.pose.legs, Dock::Right.rest().legs);
    motion.aim(Dock::Free, now + Duration::from_millis(10));
    motion.drag(V::new(-45., 0.), now + Duration::from_millis(20));
    motion.advance(now + Duration::from_millis(35));
    assert_ne!(motion.pose.legs, Dock::Right.rest().legs);
}

#[test]
fn top_hand_tracks_the_approach_and_stays_locked_through_the_catch() {
    let mut now = Instant::now();
    let mut m = Motion::new(now);
    for (dx, left) in [(-4., true), (0., true), (4., false), (0., false)] {
        m.place(Dock::Free);
        // Begin in the opposite direction, then approach slowly with slight jitter.
        m.drag(V::new(-dx * 60., -15.), now);
        for _ in 0..48 {
            m.drag(V::new(dx, -5.), now);
        }
        m.drag(V::new(1., -1.), now);
        m.aim(Dock::Top, now);
        assert_eq!(m.hang_left, left);
        let hand = usize::from(!left);
        for _ in 0..40 {
            now += Duration::from_millis(10);
            m.advance(now);
            assert_eq!(m.pose.grip[1 - hand], 0.);
        }
        assert_eq!(m.pose.grip[hand], 1.);
        m.drag(V::new(-dx * 50., 0.), now);
        m.aim(Dock::Top, now);
        m.release(now);
        for _ in 0..220 {
            now += Duration::from_millis(10);
            m.advance(now);
            assert_eq!(m.pose.grip[hand], 1.);
        }
        let rest = Dock::Top.rest();
        assert_eq!(m.pose, if left { rest.mirrored() } else { rest });
        assert!(m.pose.resting());
    }
}

#[test]
fn magnetic_grip_swings_back_and_forth_even_on_quick_release() {
    for edge in [Dock::Left, Dock::Right, Dock::Top] {
        let start = Instant::now();
        let mut motion = Motion::new(start);
        motion.drag(V::new(8., 0.), start);
        motion.aim(edge, start);
        motion.release(start);
        let mut swing = [0_f32; 2];
        for n in 1..=300 {
            let now = start + Duration::from_millis(10 * n);
            motion.advance(now);
            let p = motion.pose;
            if n > 25 {
                let delta = p.right - edge.rest().right;
                swing[0] = swing[0].min(delta);
                swing[1] = swing[1].max(delta);
            }
            if edge == Dock::Top {
                assert_eq!(p.grip[0], 0.);
            }
        }
        assert!(swing[0] < -0.08 && swing[1] > 0.08, "{edge:?} {swing:?}");
        assert_eq!(motion.pose, edge.rest());
        assert_eq!(motion.edge_offset().x, 0.);
    }
}

#[test]
fn gripping_arm_gives_at_contact_even_after_preview_sleeps() {
    for edge in [Dock::Left, Dock::Right, Dock::Top] {
        for (pause, regrab) in [(0, false), (300, false), (5, true), (300, true)] {
            let mut now = Instant::now();
            let mut motion = Motion::new(now);
            if regrab {
                motion.place(edge);
            }
            motion.drag(V::default(), now);
            motion.aim(edge, now);
            if regrab {
                motion.pull_from_edge(edge.contact() + 48.);
            }
            for _ in 0..pause {
                now += Duration::from_millis(10);
                motion.advance(now);
            }
            motion.release(now);
            let rest = edge.rest();
            // For a quick drop the magnetic preview finishes before the catch.
            let wait = if pause == 0 { 46 } else { 0 };
            let mut reach = 0_f32;
            let mut follow = 0_f32;
            for frame in 1..=wait + 80 {
                now += Duration::from_millis(10);
                motion.advance(now);
                let p = motion.pose;
                // A hanging arm can rotate with respect to the shoulder
                // while still appearing vertical for the entire motion.
                let deflection = match edge {
                    Dock::Left => p.left - rest.left,
                    Dock::Right => rest.right - p.right,
                    _ => p.right + p.roll - std::f32::consts::PI,
                };
                match frame - wait {
                    10..=17 => reach = reach.max(deflection),
                    30..=42 => follow = follow.min(deflection),
                    _ => {}
                }
            }
            assert!(reach > 0.13, "{edge:?} {pause} {regrab} {reach}");
            if edge == Dock::Top {
                assert!(follow < -0.08, "{pause} {regrab} {follow}");
            }
            assert_eq!(motion.pose, edge.rest());
        }
    }
}

#[test]
fn the_body_finishes_turning_around_a_fixed_hand_after_release() {
    for edge in [Dock::Left, Dock::Right, Dock::Top] {
        for step in [10, 17, 33] {
            let start = Instant::now();
            let mut motion = Motion::new(start);
            motion.drag(V::default(), start);
            motion.aim(edge, start);
            for n in 1..=120 {
                motion.advance(start + Duration::from_millis(step * n));
            }
            let now = start + Duration::from_millis(step * 120);
            motion.release(now);
            let mut first = None;
            let mut turn = 0_f32;
            for n in 1..=100 {
                motion.advance(now + Duration::from_millis(step * n));
                if step * n < 180 {
                    continue;
                }
                let p = motion.pose;
                let side = if edge == Dock::Left { -1. } else { 1. };
                let angle = if edge == Dock::Left { p.left } else { p.right };
                let x = side * 72. + 79. * angle.sin();
                let y = 79. * angle.cos() * ELEVATION.cos();
                let (s, c) = p.roll.sin_cos();
                let offset = motion.edge_offset();
                let distance = edge.contact() + offset.x;
                let (gap, along) = if edge == Dock::Top {
                    (distance + y * c - x * s, offset.y + x * c + y * s)
                } else {
                    (distance - side * (x * c + y * s), offset.y + y * c - x * s)
                };
                assert!((gap - 13.).abs() < 0.01, "{edge:?} {step} {gap}");
                assert!((along - *first.get_or_insert(along)).abs() < 0.01);
                turn = turn.max((p.roll - edge.rest().roll).abs());
            }
            assert!(turn > 0.12);
            assert_eq!(motion.pose, edge.rest());
        }
    }
}

#[test]
fn settings_switches_update_the_tray_check_and_restore_the_pet_grip() {
    use window::Floating;
    let dir = std::env::temp_dir().join(format!("pet-modes-{}", std::process::id()));
    let mut profile = Profile::load_in(&dir).unwrap();
    profile.data["overlay_floating"] = json!("pet");
    profile.data["overlay_pet_edge"] = json!("left");
    profile.save().unwrap();
    let mut app = App::new(Window::test_instance(), profile, None, true).unwrap();
    for (value, mode) in [
        ("hud", Floating::Hud),
        ("hidden", Floating::Hidden),
        ("pet", Floating::Pet),
    ] {
        let mut profile = Profile::load_in(&dir).unwrap();
        profile.data["overlay_floating"] = json!(value);
        profile.save().unwrap();
        app.reload(Profile::load_in(&dir).unwrap(), Instant::now())
            .unwrap();
        assert_eq!(app.hud.visible, mode != Floating::Hidden);
        assert_eq!(
            app.hud.pet.as_ref().map(|m| m.dock),
            (mode == Floating::Pet).then_some(Dock::Left)
        );
        assert_eq!(
            unsafe { GetWindowLongPtrW(app.canvas.0, GWLP_USERDATA) },
            mode as isize
        );
    }
}

#[test]
fn shared_scale_tracks_flying_caps_and_pet_but_not_the_shortcut_hud() {
    let dir = std::env::temp_dir().join(format!("keycap-scale-{}", std::process::id()));
    let mut profile = Profile::load_in(&dir).unwrap();
    profile.data["overlay_floating"] = json!("pet");
    profile.data["overlay_canvas_mode"] = json!("local");
    let mut app = App::new(Window::test_instance(), profile, None, true).unwrap();
    assert!(matches!(app.canvas_mode, CanvasMode::Bounded));
    let now = Instant::now();
    for (shared, hud) in [(1., 1.23), (0.55, 1.23), (1.35, 0.65)] {
        for mode in ["pet", "hud"] {
            let mut profile = Profile::load_in(&dir).unwrap();
            profile.data["overlay_floating"] = json!(mode);
            profile.data["keycap_ui_scale"] = json!(shared);
            profile.data["hud_scale"] = json!(hud);
            app.reload(profile, now).unwrap();
            let size = app.launch_settings.size("full_104", "K");
            assert_eq!(size.0, (108_f32 * shared).round() as u32);
            let height = app.hud.rect.bottom - app.hud.rect.top;
            if mode == "pet" {
                assert_eq!(
                    height,
                    View::new(Pose::default(), false, None, shared).base.1
                );
            } else {
                assert!((height as f32 - 76. * hud).abs() <= 1.);
            }
        }
    }
}

#[test]
fn bottom_drag_turns_after_a_round_trip_between_monitors() {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::UI::HiDpi::{
        DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext,
    };
    let dpi = unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let dir = std::env::temp_dir().join(format!("pet-seats-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut profile = Profile::load_in(&dir).unwrap();
    profile.data["overlay_floating"] = json!("pet");
    let mut app = App::new(
        Window::test_instance(),
        profile,
        Some(CanvasMode::Bounded),
        true,
    )
    .unwrap();
    let mut now = Instant::now();
    let settle = |app: &mut App, now: &mut Instant| {
        for _ in 0..40 {
            *now += Duration::from_millis(10);
            app.hud.pet.as_mut().unwrap().advance(*now);
            app.update_hud(false, *now).unwrap();
        }
    };
    let center = |app: &App| POINT {
        x: (app.hud.rect.left + app.hud.rect.right) / 2,
        y: (app.hud.rect.top + app.hud.rect.bottom) / 2,
    };
    for screen in [0, 1.min(app.desktop.screens.len() - 1), 0] {
        let r = app.desktop.screens[screen].work;
        let x = (r.left + r.right) / 2;
        let y = r.bottom - 42;
        println!(
            "screen {screen}, work area {},{} .. {},{}",
            r.left, r.top, r.right, r.bottom
        );
        app.hud.begin_drag(center(&app));
        for at in [
            POINT {
                x,
                y: (r.top + r.bottom) / 2,
            },
            POINT { x, y },
        ] {
            assert!(app.hud.drag_to(at, now));
            app.update_hud(true, now).unwrap();
            settle(&mut app, &mut now);
        }
        app.hud.finish_drag(&app.desktop, &mut app.profile).unwrap();
        settle(&mut app, &mut now);
        assert_eq!(app.hud.screen, screen);
        assert_eq!(app.hud.pet.as_ref().unwrap().dock, Dock::Bottom);
        let seat = center(&app);
        app.hud.begin_drag(seat);
        for dx in [75, -75, 75, -75] {
            assert!(app.hud.drag_to(
                POINT {
                    x: x + dx,
                    y: seat.y
                },
                now
            ));
            app.update_hud(true, now).unwrap();
            settle(&mut app, &mut now);
            let pose = app.hud.pet.as_ref().unwrap().pose;
            assert_eq!(pose.sit, 1.);
            assert_eq!(pose.yaw > 0., dx > 0);
            assert_eq!(center(&app).y, seat.y);
        }
        app.hud.finish_drag(&app.desktop, &mut app.profile).unwrap();
        settle(&mut app, &mut now);
        assert!(app.hud.pet.as_ref().unwrap().pose.yaw < 0.);
    }
    unsafe { SetThreadDpiAwarenessContext(dpi) };
}

#[test]
fn drag_previews_all_edges_releases_inside_and_restores_the_last_cap() {
    use windows_sys::Win32::Foundation::POINT;
    let dir = std::env::temp_dir().join(format!("pet-edge-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut profile = Profile::load_in(&dir).unwrap();
    profile.data["overlay_floating"] = json!("pet");
    profile.data["overlay_hud_has_saved_position"] = json!(false);
    profile.data["keycap_ui_scale"] = json!(1.);
    profile.data["hud_scale"] = json!(0.65);
    let mut app = App::new(
        Window::test_instance(),
        profile,
        Some(CanvasMode::Bounded),
        true,
    )
    .unwrap();
    assert!(app.renderer.last.is_none());
    let r = app.desktop.screens[app.hud.screen].work;
    let x = (r.left + r.right) / 2;
    let y = (r.top + r.bottom) / 2;
    let mut now = Instant::now();
    for (edge, u, v) in [
        (Dock::Bottom, x, r.bottom - 42),
        (Dock::Left, r.left + 62, y),
        (Dock::Right, r.right - 62, y),
        (Dock::Top, x, r.top + 52),
        (Dock::Free, x - (r.right - r.left) / 4, y),
        (Dock::Top, x, r.top + 52),
        (Dock::Free, x, y),
    ] {
        let press = POINT {
            x: (app.hud.rect.left + app.hud.rect.right) / 2,
            y: (app.hud.rect.top + app.hud.rect.bottom) / 2,
        };
        let left = edge == Dock::Top && u < press.x;
        app.hud.begin_drag(press);
        assert!(app.hud.drag_to(POINT { x: u, y: v }, now));
        app.update_hud(true, now).unwrap();
        assert_eq!(app.hud.pet.as_ref().unwrap().dock, edge);
        for _ in 0..22 {
            now += Duration::from_millis(10);
            app.hud.pet.as_mut().unwrap().advance(now);
            app.update_hud(false, now).unwrap();
        }
        if edge != Dock::Free {
            assert!(app.hud.pet.as_ref().unwrap().edge_offset().x > 12.);
        }
        if matches!(edge, Dock::Left | Dock::Right | Dock::Top) {
            let p = app.hud.pet.as_ref().unwrap().pose;
            assert!(p.grip[usize::from(!left)] > 0.85);
        }
        app.hud.finish_drag(&app.desktop, &mut app.profile).unwrap();
        for _ in 0..220 {
            now += Duration::from_millis(10);
            if now >= app.hud.pet.as_ref().unwrap().deadline() {
                app.hud.pet.as_mut().unwrap().advance(now);
                app.update_hud(false, now).unwrap();
            }
        }
        let pose = app.hud.pet.as_ref().unwrap().pose;
        let expected = if left {
            edge.rest().mirrored()
        } else {
            edge.rest()
        };
        assert_eq!(expected, pose);
        assert_eq!(app.hud.pet.as_ref().unwrap().edge_offset().x, 0.);
        let view = View::new(pose, false, None, 1.);
        let pivot = view.pivot() + V::new(app.hud.rect.left as f32, app.hud.rect.top as f32);
        let actual = match edge {
            Dock::Left => pivot.x - r.left as f32,
            Dock::Right => r.right as f32 - pivot.x,
            Dock::Top => pivot.y - r.top as f32,
            Dock::Bottom => r.bottom as f32 - pivot.y,
            Dock::Free => 0.,
        };
        assert!(
            (actual - edge.contact() * view.px).abs() < 1.,
            "{edge:?} {actual}"
        );
        if matches!(edge, Dock::Left | Dock::Right | Dock::Top) {
            let head = view.anchor() - view.pivot();
            let (s, c) = pose.roll.sin_cos();
            let wrist = |side: f32, angle: f32| {
                let x = side * 72. + 79. * angle.sin();
                let down = 79. * angle.cos() * ELEVATION.cos();
                V::new(x * c + down * s, down * c - x * s) * view.px
            };
            let l = wrist(-1., pose.left);
            let h = wrist(1., pose.right);
            let pad = 13. * view.px;
            let (window, _) = app.hud.window.snapshot().unwrap();
            if edge == Dock::Top {
                let (grip, free) = if left { (l, h) } else { (h, l) };
                assert_eq!(grip.x < 0., left);
                assert!((actual + grip.y - pad).abs() < 1. && free.y > 0.);
                assert_eq!(window.top, r.top);
            } else {
                let side = if edge == Dock::Right { 1. } else { -1. };
                assert_eq!(pose.grip, [1.; 2]);
                assert!(head.x * side < -30. && head.y < -10.);
                assert!(l.y * h.y < 0. && (l.y - h.y).abs() > 130.);
                for hand in [l, h] {
                    assert!((actual - hand.x * side - pad).abs() < 1.);
                }
                // The centre of the grey face, below the clear lid, must
                // sit on the clip line. Its front spans y=57..107 at z≈65.
                let face = (PIVOT - 82.) * ELEVATION.cos() + 65. * ELEVATION.sin();
                assert!((actual - face * s.abs() * view.px).abs() < 1.);
                if edge == Dock::Right {
                    assert_eq!(window.right, r.right);
                } else {
                    assert_eq!(window.left, r.left);
                }
            }
            let restored = App::new(
                Window::test_instance(),
                Profile::load_in(&dir).unwrap(),
                Some(CanvasMode::Bounded),
                true,
            )
            .unwrap();
            assert_eq!(restored.hud.screen, app.hud.screen);
            assert_eq!(restored.hud.pet.as_ref().unwrap().pose, pose);
            assert_eq!(restored.hud.rect.left, app.hud.rect.left);
            assert_eq!(restored.hud.rect.top, app.hud.rect.top);
            drop(restored);
            let along = if edge == Dock::Top { (24, 0) } else { (0, 24) };
            let before = app.hud.rect;
            // Slide along the edge partway through the twist or pendulum arc.
            now = app.hud.pet.as_ref().unwrap().deadline() + Duration::from_millis(910);
            app.advance_pet(now).unwrap();
            let during = app.hud.rect;
            let placement = app.hud.placement_rect();
            assert_eq!(
                (placement.top, placement.bottom),
                (before.top, before.bottom)
            );
            assert_ne!(app.hud.pet.as_ref().unwrap().pose, pose);
            let handle = POINT {
                x: pivot.x as i32,
                y: pivot.y as i32,
            };
            app.hud.begin_drag(handle);
            app.hud.drag_to(
                POINT {
                    x: handle.x + along.0,
                    y: handle.y + along.1,
                },
                now,
            );
            app.update_hud(true, now).unwrap();
            assert_eq!(app.hud.rect.left - during.left, along.0);
            assert_eq!(app.hud.rect.top - during.top, along.1);
            for _ in 0..35 {
                now += Duration::from_millis(10);
                app.advance_pet(now).unwrap();
            }
            assert_eq!(app.hud.rect.left - before.left, along.0);
            assert_eq!(app.hud.rect.top - before.top, along.1);
            app.hud.finish_drag(&app.desktop, &mut app.profile).unwrap();
        } else if edge == Dock::Bottom {
            let seat = (app.hud.rect.left, app.hud.rect.top);
            for right in [true, false] {
                app.hud.pet.as_mut().unwrap().turn_to(right, now);
                for _ in 0..31 {
                    now += Duration::from_millis(10);
                    app.hud.pet.as_mut().unwrap().advance(now);
                    app.update_hud(false, now).unwrap();
                    assert_eq!(seat, (app.hud.rect.left, app.hud.rect.top));
                    let p = app.hud.pet.as_ref().unwrap().pose;
                    assert_eq!(p.sit, 1.);
                    assert_eq!(p.kick, [1.37; 2]);
                }
                let pose = app.hud.pet.as_ref().unwrap().pose;
                assert_eq!(pose.yaw > 0., right);
                assert!(pose.resting());
            }
        }
        assert_eq!(app.profile.data["overlay_pet_edge"], edge.name());
    }
    let key = Key::new(32, 0, false);
    app.input(key, true, now).unwrap();
    let pressed = app.keys.mounted().unwrap();
    app.input(key, false, now).unwrap();
    assert_eq!(app.renderer.last.unwrap().sprite, pressed.sprite);
    app.hud.pet.as_mut().unwrap().advance(now + BARE);
    app.update_hud(false, now + BARE).unwrap();
    app.renderer.save_head(&app.profile).unwrap();
    drop(app);
    let profile = Profile::load_in(&dir).unwrap();
    let new = App::new(
        Window::test_instance(),
        profile,
        Some(CanvasMode::Bounded),
        true,
    )
    .unwrap();
    assert_eq!(new.renderer.last.unwrap().size, pressed.size);
    assert_eq!(new.profile.pet_head().unwrap().unwrap()["label"], "Space");
    drop(new);
    for f in [
        "keycap_profile.json",
        "keycap_profile.lock",
        "keycap_pet_head.json",
    ] {
        std::fs::remove_file(dir.join(f)).unwrap();
    }
    std::fs::remove_dir(dir).unwrap();
}

#[test]
fn wheel_up_and_down_have_a_real_downstroke_then_eject_once() {
    let dir = std::env::temp_dir().join(format!("pet-wheel-{}", std::process::id()));
    let mut profile = Profile::load_in(dir).unwrap();
    profile.data["overlay_floating"] = json!("pet");
    profile.data["overlay_pet_edge"] = json!("bottom");
    profile.data["mouse_input_enabled"] = json!(true);
    profile.data["keycap_ui_scale"] = json!(1.);
    profile.data["hud_scale"] = json!(1.45);
    let mut app = App::new(
        Window::test_instance(),
        profile,
        Some(CanvasMode::Bounded),
        true,
    )
    .unwrap();
    let mut start = Instant::now();
    let pose = |app: &App| app.hud.pet.as_ref().unwrap().drawn_pose().press;
    for code in [3, 4] {
        let initial = app.world.spawned;
        app.mouse_event(0, code, 0, start).unwrap();
        eprintln!(
            "滚轮 {code} 输入当帧飞出 {} 颗，行程 {:.3}",
            app.world.spawned - initial,
            pose(&app)
        );
        assert_eq!(app.world.spawned, initial);
        assert_eq!(app.keys.top(), Some(Key::mouse(code as u32)));
        let cap = app.keys.mounted().unwrap();
        let origin = app.world.hud_center;
        for ms in [10, 25, 40, 54, 60, 75, 120] {
            let now = start + Duration::from_millis(ms);
            app.advance_pet(now).unwrap();
            if ms == 25 {
                assert!((0.25..0.7).contains(&pose(&app)));
                app.mouse_event(0, code, 0, now).unwrap();
            }
            if ms == 54 {
                let travel = app.world.hud_center.y - origin.y;
                eprintln!("滚轮 {code} 下压 {travel:.2} 像素");
                assert!((9.5..10.2).contains(&travel));
                assert_eq!(app.world.spawned, initial);
            }
            if ms == 60 {
                assert_eq!(app.world.spawned, initial + 1);
                assert!(app.keys.top().is_none());
                assert_eq!(app.world.bodies.back().unwrap().sprite, cap.sprite);
                assert!(app.hud.pet.as_ref().unwrap().bare_until.is_some());
            }
            if ms == 120 {
                assert!(pose(&app) < 0.);
            }
        }
        for _ in 0..33 {
            app.world.step();
        }
        app.advance_pet(start + Duration::from_millis(350)).unwrap();
        assert_eq!(app.world.spawned, initial + 1);
        assert_eq!(pose(&app), 0.);
        assert!(app.hud.pet.as_ref().unwrap().bare_until.is_none());
        start += Duration::from_millis(410);
    }

    // Simulate a busy message loop receiving the next detent before it
    // has polled the previous release timer.
    let held = Key::new(0xa2, 29, false);
    app.input(held, true, start).unwrap();
    let start_count = app.world.spawned;
    for code in [3, 4, 3, 4, 3, 4] {
        app.mouse_event(0, code, 0, start).unwrap();
        assert_eq!(app.keys.top(), Some(Key::mouse(code as u32)));
        start += Duration::from_millis(70);
    }
    app.advance_pet(start).unwrap();
    assert_eq!(app.keys.top(), Some(held));
    assert_eq!(app.world.spawned, start_count + 6);
    assert!(app.wheel_release.is_empty());
    app.input(held, false, start).unwrap();

    app.mouse_event(0, 3, 0, start).unwrap();
    app.advance_pet(start + Duration::from_millis(28)).unwrap();
    assert!(!app.wheel_release.is_empty());
    app.say("你好", start + Duration::from_millis(30)).unwrap();
    let speaking = app.world.spawned;
    assert!(app.wheel_release.is_empty());
    assert!(app.keys.top().is_none());
    app.advance_pet(start + Duration::from_millis(85)).unwrap();
    app.mouse_event(0, 4, 0, start + Duration::from_millis(91))
        .unwrap();
    assert_eq!(app.world.spawned, speaking);
    assert!(app.wheel_release.is_empty());
}
