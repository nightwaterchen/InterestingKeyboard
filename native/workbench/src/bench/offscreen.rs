use super::*;
use super::layers::TextRow;
use crate::{
    Adjustment, Direction, PointerAction,
    bench::CapTile,
    canvas::{Bitmap, GdiRuntime},
    view::WorkbenchView,
};
use std::path::{Path, PathBuf};

fn take_tool(view: &mut WorkbenchView, rt: &mut GdiRuntime) {
    assert_eq!(view.bench.held_tool(), None);
    let r = view.bench.station_rect_public();
    click(view, rt, (r.x + 34., r.y + r.h + 40.));
    assert_eq!(view.bench.held_tool(), Some(view.bench.tool_public()));
}

fn point(rect: Rect) -> (f32, f32) {
    (rect.x + rect.w * 0.5, rect.y + rect.h * 0.5)
}

pub(super) fn pointer(
    view: &mut WorkbenchView,
    _rt: &mut GdiRuntime,
    (x, y): (f32, f32),
    event: i32,
) {
    let kind = match event {
        1 => PointerAction::PrimaryDown,
        2 => PointerAction::PrimaryUp,
        3 => PointerAction::SecondaryDown,
        4 => PointerAction::SecondaryUp,
        _ => PointerAction::Motion,
    };
    view.on_pointer(kind, x, y, false, false);
}

pub(super) fn click(view: &mut WorkbenchView, rt: &mut GdiRuntime, at: (f32, f32)) {
    let mut dummy = Bitmap {
        width: view.width.round() as u32,
        height: view.height.round() as u32,
        data: vec![0; (view.width.round() as usize) * (view.height.round() as usize)],
    };
    view.finish_flip();
    view.render(rt, &mut dummy, 1.0);
    for event in [0, 1, 2] {
        pointer(view, rt, at, event);
    }
}

pub(super) fn drag(view: &mut WorkbenchView, rt: &mut GdiRuntime, from: (f32, f32), to: (f32, f32)) {
    let mut dummy = Bitmap {
        width: view.width.round() as u32,
        height: view.height.round() as u32,
        data: vec![0; (view.width.round() as usize) * (view.height.round() as usize)],
    };
    view.finish_flip();
    view.render(rt, &mut dummy, 1.0);
    pointer(view, rt, from, 1);
    for step in 1..=8 {
        let fraction = step as f32 / 8.0;
        pointer(
            view,
            rt,
            (
                from.0 + (to.0 - from.0) * fraction,
                from.1 + (to.1 - from.1) * fraction,
            ),
            0,
        );
    }
    pointer(view, rt, to, 2);
}

fn control(view: &mut WorkbenchView, rt: &mut GdiRuntime, name: &str) -> (f32, f32) {
    let (width, height) = (view.width.round() as u32, view.height.round() as u32);
    let data = vec![0; (width * height) as usize];
    view.finish_flip();
    view.render(rt, &mut Bitmap { width, height, data }, 1.0);
    view.control(name).unwrap_or_else(|| panic!("没有可用的控件 {name}"))
}

fn press(view: &mut WorkbenchView, rt: &mut GdiRuntime, name: &str) {
    let at = control(view, rt, name);
    click(view, rt, at);
}

fn ctrl_click(view: &mut WorkbenchView, (x, y): (f32, f32)) {
    view.on_pointer(PointerAction::PrimaryDown, x, y, false, true);
    view.on_pointer(PointerAction::PrimaryUp, x, y, false, true);
}

// Turn the guide on and drag both of its ends into place.
fn draw_guide(view: &mut WorkbenchView, rt: &mut GdiRuntime, ends: [(f32, f32); 2]) {
    if view.bench.typeset.as_ref().unwrap().line.is_none() {
        press(view, rt, "Typeset(Path(true))");
    }
    for (i, to) in ends.into_iter().enumerate() {
        let ((x, y), unit) = view.bench.type_projection();
        let p = view.bench.typeset.as_ref().unwrap().line.unwrap()[i];
        drag(view, rt, (x + p.0 * unit, y + p.1 * unit), to);
    }
}

fn screenshot(
    view: &mut WorkbenchView,
    rt: &mut GdiRuntime,
    dir: &Path,
    name: &str,
    width: u32,
    height: u32,
) -> Bitmap {
    view.resize(width as f32, height as f32);
    view.finish_flip();
    let mut frame = Bitmap {
        width,
        height,
        data: vec![0; (width * height) as usize],
    };
    view.render(rt, &mut frame, 1.0);
    let data = frame.to_rgb8();
    assert!(
        data.chunks_exact(3).any(|p| p != &data[..3]),
        "empty screenshot {name}"
    );
    image::save_buffer(dir.join(name), &data, width, height, image::ColorType::Rgb8).unwrap();
    frame
}

fn settle(view: &mut WorkbenchView, seconds: f32) {
    let steps = (seconds / 0.016).ceil().max(1.0) as usize;
    for _ in 0..steps {
        view.tick(0.016);
    }
}

fn run_prepare_motion_checks(
    view: &mut WorkbenchView,
    rt: &mut GdiRuntime,
    out: &Path,
    space: (f32, f32),
) {
    let tray = point(view.bench.board_state.tray_rect(6));
    let work = point(view.bench.board_state.station_rect());
    let seat_x = tray.0;
    let center_x = |tile: &CapTile| tile.x + tile.w * 0.5;
    let same = |a: f32, b: f32| (a - b).abs() < 0.25;

    let ordinary = point(
        view.bench
            .board_state
            .slots
            .iter()
            .find(|slot| slot.id == "K")
            .unwrap()
            .rect,
    );
    let ordinary_slot = (COPY_SLOTS..view.bench.prepare_box.cells.len())
        .find(|&i| view.bench.prepare_box.cells[i].is_none())
        .unwrap();
    let ordinary_tray = point(view.bench.board_state.tray_rect(ordinary_slot));
    drag(view, rt, ordinary, ordinary_tray);
    assert!(
        view.bench.prepare_box.cells[ordinary_slot].is_some()
            && view.bench.hand.held.is_none()
    );
    assert!(view.bench.prepare_insert.is_none() && !view.bench.prepare_motion_active);
    click(view, rt, ordinary_tray);
    assert!(
        view.bench.prepare_box.cells[ordinary_slot].is_none() && view.bench.floating.is_some()
    );
    assert!(!view.bench.prepare_motion_active);
    pointer(view, rt, work, 0);
    // A full repaint during the return must show the same bare switch
    // and moving cap as the incremental path, through the landing frame.
    let mut patch = Bitmap {
        width: 2160,
        height: 1020,
        data: vec![0; 2160 * 1020],
    };
    let mut reference = patch.clone();
    let mut check_return = |view: &mut WorkbenchView, rt: &mut GdiRuntime| {
        view.render(rt, &mut patch, 1.5);
        pointer(view, rt, work, 3);
        assert!(view.flight.is_some() && view.only_caps_changed());
        assert!(view.bench.hand.held.is_none() && !view.bench.is_lifted("K"));
        for frame in 0..=11 {
            if frame == 2 {
                pointer(view, rt, work, 4);
            }
            if frame > 0 {
                assert!(view.tick(0.016));
            }
            assert_eq!(view.bench.return_target().is_some(), frame < 11);
            let key = view
                .bench
                .caps
                .iter()
                .find(|cap| {
                    cap.on_board
                        && same(cap.x + cap.w * 0.5, ordinary.0)
                        && same(cap.y + cap.h * 0.5, ordinary.1)
                })
                .unwrap();
            assert_eq!(key.bare_switch, frame < 11);
            assert!(view.only_caps_changed() && view.render_caps(rt, &mut patch, 1.5));
            view.render(rt, &mut reference, 1.5);
            if let Some(i) = patch
                .data
                .iter()
                .zip(&reference.data)
                .position(|(a, b)| a != b)
            {
                panic!(
                    "return frame {frame} differs at ({}, {})",
                    i % 2160,
                    i / 2160
                );
            }
        }
        assert!(view.flight.is_none());
        assert!(!view.bench.at_station);
    };
    check_return(view, rt);
    pointer(view, rt, ordinary, 0);
    pointer(view, rt, ordinary, 1);
    pointer(view, rt, work, 0);
    pointer(view, rt, work, 2);
    assert!(view.bench.at_station);
    check_return(view, rt);

    drag(view, rt, space, tray);
    assert!(view.bench.prepare_box.cells[6].as_ref().unwrap().ratio > 6.0);
    let start = view.bench.prepare_insert.clone().unwrap();
    assert!(start.w > start.h * 6.0);
    assert!(same(start.x + start.w * view.bench.hand.grab.0, tray.0));
    assert!(same(start.y + start.h * view.bench.hand.grab.1, tray.1));
    assert!(view.bench.caps[view.bench.prepare_rows[6].unwrap()].hiding);
    screenshot(view, rt, out, "04a-space-release.png", 1440, 680);

    view.bench.tick_prepare_motion(0.05);
    let turning = view.bench.prepare_insert.clone().unwrap();
    assert!(turning.w > start.h && turning.h > start.h * 2.0);
    screenshot(view, rt, out, "04b-space-turning.png", 1440, 680);

    view.bench.tick_prepare_motion(0.06);
    let aligned = view.bench.prepare_insert.clone().unwrap();
    assert!(same(center_x(&aligned), seat_x) && aligned.h > aligned.w * 6.0);
    assert_eq!(aligned.clip_bottom, 0.0);
    view.bench.tick_prepare_motion(0.09);
    let lifting = view.bench.prepare_insert.clone().unwrap();
    assert!(same(center_x(&lifting), seat_x) && lifting.y < aligned.y);
    assert!(lifting.y + lifting.h > TRAY_CUT && lifting.clip_bottom == 0.0);
    screenshot(view, rt, out, "04c-space-insert-lift.png", 1440, 680);

    view.bench.tick_prepare_motion(0.081);
    let lip = view.bench.prepare_insert.clone().unwrap();
    assert!(same(lip.y + lip.h, TRAY_CUT));
    assert_eq!(lip.clip_bottom, TRAY_CUT);
    view.bench.tick_prepare_motion(0.13);
    let inserting = view.bench.prepare_insert.clone().unwrap();
    assert!(same(center_x(&inserting), seat_x) && inserting.y > lip.y);
    assert!(inserting.y + inserting.h > TRAY_CUT && inserting.clip_bottom == TRAY_CUT);
    screenshot(view, rt, out, "04d-space-inserting.png", 1440, 680);

    pointer(view, rt, work, 0);
    view.bench.tick_prepare_motion(0.15);
    let at_rest = view.bench.caps[view.bench.prepare_rows[6].unwrap()].clone();
    assert!(view.bench.prepare_insert.is_none() && !at_rest.hiding && same(center_x(&at_rest), seat_x));
    assert!(same(at_rest.w, view.bench.board_state.tray_rect(6).w));
    assert!(at_rest.h > at_rest.w * 6. && at_rest.clip_bottom == TRAY_CUT);
    assert!(same(at_rest.lift, 0.0));
    screenshot(view, rt, out, "04-space-in-tray.png", 1440, 680);

    let inserted_image = image::open(out.join("04d-space-inserting.png"))
        .unwrap()
        .to_rgb8();
    let resting_image = image::open(out.join("04-space-in-tray.png"))
        .unwrap()
        .to_rgb8();
    let x = seat_x.round() as u32;
    assert!(
        (31..61).any(|y| inserted_image.get_pixel(x, y) != resting_image.get_pixel(x, y)),
        "the animated cap should be drawn above the lip in the real frame"
    );
    assert!(
        (138..164).all(|y| inserted_image.get_pixel(x, y) == resting_image.get_pixel(x, y)),
        "the animated cap must not obscure the lip or the box beneath it"
    );

    // Compare the independent preparation-box repaint with the full window
    // at fractional DPI, including the header, lip and vacated socket.
    pointer(view, rt, tray, 0);
    view.render(rt, &mut patch, 1.5);
    let mut check_patch = |view: &mut WorkbenchView, rt: &mut GdiRuntime, patch: &mut Bitmap| {
        assert!(view.only_caps_changed());
        assert!(view.render_caps(rt, patch, 1.5));
        view.render(rt, &mut reference, 1.5);
        if let Some(i) = patch
            .data
            .iter()
            .zip(&reference.data)
            .position(|(a, b)| a != b)
        {
            panic!("preparation patch differs at ({}, {})", i % 2160, i / 2160);
        }
    };
    for _ in 0..10 {
        if view.tick(0.016) {
            check_patch(view, rt, &mut patch);
        }
    }
    let hovered = view.bench.caps[view.bench.prepare_rows[6].unwrap()].clone();
    assert!(same(hovered.lift, at_rest.h * 0.5));
    pointer(view, rt, tray, 1);
    // A short tug keeps the lower end behind the lip.
    pointer(view, rt, (tray.0, tray.1 - 6.0), 0);
    check_patch(view, rt, &mut patch);
    let manual = view.bench.floating.clone().unwrap();
    assert!(same(manual.y, at_rest.y - hovered.lift - 6.0));
    assert!(same(center_x(&manual), seat_x) && manual.clip_bottom == TRAY_CUT);

    let remaining = manual.y + manual.h - TRAY_CUT;
    let above = (tray.0, tray.1 - 6. - remaining - 3.);
    pointer(view, rt, above, 0);
    let raised = view.bench.floating.as_ref().unwrap();
    assert!(same(raised.y + raised.h, TRAY_CUT - 2.0) && raised.clip_bottom == 0.0);
    for kind in [3, 4, 2] {
        pointer(view, rt, above, kind);
    }
    assert!(view.bench.prepare_box.cells[6].is_none() && view.bench.hand.held.is_none());
    assert!(view.bench.floating.is_none() && !view.bench.is_lifted("Space"));
    settle(view, 0.35);

    // Turn while still holding the mouse. Retreat, approach again, and release
    // at the displayed angle instead of restarting from a horizontal cap.
    pointer(view, rt, space, 1);
    pointer(view, rt, tray, 0);
    view.render(rt, &mut patch, 1.5);
    for _ in 0..4 {
        assert!(view.tick(0.016));
        check_patch(view, rt, &mut patch);
    }
    let rotating = view.bench.floating.as_ref().unwrap();
    assert!(rotating.w > 100. && rotating.h > 100.);
    assert!(view.bench.prepare_box.cells[6].is_none());
    screenshot(view, rt, out, "drag-turn.png", 1440, 680);
    pointer(view, rt, work, 0);
    view.tick(0.16);
    let horizontal = view.bench.floating.as_ref().unwrap();
    assert!(horizontal.w > 6. * horizontal.h);
    pointer(view, rt, tray, 0);
    view.tick(0.16);
    let upright = view.bench.floating.clone().unwrap();
    assert!(upright.h > 6. * upright.w && !view.bench.prepare_motion_active);
    screenshot(view, rt, out, "drag-upright.png", 1440, 680);
    pointer(view, rt, tray, 2);
    let resumed = view.bench.prepare_insert.as_ref().unwrap();
    assert!(same(resumed.x, upright.x) && same(resumed.y, upright.y));
    assert!(same(resumed.w, upright.w) && same(resumed.h, upright.h));
    view.bench.tick_prepare_motion(0.55);
    assert!(view.bench.prepare_insert.is_none());
    pointer(view, rt, tray, 1);
    let down = (tray.0 + 7.0, tray.1 + 22.0);
    pointer(view, rt, down, 0);
    let extraction_start = view.bench.floating.clone().unwrap();
    view.bench.tick_prepare_motion(0.07);
    let extracting = view.bench.floating.clone().unwrap();
    assert!(extracting.y < extraction_start.y);
    assert!(same(center_x(&extracting), seat_x) && extracting.clip_bottom == TRAY_CUT);
    assert!(extracting.h > extracting.w * 6.0);
    screenshot(view, rt, out, "04e-space-extract-lift.png", 1440, 680);

    pointer(view, rt, work, 0);
    pointer(view, rt, work, 2);
    assert!(!view.bench.at_station && view.bench.floating.is_some());
    view.bench.tick_prepare_motion(0.071);
    let clear = view.bench.floating.clone().unwrap();
    assert!(clear.y < 0.0 && same(clear.y + clear.h, TRAY_CUT - 2.) && clear.clip_bottom == 0.0);
    assert!(same(clear.w, at_rest.w));
    assert!(same(center_x(&clear), seat_x) && clear.h > clear.w * 6.0);
    screenshot(view, rt, out, "04f-space-clear-of-lip.png", 1440, 680);

    view.bench.tick_prepare_motion(0.09);
    let following = view.bench.floating.clone().unwrap();
    assert!(following.y > clear.y && following.clip_bottom == 0.0);
    screenshot(view, rt, out, "04g-space-follow.png", 1440, 680);

    view.bench.tick_prepare_motion(0.10);
    assert!(view.bench.at_station && view.bench.floating.is_none());
    assert!(!view.bench.prepare_motion_active && view.bench.prepare_box.cells[6].is_none());
    screenshot(view, rt, out, "04h-space-at-station.png", 1440, 680);

    println!(
        "长键回放通过：入盒转竖、对槽、齐沿、下插；上提脱沿、跟手、提前松手和右键取消。普通键即时取放。"
    );
}

fn copy_fixture(source: &Path, destination: &Path) {
    std::fs::create_dir_all(destination).unwrap();
    for item in std::fs::read_dir(source).unwrap() {
        let item = item.unwrap();
        let kind = item.file_type().unwrap();
        if kind.is_file() {
            std::fs::copy(item.path(), destination.join(item.file_name())).unwrap();
        } else if kind.is_dir()
            && matches!(
                item.file_name().to_str(),
                Some("keycap_fonts" | "keycap_patterns")
            )
        {
            copy_fixture(&item.path(), &destination.join(item.file_name()));
        }
    }
}

pub(super) fn output_root() -> std::path::PathBuf {
    std::env::var_os("KEYCAP_WORKBENCH_OFFSCREEN_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            std::env::var_os("CARGO_TARGET_DIR")
                .map(std::path::PathBuf::from)
                .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("target"))
                .join("workbench-offscreen")
        })
}

#[test]
fn copy_slots_keep_the_original_and_paint_target_legends() {
    let dir = output_root().join(new_id("copy"));
    let mut rt = GdiRuntime::new().unwrap();
    let mut bench = Bench::open_in(&dir).unwrap();
    let layout = "full_104";
    let style = json!({
        "material":"metal", "color":"#607d95", "font_text":"原字", "font_text_custom":true,
        "font_mode":"text_layers",
        "text_layers":[{"text":"原字","font_size":23,"color":"#ffd841","rotation":0.25}],
        "type_marks":[{"text":"k","text_logic":"lower"}],
        "arrange_marks":[{"text":"原字","arrangement_tokens":"原字"}],
        "stamps":[{"stamp_type":"pattern_image","image_path":"print://test.png"}],
    });
    bench.install_style(layout, "source", style);
    bench.profile.assign(layout, "K", "source");
    bench.save_profile();
    let mut view = WorkbenchView::new(bench);
    view.resize(1440., 680.);
    let key = |id: &str| point(view.bench.board_state.slots.iter().find(|s| s.id == id).unwrap().rect);
    let (k, a, s, d, space) = (key("K"), key("A"), key("S"), key("D"), key("Space"));
    let tray = point(view.bench.board_state.tray_rect(0));
    let bindings = view.bench.files.library["bindings"].clone();
    drag(&mut view, &mut rt, k, tray);
    let original = view.bench.prepare_box.cells[0].clone();
    assert!(original.is_some() && view.bench.is_lifted("K"));
    click(&mut view, &mut rt, tray);
    assert!(view.bench.prepare_box.cells[0].is_none() && view.bench.is_lifted("K"));
    click(&mut view, &mut rt, a);
    assert!(view.bench.floating.is_some());
    pointer(&mut view, &mut rt, s, 1);
    for at in [d, space, s, k] {
        pointer(&mut view, &mut rt, at, 0);
    }
    pointer(&mut view, &mut rt, k, 2);
    assert!(view.bench.floating.is_some() && view.bench.is_lifted("K"));
    let saved = Profile::load_in(&dir).unwrap();
    let keys = &saved.data["assignments"][layout];
    assert_eq!(keys["K"], "source");
    for id in ["A", "S", "D", "Space"] {
        assert_eq!(keys[id], keys["A"]);
        let style = saved.style(layout, id).unwrap();
        assert_eq!(style["text_layers"][0]["text"], id.to_uppercase());
        assert_eq!(style["text_layers"][0]["font_size"], 23);
        assert_eq!(style["text_layers"][0]["color"], "#ffd841");
        assert_eq!(style["arrange_marks"][0]["text"], id.to_uppercase());
        assert_eq!(style["type_marks"][0]["text"], id.to_lowercase());
        assert_eq!(style["stamps"][0]["image_path"], "print://test.png");
        assert_eq!(style["material"], "metal");
        assert!(style.get("width_units").is_none());
        let slot = view.bench.board_state.slots.iter().find(|s| s.id == id).unwrap();
        assert_eq!(view.bench.cap_for_slot(slot).unwrap().ratio > 6., id == "Space");
    }
    assert_eq!(bindings, view.bench.files.library["bindings"]);
    assert!(view.on_key("\u{1b}"));
    assert!(view.bench.prepare_box.cells[0] == original && view.bench.floating.is_none());
    click(&mut view, &mut rt, (1154., 91.));
    assert_eq!(view.bench.profile.data["assignments"][layout]["A"], keys["A"]);
    for id in ["S", "D", "Space"] {
        assert_ne!(view.bench.profile.data["assignments"][layout][id], keys[id]);
    }
    click(&mut view, &mut rt, (1212., 91.));
    assert_eq!(&view.bench.profile.data["assignments"][layout], keys);
    click(&mut view, &mut rt, tray);
    pointer(&mut view, &mut rt, d, 3);
    assert!(view.bench.prepare_box.cells[0] == original && view.bench.is_lifted("K"));
    pointer(&mut view, &mut rt, tray, 3);
    assert!(!view.bench.is_lifted("K") && view.bench.prepare_box.cells[0].is_none());
    assert_eq!(view.bench.profile.style(layout, "K").unwrap()["text_layers"][0]["text"], "原字");
}

