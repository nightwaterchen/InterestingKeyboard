use super::*;
use crate::{
    canvas::{Align, Bitmap, GdiRuntime, PaintSurface},
    view::WorkbenchView,
};
use std::{path::Path, sync::Arc, time::Instant};

fn frame(w: u32, h: u32) -> Bitmap {
    Bitmap {
        width: w,
        height: h,
        data: vec![0; (w * h) as usize],
    }
}

fn save(bitmap: &Bitmap, dir: &Path, name: &str) {
    image::save_buffer(
        dir.join(name),
        &bitmap.to_rgb8(),
        bitmap.width,
        bitmap.height,
        image::ColorType::Rgb8,
    )
    .unwrap();
}

#[test]
fn moving_glass_and_long_caps_matches_a_fresh_frame() {
    use offscreen::pointer;
    let dir = offscreen::output_root().join(new_id("drag"));
    let mut rt = GdiRuntime::new().unwrap();
    let mut view = WorkbenchView::new(Bench::open_in(&dir).unwrap());
    let scale = 1009. / 650.;
    view.resize(2574. / scale, 650.);
    let mut pixels = frame(2574, 1009);
    let mut reference = pixels.clone();
    let center = |r: Rect| (r.x + r.w * 0.5, r.y + r.h * 0.5);
    let seat = |v: &WorkbenchView, id: &str| {
        center(
            v.bench
                .board_state
                .slots
                .iter()
                .find(|s| s.id == id)
                .unwrap()
                .rect,
        )
    };
    let mut verify = |v: &mut WorkbenchView, rt: &mut GdiRuntime, img: &mut Bitmap, at| {
        assert!(v.only_caps_changed(), "拖动触发了全窗口刷新 {at:?}");
        assert!(v.render_caps(rt, img, scale));
        v.render(rt, &mut reference, scale);
        let mismatch = img
            .data
            .iter()
            .zip(&reference.data)
            .position(|(a, b)| a != b);
        assert!(
            mismatch.is_none(),
            "局部刷新后有残影 {at:?}, 首个差异 {:?}",
            mismatch.map(|p| (p % 2574, p / 2574))
        );
    };

    let tray = center(view.bench.board_state.tray_rect(4));
    let station = center(view.bench.board_state.station_rect());
    view.bench.profile.assign("full_104", "A", "ice_purple");
    view.bench.tab_changed(Tab::Caps);
    view.finish_bench();
    let sample = &view.bench.popup_caps[0];
    assert_eq!((sample.w, sample.h), (52., 52.));
    view.bench.tab_changed(Tab::Layout);
    view.finish_bench();
    for key in ["A", "Space"] {
        let origin = seat(&view, key);
        let old = view
            .bench
            .caps
            .iter()
            .find(|t| t.on_board && Rect::new(t.x, t.y, t.w, t.h).contains(origin.0, origin.1))
            .unwrap()
            .bitmap
            .clone()
            .unwrap();
        view.render(&mut rt, &mut pixels, scale);
        pointer(&mut view, &mut rt, origin, 1);
        for pos in [
            (origin.0 - 23., origin.1),
            (19., 24.),
            (-390., 133.),
            (1648., 643.),
            (1590., 32.),
            (70., 330.),
            station,
            tray,
        ] {
            pointer(&mut view, &mut rt, pos, 0);
            assert!(Arc::ptr_eq(
                &old,
                view.bench
                    .floating
                    .as_ref()
                    .unwrap()
                    .bitmap
                    .as_ref()
                    .unwrap()
            ));
            verify(&mut view, &mut rt, &mut pixels, pos);
        }
        pointer(&mut view, &mut rt, tray, 2);
        view.render(&mut rt, &mut pixels, scale);
        if key == "Space" {
            for dt in [0.04, 0.08, 0.10, 0.10, 0.10] {
                view.tick(dt);
                verify(&mut view, &mut rt, &mut pixels, tray);
            }
            view.tick(0.15);
            assert!(view.bench.prepare_insert.is_none());
        }
        pointer(&mut view, &mut rt, tray, 3);
        pointer(&mut view, &mut rt, tray, 4);
        view.render(&mut rt, &mut pixels, scale);
        assert!(view.flight.is_some());
        for _ in 0..4 {
            view.tick(0.05);
            verify(&mut view, &mut rt, &mut pixels, origin);
        }
        assert!(view.flight.is_none());
    }

    // Drag across another loose cap. Both caps and the tray actions must match
    // a fresh paint, including where the moving cap leaves the tray.
    view.bench.change_workbench_tool(Tool::Pattern);
    view.finish_bench();
    view.render(&mut rt, &mut pixels, scale);
    let bounds = view.bench.pattern_bounds();
    let row = bounds.y + bounds.h * 0.5;
    for (key, x) in [("H", 70.), ("J", 170.)] {
        let pos = (bounds.x + x, row);
        let start = seat(&view, key);
        pointer(&mut view, &mut rt, start, 1);
        pointer(&mut view, &mut rt, pos, 0);
        pointer(&mut view, &mut rt, pos, 2);
        view.render(&mut rt, &mut pixels, scale);
    }
    assert_eq!(view.bench.pattern_caps.len(), 2);
    // Moving caps and zooming a settled tray reuse the same clean floor.
    let mut zoomed = frame(2574, 1009);
    for dy in [28., 56., -28., -56.] {
        assert!(view.on_scroll(dy, station.0, station.1));
        assert!(view.can_zoom_tray_in_place(station.0, station.1));
        assert!(view.render_caps(&mut rt, &mut pixels, scale));
        view.render(&mut rt, &mut zoomed, scale);
        assert!(pixels.data == zoomed.data, "缩放浅盘后局部绘制与整帧不一致");
    }
    let first = view.bench.processing.pattern_tray.items[0].center;
    let second = view.bench.processing.pattern_tray.items[1].center;
    pointer(&mut view, &mut rt, first, 1);
    view.render(&mut rt, &mut pixels, scale);
    for x in [100., 130., 155., 175., 220., 450., 200.] {
        let pos = (bounds.x + x, row);
        pointer(&mut view, &mut rt, pos, 0);
        verify(&mut view, &mut rt, &mut pixels, pos);
    }
    assert_ne!(view.bench.processing.pattern_tray.items[1].center, second);
}

