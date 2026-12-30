use super::{
    Bench, new_id,
    pattern_tray::{Point, center},
};
use crate::{
    Adjustment, BenchAction, BenchIndexAction, PointerAction, Tool,
    canvas::{Bitmap, GdiRuntime},
    view::WorkbenchView,
};
use std::path::Path;

#[test]
fn pattern_tray_offscreen() {
    const CHILD: &str = "KEYCAP_PATTERN_TRAY_OFFSCREEN";
    if let Some(root) = std::env::var_os(CHILD) {
        let root = Path::new(&root);
        assert_eq!(keycap_profile::user_dir(), root);
        run_offscreen(root);
        return;
    }
    let root = super::offscreen::output_root().join(new_id("pattern-tray"));
    let tmp = root.join("tmp");
    std::fs::create_dir_all(&tmp).unwrap();
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "bench::pattern_offscreen::pattern_tray_offscreen",
            "--nocapture",
        ])
        .env(CHILD, &root)
        .env("KEYCAP_USER_DIR", &root)
        .env("TEMP", &tmp)
        .env("TMP", &tmp)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn run_offscreen(root: &Path) {
    let mut runtime = GdiRuntime::new().unwrap();
    let mut view = WorkbenchView::new(Bench::open().unwrap());
    view.resize(1440.0, 680.0);
    let mut frame = Bitmap {
        width: 1440,
        height: 680,
        data: vec![0; 1440 * 680],
    };
    view.render(&mut runtime, &mut frame, 1.0);

    fn click(
        view: &mut WorkbenchView,
        rt: &mut GdiRuntime,
        frame: &mut Bitmap,
        (x, y): Point,
        shift: bool,
        ctrl: bool,
    ) {
        view.on_pointer(PointerAction::Motion, x, y, shift, ctrl);
        view.on_pointer(PointerAction::PrimaryDown, x, y, shift, ctrl);
        view.on_pointer(PointerAction::PrimaryUp, x, y, shift, ctrl);
        view.render(rt, frame, 1.0);
    }
    fn drag(
        view: &mut WorkbenchView,
        rt: &mut GdiRuntime,
        frame: &mut Bitmap,
        from: Point,
        to: Point,
    ) {
        view.on_pointer(PointerAction::PrimaryDown, from.0, from.1, false, false);
        view.on_pointer(PointerAction::Motion, to.0, to.1, false, false);
        view.on_pointer(PointerAction::PrimaryUp, to.0, to.1, false, false);
        view.render(rt, frame, 1.0);
    }
    let board = |view: &WorkbenchView, id: &str| {
        center(
            view.bench
                .board_state
                .slots
                .iter()
                .find(|slot| slot.id == id)
                .unwrap()
                .rect,
        )
    };

    let rack_pat = center(view.bench.board_state.tool_rect(Tool::Pattern));
    click(&mut view, &mut runtime, &mut frame, rack_pat, false, false);
    assert_eq!(view.bench.held_tool(), None);

    let a_pt = board(&view, "A");
    view.on_pointer(
        PointerAction::SecondaryDown,
        a_pt.0,
        a_pt.1,
        false,
        false,
    );
    view.on_pointer(
        PointerAction::SecondaryUp,
        a_pt.0,
        a_pt.1,
        false,
        false,
    );
    view.render(&mut runtime, &mut frame, 1.0);
    assert_eq!(view.bench.held_tool(), None);
    assert_eq!(view.bench.tool_public(), Tool::Pattern);

    let bounds = view.bench.pattern_bounds();
    let from_a = board(&view, "A");
    drag(
        &mut view,
        &mut runtime,
        &mut frame,
        from_a,
        (bounds.x + 49.0, bounds.y + 67.0),
    );
    let from_d = board(&view, "D");
    drag(
        &mut view,
        &mut runtime,
        &mut frame,
        from_d,
        (bounds.x + 142.0, bounds.y + 67.0),
    );
    let from_f = board(&view, "F");
    drag(
        &mut view,
        &mut runtime,
        &mut frame,
        from_f,
        (bounds.x + 240.0, bounds.y + 67.0),
    );
    assert_eq!(view.bench.pattern_caps.len(), 3);
    for id in ["A", "D", "F"] {
        assert!(view.bench.is_lifted(id));
    }
    assert_eq!(view.bench.pattern_selection, 1);

    let item0 = view.bench.processing.pattern_tray.items[0].center;
    click(&mut view, &mut runtime, &mut frame, item0, true, false);
    assert_eq!(view.bench.pattern_selection, 2);
    let item1 = view.bench.processing.pattern_tray.items[1].center;
    click(&mut view, &mut runtime, &mut frame, item1, false, true);
    assert_eq!(view.bench.pattern_selection, 3);

    let fixture = root.join("fixture.png");
    image::RgbaImage::from_fn(24, 24, |x, y| {
        image::Rgba([x as u8 * 10, y as u8 * 10, 120, 255])
    })
    .save(&fixture)
    .unwrap();
    view.bench.files.import_image(&fixture).unwrap();
    view.bench.index_action(BenchIndexAction::Pattern, 0);
    view.bench.action(BenchAction::PrintTray);
    view.finish_bench();
    {
        let records: Vec<_> = view
            .bench
            .processing
            .pattern_tray
            .items
            .iter()
            .map(|item| &item.cap.style["stamps"][0])
            .collect();
        let rects = ["A", "D", "F"].map(|id| {
            view.bench.board_state.slots.iter().find(|s| s.id == id).unwrap().fitted
        });
        for (index, record) in records.iter().enumerate() {
            let x = records[0]["x"].as_f64().unwrap() - record["x"].as_f64().unwrap();
            let delta = (rects[index].x - rects[0].x) * 86.4 / rects[0].w;
            assert!((x as f32 - delta).abs() < 0.001);
            assert_eq!(record["display_w"], records[0]["display_w"]);
            assert_eq!(record["layer_uid"], records[0]["layer_uid"]);
        }
    }
    let uid = view.bench.processing.pattern_tray.items[0].cap.style["stamps"][0]["layer_uid"].clone();
    view.bench.action(BenchAction::PrintTray);
    view.finish_bench();
    assert_eq!(view.bench.layers.len(), 2);
    view.bench.order_layer(0, 1);
    view.finish_bench();
    assert!(
        view.bench
            .processing
            .pattern_tray
            .items
            .iter()
            .all(|i| i.cap.style["stamps"][1]["layer_uid"] == uid)
    );
    view.bench.action(BenchAction::LayerDown);
    view.bench.index_action(BenchIndexAction::Layer, 1);
    view.bench.action(BenchAction::LayerDelete);
    view.finish_bench();
    assert!(
        view.bench
            .processing
            .pattern_tray
            .items
            .iter()
            .all(|i| i.cap.style["stamps"][0]["layer_uid"] == uid)
    );
    view.bench.adjust(Adjustment::Rotation, 15.0);
    view.finish_bench();
    assert!(
        view.bench
            .processing
            .pattern_tray
            .items
            .iter()
            .all(|item| item.cap.style["stamps"][0]["rotation"] != 0.0)
    );
    view.render(&mut runtime, &mut frame, 1.0);
    let sample = |p: Point| frame.data[p.1 as usize * 1440 + p.0 as usize];
    assert_ne!(
        sample(view.bench.processing.pattern_tray.items[0].center),
        sample((bounds.x + 10.0, bounds.y + 10.0))
    );

    let from = view.bench.processing.pattern_tray.items[1].center;
    let release = (from.0 + 20.0, from.1 - 25.0);
    drag(&mut view, &mut runtime, &mut frame, from, release);
    assert!(view.bench.pattern_moving);
    view.tick(0.032);
    assert_ne!(
        view.bench.processing.pattern_tray.items[1].center,
        release,
        "tick advances sliding caps in tray"
    );
    for _ in 0..300 {
        if !view.bench.tick_pattern_tray(0.05) {
            break;
        }
    }
    assert!(!view.bench.pattern_moving);

    let item0 = view.bench.processing.pattern_tray.items[0].center;
    let to_a = board(&view, "A");
    drag(&mut view, &mut runtime, &mut frame, item0, to_a);
    assert!(!view.bench.is_lifted("A"));
    assert!(
        keycap_profile::Profile::load()
            .unwrap()
            .style("full_104", "A")
            .unwrap()["stamps"][0]
            .is_object()
    );

    let item0 = view.bench.processing.pattern_tray.items[0].center;
    let rack_text = center(view.bench.board_state.tool_rect(Tool::Text));
    click(&mut view, &mut runtime, &mut frame, item0, false, false);
    click(&mut view, &mut runtime, &mut frame, rack_text, false, false);
    assert_eq!(view.bench.tool_public(), Tool::Text);
    assert!(view.bench.processing.pattern_cap().is_some());
    assert!(view.bench.is_lifted("D"));
    assert_eq!(view.bench.pattern_caps.len(), 2);
    view.bench.action(BenchAction::ReturnStation);
    view.finish_bench();
    assert!(!view.bench.is_lifted("D"));
    assert!(view.bench.close());
    assert!(!view.bench.is_lifted("F"));
}