#[test]
fn copy_slots_long_drag_and_early_press_are_single_strokes() {
    let dir = output_root().join(new_id("copy-long"));
    let mut rt = GdiRuntime::new().unwrap();
    let mut view = WorkbenchView::new(Bench::open_in(&dir).unwrap());
    view.resize(1440., 680.);
    let key = |id: &str| point(view.bench.board_state.slots.iter().find(|s| s.id == id).unwrap().rect);
    let (space, a, s, d) = (key("Space"), key("A"), key("S"), key("D"));
    let tray = point(view.bench.board_state.tray_rect(3));
    let ordinary = point(view.bench.board_state.tray_rect(4));
    let before = view.bench.profile.data["assignments"].clone();
    drag(&mut view, &mut rt, space, tray);
    settle(&mut view, 0.6);
    for click_first in [false, true] {
        if click_first {
            click(&mut view, &mut rt, tray);
            pointer(&mut view, &mut rt, a, 1);
        } else {
            pointer(&mut view, &mut rt, tray, 1);
            pointer(&mut view, &mut rt, a, 0);
        }
        pointer(&mut view, &mut rt, s, 0);
        pointer(&mut view, &mut rt, d, 2);
        settle(&mut view, 0.5);
        assert!(view.bench.floating.is_some() && view.bench.is_lifted("Space"));
        let saved = Profile::load_in(&dir).unwrap();
        for id in ["A", "S", "D"] {
            assert!(saved.style("full_104", id).is_some());
        }
        click(&mut view, &mut rt, (1154., 91.));
        assert!(view.bench.prepare_box.cells[3].is_some() && !view.bench.holding_cap());
        assert_eq!(view.bench.profile.data["assignments"], before);
    }
    drag(&mut view, &mut rt, tray, ordinary);
    settle(&mut view, 1.);
    click(&mut view, &mut rt, ordinary);
    pointer(&mut view, &mut rt, a, 3);
    assert!(!view.bench.is_lifted("Space") && view.bench.preparation_count() == 0);
}

#[test]
fn history_tray_spray_return_and_branch() {
    let dir = output_root().join(new_id("history"));
    let mut rt = GdiRuntime::new().unwrap();
    let mut view = WorkbenchView::new(Bench::open_in(&dir).unwrap());
    view.resize(1440., 680.);
    let key = point(view.bench.board_state.slots.iter().find(|s| s.id == "K").unwrap().rect);
    let tray = point(view.bench.board_state.tray_rect(2));
    let station = point(view.bench.board_state.station_rect());
    let brush = point(view.bench.board_state.tool_rect(Tool::Color));
    let undo = (1154., 91.);
    let redo = (1212., 91.);
    let original = view.bench.profile.data["assignments"].clone();
    assert_eq!(view.bench.history_buttons(), (false, false));
    click(&mut view, &mut rt, undo);
    drag(&mut view, &mut rt, key, tray);
    assert_eq!(view.bench.history_buttons(), (true, false));
    click(&mut view, &mut rt, undo);
    assert!(!view.bench.is_lifted("K") && view.bench.preparation_count() == 0);
    assert_eq!(view.bench.history_buttons(), (false, true));
    click(&mut view, &mut rt, redo);
    assert!(view.bench.prepare_box.cells[2].is_some() && view.bench.is_lifted("K"));
    click(&mut view, &mut rt, tray);
    assert!(view.bench.floating.is_some());
    click(&mut view, &mut rt, undo);
    assert!(view.bench.prepare_box.cells[2].is_some() && view.bench.floating.is_none());
    // Two separate clicks used to restore a floating cap on undo.
    click(&mut view, &mut rt, tray);
    click(&mut view, &mut rt, station);
    assert!(view.bench.at_station && view.bench.preparation_count() == 0);
    click(&mut view, &mut rt, undo);
    assert!(view.bench.prepare_box.cells[2].is_some() && !view.bench.at_station);
    assert!(!view.bench.holding_cap() && view.bench.floating.is_none());
    click(&mut view, &mut rt, redo);
    assert!(view.bench.at_station && view.bench.preparation_count() == 0);
    assert!(!view.bench.holding_cap() && view.bench.floating.is_none());
    assert_eq!(view.bench.history_buttons(), (true, false));
    click(&mut view, &mut rt, brush);
    take_tool(&mut view, &mut rt);
    let before = view.bench.processing.pattern_cap().unwrap().style.clone();
    pointer(&mut view, &mut rt, station, 1);
    for i in 1..=10 {
        pointer(&mut view, &mut rt, (station.0 + i as f32, station.1), 0);
        view.tick(0.016);
    }
    pointer(&mut view, &mut rt, station, 2);
    let painted = view.bench.processing.pattern_cap().unwrap().style.clone();
    assert_ne!(painted, before);
    click(&mut view, &mut rt, undo);
    assert_eq!(view.bench.processing.pattern_cap().unwrap().style, before);
    click(&mut view, &mut rt, redo);
    assert_eq!(view.bench.processing.pattern_cap().unwrap().style, painted);
    for kind in [3, 4, 3, 4] {
        pointer(&mut view, &mut rt, station, kind);
    }
    assert!(view.flight.is_some() && !view.bench.at_station);
    let saved = Profile::load_in(&dir).unwrap();
    let id = saved.data["assignments"]["full_104"]["K"].as_str().unwrap();
    assert_eq!(
        saved.style_by_id("full_104", id).unwrap()["spray"],
        painted["spray"]
    );
    click(&mut view, &mut rt, undo);
    assert!(view.flight.is_none() && view.bench.at_station && view.bench.is_lifted("K"));
    assert_eq!(view.bench.processing.pattern_cap().unwrap().style, painted);
    let restored = Profile::load_in(&dir).unwrap();
    assert_eq!(restored.data["assignments"], original);
    assert!(restored.style_by_id("full_104", id).is_none());
    click(&mut view, &mut rt, redo);
    assert!(!view.bench.at_station && !view.bench.is_lifted("K"));
    assert_eq!(
        Profile::load_in(&dir).unwrap().data["layout_custom_styles"],
        saved.data["layout_custom_styles"]
    );
    click(&mut view, &mut rt, undo);
    click(&mut view, &mut rt, undo);
    assert_eq!(view.bench.processing.pattern_cap().unwrap().style, before);
    click(&mut view, &mut rt, undo);
    assert!(view.bench.prepare_box.cells[2].is_some() && !view.bench.at_station);
}

#[test]
fn history_long_key_early_release_text_and_pattern_tray() {
    let dir = output_root().join(new_id("history-long"));
    let mut rt = GdiRuntime::new().unwrap();
    let mut view = WorkbenchView::new(Bench::open_in(&dir).unwrap());
    view.resize(1440., 680.);
    let space = point(view.bench.board_state.slots.iter().find(|s| s.id == "Space").unwrap().rect);
    let tray = point(view.bench.board_state.tray_rect(3));
    let station = point(view.bench.board_state.station_rect());
    let pattern = point(view.bench.board_state.tool_rect(Tool::Pattern));
    let undo = (1154., 91.);
    let redo = (1212., 91.);
    drag(&mut view, &mut rt, space, tray);
    settle(&mut view, 0.6);
    drag(&mut view, &mut rt, tray, station);
    assert!(view.bench.floating.is_some());
    click(&mut view, &mut rt, undo);
    assert!(view.bench.prepare_box.cells[3].is_some() && !view.bench.at_station);
    click(&mut view, &mut rt, redo);
    assert!(view.bench.at_station && view.bench.preparation_count() == 0);
    let initial = view.bench.lettering.tokens.clone();
    view.active_field = Some(crate::view::FieldId::LetteringTokens);
    for ch in "测试".chars() {
        assert!(view.on_char(ch));
    }
    settle(&mut view, 0.05);
    click(&mut view, &mut rt, undo);
    assert_eq!(view.bench.lettering.tokens, initial);
    assert!(!view.bench.lettering.pending);
    click(&mut view, &mut rt, redo);
    assert_eq!(view.bench.lettering.tokens, format!("{initial}测试"));
    assert!(view.bench.lettering.pending);
    click(&mut view, &mut rt, undo);
    click(&mut view, &mut rt, pattern);
    assert_eq!(view.bench.pattern_count, 1);
    click(&mut view, &mut rt, undo);
    assert!(view.bench.prepare_box.cells[3].is_some() && view.bench.pattern_count == 0);
    click(&mut view, &mut rt, redo);
    assert!(view.bench.at_station && view.bench.pattern_count == 1);
    assert!(view.bench.is_lifted("Space"));
}

#[test]
fn history_library_records_restore_after_reload() {
    let dir = output_root().join(new_id("history-libraries"));
    let mut rt = GdiRuntime::new().unwrap();
    let mut view = WorkbenchView::new(Bench::open_in(&dir).unwrap());
    view.resize(1440., 680.);
    let undo = (1154., 91.);
    let redo = (1212., 91.);
    let fonts = crate::fonts::titles_in(&dir).unwrap();
    let font = Path::new(env!("CARGO_MANIFEST_DIR")).join("../appearance/assets/OpenSans-SemiBold.ttf");
    view.edit(false, |v| {
        v.bench.remember_fonts();
        v.bench.import_font(&font);
    });
    view.finish_bench();
    let imported = crate::fonts::titles_in(&dir).unwrap();
    assert_eq!(imported.len(), fonts.len() + 1);
    click(&mut view, &mut rt, undo);
    assert_eq!(crate::fonts::titles_in(&dir).unwrap(), fonts);
    click(&mut view, &mut rt, redo);
    assert_eq!(crate::fonts::titles_in(&dir).unwrap(), imported);
    let original = view.bench.files.presets.clone();
    // 182 px device selector, 6 px gutter, then the 92 px save button.
    let save = (view.bench.board_rect_public().x + 182. + 6. + 46., 91.);
    click(&mut view, &mut rt, save);
    assert_eq!(view.bench.modal_public(), Modal::SavePreset);
    assert!(view.on_paste("撤销测试"));
    assert!(view.on_char('\r'));
    let saved = Files::load_in(&dir).unwrap().presets;
    assert_ne!(original, saved);
    click(&mut view, &mut rt, undo);
    assert_eq!(Files::load_in(&dir).unwrap().presets, original);
    click(&mut view, &mut rt, redo);
    assert_eq!(Files::load_in(&dir).unwrap().presets, saved);
}

#[test]
fn history_binding_and_eraser_are_reversible_in_compact_toolbar() {
    let dir = output_root().join(new_id("history-extras"));
    let mut rt = GdiRuntime::new().unwrap();
    let mut view = WorkbenchView::new(Bench::open_in(&dir).unwrap());
    view.resize(985., 650.);
    let undo = (714., 91.);
    let redo = (762., 91.);
    click(&mut view, &mut rt, (835., 91.));
    assert!(view.bench.binding_target().is_some());
    assert!(view.on_key("q"));
    let bound = view.bench.files.library.clone();
    assert_eq!(view.bench.board_state.slots[104].binding, "Q");
    click(&mut view, &mut rt, (924., 91.));
    let extra = point(view.bench.board_state.slots[104].rect);
    click(&mut view, &mut rt, extra);
    let bare = view.bench.files.library.clone();
    assert_ne!(bound, bare);
    click(&mut view, &mut rt, extra);
    assert_eq!(view.bench.board_state.slots.len(), 104);
    click(&mut view, &mut rt, undo);
    assert!(view.eraser_active());
    assert_eq!(view.bench.files.library, bare);
    click(&mut view, &mut rt, undo);
    assert_eq!(view.bench.files.library, bound);
    click(&mut view, &mut rt, undo);
    assert_eq!(view.bench.board_state.slots[104].binding, "");
    assert!(!view.bench.waiting_for_binding());
    click(&mut view, &mut rt, undo);
    assert_eq!(view.bench.board_state.slots.len(), 104);
    assert_eq!(view.bench.history_buttons(), (false, true));
    for _ in 0..2 {
        click(&mut view, &mut rt, redo);
    }
    assert_eq!(Files::load_in(&dir).unwrap().library, bound);
    click(&mut view, &mut rt, redo);
    assert_eq!(Files::load_in(&dir).unwrap().library, bare);
    click(&mut view, &mut rt, redo);
    assert_eq!(view.bench.board_state.slots.len(), 104);
    assert_eq!(view.bench.history_buttons(), (true, false));
}

fn assert_original_layout(view: &WorkbenchView) {
    let state = &view.bench;
    let items = &state.processing.pattern_tray.items;
    let source = |item: &super::pattern_tray::Item| {
        let id = &item.cap.origin.as_ref().unwrap().slot;
        state.board_state.slots.iter().find(|s| &s.id == id).unwrap().fitted
    };
    let a = point(source(&items[0]));
    let b = items[0].center;
    let scale = state.processing.pattern_tray.fitted_unit(state.pattern_bounds())
        / state.board_state.slots[0].fitted.w;
    for item in items {
        let p = point(source(item));
        assert!((item.center.0 - b.0 - (p.0 - a.0) * scale).abs() < 0.01, "{}", item.cap.legend);
        assert!((item.center.1 - b.1 - (p.1 - a.1) * scale).abs() < 0.01, "{}", item.cap.legend);
    }
}

#[test]
fn line_select_intersection_stages_only_the_preview_and_undoes_in_one_step() {
    let dir = output_root().join(new_id("lines"));
    std::fs::create_dir_all(&dir).unwrap();
    println!("分区与浅盘截图 {}", dir.display());
    let mut rt = GdiRuntime::new().unwrap();
    let mut v = WorkbenchView::new(Bench::open_in(&dir).unwrap());
    v.settings.dark = false;
    v.settings.english = false;
    v.resize(1440., 680.);
    let board = v.bench.board_rect_public();
    let (cx, cy) = point(board);
    let start = (board.x + 32., 91.);
    let original = v.bench.profile.data["assignments"].clone();
    let positions = v.bench.board_state.slots.iter().map(|s| s.rect).collect::<Vec<_>>();
    click(&mut v, &mut rt, start);
    drag(&mut v, &mut rt, (cx + 40., cy + 80.), (cx - 40., cy - 80.));
    // A short horizontal stroke through empty plate space spans the entire board.
    let y = cy - 11.;
    drag(&mut v, &mut rt, (board.x + 4., y), (board.x + 16., y));
    assert_eq!(positions, v.bench.board_state.slots.iter().map(|s| s.rect).collect::<Vec<_>>());
    assert_eq!(v.bench.history_buttons(), (false, false));
    assert_eq!(v.bench.pattern_count, 0);
    assert!(!v.bench.holding_cap());
    let expected: Vec<_> = v.bench.board_state.slots.iter().filter(|s| {
        let (px, py) = point(s.rect);
        py >= y && px <= cx + (py - cy) * 0.5
    }).map(|s| s.id.clone()).collect();
    assert!(expected.len() > 16 && expected.iter().any(|id| id == "Space"));
    let choose = (cx - 160., cy + 55.);
    pointer(&mut v, &mut rt, choose, 0);
    screenshot(&mut v, &mut rt, &dir, "preview.png", 1440, 680);
    click(&mut v, &mut rt, choose);
    assert_eq!(v.bench.pattern_count, expected.len());
    assert_eq!(v.bench.pattern_selection, expected.len());
    assert_eq!(v.bench.caps.iter().filter(|c| c.bare_switch).count(), expected.len());
    let staged = |v: &WorkbenchView| v.bench.processing.pattern_tray.items.iter().map(|item|
        (item.cap.origin.as_ref().unwrap().slot.clone(), item.center)
    ).collect::<Vec<_>>();
    let first = staged(&v);
    assert_original_layout(&v);
    assert_eq!(first.iter().map(|(id, _)| id.clone()).collect::<Vec<_>>(), expected);
    screenshot(&mut v, &mut rt, &dir, "tray.png", 1440, 680);
    click(&mut v, &mut rt, (1154., 91.));
    assert_eq!(v.bench.pattern_count, 0);
    assert_eq!(v.bench.history_buttons(), (false, true));
    assert!(!v.bench.caps.iter().any(|c| c.bare_switch));
    click(&mut v, &mut rt, (1212., 91.));
    assert_eq!(staged(&v), first);
    let tray = v.bench.station_rect_public();
    let i = first.len() / 2;
    let anchor = first[i].1;
    let w = v.bench.pattern_caps[i].w;
    assert!(v.on_scroll(140., anchor.0, anchor.1));
    assert!(v.bench.pattern_caps[i].w > w * 2.);
    assert_eq!(v.bench.pattern_hit(anchor), Hit::PatternItem(i));
    screenshot(&mut v, &mut rt, &dir, "zoom.png", 1440, 680);
    click(&mut v, &mut rt, (tray.x + tray.w - 25., tray.y - 15.));
    assert_eq!(v.bench.pattern_count, 0);
    assert!(!v.bench.caps.iter().any(|c| c.bare_switch));
    assert_eq!(v.bench.profile.data["assignments"], original);
}

#[test]
fn line_select_cancel_parallel_cuts_and_full_board_at_minimum_width() {
    let dir = output_root().join(new_id("lines-small"));
    std::fs::create_dir_all(&dir).unwrap();
    println!("窄窗口截图 {}", dir.display());
    let mut rt = GdiRuntime::new().unwrap();
    let mut v = WorkbenchView::new(Bench::open_in(&dir).unwrap());
    v.settings.dark = true;
    v.settings.english = false;
    v.resize(985., 650.);
    let board = v.bench.board_rect_public();
    let (cx, cy) = point(board);
    let button = (board.x + 16., 91.);
    let vertical = |v: &mut WorkbenchView, rt: &mut GdiRuntime, x| {
        drag(v, rt, (x, cy - 45.), (x, cy + 35.));
    };
    click(&mut v, &mut rt, button);
    vertical(&mut v, &mut rt, cx);
    assert!(v.on_key("\u{1b}"));
    assert!(!v.quit_requested && v.bench.pattern_count == 0);
    click(&mut v, &mut rt, button);
    vertical(&mut v, &mut rt, cx - 40.);
    vertical(&mut v, &mut rt, cx + 40.);
    vertical(&mut v, &mut rt, cx + 10.);
    pointer(&mut v, &mut rt, (cx, cy), 3);
    pointer(&mut v, &mut rt, (cx, cy), 4);
    pointer(&mut v, &mut rt, (cx, cy), 0);
    screenshot(&mut v, &mut rt, &dir, "strip.png", 985, 650);
    click(&mut v, &mut rt, (cx, cy));
    for slot in &v.bench.board_state.slots {
        assert_eq!(v.bench.is_lifted(&slot.id), (point(slot.rect).0 - cx).abs() < 40.);
    }
    let previous = v.bench.pattern_count;
    assert!(previous > 0);
    let tray = v.bench.station_rect_public();
    assert!(v.on_scroll(140., point(tray).0, point(tray).1));
    click(&mut v, &mut rt, button);
    vertical(&mut v, &mut rt, board.x + 8.);
    click(&mut v, &mut rt, (cx, cy));
    assert_eq!(v.bench.pattern_count, 104);
    assert_eq!(v.bench.pattern_selection, 104 - previous);
    assert_original_layout(&v);
    assert_eq!(v.bench.board_state.tray_scale(), 1.);
    for (i, cap) in v.bench.pattern_caps.iter().enumerate() {
        assert!(tray.contains(cap.x, cap.y) && tray.contains(cap.x + cap.w, cap.y + cap.h));
        let rect = Rect::new(cap.x, cap.y, cap.w, cap.h);
        assert_eq!(v.bench.pattern_hit(point(rect)), Hit::PatternItem(i));
        assert!(v.bench.pattern_caps[..i].iter().all(|c| !rect.overlaps(Rect::new(c.x, c.y, c.w, c.h))));
    }
    screenshot(&mut v, &mut rt, &dir, "full.png", 985, 650);
    click(&mut v, &mut rt, (714., 91.));
    assert_eq!(v.bench.pattern_count, previous);
    assert_eq!(v.bench.pattern_selection, previous);
    v.settings.english = true;
    screenshot(&mut v, &mut rt, &dir, "compact-en.png", 985, 650);
    v.resize(1440., 680.);
    click(&mut v, &mut rt, (1212., 91.));
    assert_eq!(v.bench.pattern_count, 104);
    assert_original_layout(&v);
    for (i, item) in v.bench.processing.pattern_tray.items.iter().enumerate() {
        assert_eq!(v.bench.pattern_hit(item.center), Hit::PatternItem(i));
    }
}

#[test]
fn line_select_respects_zoom_empty_slots_and_clicks_on_the_divider() {
    let dir = output_root().join(new_id("line-zoom"));
    let mut rt = GdiRuntime::new().unwrap();
    let mut v = WorkbenchView::new(Bench::open_in(&dir).unwrap());
    v.resize(1440., 680.);
    let board = v.bench.board_rect_public();
    let (cx, cy) = point(board);
    let box_slot = point(v.bench.board_state.tray_rect(5));
    let key = point(v.bench.board_state.slots.iter().find(|s| s.id == "K").unwrap().rect);
    drag(&mut v, &mut rt, key, box_slot);
    assert!(v.on_scroll(168., cx, cy));
    settle(&mut v, 0.55);
    let button = (board.x + 32., 91.);
    click(&mut v, &mut rt, button);
    assert!(!v.on_scroll(28., cx, cy));
    drag(&mut v, &mut rt, (cx, cy - 80.), (cx, cy + 80.));
    click(&mut v, &mut rt, (cx, cy));
    assert!(v.selecting_lines() && v.bench.pattern_count == 0);
    click(&mut v, &mut rt, (cx - 80., cy));
    assert!(!v.selecting_lines());
    assert_eq!(v.bench.preparation_count(), 1);
    let ids: Vec<_> = v.bench.processing.pattern_tray.caps()
        .map(|c| c.origin.as_ref().unwrap().slot.as_str()).collect();
    assert!(!ids.is_empty());
    for slot in &v.bench.board_state.slots {
        let (x, y) = point(slot.rect);
        assert_eq!(ids.contains(&slot.id.as_str()), slot.id != "K" && x < cx && board.contains(x, y));
    }
}

#[test]
fn random_controls_follow_each_device_without_repainting_slots() {
    use keycap_profile::{Device, DeviceKind::*, RandomMode::*};
    let dir = output_root().join(new_id("random-devices"));
    std::fs::create_dir_all(&dir).unwrap();
    let mut rt = GdiRuntime::new().unwrap();
    let mut v = WorkbenchView::new(Bench::open_in(&dir).unwrap());
    v.resize(1440., 680.);
    v.bench.add_device(Device::new(Keyboard, "second".into(), "Second".into()));
    v.bench.add_device(Device::new(Gamepad, "pad".into(), "Pad".into()));
    for (index, x, expected) in [(0, 997., Selected), (1, 936., Off), (2, 1069., All), (3, 997., Selected)] {
        v.bench.layout_changed(index);
        v.bench.sync();
        let slots = v.bench.profile.data["assignments"].clone();
        click(&mut v, &mut rt, (x, 91.));
        assert_eq!(v.bench.profile.random_mode(&v.bench.layout), expected, "device {index}");
        assert_eq!(v.bench.profile.data["assignments"], slots);
    }
    let reopened = Bench::open_in(&dir).unwrap();
    for (device, expected) in reopened.devices.iter().zip([Selected, Off, All, Selected]) {
        assert_eq!(reopened.profile.random_mode(&device.layout), expected);
    }
    v.bench.layout_changed(0);
    v.bench.sync();
    v.resize(985., 650.);
    for (x, expected) in [(601., Off), (639., Selected), (681., All)] {
        click(&mut v, &mut rt, (x, 91.));
        assert_eq!(v.bench.profile.random_mode(&v.bench.layout), expected);
    }
}