#[test]
fn warmed_pages_and_settings_match_a_fresh_frame() {
    let dir = offscreen::output_root().join(new_id("warm-pages"));
    let mut rt = GdiRuntime::new().unwrap();
    let mut warmed = WorkbenchView::new(Bench::open_in(&dir).unwrap());
    let mut fresh = WorkbenchView::new(Bench::open_in(&dir).unwrap());
    let mut a = frame(2600, 1080);
    let mut b = a.clone();
    let scale = 1080. / 680.;
    let width = 2600. / scale;
    for v in [&mut warmed, &mut fresh] {
        v.resize(width, 680.);
    }
    warmed.render(&mut rt, &mut a, scale);
    let history = warmed.bench.history_buttons();
    let mut chunks = 0;
    while warmed.warm_page(&mut rt) {
        chunks += 1;
        assert!(chunks < 3000);
    }
    assert!(chunks > 6);
    assert_eq!(warmed.bench.tab_public(), Tab::Layout);
    assert_eq!(warmed.bench.history_buttons(), history);
    assert!(warmed.bench.catalog.visible.is_empty() && warmed.bench.presets.visible.is_empty());
    let board = warmed.bench.board_rect_public();
    for tab in [Tab::Caps, Tab::Icons, Tab::Custom, Tab::Presets] {
        for v in [&mut warmed, &mut fresh] {
            v.bench.tab_changed(tab);
            v.finish_bench();
        }
        for dy in [0., -28., 28.] {
            if dy != 0. {
                let pos = (board.x + 120., board.y + 80.);
                warmed.on_scroll(dy, pos.0, pos.1);
                fresh.bench.scroll(dy, pos.0, pos.1);
                fresh.finish_bench();
            }
            warmed.render(&mut rt, &mut a, scale);
            fresh.render(&mut rt, &mut b, scale);
            assert_eq!(warmed.bench.page_label, fresh.bench.page_label);
            assert_eq!(
                warmed.bench.catalog.visible.len(),
                fresh.bench.catalog.visible.len()
            );
            if a.data != b.data {
                let changed: Vec<_> = a
                    .data
                    .iter()
                    .zip(&b.data)
                    .enumerate()
                    .filter(|(_, (a, b))| a != b)
                    .map(|(i, _)| i)
                    .collect();
                panic!(
                    "预热页面与即时绘制不同 {tab:?} {dy} count {} x={:?}..{:?} y={}..{}",
                    changed.len(),
                    changed.iter().map(|p| p % 2600).min(),
                    changed.iter().map(|p| p % 2600).max(),
                    changed[0] / 2600,
                    changed.last().unwrap() / 2600
                );
            }
        }
    }
    for v in [&mut warmed, &mut fresh] {
        v.open_settings();
    }
    warmed.render(&mut rt, &mut a, scale);
    // Wheel over a choice button also scrolls the drawer.
    assert!(warmed.on_scroll(-28., width - 90., 237.));
    assert!(warmed.settings.scroll_y > 0.);
    fresh.settings.scroll_y = warmed.settings.scroll_y;
    warmed.render(&mut rt, &mut a, scale);
    fresh.render(&mut rt, &mut b, scale);
    assert!(a.data == b.data, "滚动后的设置与即时绘制不同");
}

