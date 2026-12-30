use super::*;
use crate::{Adjustment, Direction, PointerAction};
use std::path::PathBuf;

fn fixture() -> (PathBuf, BenchState) {
    let out = std::env::var_os("KEYCAP_WORKBENCH_OFFSCREEN_DIR")
        .or_else(|| std::env::var_os("CARGO_TARGET_DIR"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target"))
        .join(new_id("workbench-state"));
    let mut state = BenchState::open_in(&out).unwrap();
    state.resize(1440., 680.);
    state.rebuild_board();
    (out, state)
}

fn center(rect: Rect) -> (f32, f32) {
    (rect.x + rect.w * 0.5, rect.y + rect.h * 0.5)
}

#[test]
fn machine_stays_on_the_left_and_layout_and_catalog_on_the_right() {
    let (_, mut state) = fixture();
    for (width, height) in [(985., 650.), (1440., 680.), (2600., 1080.)] {
        state.resize(width, height);
        state.rebuild_board();
        let layout = &state.board_state;
        let machine = layout.machine();
        let station = layout.station_rect();
        let rack = layout.tool_rect(Tool::Text);
        let board = layout.board();
        assert!(machine.x + machine.w < board.x);
        assert!(rack.x + rack.w < station.x && station.x + station.w < board.x);
        assert!(board.x + board.w < width);
        for tab in [Tab::Caps, Tab::Icons, Tab::Custom, Tab::Presets] {
            state.tab = tab;
            assert_eq!(state.hit(board.x + 5., board.y + 5.), Hit::None);
        }
        state.tab = Tab::Layout;
        for i in 0..9 {
            let (x, y) = center(layout.tray_rect(i));
            assert!(machine.contains(x, y) && y < station.y);
            assert_eq!(state.hit(x, y), Hit::Tray(i));
        }
        let (x, y) = center(station);
        assert_eq!(state.hit(x, y), Hit::PatternSurface);
        let (x, y) = center(layout.slots.iter().find(|s| s.id == "K").unwrap().rect);
        assert!(board.contains(x, y) && matches!(state.hit(x, y), Hit::Key(_)));
    }
}

#[test]
fn space_moves_from_board_to_box_to_station_and_returns() {
    let (out, mut state) = fixture();
    let space = center(
        state
            .board_state
            .slots
            .iter()
            .find(|slot| slot.id == "Space")
            .unwrap()
            .rect,
    );
    let slot = 6;
    let tray = center(state.board_state.tray_rect(slot));
    let station = center(state.board_state.station_rect());
    let send = |state: &mut BenchState, kind, at: (f32, f32)| {
        state.pointer(kind, at.0, at.1, false, false);
        let frame = state.long_hand_frame();
        state.update_prepare_hover();
        frame
    };

    send(&mut state, PointerAction::PrimaryDown, space);
    send(&mut state, PointerAction::Motion, (space.0 + 12., space.1));
    assert!(matches!(state.hand.gesture, Some(Gesture::Pickup)));
    assert!(state.is_lifted("Space"));
    send(&mut state, PointerAction::PrimaryUp, tray);
    assert!(state.hand.held.is_none());
    assert!(state.prepare_box.cells[slot].as_ref().unwrap().ratio > 6.);
    let (index, released) = state.insertion_frame().unwrap();
    assert_eq!(index, slot);
    assert_eq!(released.degrees, 0);
    state.advance_prepare_motion(0.39);
    let (_, inserting) = state.insertion_frame().unwrap();
    assert_eq!(inserting.degrees, 90);
    assert!(inserting.clipped && (center(inserting.rect).0 - tray.0).abs() < 0.01);
    send(&mut state, PointerAction::Motion, station);
    assert!(state.advance_prepare_motion(0.18));
    assert!(state.insertion_frame().is_none());

    send(&mut state, PointerAction::Motion, tray);
    state.advance_prepare_motion(0.16);
    let lift = state.prepare_box.motion.lift_at(slot);
    assert!(
        (lift
            - state
                .board_state
                .tray_face(slot, state.prepare_box.cells[slot].as_ref().unwrap())
                .h
                / 2.)
            .abs()
            < 0.01
    );
    send(&mut state, PointerAction::PrimaryDown, tray);
    // Until the bottom end clears the lip, the full-width bar stays clipped.
    let raised = send(&mut state, PointerAction::Motion, (tray.0, tray.1 - 6.)).unwrap();
    assert!(raised.clipped && raised.degrees == 90);
    send(&mut state, PointerAction::PrimaryUp, station);
    assert!(
        state.processing.pattern_cap().is_none(),
        "a pending drop waits for extraction"
    );
    state.advance_prepare_motion(0.15);
    let clear = state.long_hand_frame().unwrap();
    assert!(!clear.clipped && clear.rect.y + clear.rect.h < TRAY_CUT);
    assert!(state.advance_prepare_motion(0.19));
    assert!(state.prepare_box.cells[slot].is_none() && state.hand.held.is_none());
    assert_eq!(
        state
            .processing
            .pattern_cap()
            .unwrap()
            .origin
            .as_ref()
            .unwrap()
            .slot,
        "Space"
    );

    state.text_action(BenchTextAction::Text, "TEST");
    state.nudge(Direction::Right);
    state.action(BenchAction::ReturnStation);
    assert!(state.processing.pattern_cap().is_none() && !state.is_lifted("Space"));
    let (_, _, target) = state.hand.flight.take().unwrap();
    assert_eq!(center(target), space);
    let saved = Profile::load_in(&out)
        .unwrap()
        .style("full_104", "Space")
        .unwrap();
    assert_eq!(saved["text_layers"][0]["text"], "TEST");
}

#[test]
fn catalog_builds_hittable_pages_with_material_filter() {
    let (_, mut state) = fixture();
    state.tab_changed(Tab::Caps);
    state.catalog_page();
    // Wide 1440px board arranges materials into two balanced columns so all groups fit on page 1.
    assert_eq!(state.catalog.pages, 1);
    let (index, rect) = state.catalog.visible[0];
    let (x, y) = center(rect);
    assert_eq!(state.hit(x, y), Hit::Catalog(index));
    // Narrow board falls back to single column with working pagination.
    state.resize(985., 650.);
    state.rebuild_board();
    state.catalog_page();
    assert!(state.catalog.pages > 1);
    let first = state.catalog.visible.clone();
    state.action(BenchAction::NextPage);
    state.catalog_page();
    assert_eq!(state.catalog.page, 1);
    assert_ne!(state.catalog.visible[0].0, first[0].0);
    let (index, rect) = state.catalog.visible[0];
    let (x, y) = center(rect);
    assert_eq!(state.hit(x, y), Hit::Catalog(index));
    state.index_action(BenchIndexAction::Filter, 1);
    state.catalog_page();
    assert_eq!(state.catalog.page, 0);
    assert!(
        state
            .catalog
            .styles
            .iter()
            .all(|style| style["material"] == "opaque")
    );
}

#[test]
fn catalog_without_sample_starts_with_one_uppercase_default_glyph() {
    let (_, mut state) = fixture();
    let index = state.catalog.styles.len();
    state.catalog.styles.push(json!({
        "id": "test_missing_sample",
        "material": "opaque",
        "color": "#9f3a35",
        "text_color": "#ffffff",
        "font_model": "gf_bungee"
    }));
    let cap = state.catalog.cap(index, "full_104").unwrap();
    assert_eq!(cap.legend, "A");
    state.fixture_cap(cap);
    state.processing.ensure_text();
    assert_eq!(state.processing.pattern_cap().unwrap().style["text_layers"][0]["text"], "A");
}

#[test]
fn wheel_preserves_anchor_hittable_slots_and_the_full_fit() {
    let (_, mut state) = fixture();
    let idx = state
        .board_state
        .slots
        .iter()
        .position(|s| s.id == "K")
        .unwrap();
    let (x, y) = center(state.board_state.slots[idx].rect);
    let width = state.board_state.slots[idx].rect.w;
    state.scroll(28., 20., 170.);
    assert!(!state.board_state.zooming());
    state.scroll(28. * 6., x, y);
    for _ in 0..48 {
        state.board_state.advance_zoom(1. / 60.);
        let pivot = center(state.board_state.slots[idx].rect);
        assert!((pivot.0 - x).abs().max((pivot.1 - y).abs()) < 0.002);
        assert_eq!(state.hit(x, y), Hit::Key(idx));
    }
    assert!(!state.board_state.zooming());
    assert!(state.board_state.slots[idx].rect.w > width * 2.);
    let board = state.board_state.board();
    let off = state
        .board_state
        .slots
        .iter()
        .find(|s| !board.overlaps(s.rect))
        .unwrap();
    let (a, b) = center(off.rect);
    assert!(!matches!(state.hit(a, b), Hit::Key(_)));
    state.scroll(-28. * 6., x, y);
    for _ in 0..48 {
        state.board_state.advance_zoom(1. / 60.);
    }
    assert!(
        state
            .board_state
            .slots
            .iter()
            .all(|s| s.rect.w == s.fitted.w && s.rect.x == s.fitted.x)
    );
    state.tab_changed(Tab::Caps);
    state.scroll(28., x, y);
    assert!(!state.board_state.zooming());
    state.tab_changed(Tab::Layout);
    state.layout_changed(1);
    state.scroll(28., x, y);
    assert!(!state.board_state.zooming());
}

#[test]
fn any_lip_depresses_a_whole_key_by_switch_travel() {
    use super::geometry::edge_pressure;
    let frame = Rect::new(0., 0., 800., 400.);
    for (w, h) in [(40., 40.), (250., 40.), (40., 80.)] {
        for (x, y, dx, dy) in [
            (0., 0., -1., 0.),
            (800. - w, 0., 1., 0.),
            (0., 0., 0., -1.),
            (0., 400. - h, 0., 1.),
            (0., 0., -1., -1.),
        ] {
            let rect = Rect::new(x, y, w, h);
            assert_eq!(edge_pressure(rect, frame), 0.);
            assert!((edge_pressure(rect.translated(dx * 6., dy * 6.), frame) - 0.5).abs() < 0.0001);
            assert_eq!(
                edge_pressure(rect.translated(dx * 13., dy * 13.), frame),
                1.
            );
        }
    }
}

#[test]
fn finish_drum_assigns_every_special_material_and_removes_stale_optics() {
    use keycap_spec::{BaseMaterial, Material, SpecialKind};
    let (_, mut state) = fixture();
    state.fixture_cap(state.cap_for_slot(&state.board_state.slots[3]).unwrap());
    assert_eq!(state.finishes().count(), 9);
    for (index, kind) in [SpecialKind::Jelly, SpecialKind::Yarn, SpecialKind::Lace]
        .into_iter()
        .enumerate()
    {
        state.change_material(2);
        assert_eq!(
            state.processing.pattern_cap().unwrap().style["visual_material"],
            "transparent_crystal"
        );
        state.change_material(index + 6);
        let style = &state.processing.pattern_cap().unwrap().style;
        assert_eq!(Material::from(style).base(), BaseMaterial::Special(kind));
        assert!(style.get("visual_material").is_none());
    }
    state.change_material(0);
    assert!(
        state
            .processing
            .pattern_cap()
            .unwrap()
            .style
            .get("special_kind")
            .is_none()
    );
}

#[test]
fn layout_selection_works_without_a_view_sync() {
    let (dir, mut state) = fixture();
    state.layout_changed(1);
    state.rebuild_board();
    assert_eq!(state.layout, "mouse_device");
    assert!(state.board_state.slots.iter().any(|slot| slot.id == "MouseLeft"));
    state.layout_changed(0);
    state.rebuild_board();
    assert_eq!(state.board_state.slots.len(), 104);
    state.choose_template(0,"layout_75");
    assert_eq!(state.devices[0].layout, "layout_75");
    state.layout_changed(1);
    assert_eq!(state.layout, "mouse_device");
    state.choose_template(0,"full_104");
    assert_eq!(
        Profile::load_in(dir).unwrap().data["current_layout_id"],
        "full_104"
    );
}

#[test]
fn collecting_then_editing_and_recollecting_preserves_jelly_without_ancestry() {
    let (dir, mut state) = fixture();
    let jelly = state
        .profile
        .style_by_id("full_104", "special_jelly")
        .unwrap()
        .clone();
    state.catalog.styles = vec![jelly];
    state.fixture_cap(state.catalog.cap(0, "full_104").unwrap());
    state.action(BenchAction::Collect);
    for generation in 1..=2 {
        let profile = Profile::load_in(&dir).unwrap();
        let styles: Vec<_> = profile
            .styles("full_104")
            .into_iter()
            .filter(|s| s["manual_saved"] == true)
            .collect();
        assert_eq!(styles.len(), generation);
        let mut style = styles.last().unwrap().clone();
        assert_eq!(style["special_kind"], "jelly");
        style.as_object_mut().unwrap().remove("source_id");
        assert_eq!(
            keycap_spec::KeycapStyle::from(&style).material.base(),
            keycap_spec::BaseMaterial::Special(keycap_spec::SpecialKind::Jelly)
        );
        if generation == 1 {
            state.processing.pattern_cap_mut().unwrap().style = style;
            state.text_action(BenchTextAction::BodyColor, "#ABCDAB");
            state.action(BenchAction::Collect);
        }
    }
}

#[test]
fn only_deliberate_slot_drops_are_reported_to_the_tutorial() {
    let (_, mut state) = fixture();
    state.tab_changed(Tab::Caps);
    state.catalog_page();
    let (index, rect) = state.catalog.visible[0];
    let (x, y) = center(rect);
    assert!(state.pick(Hit::Catalog(index), x, y, false));
    // Right click sends a catalogue cap to the first free slot by itself.
    state.return_hand(false);
    assert!(state.prepare_box.cells[0].is_some());
    assert_eq!(state.placed, 0);
    let (x, y) = center(state.board_state.tray_rect(0));
    assert!(state.pick(Hit::Tray(0), x, y, false));
    assert!(state.drop_hand(Hit::Tray(5)));
    assert_eq!(state.placed, 1);
    // From the preparation area through the left tray into a copy slot.
    let (x, y) = center(state.board_state.tray_rect(5));
    assert!(state.pick(Hit::Tray(5), x, y, false));
    state.hand.cursor = center(state.board_state.station_rect());
    assert!(state.drop_hand(Hit::PatternSurface));
    assert_eq!((state.placed, state.processing.pattern_tray.items.len()), (1, 1));
    assert!(state.extract_pattern_cap(0, Hit::Tray(1)));
    assert_eq!((state.placed, state.processing.pattern_tray.items.len()), (2, 0));
}

#[test]
fn cancel_during_automatic_lift_restores_the_original_key_only_once() {
    let (_, mut state) = fixture();
    let slot = 4;
    let key = state
        .board_state
        .slots
        .iter()
        .position(|s| s.id == "Space")
        .unwrap();
    assert!(state.pick(Hit::Key(key), 450., 270., false));
    assert!(state.drop_hand(Hit::Tray(slot)));
    state.advance_prepare_motion(1.);
    let (x, y) = center(state.board_state.tray_rect(slot));
    assert!(state.pick(Hit::Tray(slot), x, y, true));
    state.hand.cursor = center(state.board_state.station_rect());
    assert!(state.drop_hand(Hit::PatternSurface));
    state.pointer(PointerAction::Cancel, x, y, false, false);
    assert!(!state.is_lifted("Space"));
    assert_eq!(
        state.hand.flight.take().unwrap().2.x,
        state.board_state.slots[key].rect.x
    );
    assert!(!state.advance_prepare_motion(1.));
    assert!(state.processing.pattern_cap().is_none() && state.hand.flight.is_none());
}

#[test]
fn switching_to_a_shorter_layout_cancels_pending_key_pickup() {
    let (_, mut state) = fixture();
    let (x, y) = center(state.board_state.slots.last().unwrap().rect);
    state.pointer(PointerAction::PrimaryDown, x, y, false, false);
    assert!(matches!(
        state.hand.gesture,
        Some(Gesture::Candidate {
            hit: Hit::Key(_),
            ..
        })
    ));
    state.layout_changed(1);
    state.rebuild_board();
    state.pointer(PointerAction::Motion, x + 20., y, false, false);
    assert!(state.hand.gesture.is_none() && state.hand.held.is_none());
}

#[test]
fn automatic_drop_completes_even_when_the_lift_frame_was_not_drawn() {
    let (_, mut state) = fixture();
    let key = state
        .board_state
        .slots
        .iter()
        .position(|s| s.id == "Space")
        .unwrap();
    assert!(state.pick(Hit::Key(key), 450., 270., false));
    assert!(state.drop_hand(Hit::Tray(5)));
    state.advance_prepare_motion(1.);
    let (x, y) = center(state.board_state.tray_rect(5));
    assert!(state.pick(Hit::Tray(5), x, y, true));
    state.hand.cursor = center(state.board_state.station_rect());
    assert!(state.drop_hand(Hit::PatternSurface));
    for _ in 0..30 {
        state.advance_prepare_motion(0.016);
    }
    assert!(!state.prepare_moving() && state.hand.held.is_none());
    assert_eq!(
        state
            .processing
            .pattern_cap()
            .unwrap()
            .origin
            .as_ref()
            .unwrap()
            .slot,
        "Space"
    );
}

fn pointer(state: &mut BenchState, kind: PointerAction, (x, y): (f32, f32)) -> bool {
    state.pointer(kind, x, y, false, false)
}

fn station_with_key(state: &mut BenchState, id: &str) -> Rect {
    let slot = state
        .board_state
        .slots
        .iter()
        .find(|slot| slot.id == id)
        .unwrap();
    let cap = state.cap_for_slot(slot).unwrap();
    state.fixture_cap(cap)
}

#[test]
fn text_tool_stamps_only_on_press_and_right_click_only_returns_the_tool() {
    let (_, mut state) = fixture();
    let face = station_with_key(&mut state, "A");
    state.processing.add_text("旧字层");
    let prior = state.processing.pattern_cap().unwrap().style["text_layers"][0].clone();

    state.pick_tool(Tool::Text);
    state.text_action(BenchTextAction::Text, "新印章");
    assert_eq!(state.held_tool(), Some(Tool::Text));
    assert_eq!(
        entries(&state.processing.pattern_cap().unwrap().style["text_layers"]),
        std::slice::from_ref(&prior)
    );
    let press = (face.x + face.w * 0.25, face.y + face.h * 0.4);
    let release = (face.x + face.w * 0.7, face.y + face.h * 0.7);
    assert!(pointer(&mut state, PointerAction::PrimaryDown, press));
    pointer(&mut state, PointerAction::Motion, release);
    pointer(&mut state, PointerAction::PrimaryDown, release);
    pointer(&mut state, PointerAction::PrimaryUp, release);
    let layers = entries(&state.processing.pattern_cap().unwrap().style["text_layers"]);
    assert_eq!(layers.len(), 2);
    assert_eq!(layers[0], prior);
    assert_eq!(layers[1]["text"], "新印章");
    assert!((number(&layers[1], "x", 0.) - 21.6).abs() < 0.01);
    assert!((number(&layers[1], "y", 0.) - 34.56).abs() < 0.01);

    let key = center(
        state
            .board_state
            .slots
            .iter()
            .find(|slot| slot.id == "B")
            .unwrap()
            .rect,
    );
    pointer(&mut state, PointerAction::PrimaryDown, key);
    pointer(&mut state, PointerAction::Motion, (key.0 + 15., key.1));
    pointer(&mut state, PointerAction::PrimaryUp, key);
    assert!(state.hand.held.is_none() && !state.is_lifted("B"));
    assert!(pointer(&mut state, PointerAction::SecondaryDown, key));
    pointer(&mut state, PointerAction::Motion, (key.0 + 15., key.1));
    assert!(pointer(&mut state, PointerAction::SecondaryUp, key));
    assert_eq!(state.held_tool(), None);
    assert_eq!(state.processing.tool, Tool::Text);
    assert!(state.board_state.waiting_key.is_none());
    assert!(state.processing.pattern_cap().is_some());

    pointer(&mut state, PointerAction::PrimaryDown, press);
    pointer(&mut state, PointerAction::Motion, (press.0 + 10., press.1));
    let index = state
        .dragged_pattern_index()
        .expect("放回字章后可以拖动浅盘里的键帽");
    assert_eq!(state.processing.pattern_tray.items[index].cap.legend, "A");
}

#[test]
fn pattern_selection_does_not_print_and_clicks_anchor_to_the_rotated_cap() {
    let (_, mut state) = fixture();
    station_with_key(&mut state, "A");
    state.files.patterns["patterns"] = json!([{
        "id": "ink", "title": "图案", "width": 64, "height": 64, "image_path": "ink.png",
    }]);
    state.pick_tool(Tool::Text);
    state.pick_tool(Tool::Pattern);
    assert_eq!(state.held_tool(), Some(Tool::Pattern));
    state.index_action(BenchIndexAction::Pattern, 0);
    let tray = &mut state.processing.pattern_tray;
    assert_eq!(tray.items.len(), 1);
    let item = &mut tray.items[0];
    assert!(entries(&item.cap.style["stamps"]).is_empty());
    item.angle = std::f32::consts::FRAC_PI_2;
    let (cx, cy) = item.center;
    let press = (cx, cy + 8.);
    let unit = PatternTray::unit(state.pattern_bounds());

    pointer(&mut state, PointerAction::PrimaryDown, press);
    pointer(&mut state, PointerAction::Motion, (cx + 10., cy));
    pointer(&mut state, PointerAction::PrimaryUp, (cx + 10., cy));
    let styles = &state.processing.pattern_tray.items[0].cap.style;
    let stamps = entries(&styles["stamps"]);
    assert_eq!(stamps.len(), 1);
    assert_eq!(stamps[0]["pattern_id"], "ink");
    assert!((number(&stamps[0], "x", 0.) - unit * 0.5 - 8.).abs() < 0.01);
    assert!((number(&stamps[0], "y", 0.) - unit * 0.5).abs() < 0.01);
    assert!((number(&stamps[0], "rotation", 0.) + std::f32::consts::FRAC_PI_2).abs() < 0.01);
    assert!(!state.pattern_dragging());

    state.adjust(crate::Adjustment::Opacity, 0.35);
    assert_eq!(state.processing.pattern_opacity, 0.35);
    assert_eq!(
        state.processing.pattern_tray.items[0].cap.style["stamps"][0]["opacity"],
        1.
    );

    pointer(&mut state, PointerAction::SecondaryDown, press);
    pointer(&mut state, PointerAction::SecondaryUp, press);
    assert_eq!(state.held_tool(), None);
    assert_eq!(state.processing.pattern_tray.items.len(), 1);
    pointer(&mut state, PointerAction::PrimaryDown, press);
    assert!(state.pattern_dragging());
}

#[test]
fn apply_uses_original_slots_on_rotated_tray_caps_and_returns_only_the_selection() {
    let (dir, mut state) = fixture();
    state.files.patterns["patterns"] = json!([{
        "id":"portrait","title":"图案","width":96,"height":172,"image_path":"portrait.png"
    }]);
    state.change_workbench_tool(Tool::Pattern);
    state.index_action(BenchIndexAction::Pattern, 0);
    let tray = state.pattern_bounds();
    let slot = |st: &BenchState, id: &str| {
        st.board_state
            .slots
            .iter()
            .find(|s| s.id == id)
            .unwrap()
            .clone()
    };
    for (id, x, y) in [
        ("LeftCtrl", 60., 49.),
        ("LeftShift", 215., 42.),
        ("Caps", 152., 110.),
    ] {
        let p = center(slot(&state, id).rect);
        let q = (tray.x + x, tray.y + y);
        pointer(&mut state, PointerAction::PrimaryDown, p);
        pointer(&mut state, PointerAction::Motion, q);
        pointer(&mut state, PointerAction::PrimaryUp, q);
    }
    assert_eq!(state.processing.pattern_tray.items.len(), 3);
    state.processing.pattern_tray.items[1].angle = 0.47;
    for item in &mut state.processing.pattern_tray.items {
        item.selected = true;
    }
    let tab_before = state.profile.style("full_104", "Tab");
    state.action(BenchAction::PrintTray);
    assert_eq!(state.profile.style("full_104", "Tab"), tab_before);
    assert_eq!(state.processing.shared_layers().len(), 1);
    state.action(BenchAction::ReturnStation);
    assert!(state.processing.pattern_tray.items.is_empty());
    let saved = keycap_profile::Profile::load_in(dir).unwrap();
    let mut first = None;
    let mut previous_y = f64::INFINITY;
    for id in ["Caps", "LeftShift", "LeftCtrl"] {
        let s = slot(&state, id);
        let style = saved.style("full_104", &s.binding).unwrap();
        let layer = &style["stamps"][0];
        assert_eq!(layer["pattern_id"], "portrait");
        let y = layer["y"].as_f64().unwrap();
        assert!(y < previous_y);
        previous_y = y;
        let unit = s.fitted.h as f64 / 86.4;
        let data = [
            layer["x"].as_f64().unwrap() * unit + s.fitted.x as f64,
            y * unit + s.fitted.y as f64,
            layer["display_w"].as_f64().unwrap() * unit,
        ];
        let expected = *first.get_or_insert(data);
        for (a, b) in data.into_iter().zip(expected) {
            assert!((a - b).abs() < 0.001);
        }
    }
}

#[test]
fn loose_samples_get_the_whole_image_individually() {
    let (_, mut state) = fixture();
    state.change_workbench_tool(Tool::Pattern);
    state.processing.pattern = Some(json!({
        "id":"wide", "width":120, "height":60, "image_path":"wide.png"
    }));
    let mut sample = state.cap_for_slot(&state.board_state.slots[0]).unwrap();
    sample.origin = None;
    state.fixture_cap(sample.clone());
    sample.style["profile"] = json!("flat");
    state.drop_on_pattern_tray(sample);
    state.processing.pattern_tray.items[0].selected = true;
    state.action(BenchAction::PrintTray);
    for item in &state.processing.pattern_tray.items {
        let stamp = &item.cap.style["stamps"][0];
        let w = number(stamp, "source_w", 0.);
        let h = number(stamp, "source_h", 0.);
        let flat = item.cap.style["profile"] == "flat";
        let [l, t, r, b] = keycap_spec::face_insets(flat).map(|v| v * w.min(h));
        let x = number(stamp, "x", 0.);
        let y = number(stamp, "y", 0.);
        let iw = number(stamp, "display_w", 0.);
        let ih = number(stamp, "display_h", 0.);
        assert!(iw > w * 0.65 && x - iw * 0.5 > l && x + iw * 0.5 < w - r);
        assert!(y - ih * 0.5 > t && y + ih * 0.5 < h - b);
        assert_eq!(number(stamp, "display_h", 0.) * 2., number(stamp, "display_w", 0.));
    }
}

#[test]
fn a_stamp_keeps_the_legacy_unique_legend_and_its_hidden_layers() {
    let (_, mut state) = fixture();
    let face = station_with_key(&mut state, "A");
    let cap = state.processing.pattern_cap_mut().unwrap();
    cap.style["font_mode"] = json!("unique");
    cap.style["font_text"] = json!("旧字面");
    cap.style["text_layers"] = json!([{"text":"旧隐藏层"}]);
    state.pick_tool(Tool::Text);
    state.text_action(BenchTextAction::Text, "新印章");
    assert!(pointer(
        &mut state,
        PointerAction::PrimaryDown,
        center(face)
    ));
    let style = &state.processing.pattern_cap().unwrap().style;
    assert_eq!(style["font_mode"], "unique");
    assert_eq!(style["font_text"], "旧字面");
    assert_eq!(style["keep_base_legend"], true);
    assert_eq!(style["text_layers"][0]["text"], "旧隐藏层");
    assert_eq!(style["text_layers"][1]["text"], "新印章");
    assert_eq!(style["text_layers"][1]["placement"], "cap");
}

#[test]
fn spray_accumulates_in_a_bounded_surface_stops_and_persists_on_the_key() {
    let (dir, mut state) = fixture();
    let face = station_with_key(&mut state, "A");
    let press = center(face);
    let color = state.processing.pattern_cap().unwrap().style["color"].clone();
    state.processing.add_text("旧字层");
    state.pick_tool(Tool::Color);
    state.text_action(BenchTextAction::BodyColor, "#1c91b7");
    assert!(pointer(&mut state, PointerAction::PrimaryDown, press));
    assert!(state.spray_active());
    let initial = state.processing.pattern_cap().unwrap().style["spray"].clone();
    assert!(state.advance_spray(0.08));
    let rgba = |style: &Value| style["rgba"].as_str().unwrap().to_owned();
    let initial_rgba = rgba(&initial);
    let held_rgba = rgba(&state.processing.pattern_cap().unwrap().style["spray"]);
    let center_pixel = (16 * 32 + 16) * 8;
    let alpha =
        |data: &str| u8::from_str_radix(&data[center_pixel + 6..center_pixel + 8], 16).unwrap();
    assert!(alpha(&held_rgba) > alpha(&initial_rgba));
    assert_eq!(&held_rgba[center_pixel..center_pixel + 6], "1c91b7");
    assert_eq!(&held_rgba[..8], "00000000");

    pointer(
        &mut state,
        PointerAction::Motion,
        (press.0 + face.w * 0.2, press.1),
    );
    pointer(&mut state, PointerAction::PrimaryUp, press);
    assert!(!state.spray_active() && !state.advance_spray(1.));
    let lifted = rgba(&state.processing.pattern_cap().unwrap().style["spray"]);
    assert_ne!(lifted, held_rgba);
    assert_eq!(lifted.len(), 32 * 32 * 8);

    pointer(&mut state, PointerAction::PrimaryDown, press);
    for _ in 0..500 {
        state.advance_spray(0.08);
    }
    pointer(&mut state, PointerAction::Cancel, press);
    assert!(!state.spray_active() && !state.advance_spray(1.));
    pointer(&mut state, PointerAction::PrimaryDown, press);
    assert!(state.spray_active());
    state.tab_changed(Tab::Caps);
    assert!(!state.spray_active() && !state.advance_spray(1.));
    let style = &state.processing.pattern_cap().unwrap().style;
    assert_eq!(style["color"], color);
    assert_eq!(style["text_layers"][0]["text"], "旧字层");
    let expected = style["spray"].clone();
    assert_eq!(rgba(&expected).len(), 32 * 32 * 8);
    state.action(BenchAction::ReturnStation);
    let loaded = Profile::load_in(&dir)
        .unwrap()
        .style("full_104", "A")
        .unwrap();
    assert_eq!(loaded["spray"], expected);
}

#[test]
fn right_click_preserves_default_and_replaced_caps() {
    let (dir, mut state) = fixture();
    let index = state.board_state.slots.iter().position(|s| s.id == "A").unwrap();
    let key = center(state.board_state.slots[index].rect);
    for expected in [None, Some("opaque_red")] {
        if expected.is_some() {
            state.tab_changed(Tab::Caps);
            state.catalog_page();
            let (style, at) = *state.catalog.visible.iter()
                .find(|(i, _)| state.catalog.styles[*i]["id"] == "opaque_red")
                .unwrap();
            assert!(state.pick(Hit::Catalog(style), at.x, at.y, true));
            pointer(&mut state, PointerAction::PrimaryDown, key);
            pointer(&mut state, PointerAction::PrimaryUp, key);
            pointer(&mut state, PointerAction::SecondaryDown, key);
            pointer(&mut state, PointerAction::SecondaryUp, key);
            assert!(state.hand.held.is_none());
        }
        for _ in 0..2 {
            pointer(&mut state, PointerAction::SecondaryDown, key);
            pointer(&mut state, PointerAction::SecondaryUp, key);
        }
        assert!(state.board_state.waiting_key.is_none());
        assert!(state.cap_for_slot(&state.board_state.slots[index]).is_some());
        assert_eq!(state.profile.data["assignments"]["full_104"]["A"].as_str(), expected);
    }
    let mut reopened = BenchState::open_in(&dir).unwrap();
    reopened.rebuild_board();
    let slot = reopened.board_state.slots.iter().find(|s| s.id == "A").unwrap();
    assert_eq!(reopened.cap_for_slot(slot).unwrap().style["id"], "opaque_red");
}

#[test]
fn legacy_empty_key_still_accepts_replacement() {
    let (_, mut state) = fixture();
    let index = state
        .board_state
        .slots
        .iter()
        .position(|slot| slot.id == "A")
        .unwrap();
    let key = center(state.board_state.slots[index].rect);
    state.files.library["binding_style_suppressions"]["full_104"]["A"] = json!("A");
    pointer(&mut state, PointerAction::SecondaryDown, key);
    pointer(&mut state, PointerAction::SecondaryUp, key);
    assert!(state.board_state.waiting_key.is_none());
    assert!(
        state
            .cap_for_slot(&state.board_state.slots[index])
            .is_none()
    );
    assert!(!state.pick(Hit::Key(index), key.0, key.1, false));

    state.tab_changed(Tab::Caps);
    state.catalog_page();
    let (style, at) = state.catalog.visible[0];
    assert!(state.pick(Hit::Catalog(style), at.x, at.y, true));
    assert!(state.paint(Hit::Key(index), &mut Default::default()));
    assert!(
        state
            .cap_for_slot(&state.board_state.slots[index])
            .is_some()
    );
    assert!(!state.suppressed(&state.board_state.slots[index]));
}

#[test]
fn processes_follow_the_selected_materials_and_mixed_batches() {
    let (_, mut b) = fixture();
    let cap = b.cap_for_slot(&b.board_state.slots[0]).unwrap();
    let options = |b: &BenchState| {
        b.available_effects()
            .into_iter()
            .map(|e| e.1)
            .collect::<Vec<_>>()
    };
    b.fixture_cap(cap.clone());
    for (material, expected) in [
        ("opaque", vec!["print"]),
        ("ice", vec!["print"]),
        ("frosted", vec!["print"]),
        (
            "metal",
            vec![
                "print",
                "metal_blue",
                "metal_hammer",
                "metal_anodized",
                "electro_etch",
            ],
        ),
        ("wood", vec!["print", "wood_carve", "electro_etch"]),
        ("stone", vec!["print", "wood_carve"]),
        ("ceramic", vec!["print", "wood_carve"]),
    ] {
        b.processing.pattern_cap_mut().unwrap().style["base_material"] = json!(material);
        assert_eq!(options(&b), expected);
    }
    b.change_workbench_tool(Tool::Pattern);
    let mut wood = cap;
    wood.style["base_material"] = json!("wood");
    assert!(b.drop_on_pattern_tray(wood));
    b.processing.pattern_tray.items[0].selected = true;
    assert_eq!(options(&b), ["print", "wood_carve", "edge", "duotone", "halftone"]);
    b.processing.pattern_tray.items[1].cap.style["base_material"] = json!("metal");
    assert_eq!(options(&b), ["print", "edge", "duotone", "halftone"]);
    b.set_effect(4);
    assert_eq!(b.processing.effect, "print");
}

#[test]
fn spray_modes_brush_controls_eraser_and_revert_work_end_to_end() {
    let (_, mut state) = fixture();
    let cap = state.cap_for_slot(&state.board_state.slots[0]).unwrap();
    state.fixture_cap(cap);
    state.pick_tool(Tool::Color);
    let face = center(state.fixture_face());

    // Adjust brush radius, softness, flow, opacity and spray body.
    state.adjust(Adjustment::SprayRadius, 36.);
    state.adjust(Adjustment::SpraySoftness, 0.25);
    state.adjust(Adjustment::SprayFlow, 1.0);
    state.adjust(Adjustment::SprayOpacity, 1.0);
    state.pointer(PointerAction::PrimaryDown, face.0, face.1, false, false);
    state.advance_spray(0.1);
    state.pointer(PointerAction::PrimaryUp, face.0, face.1, false, false);
    let sprayed = state.processing.pattern_cap().unwrap().style["spray"]["rgba"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(sprayed.as_bytes().iter().any(|&b| b != b'0'));

    // Mode 2: Erase reduces alpha and eventually strips empty spray canvas.
    state.index_action(BenchIndexAction::SprayMode, 2);
    state.adjust(Adjustment::SprayRadius, 48.);
    state.pointer(PointerAction::PrimaryDown, face.0, face.1, false, false);
    for _ in 0..80 {
        state.advance_spray(0.1);
    }
    state.pointer(PointerAction::PrimaryUp, face.0, face.1, false, false);
    let after_erase = state
        .processing
        .pattern_cap()
        .unwrap()
        .style
        .get("spray")
        .cloned();
    assert!(after_erase.is_none() || after_erase.unwrap()["rgba"].as_str().unwrap() != sprayed);

    // Dye applies to the selected lettering as soon as a color is picked.
    state.index_action(BenchIndexAction::SprayMode, 1);
    assert!(state.held_tool().is_none());
    state.text_action(BenchTextAction::BodyColor, "#2e6da4");
    assert_eq!(
        state.processing.pattern_cap().unwrap().style["text_color"],
        "#2e6da4"
    );

    // Reverting a brush stroke must preserve a subsequent layer dye.
    state.index_action(BenchIndexAction::SprayMode, 0);
    state.action(BenchAction::Revert);
    assert_eq!(
        state.processing.pattern_cap().unwrap().style["text_color"],
        "#2e6da4"
    );
    assert!(
        state
            .processing
            .pattern_cap()
            .unwrap()
            .style
            .get("spray")
            .is_none()
    );
}

#[cfg(feature = "ui")]
#[test]
#[ignore = "需要完整随包字体，逐一验证字体名称预览和印字后的归位存储"]
fn packed_font_selection_survives_a_return_to_the_keyboard() {
    let (dir, mut b) = fixture();
    let point = center(station_with_key(&mut b, "A"));
    b.pick_tool(Tool::Text);
    b.text_action(BenchTextAction::Text, "春");
    let list = keycap_appearance::bundled_fonts().collect::<Vec<_>>();
    assert_eq!(list.len(), 64);
    for &(id, title) in &list {
        let preview = keycap_appearance::render_font_name(&dir, id, title, [256, 31], [240; 3]);
        assert!(preview.chunks_exact(4).any(|px| px[3] > 64), "{title}");
        let idx = b.processing.fonts.iter().position(|f| f.0 == id).unwrap();
        b.index_action(BenchIndexAction::Font, idx);
        assert_eq!(b.processing.text_draft.as_ref().unwrap()["font_model"], id);
    }
    let idx = b
        .processing
        .fonts
        .iter()
        .position(|f| f.0 == list[0].0)
        .unwrap();
    b.index_action(BenchIndexAction::Font, idx);
    assert!(pointer(&mut b, PointerAction::PrimaryDown, point));
    pointer(&mut b, PointerAction::PrimaryUp, point);
    b.action(BenchAction::ReturnStation);
    let style = Profile::load_in(&dir)
        .unwrap()
        .style("full_104", "A")
        .unwrap();
    let stamp = style["text_layers"].as_array().unwrap().last().unwrap();
    assert_eq!(stamp["font_model"], list[0].0);
    assert_eq!(stamp["text"], "春");
    let render = |style: &Value| {
        keycap_appearance::render_ink(&keycap_spec::KeycapStyle::from(style), "", [140, 140], &dir)
    };
    let mut plain = style.clone();
    let last = plain["text_layers"]
        .as_array_mut()
        .unwrap()
        .last_mut()
        .unwrap();
    last["font_model"] = "builtin_glass_mono".into();
    assert_ne!(render(&plain), render(&style));
}

#[test]
fn setting_gradient_stops_while_empty_handed_does_not_dye_the_body() {
    let (_, mut b) = fixture();
    let rect = station_with_key(&mut b, "A");
    b.pick_tool(Tool::Color);
    b.index_action(BenchIndexAction::SprayMode, 5);
    pointer(&mut b, PointerAction::SecondaryDown, center(rect));
    pointer(&mut b, PointerAction::SecondaryUp, center(rect));
    assert!(b.held_tool().is_none());
    let before = b.processing.pattern_cap().unwrap().style.clone();
    b.text_action(BenchTextAction::BodyColor, "#91530e");
    b.processing.edit_end = true;
    b.text_action(BenchTextAction::BodyColor, "#3a6e26");
    assert_eq!(b.processing.spray_color.as_deref(), Some("#91530e"));
    assert_eq!(b.processing.gradient_end, "#3a6e26");
    assert_eq!(b.processing.pattern_cap().unwrap().style, before);
}

#[test]
fn spray_keeps_pigment_and_surface_channels_across_storage() {
    let (dir, mut b) = fixture();
    let rect = station_with_key(&mut b, "A");
    b.pick_tool(Tool::Color);
    let dab = |b: &mut BenchState, x: f32| {
        let at = (rect.x + rect.w * x, rect.y + rect.h * 0.44);
        pointer(b, PointerAction::PrimaryDown, at);
        for _ in 0..12 {
            b.advance_spray(0.06);
        }
        pointer(b, PointerAction::PrimaryUp, at);
        b.processing.pattern_cap().unwrap().style["spray"].clone()
    };
    b.text_action(BenchTextAction::BodyColor, "#ff0000");
    let old = dab(&mut b, 0.5);
    assert!(old.get("finish").is_none());
    b.index_action(BenchIndexAction::SprayMode, 3);
    let gloss = dab(&mut b, 0.3);
    b.index_action(BenchIndexAction::SprayMode, 4);
    let matte = dab(&mut b, 0.7);
    assert_eq!(old["rgba"], matte["rgba"]);
    assert_ne!(gloss["finish"], matte["finish"]);
    let read = |rec: &Value, key: &str, x: usize, channel: usize| {
        let offset = ((14 * 32 + x) * if key == "rgba" { 4 } else { 2 } + channel) * 2;
        u8::from_str_radix(&rec[key].as_str().unwrap()[offset..offset + 2], 16).unwrap()
    };
    assert!(read(&matte, "finish", 9, 0) > 150 && read(&matte, "finish", 9, 1) == 0);
    assert!(read(&matte, "finish", 22, 1) > 150 && read(&matte, "finish", 22, 0) == 0);
    b.index_action(BenchIndexAction::SprayMode, 5);
    b.processing.edit_end = true;
    b.text_action(BenchTextAction::BodyColor, "#0000ff");
    let left = dab(&mut b, 0.3);
    let right = dab(&mut b, 0.7);
    assert!(read(&left, "rgba", 9, 0) > read(&left, "rgba", 9, 2));
    assert!(read(&right, "rgba", 22, 0) < read(&right, "rgba", 22, 2));
    assert_eq!(right["finish"], matte["finish"]);
    b.index_action(BenchIndexAction::SprayMode, 2);
    let cleared = dab(&mut b, 0.3);
    assert!(read(&cleared, "finish", 9, 0) < read(&right, "finish", 9, 0));
    assert_eq!(
        read(&cleared, "finish", 22, 1),
        read(&right, "finish", 22, 1)
    );
    b.action(BenchAction::ReturnStation);
    let loaded = Profile::load_in(&dir)
        .unwrap()
        .style("full_104", "A")
        .unwrap();
    assert_eq!(loaded["spray"], cleared);
}

#[test]
fn profile_and_material_toggles_work_in_pattern_tray_too() {
    let (_, mut state) = fixture();
    let cap = state.cap_for_slot(&state.board_state.slots[0]).unwrap();
    state.fixture_cap(cap);
    state.change_workbench_tool(Tool::Pattern);
    assert_eq!(state.processing.pattern_tray.items.len(), 1);
    state.set_cap_flat(true);
    assert_eq!(
        state.processing.pattern_tray.items[0].cap.style["profile"],
        "flat"
    );
    let metal = state
        .profile
        .materials()
        .iter()
        .filter(|m| !matches!(text(m, "id", ""), "icon" | "custom"))
        .position(|m| m["id"] == "metal")
        .unwrap();
    state.index_action(BenchIndexAction::Material, metal);
    assert_eq!(
        state.processing.pattern_tray.items[0].cap.style["material"],
        "metal"
    );
    let effects: Vec<_> = state.available_effects().into_iter().map(|e| e.1).collect();
    assert_eq!(
        effects,
        [
            "print",
            "metal_blue",
            "metal_hammer",
            "metal_anodized",
            "electro_etch"
        ]
    );
}

#[test]
fn eraser_removes_only_extra_keys_one_layer_at_a_time() {
    let (dir, mut state) = fixture();
    let panels = state.rebuild_board();
    assert!(
        panels.is_empty(),
        "keyboard board should not draw movable sub-module boxes"
    );
    assert_eq!(state.board_state.slots.len(), 104);
    let f12 = state
        .board_state
        .slots
        .iter()
        .find(|s| s.id == "F12")
        .unwrap()
        .rect;
    let prt = state
        .board_state
        .slots
        .iter()
        .find(|s| s.id == "Prt")
        .unwrap()
        .rect;
    let pause = state
        .board_state
        .slots
        .iter()
        .find(|s| s.id == "Pause")
        .unwrap()
        .rect;
    assert!((f12.y - prt.y).abs() < 0.01);
    assert!((f12.y - pause.y).abs() < 0.01);

    state.action(BenchAction::AddKey);
    state.rebuild_board();
    assert_eq!(state.board_state.slots.len(), 105);
    assert!(state.board_state.waiting_key.is_some());
    let extra = state.board_state.slots.last().unwrap().clone();
    assert!(state.board_state.slots[..104].iter().all(|s| s.rect.y < extra.rect.y));
    let (x, y) = center(f12);
    assert!(!state.erase_extra_at(x, y));

    assert!(state.bind_waiting_key("VolumeMute"));
    state.rebuild_board();
    let bound = state.board_state.slots.last().unwrap().clone();
    assert_eq!(bound.binding, "VolumeMute");
    assert_eq!(bound.legend, "Mute");
    assert!(state.cap_for_slot(&bound).is_some());

    let at = center(bound.rect);
    for _ in 0..2 {
        pointer(&mut state, PointerAction::SecondaryDown, at);
        pointer(&mut state, PointerAction::SecondaryUp, at);
    }
    state.rebuild_board();
    assert_eq!(state.board_state.slots.len(), 105);
    let retained = state.board_state.slots.last().unwrap();
    assert_eq!(retained.binding, "VolumeMute");
    assert!(state.cap_for_slot(retained).is_some());
    assert!(state.board_state.waiting_key.is_none());

    state.action(BenchAction::AddKey);
    state.rebuild_board();
    assert!(state.cancel_waiting_key());
    let empty = state.board_state.slots.last().unwrap().clone();
    let at = center(empty.rect);
    pointer(&mut state, PointerAction::PrimaryDown, at);
    pointer(&mut state, PointerAction::PrimaryUp, at);
    assert_eq!(
        state.board_state.waiting_key.as_deref(),
        Some(empty.id.as_str())
    );
    assert!(matches!(state.shortcut("\u{1b}"), Shortcut::Handled));
    assert!(state.board_state.waiting_key.is_none());

    pointer(&mut state, PointerAction::SecondaryDown, at);
    pointer(&mut state, PointerAction::SecondaryUp, at);
    state.rebuild_board();
    assert_eq!(state.board_state.slots.len(), 106);
    assert!(state.erase_extra_at(at.0, at.1));
    state.rebuild_board();
    assert_eq!(state.board_state.slots.len(), 105);
    assert_eq!(state.board_state.slots.last().unwrap().id, bound.id);
    let at = center(state.board_state.slots.last().unwrap().rect);
    assert!(state.erase_extra_at(at.0, at.1));
    let mut reopened = BenchState::open_in(&dir).unwrap();
    reopened.resize(1440., 680.);
    reopened.rebuild_board();
    assert_eq!(reopened.board_state.slots.len(), 105);
    let exposed = reopened.board_state.slots.last().unwrap();
    assert!(reopened.cap_for_slot(exposed).is_none());
    assert!(reopened.erase_extra_at(at.0, at.1));
    reopened.rebuild_board();
    assert_eq!(reopened.board_state.slots.len(), 104);
}

#[test]
fn shared_print_excludes_unselected_caps_and_keeps_original_when_switching_ink() {
    let (dir, mut state) = fixture();
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("sample.png");
    image::RgbaImage::from_fn(96, 48, |x, y| {
        image::Rgba([x as u8 * 2, y as u8 * 5, if x < 48 { 0 } else { 255 }, 255])
    }).save(&path).unwrap();
    state.change_workbench_tool(Tool::Pattern);
    state.import_pattern(&path);
    for key in ["A", "D", "F", "G"] {
        let slot = state.board_state.slots.iter().find(|s| s.id == key).unwrap();
        let mut cap = state.cap_for_slot(slot).unwrap();
        if key == "G" {
            cap.origin = None;
        }
        state.drop_on_pattern_tray(cap);
    }
    for (i, item) in state.processing.pattern_tray.items.iter_mut().enumerate() {
        item.selected = i != 2;
        item.cap.style = json!({"material":"opaque"});
    }
    state.set_effect(1);
    state.action(BenchAction::PrintTray);
    let original = state.processing.pattern.as_ref().unwrap()["image_path"].clone();
    for (i, code) in [(1, "edge"), (2, "duotone"), (3, "halftone"), (0, "print")] {
        state.set_effect(i);
        let items = &state.processing.pattern_tray.items;
        assert!(items[2].cap.style["stamps"].is_null());
        let first = &items[0].cap.style["stamps"][0];
        let second = &items[1].cap.style["stamps"][0];
        let loose = &items[3].cap.style["stamps"][0];
        assert_eq!(first["display_w"], second["display_w"]);
        assert!(first["x"].as_f64().unwrap() > second["x"].as_f64().unwrap());
        assert!(first["display_w"].as_f64().unwrap() > loose["display_w"].as_f64().unwrap());
        for layer in [first, second, loose] {
            assert_eq!(layer["original_path"], original);
            assert_eq!(layer["effect"], code);
            assert_eq!(layer["image_path"], first["image_path"]);
            assert_eq!(layer["image_path"] == original, i == 0);
            let file = layer["image_path"].as_str().unwrap().strip_prefix("user://").unwrap();
            assert!(dir.join(file).is_file());
        }
    }
}

#[test]
fn surface_effects_keep_image_source_and_face_independent() {
    let (dir, mut state) = fixture();
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("sample.png");
    image::RgbaImage::from_fn(32, 32, |x, y| {
        image::Rgba([(x * 8) as u8, (y * 8) as u8, 124, 255])
    })
    .save(&path)
    .unwrap();
    let bytes = std::fs::read(&path).unwrap();
    station_with_key(&mut state, "A");
    state.processing.pattern_cap_mut().unwrap().style["base_material"] = json!("metal");
    state.change_workbench_tool(Tool::Pattern);
    state.import_pattern(&path);
    state.action(BenchAction::PrintTray);
    let source = state.processing.pattern_cap().unwrap().style["stamps"][0]["image_path"].clone();
    assert!(source.is_string());
    state.change_workbench_tool(Tool::Effects);
    state.set_effect(2);
    state.action(BenchAction::ApplySurface);
    let finish = state.processing.pattern_cap().unwrap().style["surface_finish"].clone();
    assert_eq!(finish["effect"], "metal_hammer");
    state.change_workbench_tool(Tool::Pattern);
    state.set_effect(4);
    let layer = &state.processing.pattern_cap().unwrap().style["stamps"][0];
    assert_eq!(layer["effect"], "electro_etch");
    assert_eq!(layer["original_path"], source);
    assert_ne!(layer["image_path"], source);
    let texture = layer["image_path"].as_str().unwrap().strip_prefix("user://").unwrap();
    assert!(image::open(dir.join(texture)).is_ok());
    state.set_effect(0);
    let style = &state.processing.pattern_cap().unwrap().style;
    assert_eq!(style["stamps"][0]["image_path"], source);
    assert_eq!(style["surface_finish"], finish);
    state.change_workbench_tool(Tool::Effects);
    state.set_effect(0);
    state.action(BenchAction::ApplySurface);
    assert!(state.processing.pattern_cap().unwrap().style["surface_finish"].is_null());
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
}

#[cfg(feature = "ui")]
#[test]
#[ignore = "使用 KEYCAP_PATTERN_SAMPLE 输出四种图案印刷的实物对照"]
fn pattern_finish_contact_sheet() {
    let (dir, mut state) = fixture();
    let path = PathBuf::from(std::env::var_os("KEYCAP_PATTERN_SAMPLE").unwrap());
    std::fs::create_dir_all(&dir).unwrap();
    station_with_key(&mut state, "A");
    let cap = state.processing.pattern_cap_mut().unwrap();
    cap.origin = None;
    cap.style = json!({"material":"opaque", "color":"#F6EBD8"});
    state.change_workbench_tool(Tool::Pattern);
    state.import_pattern(&path);
    state.action(BenchAction::PrintTray);
    let mut sheet = image::RgbaImage::from_pixel(1152, 312, image::Rgba([236, 236, 233, 255]));
    for (i, code) in ["print", "edge", "duotone", "halftone"].into_iter().enumerate() {
        state.set_effect(i);
        let style = &state.processing.pattern_cap().unwrap().style;
        assert_eq!(style["stamps"][0]["effect"], code);
        let rgba = keycap_appearance::render_workbench(style, "", 256, 256, &dir).unwrap();
        let cap = image::RgbaImage::from_raw(256, 256, rgba).unwrap();
        image::imageops::overlay(&mut sheet, &cap, 16 + 288 * i as i64, 28);
    }
    sheet.save(dir.join("finishes.png")).unwrap();
    println!("图案工艺样张 {}", dir.display());
}

#[cfg(feature = "ui")]
#[test]
#[ignore = "需要 KEYCAP_FONT_DIR 指向发布版完整字体包"]
fn all_preset_legends_clear_the_face_edges() {
    let (dir, b) = fixture();
    let fonts: Vec<_> = keycap_appearance::bundled_fonts().map(|(id, _)| id).collect();
    let mut clipped = Vec::new();
    let mut checked = 0;
    for set in b.profile.presets() {
        let mut bad = Vec::new();
        for key in keycap_spec::layout::keyboard("full_104").unwrap() {
            let id = presets::rule(&set["rules"], &key.id, &key.group);
            let style = b.profile.style_by_id("full_104", id).unwrap();
            let cap = keycap_spec::KeycapStyle::from(style);
            if cap.font.starts_with("gf_") {
                assert!(fonts.contains(&cap.font), "缺少 {}", cap.font);
            }
            checked += 1;
            let label = if key.legend.is_empty() { layout::key_legend(&key.id) } else { key.legend.clone() };
            for unit in [48., 96., 160.] {
                let w = (unit * key.w).round() as u32;
                let h = (unit * key.h).round() as u32;
                let ink = keycap_appearance::render_ink(&cap, &label, [w, h], &dir);
                let flat = matches!(style["profile"].as_str(), Some("flat" | "membrane"));
                let [left, top, right, bottom] = keycap_spec::face_insets(flat).map(|v| (unit * v).ceil() as u32);
                if ink.chunks_exact(4).enumerate().any(|(i, pixel)| {
                    let x = i as u32 % w;
                    let y = i as u32 / w;
                    pixel[3] > 100 && (x <= left || x + right + 1 >= w || y <= top || y + bottom + 1 >= h)
                }) {
                    bad.push(key.id.clone());
                    break;
                }
            }
        }
        if !bad.is_empty() {
            clipped.push(format!("{} {} 颗 {}", set["title"], bad.len(), bad.join(" ")));
        }
    }
    println!("预设 {} 套，键位 {} 个，触边 {} 套", b.profile.presets().len(), checked, clipped.len());
    assert!(clipped.is_empty(), "{}", clipped.join("\n"));
}

#[test]
fn every_reference_preset_assigns_the_previewed_styles_to_all_104_keys() {
    let (_, mut b) = fixture();
    let mut count = 0;
    for preset in b.profile.presets().to_vec() {
        let id = text(&preset, "id", "");
        if !id.starts_with("ref_") {
            continue;
        }
        b.tab_changed(Tab::Presets);
        b.prepare_preview_page();
        b.presets.selected = Some(id.into());
        b.action(BenchAction::ApplyPreset);
        let keys = keycap_spec::layout::keyboard("full_104").unwrap();
        assert_eq!(keys.len(), 104);
        for key in keys {
            let expected = presets::rule(&preset["rules"], &key.id, &key.group);
            let style = b.profile.style("full_104", &key.id).unwrap();
            assert_eq!(style["id"], expected, "{id} {}", key.id);
            assert!(style["color"].is_string());
            assert!(style["font_model"].is_string());
        }
        count += 1;
    }
    assert_eq!(count, 29);
}

#[test]
fn device_order_templates_and_artwork_survive_reopen() {
    use keycap_profile::{Device, DeviceKind::*};
    let (dir,mut b) = fixture();
    for i in 0..5 {
        let pad = Device::new(Gamepad,format!("pad{i}"),"Gamepad".into());
        b.add_device(pad.clone());
        b.add_device(pad);
        assert_eq!(b.devices.len(), i+3);
        b.profile.assign(&b.layout, "PadFaceSouth", &format!("cap{i}"));
    }
    let last = b.layout.clone();
    b.move_device(6,-1);
    assert_eq!(b.layout,last);
    assert_eq!(b.devices[5].id,"pad4");
    b.choose_template(5,"gamepad_ps5");
    b.rebuild_board();
    assert_eq!(b.board_state.slots.len(),30);
    assert_ne!(b.layout,last);
    b.choose_template(5,"gamepad_xbox");
    b.save_preset("Pad",false,false);
    let snap = entries(&b.files.presets["presets"]).last().unwrap();
    assert_eq!(snap["layout_id"],"gamepad_xbox");
    assert_eq!(snap["gamepad_assignments"]["gamepad_xbox"]["PadFaceSouth"],"cap4");
    // Applying a snapshot after switching template targets the same device.
    // Another controller is deliberately still on the snapshot's template.
    let mut copy = snap.clone();
    copy["gamepad_assignments"]["gamepad_xbox"]["PadFaceSouth"] = json!("personal");
    b.presets.previews = vec![Preview {data:copy,title:"Pad".into(),saved:true}];
    b.choose_template(5,"gamepad_nintendo");
    b.apply_preset();
    assert_eq!(b.layout,last);
    assert_eq!(b.profile.data["assignments"][&last]["PadFaceSouth"],"personal");
    assert_eq!(b.profile.data["assignments"][&b.devices[6].layout]["PadFaceSouth"],"cap3");
    b.profile.assign(&b.layout,"PadFaceSouth","cap4");
    b.add_device(Device::new(Keyboard,"second".into(),"Second".into()));
    b.add_extra_key();
    b.rebuild_board();
    assert_eq!(b.board_state.slots.len(),105);
    b.layout_changed(0);
    b.rebuild_board();
    assert_eq!(b.board_state.slots.len(),104);
    b.add_device(Device::new(Mouse,"m2".into(),"Mouse".into()));
    assert_eq!(keycap_profile::template(&b.layout), "mouse_device");
    b.profile.assign(&b.layout,"MouseLeft","m2-cap");
    b.move_device(8,-1);
    let mut b = BenchState::open_in(&dir).unwrap();
    assert_eq!(b.layout,b.devices[7].layout);
    assert_eq!(b.profile.data["assignments"][&b.layout]["MouseLeft"],"m2-cap");
    assert_ne!(b.profile.data["assignments"]["mouse_device"]["MouseLeft"],"m2-cap");
    assert_eq!(b.profile.data["assignments"][&last]["PadFaceSouth"],"cap4");
    assert_eq!(b.profile.data["assignments"][&b.devices[6].layout]["PadFaceSouth"],"cap3");
    b.remove_device(5);
    b.add_device(Device::new(Gamepad,"pad4".into(),"Renamed".into()));
    assert_eq!(b.layout,last);
    assert_eq!(b.profile.data["assignments"][&last]["PadFaceSouth"],"cap4");
    while !b.devices.is_empty() { b.remove_device(0); }
    b.rebuild_board();
    assert!(b.board_state.slots.is_empty());
    assert!(BenchState::open_in(&dir).unwrap().devices.is_empty());
}