#[test]
fn typeset_manual_space_can_join_a_line_selection() {
    let dir = output_root().join(new_id("space-tray"));
    std::fs::create_dir_all(&dir).unwrap();
    let mut rt = GdiRuntime::new().unwrap();
    let mut v = WorkbenchView::new(Bench::open_in(&dir).unwrap());
    v.resize(1440., 680.);
    let keys = &v.bench.board_state.slots;
    let space = point(keys.iter().find(|s| s.id == "Space").unwrap().rect);
    let pair = ["C", "V"].map(|id| keys.iter().position(|s| s.id == id).unwrap());
    assert!(v.bench.send_slots_to_tray(&pair));
    v.finish_bench();
    assert!(v.bench.typeset.is_some());
    press(&mut v, &mut rt, "Typeset(Mode(Each))");
    press(&mut v, &mut rt, "FocusField(BatchText)");
    assert!(v.on_paste("春风来"));
    let r = v.bench.station_rect_public();
    drag(&mut v, &mut rt, space, (r.x + r.w / 2., r.y + r.h - 28.));
    assert_eq!(v.bench.pattern_count, 3);
    screenshot(&mut v, &mut rt, &dir, "manual-space.png", 1440, 680);
    assert_eq!(v.bench.pattern_selection, 3);
    let draft = v.bench.typeset.as_ref().unwrap();
    assert_eq!(draft.text, "春风来");
    assert_eq!(draft.mode, super::typeset::Mode::Each);
    assert!(draft.ready());
    press(&mut v, &mut rt, "Typeset(Apply)");
    let caps = v.bench.processing.pattern_tray.caps();
    for (cap, letter) in caps.zip(["春", "风", "来"]) {
        assert_eq!(cap.style["batch_text"]["label"], letter);
    }
    click(&mut v, &mut rt, (1154., 91.));
    assert!(
        v.bench
            .processing
            .pattern_tray
            .caps()
            .all(|c| c.style["batch_text"].is_null())
    );
    assert!(v.bench.typeset.is_some());
    let space = v.bench.processing.pattern_tray.items[2].center;
    click(&mut v, &mut rt, space);
    screenshot(&mut v, &mut rt, &dir, "single-space.png", 1440, 680);
    assert!(v.bench.typeset.is_none() && v.bench.at_station);
    assert_eq!(v.bench.pattern_selection, 1);
    assert_eq!(v.bench.processing.pattern_cap().unwrap().legend, "Space");
    let first = v.bench.processing.pattern_tray.items[0].center;
    ctrl_click(&mut v, first);
    assert_eq!(v.bench.pattern_selection, 2);
    assert!(v.bench.typeset.is_some());
}

#[test]
fn typeset_curved_guide_move_reverse_rotate_and_restore() {
    use super::typeset::Mode;
    let dir = output_root().join(new_id("curve-tray"));
    std::fs::create_dir_all(&dir).unwrap();
    println!("曲线排印回放 {}", dir.display());
    let mut v = WorkbenchView::new(Bench::open_in(&dir).unwrap());
    let mut rt = GdiRuntime::new().unwrap();
    v.settings.dark = true;
    v.settings.english = false;
    v.resize(1440., 680.);
    let slots = v
        .bench
        .board_state
        .slots
        .iter()
        .enumerate()
        .filter_map(|(i, s)| {
            (s.id.len() == 1 && "QWERTYUASDFGHJZXCVBNM".contains(&s.id)).then_some(i)
        })
        .collect::<Vec<_>>();
    assert_eq!(slots.len(), 21);
    assert!(v.bench.send_slots_to_tray(&slots));
    v.finish_bench();
    let staged = |id: &str| {
        v.bench
            .processing
            .pattern_tray
            .items
            .iter()
            .find(|i| i.cap.origin.as_ref().unwrap().slot == id)
            .unwrap()
            .center
    };
    let (ax, y) = staged("A");
    let (jx, _) = staged("J");
    let middle = (ax + jx) * 0.5;
    press(&mut v, &mut rt, "FocusField(BatchText)");
    assert!(v.on_paste("SUNRISE"));
    draw_guide(&mut v, &mut rt, [(ax, y), (jx, y)]);
    drag(&mut v, &mut rt, (middle, y), (middle, y - 52.));
    screenshot(&mut v, &mut rt, &dir, "curve.png", 1440, 680);
    let d = v.bench.typeset.as_ref().unwrap();
    let bend = d.bend;
    assert!(bend < -0.9 && d.follows_path());
    let before = d.line.unwrap();
    let quarter = (ax * 0.75 + jx * 0.25, y - 39.);
    drag(&mut v, &mut rt, quarter, (quarter.0 + 5., quarter.1 + 16.));
    screenshot(&mut v, &mut rt, &dir, "moved.png", 1440, 680);
    let d = v.bench.typeset.as_ref().unwrap();
    let moved = d.line.unwrap();
    let unit = v.bench.type_projection().1;
    for i in 0..2 {
        assert!(((moved[i].0 - before[i].0) * unit - 5.).abs() < 0.01);
        assert!(((moved[i].1 - before[i].1) * unit - 16.).abs() < 0.01);
    }
    assert_eq!(d.bend, bend);
    press(&mut v, &mut rt, "Typeset(Follow)");
    press(&mut v, &mut rt, "Typeset(Reverse)");
    screenshot(&mut v, &mut rt, &dir, "upright.png", 1440, 680);
    let d = v.bench.typeset.as_ref().unwrap();
    assert!(!d.follows_path() && d.reverse);
    assert!(
        d.preview
            .values()
            .all(|c| c.style["batch_text"]["label"] == "ESIRNUS")
    );
    let dial = control(&mut v, &mut rt, "TypeTurn");
    drag(&mut v, &mut rt, dial, (dial.0 + 36.25, dial.1));
    screenshot(&mut v, &mut rt, &dir, "rotated.png", 1440, 680);
    assert_eq!(v.bench.typeset.as_ref().unwrap().turn, 90.);
    press(&mut v, &mut rt, "Typeset(Apply)");
    let saved = v
        .bench
        .processing
        .pattern_tray
        .caps()
        .cloned()
        .collect::<Vec<_>>();
    assert!(saved.iter().all(|c| c.style["batch_text"]["turn"] == 90.));
    click(&mut v, &mut rt, (1154., 91.));
    assert!(
        v.bench
            .processing
            .pattern_tray
            .caps()
            .all(|c| c.style["batch_text"].is_null())
    );
    click(&mut v, &mut rt, (1212., 91.));
    assert!(v.bench.processing.pattern_tray.caps().eq(saved.iter()));
    click(&mut v, &mut rt, (482., 182.));
    let mut v = WorkbenchView::new(Bench::open_in(&dir).unwrap());
    v.resize(1440., 680.);
    v.settings.english = false;
    assert!(v.bench.send_slots_to_tray(&slots));
    v.finish_bench();
    let d = v.bench.typeset.as_ref().unwrap();
    let line = d.line.unwrap();
    assert!((0..2).all(|i| (line[i].0 - moved[i].0).hypot(line[i].1 - moved[i].1) < 0.001));
    assert_eq!(d.bend, bend);
    assert_eq!(d.turn, 90.);
    assert!(d.reverse && !d.follows_path());
    press(&mut v, &mut rt, "Typeset(Mode(Each))");
    press(&mut v, &mut rt, "Typeset(Follow)");
    screenshot(&mut v, &mut rt, &dir, "each.png", 1440, 680);
    let d = v.bench.typeset.as_ref().unwrap();
    assert_eq!(d.mode, Mode::Each);
    assert!(d.follows_path() && d.reverse && d.turn == 0.);
    assert_eq!(d.count, 7);
    let first = d
        .preview
        .values()
        .find(|c| c.origin.as_ref().unwrap().slot == "J")
        .unwrap();
    assert_eq!(first.style["batch_text"]["label"], "S");
    let tangent = first.style["batch_text"]["frame"][4].as_f64().unwrap();
    assert!(tangent > 0.25 && tangent < 1.4);
    press(&mut v, &mut rt, "Typeset(Reverse)");
    screenshot(&mut v, &mut rt, &dir, "forward.png", 1440, 680);
    let first = v
        .bench
        .typeset
        .as_ref()
        .unwrap()
        .preview
        .values()
        .find(|c| c.origin.as_ref().unwrap().slot == "A")
        .unwrap();
    assert_eq!(first.style["batch_text"]["label"], "S");
    assert!(first.style["batch_text"]["frame"][4].as_f64().unwrap() < -0.25);
    press(&mut v, &mut rt, "Typeset(Follow)");
    screenshot(&mut v, &mut rt, &dir, "small.png", 985, 650);
    let d = v.bench.typeset.as_ref().unwrap();
    assert_eq!(d.mode, Mode::Each);
    assert!(d.line.is_some() && !d.follows_path() && !d.reverse);
    assert_eq!(d.count, 7);
    assert_eq!(
        d.preview
            .values()
            .filter(|c| c.style["batch_text"].is_object())
            .count(),
        7
    );
    assert!(
        v.bench
            .typeset
            .as_ref()
            .unwrap()
            .preview
            .values()
            .filter_map(|c| c.style["batch_text"]["frame"][4].as_f64())
            .all(|a| a == 0.)
    );
    v.settings.english = true;
    screenshot(&mut v, &mut rt, &dir, "small-en.png", 985, 650);
}

#[test]
fn typeset_full_board_paragraph_and_zoom() {
    let dir = output_root().join(new_id("type-full"));
    let mut v = WorkbenchView::new(Bench::open_in(&dir).unwrap());
    v.resize(1440., 680.);
    let all = (0..v.bench.board_state.slots.len()).collect::<Vec<_>>();
    assert!(v.bench.send_slots_to_tray(&all));
    v.finish_bench();
    let mut rt = GdiRuntime::new().unwrap();
    let r = v.bench.station_rect_public();
    press(&mut v, &mut rt, "FocusField(BatchText)");
    assert!(v.on_paste("今夜月明人尽望，不知秋思落谁家。\r\n风吹柳花满店香，吴姬压酒唤客尝。"));
    let start = std::time::Instant::now();
    v.bench.preview_typeset();
    let d = v.bench.typeset.as_ref().unwrap();
    println!(
        "{} 颗键帽的多行排印预览耗时 {:?}",
        d.preview.len(),
        start.elapsed()
    );
    assert_eq!(d.preview.len(), all.len());
    let first = d.preview[&0].style["batch_text"].clone();
    assert!(first["label"].as_str().unwrap().contains('\n'));
    let before = d.preview.clone();
    let (_, pitch) = v.bench.type_projection();
    let (cx, cy) = point(r);
    assert!(v.on_scroll(120., cx, cy));
    assert!(v.bench.type_projection().1 > pitch);
    v.bench.preview_typeset();
    assert!(v.bench.typeset.as_ref().unwrap().preview == before);
    v.bench.apply_typeset(false);
    assert!(
        v.bench
            .processing
            .pattern_tray
            .caps()
            .all(|c| c.style["batch_text"]["content"] == first["content"])
    );
}

#[test]
fn typeset_after_line_selection_preview_apply_return_and_reload() {
    use super::typeset::Mode;
    let dir = output_root().join(new_id("type-tray"));
    std::fs::create_dir_all(&dir).unwrap();
    println!("排印回放 {}", dir.display());
    let mut rt = GdiRuntime::new().unwrap();
    let mut v = WorkbenchView::new(Bench::open_in(&dir).unwrap());
    v.settings.dark = true;
    v.settings.english = false;
    v.resize(1440., 680.);
    let board = v.bench.board_rect_public();
    let key = |id: &str| {
        v.bench
            .board_state
            .slots
            .iter()
            .find(|s| s.id == id)
            .unwrap()
            .rect
    };
    let q = key("Q");
    let (cx, cy) = point(key("D"));
    click(&mut v, &mut rt, (board.x + 24., 91.));
    for y in [q.y, q.y + 3. * q.h] {
        drag(&mut v, &mut rt, (cx - 32., y), (cx + 42., y));
    }
    for x in [q.x, q.x + 7.4 * q.w] {
        drag(&mut v, &mut rt, (x, cy - 32.), (x, cy + 42.));
    }
    click(&mut v, &mut rt, (cx, cy));
    assert!(v.bench.pattern_selection >= 18);
    assert!(v.bench.typeset.is_some());
    let original = v
        .bench
        .processing
        .pattern_tray
        .caps()
        .cloned()
        .collect::<Vec<_>>();
    let r = v.bench.station_rect_public();
    let right = r.x + r.w;
    let (apply, input) = ("Typeset(Apply)", "FocusField(BatchText)");
    let staged = |v: &WorkbenchView, id: &str| {
        v.bench
            .processing
            .pattern_tray
            .items
            .iter()
            .find(|i| i.cap.origin.as_ref().unwrap().slot == id)
            .unwrap()
            .center
    };
    let a = staged(&v, "A");
    let f = staged(&v, "F");
    press(&mut v, &mut rt, input);
    assert!(v.on_char('山'));
    assert!(v.on_char('水'));
    screenshot(&mut v, &mut rt, &dir, "span.png", 1440, 680);
    let e = staged(&v, "E");
    let c = staged(&v, "C");
    draw_guide(&mut v, &mut rt, [e, (e.0, c.1)]);
    screenshot(&mut v, &mut rt, &dir, "vertical.png", 1440, 680);
    assert!(
        v.bench
            .typeset
            .as_ref()
            .unwrap()
            .preview
            .values()
            .all(|cap| cap.style["batch_text"]["label"] == "山\n水")
    );
    draw_guide(&mut v, &mut rt, [a, c]);
    screenshot(&mut v, &mut rt, &dir, "diagonal.png", 1440, 680);
    assert!(
        v.bench
            .typeset
            .as_ref()
            .unwrap()
            .preview
            .values()
            .all(|cap| cap.style["batch_text"]["frame"][4].as_f64().unwrap() > 0.1)
    );
    press(&mut v, &mut rt, "Typeset(Reset)");
    press(&mut v, &mut rt, input);
    assert!(v.on_paste("山高水长"));
    screenshot(&mut v, &mut rt, &dir, "whole.png", 1440, 680);
    assert!(v.bench.processing.pattern_tray.caps().eq(original.iter()));
    assert!(v.bench.typeset.as_ref().unwrap().ready());
    press(&mut v, &mut rt, apply);
    let printed = v
        .bench
        .processing
        .pattern_tray
        .caps()
        .cloned()
        .collect::<Vec<_>>();
    assert!(
        printed
            .iter()
            .all(|c| c.style["batch_text"]["label"] == "山高水长")
    );
    assert!(printed[0].style["batch_text"]["frame"] != printed[1].style["batch_text"]["frame"]);
    click(&mut v, &mut rt, (1154., 91.));
    assert!(v.bench.processing.pattern_tray.caps().eq(original.iter()));
    click(&mut v, &mut rt, (1212., 91.));
    assert!(v.bench.processing.pattern_tray.caps().eq(printed.iter()));
    press(&mut v, &mut rt, "Typeset(Mode(Each))");
    draw_guide(&mut v, &mut rt, [f, a]);
    screenshot(&mut v, &mut rt, &dir, "reverse.png", 1440, 680);
    let d = v.bench.typeset.as_ref().unwrap();
    assert_eq!(d.mode, Mode::Each);
    assert_eq!(d.count, 4);
    assert_eq!(
        d.preview
            .values()
            .filter(|c| c.style["batch_text"].is_object())
            .count(),
        4
    );
    assert_eq!(d.preview.len(), printed.len());
    for (id, ch) in [("F", "山"), ("D", "高"), ("S", "水"), ("A", "长")] {
        let preview = d
            .preview
            .values()
            .find(|c| c.origin.as_ref().unwrap().slot == id)
            .unwrap();
        assert_eq!(preview.style["batch_text"]["label"], ch);
    }
    let s = staged(&v, "S");
    drag(&mut v, &mut rt, a, s);
    screenshot(&mut v, &mut rt, &dir, "overflow.png", 1440, 680);
    assert_eq!(v.bench.typeset.as_ref().unwrap().excess, 1);
    // Extra letters never block a print. Three keys take the first three.
    let lettered = |v: &WorkbenchView| {
        let caps = v.bench.processing.pattern_tray.caps();
        caps.filter(|c| c.style["batch_text"]["each"] == true).count()
    };
    press(&mut v, &mut rt, apply);
    assert_eq!(lettered(&v), 3);
    click(&mut v, &mut rt, (1154., 91.));
    assert!(v.bench.processing.pattern_tray.caps().eq(printed.iter()));
    press(&mut v, &mut rt, "Typeset(Mode(Each))");
    draw_guide(&mut v, &mut rt, [f, a]);
    screenshot(&mut v, &mut rt, &dir, "per-key.png", 1440, 680);
    press(&mut v, &mut rt, apply);
    assert_eq!(lettered(&v), 4);
    click(&mut v, &mut rt, (1154., 91.));
    assert!(v.bench.processing.pattern_tray.caps().eq(printed.iter()));
    screenshot(&mut v, &mut rt, &dir, "small.png", 985, 650);
    v.settings.english = true;
    screenshot(&mut v, &mut rt, &dir, "small-en.png", 985, 650);
    v.settings.english = false;
    v.resize(1440., 680.);
    click(&mut v, &mut rt, (right - 25., r.y - 15.));
    assert_eq!(v.bench.pattern_count, 0);
    let mut reopened = WorkbenchView::new(Bench::open_in(&dir).unwrap());
    reopened.resize(1440., 680.);
    let loaded = reopened.bench.profile.style("full_104", "A").unwrap();
    assert_eq!(loaded["batch_text"]["content"], "山高水长");
    screenshot(&mut reopened, &mut rt, &dir, "returned.png", 1440, 680);
    let slots: Vec<_> = reopened
        .bench
        .board_state
        .slots
        .iter()
        .enumerate()
        .filter_map(|(i, s)| {
            original
                .iter()
                .any(|c| c.origin.as_ref().unwrap().slot == s.id)
                .then_some(i)
        })
        .collect();
    assert!(reopened.bench.send_slots_to_tray(&slots));
    reopened.finish_bench();
    assert_eq!(reopened.bench.typeset.as_ref().unwrap().text, "山高水长");
    press(&mut reopened, &mut rt, "Typeset(Remove)");
    assert!(
        reopened
            .bench
            .processing
            .pattern_tray
            .caps()
            .all(|c| c.style["batch_text"].is_null())
    );
    press(&mut reopened, &mut rt, "Typeset(Mode(Font))");
    assert_eq!(reopened.bench.typeset.as_ref().unwrap().mode, Mode::Font);
    if reopened.bench.font_choices().len() == 1 {
        let font = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../appearance/assets/OpenSans-SemiBold.ttf");
        reopened.bench.import_font(&font);
        reopened.finish_bench();
        assert_eq!(reopened.bench.font_index, Some(1));
    }
    let expected_font = reopened.bench.font_choices()[1].0.clone();
    let trigger = control(&mut reopened, &mut rt, "OpenFonts");
    let second = (trigger.0, trigger.1 + 68.);
    click(&mut reopened, &mut rt, trigger);
    assert!(reopened.fonts_open());
    pointer(&mut reopened, &mut rt, second, 0);
    screenshot(&mut reopened, &mut rt, &dir, "fonts.png", 1440, 680);
    assert!(
        reopened
            .bench
            .processing
            .pattern_tray
            .caps()
            .all(|c| c.style["batch_font"].is_null())
    );
    click(&mut reopened, &mut rt, second);
    press(&mut reopened, &mut rt, apply);
    let caps = reopened.bench.processing.pattern_tray.caps();
    for (before, after) in original.iter().zip(caps) {
        assert_eq!(after.legend, before.legend);
        assert_eq!(after.style["batch_font"], true);
        assert_eq!(after.style["font_model"], expected_font);
    }
}

#[test]
fn typeset_second_cap_turns_the_page_and_keeps_the_draft() {
    use super::typeset::Mode;
    for (w, h) in [(1440, 680), (985, 650)] {
        let dir = output_root().join(new_id("second-cap"));
        std::fs::create_dir_all(&dir).unwrap();
        println!("切页回放 {}", dir.display());
        let mut rt = GdiRuntime::new().unwrap();
        let mut v = WorkbenchView::new(Bench::open_in(&dir).unwrap());
        v.settings.dark = false;
        v.settings.english = false;
        v.resize(w as f32, h as f32);
        let key = |v: &WorkbenchView, id: &str| {
            point(v.bench.board_state.slots.iter().find(|s| s.id == id).unwrap().rect)
        };
        let tray = v.bench.station_rect_public();
        let seat = |i: f32| (tray.x + tray.w * i, tray.y + tray.h * 0.5);
        let (c, d, e) = (key(&v, "C"), key(&v, "V"), key(&v, "B"));
        drag(&mut v, &mut rt, c, seat(0.25));
        assert_eq!(v.bench.pattern_selection, 1);
        assert!(v.bench.typeset.is_none() && !v.flipping());
        let mut frame = screenshot(&mut v, &mut rt, &dir, "single.png", w, h);
        let input = control(&mut v, &mut rt, "FocusField(LetteringTokens)");

        // The drop turns the page. Shared controls never move.
        drag(&mut v, &mut rt, d, seat(0.55));
        assert_eq!(v.bench.pattern_selection, 2);
        assert!(v.flipping() && v.animating());
        settle(&mut v, 0.3);
        assert!(v.flipping(), "首帧画出前不计时");
        for i in 0..60 {
            v.render(&mut rt, &mut frame, 1.0);
            assert_eq!(v.control("FocusField(BatchText)"), Some(input));
            if i == 0 {
                assert_eq!(v.control("Typeset(Apply)"), None);
            }
            if i % 3 == 0 && v.flipping() {
                let data = frame.to_rgb8();
                let name = dir.join(format!("turn-{i:02}.png"));
                image::save_buffer(name, &data, w, h, image::ColorType::Rgb8).unwrap();
            }
            v.tick(1. / 60.);
            assert!(!v.only_caps_changed() || !v.flipping());
        }
        assert!(!v.flipping());
        v.render(&mut rt, &mut frame, 1.0);
        assert!(frame == screenshot(&mut v, &mut rt, &dir, "batch.png", w, h));

        // Two caps are enough, even with a third letter.
        press(&mut v, &mut rt, "FocusField(BatchText)");
        assert!(v.on_paste("山水月"));
        press(&mut v, &mut rt, "Typeset(Mode(Each))");
        screenshot(&mut v, &mut rt, &dir, "extra.png", w, h);
        let draft = v.bench.typeset.as_ref().unwrap();
        assert!(draft.excess == 1 && draft.ready());

        // A click edits one cap. Picking the pair again brings the draft back.
        let second = v.bench.processing.pattern_tray.items[1].center;
        click(&mut v, &mut rt, second);
        assert!(v.bench.typeset.is_none() && v.flipping());
        assert!(v.active_field.is_none());
        screenshot(&mut v, &mut rt, &dir, "one.png", w, h);
        let first = v.bench.processing.pattern_tray.items[0].center;
        ctrl_click(&mut v, first);
        screenshot(&mut v, &mut rt, &dir, "restored.png", w, h);
        let draft = v.bench.typeset.as_ref().unwrap();
        assert_eq!((draft.text.as_str(), draft.mode), ("山水月", Mode::Each));
        assert_eq!(draft.preview.len(), 2);

        // A third cap joins without turning the page.
        drag(&mut v, &mut rt, e, seat(0.85));
        assert_eq!(v.bench.pattern_selection, 3);
        assert!(!v.flipping());
        press(&mut v, &mut rt, "Typeset(Apply)");
        let caps = v.bench.processing.pattern_tray.caps();
        for (cap, letter) in caps.zip(["山", "水", "月"]) {
            assert_eq!(cap.style["batch_text"]["label"], letter);
        }

        // The guide follows its handles, and a click beside it keeps it.
        press(&mut v, &mut rt, "Typeset(Path(true))");
        screenshot(&mut v, &mut rt, &dir, "guide.png", w, h);
        // It meets all three caps where they lie, not where the keys belong.
        let line = v.bench.typeset.as_ref().unwrap().line;
        let ((x, _), unit) = v.bench.type_projection();
        let ends = line.unwrap().map(|p| x + p.0 * unit);
        assert!(ends[0] < seat(0.25).0 && ends[1] > seat(0.85).0);
        assert_eq!(v.bench.typeset.as_ref().unwrap().count, 3);
        click(&mut v, &mut rt, (tray.x + 12., tray.y + tray.h - 12.));
        assert_eq!(v.bench.typeset.as_ref().unwrap().line, line);
        press(&mut v, &mut rt, "Typeset(Mode(Font))");
        screenshot(&mut v, &mut rt, &dir, "font.png", w, h);
        v.settings.english = true;
        press(&mut v, &mut rt, "Typeset(Mode(Whole))");
        screenshot(&mut v, &mut rt, &dir, "english.png", w, h);
    }
}