#[test]
fn raised_space_can_be_picked_up_above_the_tray() {
    use offscreen::{click, drag, pointer};
    let dir = offscreen::output_root().join(new_id("lift-space"));
    std::fs::create_dir_all(&dir).unwrap();
    let mut rt = GdiRuntime::new().unwrap();
    let mut view = WorkbenchView::new(Bench::open_in(&dir).unwrap());
    view.resize(1440., 680.);
    let center = |r: Rect| (r.x + r.w * 0.5, r.y + r.h * 0.5);
    let space = view
        .bench
        .board_state
        .slots
        .iter()
        .find(|s| s.id == "Space")
        .unwrap();
    let from = center(space.rect);
    let slot = center(view.bench.board_state.tray_rect(8));
    let work = center(view.bench.board_state.station_rect());
    let overlap = (slot.0, 31.);
    drag(&mut view, &mut rt, from, slot);
    pointer(&mut view, &mut rt, work, 0);
    view.bench.tick_prepare_motion(0.55);
    pointer(&mut view, &mut rt, slot, 0);
    let mut patch = frame(2160, 1020);
    let mut full = patch.clone();
    view.render(&mut rt, &mut patch, 1.5);
    for _ in 0..10 {
        if view.tick(0.016) {
            assert!(view.only_caps_changed() && view.render_caps(&mut rt, &mut patch, 1.5));
        }
    }
    pointer(&mut view, &mut rt, overlap, 0);
    view.render(&mut rt, &mut full, 1.5);
    assert!(patch.data == full.data, "升起的长键局部重绘应与整窗一致");
    save(&full.crop(0, 0, 800, 250).unwrap(), &dir, "raised.png");

    // The old button area is inert, including while the long cap moves.
    click(&mut view, &mut rt, (slot.0 - 50., overlap.1));
    view.tick(0.3);
    assert!(view.bench.prepare_box.cells[8].is_some());
    view.render(&mut rt, &mut full, 1.5);
    save(&full.crop(0, 0, 800, 250).unwrap(), &dir, "rest.png");

    pointer(&mut view, &mut rt, slot, 0);
    view.tick(0.16);
    pointer(&mut view, &mut rt, overlap, 1);
    assert!(view.bench.lifting_from_tray());
    pointer(&mut view, &mut rt, (slot.0, 22.), 0);
    assert!(view.bench.floating.is_some() && view.bench.prepare_box.cells[8].is_none());
    pointer(&mut view, &mut rt, work, 0);
    pointer(&mut view, &mut rt, work, 2);
    view.bench.tick_prepare_motion(0.15);
    view.bench.tick_prepare_motion(0.19);
    click(&mut view, &mut rt, overlap);
    assert_eq!(view.bench.pattern_count, 1);
}