#[test]
fn typeset_page_can_turn_back_midway_and_undo_is_instant() {
    let dir = output_root().join(new_id("turn-back"));
    std::fs::create_dir_all(&dir).unwrap();
    let mut rt = GdiRuntime::new().unwrap();
    let mut v = WorkbenchView::new(Bench::open_in(&dir).unwrap());
    v.resize(1440., 680.);
    let keys = &v.bench.board_state.slots;
    let [c, d] = ["C", "V"].map(|id| point(keys.iter().find(|s| s.id == id).unwrap().rect));
    let tray = v.bench.station_rect_public();
    drag(&mut v, &mut rt, c, (tray.x + 90., tray.y + 80.));
    drag(&mut v, &mut rt, d, (tray.x + 200., tray.y + 80.));
    let mut frame = Bitmap { width: 1440, height: 680, data: vec![0; 1440 * 680] };
    for _ in 0..5 {
        v.render(&mut rt, &mut frame, 1.0);
        v.tick(1. / 60.);
    }
    assert!(v.flipping());
    // From C, to both, to V: the page that returns belongs to V.
    let first = v.bench.processing.pattern_tray.items[0].center;
    ctrl_click(&mut v, first);
    assert!(v.flipping() && v.bench.typeset.is_none());
    for _ in 0..40 {
        v.render(&mut rt, &mut frame, 1.0);
        v.tick(1. / 60.);
    }
    assert!(!v.flipping());
    assert_eq!(v.bench.processing.pattern_cap().unwrap().legend, "V");
    v.render(&mut rt, &mut frame, 1.0);
    assert!(frame == screenshot(&mut v, &mut rt, &dir, "back.png", 1440, 680));
    ctrl_click(&mut v, first);
    v.finish_flip();
    v.render(&mut rt, &mut frame, 1.0);
    assert!(v.bench.typeset.is_some());
    // Undo removes V and shows the single page at once.
    click(&mut v, &mut rt, (1154., 91.));
    assert_eq!(v.bench.pattern_count, 1);
    assert!(v.bench.typeset.is_none() && !v.flipping());
}

#[test]
fn typeset_loose_caps_print_in_tray_order() {
    use super::typeset::Mode;
    let dir = output_root().join(new_id("loose"));
    std::fs::create_dir_all(&dir).unwrap();
    let mut rt = GdiRuntime::new().unwrap();
    let mut v = WorkbenchView::new(Bench::open_in(&dir).unwrap());
    v.resize(1440., 680.);
    v.bench.tab_changed(Tab::Caps);
    v.finish_bench();
    let tray = v.bench.station_rect_public();
    // The right cap sits a little higher than the left one.
    for (x, y) in [(0.3, 0.52), (0.55, 0.46)] {
        let layout = v.bench.layout.clone();
        let mut cap = v.bench.catalog.cap(0, &layout).unwrap();
        cap.origin = None;
        v.bench.hand.cursor = (tray.x + tray.w * x, tray.y + tray.h * y);
        assert!(v.bench.drop_on_pattern_tray(cap));
        v.finish_bench();
    }
    assert_eq!(v.bench.pattern_selection, 2);
    press(&mut v, &mut rt, "FocusField(BatchText)");
    assert!(v.on_paste("山水"));
    screenshot(&mut v, &mut rt, &dir, "whole.png", 1440, 680);
    let frames = |v: &WorkbenchView| {
        let preview = &v.bench.typeset.as_ref().unwrap().preview;
        [0, 1].map(|i| preview[&i].style["batch_text"].clone())
    };
    let [a, b] = frames(&v);
    let x = |record: &Value| record["frame"][0].as_f64().unwrap();
    let items = &v.bench.processing.pattern_tray.items;
    let gap = f64::from(items[1].center.0 - items[0].center.0);
    let unit = f64::from(v.bench.type_projection().1);
    assert!((x(&a) - x(&b) - gap / unit).abs() < 0.01);
    press(&mut v, &mut rt, "Typeset(Mode(Each))");
    press(&mut v, &mut rt, "Typeset(Path(true))");
    screenshot(&mut v, &mut rt, &dir, "each.png", 1440, 680);
    let [a, b] = frames(&v);
    assert_eq!((&a["label"], &b["label"]), (&json!("山"), &json!("水")));
    press(&mut v, &mut rt, "Typeset(Apply)");
    let draft = v.bench.typeset.as_ref().unwrap();
    assert!(draft.mode == Mode::Each && draft.line.is_some() && !draft.unsaved());
}

// Catalogue caps dropped one by one on the text page, all selected.
fn loose_tray(name: &str, places: &[(f32, f32)]) -> (WorkbenchView, GdiRuntime) {
    let dir = output_root().join(new_id(name));
    std::fs::create_dir_all(&dir).unwrap();
    let mut v = WorkbenchView::new(Bench::open_in(&dir).unwrap());
    v.resize(1440., 680.);
    v.bench.tab_changed(Tab::Caps);
    v.finish_bench();
    let tray = v.bench.station_rect_public();
    for (x, y) in places {
        let layout = v.bench.layout.clone();
        let cap = v.bench.catalog.cap(0, &layout).unwrap();
        v.bench.hand.cursor = (tray.x + tray.w * x, tray.y + tray.h * y);
        assert!(v.bench.drop_on_pattern_tray(cap));
        v.finish_bench();
    }
    assert_eq!(v.bench.pattern_selection, places.len());
    (v, GdiRuntime::new().unwrap())
}

fn test_font() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../appearance/assets/OpenSans-SemiBold.ttf")
}

fn seat(v: &WorkbenchView, index: usize) -> (f32, f32) {
    v.bench.processing.pattern_tray.items[index].center
}

fn type_text(v: &mut WorkbenchView, rt: &mut GdiRuntime, text: &str) {
    press(v, rt, "FocusField(BatchText)");
    assert!(v.on_paste(text));
    v.bench.preview_typeset();
}

fn guide_on_screen(v: &WorkbenchView) -> [(f32, f32); 2] {
    let ((x, y), unit) = v.bench.type_projection();
    let line = v.bench.typeset.as_ref().unwrap().line.unwrap();
    line.map(|p| (x + p.0 * unit, y + p.1 * unit))
}

fn close(a: [(f32, f32); 2], b: [(f32, f32); 2]) -> bool {
    (0..2).all(|i| (a[i].0 - b[i].0).hypot(a[i].1 - b[i].1) < 0.5)
}

const ROW: [(f32, f32); 3] = [(0.2, 0.5), (0.5, 0.5), (0.8, 0.5)];

#[test]
fn typeset_apply_is_not_undone_by_an_older_draft() {
    let (mut v, mut rt) = loose_tray("old-draft", &ROW);
    let [a, b, c] = [0, 1, 2].map(|i| seat(&v, i));
    click(&mut v, &mut rt, a);
    ctrl_click(&mut v, b);
    type_text(&mut v, &mut rt, "旧");
    click(&mut v, &mut rt, c);
    ctrl_click(&mut v, a);
    ctrl_click(&mut v, b);
    type_text(&mut v, &mut rt, "新");
    ctrl_click(&mut v, c);
    assert_eq!(v.bench.typeset.as_ref().unwrap().text, "新");
    press(&mut v, &mut rt, "Typeset(Apply)");
    let draft = v.bench.typeset.as_ref().unwrap();
    assert!(draft.text == "新" && !draft.unsaved());
}

#[test]
fn typeset_draft_follows_its_caps_when_another_one_leaves() {
    let (mut v, mut rt) = loose_tray("leaves", &ROW);
    let [a, b, c] = [0, 1, 2].map(|i| seat(&v, i));
    let home = |v: &mut WorkbenchView| {
        v.on_pointer(PointerAction::SecondaryDown, a.0, a.1, false, false);
        v.on_pointer(PointerAction::SecondaryUp, a.0, a.1, false, false);
        assert_eq!((v.bench.pattern_count, v.bench.pattern_selection), (2, 2));
    };
    click(&mut v, &mut rt, b);
    ctrl_click(&mut v, c);
    type_text(&mut v, &mut rt, "山水");
    home(&mut v);
    v.bench.preview_typeset();
    let draft = v.bench.typeset.as_ref().unwrap();
    assert_eq!(draft.text, "山水");
    assert!(draft.preview.len() == 2 && draft.preview.keys().all(|&i| i < 2));

    // A preview without changes, such as a font that was only looked at.
    let (mut v, mut rt) = loose_tray("leaves-clean", &ROW);
    v.bench.import_font(&test_font());
    click(&mut v, &mut rt, b);
    ctrl_click(&mut v, c);
    type_text(&mut v, &mut rt, "山水");
    press(&mut v, &mut rt, "Typeset(Apply)");
    let other = usize::from(v.bench.font_index == Some(0));
    v.bench.preview_font(Some(other));
    let draft = v.bench.typeset.as_ref().unwrap();
    assert!(!draft.unsaved() && !draft.preview.is_empty());
    home(&mut v);
    assert!(v.bench.typeset.as_ref().unwrap().preview.is_empty());
}

#[test]
fn typeset_guide_stays_put_when_the_first_cap_changes() {
    let (mut v, mut rt) = loose_tray("guide-anchor", &[ROW[0], (0.5, 0.6), (0.8, 0.45)]);
    let [a, b, c] = [0, 1, 2].map(|i| seat(&v, i));
    press(&mut v, &mut rt, "Typeset(Mode(Each))");
    type_text(&mut v, &mut rt, "山水月");
    press(&mut v, &mut rt, "Typeset(Path(true))");
    let line = guide_on_screen(&v);
    // Move the first cap away. The guide stays with the other two.
    // Take it below the line, and hold still before letting go.
    let grab = (a.0, a.1 + 16.);
    let to = (grab.0, grab.1 - 40.);
    v.on_pointer(PointerAction::PrimaryDown, grab.0, grab.1, false, false);
    v.on_pointer(PointerAction::Motion, to.0, to.1, false, false);
    std::thread::sleep(std::time::Duration::from_millis(100));
    v.on_pointer(PointerAction::PrimaryUp, to.0, to.1, false, false);
    settle(&mut v, 1.);
    assert_eq!(seat(&v, 0), (a.0, a.1 - 40.));
    assert!(!v.bench.pattern_moving && v.bench.typeset.is_none());
    ctrl_click(&mut v, b);
    ctrl_click(&mut v, c);
    assert_eq!(v.bench.typeset.as_ref().unwrap().text, "山水月");
    assert!(close(guide_on_screen(&v), line));
    press(&mut v, &mut rt, "Typeset(Apply)");
    // A part of the applied group loads the guide where it was drawn.
    let a = seat(&v, 0);
    ctrl_click(&mut v, a);
    assert_eq!(v.bench.pattern_selection, 2);
    assert!(close(guide_on_screen(&v), line));
}

#[test]
fn typeset_uses_the_place_where_a_tossed_cap_stops() {
    let (mut v, mut rt) = loose_tray("tossed", &ROW);
    type_text(&mut v, &mut rt, "山水月");
    let start = seat(&v, 2);
    // Take the cap out of the selection, then toss it back in.
    ctrl_click(&mut v, start);
    let at = (start.0 + 12., start.1 + 12.);
    v.on_pointer(PointerAction::PrimaryDown, at.0, at.1, false, true);
    for step in 1..=4 {
        v.on_pointer(PointerAction::Motion, at.0, at.1 - 6. * step as f32, false, true);
    }
    v.on_pointer(PointerAction::PrimaryUp, at.0, at.1 - 24., false, true);
    assert!(v.bench.pattern_moving);
    let released = seat(&v, 2);
    v.bench.preview_typeset();
    settle(&mut v, 8.);
    assert!(!v.bench.pattern_moving);
    let stopped = seat(&v, 2);
    assert!((stopped.0 - released.0).hypot(stopped.1 - released.1) > 5.);
    // Nothing else is clicked. The next repaint composes the print again.
    assert!(v.bench.typeset.as_ref().unwrap().dirty);
    v.bench.preview_typeset();
    // One print over loose caps meets where they lie on screen.
    let preview = &v.bench.typeset.as_ref().unwrap().preview;
    let unit = v.bench.type_projection().1;
    let left = |i: usize| preview[&i].style["batch_text"]["frame"][0].as_f64().unwrap() as f32;
    let gap = (seat(&v, 2).0 - seat(&v, 0).0) / unit;
    assert!((left(0) - left(2) - gap).abs() < 0.02);
}

#[test]
fn typeset_guide_hits_an_oversized_cap_as_it_is_shown() {
    let (mut v, mut rt) = loose_tray("oversized", &[(0.5, 0.75), (0.12, 0.25)]);
    v.bench.processing.pattern_tray.items[0].cap.ratio = 6.25;
    v.finish_bench();
    press(&mut v, &mut rt, "Typeset(Mode(Each))");
    type_text(&mut v, &mut rt, "山水");
    press(&mut v, &mut rt, "Typeset(Path(true))");
    let (x, y) = seat(&v, 0);
    let unit = v.bench.type_projection().1;
    // The tray shows this bar 4.6 keys wide. The guide passes beside it.
    let beside = x + unit * 2.6;
    draw_guide(&mut v, &mut rt, [(beside, y - 20.), (beside, y + 10.)]);
    v.bench.preview_typeset();
    assert_eq!(v.bench.typeset.as_ref().unwrap().count, 0);
    draw_guide(&mut v, &mut rt, [(x, y - 20.), (x, y + 10.)]);
    v.bench.preview_typeset();
    let draft = v.bench.typeset.as_ref().unwrap();
    assert_eq!(draft.count, 1);
    // The print itself is measured on the true width.
    let frame = &draft.preview[&0].style["batch_text"]["frame"];
    assert!((frame[0].as_f64().unwrap() - 3.125).abs() < 0.05);
    let line = guide_on_screen(&v);
    press(&mut v, &mut rt, "Typeset(Apply)");
    let bar = seat(&v, 1);
    click(&mut v, &mut rt, bar);
    ctrl_click(&mut v, (x, y));
    assert!(close(guide_on_screen(&v), line));
}

#[test]
fn typeset_closing_the_font_list_restores_the_applied_print() {
    let (mut v, mut rt) = loose_tray("font-look", &ROW);
    v.bench.import_font(&test_font());
    type_text(&mut v, &mut rt, "山水月");
    press(&mut v, &mut rt, "Typeset(Apply)");
    let last = seat(&v, 2);
    ctrl_click(&mut v, last);
    let other = usize::from(v.bench.font_index == Some(0));
    v.bench.preview_font(Some(other));
    assert_eq!(v.bench.typeset.as_ref().unwrap().preview.len(), 2);
    v.bench.preview_font(None);
    let draft = v.bench.typeset.as_ref().unwrap();
    assert!(draft.preview.is_empty() && !draft.unsaved());
}

// Bundled fonts follow the imported ones. Set KEYCAP_FONT_DIR to include them.
#[test]
fn typeset_stashed_draft_keeps_its_font_after_an_import() {
    let (mut v, mut rt) = loose_tray("font-import", &ROW[..2]);
    let [a, b] = [0, 1].map(|i| seat(&v, i));
    type_text(&mut v, &mut rt, "山水");
    let (index, font) = v.bench.font_choices().iter().cloned().enumerate().last().unwrap();
    v.bench.typeset.as_mut().unwrap().font = Some(index);
    click(&mut v, &mut rt, a);
    assert!(v.bench.typeset.is_none());
    v.bench.import_font(&test_font());
    v.finish_bench();
    ctrl_click(&mut v, b);
    let index = v.bench.typeset.as_ref().unwrap().font.unwrap();
    assert_eq!(v.bench.font_choices()[index], font);
}

#[test]
fn typeset_line_over_stacked_caps_reads_from_the_top() {
    // The lower cap is slightly further left.
    let (mut v, mut rt) = loose_tray("stacked", &[(0.49, 0.75), (0.5, 0.25)]);
    press(&mut v, &mut rt, "Typeset(Mode(Each))");
    type_text(&mut v, &mut rt, "山水");
    for path in ["Typeset(Path(true))", "Typeset(Path(false))"] {
        let preview = &v.bench.typeset.as_ref().unwrap().preview;
        assert_eq!(preview[&1].style["batch_text"]["label"], "山");
        assert_eq!(preview[&0].style["batch_text"]["label"], "水");
        press(&mut v, &mut rt, path);
        v.bench.preview_typeset();
    }
}

#[test]
fn typeset_draft_knows_a_loose_cap_after_the_preparation_box() {
    let (mut v, mut rt) = loose_tray("box-and-back", &ROW[..2]);
    type_text(&mut v, &mut rt, "山水");
    let at = seat(&v, 1);
    v.on_pointer(PointerAction::SecondaryDown, at.0, at.1, false, false);
    v.on_pointer(PointerAction::SecondaryUp, at.0, at.1, false, false);
    settle(&mut v, 1.);
    assert!(v.bench.pattern_count == 1 && v.bench.typeset.is_none());
    let slot = v.bench.prepare_box.cells.iter().position(Option::is_some).unwrap();
    let from = point(v.bench.board_state.tray_rect(slot));
    drag(&mut v, &mut rt, from, at);
    settle(&mut v, 1.);
    assert_eq!(v.bench.pattern_selection, 2);
    assert_eq!(v.bench.typeset.as_ref().unwrap().text, "山水");
}

#[test]
fn escape_puts_a_held_cap_away_before_the_draft() {
    let (mut v, mut rt) = loose_tray("escape", &ROW[..2]);
    type_text(&mut v, &mut rt, "山水");
    v.active_field = None;
    let slot = v.bench.board_state.tray_rect(5);
    let layout = v.bench.layout.clone();
    let mut cap = v.bench.catalog.cap(0, &layout).unwrap();
    cap.home = Some(5);
    v.bench.prepare_box.cells[5] = Some(cap);
    v.finish_bench();
    click(&mut v, &mut rt, point(slot));
    assert!(v.bench.holding_cap());
    assert!(v.on_key("\u{1b}"));
    assert!(!v.bench.holding_cap());
    assert_eq!(v.bench.typeset.as_ref().unwrap().text, "山水");
    assert!(v.on_key("\u{1b}"));
    assert_eq!(v.bench.typeset.as_ref().unwrap().text, "");
}

// Release a long cap over the tray while it is still leaving the box.
fn late_long_cap(name: &str) -> (WorkbenchView, GdiRuntime) {
    let (mut v, mut rt) = loose_tray(name, &ROW[..1]);
    let layout = v.bench.layout.clone();
    let mut cap = v.bench.catalog.cap(0, &layout).unwrap();
    cap.ratio = 6.25;
    cap.home = Some(6);
    v.bench.prepare_box.cells[6] = Some(cap);
    v.finish_bench();
    let from = point(v.bench.board_state.tray_rect(6));
    let tray = v.bench.station_rect_public();
    drag(&mut v, &mut rt, from, (tray.x + tray.w * 0.5, tray.y + tray.h * 0.8));
    assert_eq!(v.bench.pattern_count, 1);
    (v, rt)
}

#[test]
fn typeset_page_ignores_the_old_console_when_a_click_lands_the_cap() {
    let (mut v, mut rt) = late_long_cap("late-click");
    let mut frame = Bitmap { width: 1440, height: 680, data: vec![0; 1440 * 680] };
    v.render(&mut rt, &mut frame, 1.0);
    let field = v.control("FocusField(LetteringTokens)").unwrap();
    pointer(&mut v, &mut rt, field, 1);
    pointer(&mut v, &mut rt, field, 2);
    assert!(v.bench.typeset.is_some() && v.flipping());
    assert_eq!(v.active_field, None);
}

#[test]
fn typeset_page_turns_when_a_long_cap_lands_late() {
    let (mut v, mut rt) = late_long_cap("late-space");
    let mut frame = Bitmap { width: 1440, height: 680, data: vec![0; 1440 * 680] };
    for _ in 0..60 {
        v.render(&mut rt, &mut frame, 1.0);
        v.tick(1. / 60.);
        if v.bench.pattern_count == 2 {
            break;
        }
    }
    assert!(v.bench.typeset.is_some());
    assert!(v.flipping());
}