#[test]
fn pan_then_zoom_spray_and_remount_at_the_translated_key() {
    use offscreen::{drag, pointer};
    let dir = offscreen::output_root().join(new_id("pan-spray"));
    std::fs::create_dir_all(&dir).unwrap();
    let mut rt = GdiRuntime::new().unwrap();
    let mut view = WorkbenchView::new(Bench::open_in(&dir).unwrap());
    view.resize(1440., 680.);
    let mut pixels = frame(1440, 680);
    view.render(&mut rt, &mut pixels, 1.);
    let board = view.bench.board_state.board();
    let start = (board.x + 50., board.y + 18.);
    let i = view
        .bench
        .board_state
        .slots
        .iter()
        .position(|s| s.id == "W")
        .unwrap();
    let original = view.bench.board_state.slots[i].rect;
    pointer(&mut view, &mut rt, start, 1);
    let end = (start.0 + 72., start.1 + 30.);
    pointer(&mut view, &mut rt, end, 0);
    assert!(view.panning() && view.camera_only());
    assert!(view.render_plate(&mut rt, &mut pixels, 1., false));
    let mut full = frame(1440, 680);
    view.render(&mut rt, &mut full, 1.);
    assert!(pixels.data == full.data, "平移局部绘制与完整绘制不一致");
    pointer(&mut view, &mut rt, end, 2);
    let moved = view.bench.board_state.slots[i].rect;
    assert_eq!(moved, original.translated(72., 30.));
    let key = (moved.x + moved.w / 2., moved.y + moved.h / 2.);
    assert_eq!(view.bench.hit(key.0, key.1), Hit::Key(i));
    assert!(!view.panning());
    let station = view.bench.station_rect_public();
    let center = (station.x + station.w / 2., station.y + station.h / 2. - 6.);
    drag(&mut view, &mut rt, key, center);
    assert!(view.bench.at_station);
    let width = view.bench.pattern_caps.first().unwrap().w;
    assert!(view.on_scroll(28., center.0, center.1));
    assert!(view.bench.pattern_caps.first().unwrap().w > width);
    view.bench.pick_tool(Tool::Color);
    view.finish_bench();
    assert!(view.on_scroll(280., center.0, center.1));
    let tile = view.bench.pattern_caps.first().unwrap();
    assert!(tile.w > width * 2. && (tile.y + tile.h / 2. - center.1).abs() < 0.01);
    assert_eq!(view.bench.board_state.slots[i].rect, moved);
    let tip = (center.0 + width * 0.8, center.1);
    pointer(&mut view, &mut rt, tip, 1);
    assert!(view.bench.spray_active());
    view.tick(0.05);
    pointer(&mut view, &mut rt, tip, 2);
    view.render(&mut rt, &mut pixels, 1.);
    save(&pixels, &dir, "paint.png");
    pointer(&mut view, &mut rt, tip, 3);
    pointer(&mut view, &mut rt, tip, 4);
    assert!(view.bench.at_station && view.bench.held_tool().is_none());
    drag(&mut view, &mut rt, center, key);
    assert!(!view.bench.at_station);
    let profile = Profile::load_in(&dir).unwrap();
    let style = profile.style("full_104", "W").unwrap();
    assert!(style["spray"]["rgba"].as_str().unwrap().contains(|c| c != '0'));
    assert_eq!(view.bench.board_state.slots[i].fitted, original);
    for _ in 0..40 {
        view.tick(1. / 60.);
    }
    view.render(&mut rt, &mut pixels, 1.);
    save(&pixels, &dir, "returned.png");
}

#[test]
fn wheel_moves_only_the_board_and_reuses_all_surfaces() {
    let dir = offscreen::output_root().join(new_id("zoom"));
    std::fs::create_dir_all(&dir).unwrap();
    let mut rt = GdiRuntime::new().unwrap();
    let mut view = WorkbenchView::new(Bench::open_in(&dir).unwrap());
    view.resize(1440., 680.);
    let mut pixels = frame(1440, 680);
    view.render(&mut rt, &mut pixels, 1.);
    let first = pixels.clone();
    // Every position, also the second hardware batch, needs its own projection.
    for c in view.bench.caps.iter().filter(|c| c.on_board) {
        let x = (c.x + 0.5 * c.w) as usize;
        let y = (c.y + 0.5 * c.h) as usize;
        let mut lo = 255;
        let mut hi = 0;
        for row in y - 13..=y + 13 {
            for &color in &pixels.data[row * 1440 + x - 14..row * 1440 + x + 15] {
                lo = lo.min(color & 255);
                hi = hi.max(color & 255);
            }
        }
        assert!(hi - lo > 12, "键面缺失，位置 ({x},{y})");
    }
    let cached: Vec<_> = view
        .bench
        .caps
        .iter()
        .filter_map(|c| c.bitmap.clone())
        .collect();
    let (x, y) = (975., 385.);
    assert!(view.on_scroll(140., x, y));
    let mut contact = false;
    let mut returned = false;
    for i in 0..60 {
        view.tick(1. / 60.);
        contact |= view
            .bench
            .caps
            .iter()
            .any(|c| c.pressure > 0.01 && c.pressure < 0.99);
        if i == 25 {
            assert!(view.render_plate(&mut rt, &mut pixels, 1., false));
            for (a, b) in pixels
                .data
                .chunks_exact(1440)
                .zip(first.data.chunks_exact(1440))
            {
                assert_eq!(a[..530], b[..530]);
            }
            assert_ne!(pixels.data, first.data);
            save(&pixels, &dir, "zoom.png");
            assert!(view.on_scroll(-140., x, y));
        }
        if i > 25 {
            returned |= view.bench.caps.iter().any(|c| c.pressure < 0.);
        }
    }
    assert!(contact && returned);
    assert!(!view.animating());
    assert!(view.render_plate(&mut rt, &mut pixels, 1., false));
    assert_eq!(pixels.data, first.data);
    assert_eq!(cached.len(), 104);
    for (old, now) in cached
        .iter()
        .zip(view.bench.caps.iter().filter_map(|c| c.bitmap.as_ref()))
    {
        assert!(Arc::ptr_eq(old, now));
    }
}

#[test]
fn click_picks_up_eraser_without_holding_the_mouse_button() {
    use offscreen::{click, pointer};
    let dir = offscreen::output_root().join(new_id("pick-eraser"));
    let mut rt = GdiRuntime::new().unwrap();
    let mut view = WorkbenchView::new(Bench::open_in(&dir).unwrap());
    view.resize(1440., 680.);
    let eraser = (1379., 91.);
    view.bench.action(BenchAction::AddKey);
    assert!(view.bench.bind_waiting_key("F13"));
    view.bench.action(BenchAction::AddKey);
    assert!(view.bench.bind_waiting_key("F14"));
    view.finish_bench();
    let slots = &view.bench.board_state.slots;
    let center = |r: Rect| (r.x + r.w * 0.5, r.y + r.h * 0.5);
    let at = center(slots[105].rect);
    let other = center(slots[104].rect);
    let space = center(slots.iter().find(|s| s.id == "Space").unwrap().rect);
    click(&mut view, &mut rt, eraser);
    assert!(view.tool_cursor_active() && view.primary_down_at.is_none());
    click(&mut view, &mut rt, space);
    assert!(view.eraser_active() && !view.bench.pickup_pending());
    assert!(view.on_key("\u{1b}"));
    assert!(!view.tool_cursor_active() && !view.quit_requested);
    click(&mut view, &mut rt, eraser);
    pointer(&mut view, &mut rt, at, 0);
    assert!(view.bench.cap_for_slot(view.bench.board_state.slots.last().unwrap()).is_some());
    let mut pixels = frame(1440, 680);
    view.render(&mut rt, &mut pixels, 1.);
    assert!(view.eraser_active() && view.primary_down_at.is_none());
    save(&pixels, &dir, "picked.png");
    click(&mut view, &mut rt, at);
    assert_eq!(view.bench.board_state.slots.len(), 106);
    assert!(view.bench.suppressed(view.bench.board_state.slots.last().unwrap()));
    assert!(view.bench.binding_target().is_none());
    assert!(view.eraser_active());
    click(&mut view, &mut rt, other);
    assert!(view.bench.suppressed(&view.bench.board_state.slots[104]));
    click(&mut view, &mut rt, at);
    assert!(view.eraser_active() && view.bench.board_state.slots.len() == 105);
    pointer(&mut view, &mut rt, at, 3);
    pointer(&mut view, &mut rt, at, 4);
    assert!(!view.eraser_active() && view.bench.board_state.slots.len() == 105);
    click(&mut view, &mut rt, eraser);
    click(&mut view, &mut rt, other);
    assert_eq!(view.bench.board_state.slots.len(), 104);
    assert!(view.eraser_active());
    assert!(view.on_key("\u{1b}"));
    assert!(!view.tool_cursor_active());
}