#[test]
fn pattern_thumbnails_select_and_scroll_in_a_narrow_window() {
    let dir = output_root().join(new_id("thumbnails"));
    std::fs::create_dir_all(&dir).unwrap();
    println!("图案缩略图 {}", dir.display());
    let mut rt = GdiRuntime::new().unwrap();
    let mut view = WorkbenchView::new(Bench::open_in(&dir).unwrap());
    view.settings.dark = true;
    view.settings.english = false;
    view.resize(985., 650.);
    view.bench.change_workbench_tool(Tool::Pattern);
    view.finish_bench();
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../appearance/assets/prints");
    for id in ["jupiter", "houndstooth", "endless_clouds", "bamboo", "lisbon", "autumn", "moroccan", "aztec", "wiggle", "hexagons"] {
        view.bench.files.import_image(&src.join(format!("{id}.png"))).unwrap();
    }
    view.bench.index_action(BenchIndexAction::Pattern, 0);
    view.finish_bench();
    let r = view.bench.station_rect_public();
    let x = r.x + (r.w * 0.22).clamp(66., 104.) + 10.;
    let y = r.y + r.h + 15. + 14.;
    screenshot(&mut view, &mut rt, &dir, "strip.png", 985, 650);
    click(&mut view, &mut rt, (x + 61., y));
    assert_eq!(view.bench.pattern_index, Some(1));
    click(&mut view, &mut rt, (r.x + r.w - 62., y));
    assert_eq!(view.bench.pattern_index, Some(2));
    assert!(view.on_scroll(-120., x + 45., y));
    assert_eq!(view.bench.pattern_index, Some(3));
    click(&mut view, &mut rt, (x + 10., y));
    assert_eq!(view.bench.pattern_index, Some(2));
    screenshot(&mut view, &mut rt, &dir, "strip-wide.png", 1440, 680);
}

#[test]
fn workbench_offscreen() {
    const CHILD: &str = "KEYCAP_WORKBENCH_OFFSCREEN_CHILD";
    let build = output_root();
    if let Some(test_dir) = std::env::var_os(CHILD) {
        let resolved = Path::new(&test_dir).canonicalize().unwrap();
        assert!(resolved.starts_with(build.canonicalize().unwrap()));
        assert_eq!(keycap_profile::user_dir().canonicalize().unwrap(), resolved);
        run_offscreen(&resolved);
        if std::env::var_os("KEYCAP_WORKBENCH_OFFSCREEN_CAPTURE").is_none() {
            let baseline = std::env::var_os("KEYCAP_WORKBENCH_OFFSCREEN_COMPARE")
                .map(std::path::PathBuf::from)
                .or_else(|| {
                    cfg!(windows).then(|| {
                        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/workbench-20261216")
                    })
                });
            if let Some(baseline) = baseline {
                compare_screenshots(&baseline, &resolved.join("screenshots"));
            }
        }
        return;
    }
    let root = build.join(new_id("run"));
    std::fs::create_dir_all(&root).unwrap();
    let mut cases = vec![("default", None)];
    if let Some(source) = std::env::var_os("KEYCAP_WORKBENCH_TEST_SAMPLE") {
        cases.push(("legacy-copy", Some(std::path::PathBuf::from(source))));
    }
    for (label, source) in cases {
        let dir = root.join(label);
        std::fs::create_dir_all(&dir).unwrap();
        if let Some(source) = source {
            copy_fixture(&source, &dir);
        }
        let tmp = dir.join("tmp");
        std::fs::create_dir(&tmp).unwrap();
        let mut command = std::process::Command::new(std::env::current_exe().unwrap());
        if std::env::var_os("KEYCAP_PRINT_DIR").is_none() {
            command.env(
                "KEYCAP_PRINT_DIR",
                Path::new(env!("CARGO_MANIFEST_DIR")).join("../appearance/assets/prints"),
            );
        }
        if label == "legacy-copy" {
            command.env("KEYCAP_WORKBENCH_OFFSCREEN_CAPTURE", "1");
        }
        let output = command
            .args([
                "--exact",
                "bench::offscreen::workbench_offscreen",
                "--nocapture",
            ])
            .env(CHILD, &dir)
            .env("KEYCAP_WORKBENCH_OFFSCREEN_DIR", &build)
            .env("KEYCAP_USER_DIR", &dir)
            .env("TEMP", &tmp)
            .env("TMP", &tmp)
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        println!("{label} · {}\n{stdout}{stderr}", dir.display());
        assert!(output.status.success());
    }
}

fn compare_screenshots(baseline: &Path, actual: &Path) {
    let names = |dir: &Path| {
        let mut names: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .filter(|name| {
                let name = name.to_string_lossy();
                name.starts_with(|c: char| c.is_ascii_digit()) && name.ends_with(".png")
            })
            .collect();
        names.sort();
        names
    };
    let expected_names = names(baseline);
    assert!(!expected_names.is_empty());
    assert_eq!(names(actual), expected_names, "screenshot set");
    let mut differences = Vec::new();
    for name in &expected_names {
        let expected = image::open(baseline.join(name)).unwrap().to_rgb8();
        let current = image::open(actual.join(name)).unwrap().to_rgb8();
        assert_eq!(expected.dimensions(), current.dimensions(), "{name:?}");
        let changed = expected
            .pixels()
            .zip(current.pixels())
            .filter(|(a, b)| a != b)
            .count();
        if changed != 0 {
            differences.push(format!("{}: {changed}", name.to_string_lossy()));
        }
    }
    assert!(
        differences.is_empty(),
        "pixel differences: {}",
        differences.join(", ")
    );
    println!("{} 张离屏截图逐像素一致。", expected_names.len());
}