#[test]
fn eraser_tracks_bottom_row_and_preserves_shared_binding() {
    use offscreen::pointer;
    let dir = offscreen::output_root().join(new_id("eraser"));
    let mut rt = GdiRuntime::new().unwrap();
    let mut view = WorkbenchView::new(Bench::open_in(&dir).unwrap());
    view.resize(1440., 680.);
    view.bench.profile.assign("full_104", "Q", "special_yarn");
    for _ in 0..14 {
        view.bench.action(BenchAction::AddKey);
    }
    assert!(view.bench.bind_waiting_key("Q"));
    view.finish_bench();
    let center = |r: Rect| (r.x + r.w * 0.5, r.y + r.h * 0.5);
    let slots = &view.bench.board_state.slots;
    let extra = center(slots.last().unwrap().rect);
    let q = center(slots.iter().find(|s| s.id == "Q").unwrap().rect);
    let mut pixels = frame(2160, 1020);
    let mut full = pixels.clone();
    view.render(&mut rt, &mut pixels, 1.5);
    pointer(&mut view, &mut rt, (1379., 91.), 1);
    view.render(&mut rt, &mut pixels, 1.5);
    for at in [extra, q, (1400., 500.), extra] {
        pointer(&mut view, &mut rt, at, 0);
        assert!(view.render_tool(&mut rt, &mut pixels, 1.5));
        view.render(&mut rt, &mut full, 1.5);
        assert!(pixels.data == full.data, "橡皮擦移动后有残影 {at:?}");
    }
    pointer(&mut view, &mut rt, extra, 2);
    let slots = &view.bench.board_state.slots;
    assert_eq!(slots.len(), 118);
    assert!(view.bench.suppressed(slots.last().unwrap()));
    let original = slots.iter().find(|s| s.id == "Q").unwrap();
    assert_eq!(view.bench.cap_for_slot(original).unwrap().style["id"], "special_yarn");
}

#[test]
fn moving_the_tool_restores_glass_and_the_board_after_exit_and_return() {
    let dir = offscreen::output_root().join(new_id("cursor"));
    let mut rt = GdiRuntime::new().unwrap();
    let mut view = WorkbenchView::new(Bench::open_in(&dir).unwrap());
    view.resize(1440., 680.);
    view.bench.profile.assign("full_104", "K", "ice_blue");
    let slot = view
        .bench
        .board_state
        .slots
        .iter()
        .find(|s| s.binding == "K")
        .unwrap();
    let cap = view.bench.cap_for_slot(slot).unwrap();
    view.bench.fixture_cap(cap);
    view.bench.pick_tool(Tool::Color);
    view.finish_bench();
    let face = view.bench.fixture_face();
    let middle = (face.x + 0.5 * face.w, face.y + 0.5 * face.h);
    let mut pixels = frame(2160, 1020);
    let mut complete = pixels.clone();
    view.render(&mut rt, &mut pixels, 1.5);
    for at in [(3., 2.), (1429., 674.), (971., 319.), middle] {
        offscreen::pointer(&mut view, &mut rt, at, 0);
        assert!(view.render_tool(&mut rt, &mut pixels, 1.5));
        if at == (971., 319.) {
            assert!(view.on_scroll(56., at.0, at.1));
            for _ in 0..30 {
                view.tick(1. / 60.);
            }
            assert!(view.render_plate(&mut rt, &mut pixels, 1.5, false));
        }
        view.render(&mut rt, &mut complete, 1.5);
        assert!(
            pixels.data == complete.data,
            "工具移动后有残影，位置 {at:?}"
        );
    }
    offscreen::pointer(&mut view, &mut rt, middle, 1);
    assert!(view.bench.spray_active());
    view.render(&mut rt, &mut pixels, 1.5);
    for inside in [false, true, true, false] {
        view.cursor_inside = inside;
        view.tick(1. / 60.);
        assert!(view.render_tool(&mut rt, &mut pixels, 1.5));
        view.render(&mut rt, &mut complete, 1.5);
        assert!(pixels.data == complete.data, "透明键帽离开或重入后有残影");
    }
    offscreen::pointer(&mut view, &mut rt, middle, 2);
    assert!(!view.bench.spray_active());
}