fn run_offscreen(root: &Path) {
    let out = root.join("screenshots");
    std::fs::create_dir_all(&out).unwrap();
    let mut rt = GdiRuntime::new().unwrap();
    let mut view = WorkbenchView::new(Bench::open().unwrap());
    view.resize(1440.0, 680.0);
    if view.bench.profile.is_new() {
        assert!(view.settings.dark);
        screenshot(&mut view, &mut rt, &out, "first-launch.png", 1440, 680);
        // The historical comparison sequence starts in the light theme.
        view.settings.change_value(crate::theme::KEY, "fog");
        view = WorkbenchView::new(Bench::open().unwrap());
        view.resize(1440., 680.);
    }
    let original_presets = entries(&view.bench.files.presets["presets"]).to_vec();

    let original = screenshot(&mut view, &mut rt, &out, "01-104.png", 1440, 680);
    let original_caps = view.bench.caps.clone();
    assert_eq!(view.bench.board_state.slots.len(), 104);
    assert!(view.can_drag_header(1100., 42.));
    for x in [572., 1284., 1372.] {
        assert!(!view.can_drag_header(x, 42.));
    }

    // Switch without resizing to catch stale GPU and housing caches.
    let machine = view.bench.machine_rect_public();
    click(&mut view, &mut rt, (machine.x + machine.w - 63., 31.));
    assert_eq!(view.bench.preparation_tiles().0.len(), 9);
    let history = view.bench.history_buttons();
    for (x, id, dark) in [(1350., "graphite", true), (1260., "fog", false)] {
        click(&mut view, &mut rt, (1284., 42.));
        assert!(view.settings_open);
        screenshot(&mut view, &mut rt, &out, &format!("{id}-before.png"), 1440, 680);
        if id == "graphite" {
            let previous = Profile::load().unwrap().data;
            for (x, y) in [(1250., 497.), (1250., 567.), (1250., 605.), (1412., 300.)] {
                assert!(view.on_scroll(-120., x, y));
                assert!(view.settings.scroll_y > 0.);
                assert!(view.on_scroll(120., x, y));
                assert_eq!(view.settings.scroll_y, 0.);
            }
            assert_eq!(Profile::load().unwrap().data, previous);
            assert!(!view.settings.rows.iter().any(|r| r.key.ends_with("_random_play_enabled")));
        }
        assert!(view.on_scroll(-900., 1070., 240.));
        click(&mut view, &mut rt, (x, 549.));
        assert_eq!(view.settings.dark, dark);
        assert_eq!(Profile::load().unwrap().data[crate::theme::KEY], id);
        assert_eq!(crate::settings::SettingsState::new().dark, dark);
        screenshot(&mut view, &mut rt, &out, &format!("{id}-settings.png"), 1440, 680);
        view.on_key("\u{1b}");
        assert!(!view.settings_open);
        assert_eq!(view.bench.history_buttons(), history);
        let frame = screenshot(&mut view, &mut rt, &out, &format!("{id}-layout.png"), 1440, 680);
        let board = view.bench.board_rect_public();
        let red = |x: f32, y: f32| (frame.data[y as usize * 1440 + x as usize] >> 16) & 255;
        assert_eq!(red(board.x + 32., board.y + 9.) < 140, dark, "底板未切换");
        assert_eq!(red(185., 32.) < 140, dark, "准备盒未切换");
        // Glass transmits the new plate color. Compare the full uncomposited
        // bitmap for every cap, and the final center pixel for opaque faces.
        assert_eq!(view.bench.caps.len(), original_caps.len());
        for (i, (cap, prior)) in view.bench.caps.iter().zip(&original_caps).enumerate() {
            assert!(cap.bitmap == prior.bitmap, "主题改变了键帽图像 {i}");
            assert_eq!(
                (cap.x, cap.y, cap.w, cap.h),
                (prior.x, prior.y, prior.w, prior.h)
            );
        }
        for (slot, cap) in view
            .bench
            .board_state
            .slots
            .iter()
            .zip(view.bench.caps.iter().filter(|cap| cap.on_board))
        {
            if cap.transmission > 0. || cap.bare_switch {
                continue;
            }
            let (x, y) = point(slot.rect);
            let i = y as usize * 1440 + x as usize;
            assert_eq!(frame.data[i], original.data[i], "主题改变了键面 {}", slot.id);
        }
    }
    view.settings.scroll_y = 0.;

    let slot_point = |view: &WorkbenchView, id: &str| {
        point(
            view.bench
                .board_state
                .slots
                .iter()
                .find(|s| s.id == id)
                .unwrap()
                .rect,
        )
    };
    assert!((slot_point(&view, "F12").1 - slot_point(&view, "Prt").1).abs() < 0.1);

    // The add / reorder replay starts with the keyboard and mouse. A copied
    // profile may already have a controller in the position being exercised.
    for i in (2..view.bench.devices.len()).rev() {
        view.bench.remove_device(i);
    }
    assert_eq!(view.bench.devices.len(), 2);
    for id in ["tkl_87", "layout_75", "layout_60"] {
        view.bench.choose_template(0, id);
        view.finish_bench();
        assert!(!view.bench.board_state.slots.is_empty());
        assert_eq!(view.bench.layout_index, 0);
    }
    view.bench.choose_template(0, "full_104");
    view.finish_bench();
    use keycap_profile::{Device,DeviceKind};
    let steam = Device::new(DeviceKind::Gamepad,"puck-test".into(),"Steam Controller".into());
    crate::update_devices(vec![steam.clone(),
        Device::new(DeviceKind::Keyboard,"key-test".into(),"Dell KB216 Wired Keyboard".into()),
        Device::new(DeviceKind::Mouse,"mouse-test".into(),"Razer Basilisk X HyperSpeed".into())]);
    let menu_x = view.bench.board_rect_public().x;
    click(&mut view, &mut rt, (menu_x+106.,91.));
    assert!(view.layout_menu_open);
    click(&mut view, &mut rt, (menu_x+45.,205.));
    screenshot(&mut view, &mut rt, &out, "devices-add.png",1440,680);
    click(&mut view, &mut rt, (menu_x+45.,132.));
    assert_eq!(view.bench.layout, steam.layout);
    view.settings.change_value(crate::theme::KEY, "graphite");
    screenshot(&mut view, &mut rt, &out, "graphite-controller.png", 1440, 680);
    view.settings.change_value(crate::theme::KEY, "fog");
    click(&mut view, &mut rt, (menu_x+30.,91.));
    screenshot(&mut view,&mut rt,&out,"devices.png",1440,680);
    click(&mut view,&mut rt,(menu_x+357.,204.));
    assert_eq!(view.bench.devices[1].id,steam.id);
    click(&mut view,&mut rt,(menu_x+397.,168.));
    assert_eq!(view.bench.devices[2].id,steam.id);
    assert_eq!(view.bench.layout,steam.layout);
    click(&mut view,&mut rt,(menu_x+290.,204.));
    click(&mut view,&mut rt,(menu_x+40.,168.));
    assert_eq!(keycap_profile::template(&view.bench.layout),"gamepad_ps5");

    for (i, name) in ["104", "mouse", "xbox", "ps5", "nintendo"]
        .iter()
        .enumerate()
        .skip(1)
    {
        if i == 1 {
            view.bench.layout_changed(i);
        } else {
            view.bench.choose_template(2,layout::LAYOUTS[i+3].0);
        }
        view.finish_bench();
        screenshot(&mut view, &mut rt, &out, &format!("02-{name}.png"), 1440, 680);
        if i == 1 {
            assert_eq!(view.bench.board_state.slots.len(), 5);
            assert!(!view.bench.waiting_for_binding());
        } else {
            assert_eq!(view.bench.board_state.slots.len(), 30);
            let pad = slot_point(&view, "PadLeftStickUpRight");
            assert!(view.bench.board_state.board().contains(pad.0, pad.1));
        }
    }
    view.bench.remove_device(2);
    crate::update_devices(vec![]);
    view.bench.layout_changed(0);
    view.finish_bench();

    let station = point(view.bench.board_state.station_rect());
    let rack = |v: &WorkbenchView, t: Tool| point(v.bench.board_state.tool_rect(t));
    let k_pt = slot_point(&view, "K");
    drag(&mut view, &mut rt, k_pt, station);
    assert!(view.bench.at_station);
    let r_text = rack(&view, Tool::Text);
    click(&mut view, &mut rt, r_text);
    take_tool(&mut view, &mut rt);
    assert_eq!(view.bench.held_tool(), Some(Tool::Text));
    let j_pt = slot_point(&view, "J");
    drag(&mut view, &mut rt, j_pt, station);
    assert!(view.bench.floating.is_none() && view.bench.at_station);
    assert_eq!(view.bench.processing.pattern_cap().unwrap().legend, "K");
    pointer(&mut view, &mut rt, (station.0 + 35.0, station.1 + 36.0), 0);
    screenshot(&mut view, &mut rt, &out, "02-single-key.png", 1440, 680);

    {
        let before = view.bench.processing.pattern_cap().unwrap().style.clone();
        view.bench.text_action(BenchTextAction::Text, "draft");
        view.finish_bench();
        assert_eq!(view.bench.lettering.tokens, "draft");
        view.bench.lettering.tokens = "{a}".into();
        let mut l = std::mem::take(&mut view.bench.lettering);
        lettering::request(&mut l, &mut view.bench, "layer");
        view.bench.lettering = l;
        view.finish_bench();
        assert_eq!(view.bench.processing.pattern_cap().unwrap().style, before);
        assert_eq!(view.bench.text_draft, "k");
        let mut l = std::mem::take(&mut view.bench.lettering);
        lettering::request(&mut l, &mut view.bench, "cancel");
        view.bench.lettering = l;
        view.finish_bench();
    }
    let r_text = rack(&view, Tool::Text);
    for kind in [3, 4] {
        pointer(&mut view, &mut rt, r_text, kind);
    }
    assert!(view.bench.held_tool().is_none() && view.bench.at_station);
    view.bench.action(BenchAction::ReturnStation);
    view.finish_bench();
    settle(&mut view, 0.25);

    view.bench.tab_changed(Tab::Icons);
    view.finish_bench();
    screenshot(&mut view, &mut rt, &out, "03-icons.png", 1440, 680);
    view.bench.tab_changed(Tab::Caps);
    view.finish_bench();
    screenshot(&mut view, &mut rt, &out, "03-catalog.png", 1440, 680);
    assert!(!view.bench.catalog.visible.is_empty());

    let amber = {
        let index = view
            .bench
            .catalog
            .styles
            .iter()
            .position(|s| s["id"] == "opaque_red")
            .unwrap();
        let rect = view
            .bench
            .catalog
            .visible
            .iter()
            .find(|(i, _)| *i == index)
            .unwrap()
            .1;
        point(rect)
    };
    let a_pt = slot_point(&view, "A");
    drag(&mut view, &mut rt, amber, a_pt);
    assert_eq!(view.bench.tab_public(), Tab::Layout);
    assert!(view.bench.floating.is_some());
    let d_pt = slot_point(&view, "D");
    let before_stroke = view.bench.profile.data["assignments"].clone();
    drag(&mut view, &mut rt, a_pt, d_pt);
    let after_stroke = view.bench.profile.data["assignments"].clone();
    click(&mut view, &mut rt, (1154., 91.));
    assert_eq!(view.bench.profile.data["assignments"], before_stroke);
    click(&mut view, &mut rt, (1212., 91.));
    assert_eq!(view.bench.profile.data["assignments"], after_stroke);
    assert_eq!(
        view.bench.profile.data["assignments"]["full_104"]["A"],
        "opaque_red"
    );
    assert_eq!(
        view.bench.profile.data["assignments"]["full_104"]["D"],
        "opaque_red"
    );
    for event in [3, 4] {
        pointer(&mut view, &mut rt, a_pt, event);
    }
    assert!(view.bench.floating.is_none());
    settle(&mut view, 0.25);

    let sp_pt = slot_point(&view, "Space");
    run_prepare_motion_checks(&mut view, &mut rt, &out, sp_pt);

    view.bench.text_action(BenchTextAction::Text, "WORKBENCH");
    view.bench.adjust(Adjustment::FontSize, 42.0);
    let font_path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../appearance/assets/OpenSans-SemiBold.ttf");
    let font_id = crate::fonts::import(&keycap_profile::user_dir(), &font_path).unwrap();
    view.bench.refresh_fonts();
    let font_index = view
        .bench
        .processing
        .fonts
        .iter()
        .position(|(id, _)| *id == font_id)
        .unwrap();
    view.bench.index_action(BenchIndexAction::Font, font_index);
    view.bench.nudge(Direction::Right);
    view.finish_bench();

    // A saved layout can already have multiple text layers on Space.
    let edited_layer = view.bench.layer_index.unwrap();
    let existing_labels = view.bench.layers.clone();
    let existing_count = existing_labels.len();
    for caption in ["B", "C"] {
        view.bench.action(BenchAction::AddText);
        view.bench.text_action(BenchTextAction::Text, caption);
    }
    view.finish_bench();
    assert_eq!(view.bench.thumbnails.len(), existing_count + 2);
    assert!(view.bench.thumbnails.iter().all(|im| !im.is_empty()));
    screenshot(&mut view, &mut rt, &out, "03a-layers.png", 1440, 680);

    let row = |v: &WorkbenchView, i: i32| {
        let st_r = v.bench.station_rect_public();
        (
            st_r.x + 38.0,
            st_r.y + st_r.h + 75.0 + 27.0 + 16.0 + 30.0 * i as f32,
        )
    };
    let r0 = row(&view, 0);
    let r2 = row(&view, 2);
    drag(&mut view, &mut rt, r0, r2);
    assert_eq!(view.bench.layer_index, Some(existing_count - 1));
    assert!(view.bench.layers[existing_count - 1].ends_with(" · C"));
    assert!(view.bench.layers[existing_count + 1].ends_with(" · B"));
    view.bench.lettering.reset();
    view.bench.action(BenchAction::LayerDelete);
    view.finish_bench();
    let r0 = row(&view, 0);
    click(&mut view, &mut rt, r0);
    assert_eq!(view.bench.layer_index, Some(existing_count));
    view.bench.action(BenchAction::LayerDelete);
    view.finish_bench();
    assert_eq!(view.bench.layers, existing_labels);
    view.bench.index_action(BenchIndexAction::Layer, 0);
    view.finish_bench();

    {
        let existing = {
            let style = &view.bench.processing.pattern_cap().unwrap().style;
            entries(style.get("arrange_marks").unwrap_or(&style["type_marks"])).to_vec()
        };
        screenshot(&mut view, &mut rt, &out, "03b-text.png", 1440, 680);
        view.bench.lettering.tokens = "AB CD".into();
        view.bench.lettering.edit();
        let st = view.bench.station_rect_public();
        let console_top = st.y + st.h + 14.0;
        click(&mut view, &mut rt, (st.x + st.w * 0.44, console_top + 126.));
        assert!(!view.bench.lettering.editing_layer);
        assert_eq!(view.bench.lettering.tokens, "AB CD");
        assert_eq!(view.bench.lettering.font_size, 14);

        let set_sample = |v: &mut WorkbenchView| {
            v.bench.lettering.arrangement = 1;
            v.bench.lettering.tokens = "{a} 印".into();
            v.bench.lettering.hollow = true;
            v.bench.lettering.primary = "#812123".into();
            v.bench.lettering.secondary = "#bed222".into();
            v.bench.lettering.gradient_angle = 15;
            v.bench.lettering.opacity = 1.0;
            v.bench.lettering.mix = 0.5;
            v.bench.lettering.edit();
        };
        set_sample(&mut view);
        let before = view.bench.processing.pattern_cap().unwrap().style.clone();
        let station_bytes = |v: &WorkbenchView| -> Vec<u32> {
            v.bench
                .pattern_caps
                .first()
                .unwrap()
                .bitmap
                .as_ref()
                .unwrap()
                .data
                .clone()
        };
        let saved = station_bytes(&view);
        settle(&mut view, 0.08);
        assert!(!view.bench.lettering.dirty);
        assert_eq!(before, view.bench.processing.pattern_cap().unwrap().style);
        assert_ne!(
            saved,
            station_bytes(&view),
            "live lettering preview did not render"
        );

        let mut l = std::mem::take(&mut view.bench.lettering);
        lettering::request(&mut l, &mut view.bench, "cancel");
        view.bench.lettering = l;
        assert_eq!(
            saved,
            station_bytes(&view),
            "cancel did not restore original cap"
        );
        assert!(!view.bench.lettering.pending);

        set_sample(&mut view);
        view.bench.lettering.editing_layer = false;
        settle(&mut view, 0.08);
        let preview = station_bytes(&view);
        for tab in [Tab::Caps, Tab::Layout] {
            view.bench.tab_changed(tab);
            view.finish_bench();
            assert_eq!(view.bench.tab_public(), tab);
            assert!(view.bench.lettering.pending);
            assert_eq!(station_bytes(&view), preview);
        }
        screenshot(&mut view, &mut rt, &out, "04i-small-controls.png", 985, 650);
        assert!(view.bench.lettering.pending);
        assert_eq!(view.bench.lettering.tokens, "{a} 印");
        view.resize(1440.0, 680.0);

        let mut l = std::mem::take(&mut view.bench.lettering);
        lettering::request(&mut l, &mut view.bench, "arrange");
        view.bench.lettering = l;
        view.finish_bench();
        assert!(!view.bench.lettering.pending);
        assert!(view.bench.lettering.error.is_empty());
        {
            let cap = view.bench.processing.pattern_cap().unwrap();
            let marks = entries(&cap.style["arrange_marks"]);
            assert_eq!(marks.len(), existing.len() + 8);
            assert_eq!(&marks[..existing.len()], existing.as_slice());
            let marks = &marks[existing.len()..];
            assert_eq!(marks[0]["text_logic"], "lower");
            assert_eq!(marks[1]["text"], "印");
            assert_eq!(marks[0]["font_effect"], "hollow");
            assert_ne!(marks[0]["color"], marks[4]["color"]);
        }
        screenshot(&mut view, &mut rt, &out, "04-lettering.png", 1440, 680);

        for key in ["d", "\u{f700}"] {
            view.on_key(key);
        }
        assert_eq!(
            (view.bench.lettering.offset_x, view.bench.lettering.offset_y),
            (2.0, -2.0)
        );
        view.bench.lettering.arrangement = 2;
        let mut l = std::mem::take(&mut view.bench.lettering);
        lettering::request(&mut l, &mut view.bench, "arrange");
        view.bench.lettering = l;
        view.finish_bench();
        let random = view.bench.processing.pattern_cap().unwrap().style["arrange_marks"].clone();
        assert_eq!(random[existing.len()]["arrangement_offset_x"], 2.0);
        view.bench.lettering.opacity = 0.45;
        let mut l = std::mem::take(&mut view.bench.lettering);
        lettering::request(&mut l, &mut view.bench, "arrange");
        view.bench.lettering = l;
        view.finish_bench();
        {
            let style = &view.bench.processing.pattern_cap().unwrap().style;
            for (m, old) in entries(&style["arrange_marks"])
                .iter()
                .zip(entries(&random))
            {
                assert_eq!(m["x"], old["x"]);
                assert_eq!(m["y"], old["y"]);
            }
        }
        view.bench.action(BenchAction::LayerDelete);
        view.finish_bench();
        assert_eq!(
            entries(&view.bench.processing.pattern_cap().unwrap().style["arrange_marks"]),
            existing.as_slice()
        );
    }

    let work = point(view.bench.board_state.station_rect());
    let r_color = rack(&view, Tool::Color);
    click(&mut view, &mut rt, r_color);
    take_tool(&mut view, &mut rt);
    assert_eq!(view.bench.held_tool(), Some(Tool::Color));
    pointer(&mut view, &mut rt, work, 0);
    pointer(&mut view, &mut rt, work, 1);
    assert!(view.bench.spray_active());
    settle(&mut view, 0.15);
    pointer(&mut view, &mut rt, work, 2);
    assert!(!view.bench.spray_active());
    view.finish_bench();
    assert!(view.bench.layers.iter().any(|s| s == "喷涂层"));
    assert_eq!(view.bench.thumbnails.len(), view.bench.layers.len());
    screenshot(&mut view, &mut rt, &out, "05a-spray.png", 1440, 680);
    for kind in [3, 4] {
        pointer(&mut view, &mut rt, work, kind);
    }
    assert!(view.bench.held_tool().is_none() && view.bench.at_station);

    view.bench.set_cap_flat(true);
    view.finish_bench();
    assert!(view.bench.flat_cap);
    let metal = view
        .bench
        .profile
        .materials()
        .iter()
        .filter(|m| !matches!(text(m, "id", ""), "icon" | "custom"))
        .position(|m| m["id"] == "metal")
        .unwrap();
    view.bench.change_workbench_tool(Tool::Material);
    view.bench.index_action(BenchIndexAction::Material, metal);
    view.bench
        .text_action(BenchTextAction::BodyColor, "#53a979");
    view.finish_bench();

    let fixture = out.join("pattern-fixture.png");
    image::RgbaImage::from_fn(48, 32, |x, y| {
        if (x / 6 + y / 6) % 2 == 0 {
            image::Rgba([226, 106, 75, 235])
        } else {
            image::Rgba([65, 143, 170, 255])
        }
    })
    .save(&fixture)
    .unwrap();
    view.bench.files.import_image(&fixture).unwrap();
    let pattern_index = entries(&view.bench.files.patterns["patterns"]).len() - 1;
    view.bench.pick_tool(Tool::Pattern);
    view.bench
        .index_action(BenchIndexAction::Pattern, pattern_index);
    view.finish_bench();
    assert_eq!(view.bench.effects.len(), 8);
    assert_eq!(view.bench.effects[2], "锤纹");
    view.bench.index_action(BenchIndexAction::Effect, 1);
    view.bench.adjust(Adjustment::Rotation, 18.0);
    view.finish_bench();
    let center_pt = view.bench.processing.pattern_tray.items[0].center;
    click(&mut view, &mut rt, center_pt);
    for kind in [3, 4] {
        pointer(&mut view, &mut rt, center_pt, kind);
    }
    assert!(view.bench.held_tool().is_none() && view.bench.at_station);
    assert_eq!(view.bench.effect_index, 1);
    let blue = view.bench.layer_index.unwrap();
    view.bench.action(BenchAction::PrintTray);
    view.bench.index_action(BenchIndexAction::Effect, 2);
    view.finish_bench();
    assert_eq!(view.bench.thumbnails.len(), blue + 2);
    screenshot(&mut view, &mut rt, &out, "05b-stamps.png", 1440, 680);
    let before_focus = view.bench.pattern_caps[0].bitmap.clone();
    let first = row(&view, 0);
    click(&mut view, &mut rt, first);
    assert!(
        view.bench.pattern_caps[0].bitmap != before_focus,
        "pattern outline"
    );

    let r0 = row(&view, 0);
    let r1 = row(&view, 1);
    drag(&mut view, &mut rt, r0, r1);
    assert_eq!(view.bench.effect_index, 2);
    assert_eq!(view.bench.layer_index, Some(blue));
    view.bench.action(BenchAction::LayerDelete);
    view.bench.index_action(BenchIndexAction::Layer, blue);
    view.finish_bench();
    assert_eq!(view.bench.effect_index, 1);
    screenshot(&mut view, &mut rt, &out, "05-text-pattern-edits.png", 1440, 680);

    view.bench.action(BenchAction::Collect);
    view.bench.action(BenchAction::ReturnStation);
    view.finish_bench();
    settle(&mut view, 0.25);

    let profile = Profile::load().unwrap();
    let style = profile.style("full_104", "Space").unwrap();
    assert_eq!(style["color"], "#53a979");
    assert_eq!(style["profile"], "flat");
    assert!(style["spray"]["rgba"].as_str().is_some_and(|s| !s.is_empty()));
    assert_eq!(style["text_layers"][edited_layer]["text"], "WORKBENCH");
    assert_eq!(style["text_layers"][edited_layer]["font_id"], font_id);
    assert!(
        entries(&style["stamps"])
            .iter()
            .any(|stamp| stamp["effect"] == "metal_blue"
                && stamp["edge_path"].as_str().is_some_and(|p| !p.is_empty()))
    );

    let global_prefix = format!("manual_custom_{}_", std::process::id());
    let saved_id = profile
        .styles("full_104")
        .iter()
        .filter_map(|s| s["id"].as_str())
        .find(|id| id.starts_with(&global_prefix))
        .unwrap()
        .to_owned();
    assert!(profile.is_global_custom(&saved_id));
    view.bench.tab_changed(Tab::Custom);
    view.finish_bench();
    screenshot(&mut view, &mut rt, &out, "05-custom.png", 1440, 680);

    let saved_point = loop {
        let found = view
            .bench
            .catalog
            .visible
            .iter()
            .find(|(i, _)| view.bench.catalog.styles[*i]["id"] == saved_id)
            .map(|(_, rect)| point(*rect));
        if let Some(at) = found {
            break at;
        }
        assert!(view.bench.catalog.page + 1 < view.bench.catalog.pages);
        view.bench.action(BenchAction::NextPage);
        view.finish_bench();
    };
    for kind in [0, 3, 4] {
        pointer(&mut view, &mut rt, saved_point, kind);
    }
    assert_eq!(view.bench.modal_public(), Modal::CatalogContext);
    view.bench.action(BenchAction::CopyStyle);
    view.finish_bench();
    let copied = Profile::load()
        .unwrap()
        .styles("full_104")
        .into_iter()
        .find(|style| style["copied_from"] == saved_id)
        .unwrap();
    assert!(Profile::load().unwrap().is_global_custom(copied["id"].as_str().unwrap()));
    view.bench.profile.assign("mouse_device", "MouseLeft", &saved_id);
    view.bench.profile.save().unwrap();
    for kind in [0, 3, 4] {
        pointer(&mut view, &mut rt, saved_point, kind);
    }
    view.bench.action(BenchAction::DeleteStyle);
    view.finish_bench();
    let profile = Profile::load().unwrap();
    assert!(!profile.is_global_custom(&saved_id));
    assert!(profile.style("mouse_device", "MouseLeft").is_none());

    // Applying in the tray never writes to still-mounted keys.
    let before = Profile::load().unwrap().style("full_104", "ArrowLeft");
    view.bench.action(BenchAction::PrintTray);
    view.finish_bench();
    assert_eq!(Profile::load().unwrap().style("full_104", "ArrowLeft"), before);

    view.bench.tab_changed(Tab::Presets);
    view.finish_bench();
    screenshot(&mut view, &mut rt, &out, "06-presets.png", 1440, 680);
    assert!(view.bench.presets.previews.iter().all(|p| !p.saved));
    view.bench.save_preset("离屏回放", true, true);
    view.finish_bench();
    assert!(view.bench.saved_presets_only() && view.bench.selected_preview.is_some());
    view.bench.action(BenchAction::ApplyPreset);
    view.finish_bench();
    assert_eq!(view.bench.tab_public(), Tab::Layout);
    assert_eq!(
        Profile::load().unwrap().style("full_104", "Space").unwrap()["color"],
        "#53a979"
    );

    // Empty-handed right clicks must neither clear an edited key nor start rebinding it.
    let space = slot_point(&view, "Space");
    for event in [3, 4, 3, 4] {
        pointer(&mut view, &mut rt, space, event);
    }
    let slot = view.bench.board_state.slots.iter().find(|s| s.id == "Space").unwrap();
    assert_eq!(view.bench.cap_for_slot(slot).unwrap().style["color"], "#53a979");
    assert!(!view.bench.waiting_for_binding());
    assert_eq!(
        Profile::load().unwrap().style("full_104", "Space").unwrap()["color"],
        "#53a979"
    );

    click(&mut view, &mut rt, (1284., 42.));
    assert!(view.settings_open);
    assert!(
        view.settings
            .rows
            .iter()
            .any(|row| row.key == "_effect" && row.kind == "header")
    );
    assert!(
        view.settings
            .rows
            .iter()
            .any(|row| row.key == "overlay_screen_index" && row.choices.len() == 2)
    );
    assert!(view.settings.rows.iter().all(|row| {
        !matches!(
            row.key.as_str(),
            "taskbar_intercept_mode" | "overlay_canvas_mode"
        )
    }));
    let floating = "overlay_floating";
    for (x, mode) in [(1274., "hud"), (1362., "pet"), (1186., "hidden")] {
        click(&mut view, &mut rt, (x, 199.));
        assert!(view.settings_open);
        assert_eq!(Profile::load().unwrap().data[floating], mode);
        let row = view.settings.rows.iter().find(|r| r.key == floating).unwrap();
        assert_eq!(row.selected, mode);
        assert_eq!(row.choices.len(), 3);
        if mode == "pet" {
            screenshot(&mut view, &mut rt, &out, "settings-pet.png", 1440, 680);
        }
    }
    for (x, enabled) in [(1361., false), (1271., true)] {
        click(&mut view, &mut rt, (x, 237.));
        let saved = Profile::load().unwrap().data;
        assert_eq!(saved["hud_pop_enabled"], enabled);
        assert_eq!(saved[floating], "hidden");
    }
    view.settings.change_value("fall_off_screen", "false");
    for (x, y, mode) in [
        (1271., 275., "all"),
        (1271., 313., "taskbar_only"),
        (1361., 275., "off"),
        (1361., 313., "none"),
        (1271., 275., "all"),
    ] {
        click(&mut view, &mut rt, (x, y));
        assert_eq!(
            Profile::load().unwrap().data["taskbar_intercept_mode"],
            mode
        );
    }
    view.settings.change_value("overlay_screen_index", "1");
    assert_eq!(Profile::load().unwrap().data["overlay_screen_index"], 1);
    assert_eq!(
        Profile::load().unwrap().data["overlay_hud_has_saved_position"],
        false
    );
    view.settings.change_value("overlay_screen_index", "0");
    screenshot(&mut view, &mut rt, &out, "07-settings.png", 1440, 680);

    // Isolated profiles always disable the Windows login task switch.
    // Toggle from the drawer and try both direction rows while automatic.
    let auto = "keycap_effect_auto_enabled";
    let launch = "keycap_launch_direction";
    let gravity = "keycap_gravity_direction";
    view.settings.change_value(auto, "false");
    click(&mut view, &mut rt, (1256., 421.)); // Down
    click(&mut view, &mut rt, (1361., 459.)); // Up
    click(&mut view, &mut rt, (1271., 383.)); // Auto on
    assert!(view.settings.rows.iter().all(|row| {
        row.disabled == matches!(row.key.as_str(), "start_with_windows" | "keycap_launch_direction" | "keycap_gravity_direction")
    }));
    click(&mut view, &mut rt, (1196., 421.));
    click(&mut view, &mut rt, (1271., 459.));
    click(&mut view, &mut rt, (1350., 497.)); // Force stays editable
    let saved = Profile::load().unwrap().data;
    assert_eq!(saved[auto], true);
    assert_eq!(saved[launch], "down");
    assert_eq!(saved[gravity], "up");
    assert_eq!(saved["keycap_launch_force_scale"], 1.5);
    screenshot(&mut view, &mut rt, &out, "settings-auto.png", 1440, 680);
    click(&mut view, &mut rt, (1361., 383.)); // Auto off
    assert!(view.settings.rows.iter().all(|row| row.disabled == (row.key == "start_with_windows")));
    screenshot(&mut view, &mut rt, &out, "settings-manual.png", 1440, 680);
    click(&mut view, &mut rt, (1196., 421.));
    click(&mut view, &mut rt, (1271., 459.));
    let saved = Profile::load().unwrap().data;
    assert_eq!(saved[launch], "up");
    assert_eq!(saved[gravity], "down");

    let previous_hud = saved["hud_scale"].clone();
    click(&mut view, &mut rt, (1350., 567.));
    let saved = Profile::load().unwrap().data;
    assert_eq!(saved["keycap_ui_scale"], 1.35);
    assert_eq!(saved["hud_scale"], previous_hud);
    click(&mut view, &mut rt, (1350., 605.));
    let saved = Profile::load().unwrap().data;
    assert_eq!(saved["keycap_ui_scale"], 1.35);
    assert_eq!(saved["hud_scale"], 1.45);
    view.settings.change_scale("keycap_ui_scale", 1.);
    view.settings.change_scale("hud_scale", 1.);

    if root.ends_with("default") {
        // This runs in the child with an isolated KEYCAP_USER_DIR.
        view.settings.change_value("ui_language", "en");
        screenshot(&mut view, &mut rt, &out, "settings-en.png", 1440, 680);
        assert!(view.on_scroll(-900., 1070., 240.));
        screenshot(&mut view, &mut rt, &out, "settings-en-input.png", 1440, 680);
        view.settings.change_value("ui_language", "zh");
        assert!(!view.settings.rows.iter().any(|r| r.key == "gamepad_1"));
    }

    view.on_key("\u{1b}");
    assert!(
        !view.settings_open,
        "first Escape closes the settings layer"
    );

    view.flight = None;
    screenshot(&mut view, &mut rt, &out, "08-small-window.png", 985, 650);
    {
        let board = view.bench.board_state.board();
        assert!(view.bench.board_state.slots.iter().all(|slot| {
            let r = slot.rect;
            board.contains(r.x, r.y) && board.contains(r.x + r.w, r.y + r.h)
        }));
    }
    view.resize(1440.0, 680.0);

    let extra_before = entries(&view.bench.files.library["extra_keys"]["full_104"]).len();
    let add = (1440. - 24. - 126., 91.);
    let eraser = (1440. - 24. - 37., 91.);
    click(&mut view, &mut rt, add);
    assert!(view.bench.waiting_for_binding());
    screenshot(&mut view, &mut rt, &out, "binding-small.png", 985, 650);
    screenshot(&mut view, &mut rt, &out, "binding.png", 1440, 680);
    let pending = view.bench.binding_target().unwrap();
    assert!(pending.y > slot_point(&view, "Space").1);
    assert!(view.bench.bind_waiting_key("MediaPlayPause"));
    view.finish_bench();
    assert_eq!(
        entries(&view.bench.files.library["extra_keys"]["full_104"]).len(),
        extra_before + 1
    );
    let extra_point = point(view.bench.board_state.slots.last().unwrap().rect);
    for event in [3, 4, 3, 4] {
        pointer(&mut view, &mut rt, extra_point, event);
    }
    assert_eq!(view.bench.board_state.slots.last().unwrap().binding, "MediaPlayPause");
    click(&mut view, &mut rt, add);
    assert!(view.bench.waiting_for_binding());
    view.on_key("\u{1b}");
    assert!(!view.bench.waiting_for_binding());
    let empty = point(view.bench.board_state.slots.last().unwrap().rect);
    for event in [3, 4] {
        pointer(&mut view, &mut rt, empty, event);
    }
    assert_eq!(view.bench.board_state.slots.len(), 104 + extra_before + 2);
    click(&mut view, &mut rt, empty);
    assert!(view.bench.binding_target().is_some());
    view.on_key("\u{1b}");
    drag(&mut view, &mut rt, eraser, empty);
    assert_eq!(
        entries(&view.bench.files.library["extra_keys"]["full_104"]).len(),
        extra_before + 1
    );
    let extra = point(view.bench.board_state.slots.last().unwrap().rect);
    let space = slot_point(&view, "Space");
    drag(&mut view, &mut rt, eraser, space);
    assert_eq!(view.bench.profile.style("full_104", "Space").unwrap()["color"], "#53a979");
    pointer(&mut view, &mut rt, eraser, 1);
    pointer(&mut view, &mut rt, extra, 0);
    assert!(view.tool_cursor_active());
    screenshot(&mut view, &mut rt, &out, "eraser-drag.png", 1440, 680);
    pointer(&mut view, &mut rt, extra, 3);
    pointer(&mut view, &mut rt, extra, 4);
    pointer(&mut view, &mut rt, extra, 2);
    assert!(view.bench.cap_for_slot(view.bench.board_state.slots.last().unwrap()).is_some());
    drag(&mut view, &mut rt, eraser, extra);
    assert_eq!(view.bench.board_state.slots.len(), 104 + extra_before + 1);
    assert!(view.bench.cap_for_slot(view.bench.board_state.slots.last().unwrap()).is_none());
    screenshot(&mut view, &mut rt, &out, "eraser-base.png", 1440, 680);
    drag(&mut view, &mut rt, eraser, extra);
    assert_eq!(view.bench.board_state.slots.len(), 104 + extra_before);

    let mut restored = 0;
    for preset in original_presets
        .iter()
        .filter(|p| p["type"] == "layout_snapshot")
    {
        let layout = text(preset, "layout_id", "");
        if !crate::layout::is_keyboard(layout) || !preset["assignments"].is_object() {
            continue;
        }
        view.bench.tab_changed(Tab::Presets);
        view.finish_bench();
        let toggle = (view.bench.board_rect_public().x + 172., 91.);
        click(&mut view, &mut rt, toggle);
        assert!(view.bench.saved_presets_only());
        view.bench.presets.selected = Some(text(preset, "id", "").to_owned());
        view.bench.action(BenchAction::ApplyPreset);
        view.finish_bench();
        assert_eq!(view.bench.tab_public(), Tab::Layout);
        assert_eq!(
            Profile::load().unwrap().data["assignments"][layout],
            preset["assignments"]
        );
        restored += 1;
    }
    println!("从原有预设回读并核对了 {restored} 个键盘快照。");
    println!("工作台离屏回放截图目录 {}", out.display());
}

#[test]
#[ignore = "run separately while the machine is idle"]
fn workbench_switch_timing() {
    const CHILD: &str = "KEYCAP_WORKBENCH_TIMING_CHILD";
    if let Some(dir) = std::env::var_os(CHILD) {
        let dir = Path::new(&dir);
        assert_eq!(keycap_profile::user_dir(), dir);
        let mut rt = GdiRuntime::new().unwrap();
        let mut view = WorkbenchView::new(Bench::open().unwrap());
        view.resize(1440.0, 680.0);
        measure_layout_switch(&mut view, &mut rt, dir);
        return;
    }
    let root = output_root().join(new_id("switch-timing"));
    let tmp = root.join("tmp");
    std::fs::create_dir_all(&tmp).unwrap();
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "bench::offscreen::workbench_switch_timing",
            "--ignored",
            "--nocapture",
        ])
        .env(CHILD, &root)
        .env("KEYCAP_USER_DIR", &root)
        .env("TEMP", &tmp)
        .env("TMP", &tmp)
        .output()
        .unwrap();
    println!("{}", String::from_utf8_lossy(&output.stdout));
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn measure_layout_switch(view: &mut WorkbenchView, rt: &mut GdiRuntime, out: &Path) {
    use std::time::Instant;
    let mut frame = Bitmap {
        width: 1440,
        height: 680,
        data: vec![0; 1440 * 680],
    };
    let mut samples = [const { Vec::new() }; 5];
    for i in 0..90 {
        view.bench.layout_changed(1);
        view.finish_bench();
        view.render(rt, &mut frame, 1.0);

        let start = Instant::now();
        view.bench.layout_changed(0);
        view.finish_bench();
        let callback = start.elapsed();
        let stages = view.bench.stages;
        view.render(rt, &mut frame, 1.0);
        let total = start.elapsed();
        if i >= 10 {
            for (series, time) in samples
                .iter_mut()
                .zip([callback, total, stages[0], stages[1], stages[2]])
            {
                series.push(time.as_secs_f64() * 1000.0);
            }
        }
    }
    let mut result =
        String::from("鼠标切回 104 键，纯 Rust GDI+ 渲染 1440×680，预热 10 次，测量 80 次（毫秒）\n");
    for (values, label) in samples.iter_mut().zip([
        "入口及同步",
        "入口至绘制",
        "布局计算",
        "样式与位图查找",
        "状态更新",
    ]) {
        values.sort_by(f64::total_cmp);
        let median = (values[39] + values[40]) * 0.5;
        result.push_str(&format!(
            "{label} · 中位数 {median:.3} · P95 {:.3}\n",
            values[75]
        ));
    }
    println!("{result}");
    std::fs::write(out.join("switch-timing.txt"), result).unwrap();
}

#[test]
fn shared_tray_switch_pick_apply_and_zoom() {
    let dir = output_root().join(new_id("shared-tray"));
    std::fs::create_dir_all(&dir).unwrap();
    let mut rt = GdiRuntime::new().unwrap();
    let mut v = WorkbenchView::new(Bench::open_in(&dir).unwrap());
    v.resize(1637., 680.);
    let bounds = v.bench.board_state.station_rect();
    let p = point(bounds);
    let targets = [(p.0 - 118., p.1), p, (p.0 + 118., p.1)];
    for (id, to) in ["A", "S", "D"].into_iter().zip(targets) {
        let start = point(
            v.bench
                .board_state
                .slots
                .iter()
                .find(|s| s.id == id)
                .unwrap()
                .rect,
        );
        drag(&mut v, &mut rt, start, to);
    }
    // Dropped caps join the selection. Continue with the last one alone.
    click(&mut v, &mut rt, targets[2]);
    let switch = |v: &mut WorkbenchView, rt: &mut GdiRuntime, page: Tool| {
        let pt = point(v.bench.board_state.tool_rect(page));
        click(v, rt, pt);
        assert_eq!(v.bench.tool_public(), page);
        assert!(v.bench.held_tool().is_none());
        assert_eq!(v.bench.pattern_count, 3);
        for (item, to) in v.bench.processing.pattern_tray.items.iter().zip(targets) {
            assert_eq!(item.center, to);
        }
    };
    let x = bounds.x + (bounds.w * 0.22).clamp(66., 104.) + 10.;
    let y = bounds.y + bounds.h + 15.;
    let width = bounds.x + bounds.w - x;
    let save = |v: &mut WorkbenchView, rt: &mut GdiRuntime, file: &str| {
        let mut b = Bitmap {
            width: 2600,
            height: 1080,
            data: vec![0; 2600 * 1080],
        };
        v.render(rt, &mut b, 1080. / 680.);
        image::save_buffer(
            dir.join(file),
            &b.to_rgb8(),
            2600,
            1080,
            image::ColorType::Rgb8,
        )
        .unwrap();
    };
    switch(&mut v, &mut rt, Tool::Material);
    let metal = v
        .bench
        .finishes()
        .position(|(id, _, _)| id == "metal")
        .unwrap();
    let choose = (
        x + (width + 5.) / 3. * (metal % 3) as f32 + 20.,
        y + 48. + 32. * (metal / 3) as f32,
    );
    click(&mut v, &mut rt, choose);
    assert_eq!(
        v.bench.processing.pattern_cap().unwrap().style["material"],
        "metal"
    );
    click(&mut v, &mut rt, (x + 80., y + 183.));
    let tint = v.bench.processing.pattern_cap().unwrap().style["color"].clone();
    assert!(tint.is_string());
    save(&mut v, &mut rt, "material.png");
    take_tool(&mut v, &mut rt);
    click(&mut v, &mut rt, p);
    assert_eq!(v.bench.processing.pattern_cap().unwrap().legend, "S");
    assert_eq!(
        v.bench.processing.pattern_cap().unwrap().style["color"],
        tint
    );
    click(&mut v, &mut rt, targets[0]);
    switch(&mut v, &mut rt, Tool::Effects);
    for (i, label, code) in [
        (0, "锤纹", "metal_hammer"),
        (2, "电蚀刻", "electro_etch"),
        (1, "阳极氧化", "metal_anodized"),
    ] {
        let choice = v.bench.effects.iter().position(|s| *s == label).unwrap();
        click(
            &mut v,
            &mut rt,
            (
                x + (width + 6.) * 0.5 * (choice % 2) as f32 + 26.,
                y + 55. + (choice / 2) as f32 * 36.,
            ),
        );
        assert_eq!(v.bench.processing.effect, code);
        let original = v.bench.pattern_caps[i].bitmap.as_ref().unwrap().data.clone();
        take_tool(&mut v, &mut rt);
        click(&mut v, &mut rt, targets[i]);
        assert_eq!(
            v.bench.processing.pattern_cap().unwrap().style["surface_finish"]["effect"],
            code
        );
        assert!(v.bench.pattern_caps[i].bitmap.as_ref().unwrap().data != original);
        pointer(&mut v, &mut rt, targets[i], 3);
        pointer(&mut v, &mut rt, targets[i], 4);
    }
    let finish = |v: &WorkbenchView| v.bench.processing.pattern_cap().unwrap().style["surface_finish"].clone();
    let mut prior = finish(&v);
    for _ in 0..2 {
        let old = v.bench.pattern_caps[1].bitmap.as_ref().unwrap().data.clone();
        click(&mut v, &mut rt, (x + 60., y + 212.));
        let next = finish(&v);
        assert_eq!(next["effect"], "metal_anodized");
        assert!(next["seed"].is_number());
        assert_ne!(next["seed"], prior["seed"]);
        assert!(v.bench.pattern_caps[1].bitmap.as_ref().unwrap().data != old);
        v.bench.step_history(false);
        v.bench.sync();
        assert_eq!(finish(&v), prior);
        v.bench.step_history(true);
        v.bench.sync();
        assert_eq!(finish(&v), next);
        prior = next;
    }
    save(&mut v, &mut rt, "effects.png");
    switch(&mut v, &mut rt, Tool::Text);
    save(&mut v, &mut rt, "text.png");
    switch(&mut v, &mut rt, Tool::Pattern);
    save(&mut v, &mut rt, "pattern.png");
    switch(&mut v, &mut rt, Tool::Color);
    let old = v.bench.processing.pattern_cap().unwrap().style.clone();
    click(&mut v, &mut rt, (x + 63., y + 163.));
    assert_eq!(v.bench.processing.pattern_cap().unwrap().style, old);
    save(&mut v, &mut rt, "spray.png");
    let anchor = (p.0 + 12., p.1 + 5.);
    let uv = v.bench.tray_uv(1, anchor);
    assert!(v.on_scroll(112., anchor.0, anchor.1));
    let zoomed = v.bench.tray_uv(1, anchor);
    assert!((zoomed.0 - uv.0).abs() < 0.001 && (zoomed.1 - uv.1).abs() < 0.001);
    let blank = (p.0 - 100., p.1 - 55.);
    let offset = (blank.0 + 36., blank.1 + 16.);
    assert!(v.bench.can_pan_tray(blank.0, blank.1));
    drag(&mut v, &mut rt, blank, offset);
    let tip = (anchor.0 + 36., anchor.1 + 16.);
    assert_eq!(v.bench.hit(tip.0, tip.1), Hit::PatternItem(1));
    let moved = v.bench.tray_uv(1, tip);
    assert!((moved.0 - uv.0).abs() < 0.001 && (moved.1 - uv.1).abs() < 0.001);
    switch(&mut v, &mut rt, Tool::Material);
    switch(&mut v, &mut rt, Tool::Color);
    take_tool(&mut v, &mut rt);
    pointer(&mut v, &mut rt, tip, 1);
    v.tick(0.03);
    pointer(&mut v, &mut rt, tip, 2);
    assert!(v.bench.processing.pattern_cap().unwrap().style["spray"]["rgba"].is_string());
    assert!(v.bench.processing.pattern_tray.items[2].cap.style["spray"].is_null());
    pointer(&mut v, &mut rt, tip, 3);
    pointer(&mut v, &mut rt, tip, 4);
    assert_eq!(v.bench.pattern_count, 3);
    pointer(&mut v, &mut rt, tip, 3);
    pointer(&mut v, &mut rt, tip, 4);
    settle(&mut v, 0.3);
    assert_eq!(v.bench.pattern_count, 2);
    let saved = Profile::load_in(&dir)
        .unwrap()
        .style("full_104", "S")
        .unwrap();
    assert_eq!(saved["surface_finish"]["effect"], "metal_anodized");
    assert_eq!(saved["surface_finish"], prior);
    assert_eq!(saved["color"], tint);
    assert!(saved["spray"]["rgba"].is_string());
    assert!(saved["stamps"].as_array().is_none_or(Vec::is_empty));
}

#[test]
fn single_text_ring_replaces_the_source_layer() {
    let dir = output_root().join(new_id("single-text-ring"));
    std::fs::create_dir_all(&dir).unwrap();
    let mut rt = GdiRuntime::new().unwrap();
    let mut view = WorkbenchView::new(Bench::open_in(&dir).unwrap());
    view.resize(1440., 680.);
    let station = point(view.bench.board_state.station_rect());
    let source = point(
        view.bench
            .board_state
            .slots
            .iter()
            .find(|slot| slot.id == "A")
            .unwrap()
            .rect,
    );
    drag(&mut view, &mut rt, source, station);
    view.bench.processing.ensure_text();
    view.finish_bench();
    assert_eq!(
        entries(
            &view
                .bench
                .processing
                .pattern_cap()
                .unwrap()
                .style["text_layers"]
        )
        .len(),
        1
    );

    view.bench.lettering.tokens = "A".into();
    view.bench.lettering.arrangement = 1;
    view.bench.lettering.group = 0;
    view.bench.lettering.editing_layer = false;
    view.bench.lettering.edit();
    let mut lettering = std::mem::take(&mut view.bench.lettering);
    assert!(lettering::request(&mut lettering, &mut view.bench, "arrange"));
    view.bench.lettering = lettering;
    view.finish_bench();

    let cap = view.bench.processing.pattern_cap().unwrap();
    assert!(entries(&cap.style["text_layers"]).is_empty());
    assert_eq!(entries(&cap.style["arrange_marks"]).len(), 6);
    assert!(cap
        .text_rows()
        .iter()
        .all(|row| matches!(row, TextRow::Group(_))));
}

#[test]
fn text_draft_belongs_to_the_cap_before_a_drop() {
    let dir = output_root().join(new_id("draft-drop"));
    std::fs::create_dir_all(&dir).unwrap();
    let mut rt = GdiRuntime::new().unwrap();
    let mut v = WorkbenchView::new(Bench::open_in(&dir).unwrap());
    v.resize(1440., 680.);
    let center = point(v.bench.board_state.station_rect());
    for (id, offset) in [("A", -65.), ("B", 65.)] {
        let from = point(
            v.bench
                .board_state
                .slots
                .iter()
                .find(|s| s.id == id)
                .unwrap()
                .rect,
        );
        drag(&mut v, &mut rt, from, (center.0 + offset, center.1));
        if id == "A" {
            v.active_field = Some(crate::view::FieldId::LetteringTokens);
            assert!(v.on_char('印'));
            settle(&mut v, 0.08);
            assert!(v.bench.lettering.pending);
        }
    }
    let tray = &v.bench.processing.pattern_tray.items;
    assert_eq!(tray[0].cap.style["text_layers"][0]["text"], "A印");
    assert!(
        tray[1].cap.style["text_layers"]
            .as_array()
            .is_none_or(Vec::is_empty)
    );
    assert!(!v.bench.lettering.pending);
    let second = tray[1].center;
    click(&mut v, &mut rt, second);
    assert_eq!(v.bench.lettering.tokens, "B");
    assert!(!v.bench.lettering.pending);
}

#[test]
fn saved_presets_toggle_keeps_each_page_and_clears_hidden_selections() {
    let dir = output_root().join(new_id("saved-presets"));
    std::fs::create_dir_all(&dir).unwrap();
    let mut rt = GdiRuntime::new().unwrap();
    let mut view = WorkbenchView::new(Bench::open_in(&dir).unwrap());
    view.resize(985., 650.);
    view.bench.tab_changed(Tab::Presets);
    view.finish_bench();
    let x = view.bench.board_rect_public().x;
    let toggle = (x + 172., 91.);
    let next = (x + 104., 91.);
    click(&mut view, &mut rt, next);
    let card = point(view.bench.presets.visible[0].1);
    click(&mut view, &mut rt, card);
    assert!(view.bench.selected_preview.is_some());
    click(&mut view, &mut rt, toggle);
    assert!(view.bench.saved_presets_only());
    assert!(view.bench.selected_preview.is_none());
    assert!(view.bench.presets.visible.is_empty());
    assert_eq!(view.bench.page_label, "1 / 1");
    assert_eq!(view.bench.page_buttons(), (false, false));
    click(&mut view, &mut rt, toggle);
    assert_eq!(view.bench.catalog.page, 1);
    for n in 1..=4 {
        view.bench.save_preset(&format!("自定义预设 {n}"), false, false);
        view.finish_bench();
    }
    assert_eq!(view.bench.page_label, "2 / 2");
    assert_eq!(view.bench.selected_preview, Some(3));
    assert!(view.bench.presets.previews.iter().all(|p| p.saved));
    click(&mut view, &mut rt, toggle);
    assert_eq!(view.bench.catalog.page, 1);
    assert!(view.bench.selected_preview.is_none());
    assert_eq!(view.bench.presets.previews.len(), view.bench.profile.presets().len());
    click(&mut view, &mut rt, toggle);
    assert_eq!(view.bench.page_label, "2 / 2");
    click(&mut view, &mut rt, card);
    assert_eq!(view.bench.selected_preview, Some(3));
    click(&mut view, &mut rt, (645., 91.));
    assert_eq!(view.bench.modal_public(), Modal::DeletePreset);
    click(&mut view, &mut rt, (590., 381.));
    assert_eq!(view.bench.page_label, "1 / 1");
    assert_eq!(view.bench.presets.previews.len(), 3);
    assert!(view.bench.selected_preview.is_none());
    if let Some(source) = std::env::var_os("KEYCAP_WORKBENCH_TEST_SAMPLE") {
        let saved = dir.join("copy");
        copy_fixture(Path::new(&source), &saved);
        let mut copy = WorkbenchView::new(Bench::open_in(&saved).unwrap());
        copy.bench.tab_changed(Tab::Presets);
        screenshot(&mut copy, &mut rt, &dir, "builtin.png", 1637, 680);
        let toggle = (copy.bench.board_rect_public().x + 172., 91.);
        click(&mut copy, &mut rt, toggle);
        assert_eq!(copy.bench.presets.previews.len(), entries(&copy.bench.files.presets["presets"]).len());
        screenshot(&mut copy, &mut rt, &dir, "saved.png", 1637, 680);
        println!("预设分开展示 {}", dir.display());
    }
}

#[test]
fn catalog_prints_fonts_presets_and_application() {
    let dir = output_root().join(new_id("catalog"));
    std::fs::create_dir_all(&dir).unwrap();
    let mut rt = GdiRuntime::new().unwrap();
    let mut view = WorkbenchView::new(Bench::open_in(&dir).unwrap());
    let choices = view.bench.font_choices();
    assert_eq!(choices.len(), 1 + keycap_appearance::bundled_fonts().count());
    assert!(choices.iter().all(|(id, _)| id == "builtin_glass_mono" || id.starts_with("gf_")));
    view.resize(1637., 680.);
    let show = |view: &mut WorkbenchView, rt: &mut GdiRuntime, file: &str| {
        let mut frame = Bitmap { width: 2600, height: 1080, data: vec![0; 2600 * 1080] };
        view.render(rt, &mut frame, 1080. / 680.);
        image::save_buffer(dir.join(file), &frame.to_rgb8(), 2600, 1080, image::ColorType::Rgb8).unwrap();
    };
    view.bench.tab_changed(Tab::Caps);
    view.finish_bench();
    show(&mut view, &mut rt, "caps.png");
    let mut samples = std::collections::HashSet::new();
    let mut fonts = std::collections::HashSet::new();
    for style in &view.bench.catalog.styles {
        assert_ne!(style["id"], "blank_special");
        if style["blank"] == true {
            continue;
        }
        let font = style["font_model"].as_str().unwrap();
        assert!(samples.insert(style["sample"].as_str().unwrap()));
        assert!(fonts.insert(font));
        assert_eq!(style["text_color"], "#000000");
        if std::env::var_os("KEYCAP_FONT_DIR").is_some() {
            assert!(keycap_appearance::bundled_fonts().any(|(id, _)| id == font));
        }
    }
    assert_eq!(fonts.len(), 37);
    view.bench.tab_changed(Tab::Icons);
    view.finish_bench();
    assert_eq!(view.bench.catalog.styles.len(), 26);
    assert_eq!(view.bench.catalog.pages, 1);
    assert_eq!(
        view.bench.catalog.visible.len(),
        view.bench.catalog.styles.len()
    );
    for style in &view.bench.catalog.styles {
        let path = style["stamps"][0]["image_path"].as_str().unwrap();
        assert!(style.get("font_text").is_none());
        let file = keycap_spec::print_path(path).unwrap();
        let file = if std::env::var_os("KEYCAP_PRINT_DIR").is_some() { file } else {
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../appearance/assets/prints").join(file.file_name().unwrap())
        };
        assert!(image::open(file).is_ok(), "{path}");
    }
    show(&mut view, &mut rt, "prints.png");
    let board = view.bench.board_state.board();
    view.bench.scroll(-1., board.x + 12., board.y + 12.);
    view.finish_bench();
    assert_eq!(view.bench.catalog.page, 0);
    let (index, rect) = view.bench.catalog.visible[0];
    let print = view.bench.catalog.styles[index]["stamps"][0]["image_path"].clone();
    let station = point(view.bench.station_rect_public());
    drag(&mut view, &mut rt, point(rect), station);
    assert!(view.bench.at_station);
    view.bench.processing.pattern_cap_mut().unwrap().style["material"] = json!("metal");
    view.bench.change_workbench_tool(Tool::Pattern);
    view.finish_bench();
    if std::env::var_os("KEYCAP_PRINT_DIR").is_some() {
        let bounds = view.bench.station_rect_public();
        let x = bounds.x + (bounds.w * 0.22).clamp(66., 104.) + 10.;
        let w = (bounds.x + bounds.w - x + 5.) / 3.;
        let y = bounds.y + bounds.h + 15. + 28. + 40. + 26. + 30. + 24. + 13.;
        for (i, code) in [
            (1, "metal_blue"), (2, "metal_hammer"), (3, "metal_anodized"), (4, "electro_etch"),
            (5, "edge"), (6, "duotone"), (7, "halftone"), (0, "print"),
        ] {
            click(&mut view, &mut rt, (x + w * ((i % 3) as f32 + 0.5), y + 32. * (i / 3) as f32));
            let stamp = &view.bench.processing.pattern_cap().unwrap().style["stamps"][0];
            assert_eq!(stamp["effect"], code);
            assert_eq!(stamp["original_path"], print);
            assert_eq!(stamp["image_path"] == print, i == 0);
        }
    }
    show(&mut view, &mut rt, "pattern.png");
    screenshot(&mut view, &mut rt, &dir, "pattern-small.png", 985, 650);
    view.resize(1637., 680.);
    view.bench.change_workbench_tool(Tool::Text);
    view.finish_bench();
    show(&mut view, &mut rt, "palette.png");
    view.bench.tab_changed(Tab::Presets);
    view.finish_bench();
    let first = point(view.bench.presets.visible[0].1);
    click(&mut view, &mut rt, first);
    assert!(view.bench.selected_preview.is_some());
    view.bench.scroll(-1., first.0, first.1);
    view.finish_bench();
    assert!(view.bench.selected_preview.is_none());
    assert_eq!(view.bench.catalog.page, 1);
    show(&mut view, &mut rt, "presets-2.png");
    view.bench.action(BenchAction::PreviousPage);
    view.finish_bench();
    let card = point(view.bench.presets.visible[1].1);
    click(&mut view, &mut rt, card);
    show(&mut view, &mut rt, "presets.png");
    let apply = (view.width - 271., 91.);
    click(&mut view, &mut rt, apply);
    assert_eq!(view.bench.tab, Tab::Layout);
    let profile = Profile::load_in(&dir).unwrap();
    assert_eq!(profile.style("full_104", "Enter").unwrap()["color"], "#15813A");
    assert_eq!(profile.style("full_104", "A").unwrap()["color"], "#46454B");
    show(&mut view, &mut rt, "applied.png");
    view.bench.tab_changed(Tab::Presets);
    view.finish_bench();
    view.bench.presets.selected = Some("ref_arcade".into());
    view.bench.action(BenchAction::ApplyPreset);
    view.finish_bench();
    assert_eq!(view.bench.profile.style("full_104", "Home").unwrap()["font_model"], "gf_pressstart2p");
    show(&mut view, &mut rt, "arcade.png");
    view.open_settings();
    show(&mut view, &mut rt, "settings.png");
    println!("目录复核 {}", dir.display());
}