#[test]
#[ignore = "导出材质、缩放帧和字体实印样张，在隔离目录中计时"]
fn material_review() {
    let dir = offscreen::output_root().join("review");
    std::fs::create_dir_all(&dir).unwrap();
    let mut rt = GdiRuntime::new().unwrap();
    let start = Instant::now();
    let mut view = WorkbenchView::new(Bench::open_in(&dir).unwrap());
    view.resize(1515., 650.);
    eprintln!("打开工作台至准备好配列 {:?}", start.elapsed());
    let ids = [
        "ice_blue",
        "ice_clear",
        "ice_amber",
        "ice_purple",
        "frosted_blue",
        "opaque_white",
        "metal_brass",
        "metal_silver",
        "metal_titanium",
        "wood_walnut",
        "ceramic_jade",
        "ceramic_white",
        "ceramic_ink",
        "special_jelly",
        "special_yarn",
        "special_lace",
    ];
    let keys: Vec<_> = view
        .bench
        .board_state
        .slots
        .iter()
        .map(|s| (s.binding.clone(), s.rect))
        .collect();
    let mut row = -1.;
    let mut i = 0;
    for (key, r) in &keys {
        if row != r.y {
            i = 0;
            row = r.y;
        }
        let id = if key == "Space" {
            "wood_walnut"
        } else {
            ids[i % ids.len()]
        };
        view.bench.profile.assign("full_104", key, id);
        i += 1;
    }
    view.finish_bench();
    let mut pixels = frame(3030, 1300);
    view.render(&mut rt, &mut pixels, 2.);
    save(&pixels, &dir, "plate.png");
    let mut times = vec![];
    for i in 0..90 {
        let start = Instant::now();
        if i % 30 == 0 {
            let delta = if i == 30 { -168. } else { 168. };
            assert!(view.on_scroll(delta, 950., 345.));
        }
        if view.animating() {
            view.tick(1. / 60.);
            assert!(view.render_plate(&mut rt, &mut pixels, 2., false));
            times.push(start.elapsed().as_secs_f64() * 1e3);
        }
        if matches!(i, 1 | 5 | 19 | 34 | 40 | 59) {
            save(&pixels, &dir, &format!("frame-{i:02}.png"));
        }
    }
    times.sort_by(f64::total_cmp);
    eprintln!(
        "缩放共 {} 帧，中位 {:.3} ms，P95 {:.3} ms",
        times.len(),
        times[times.len() / 2],
        times[times.len() * 95 / 100]
    );
    if let Some(file) = std::env::var_os("KEYCAP_ZOOM_MOVIE") {
        use std::io::{BufWriter, Write};
        let mut stream = BufWriter::with_capacity(8 << 20, std::fs::File::create(file).unwrap());
        view.on_scroll(-168., 950., 345.);
        for _ in 0..42 {
            view.tick(1. / 60.);
        }
        assert!(view.render_plate(&mut rt, &mut pixels, 2., false));
        for t in 0..180 {
            if (8..=44).contains(&t) && (t - 8) % 6 == 0 {
                view.on_scroll(28., 950., 345.);
            } else if (91..=127).contains(&t) && (t - 91) % 6 == 0 {
                view.on_scroll(-28., 950., 345.);
            }
            if view.animating() {
                view.tick(1. / 60.);
                assert!(view.render_plate(&mut rt, &mut pixels, 2., false));
            }
            // The right 1920x1080 client crop in native BGRA memory order.
            for row in pixels.data.chunks_exact(3030).skip(220) {
                let px = &row[1110..];
                let bytes = unsafe {
                    std::slice::from_raw_parts(px.as_ptr().cast::<u8>(), std::mem::size_of_val(px))
                };
                stream.write_all(bytes).unwrap();
            }
        }
        stream.flush().unwrap();
    }
    eprintln!("输出目录 {}", dir.display());
}

#[test]
#[ignore = "验证随包字体，生成实际键帽字样"]
fn type_specimen() {
    let dir = offscreen::output_root().join("review");
    std::fs::create_dir_all(&dir).unwrap();
    let mut rt = GdiRuntime::new().unwrap();
    let mut page = frame(1460, 1784);
    let mut p = PaintSurface::new(&mut rt, &mut page, 1., false).unwrap();
    p.clear(0xffe7e8e6);
    let fonts = keycap_appearance::bundled_fonts().collect::<Vec<_>>();
    assert_eq!(fonts.len(), 64);
    p.draw_text(
        Rect::new(34., 15., 1360., 56.),
        "键帽字样   /   64 款开放许可字体",
        26.,
        true,
        0xff262c32,
        Align::Start,
        Align::Center,
        false,
    );
    for (i, (id, title)) in fonts.into_iter().enumerate() {
        let x = 32. + (i % 4) as f32 * 352.;
        let y = 84. + (i / 4) as f32 * 105.;
        for (j, ch) in (if i < 8 { "春风" } else { "Ak" }).chars().enumerate() {
            let style = json!({"color":"#ede9df", "text_color":"#232c34","font_mode":"unique",
                "font_model":id,"font_text":ch.to_string(),"font_size":51.});
            let raw = keycap_appearance::render_workbench(&style, "", 160, 160, &dir).unwrap();
            let img = Bitmap::from_rgba8(160, 160, &raw);
            p.draw_bitmap(Rect::new(x + j as f32 * 84., y, 84., 84.), &img, 1.);
        }
        p.draw_text(
            Rect::new(x + 177., y, 164., 84.),
            title,
            15.,
            false,
            0xff293340,
            Align::Start,
            Align::Center,
            true,
        );
    }
    drop(p);
    save(&page, &dir, "fonts.png");
}