#[test]
fn hover_font_only_previews_the_selected_tray_layer() {
    let dir = output_root().join(new_id("hover-font"));
    std::fs::create_dir_all(&dir).unwrap();
    if let Some(src) = std::env::var_os("KEYCAP_WORKBENCH_TEST_SAMPLE") {
        copy_fixture(Path::new(&src), &dir);
    }
    let mut rt = GdiRuntime::new().unwrap();
    let mut v = WorkbenchView::new(Bench::open_in(&dir).unwrap());
    if v.bench.font_choices().len() < 7 {
        return; // This pixel comparison needs the optional font pack.
    }
    v.settings.dark = true;
    let scale = 1080. / 680.;
    v.resize(2600. / scale, 680.);
    let st = v.bench.station_rect_public();
    let key = point(
        v.bench
            .board_state
            .slots
            .iter()
            .find(|s| s.id == "Esc")
            .unwrap()
            .rect,
    );
    drag(&mut v, &mut rt, key, point(st));
    settle(&mut v, 0.5);
    assert!(v.on_scroll(112., point(st).0, point(st).1));
    settle(&mut v, 0.5);
    let top = st.y + st.h + 15.;
    let left = st.x + (st.w * 0.22).clamp(66., 104.) + 10.;
    let field = (left + 24., top + 51.);
    let row = |i: usize| (left + 32., top + 89. + 32. * i as f32);
    let image = |v: &WorkbenchView| v.bench.pattern_caps[0].bitmap.clone().unwrap();
    let cap = |v: &WorkbenchView| v.bench.processing.pattern_cap().unwrap().clone();
    let save = |bmp: &Bitmap, name: &str| {
        image::save_buffer(
            dir.join(name),
            &bmp.to_rgb8(),
            bmp.width,
            bmp.height,
            image::ColorType::Rgb8,
        )
        .unwrap();
    };
    let mut frame = Bitmap {
        width: 2600,
        height: 1080,
        data: vec![0; 2600 * 1080],
    };
    let mut full = frame.clone();
    click(&mut v, &mut rt, (st.x + 24., top + 102.));
    let original = cap(&v);
    let old = image(&v);
    let old_id = v.bench.font_index;
    let last = v.bench.font_choices().len() - 1;
    let id = v.bench.font_choices()[last].0.clone();
    click(&mut v, &mut rt, field);
    v.on_scroll(-2000., field.0, field.1);
    v.render(&mut rt, &mut frame, scale);
    save(&frame, "original.png");
    let original_frame = frame.clone();
    let mut times = Vec::new();
    for i in (0..6).cycle().take(24) {
        let (x, y) = row(i);
        let start = std::time::Instant::now();
        assert!(v.on_pointer(PointerAction::Motion, x, y, false, false));
        assert!(v.render_font_preview(&mut rt, &mut frame, scale));
        times.push(start.elapsed().as_secs_f64() * 1000.);
        assert!(!v.on_pointer(PointerAction::Motion, x + 3., y, false, false));
        assert_eq!(v.bench.font_index, old_id);
        assert!(cap(&v) == original);
    }
    times.sort_by(f64::total_cmp);
    println!(
        "字体悬停 24 次，局部绘制中位数 {:.2} 毫秒，95 分位 {:.2} 毫秒。样张 {}",
        times[12],
        times[22],
        dir.display()
    );
    let preview = image(&v);
    assert!(old != preview);
    save(&frame, "hover.png");
    v.render(&mut rt, &mut full, scale);
    assert!(frame == full, "partial hover must match full paint");
    assert!(!v.on_key("\r"));
    pointer(&mut v, &mut rt, field, 0);
    assert!(v.render_font_preview(&mut rt, &mut frame, scale));
    assert!(
        frame == original_frame,
        "leaving the list must restore every pixel"
    );
    pointer(&mut v, &mut rt, row(5), 0);
    assert!(v.render_font_preview(&mut rt, &mut frame, scale));
    assert!(v.leave_font_list());
    assert!(v.render_font_preview(&mut rt, &mut frame, scale));
    assert!(image(&v) == old);
    pointer(&mut v, &mut rt, row(5), 0);
    assert!(v.render_font_preview(&mut rt, &mut frame, scale));
    for event in [1, 2] {
        pointer(&mut v, &mut rt, row(5), event);
    }
    v.render(&mut rt, &mut frame, scale);
    assert!(!v.fonts_open());
    assert_eq!(v.bench.font_index, Some(last));
    assert!(
        image(&v) == preview,
        "click must match the last hovered face"
    );
    assert!(!cap(&v).style["_preview"].is_boolean());
    assert_eq!(
        cap(&v).text_record(cap(&v).text_rows()[0])["font_model"],
        id
    );
    v.bench.step_history(false);
    v.finish_bench();
    assert!(cap(&v) == original && image(&v) == old);

    // Browsing and cancelling must leave redo available.
    click(&mut v, &mut rt, field);
    v.on_scroll(-2000., row(5).0, row(5).1);
    v.render(&mut rt, &mut frame, scale);
    pointer(&mut v, &mut rt, row(5), 3);
    pointer(&mut v, &mut rt, row(5), 4);
    v.render(&mut rt, &mut frame, scale);
    assert!(image(&v) == old && v.bench.history_buttons().1);

    // A draft may already have different text and a rotation.
    click(&mut v, &mut rt, (left - 22., top + 72.));
    v.bench.lettering.tokens = "Zip".into();
    v.bench.lettering.rotation = 24;
    v.bench.lettering.edit();
    settle(&mut v, 0.08);
    let draft = v.bench.lettering.clone();
    let draft_image = image(&v);
    let saved = cap(&v);
    click(&mut v, &mut rt, field);
    v.on_scroll(-2000., row(5).0, row(5).1);
    pointer(&mut v, &mut rt, row(5), 0);
    v.render(&mut rt, &mut frame, scale);
    let a = image(&v);
    assert!(a != draft_image);
    assert!(v.on_scroll(28., row(5).0, row(5).1));
    assert!(v.render_font_preview(&mut rt, &mut frame, scale));
    assert!(image(&v) != a);
    assert!(v.on_key("\u{1b}"));
    v.render(&mut rt, &mut frame, scale);
    assert_eq!(v.bench.lettering, draft);
    assert!(image(&v) == draft_image && cap(&v) == saved);
    click(&mut v, &mut rt, field);
    v.on_scroll(-2000., row(5).0, row(5).1);
    pointer(&mut v, &mut rt, row(5), 0);
    v.render(&mut rt, &mut frame, scale);
    assert!(image(&v) == a);
    click(&mut v, &mut rt, row(5));
    assert!(image(&v) == a);
    assert_eq!(cap(&v).style["arrange_marks"], saved.style["arrange_marks"]);

    // A held stamp previews a new impression but must not add one. A new
    // arrangement uses its own row even while the stamp is still held.
    take_tool(&mut v, &mut rt);
    let saved = cap(&v);
    let stamp = v.bench.processing.text_draft.clone();
    click(&mut v, &mut rt, field);
    pointer(&mut v, &mut rt, row(0), 0);
    v.render(&mut rt, &mut frame, scale);
    assert!(cap(&v) == saved && image(&v) != a);
    assert_eq!(v.bench.processing.text_draft, stamp);
    assert!(v.on_key("\u{1b}"));
    v.render(&mut rt, &mut frame, scale);
    assert!(image(&v) == a);
    click(&mut v, &mut rt, (left + 60., top + 132.));
    assert!(!v.bench.lettering.editing_layer);
    settle(&mut v, 0.1);
    click(&mut v, &mut rt, field);
    pointer(&mut v, &mut rt, row(0), 0);
    v.render(&mut rt, &mut frame, scale);
    let group_preview = image(&v);
    assert!(cap(&v) == saved);
    click(&mut v, &mut rt, row(0));
    assert_eq!(v.bench.font_index, Some(last - 5));
    assert!(image(&v) == group_preview);
}

#[test]
fn font_picker_and_new_layers_use_the_original_legend() {
    let dir = output_root().join(new_id("font-picker"));
    std::fs::create_dir_all(&dir).unwrap();
    if let Some(src) = std::env::var_os("KEYCAP_WORKBENCH_TEST_SAMPLE") {
        copy_fixture(Path::new(&src), &dir);
    }
    let font =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../appearance/assets/OpenSans-SemiBold.ttf");
    let imported = crate::fonts::import(&dir, &font).unwrap();
    let mut rt = GdiRuntime::new().unwrap();
    let mut v = WorkbenchView::new(Bench::open_in(&dir).unwrap());
    v.settings.dark = true;
    v.resize(1440., 680.);
    let st = v.bench.station_rect_public();
    let key = point(
        v.bench
            .board_state
            .slots
            .iter()
            .find(|s| s.id == "Esc")
            .unwrap()
            .rect,
    );
    drag(&mut v, &mut rt, key, point(st));
    settle(&mut v, 0.5);
    let top = st.y + st.h + 15.;
    let left = st.x + (st.w * 0.22).clamp(66., 104.) + 10.;
    let add = (left - 22., top + 72.);
    let field = (left + 24., top + 51.);
    let row = (left + 32., top + 89.);
    let row_height = 32.;
    let style = |v: &WorkbenchView| v.bench.processing.pattern_cap().unwrap().style.clone();
    let original = style(&v);
    let initial = v.bench.font_index;
    let count = v.bench.font_choices().len();
    let imported_index = v
        .bench
        .font_choices()
        .iter()
        .position(|(id, _)| id == &imported)
        .unwrap();
    click(&mut v, &mut rt, field);
    assert_eq!(v.bench.font_index, initial);
    v.on_scroll(2000., row.0, row.1);
    screenshot(&mut v, &mut rt, &dir, "open.png", 1440, 680);
    if count > 10 {
        assert!(v.on_scroll(-112., row.0, row.1));
        screenshot(&mut v, &mut rt, &dir, "scroll.png", 1440, 680);
    }
    assert!(v.on_key("\u{1b}"));
    assert_eq!(style(&v), original);
    assert!(!v.quit_requested);
    click(&mut v, &mut rt, field);
    click(&mut v, &mut rt, add);
    assert_eq!(style(&v), original, "outside click must not add a layer");
    click(&mut v, &mut rt, field);
    v.on_scroll(2000., row.0, row.1);
    let skip = imported_index.saturating_sub(5);
    v.on_scroll(-14. * skip as f32, row.0, row.1);
    click(
        &mut v,
        &mut rt,
        (row.0, row.1 + (imported_index - skip) as f32 * row_height),
    );
    assert_eq!(v.bench.font_index, Some(imported_index));
    for mark in entries(&style(&v)["arrange_marks"]) {
        assert_eq!(mark["font_id"], imported);
    }
    v.bench.step_history(false);
    v.finish_bench();
    assert_eq!(style(&v), original);
    click(&mut v, &mut rt, add);
    assert_eq!(v.bench.lettering.tokens, "Esc");
    assert_eq!(v.bench.layers.len(), 2);
    v.bench.lettering.tokens = "Edited".into();
    v.bench.lettering.edit();
    click(&mut v, &mut rt, add);
    assert_eq!(v.bench.layers.len(), 3);
    assert_eq!(v.bench.lettering.tokens, "Esc");
    let before = style(&v);
    let idx = v.bench.layer_index.unwrap();
    assert_eq!(before["text_layers"][idx - 1]["text"], "Edited");
    assert_eq!(before["text_layers"][idx]["text"], "Esc");
    let chosen = if v.bench.font_index == Some(count - 1) {
        0
    } else {
        count - 1
    };
    click(&mut v, &mut rt, field);
    if chosen == 0 {
        v.on_scroll(2000., row.0, row.1);
        click(&mut v, &mut rt, row);
    } else {
        if count > 6 {
            let scroll_x = st.x + st.w - 8.;
            drag(&mut v, &mut rt, (scroll_x, row.1), (scroll_x, 653.));
        }
        click(
            &mut v,
            &mut rt,
            (row.0, row.1 + row_height * (count.min(6) - 1) as f32),
        );
    }
    assert_eq!(v.bench.font_index, Some(chosen));
    let after = style(&v);
    assert_eq!(after["arrange_marks"], before["arrange_marks"]);
    assert_eq!(
        after["text_layers"][idx - 1],
        before["text_layers"][idx - 1]
    );
    assert_eq!(
        after["text_layers"][idx]["font_id"],
        v.bench.font_choices()[chosen].0
    );
    v.on_scroll(28., field.0, field.1);
    assert_eq!(style(&v), after);
    screenshot(&mut v, &mut rt, &dir, "new-layer.png", 1440, 680);
    click(&mut v, &mut rt, field);
    let down = chosen == 0;
    assert!(v.on_key(if down { "\u{f701}" } else { "\u{f700}" }));
    assert_eq!(style(&v), after);
    assert!(v.on_key("\r"));
    assert_eq!(v.bench.font_index, Some(if down { 1 } else { chosen - 1 }));
    v.bench.step_history(false);
    v.finish_bench();
    assert_eq!(style(&v), after);
    take_tool(&mut v, &mut rt);
    v.bench.lettering.tokens = "Stamp".into();
    v.bench.lettering.edit();
    click(&mut v, &mut rt, add);
    assert_eq!(v.bench.lettering.tokens, "Esc");
    assert_eq!(style(&v), after, "held stamp must only change its draft");
    v.settings.dark = false;
    v.resize(985., 650.);
    let st = v.bench.station_rect_public();
    let left = st.x + (st.w * 0.22).clamp(66., 104.) + 10.;
    click(&mut v, &mut rt, (left + 24., st.y + st.h + 61.));
    screenshot(&mut v, &mut rt, &dir, "compact.png", 985, 650);
    assert!(v.on_key("\u{1b}"));
    assert_eq!(v.bench.held_tool(), Some(Tool::Text));
    v.settings.dark = true;
    v.resize(1637., 680.);
    let st = v.bench.station_rect_public();
    click(&mut v, &mut rt, (st.x + 146., st.y + st.h + 66.));
    v.on_scroll(2000., st.x + 146., st.y + st.h + 66.);
    let mut frame = Bitmap {
        width: 2600,
        height: 1080,
        data: vec![0; 2600 * 1080],
    };
    v.render(&mut rt, &mut frame, 1080. / 680.);
    image::save_buffer(
        dir.join("wide.png"),
        &frame.to_rgb8(),
        2600,
        1080,
        image::ColorType::Rgb8,
    )
    .unwrap();
}

#[test]
fn lettering_layer_rotation_and_dye() {
    let dir = output_root().join(new_id("layers"));
    std::fs::create_dir_all(&dir).unwrap();
    if let Some(src) = std::env::var_os("KEYCAP_WORKBENCH_TEST_SAMPLE") {
        copy_fixture(Path::new(&src), &dir);
    }
    let mut rt = GdiRuntime::new().unwrap();
    let mut v = WorkbenchView::new(Bench::open_in(&dir).unwrap());
    v.settings.dark = v.bench.profile.data[crate::theme::KEY] == "graphite";
    v.resize(1440., 680.);
    let st = v.bench.station_rect_public();
    let key = point(
        v.bench
            .board_state
            .slots
            .iter()
            .find(|s| s.id == "Esc")
            .unwrap()
            .rect,
    );
    drag(&mut v, &mut rt, key, point(st));
    settle(&mut v, 0.5);
    let top = st.y + st.h + 15.;
    let left = st.x + (st.w * 0.22).clamp(66., 104.) + 10.;
    let w = st.x + st.w - left;
    let row = (st.x + 28., top + 102.);
    let tool = |v: &WorkbenchView, tool| point(v.bench.board_state.tool_rect(tool));
    let color = tool(&v, Tool::Color);
    let text = tool(&v, Tool::Text);
    let style = |v: &WorkbenchView| v.bench.processing.pattern_cap().unwrap().style.clone();
    let bytes = |v: &WorkbenchView| v.bench.pattern_caps[0].bitmap.clone().unwrap();
    let sample = style(&v);
    println!(
        "图层样张 {}，Esc 原排列 {} 个字块",
        dir.display(),
        entries(&sample["arrange_marks"]).len()
    );
    let original = bytes(&v);
    assert_eq!(v.bench.layers.len(), 1);
    assert_eq!(v.bench.thumbnails.len(), 1);
    click(&mut v, &mut rt, row);
    assert!(bytes(&v) != original, "the selected text must be outlined");
    assert_eq!(style(&v), sample);
    click(&mut v, &mut rt, color);
    assert!(
        bytes(&v) == original,
        "switching tools must clear the outline"
    );
    let dye = (left + w * 0.25, top + 14.);
    let red = (left + w - 9., top + 80.);
    click(&mut v, &mut rt, dye);
    assert!(v.bench.dyeing());
    assert_eq!(v.bench.held_tool(), None);
    click(&mut v, &mut rt, red);
    assert!(bytes(&v) != original);
    let changed = style(&v);
    assert_eq!(changed["color"], sample["color"]);
    if entries(&sample["arrange_marks"]).is_empty() {
        assert_eq!(changed["text_color"], "#e04443");
        assert!(changed["text_layers"].is_null() || entries(&changed["text_layers"]).is_empty());
    } else {
        for (m, prior) in entries(&changed["arrange_marks"])
            .iter()
            .zip(entries(&sample["arrange_marks"]))
        {
            assert_eq!(m["primary_color"], "#e04443");
            for field in [
                "x",
                "y",
                "rotation",
                "text",
                "font_model",
                "sequence_group_rotation",
            ] {
                assert_eq!(m[field], prior[field]);
            }
        }
    }
    v.bench.step_history(false);
    v.finish_bench();
    assert_eq!(style(&v), sample);
    v.bench.step_history(true);
    v.finish_bench();
    assert_eq!(style(&v), changed);
    click(&mut v, &mut rt, text);
    if v.bench.lettering.editing_layer {
        click(&mut v, &mut rt, (left + 62., top + 132.));
    }
    assert!(!v.bench.lettering.editing_layer);
    let tilt = v.bench.lettering.rotation;
    assert_eq!(v.bench.lettering.group_rotation, 0);
    click(&mut v, &mut rt, (left + 20., top + 216.));
    let dial = (left + w * 0.60, top + 175.);
    drag(&mut v, &mut rt, dial, (dial.0 + 36.25, dial.1));
    assert_eq!(v.bench.lettering.group_rotation, 90);
    assert_eq!(v.bench.lettering.rotation, tilt);
    settle(&mut v, 0.08);
    let apply = (left + w - 28., 642.);
    click(&mut v, &mut rt, apply);
    assert_eq!(v.bench.layers.len(), 1);
    let vertical = style(&v);
    let marks = entries(&vertical["arrange_marks"]);
    assert_eq!(marks.len(), 3);
    assert!((number(&marks[0], "x", 0.) - number(&marks[2], "x", 0.)).abs() < 0.001);
    assert!(number(&marks[2], "y", 0.) - number(&marks[0], "y", 0.) > 60.);
    assert_eq!(marks[0]["sequence_group_rotation"], 90.);
    assert_eq!(marks[0]["sequence_glyph_rotation"], tilt as f32);
    assert!(v.on_scroll(112., st.x + st.w / 2., st.y + st.h / 2.));
    settle(&mut v, 0.3);
    let flat = bytes(&v);
    click(&mut v, &mut rt, row);
    assert!(bytes(&v) != flat);
    screenshot(&mut v, &mut rt, &dir, "vertical.png", 1440, 680);
    // Counter-rotate the glyphs while leaving the line vertical. Reset must
    // return to the saved size and angles, without creating another group.
    let size = (left + 18., top + 95.);
    let size_dx = (12 - v.bench.lettering.font_size) as f32 * 145. / 156.;
    drag(&mut v, &mut rt, size, (size.0 + size_dx, size.1));
    let glyph = (left + 40., top + 175.);
    let glyph_dx = (-90 - tilt) as f32 * 145. / 360.;
    drag(&mut v, &mut rt, glyph, (glyph.0 + glyph_dx, glyph.1));
    settle(&mut v, 0.08);
    assert_eq!(v.bench.lettering.rotation, -90);
    assert_eq!(v.bench.lettering.group_rotation, 90);
    assert_eq!(v.bench.lettering.font_size, 12);
    screenshot(&mut v, &mut rt, &dir, "upright.png", 1440, 680);
    click(&mut v, &mut rt, (left + w / 2., 642.));
    assert_eq!(v.bench.lettering.rotation, tilt);
    assert_eq!(style(&v), vertical);
    click(&mut v, &mut rt, (left - 21., top + 71.));
    assert_eq!(v.bench.layers.len(), 2);
    assert_eq!(v.bench.layer_index, Some(0));
    click(&mut v, &mut rt, color);
    click(&mut v, &mut rt, red);
    let two = style(&v);
    assert_eq!(two["arrange_marks"], vertical["arrange_marks"]);
    assert_eq!(two["text_layers"][0]["color"], "#e04443");
    click(&mut v, &mut rt, row);
    assert_eq!(v.bench.layer_index, Some(1));
    let orange = (left + w - 70., top + 139.);
    click(&mut v, &mut rt, orange);
    let dyed = style(&v);
    assert_eq!(dyed["text_layers"], two["text_layers"]);
    assert_ne!(
        dyed["arrange_marks"][0]["color"],
        two["arrange_marks"][0]["color"]
    );
    screenshot(&mut v, &mut rt, &dir, "dye.png", 1440, 680);
    click(&mut v, &mut rt, (left + 144., top + 49.));
    click(&mut v, &mut rt, (left + w - 70., top + 161.));
    let gradient = (left + w - 62., top + 206.);
    let angle_dx = (90 - v.bench.lettering.gradient_angle) as f32 * 145. / 360.;
    drag(&mut v, &mut rt, gradient, (gradient.0 + angle_dx, gradient.1));
    assert_eq!(v.bench.lettering.gradient_angle, 90);
    let mixed = style(&v);
    assert_eq!(mixed["text_layers"], two["text_layers"]);
    let group = &mixed["arrange_marks"];
    assert_eq!(group[0]["color_mix"], 0.5);
    assert_ne!(group[0]["color"], group[2]["color"]);
    screenshot(&mut v, &mut rt, &dir, "gradient.png", 1440, 680);
    v.bench.step_history(false);
    v.finish_bench();
    v.bench.step_history(false);
    v.finish_bench();
    assert_eq!(style(&v), dyed);
    click(&mut v, &mut rt, (left + 35., top + 49.));
    // A drag changes the preview before release but is a single undo step.
    pointer(&mut v, &mut rt, (left + 55., top + 87.), 1);
    pointer(&mut v, &mut rt, (left + 86., top + 107.), 0);
    settle(&mut v, 0.05);
    let mid = style(&v);
    assert_ne!(mid["arrange_marks"], dyed["arrange_marks"]);
    pointer(&mut v, &mut rt, (left + 105., top + 131.), 0);
    pointer(&mut v, &mut rt, (left + 105., top + 131.), 2);
    assert_ne!(style(&v)["arrange_marks"], mid["arrange_marks"]);
    v.bench.step_history(false);
    v.finish_bench();
    assert_eq!(style(&v), dyed);
    screenshot(&mut v, &mut rt, &dir, "compact.png", 985, 650);
    v.resize(1440., 680.);
    v.bench.action(BenchAction::ReturnStation);
    v.finish_bench();
    settle(&mut v, 0.3);
    let saved = Profile::load_in(&dir).unwrap();
    let saved = saved.style("full_104", "Esc").unwrap();
    // Compare at the same JSON boundary as the saved profile. Coordinates
    // are consumed as f32, while parsing an f64 decimal can change its last bit.
    let expected: Value = serde_json::from_str(&dyed.to_string()).unwrap();
    assert_eq!(saved["text_layers"], expected["text_layers"]);
    assert_eq!(saved["arrange_marks"], expected["arrange_marks"]);
    assert!(saved.get("_preview").is_none());
    click(&mut v, &mut rt, text);
    drag(&mut v, &mut rt, key, point(st));
    settle(&mut v, 0.3);
    assert_eq!(v.bench.layers.len(), 2);
    assert_eq!(v.bench.lettering.group_rotation, 90);
    assert_eq!(v.bench.lettering.rotation, tilt);
    assert!(!v.bench.processing.highlight_layer);
    let glyph = (left + 25., top + 175.);
    drag(&mut v, &mut rt, glyph, (glyph.0 + 12.1, glyph.1));
    click(&mut v, &mut rt, apply);
    let turned = style(&v);
    assert_eq!(v.bench.lettering.rotation, tilt + 30);
    for (prior, m) in entries(&dyed["arrange_marks"])
        .iter()
        .zip(entries(&turned["arrange_marks"]))
    {
        for field in ["x", "y", "color", "sequence_group_rotation"] {
            assert_eq!(m[field], prior[field]);
        }
    }
    v.bench.action(BenchAction::LayerDelete);
    v.finish_bench();
    assert_eq!(v.bench.layers.len(), 1);
    assert_eq!(style(&v)["text_layers"], two["text_layers"]);
    v.bench.action(BenchAction::LayerDelete);
    v.finish_bench();
    assert!(v.bench.layers.is_empty());
}