#[test]
#[ignore = "按实际控件位置检查喷笔并导出宽窄窗口和喷涂耗时"]
fn spray_review() {
    use offscreen::{click, pointer};
    let dir = offscreen::output_root().join("review");
    std::fs::create_dir_all(&dir).unwrap();
    let mut rt = GdiRuntime::new().unwrap();
    for w in [1515u32, 985] {
        let mut view = WorkbenchView::new(Bench::open_in(&dir.join(new_id("spray"))).unwrap());
        view.resize(w as f32, 650.);
        view.bench.profile.assign("full_104", "K", "metal_silver");
        let slot = view
            .bench
            .board_state
            .slots
            .iter()
            .find(|s| s.binding == "K")
            .unwrap();
        let cap = view.bench.cap_for_slot(slot).unwrap();
        view.bench.fixture_cap(cap);
        view.bench.pick_tool(Tool::Color);
        view.finish_bench();
        assert!(view.bench.at_station);
        let station = view.bench.station_rect_public();
        let face = view.bench.fixture_face();
        let top = station.y + station.h + 14.;
        let controls_x = station.x + (station.w * 0.22).clamp(66., 104.) + 10.;
        let cw = station.x + station.w - controls_x;
        let cols = if cw < 244. { 3 } else { 6 };
        let mw = (cw + 3.) / cols as f32 - 3.;
        let mut pixels = frame(w * 2, 1300);
        for (i, mode) in SprayMode::ALL.into_iter().enumerate() {
            click(
                &mut view,
                &mut rt,
                (
                    controls_x + (mw + 3.) * (i % cols) as f32 + mw / 2.,
                    top + 14. + (i / cols) as f32 * 31.,
                ),
            );
            assert_eq!(view.bench.processing_spray_mode(), mode);
            if mode == SprayMode::Gradient {
                for end in [true, false] {
                    let width = (cw - if cw < 220. { 79. } else { 93. }) * 0.5;
                    let bx = controls_x + width * 0.5 + if end { width + 4. } else { 0. };
                    click(
                        &mut view,
                        &mut rt,
                        (bx, top + 121. + if cols == 3 { 31. } else { 0. }),
                    );
                    assert_eq!(view.bench.gradient_end_selected(), end);
                    view.render(&mut rt, &mut pixels, 2.);
                    if end {
                        save(&pixels, &dir, &format!("palette-{w}.png"));
                    }
                }
            }
            if !matches!(mode, SprayMode::Frost | SprayMode::Gradient) {
                continue;
            }
            let at = |n: usize| {
                (
                    face.x + face.w * (0.15 + 0.7 * n as f32 / 32.),
                    face.y
                        + face.h
                            * if mode == SprayMode::Gradient {
                                0.56
                            } else {
                                0.30
                            },
                )
            };
            pointer(&mut view, &mut rt, at(0), 1);
            assert!(view.bench.spray_active());
            view.render(&mut rt, &mut pixels, 2.);
            let mut times = vec![];
            for n in 1..=32 {
                let start = Instant::now();
                pointer(&mut view, &mut rt, at(n), 0);
                view.tick(1. / 60.);
                assert!(view.render_tool(&mut rt, &mut pixels, 2.));
                times.push(start.elapsed().as_secs_f64() * 1000.);
            }
            let mut complete = frame(w * 2, 1300);
            view.render(&mut rt, &mut complete, 2.);
            assert!(pixels.data == complete.data, "局部更新结果与完整绘制有差异");
            times.sort_by(f64::total_cmp);
            eprintln!(
                "喷笔 {mode:?} {w} 点位、喷涂与重绘中位 {:.3} ms，P95 {:.3} ms",
                times[16], times[30]
            );
            save(&pixels, &dir, &format!("spray-{w}-{i}.png"));
            pointer(&mut view, &mut rt, at(32), 2);
            assert!(!view.bench.spray_active());
        }
        let result = &view.bench.processing.pattern_cap().unwrap().style["spray"];
        assert!(result["rgba"].is_string() && result["finish"].is_string());
    }
}
