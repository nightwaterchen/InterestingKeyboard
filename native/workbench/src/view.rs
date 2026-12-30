use crate::{
    Adjustment, BenchAction, BenchIndexAction, BenchTextAction, Modal, PointerAction, Rect,
    SheetKind, Shortcut, Tab, Tool,
    bench::{Bench, CapTile, PreviewBatch, Sheet, SprayMode, lettering},
    canvas::{
        Align, Bitmap, GdiRuntime, IconId, PaintSurface, parse_hex_color,
        with_alpha,
    },
    settings::SettingsState,
};

mod device_menu;
mod font_menu;
mod line_select;
mod flip;
mod typeset;
use device_menu::Page as DevicePage;
use keycap_profile::RandomMode;

const COLOR_DOTS: &[&str] = &[
    "#ffffff", "#b7c3cf", "#242a33", "#e04443", "#f58835", "#f4c943", "#55a05a", "#20998a",
    "#3186d5", "#5545bd", "#a358bd", "#e67598",
];

impl Tool {
    fn artwork(self) -> IconId {
        match self {
            Tool::Material => IconId::MaterialTool,
            Tool::Text => IconId::TypeTool,
            Tool::Pattern => IconId::PatternTool,
            Tool::Color => IconId::SprayTool,
            Tool::Effects => IconId::EffectTool,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FieldId {
    BatchText,
    LetteringTokens,
    LetteringPrimary,
    LetteringSecondary,
    SprayHex,
    PresetName,
}

#[derive(Clone, Copy, Debug)]
pub enum DialTarget {
    TypeZoom,
    TypeTurn,
    Tracking,
    Leading,
    LetteringSize,
    LetteringAngle,
    GroupAngle,
    LetteringGradient,
    PatternScale,
    PatternAngle,
    SprayRadius,
    SprayFeather,
}

#[derive(Clone, Debug)]
pub enum SliderTarget {
    LetteringChannel(usize),
    PatternOpacity,
    SprayChannel(usize),
    Setting(String),
}

#[derive(Clone, Debug)]
enum ClickOp {
    Typeset(typeset::Action),
    Noop,
    Undo,
    Redo,
    LineSelect,
    PickEraser,
    Tab(Tab),
    OpenSettings,
    CloseSettings,
    Action(BenchAction),
    IndexAction(BenchIndexAction, usize),
    SetFlat(bool),
    SwitchTool(Tool),
    PickTool(Tool),
    ToggleLayoutMenu,
    SelectLayout(usize),
    SetRandomMode(RandomMode),
    DevicePage(DevicePage),
    DeviceScroll(isize),
    AddDevice(keycap_profile::Device),
    RemoveDevice(usize),
    MoveDevice(usize, isize),
    DeviceTemplate(usize, &'static str),
    ToggleMaterialMenu,
    SelectMaterialFilter(usize),
    CloseMenus,
    OpenFonts(Rect),
    StepPattern(i32),
    FocusField(FieldId),
    Swatch(&'static str),
    TextStop(bool),
    EnterArrange,
    AppendToken(&'static str),
    ToggleHollow,
    SetArrangement(i32),
    CenterArrange,
    NudgeArrange(f32, f32),
    CommitArrange,
    RestoreLettering,
    EditGradientStop(bool),
    TogglePresetMouse,
    TogglePresetGamepad,
    ConfirmSavePreset,
    SettingChoice(String, String),
    DeviceMenu(Option<String>),
}

#[derive(Clone, Debug)]
enum WidgetKind {
    Click {
        op: ClickOp,
        available: bool,
    },
    Dial {
        target: DialTarget,
        value: f32,
        min: f32,
        max: f32,
        available: bool,
    },
    Slider {
        target: SliderTarget,
        track_x: f32,
        track_w: f32,
        value: f32,
        min: f32,
        max: f32,
        available: bool,
    },
    ScrollStep {
        op_up: ClickOp,
        op_down: ClickOp,
        click: ClickOp,
        available: bool,
    },
    ColorField(bool),
    LayerList {
        list_rect: Rect,
        rows: usize,
    },
    SettingsScrollArea {
        max_scroll: f32,
    },
}

#[derive(Clone, Debug)]
struct HitWidget {
    rect: Rect,
    kind: WidgetKind,
}

#[derive(Clone, Debug)]
enum ActiveDrag {
    Eraser,
    ColorField(Rect, bool),
    Board {
        x: f32,
        y: f32,
    },
    Tray {
        x: f32,
        y: f32,
    },
    Dial {
        target: DialTarget,
        origin: f32,
        start_x: f32,
        start_y: f32,
        min: f32,
        max: f32,
    },
    Slider {
        target: SliderTarget,
        track_x: f32,
        track_w: f32,
        min: f32,
        max: f32,
    },
    Layer {
        list_rect: Rect,
        start: i32,
        target: i32,
    },
}

pub struct FlightAnim {
    pub tile: CapTile,
    pub start: Rect,
    pub end: Rect,
    pub elapsed: f32,
}

// Restoring the clean background first prevents translucent glass and the
// outline of the tool from getting progressively darker on repeated passes.
struct FramePatch {
    x: usize,
    y: usize,
    width: usize,
    clean: Vec<u32>,
}

impl FramePatch {
    fn capture(src: &Bitmap, rect: Rect, scale: f32) -> Self {
        let x = (rect.x * scale).floor() as usize;
        let y = (rect.y * scale).floor() as usize;
        let right = ((rect.x + rect.w) * scale).ceil().min(src.width as f32) as usize;
        let bottom = ((rect.y + rect.h) * scale).ceil().min(src.height as f32) as usize;
        let width = right - x;
        let mut clean = Vec::with_capacity(width * (bottom - y));
        for row in src
            .data
            .chunks_exact(src.width as usize)
            .take(bottom)
            .skip(y)
        {
            clean.extend_from_slice(&row[x..right]);
        }
        Self { x, y, width, clean }
    }
    fn restore(&self, dst: &mut Bitmap) {
        let rows = dst.data.chunks_exact_mut(dst.width as usize).skip(self.y);
        for (row, clean) in rows.zip(self.clean.chunks_exact(self.width)) {
            row[self.x..self.x + self.width].copy_from_slice(clean);
        }
    }
}

// The sockets and station floor belong to the stationary housing.
struct Housing {
    scale: f32,
    english: bool,
    dark: bool,
    pixels: Bitmap,
    empty_station: Option<EmptyStation>,
    warm_index: usize,
    warming: Option<PendingPage>,
}

// On right-click the processing controls and their hot spots disappear
// together. Keep one empty well for the current window size and language.
struct EmptyStation {
    tool: Tool,
    pixels: FramePatch,
    controls: Vec<HitWidget>,
}

struct PendingPage {
    underlay: Vec<Sheet>,
    sheets: Vec<Sheet>,
    previews: PreviewBatch,
    buffer: Bitmap,
    painted: usize,
}

struct CatalogPage {
    underlay: Vec<Sheet>,
    sheets: Vec<Sheet>,
    caps: Vec<CapTile>,
    pixels: FramePatch,
}

pub struct WorkbenchView {
    pub bench: Bench,
    pub settings: SettingsState,
    pub width: f32,
    pub height: f32,
    pub settings_open: bool,
    pub layout_menu_open: bool,
    device_page: DevicePage,
    device_offset: usize,
    pub material_menu_open: bool,
    fonts: font_menu::Picker,
    secondary_ink: bool,
    hue: f32,
    pub preset_name: String,
    pub preset_mouse: bool,
    pub preset_gamepad: bool,
    pub active_field: Option<FieldId>,
    pub layer_first: usize,
    pub cursor: (f32, f32),
    pub cursor_inside: bool,
    pub primary_down_at: Option<(f32, f32)>,
    returning_tool: bool,
    active_drag: Option<ActiveDrag>,
    line_select: Option<line_select::Selection>,
    widgets: Vec<HitWidget>,
    pub flight: Option<FlightAnim>,
    preview_timer: f32,
    pub quit_requested: bool,
    pub pending_import: Option<BenchAction>,
    plate: Option<crate::plate::BoardLayer>,
    housing: Option<Housing>,
    catalog_pages: Vec<CatalogPage>,
    settings_base: Option<Bitmap>,
    thumbnails: std::collections::HashMap<std::path::PathBuf, Bitmap>,
    spray_patch: Option<FramePatch>,
    cursor_patch: Option<(Rect, FramePatch)>,
    cap_patch: Option<(Rect, FramePatch)>,
    pattern_patch: Option<FramePatch>,
    caps_only: bool,
    board_changed: bool,
    preparation_changed: bool,
    station_cleared: bool,
    /// The control under the pointer, so paper tabs lift as it crosses them.
    hover_rect: Option<Rect>,
    /// Whether the text page shows its batch console. None on other pages.
    page: Option<bool>,
    flip: Option<flip::Flip>,
}

/// Top of the right housing: category tabs with Settings / Save, then the
/// layout toolbar. The board starts below both (see `LayoutBoard::board`).
const TAB_ROW_Y: f32 = 20.0;
const TAB_ROW_BOTTOM: f32 = 68.0;
const TOOLBAR_Y: f32 = 76.0;
const COMPACT_BOARD_WIDTH: f32 = 680.;

fn tr<'a>(en: bool, zh: &'a str, en_s: &'a str) -> &'a str {
    if en { en_s } else { zh }
}

fn step_index(current: i32, delta: i32, len: usize) -> usize {
    if len == 0 {
        return 0;
    }
    let n = len as i32;
    let base = if current < 0 {
        if delta < 0 { 0 } else { -1 }
    } else {
        current
    };
    (((base + delta) % n + n) % n) as usize
}

impl WorkbenchView {
    pub fn new(bench: Bench) -> Self {
        let settings = SettingsState::new();
        let mut view = Self {
            bench,
            settings,
            width: 1410.0,
            height: 700.0,
            settings_open: false,
            layout_menu_open: false,
            device_page: DevicePage::Devices,
            device_offset: 0,
            material_menu_open: false,
            fonts: font_menu::Picker::default(),
            secondary_ink: false,
            hue: 0.,
            preset_name: String::new(),
            preset_mouse: false,
            preset_gamepad: false,
            active_field: None,
            layer_first: 0,
            cursor: (-100.0, -100.0),
            cursor_inside: false,
            primary_down_at: None,
            returning_tool: false,
            active_drag: None,
            line_select: None,
            widgets: Vec::with_capacity(96),
            flight: None,
            preview_timer: 0.0,
            quit_requested: false,
            pending_import: None,
            plate: None,
            housing: None,
            catalog_pages: Vec::new(),
            settings_base: None,
            thumbnails: Default::default(),
            spray_patch: None,
            cursor_patch: None,
            cap_patch: None,
            pattern_patch: None,
            caps_only: false,
            board_changed: false,
            preparation_changed: false,
            station_cleared: false,
            hover_rect: None,
            page: None,
            flip: None,
        };
        view.reveal_selected_layer();
        view
    }

    pub fn can_drag_header(&self, x: f32, y: f32) -> bool {
        // The window moves by the bare paper between the tabs and Settings at
        // the top of the right housing; there is no title bar any more.
        let board = self.bench.board_rect_public();
        (12.0..TAB_ROW_BOTTOM).contains(&y)
            && x >= board.x - 12.0
            && x < board.x + board.w + 12.0
            && self.bench.floating.is_none()
            && self.bench.held_tool().is_none()
            && self.active_drag.is_none()
            && self.fonts.menu.is_none()
            && !self.widgets.iter().any(|w| w.rect.contains(x, y))
    }

    pub fn open_settings(&mut self) {
        self.line_select = None;
        self.bench.action(BenchAction::SettingsOpened);
        self.settings.refresh();
        self.settings_open = true;
        self.flip = None;
        self.fonts.menu = None;
        self.active_field = None;
        self.layout_menu_open = false;
        self.material_menu_open = false;
        self.finish_bench();
    }

    pub fn close_settings(&mut self) {
        if self.settings_open {
            self.settings.device_menu = None;
            self.settings_open = false;
            if let Ok(profile) = keycap_profile::Profile::load() {
                self.bench.replace_profile(profile);
            }
            self.finish_bench();
        }
    }

    pub fn resize(&mut self, width: f32, height: f32) {
        let w = width.max(985.0);
        let h = height.max(650.0);
        if (self.width - w).abs() > 0.25 || (self.height - h).abs() > 0.25 {
            self.line_select = None;
            self.housing = None;
            self.catalog_pages.clear();
            self.fonts = font_menu::Picker::default();
            self.flip = None;
            self.width = w;
            self.height = h;
            self.bench.resize(w, h);
            self.finish_bench();
        }
    }

    pub fn finish_bench(&mut self) {
        self.settings_base = None;
        self.bench.sync();
        self.track_page();
        if let Some((tile, start, end)) = self.bench.take_flight() {
            self.flight = Some(FlightAnim {
                tile,
                start,
                end,
                elapsed: 0.0,
            });
        }
        self.reveal_selected_layer();
    }

    pub fn animating(&self) -> bool {
        self.bench.board_animating() || self.other_animation()
    }

    pub fn camera_only(&self) -> bool {
        (self.bench.board_animating() || self.panning())
            && self.line_select.is_none()
            && self.bench.tab_public() == Tab::Layout
            && self.bench.keyboard_active
            && !self.other_animation()
            && !self.settings_open
            && !self.layout_menu_open
            && !self.material_menu_open
            && self.fonts.menu.is_none()
            && self.bench.modal_public() == Modal::Hidden
            && self.bench.floating.is_none()
            && (self.primary_down_at.is_none() || self.panning())
    }

    pub fn panning(&self) -> bool {
        matches!(self.active_drag, Some(ActiveDrag::Board { .. }))
    }

    fn other_animation(&self) -> bool {
        self.bench.prepare_motion_active
            || self.bench.pattern_moving
            || self.bench.spray_active()
            || self.flight.is_some()
            || self.flip.is_some()
            || ((self.engraving() || self.bench.dyeing()) && self.bench.lettering.dirty)
    }

    fn engraving(&self) -> bool {
        self.bench.tool_public() == Tool::Text && self.bench.at_station
    }

    pub fn tick(&mut self, dt: f32) -> bool {
        let mut changed = false;
        self.caps_only = !self.bench.board_animating()
            && !self.bench.spray_active()
            && !self.bench.lettering.dirty;
        if self.bench.board_animating() {
            self.bench.tick_board(dt);
            changed = true;
        }
        if let Some(mut fl) = self.flight.take() {
            fl.elapsed += dt;
            if let Some(target) = self.bench.return_target() {
                fl.end = target;
            }
            let t = (fl.elapsed / 0.17).clamp(0.0, 1.0);
            let ease = 1.0 - (1.0 - t) * (1.0 - t);
            fl.tile.x = fl.start.x + (fl.end.x - fl.start.x) * ease;
            fl.tile.y = fl.start.y + (fl.end.y - fl.start.y) * ease;
            fl.tile.w = fl.start.w + (fl.end.w - fl.start.w) * ease;
            fl.tile.h = fl.start.h + (fl.end.h - fl.start.h) * ease;
            if t < 1.0 {
                self.flight = Some(fl);
            } else {
                self.board_changed |= self.bench.finish_return();
            }
            changed = true;
        }
        if self.bench.prepare_motion_active {
            let (full, lifted) = self.bench.tick_prepare_motion(dt);
            if full {
                self.track_page();
                if self.primary_down_at.is_none() {
                    self.bench.end_edit(false);
                }
            }
            self.caps_only &= !full;
            self.preparation_changed |= lifted;
            if full
                && let Some((tile, start, end)) = self.bench.take_flight()
            {
                self.flight = Some(FlightAnim {
                    tile,
                    start,
                    end,
                    elapsed: 0.0,
                });
            }
            changed = true;
        }
        if self.bench.pattern_moving {
            self.caps_only &= self.pattern_patch.is_some();
            self.bench.tick_pattern_tray(dt);
            // A new preview is composed only by a full repaint.
            self.caps_only &= !self.bench.typeset.as_ref().is_some_and(|d| d.dirty);
            changed = true;
        }
        if self.bench.spray_active() {
            if self.bench.advance_spray(dt) {
                self.bench.sync_station_face();
                changed = true;
            }
        }
        if self.bench.dyeing() && self.bench.lettering.dirty {
            self.bench.flush_dye();
            changed = true;
        } else if self.engraving() && self.bench.lettering.dirty {
            self.preview_timer += dt;
            if self.preview_timer >= 0.032 {
                self.preview_timer = 0.0;
                let mut l = std::mem::take(&mut self.bench.lettering);
                lettering::request(&mut l, &mut self.bench, "preview");
                self.bench.lettering = l;
                changed = true;
            }
        } else {
            self.preview_timer = 0.0;
        }
        changed |= self.tick_flip(dt);
        if changed {
            self.settings_base = None;
        }
        changed
    }

    fn layer_rows_capacity(&self) -> usize {
        let station = self.bench.station_rect_public();
        let console_y = station.y + station.h + 14.0;
        let console_h = (self.height - console_y - 20.0).max(80.0);
        (((console_h - 121.0) / 30.0).floor() as i32).max(1) as usize
    }

    fn reveal_selected_layer(&mut self) {
        let rows = self.layer_rows_capacity();
        let len = self.bench.layers.len();
        if len <= rows {
            self.layer_first = 0;
            return;
        }
        if let Some(sel) = self.bench.layer_index {
            let min_first = len.saturating_sub(sel + rows);
            let max_first = (len - rows).min(len - 1 - sel);
            self.layer_first = self.layer_first.clamp(min_first, max_first);
        } else {
            self.layer_first = self.layer_first.min(len - rows);
        }
    }

    // --- Input Event Handling ---

    pub fn on_pointer(
        &mut self,
        kind: PointerAction,
        x: f32,
        y: f32,
        shift: bool,
        ctrl: bool,
    ) -> bool {
        if matches!(kind, PointerAction::PrimaryDown | PointerAction::SecondaryDown)
            && !self.settings_open
        {
            self.begin_edit();
        }
        let dye_drag = self.bench.dyeing() && self.active_drag.is_some();
        let changed = self.pointer_event(kind, x, y, shift, ctrl);
        // Sample a continuous palette drag once per frame. Apply a click and
        // the final position before closing the gesture's undo entry.
        if self.bench.dyeing() && kind != PointerAction::Motion {
            let dirty = self.bench.lettering.dirty;
            self.bench.flush_dye();
            if (dirty || dye_drag) && self.active_drag.is_none() {
                self.bench.sync_layers();
            }
        }
        if kind == PointerAction::PrimaryDown && self.bench.pattern_dragging() {
            self.bench.mark_tray_drag();
        }
        if matches!(kind, PointerAction::PrimaryUp | PointerAction::SecondaryDown | PointerAction::Cancel) {
            let buttons = self.bench.history_buttons();
            self.bench.end_edit(false);
            if buttons != self.bench.history_buttons() {
                self.caps_only = false;
                return true;
            }
        }
        changed
    }

    fn pointer_event(
        &mut self,
        kind: PointerAction,
        x: f32,
        y: f32,
        shift: bool,
        ctrl: bool,
    ) -> bool {
        self.caps_only = false;
        self.cursor = (x, y);
        self.cursor_inside = x >= 0.0 && y >= 0.0 && x < self.width && y < self.height;

        if self.line_select.is_some() && let Some(changed) = self.line_pointer(kind) {
            return changed;
        }

        if self.fonts.menu.is_some() {
            self.primary_down_at = None;
            return self.font_pointer(kind, x, y);
        }

        if self.settings_open && kind == PointerAction::SecondaryDown {
            return self.settings.device_menu.take().is_some();
        }
        if !self.settings_open && self.bench.modal_public() == Modal::Hidden
            && !self.layout_menu_open && !self.material_menu_open && self.active_drag.is_none()
            // Ctrl and Shift still pick caps that lie under the guide.
            && !(kind == PointerAction::PrimaryDown && (shift || ctrl))
            && self.typeset_pointer(kind, (x, y))
        {
            return true;
        }

        // Right-click while holding a tool returns the tool at the window boundary.
        if (self.returning_tool || self.bench.held_tool().is_some())
            && !self.settings_open
            && self.bench.modal_public() == Modal::Hidden
        {
            match kind {
                PointerAction::SecondaryDown => {
                    self.returning_tool = true;
                    self.bench.pointer(PointerAction::SecondaryDown, -1.0, -1.0, false, false);
                    self.finish_bench();
                    return true;
                }
                PointerAction::SecondaryUp if self.returning_tool => {
                    self.returning_tool = false;
                    self.bench.pointer(PointerAction::SecondaryUp, -1.0, -1.0, false, false);
                    self.finish_bench();
                    return true;
                }
                PointerAction::Cancel if self.returning_tool => {
                    self.returning_tool = false;
                    self.bench.pointer(PointerAction::Cancel, -1.0, -1.0, false, false);
                    self.finish_bench();
                    return true;
                }
                _ => {}
            }
        }

        // Handle active widget drags.
        if let Some(drag) = self.active_drag.clone() {
            match kind {
                PointerAction::Motion => {
                    match drag {
                        ActiveDrag::Eraser => return false, // cursor-only repaint
                        ActiveDrag::ColorField(rect, hue) => self.pick_ink(rect, hue, x, y),
                        ActiveDrag::Tray { x: lx, y: ly } => {
                            self.bench.pan_tray(x - lx, y - ly);
                            self.active_drag = Some(ActiveDrag::Tray { x, y });
                        }
                        ActiveDrag::Board {
                            x: last_x,
                            y: last_y,
                        } => {
                            self.bench.pan_by(x - last_x, y - last_y);
                            self.active_drag = Some(ActiveDrag::Board { x, y });
                        }
                        ActiveDrag::Dial {
                            target,
                            origin,
                            start_x,
                            start_y,
                            min,
                            max,
                        } => {
                            let delta = ((x - start_x) + (start_y - y)) / 145.0 * (max - min);
                            self.apply_dial(target, (origin + delta).clamp(min, max));
                        }
                        ActiveDrag::Slider {
                            target,
                            track_x,
                            track_w,
                            min,
                            max,
                        } => {
                            let frac = ((x - track_x) / track_w.max(1.0)).clamp(0.0, 1.0);
                            let val = ((min + (max - min) * frac) * 100.0).round() / 100.0;
                            self.apply_slider(&target, val);
                        }
                        ActiveDrag::Layer {
                            list_rect,
                            start,
                            ..
                        } => {
                            let target = self.layer_target_at(list_rect, y);
                            self.active_drag = Some(ActiveDrag::Layer {
                                list_rect,
                                start,
                                target,
                            });
                        }
                    }
                    return true;
                }
                PointerAction::PrimaryDown if self.eraser_active() => {
                    if let Some(hit) = self.widgets.iter().rev().find(|w| w.rect.contains(x, y))
                        && let WidgetKind::Click { op: op @ (ClickOp::Undo | ClickOp::Redo), available: true } = &hit.kind
                    {
                        self.execute_click(op.clone());
                        return true;
                    }
                    // After a click pickup, the next click belongs to the eraser, not the key.
                    if self.bench.erase_extra_at(x, y) {
                        self.finish_bench();
                    }
                    return true;
                }
                PointerAction::PrimaryUp => {
                    if let ActiveDrag::Eraser = drag {
                        // Only the initial press on the button starts a drag. A click picks it up.
                        if self.primary_down_at.take().is_none()
                            || self.eraser_button().contains(x, y)
                        {
                            return false;
                        }
                        self.active_drag = None;
                        if self.bench.erase_extra_at(x, y) {
                            self.finish_bench();
                        }
                        return true;
                    }
                    self.primary_down_at = None;
                    self.active_drag = None;
                    if let ActiveDrag::Tray { x: lx, y: ly } = drag {
                        self.bench.pan_tray(x - lx, y - ly);
                    }
                    if let ActiveDrag::Board {
                        x: last_x,
                        y: last_y,
                    } = drag
                    {
                        self.bench.pan_by(x - last_x, y - last_y);
                    }
                    if let ActiveDrag::Layer {
                        list_rect,
                        start,
                        target,
                    } = drag
                    {
                        if x >= list_rect.x && x <= list_rect.x + list_rect.w {
                            if !self.commit_lettering() {
                                return true;
                            }
                            self.bench.order_layer(start, target);
                            self.finish_bench();
                        }
                    }
                    return true;
                }
                PointerAction::SecondaryDown if self.eraser_active() => {
                    self.primary_down_at = None;
                    self.active_drag = None;
                    return true;
                }
                PointerAction::Cancel => {
                    self.primary_down_at = None;
                    self.active_drag = None;
                    return true;
                }
                _ => {}
            }
        }

        // Hit-test widgets top-down
        let had_focus = self.active_field.is_some();
        if self.active_field == Some(FieldId::SprayHex) && kind == PointerAction::PrimaryDown {
            self.commit_active_field();
        }
        if matches!(kind, PointerAction::PrimaryDown) {
            self.primary_down_at = Some((x, y));
            if let Some(hit) = self
                .widgets
                .iter()
                .rev()
                .find(|w| w.rect.contains(x, y))
                .cloned()
            {
                self.active_field = None;
                match hit.kind {
                    WidgetKind::ColorField(hue) => {
                        self.pick_ink(hit.rect, hue, x, y);
                        self.active_drag = Some(ActiveDrag::ColorField(hit.rect, hue));
                        return true;
                    }
                    WidgetKind::Click { op, available } => {
                        if available {
                            self.execute_click(op);
                        }
                        return true;
                    }
                    WidgetKind::ScrollStep {
                        click, available, ..
                    } => {
                        if available {
                            self.execute_click(click);
                        }
                        return true;
                    }
                    WidgetKind::Dial {
                        target,
                        value,
                        min,
                        max,
                        available,
                    } => {
                        if available {
                            self.active_drag = Some(ActiveDrag::Dial {
                                target,
                                origin: value,
                                start_x: x,
                                start_y: y,
                                min,
                                max,
                            });
                        }
                        return true;
                    }
                    WidgetKind::Slider {
                        target,
                        track_x,
                        track_w,
                        min,
                        max,
                        available,
                        ..
                    } => {
                        if available {
                            let frac = ((x - track_x) / track_w.max(1.0)).clamp(0.0, 1.0);
                            let val = ((min + (max - min) * frac) * 100.0).round() / 100.0;
                            self.apply_slider(&target, val);
                            self.active_drag = Some(ActiveDrag::Slider {
                                target,
                                track_x,
                                track_w,
                                min,
                                max,
                            });
                        }
                        return true;
                    }
                    WidgetKind::LayerList { list_rect, .. } => {
                        let start = self.layer_target_at(list_rect, y);
                        self.active_drag = Some(ActiveDrag::Layer {
                            list_rect,
                            start,
                            target: start,
                        });
                        return true;
                    }
                    WidgetKind::SettingsScrollArea { .. } => return true,
                }
            }
            self.active_field = None;
        }

        if matches!(kind, PointerAction::PrimaryUp | PointerAction::Cancel) {
            self.primary_down_at = None;
        }

        // Block underlying canvas when an overlay modal/menu/drawer is open
        if self.settings_open
            || self.bench.modal_public() != Modal::Hidden
            || self.layout_menu_open
            || self.material_menu_open
        {
            return matches!(
                kind,
                PointerAction::PrimaryDown | PointerAction::SecondaryDown
            );
        }

        // Delegate to underlying keycap canvas
        if kind == PointerAction::PrimaryDown && self.bench.can_pan_tray(x, y) {
            self.active_drag = Some(ActiveDrag::Tray { x, y });
            return had_focus;
        }
        if kind == PointerAction::PrimaryDown && self.bench.can_pan(x, y) {
            self.active_drag = Some(ActiveDrag::Board { x, y });
            return had_focus;
        }
        let mut l = std::mem::take(&mut self.bench.lettering);
        let (allow, need_sync) = lettering::before_pointer(&mut l, &mut self.bench, kind, x, y);
        self.bench.lettering = l;
        if need_sync {
            self.finish_bench();
        }
        if !allow {
            return true;
        }

        let returning = kind == PointerAction::SecondaryDown && !need_sync && self.flight.is_none();
        let held = self.bench.floating.is_some();
        let occupied = self.bench.at_station;
        let tray_count = self.bench.preparation_count();
        let from_board = self.bench.lifting_from_board();
        let from_tray = self.bench.lifting_from_tray();
        let previous_tab = self.bench.tab_public();
        let redraw = self.bench.pointer(kind, x, y, shift, ctrl);
        if redraw {
            if kind == PointerAction::Motion && self.bench.pattern_dragging() {
                self.bench.sync_pattern_tray();
                self.caps_only = !need_sync;
            } else {
                let same_tab = previous_tab == self.bench.tab_public();
                let painted = same_tab && !from_tray && self.bench.update_painted();
                if !painted {
                    self.finish_bench();
                }
                if returning && self.flight.is_some() {
                    self.station_cleared = occupied && self.bench.pattern_count == 0;
                    self.preparation_changed |= self.bench.preparation_count() != tray_count;
                    self.caps_only = held || self.preparation_changed || self.station_cleared;
                } else if kind == PointerAction::Motion
                    && !need_sync
                    && from_tray
                    && same_tab
                    && self.bench.floating.is_some()
                {
                    self.preparation_changed = true;
                    self.board_changed |= self.bench.update_painted();
                    self.caps_only = true;
                } else if kind == PointerAction::Motion
                    && !need_sync
                    && self.bench.tab_public() == Tab::Layout
                    && self.plate.is_some()
                    && self.bench.keyboard_active
                    && (painted || (from_board && self.bench.floating.is_some()))
                {
                    // Keep this pending through any further coalesced mouse moves.
                    self.board_changed = true;
                    self.caps_only = true;
                }
            }
            true
        } else {
            self.bench.update_float();
            // A candidate press has no visual change until the drag threshold.
            if kind == PointerAction::PrimaryDown
                && !had_focus
                && !need_sync
                && self.bench.pickup_pending()
            {
                return false;
            }
            if kind == PointerAction::SecondaryUp && !need_sync {
                return false;
            }
            self.caps_only = !need_sync && kind == PointerAction::Motion;
            if self.bench.floating.is_some() || kind != PointerAction::Motion {
                return true;
            }
            // Repaint once when the pointer crosses into or out of a control,
            // so its paper tab lifts or settles; plain motion stays free.
            let hover = self
                .widgets
                .iter()
                .rev()
                .find(|w| {
                    w.rect.contains(x, y)
                        && matches!(
                            w.kind,
                            WidgetKind::Click { available: true, .. }
                                | WidgetKind::ScrollStep { available: true, .. }
                                | WidgetKind::Dial { available: true, .. }
                        )
                })
                .map(|w| w.rect);
            if hover != self.hover_rect {
                self.hover_rect = hover;
                self.caps_only = false;
                return true;
            }
            false
        }
    }

    pub fn on_scroll(&mut self, dy: f32, x: f32, y: f32) -> bool {
        if self.line_select.is_some() && !self.bench.station_rect_public().contains(x, y) {
            return false;
        }
        if let Some(menu) = &mut self.fonts.menu {
            return menu.scroll(dy, x, y);
        }
        if self.active_drag.is_some() {
            return false;
        }
        if !self.settings_open && self.widgets.iter().any(|w| w.rect.contains(x, y)
            && matches!(w.kind, WidgetKind::Slider { .. } | WidgetKind::Dial { .. } | WidgetKind::ScrollStep { .. }))
        {
            return self.edit(false, |v| v.scroll_event(dy, x, y));
        }
        self.scroll_event(dy, x, y)
    }

    fn scroll_event(&mut self, dy: f32, x: f32, y: f32) -> bool {
        if self.layout_menu_open {
            self.device_offset = self.device_offset.saturating_add_signed(if dy > 0. {-1} else {1});
            return true;
        }
        if self.settings_open && self.settings.device_menu.take().is_some() {
            return true;
        }
        if let Some(hit) = self
            .widgets
            .iter()
            .rev()
            .find(|w| {
                if self.settings_open {
                    // The drawer owns the wheel even over a slider. Only a click
                    // or drag should change a saved scale while browsing.
                    matches!(w.kind, WidgetKind::SettingsScrollArea { .. })
                        && self.settings_panel().contains(x, y)
                } else {
                    w.rect.contains(x, y)
                }
            })
            .cloned()
        {
            match hit.kind {
                WidgetKind::Dial {
                    target,
                    value,
                    min,
                    max,
                    available,
                } if available => {
                    let step = if dy > 0.0 { 1.0 } else { -1.0 };
                    self.apply_dial(target, (value + step).clamp(min, max));
                    return true;
                }
                WidgetKind::Slider {
                    target,
                    value,
                    min,
                    max,
                    available,
                    ..
                } if available => {
                    let step = if dy > 0.0 { 0.01 } else { -0.01 };
                    let next = (((value + step) * 100.0).round() / 100.0).clamp(min, max);
                    self.apply_slider(&target, next);
                    return true;
                }
                WidgetKind::ScrollStep {
                    op_up,
                    op_down,
                    available,
                    ..
                } if available => {
                    self.execute_click(if dy > 0.0 { op_up } else { op_down });
                    return true;
                }
                WidgetKind::LayerList { rows, .. } => {
                    let max_first = self.bench.layers.len().saturating_sub(rows);
                    let next = if dy < 0.0 {
                        (self.layer_first + 1).min(max_first)
                    } else {
                        self.layer_first.saturating_sub(1)
                    };
                    self.layer_first = next;
                    return true;
                }
                WidgetKind::SettingsScrollArea { max_scroll } => {
                    self.settings.scroll_y =
                        (self.settings.scroll_y - dy * 0.65).clamp(0.0, max_scroll);
                    return true;
                }
                _ => {}
            }
        }
        if self.settings_open
            || self.bench.modal_public() != Modal::Hidden
            || self.layout_menu_open
            || self.material_menu_open
        {
            return false;
        }
        if self.bench.station_rect_public().contains(x, y) {
            return self.primary_down_at.is_none() && self.bench.zoom_station(dy / 28., x, y);
        }
        if self.bench.tab_public() == Tab::Layout {
            self.bench.scroll(dy, x, y);
            return self.bench.board_animating();
        }
        self.bench.scroll_page(dy, x, y)
    }

    // This can land a long cap that was still on its way to the tray.
    fn begin_edit(&mut self) -> bool {
        let page = self.page;
        let started = self.bench.begin_edit();
        self.track_page();
        if self.page != page {
            // The old console is still on screen. Its controls are gone.
            let (left, right) = self.console_columns();
            self.widgets.retain(|w| {
                let (x, y) = (w.rect.x + w.rect.w * 0.5, w.rect.y + w.rect.h * 0.5);
                !left.contains(x, y) && !right.contains(x, y)
            });
        }
        started
    }

    pub(crate) fn edit<T>(&mut self, typing: bool, f: impl FnOnce(&mut Self) -> T) -> T {
        let started = self.begin_edit();
        let result = f(self);
        if self.bench.dyeing() && self.bench.lettering.dirty {
            self.bench.flush_dye();
            self.bench.sync_layers();
        }
        if started {
            self.bench.end_edit(typing);
        }
        result
    }

    pub fn on_char(&mut self, ch: char) -> bool {
        let Some(field) = self.active_field else {
            return false;
        };
        if field == FieldId::BatchText && ch == '\r' {
            self.push_char_to_field(field, '\n');
            return true;
        }
        if ch == '\r' || ch == '\n' {
            self.edit(false, Self::commit_active_field);
            return true;
        }
        if ch == '\u{8}' {
            self.edit(true, |v| v.backspace_field(field));
            return true;
        }
        if ch.is_control() {
            return false;
        }
        self.edit(true, |v| v.push_char_to_field(field, ch));
        true
    }

    pub fn on_paste(&mut self, text: &str) -> bool {
        let Some(field) = self.active_field else {
            return false;
        };
        if field == FieldId::BatchText {
            for ch in text.chars().filter(|c| !c.is_control() || *c == '\n') {
                self.push_char_to_field(field, ch);
            }
            return true;
        }
        let cleaned: String = text.chars().filter(|c| !c.is_control()).collect();
        if cleaned.is_empty() {
            return false;
        }
        self.edit(false, |v| {
            for ch in cleaned.chars() {
                v.push_char_to_field(field, ch);
            }
        });
        true
    }

    pub fn on_key(&mut self, key_text: &str) -> bool {
        self.edit(false, |v| v.key_event(key_text))
    }

    fn key_event(&mut self, key_text: &str) -> bool {
        if self.line_select.is_some() {
            if key_text == "\u{1b}" {
                self.line_select = None;
                self.primary_down_at = None;
                return true;
            }
            return false;
        }
        if self.fonts.menu.is_some() {
            return self.font_key(key_text);
        }
        if key_text == "\u{1b}" {
            if self.eraser_active() {
                self.active_drag = None;
                self.primary_down_at = None;
                return true;
            }
            if self.active_field.take().is_some() {
                return true;
            }
            if self.layout_menu_open || self.material_menu_open {
                self.layout_menu_open = false;
                self.material_menu_open = false;
                return true;
            }
            if self.settings_open {
                if self.settings.device_menu.take().is_some() {
                    return true;
                }
                self.close_settings();
                return true;
            }
            // A cap in hand or an open dialog is put away before the draft.
            let busy = self.bench.holding_cap() || self.bench.modal_public() != Modal::Hidden;
            if let Some(draft) = self.bench.typeset.as_mut().filter(|_| !busy) {
                if draft.cancel_grab() {
                    self.primary_down_at = None;
                    return true;
                }
                if draft.unsaved() {
                    self.typeset_action(typeset::Action::Reset);
                    return true;
                }
            }
            if self.engraving()
                && self.bench.lettering.pending
                && self.bench.modal_public() == Modal::Hidden
            {
                let mut l = std::mem::take(&mut self.bench.lettering);
                lettering::request(&mut l, &mut self.bench, "cancel");
                self.bench.lettering = l;
                self.finish_bench();
                return true;
            }
            match self.bench.shortcut("\u{1b}") {
                Shortcut::Ignored => return false,
                Shortcut::Close => {
                    self.quit_requested = true;
                    return true;
                }
                Shortcut::Handled => {
                    self.finish_bench();
                    return true;
                }
            }
        }

        if self.settings_open {
            return false;
        }

        if self.active_field.is_some() {
            return false;
        }

        if self.engraving()
            && !self.bench.lettering.editing_layer
            && self.bench.modal_public() == Modal::Hidden
        {
            let delta = match key_text {
                "\u{f700}" | "w" | "W" => Some((0.0, -2.0)),
                "\u{f701}" | "s" | "S" => Some((0.0, 2.0)),
                "\u{f702}" | "a" | "A" => Some((-2.0, 0.0)),
                "\u{f703}" | "d" | "D" => Some((2.0, 0.0)),
                _ => None,
            };
            if let Some((dx, dy)) = delta {
                self.bench.lettering.move_by(dx, dy);
                return true;
            }
        }

        match self.bench.shortcut(key_text) {
            Shortcut::Ignored => false,
            Shortcut::Close => {
                self.quit_requested = true;
                true
            }
            Shortcut::Handled => {
                self.finish_bench();
                true
            }
        }
    }

    fn push_char_to_field(&mut self, field: FieldId, ch: char) {
        match field {
            FieldId::BatchText => {
                if let Some(draft) = &mut self.bench.typeset {
                    draft.text.push(ch);
                    draft.dirty = true;
                }
            }
            FieldId::LetteringTokens => {
                self.bench.lettering.tokens.push(ch);
                self.bench.lettering.edit();
            }
            FieldId::LetteringPrimary => {
                if self.bench.lettering.primary.len() < 9 {
                    self.bench.lettering.primary.push(ch);
                    self.bench.lettering.edit();
                }
            }
            FieldId::LetteringSecondary => {
                if self.bench.lettering.secondary.len() < 9 {
                    self.bench.lettering.secondary.push(ch);
                    if self.bench.lettering.mix == 0.
                        && parse_hex_color(&self.bench.lettering.secondary, 255).is_some()
                    {
                        self.bench.lettering.mix = 0.5;
                    }
                    self.bench.lettering.edit();
                }
            }
            FieldId::SprayHex => {
                let cur = &mut self.bench.body_color;
                // Validate a complete value on commit. Resyncing after the first
                // digit used to overwrite a partially typed hexadecimal color.
                if cur.len() < 9 && (ch.is_ascii_hexdigit() || (ch == '#' && cur.is_empty())) {
                    cur.push(ch);
                }
            }
            FieldId::PresetName => {
                if self.preset_name.chars().count() < 40 {
                    self.preset_name.push(ch);
                }
            }
        }
    }

    fn backspace_field(&mut self, field: FieldId) {
        match field {
            FieldId::BatchText => {
                if let Some(draft) = &mut self.bench.typeset {
                    draft.text.pop();
                    draft.dirty = true;
                }
            }
            FieldId::LetteringTokens => {
                self.bench.lettering.tokens.pop();
                self.bench.lettering.edit();
            }
            FieldId::LetteringPrimary => {
                self.bench.lettering.primary.pop();
                self.bench.lettering.edit();
            }
            FieldId::LetteringSecondary => {
                self.bench.lettering.secondary.pop();
                self.bench.lettering.edit();
            }
            FieldId::SprayHex => {
                self.bench.body_color.pop();
            }
            FieldId::PresetName => {
                self.preset_name.pop();
            }
        }
    }

    fn commit_active_field(&mut self) {
        let Some(field) = self.active_field.take() else {
            return;
        };
        match field {
            FieldId::SprayHex => {
                let val = self.bench.body_color.clone();
                self.bench.text_action(BenchTextAction::BodyColor, &val);
                self.finish_bench();
            }
            FieldId::PresetName => {
                let name = self.preset_name.clone();
                self.bench
                    .save_preset(&name, self.preset_mouse, self.preset_gamepad);
                self.finish_bench();
            }
            _ => {}
        }
    }

    fn layer_target_at(&self, list_rect: Rect, y: f32) -> i32 {
        let len = self.bench.layers.len() as i32;
        if len <= 0 {
            return 0;
        }
        let row = ((y - list_rect.y) / 30.0).floor() as i32;
        (len - 1 - self.layer_first as i32 - row).clamp(0, len - 1)
    }

    fn commit_lettering(&mut self) -> bool {
        self.commit_with_font(None)
    }

    fn commit_with_font(&mut self, font: Option<usize>) -> bool {
        if let Some(draft) = &mut self.bench.typeset {
            if let Some(index) = font {
                draft.font = Some(index);
                draft.dirty = true;
            }
            return true;
        }
        let mut l = std::mem::take(&mut self.bench.lettering);
        let ok = lettering::commit(&mut l, &mut self.bench, font);
        self.bench.lettering = l;
        ok
    }

    fn apply_dial(&mut self, target: DialTarget, value: f32) {
        match target {
            DialTarget::TypeZoom
            | DialTarget::TypeTurn
            | DialTarget::Tracking
            | DialTarget::Leading => {
                if let Some(draft) = &mut self.bench.typeset {
                    match target {
                        DialTarget::TypeZoom => draft.zoom = value.round(),
                        DialTarget::TypeTurn => draft.turn = value.round(),
                        DialTarget::Tracking => draft.tracking = value.round(),
                        _ => draft.leading = value.round(),
                    }
                    draft.dirty = true;
                }
            }
            DialTarget::LetteringSize => {
                self.bench.lettering.font_size = value.round() as i32;
                self.bench.lettering.edit();
            }
            DialTarget::LetteringAngle => {
                self.bench.lettering.rotation = value.round() as i32;
                self.bench.lettering.edit();
            }
            DialTarget::GroupAngle => {
                self.bench.lettering.group_rotation = value.round() as i32;
                self.bench.lettering.edit();
            }
            DialTarget::LetteringGradient => {
                self.bench.lettering.gradient_angle = value.round() as i32;
                self.bench.lettering.edit();
            }
            DialTarget::PatternScale => {
                self.bench.adjust(Adjustment::Scale, value / 100.0);
                self.finish_bench();
            }
            DialTarget::PatternAngle => {
                self.bench.adjust(Adjustment::Rotation, value.round());
                self.finish_bench();
            }
            DialTarget::SprayRadius => {
                self.bench.adjust(Adjustment::SprayRadius, value.round());
                self.finish_bench();
            }
            DialTarget::SprayFeather => {
                self.bench
                    .adjust(Adjustment::SpraySoftness, value.round() / 100.0);
                self.finish_bench();
            }
        }
    }

    fn apply_slider(&mut self, target: &SliderTarget, value: f32) {
        match target {
            SliderTarget::LetteringChannel(ch) => {
                match ch {
                    0 => self.bench.lettering.mix = value,
                    1 => self.bench.lettering.saturation = value,
                    _ => self.bench.lettering.opacity = value,
                }
                self.bench.lettering.edit();
            }
            SliderTarget::PatternOpacity => {
                self.bench.adjust(Adjustment::Opacity, value);
                self.finish_bench();
            }
            SliderTarget::SprayChannel(ch) => {
                let adj = match ch {
                    0 => Adjustment::SprayFlow,
                    1 => Adjustment::SpraySaturation,
                    _ => Adjustment::SprayOpacity,
                };
                self.bench.adjust(adj, value);
                self.finish_bench();
            }
            SliderTarget::Setting(key) => {
                self.settings.change_scale(key, value);
            }
        }
    }

    fn execute_click(&mut self, op: ClickOp) {
        match op {
            ClickOp::Typeset(action) => self.typeset_action(action),
            ClickOp::Noop => {}
            ClickOp::LineSelect => {
                if self.bench.holding_cap() || self.flight.is_some() || !self.commit_lettering() {
                    return;
                }
                self.bench.cancel_waiting_key();
                // Stop any remaining wheel interpolation at the visible position.
                if self.bench.board_animating() {
                    self.bench.pan_by(0., 0.);
                }
                self.finish_bench();
                self.primary_down_at = None;
                self.line_select = Some(Default::default());
            }
            ClickOp::Undo | ClickOp::Redo => {
                self.flight = None;
                self.bench.drop_typeset();
                self.page = None;
                self.bench.step_history(matches!(op, ClickOp::Redo));
                if self.bench.held_tool().is_some() || self.bench.holding_cap() {
                    self.active_drag = None;
                }
                self.finish_bench();
            }
            ClickOp::PickEraser => {
                if self.bench.floating.is_some() || self.flight.is_some() {
                    return;
                }
                if self.bench.cancel_waiting_key() {
                    self.finish_bench();
                }
                self.active_drag = Some(ActiveDrag::Eraser);
            }
            ClickOp::Tab(tab) => {
                self.layout_menu_open = false;
                self.material_menu_open = false;
                self.bench.tab_changed(tab);
                self.finish_bench();
            }
            ClickOp::OpenSettings => self.open_settings(),
            ClickOp::CloseSettings => self.close_settings(),
            ClickOp::Action(action) => {
                if matches!(action, BenchAction::CopyStyle | BenchAction::DeleteStyle | BenchAction::Collect) {
                    self.bench.remember_custom_styles();
                }
                if matches!(
                    action,
                    BenchAction::Collect
                        | BenchAction::ReturnStation
                        | BenchAction::Save
                        | BenchAction::AddText
                        | BenchAction::LayerUp
                        | BenchAction::LayerDown
                        | BenchAction::LayerDelete
                        | BenchAction::ImportFont
                ) {
                    if !self.commit_lettering() {
                        return;
                    }
                }
                if matches!(
                    action,
                    BenchAction::AddText
                        | BenchAction::LayerUp
                        | BenchAction::LayerDown
                        | BenchAction::LayerDelete
                ) {
                    self.bench.lettering.reset();
                }
                match action {
                    BenchAction::Import | BenchAction::ImportFont => {
                        self.pending_import = Some(action);
                    }
                    BenchAction::PresetDialog => {
                        self.preset_name.clear();
                        self.preset_mouse = false;
                        self.preset_gamepad = false;
                        self.bench.action(action);
                        self.active_field = Some(FieldId::PresetName);
                    }
                    _ => self.bench.action(action),
                }
                self.finish_bench();
            }
            ClickOp::IndexAction(action, idx) => {
                if action == BenchIndexAction::Layer {
                    self.bench.lettering.reset();
                }
                self.bench.index_action(action, idx);
                self.finish_bench();
            }
            ClickOp::SetFlat(flat) => {
                self.bench.set_cap_flat(flat);
                self.finish_bench();
            }
            ClickOp::SwitchTool(tool) | ClickOp::PickTool(tool) => {
                if !self.commit_lettering() {
                    return;
                }
                if matches!(op, ClickOp::PickTool(_)) && self.bench.held_tool().is_none() {
                    self.bench.pick_tool(tool);
                } else {
                    self.bench.change_workbench_tool(tool);
                }
                self.finish_bench();
            }
            ClickOp::ToggleLayoutMenu => {
                self.layout_menu_open = !self.layout_menu_open;
                self.device_page = DevicePage::Devices;
                self.device_offset = self.bench.layout_index.saturating_sub(4);
                self.material_menu_open = false;
            }
            ClickOp::DevicePage(page) => {
                self.device_page = page;
                self.device_offset = 0;
            }
            ClickOp::DeviceScroll(step) => self.device_offset = self.device_offset.saturating_add_signed(step),
            ClickOp::AddDevice(device) => {
                self.bench.add_device(device);
                self.layout_menu_open = false;
                self.finish_bench();
            }
            ClickOp::RemoveDevice(i) => {
                self.bench.remove_device(i);
                self.finish_bench();
            }
            ClickOp::MoveDevice(i,delta) => {
                self.bench.move_device(i,delta);
                self.finish_bench();
            }
            ClickOp::DeviceTemplate(index,base) => {
                self.bench.choose_template(index,base);
                self.layout_menu_open = false;
                self.finish_bench();
            }
            ClickOp::SelectLayout(idx) => {
                self.layout_menu_open = false;
                self.bench.layout_changed(idx);
                self.finish_bench();
            }
            ClickOp::SetRandomMode(mode) => self.bench.change_random_mode(mode),
            ClickOp::ToggleMaterialMenu => {
                self.material_menu_open = !self.material_menu_open;
                self.layout_menu_open = false;
            }
            ClickOp::SelectMaterialFilter(idx) => {
                self.material_menu_open = false;
                self.bench.index_action(BenchIndexAction::Filter, idx);
                self.finish_bench();
            }
            ClickOp::CloseMenus => {
                self.layout_menu_open = false;
                self.material_menu_open = false;
            }
            ClickOp::OpenFonts(rect) => self.open_fonts(rect),
            ClickOp::StepPattern(delta) => {
                let len = self.bench.patterns.len();
                let current = self.bench.pattern_index.map_or(-1, |i| i as i32);
                if len > 0 {
                    self.bench.index_action(BenchIndexAction::Pattern, step_index(current, delta, len));
                    self.finish_bench();
                }
            }
            ClickOp::FocusField(field) => {
                self.active_field = Some(field);
            }
            ClickOp::Swatch(hex) => self.apply_ink(hex),
            ClickOp::TextStop(secondary) => {
                self.secondary_ink = secondary;
            }
            ClickOp::EnterArrange => {
                if !self.commit_lettering() {
                    return;
                }
                let l = &mut self.bench.lettering;
                l.group = 0;
                l.offset_x = 0.;
                l.offset_y = 0.;
                l.editing_layer = false;
                l.edit();
            }
            ClickOp::AppendToken(tok) => {
                if !self.bench.lettering.tokens.is_empty() {
                    self.bench.lettering.tokens.push(' ');
                }
                self.bench.lettering.tokens.push_str(tok);
                self.bench.lettering.edit();
            }
            ClickOp::ToggleHollow => {
                self.bench.lettering.hollow = !self.bench.lettering.hollow;
                self.bench.lettering.edit();
            }
            ClickOp::SetArrangement(mode) => {
                let l = &mut self.bench.lettering;
                if l.editing_layer {
                    l.editing_layer = false;
                    l.group = 0;
                    l.font_size = l.font_size.min(14);
                    l.group_rotation = 0;
                }
                l.arrangement = mode;
                self.bench.lettering.edit();
            }
            ClickOp::CenterArrange => {
                self.bench.lettering.offset_x = 0.0;
                self.bench.lettering.offset_y = 0.0;
                self.bench.lettering.edit();
            }
            ClickOp::NudgeArrange(dx, dy) => {
                self.bench.lettering.move_by(dx, dy);
            }
            ClickOp::CommitArrange => {
                if self.commit_lettering() {
                    self.finish_bench();
                }
            }
            ClickOp::RestoreLettering => {
                let mut l = std::mem::take(&mut self.bench.lettering);
                lettering::request(&mut l, &mut self.bench, "cancel");
                self.bench.lettering = l;
            }
            ClickOp::EditGradientStop(end) => {
                self.bench.choose_gradient_stop(end);
                self.finish_bench();
            }
            ClickOp::TogglePresetMouse => {
                if self.bench.keyboard_active {
                    self.preset_mouse = !self.preset_mouse;
                }
            }
            ClickOp::TogglePresetGamepad => {
                if self.bench.keyboard_active {
                    self.preset_gamepad = !self.preset_gamepad;
                }
            }
            ClickOp::ConfirmSavePreset => {
                let name = self.preset_name.clone();
                self.bench
                    .save_preset(&name, self.preset_mouse, self.preset_gamepad);
                self.finish_bench();
            }
            ClickOp::DeviceMenu(key) => self.settings.device_menu = key,
            ClickOp::SettingChoice(key, val) => {
                self.settings.device_menu = None;
                self.settings.change_value(&key, &val);
            }
        }
    }

    // --- Rendering & Immediate-Mode Widget Layout ---

    fn draw_station_actions(&mut self, p: &mut PaintSurface<'_>, r: Rect) {
        let en = self.settings.english;
        let n = self.bench.pattern_selection;
        let label = if en && r.w < 320. {
            format!("{n} / {}", self.bench.pattern_count)
        } else if en {
            format!("{n} / {} selected", self.bench.pattern_count)
        } else {
            format!("已选 {n} / {} 颗", self.bench.pattern_count)
        };
        let y = r.y - 27.;
        let right = r.x + r.w;
        p.draw_text(
            Rect::new(r.x, y, r.w - 158., 24.),
            &label,
            11.5,
            false,
            p.colors.secondary,
            Align::End,
            Align::Center,
            false,
        );
        self.draw_button(
            p,
            Rect::new(right - 147., y, 88., 24.),
            tr(en, "收进自定义", "Save cap"),
            None,
            false,
            self.bench.at_station,
            false,
            false,
            false,
            ClickOp::Action(BenchAction::Collect),
        );
        self.draw_button(
            p,
            Rect::new(right - 54., y, 54., 24.),
            tr(en, "归位", "Return"),
            None,
            false,
            n > 0 && self.bench.held_tool().is_none(),
            false,
            false,
            false,
            ClickOp::Action(BenchAction::ReturnStation),
        );
    }

    fn moving_caps(&self) -> impl Iterator<Item = &CapTile> {
        self.flight
            .iter()
            .map(|fl| &fl.tile)
            .chain(self.bench.prepare_insert.iter())
            .chain(self.bench.floating.iter())
            .chain(self.bench.pattern_dragged.iter())
    }

    fn moving_bounds(&self) -> Option<Rect> {
        self.moving_caps()
            .filter_map(|c| clip_hit(cap_bounds(c), Rect::new(0., 0., self.width, self.height)))
            .reduce(Rect::union)
    }

    fn preparation_region(&self) -> Rect {
        // A hovering spacebar can lift above the box label into the header.
        let machine = self.bench.machine_rect_public();
        Rect::new(0., 0., machine.x + machine.w, 158.)
    }

    pub(crate) fn station_region(&self) -> Rect {
        let machine = self.bench.machine_rect_public();
        Rect::new(0., 164., machine.x + machine.w, self.height - 164.)
    }

    pub fn cap_region(&self) -> Option<Rect> {
        [
            self.cap_patch.as_ref().map(|(r, _)| *r),
            self.moving_bounds(),
            self.pattern_patch
                .as_ref()
                .map(|_| self.bench.station_rect_public()),
            self.board_changed.then(|| self.bench.board_rect_public()),
            self.preparation_changed.then(|| self.preparation_region()),
            self.station_cleared.then(|| self.station_region()),
        ]
        .into_iter()
        .flatten()
        .reduce(Rect::union)
    }

    fn draw_tray_caps(&self, p: &mut PaintSurface<'_>) {
        p.push_clip(self.bench.station_rect_public());
        for cap in &self.bench.pattern_caps {
            Self::draw_cap_face(p, cap);
        }
        self.draw_type_guide(p);
        p.pop_clip();
    }

    pub fn can_zoom_tray_in_place(&self, x: f32, y: f32) -> bool {
        self.pattern_patch.is_some()
            && self.bench.station_rect_public().contains(x, y)
            && self.bench.held_tool().is_none()
            && !self.settings_open
            && !self.layout_menu_open
            && !self.material_menu_open
            && self.fonts.menu.is_none()
            && self.bench.modal_public() == Modal::Hidden
    }

    pub fn only_caps_changed(&self) -> bool {
        self.caps_only
            && self.flip.is_none()
            && self.active_drag.is_none()
            && self.bench.held_tool().is_none()
            && !self.settings_open
            && !self.layout_menu_open
            && !self.material_menu_open
            && self.fonts.menu.is_none()
            && self.bench.modal_public() == Modal::Hidden
            && (self.pattern_patch.is_some()
                || (!self.bench.pattern_moving && self.bench.pattern_dragged.is_none()))
            && self.cap_region().is_some()
    }

    fn paint_caps(&mut self, runtime: &mut GdiRuntime, buffer: &mut Bitmap, scale: f32) -> bool {
        let Some(rect) = self.moving_bounds() else {
            return true;
        };
        self.cap_patch = Some((rect, FramePatch::capture(buffer, rect, scale)));
        let Ok(mut p) = PaintSurface::new(runtime, buffer, scale, self.settings.dark) else {
            return false;
        };
        for cap in self.moving_caps() {
            if cap.clip_bottom > 0. {
                p.push_clip(Rect::new(0., 0., self.width, cap.clip_bottom));
            }
            Self::draw_cap_face(&mut p, cap);
            if cap.clip_bottom > 0. {
                p.pop_clip();
            }
        }
        true
    }

    fn draw_placed_cap(&self, p: &mut PaintSurface<'_>, cap: &CapTile) {
        if cap.clip_bottom > 0.0 {
            p.push_clip(Rect::new(
                0.0,
                cap.clip_top,
                self.width,
                (cap.clip_bottom - cap.clip_top).max(1.0),
            ));
            Self::draw_cap_face(p, cap);
            p.pop_clip();
        } else {
            Self::draw_cap_face(p, cap);
        }
    }

    fn draw_prepare_lip(&self, p: &mut PaintSurface<'_>, machine: Rect) {
        // Cigarette-box raised front lip occluding upright long caps (TRAY_CUT = 138)
        let lip_x = machine.x + 12.0;
        let lip_w = machine.w - 24.0;
        p.fill_gradient_round_rect(
            Rect::new(lip_x + 1.0, 136.0, lip_w - 2.0, 3.0),
            0.0,
            180.0,
            0x00000000,
            with_alpha(p.colors.shadow, 0.19),
        );
        let lip = Rect::new(lip_x, 138.0, lip_w, 14.0);
        p.paper_sheet(lip, 4.0, p.colors.lip, 1.8);
    }

    pub fn render_caps(
        &mut self,
        runtime: &mut GdiRuntime,
        buffer: &mut Bitmap,
        scale: f32,
    ) -> bool {
        if let Some((_, previous)) = self.cap_patch.take() {
            previous.restore(buffer);
        }
        if std::mem::take(&mut self.station_cleared) {
            let Some(well) = self
                .housing
                .as_ref()
                .filter(|h| h.dark == self.settings.dark && h.scale == scale && h.english == self.settings.english)
                .and_then(|h| h.empty_station.as_ref())
                .filter(|well| well.tool == self.bench.tool_public() && !self.bench.at_station)
            else {
                return false;
            };
            well.pixels.restore(buffer);
            let area = self.station_region();
            self.widgets.retain(|w| !area.contains(w.rect.x, w.rect.y));
            self.widgets.extend_from_slice(&well.controls);
            self.spray_patch = None;
            self.pattern_patch = None;
        }
        if std::mem::take(&mut self.preparation_changed) {
            let Some(base) = self.housing.as_ref().filter(|h| {
                h.dark == self.settings.dark
                    && h.scale == scale
                    && h.pixels.width == buffer.width
                    && h.pixels.height == buffer.height
            }) else {
                return false;
            };
            let area = self.preparation_region();
            let pitch = buffer.width as usize;
            let width = ((area.w * scale).ceil() as usize).min(pitch);
            let rows = (area.h * scale).ceil() as usize;
            for (dst, src) in buffer
                .data
                .chunks_exact_mut(pitch)
                .zip(base.pixels.data.chunks_exact(pitch))
                .take(rows)
            {
                dst[..width].copy_from_slice(&src[..width]);
            }
            let Ok(mut p) = PaintSurface::new(runtime, buffer, scale, self.settings.dark) else {
                return false;
            };
            let machine = self.bench.machine_rect_public();
            let (_, caps) = self.bench.preparation_tiles();
            for cap in caps {
                self.draw_placed_cap(&mut p, cap);
            }
            self.draw_prepare_lip(&mut p, machine);
        }
        if std::mem::take(&mut self.board_changed)
            && !self.render_plate(runtime, buffer, scale, true)
        {
            return false;
        }
        if let Some(patch) = &self.pattern_patch {
            patch.restore(buffer);
            let Ok(mut p) = PaintSurface::new(runtime, buffer, scale, self.settings.dark) else {
                return false;
            };
            self.draw_tray_caps(&mut p);
        }
        self.paint_caps(runtime, buffer, scale)
    }

    fn control_hover(&self, rect: Rect) -> bool {
        // While a key is in the hand it owns the pointer, including over the tool rack.
        self.bench.floating.is_none()
            && self.bench.pattern_dragged.is_none()
            && !self.eraser_active()
            && !self.fonts_open()
            && rect.contains(self.cursor.0, self.cursor.1)
    }

    fn eraser_button(&self) -> Rect {
        let board = self.bench.board_rect_public();
        Rect::new(board.x + board.w - 74., TOOLBAR_Y, 74., 30.)
    }

    pub(crate) fn eraser_active(&self) -> bool {
        matches!(self.active_drag, Some(ActiveDrag::Eraser))
    }

    pub(crate) fn tool_cursor_active(&self) -> bool {
        (self.eraser_active() || self.bench.held_tool().is_some())
            && !self.settings_open
            && self.bench.modal_public() == Modal::Hidden
            && !self.layout_menu_open
            && !self.material_menu_open
            && self.fonts.menu.is_none()
    }

    fn cursor_rect(&self) -> Option<Rect> {
        if !self.cursor_inside || !self.tool_cursor_active() {
            return None;
        }
        let (x, y) = self.cursor;
        let rect = Rect::new(x - 8., y - 34., 51., 43.);
        if self.eraser_active() && let Some((_, target)) = self.bench.eraser_target(x, y) {
            return Some(rect.union(target));
        }
        Some(rect)
    }

    fn clear_cursor(&mut self, buffer: &mut Bitmap) {
        if let Some((_, previous)) = self.cursor_patch.take() {
            previous.restore(buffer);
        }
    }

    // Preserve just the pixels under the tool, after drawing the cap. The
    // cursor may cross the rim, leave the window, or sit over a moving key.
    fn paint_cursor(&mut self, runtime: &mut GdiRuntime, buffer: &mut Bitmap, scale: f32) -> bool {
        let Some(rect) = self.cursor_rect() else {
            return true;
        };
        self.cursor_patch = Some((rect, FramePatch::capture(buffer, rect, scale)));
        let Ok(mut p) = PaintSurface::new(runtime, buffer, scale, self.settings.dark) else {
            return false;
        };
        let (cx, cy) = self.cursor;
        if self.eraser_active() {
            if let Some((_, target)) = self.bench.eraser_target(cx, cy) {
                p.push_clip(self.bench.board_rect_public());
                p.fill_round_rect(target, 5., 0x60F26640);
                p.pop_clip();
            }
            p.draw_icon(Rect::new(cx - 6., cy - 28., 36., 36.), IconId::Eraser, None, 1.);
            return true;
        }
        p.paper_disc(cx, cy, 4.5, 0xE6FFFFFF, 1.0);
        p.paper_disc(cx, cy, 1.7, 0xFF2B3036, 0.0);
        let icon = self.bench.tool_public().artwork();
        p.draw_icon(Rect::new(cx + 3.0, cy - 31.0, 36.0, 36.0), icon, None, 1.0);
        true
    }

    fn spray_area(&self) -> Option<Rect> {
        if self.bench.held_tool() != Some(Tool::Color)
            || !self.bench.at_station
            || self.bench.board_animating()
            || self.bench.prepare_motion_active
            || self.bench.pattern_moving
            || self.flight.is_some()
            || self.bench.floating.is_some()
            || self.settings_open
            || self.layout_menu_open
            || self.material_menu_open
            || self.fonts.menu.is_some()
            || self.bench.modal_public() != Modal::Hidden
            || self.active_drag.is_some()
        {
            return None;
        }
        let r = self.bench.station_rect_public();
        Some(Rect::new(r.x - 4., r.y - 4., r.w + 8., r.h + 8.))
    }

    pub fn tool_region(&self) -> Option<Rect> {
        let station = if self.bench.spray_active() {
            self.spray_patch.as_ref()?;
            Some(self.spray_area()?)
        } else {
            None
        };
        [
            self.cursor_patch.as_ref().map(|(rect, _)| *rect),
            self.cursor_rect(),
            station,
        ]
        .into_iter()
        .flatten()
        .reduce(Rect::union)
    }

    pub fn render_tool(&mut self, runtime: &mut GdiRuntime, buffer: &mut Bitmap, scale: f32) -> bool {
        if self.tool_region().is_none() {
            return false;
        }
        self.clear_cursor(buffer);
        if self.bench.spray_active() {
            let Some(patch) = &self.spray_patch else {
                return false;
            };
            patch.restore(buffer);
            let Ok(mut p) = PaintSurface::new(runtime, buffer, scale, self.settings.dark) else {
                return false;
            };
            self.draw_tray_caps(&mut p);
        }
        self.paint_cursor(runtime, buffer, scale)
    }

    pub fn render_plate(
        &mut self,
        runtime: &mut GdiRuntime,
        buffer: &mut Bitmap,
        scale: f32,
        full: bool,
    ) -> bool {
        if self.bench.tab_public() != Tab::Layout {
            return false;
        }
        if !full {
            self.clear_cursor(buffer);
        }
        let board = self.bench.board_rect_public();
        if !self.bench.keyboard_active
            || !crate::plate::BoardLayer::render(
                &mut self.plate,
                runtime,
                buffer,
                scale,
                board,
                &self.bench.caps,
                full,
            )
        {
            return false;
        }
        if !full && let Some(target) = self.bench.binding_target() {
            let Ok(mut p) = PaintSurface::new(runtime, buffer, scale, self.settings.dark) else { return false };
            Self::mark_binding(&mut p, board, target);
        }
        full || self.paint_cursor(runtime, buffer, scale)
    }

    fn mark_binding(p: &mut PaintSurface<'_>, board: Rect, target: Rect) {
        p.push_clip(board);
        let arm = (target.w * 0.28).clamp(5., 12.);
        for side in [0., 1.] {
            for end in [0., 1.] {
                let x = target.x + side * (target.w - arm);
                let y = target.y + end * (target.h - arm);
                p.fill_rect(Rect::new(x, y + end * (arm - 2.5), arm, 2.5), 0xFFE36C2E);
                p.fill_rect(Rect::new(x + side * (arm - 2.5), y, 2.5, arm), 0xFFE36C2E);
            }
        }
        p.pop_clip();
    }

    /// Staggered slits in graphite paper, with a lit lower edge.
    fn draw_graphite(p: &mut PaintSurface<'_>, rect: Rect) {
        let inset = 16.0;
        let cut = 0xFF3C4046;
        let lip = 0xFF6D737A;
        let area = Rect::new(
            rect.x + inset,
            rect.y + inset,
            (rect.w - inset * 2.0).max(0.0),
            (rect.h - inset * 2.0).max(0.0),
        );
        if area.w < 4.0 || area.h < 4.0 {
            return;
        }
        let step = (area.w.min(area.h) * 0.5).clamp(12.0, 28.0);
        let d = (step * 0.15).clamp(2.6, 4.2);
        p.push_clip(area);
        let mut y = area.y + step * 0.4;
        let mut row = 0;
        while y < area.y + area.h {
            let mut x = area.x + step * if row % 2 == 1 { 0.9 } else { 0.4 };
            while x < area.x + area.w {
                let mark = |dx: f32, dy: f32| {
                    let (cx, cy) = (x + dx, y + dy);
                    [
                        (cx - d, cy + d * 0.7),
                        (cx + d * 0.88, cy - d * 0.8),
                        (cx + d, cy - d * 0.62),
                        (cx - d * 0.86, cy + d * 0.86),
                    ]
                };
                p.fill_polygon(&mark(0.45, 0.7), lip);
                p.fill_polygon(&mark(0.0, 0.0), cut);
                x += step;
            }
            y += step * 0.82;
            row += 1;
        }
        p.pop_clip();
    }

    fn draw_housing(&self, p: &mut PaintSurface<'_>) {
        let en = self.settings.english;
        let machine = self.bench.machine_rect_public();
        let board = self.bench.board_rect_public();
        let board_x = board.x - 12.;
        let board_w = board.w + 24.;
        p.clear(p.colors.backdrop);
        p.paper_backdrop(Rect::new(0.0, 0.0, self.width, self.height), p.colors.backdrop);
        // 1. Right universal baseplate housing, from the top margin down. Its
        // top carries the category tabs and the layout toolbar.
        p.draw_housing(Rect::new(board_x, machine.y, board_w, machine.h));
        let plate_outer = Rect::new(board_x + 11.0, board.y - 2.0, board_w - 22.0, board.h + 3.0);
        p.paper_hole(plate_outer, 8.0, p.colors.plate, 3.2);
        if self.settings.dark {
            Self::draw_graphite(p, plate_outer);
        }
        let plate = Rect::new(
            plate_outer.x + 1.0,
            plate_outer.y + 2.0,
            plate_outer.w - 2.0,
            plate_outer.h - 3.0,
        );
        for (bx, by) in [
            (plate.x + 9.0, plate.y + 9.0),
            (plate.x + plate.w - 17.0, plate.y + 9.0),
            (plate.x + 9.0, plate.y + plate.h - 17.0),
            (plate.x + plate.w - 17.0, plate.y + plate.h - 17.0),
        ] {
            p.draw_bolt(bx, by);
        }

        // 3. Top-left preparation tray housing
        p.draw_housing(Rect::new(machine.x, machine.y, machine.w, 150.0));
        let divider = self.bench.tray_divider();
        let tray_x = divider + 2.0;
        p.draw_icon(
            Rect::new(tray_x + 2.0, 22.0, 19.0, 19.0),
            IconId::Tray,
            Some(p.colors.ink),
            1.0,
        );
        p.draw_text(
            Rect::new(tray_x + 28.0, 16.0, machine.x + machine.w - tray_x - 40.0, 30.0),
            tr(en, "准备区", "Tray"),
            13.0,
            true,
            p.colors.label,
            Align::Start,
            Align::Center,
            false,
        );
        let left = machine.x + 12.0;
        p.paper_sheet(Rect::new(left + 4., 23., 12., 13.), 2., p.colors.muted, 0.8);
        p.paper_sheet(Rect::new(left + 9., 27., 12., 13.), 2., p.colors.ink, 1.0);
        p.draw_text(
            Rect::new(left + 28., 16., divider - left - 32., 30.),
            tr(en, "复制区", "Copy"),
            13., true, p.colors.label, Align::Start, Align::Center, false,
        );
        p.paper_hole(Rect::new(left, 51., divider - left - 2., 100.), 6., p.colors.copy_well, 3.4);
        p.paper_hole(
            Rect::new(tray_x, 51., machine.x + machine.w - tray_x - 12., 100.),
            6., p.colors.tray_well, 3.4,
        );

        // 4. Bottom-left custom workbench housing
        p.draw_housing(Rect::new(machine.x, 167.0, machine.w, self.height - 179.0));
        p.draw_icon(
            Rect::new(machine.x + 14.0, 174.0, 19.0, 19.0),
            IconId::Custom,
            Some(p.colors.ink),
            1.0,
        );
        p.draw_text(
            Rect::new(machine.x + 40.0, 168.0, 160.0, 30.0),
            if machine.w < if en { 440.0 } else { 410.0 } {
                tr(en, "工作台", "Bench")
            } else {
                tr(en, "自定义工作台", "Custom workbench")
            },
            13.0,
            true,
            p.colors.label,
            Align::Start,
            Align::Center,
            false,
        );
    }

    fn page_cache_bounds(board: Rect, scale: f32) -> (Rect, usize) {
        // The lowest shadow extends 3.6 * 1.45 px plus the rough cut.
        let area = Rect::new(board.x - 3., board.y - 3., board.w + 8., board.h + 11.);
        let bytes = (area.w * area.h * scale * scale * 4.).ceil() as usize;
        (area, (48 * 1024 * 1024 / bytes).clamp(1, 6))
    }

    /// Called only with an empty Win32 queue and no running animation. A
    /// hidden or fully warmed workbench goes back to GetMessage, not a timer.
    pub fn warm_page(&mut self, runtime: &mut GdiRuntime) -> bool {
        const PAGES: [(Tab, usize); 6] = [
            (Tab::Caps, 0),
            (Tab::Icons, 0),
            (Tab::Custom, 0),
            (Tab::Presets, 0),
            (Tab::Icons, 1),
            (Tab::Presets, 1),
        ];
        if self.primary_down_at.is_some() || self.active_drag.is_some() {
            return false;
        }
        let Some(housing) = &mut self.housing else {
            return false;
        };
        let (area, limit) = Self::page_cache_bounds(self.bench.board_rect_public(), housing.scale);
        if self.catalog_pages.len() >= limit {
            housing.warming = None;
            return false;
        }
        if housing.warming.is_none() {
            let Some(&(tab, index)) = PAGES.get(housing.warm_index) else {
                return false;
            };
            housing.warm_index += 1;
            let Some((sheets, previews)) = self.bench.upcoming_page(tab, index) else {
                return true;
            };
            housing.warming = Some(PendingPage {
                underlay: self.bench.sheets.clone(),
                sheets,
                previews,
                buffer: housing.pixels.clone(),
                painted: 0,
            });
            return true;
        }
        let job = housing.warming.as_mut().unwrap();
        if job.previews.render_next(&mut self.bench) {
            return true;
        }
        if job.painted == 0
            && self.catalog_pages.iter().any(|page| {
                page.sheets == job.sheets
                    && page.underlay == job.underlay
                    && page.caps == job.previews.tiles
            })
        {
            housing.warming = None;
            return true;
        }
        let start = std::time::Instant::now();
        let Ok(mut p) = PaintSurface::new(runtime, &mut job.buffer, housing.scale, housing.dark)
        else {
            return false;
        };
        let underlay = &job.underlay[self.bench.preparation_tiles().0.len()..];
        let count = underlay.len() + job.sheets.len();
        while job.painted < count + job.previews.tiles.len() {
            let i = job.painted;
            if i < underlay.len() {
                Self::draw_sheet(&mut p, &underlay[i]);
            } else if i < count {
                Self::draw_sheet(&mut p, &job.sheets[i - underlay.len()]);
            } else {
                Self::draw_cap_face(&mut p, &job.previews.tiles[i - count]);
            }
            job.painted += 1;
            if start.elapsed().as_millis() >= 2 {
                return true;
            }
        }
        drop(p);
        let job = housing.warming.take().unwrap();
        self.catalog_pages.push(CatalogPage {
            underlay: job.underlay,
            sheets: job.sheets,
            caps: job.previews.tiles,
            pixels: FramePatch::capture(&job.buffer, area, housing.scale),
        });
        true
    }

    pub fn render(&mut self, runtime: &mut GdiRuntime, buffer: &mut Bitmap, scale: f32) {
        self.update_font_preview();
        if self.bench.typeset.as_ref().is_some_and(|d| d.dirty) {
            self.bench.preview_typeset();
        }
        self.capture_flip(buffer, scale);
        self.widgets.clear();
        self.board_changed = false;
        self.preparation_changed = false;
        self.station_cleared = false;
        let en = self.settings.english;
        let machine = self.bench.machine_rect_public();
        let board = self.bench.board_rect_public();
        let station = self.bench.station_rect_public();
        let board_x = board.x - 12.0;
        let board_w = board.w + 24.0;
        let tab = self.bench.tab_public();
        let tool = self.bench.tool_public();
        let tool_held = self.bench.held_tool().is_some();

        let current = self.housing.as_ref().filter(|h| {
            h.scale == scale
                && h.english == en
                && h.dark == self.settings.dark
                && h.pixels.width == buffer.width
                && h.pixels.height == buffer.height
        });
        if let Some(cached) = current {
            if self.settings_open && let Some(base) = &self.settings_base {
                buffer.data.copy_from_slice(&base.data);
                if let Ok(mut p) = PaintSurface::new(runtime, buffer, scale, self.settings.dark) {
                    self.draw_settings_drawer(&mut p);
                }
                return;
            }
            buffer.data.copy_from_slice(&cached.pixels.data);
        } else {
            let Ok(mut p) = PaintSurface::new(runtime, buffer, scale, self.settings.dark) else {
                return;
            };
            self.draw_housing(&mut p);
            p.paper_hole(station, 8.0, p.colors.station, 2.6);
            for socket in self.bench.preparation_tiles().0 {
                Self::draw_sheet(&mut p, socket);
            }
            drop(p);
            // The GPU clear texture includes the paper and bolts of this housing.
            self.plate = None;
            self.housing = Some(Housing {
                scale,
                english: en,
                dark: self.settings.dark,
                pixels: buffer.clone(),
                empty_station: None,
                warm_index: 0,
                warming: None,
            });
            self.catalog_pages.clear();
        }
        let Ok(mut p) = PaintSurface::new(runtime, buffer, scale, self.settings.dark) else {
            return;
        };

        if self.bench.pattern_count == 0 {
            p.draw_text(
                station,
                tr(
                    en,
                    "从配列或准备区拖入键帽",
                    "Drop caps from the keyboard or box",
                ),
                13.,
                false,
                p.colors.secondary,
                Align::Center,
                Align::Center,
                false,
            );
        }

        // 6. Board & tray sheets and caps
        let spray_area = self.spray_area();
        for s in &self.bench.sheets[self.bench.preparation_tiles().0.len()..] {
            Self::draw_sheet(&mut p, s);
        }
        for cap in self.bench.caps.iter().filter(|c| !c.on_board) {
            self.draw_placed_cap(&mut p, cap);
        }

        drop(p);
        let drawn = tab != Tab::Layout || self.render_plate(runtime, buffer, scale, true);
        let Ok(mut p) = PaintSurface::new(runtime, buffer, scale, self.settings.dark) else {
            return;
        };
        if !drawn {
            // Non-keyboard devices and machines without a working D3D11 driver.
            p.push_clip(board);
            let mut at_lip = false;
            for cap in self.bench.caps.iter().filter(|c| c.on_board) {
                let seat = Rect::new(cap.x, cap.y, cap.w, cap.h);
                if !seat.overlaps(board) {
                    continue;
                }
                if cap.pressure > 0. {
                    at_lip = true;
                    p.push_clip(seat);
                }
                Self::draw_cap_face(&mut p, cap);
                if cap.pressure > 0. {
                    p.pop_clip();
                }
            }
            if at_lip {
                // The stationary metal lip casts its shadow over the moving keycaps.
                for i in 0..7 {
                    let d = i as f32;
                    let shade = with_alpha(0xff151e26, 0.21 * (1. - d / 7.).powi(2));
                    for edge in [
                        Rect::new(board.x + d, board.y + d, board.w - d * 2., 1.),
                        Rect::new(
                            board.x + d,
                            board.y + board.h - d - 1.,
                            board.w - d * 2.,
                            1.,
                        ),
                        Rect::new(board.x + d, board.y + d, 1., board.h - d * 2.),
                        Rect::new(
                            board.x + board.w - d - 1.,
                            board.y + d,
                            1.,
                            board.h - d * 2.,
                        ),
                    ] {
                        p.fill_rect(edge, shade);
                    }
                }
            }
            p.pop_clip();
        }

        if let Some(target) = self.bench.binding_target() {
            Self::mark_binding(&mut p, board, target);
        }
        if let Some(selection) = &self.line_select {
            selection.draw(&mut p, board, &self.bench.caps, self.primary_down_at, self.cursor);
        }

        self.spray_patch = None;
        self.pattern_patch = None;
        if spray_area.is_some() || self.bench.pattern_count > 0 || self.bench.pattern_dragged.is_some()
        {
            drop(p);
            let patch = FramePatch::capture(buffer, station, scale);
            if spray_area.is_some() {
                self.spray_patch = Some(patch);
            } else {
                self.pattern_patch = Some(patch);
            }
            let Ok(next) = PaintSurface::new(runtime, buffer, scale, self.settings.dark) else {
                return;
            };
            p = next;
        }
        self.draw_tray_caps(&mut p);
        if tab != Tab::Layout {
            // Keep the last few pages, including the surrounding cut edges.
            // The selection outline is transient, never part of the page.
            let mut sheets = self.bench.popup_sheets.clone();
            for sheet in &mut sheets {
                if sheet.kind == SheetKind::Preview {
                    sheet.selected = false;
                }
            }
            let hit = self.catalog_pages.iter().position(|page| {
                page.sheets == sheets
                    && page.caps == self.bench.popup_caps
                    && page.underlay == self.bench.sheets
            });
            let page = if let Some(i) = hit {
                drop(p);
                let page = self.catalog_pages.remove(i);
                page.pixels.restore(buffer);
                page
            } else {
                for sheet in &sheets {
                    Self::draw_sheet(&mut p, sheet);
                }
                for cap in &self.bench.popup_caps {
                    Self::draw_cap_face(&mut p, cap);
                }
                drop(p);
                let (area, limit) = Self::page_cache_bounds(board, scale);
                self.catalog_pages.truncate(limit - 1);
                CatalogPage {
                    underlay: self.bench.sheets.clone(),
                    sheets,
                    caps: self.bench.popup_caps.clone(),
                    pixels: FramePatch::capture(buffer, area, scale),
                }
            };
            self.catalog_pages.insert(0, page);
            let Ok(next) = PaintSurface::new(runtime, buffer, scale, self.settings.dark) else {
                return;
            };
            p = next;
            for sheet in &self.bench.popup_sheets {
                if sheet.kind == SheetKind::Preview && sheet.selected {
                    let r = Rect::new(sheet.x, sheet.y, sheet.w, sheet.h);
                    p.paper_outline(r, 8., 2., p.colors.ink);
                }
            }
        }

        // 9. Interactive hardware chrome controls
        // 9a. Category tabs along the top of the right housing, with Settings /
        // Save at its right end. The bare paper between them drags the window.
        let nav_x = board_x + 12.0;
        let win_actions_x = board_x + board_w - 12.0 - 176.0;
        let nav_w = (win_actions_x - nav_x - 24.0).max(300.0);
        let tabs = [
            (tr(en, "配列", "Layout"), Tab::Layout, IconId::Layout),
            (tr(en, "键帽", "Caps"), Tab::Caps, IconId::Caps),
            (tr(en, "图标", "Icons"), Tab::Icons, IconId::Icons),
            (tr(en, "自定义", "Custom"), Tab::Custom, IconId::Custom),
            (tr(en, "预设", "Presets"), Tab::Presets, IconId::Presets),
        ];
        let tab_gap = ((nav_w - tabs.len() as f32 * 50.0) / (tabs.len() - 1) as f32).clamp(4.0, 22.0);
        for (i, (label, val, icon)) in tabs.into_iter().enumerate() {
            let r = Rect::new(
                nav_x + i as f32 * (50.0 + tab_gap),
                TAB_ROW_Y,
                50.0,
                TAB_ROW_BOTTOM - TAB_ROW_Y,
            );
            self.draw_button(
                &mut p,
                r,
                label,
                Some(icon),
                tab == val,
                true,
                true,
                false,
                false,
                ClickOp::Tab(val),
            );
        }

        // Two independent controls sharing a single rim and baseline.
        let shell = Rect::new(win_actions_x, TAB_ROW_Y + 6.0, 176., 36.);
        for (i, (label, icon, op, active)) in [
            (
                tr(en, "设置", "Settings"),
                IconId::Settings,
                ClickOp::OpenSettings,
                self.settings_open,
            ),
            (
                tr(en, "保存", "Save"),
                IconId::Save,
                ClickOp::Action(BenchAction::Save),
                false,
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let half = Rect::new(shell.x + i as f32 * 88., shell.y, 88., shell.h);
            let hover = self.control_hover(half);
            let pressed = hover
                && self
                    .primary_down_at
                    .is_some_and(|(x, y)| half.contains(x, y));
            p.push_clip(Rect::new(
                half.x - f32::from(i == 0),
                half.y - 1.,
                half.w + 1.,
                half.h + 2.,
            ));
            p.draw_button_shell(shell, active, hover, pressed, true);
            let dy = f32::from(pressed);
            let ink = if active { p.colors.on_ink } else { p.colors.ink };
            let tw = if en {
                if i == 0 { 47. } else { 30. }
            } else {
                26.
            };
            let ix = half.x + (half.w - tw - 21.) * 0.5;
            p.draw_icon(
                Rect::new(ix, half.y + 9.5 + dy, 15., 15.),
                icon,
                Some(ink),
                1.,
            );
            p.draw_text(
                Rect::new(ix + 20., half.y + dy, tw + 3., 34.),
                label,
                12.,
                active,
                ink,
                Align::Center,
                Align::Center,
                false,
            );
            p.pop_clip();
            self.push_click(half, op, true);
        }
        p.fill_rect(
            Rect::new(shell.x + 87.5, shell.y + 7., 1., shell.h - 16.),
            p.colors.divider,
        );

        self.draw_prepare_lip(&mut p, machine);

        let controls_start = self.widgets.len();
        let area = self.station_region();
        // When the tray is empty these controls are disabled. The pattern
        // importer stays interactive even on an empty tray.
        let idle = self.bench.pattern_count == 0 && !tool_held && !self.control_hover(area);
        if idle
            && tool != Tool::Pattern
            && let Some(well) = self.housing.as_ref().and_then(|h| h.empty_station.as_ref())
            && well.tool == tool
        {
            drop(p);
            well.pixels.restore(buffer);
            self.widgets.extend_from_slice(&well.controls);
            let Ok(next) = PaintSurface::new(runtime, buffer, scale, self.settings.dark) else {
                return;
            };
            p = next;
        } else {
            self.draw_station_controls(&mut p, station, tool, en);
        }
        let controls_end = self.widgets.len();

        // 10. Right panel top toolbar (Layout selector, "+ Add key", Material filter, Pagination, Save Preset)
        let bar_x = board_x + 12.0;
        let bar_y = TOOLBAR_Y;
        let bar_w = board_w - 24.0;
        let mut cursor_x = bar_x;
        let keyboard = tab == Tab::Layout && self.bench.keyboard_active;
        let compact = keyboard && bar_w < COMPACT_BOARD_WIDTH;
        let add_w = if compact { 76. } else { 92. };
        let history_right = bar_x + bar_w - if keyboard {
            86. + add_w
        } else if matches!(tab, Tab::Layout | Tab::Presets) {
            98.
        } else {
            0.
        };
        let button_w = if compact { 42. } else { 52. };
        let undo_x = history_right - 2. * button_w - 6.;
        let short_modes = undo_x - bar_x < if keyboard { 510. } else { 445. };
        let preset_w = if compact { 48. } else if keyboard && short_modes { 60. } else { 92. };
        let (undo, redo) = self.bench.history_buttons();
        for (x, label, available, op) in [
            (undo_x, tr(en, "撤销", "Undo"), undo, ClickOp::Undo),
            (history_right - button_w, tr(en, "重做", "Redo"), redo, ClickOp::Redo),
        ] {
            self.draw_button(
                &mut p, Rect::new(x, bar_y, button_w, 30.), label, None, false,
                available, false, false, false, op,
            );
        }
        if tab == Tab::Layout {
            if keyboard {
                let button = self.line_button();
                // Picking up and returning caps redraws only the moving cap.
                // Check the hand on click so this button stays visually stable.
                let available = !tool_held && !self.eraser_active();
                self.draw_button(
                    &mut p, button,
                    if compact { tr(en, "划选", "Split") } else { tr(en, "划线选择", "Line select") },
                    None, self.line_select.is_some(), available, false, false, false,
                    ClickOp::LineSelect,
                );
                cursor_x = button.x + button.w + 6.;
            }
            let (label_w, widths) = match (compact, short_modes, en) {
                (true, _, true) => (30., [32., 34., 30.]),
                (_, true, false) => (32., [30., 38., 38.]),
                (_, true, true) => (48., [28., 42., 26.]),
                (_, false, _) => (60., [46., 68., 68.]),
            };
            let modes_w = label_w + widths.iter().sum::<f32>() + 8.;
            let before_modes = if keyboard { preset_w + 6. } else { 0. };
            let choice_w = (undo_x - cursor_x - before_modes - modes_w - 18.)
                .min(if keyboard { 182. } else { 200. });
            let layout_names: Vec<String> = self.bench.devices.iter()
                .map(|d| {
                    let name = self.device_title(d, en, false);
                    if en && choice_w < 95. && name == "Keyboard" { "Keys".into() } else { name }
                }).collect();
            self.draw_choice_trigger(
                &mut p,
                Rect::new(cursor_x, bar_y, choice_w, 30.0),
                &layout_names,
                self.bench.layout_index as i32,
                tr(en, "新增设备", "Add device"),
                self.layout_menu_open,
                ClickOp::ToggleLayoutMenu,
                true,
            );
            cursor_x += choice_w + 6.;
            let gap = Rect::new(
                cursor_x + before_modes, bar_y,
                undo_x - cursor_x - before_modes - 6., 30.,
            );
            let selection_hint;
            let mut hint = "";
            if self.bench.keyboard_active {
                let right = bar_x + bar_w;
                let add = Rect::new(right - 80. - add_w, bar_y, add_w, 30.);
                let delete = self.eraser_button();
                let erasing = self.eraser_active();
                let available = erasing || (!tool_held && self.bench.has_extra_keys());
                self.draw_button(
                    &mut p,
                    add,
                    tr(en, "+ 添加按键", "+ Add key"),
                    None,
                    false,
                    true,
                    false,
                    false,
                    false,
                    ClickOp::Action(BenchAction::AddKey),
                );
                self.draw_button(
                    &mut p,
                    delete,
                    tr(en, "删除", "Delete"),
                    Some(IconId::Eraser),
                    erasing,
                    available,
                    false,
                    false,
                    erasing,
                    ClickOp::PickEraser,
                );
                let narrow = gap.w < if self.line_select.is_some() {
                    if en { 340. } else { 280. }
                } else if en { 256. } else { 218. };
                hint = if let Some(selection) = &self.line_select {
                    selection_hint = selection.hint(en, narrow);
                    &selection_hint
                } else if self.bench.binding_target().is_some() {
                    if narrow {
                        tr(en, "请按下要绑定的实体键\nEsc 取消", "Press a key to bind\nEsc to cancel")
                    } else {
                        tr(en, "请按下要绑定的实体键，Esc 取消", "Press a key to bind · Esc to cancel")
                    }
                } else if erasing {
                    if narrow {
                        tr(en, "点击擦除\n右键或 Esc 放下", "Click to erase\nEsc to return")
                    } else {
                        tr(en, "点击擦除，右键或 Esc 放下", "Click to erase · Esc to return")
                    }
                } else if available && self.control_hover(delete) {
                    if narrow {
                        tr(en, "单击拿起\n或拖到扩展键上", "Click to pick up\nor drag to a key")
                    } else {
                        tr(en, "单击拿起，或拖到扩展键上", "Click to pick up or drag to an extra key")
                    }
                } else {
                    ""
                };
                if !hint.is_empty() {
                    p.draw_text(gap, hint, if narrow { 10. } else { 13. }, true,
                        p.colors.ink, Align::Center, Align::Center, narrow);
                }
            }
            if hint.is_empty() && !self.bench.devices.is_empty() {
                let mode = self.bench.profile.random_mode(&self.bench.layout);
                let mut x = gap.x + (gap.w - modes_w) * 0.5;
                let labels = if short_modes {
                    [tr(en, "关", "Off"), tr(en, "选中", if compact { "Set" } else { "Fitted" }), tr(en, "全部", "All")]
                } else {
                    [tr(en, "关闭", "Off"), tr(en, "选中键帽", "Mounted"), tr(en, "全部键帽", "All caps")]
                };
                p.draw_text(
                    Rect::new(x, bar_y, label_w, 30.),
                    tr(en, if short_modes { "随机" } else { "随机样式" }, if compact { "Rnd" } else { "Random" }),
                    12., true, p.colors.label, Align::Start, Align::Center, false,
                );
                x += label_w;
                for ((option, label), width) in [RandomMode::Off, RandomMode::Selected, RandomMode::All]
                    .into_iter().zip(labels).zip(widths)
                {
                    self.draw_button(
                        &mut p, Rect::new(x, bar_y, width, 30.), label, None,
                        mode == option, true, false, false, false, ClickOp::SetRandomMode(option),
                    );
                    x += width + 4.;
                }
            }
        } else if tab == Tab::Caps {
            let mats = self.bench.materials.clone();
            self.draw_choice_trigger(
                &mut p,
                Rect::new(cursor_x, bar_y, 138.0, 30.0),
                &mats,
                self.bench.material_filter_public() as i32,
                tr(en, "材质", "Material"),
                self.material_menu_open,
                ClickOp::ToggleMaterialMenu,
                false,
            );
            cursor_x += 144.0;
        }
        if tab != Tab::Layout && !self.bench.page_label.is_empty() {
            let (previous, next) = self.bench.page_buttons();
            self.draw_button(
                &mut p,
                Rect::new(cursor_x, bar_y, 28.0, 30.0),
                "‹",
                None,
                false,
                previous,
                false,
                false,
                false,
                ClickOp::Action(BenchAction::PreviousPage),
            );
            let page_lbl = self.bench.page_label.clone();
            p.draw_text(
                Rect::new(cursor_x + 30.0, bar_y, 58.0, 30.0),
                &page_lbl,
                12.0,
                true,
                p.colors.ink,
                Align::Center,
                Align::Center,
                false,
            );
            self.draw_button(
                &mut p,
                Rect::new(cursor_x + 90.0, bar_y, 28.0, 30.0),
                "›",
                None,
                false,
                next,
                false,
                false,
                false,
                ClickOp::Action(BenchAction::NextPage),
            );
            if tab == Tab::Presets {
                self.draw_button(
                    &mut p,
                    Rect::new(cursor_x + 126., bar_y, 92., 30.),
                    tr(en, "自定义预设", "My presets"),
                    None,
                    self.bench.saved_presets_only(),
                    true,
                    false,
                    false,
                    false,
                    ClickOp::Action(BenchAction::ToggleSavedPresets),
                );
            }
        }
        if matches!(tab, Tab::Layout | Tab::Presets) {
            let save_x = if tab == Tab::Layout && self.bench.keyboard_active {
                cursor_x
            } else {
                bar_x + bar_w - 92.
            };
            self.draw_button(
                &mut p,
                Rect::new(save_x, bar_y, preset_w, 30.0),
                if compact { tr(en, "存预设", "Save") }
                else if keyboard && short_modes { tr(en, "存为预设", "Save set") }
                else { tr(en, "保存为预设", "Save preset") },
                None,
                false,
                !self.bench.devices.is_empty(),
                false,
                false,
                false,
                ClickOp::Action(BenchAction::PresetDialog),
            );
        }
        if tab == Tab::Presets && self.bench.selected_preview.is_some() {
            if self.bench.saved_presets_only() {
                self.draw_button(
                    &mut p,
                    Rect::new(undo_x - 138., bar_y, 60., 30.),
                    tr(en, "删除", "Delete"),
                    None, false, true, false, false, false,
                    ClickOp::Action(BenchAction::DeletePreset),
                );
            }
            self.draw_button(
                &mut p,
                Rect::new(undo_x - 72., bar_y, 66., 30.),
                tr(en, "应用", "Apply"),
                None,
                true,
                true,
                false,
                false,
                false,
                ClickOp::Action(BenchAction::ApplyPreset),
            );
        }

        if self.layout_menu_open {
            self.draw_device_menu(&mut p, bar_x, en);
        } else if self.material_menu_open {
            self.push_click(Rect::new(0., 0., self.width, self.height), ClickOp::CloseMenus,true);
            let items = self.bench.materials.clone();
            let current = self.bench.material_filter_public();
            let menu = Rect::new(bar_x, TOOLBAR_Y+33.,146.,items.len() as f32*30.+10.);
            p.paper_sheet(menu,8.,p.colors.sheet,4.5);
            self.push_click(menu,ClickOp::Noop,true);
            for (i, label) in items.iter().enumerate() {
                let r = Rect::new(menu.x+5.,menu.y+5.+i as f32*30.,menu.w-10.,28.);
                self.draw_button(&mut p,r,label,None,current==i,true,false,false,false,
                    ClickOp::SelectMaterialFilter(i));
            }
        }

        // A moving key sits above both panels. Remember only its clean footprint.
        drop(p);
        if idle
            && let Some(housing) = &mut self.housing
            && housing
                .empty_station
                .as_ref()
                .is_none_or(|well| well.tool != tool)
        {
            housing.empty_station = Some(EmptyStation {
                tool,
                pixels: FramePatch::capture(buffer, area, scale),
                controls: self.widgets[controls_start..controls_end].to_vec(),
            });
        }
        self.paint_flip(buffer, scale);
        self.cap_patch = None;
        if !self.paint_caps(runtime, buffer, scale) {
            return;
        }
        self.capture_font_background(buffer, scale);
        let Ok(mut p) = PaintSurface::new(runtime, buffer, scale, self.settings.dark) else {
            return;
        };
        self.cursor_patch = None;
        if self.fonts_open() {
            self.draw_font_menu(&mut p);
        }
        if self.cursor_rect().is_some() {
            drop(p);
            self.paint_cursor(runtime, buffer, scale);
            return;
        }

        // 14. Modals & Context Menu
        self.draw_modals(&mut p);

        // 15. Settings modal drawer
        if self.settings_open {
            // While the drawer owns input only its controls change. Rebuild
            // the dimmed base after an animation, edit, resize or theme switch.
            p.fill_rect(Rect::new(0., 0., self.width, self.height), 0xB014181C);
            p.draw_housing(self.settings_panel());
            drop(p);
            self.settings_base = Some(buffer.clone());
            self.widgets.clear();
            if let Ok(mut p) = PaintSurface::new(runtime, buffer, scale, self.settings.dark) {
                self.draw_settings_drawer(&mut p);
            }
        }
    }

    fn draw_station_controls(
        &mut self,
        p: &mut PaintSurface<'_>,
        station: Rect,
        tool: Tool,
        en: bool,
    ) {
        self.draw_station_actions(p, station);
        for (page, label) in [
            (Tool::Material, tr(en, "材质", "Material")),
            (Tool::Text, tr(en, "文字", "Text")),
            (Tool::Color, tr(en, "喷笔", "Airbrush")),
            (Tool::Pattern, tr(en, "图案", "Pattern")),
            (Tool::Effects, tr(en, "特效", "Effects")),
        ] {
            let r = self.bench.tool_rect_public(page);
            let selected = tool == page;
            p.draw_button_shell(r, selected, self.control_hover(r), false, true);
            let color = if selected {
                p.colors.on_ink
            } else {
                p.colors.ink
            };
            let mid = r.x + r.w * 0.5;
            let y = r.y + r.h * 0.5;
            p.draw_icon(
                Rect::new(mid - 15., y - 26., 30., 30.),
                page.artwork(),
                Some(color),
                1.,
            );
            p.draw_text(
                Rect::new(r.x, y + 6., r.w, 22.),
                label,
                13.,
                true,
                color,
                Align::Center,
                Align::Center,
                false,
            );
            self.push_click(r, ClickOp::SwitchTool(page), true);
        }
        let y = station.y + station.h + 7.;
        p.fill_rect(Rect::new(station.x, y, station.w, 1.), p.colors.divider);
        p.fill_rect(
            Rect::new(station.x, y + 1., station.w, 1.),
            p.colors.highlight,
        );
        self.draw_lower_console(p);
    }

    fn draw_lower_console(&mut self, p: &mut PaintSurface<'_>) {
        let en = self.settings.english;
        let tool = self.bench.tool_public();
        let held = self.bench.held_tool().is_some();
        let (left, rect) = self.console_columns();
        if self.bench.typeset.is_some() {
            self.draw_typeset(p, left, rect);
            return;
        }
        let Rect { x, y, w, h } = left;
        let icon = Rect::new(x, y, w, 52.);
        let active = self.bench.at_station
            || (self.bench.pattern_selection > 0
                && matches!(tool, Tool::Effects | Tool::Pattern | Tool::Material));
        let title = if self.bench.dyeing() {
            tr(en, "染字", "Dye")
        } else if held {
            tr(en, "放下", "Put back")
        } else {
            tr(en, "拿起", "Pick up")
        };
        let can_pick =
            !self.bench.dyeing() && active && (tool != Tool::Material || self.bench.at_station);
        if w < 79. || en {
            p.draw_button_shell(
                icon,
                held,
                self.control_hover(icon),
                false,
                can_pick || held,
            );
            p.draw_icon(
                Rect::new(x + w * 0.5 - 15., y + 1., 30., 30.),
                tool.artwork(),
                None,
                if held || !can_pick { 0.48 } else { 1. },
            );
            p.draw_text(
                Rect::new(x, y + 31., w, 18.),
                title,
                11.5,
                true,
                if held { p.colors.on_ink } else { p.colors.ink },
                Align::Center,
                Align::Center,
                false,
            );
            self.push_click(icon, ClickOp::PickTool(tool), can_pick || held);
        } else {
            self.draw_button(
                p,
                icon,
                title,
                Some(tool.artwork()),
                held,
                can_pick || held,
                false,
                true,
                held,
                ClickOp::PickTool(tool),
            );
        }
        let controls_start = self.widgets.len();
        let layers = matches!(tool, Tool::Text | Tool::Pattern | Tool::Color);
        if layers {
            self.draw_layer_stack(p, Rect::new(x, y + 60., w, h - 60.));
        }
        let spacing = ((h - 213.) * 0.12).clamp(4., 10.);
        match tool {
            Tool::Material => self.draw_material_console(p, rect, spacing),
            Tool::Text => self.draw_lettering_console(p, rect, spacing),
            Tool::Color => self.draw_spray_console(p, rect, spacing),
            Tool::Pattern => self.draw_pattern_console(p, rect, spacing),
            Tool::Effects => self.draw_effects_console(p, rect),
        }
        // Keep each console visible before a cap arrives. Image import
        // remains available even with an empty tray.
        if !active && tool != Tool::Pattern {
            self.widgets.truncate(controls_start);
            p.fill_rect(Rect::new(rect.x - 3., y - 3., rect.w + 6., h + 7.), with_alpha(p.colors.sheet, 0.53));
            if layers {
                p.fill_rect(Rect::new(x - 3., y + 57., w + 6., h - 53.), with_alpha(p.colors.sheet, 0.53));
            }
            if self.bench.pattern_selection > 1 {
                p.draw_text(
                    Rect::new(x, y + 87., w, h - 115.),
                    tr(en, "请单选一颗", "Select one cap"),
                    11., true, p.colors.ink, Align::Center, Align::Center, true,
                );
            }
        }
    }

    fn draw_material_console(&mut self, p: &mut PaintSurface<'_>, r: Rect, gap: f32) {
        let en = self.settings.english;
        let half = (r.w - 5.) * 0.5;
        for (i, name) in [tr(en, "标准", "Standard"), tr(en, "矮轴", "Low")]
            .into_iter()
            .enumerate()
        {
            self.draw_button(
                p,
                Rect::new(r.x + i as f32 * (half + 5.), r.y, half, 26.),
                name,
                None,
                self.bench.flat_cap == (i == 1),
                self.bench.held_tool().is_none(),
                false,
                false,
                false,
                ClickOp::SetFlat(i == 1),
            );
        }
        let mut y = r.y + 26. + gap;
        let labels = self.bench.color_materials.clone();
        let w = (r.w - 10.) / 3.;
        for (i, label) in labels.iter().enumerate() {
            let slot = Rect::new(
                r.x + (i % 3) as f32 * (w + 5.),
                y + (i / 3) as f32 * 32.,
                w,
                28.,
            );
            self.draw_button(
                p,
                slot,
                label,
                None,
                self.bench.color_material_index == Some(i),
                true,
                false,
                false,
                false,
                ClickOp::IndexAction(BenchIndexAction::Material, i),
            );
        }
        y += labels.len().div_ceil(3) as f32 * 32. + gap;
        self.draw_palette(p, Rect::new(r.x, y, r.w, r.y + r.h - y));
    }

    fn draw_effects_console(&mut self, p: &mut PaintSurface<'_>, r: Rect) {
        let en = self.settings.english;
        let w = (r.w - 6.) * 0.5;
        p.draw_text(
            Rect::new(r.x, r.y, r.w, 28.),
            tr(en, "整个键帽", "Whole keycap"),
            12., true, p.colors.ink, Align::Start, Align::Center, false,
        );
        let choices = self.bench.effects.clone();
        let mut y = r.y + 41.;
        for (i, &name) in choices.iter().enumerate() {
            let label = if i == 0 { tr(en, "清除特效", "Clear") } else { name };
            self.draw_button(
                p,
                Rect::new(
                    r.x + (i % 2) as f32 * (w + 6.),
                    y + (i / 2) as f32 * 36.,
                    w,
                    31.,
                ),
                label,
                None,
                self.bench.effect_index == i,
                true,
                false,
                false,
                false,
                ClickOp::IndexAction(BenchIndexAction::Effect, i),
            );
        }
        y += choices.len().div_ceil(2) as f32 * 36. + 10.;
        let caption = if choices.len() == 1 {
            tr(en, "金属、木和石支持表面工艺", "Use metal, wood or stone")
        } else {
            tr(
                en,
                "仅显示所选材质支持的工艺",
                "Available for the selected material",
            )
        };
        p.draw_text(
            Rect::new(r.x, y, r.w, 32.),
            caption,
            11.5,
            false,
            p.colors.secondary,
            Align::Start,
            Align::Center,
            true,
        );
        self.draw_button(
            p,
            Rect::new(r.x, y + 38., r.w, 30.),
            tr(en, "应用", "Apply"),
            None,
            false,
            self.bench.held_tool().is_none(),
            false,
            false,
            false,
            ClickOp::Action(BenchAction::ApplySurface),
        );
    }

    fn draw_layer_stack(&mut self, p: &mut PaintSurface<'_>, rect: Rect) {
        let en = self.settings.english;
        let tool = self.bench.tool_public();
        let len = self.bench.layers.len();
        let text_tool = tool == Tool::Text;
        let hdr_w = if text_tool { rect.w - 27.0 } else { rect.w };
        let title = if hdr_w >= (if en { 60.0 } else { 44.0 }) {
            format!("{} {}", tr(en, "图层", "Layers"), len)
        } else {
            tr(en, "图层", "Layer").to_owned()
        };
        let title_size = if en && hdr_w < 44.0 { 10.5 } else { 12.0 };
        p.draw_text(
            Rect::new(rect.x, rect.y, hdr_w, 24.0),
            &title,
            title_size,
            true,
            p.colors.ink,
            Align::Start,
            Align::Center,
            false,
        );
        if text_tool {
            self.draw_button(
                p,
                Rect::new(rect.x + rect.w - 24.0, rect.y, 24.0, 24.0),
                "+",
                None,
                false,
                self.bench.at_station,
                false,
                false,
                false,
                ClickOp::Action(BenchAction::AddText),
            );
        }

        let list = Rect::new(rect.x, rect.y + 27.0, rect.w, (rect.h - 55.0).max(30.0));
        p.paper_hole(list, 6.0, p.colors.well, 2.6);

        let rows = (((rect.h - 56.0) / 30.0).floor() as i32).max(1) as usize;
        let visible_rows = rows.min(len);
        let drag_layer = match self.active_drag {
            Some(ActiveDrag::Layer { start, target, .. }) => Some((start, target)),
            _ => None,
        };

        p.push_clip(list);
        for n in 0..rows {
            let idx = len as i32 - 1 - self.layer_first as i32 - n as i32;
            let filled = idx >= 0 && (idx as usize) < len;
            let picked = filled && self.bench.layer_index == Some(idx as usize);
            let row_r = Rect::new(list.x + 3.0, list.y + 3.0 + n as f32 * 30.0, list.w - 6.0, 27.0);
            let alpha = if filled && drag_layer.is_some_and(|(s, _)| s == idx) {
                0.45
            } else {
                1.0
            };
            // Each layer is a paper slip in the well; empty rows are only
            // pencilled guides.
            if filled {
                p.paper_sheet(
                    row_r,
                    4.0,
                    with_alpha(if picked { p.colors.hover } else { p.colors.button }, alpha),
                    if picked { 2.2 } else { 1.1 },
                );
                if picked {
                    p.paper_outline(row_r, 4.0, 1.6, with_alpha(p.colors.ink, alpha));
                }
            } else {
                p.paper_outline(row_r, 4.0, 1.0, p.colors.edge);
            }
            if filled {
                let u = idx as usize;
                let thumb_w = (row_r.w * 0.42).min(38.0);
                if let Some(bmp) = self.bench.thumbnails.get(u) {
                    p.draw_bitmap_contain(
                        Rect::new(row_r.x + 3.0, row_r.y + 2.0, thumb_w, 23.0),
                        bmp,
                        alpha,
                    );
                }
                let tx = (row_r.w * 0.42 + 6.0).min(44.0);
                let label = match self.bench.layers[u].split_once(" · ") {
                    Some((_, name))
                        if matches!(tool, Tool::Text | Tool::Color)
                            && !name.is_empty()
                            && row_r.w >= 74. =>
                    {
                        name.to_owned()
                    }
                    _ => format!("#{}", u + 1),
                };
                p.draw_text(
                    Rect::new(row_r.x + tx, row_r.y, (row_r.w - tx - 4.0).max(4.0), row_r.h),
                    &label,
                    11.0,
                    picked,
                    with_alpha(p.colors.label, alpha),
                    Align::Start,
                    Align::Center,
                    false,
                );
            }
        }
        if let Some((start, target)) = drag_layer {
            let line_y = ((len as i32 - 1 - self.layer_first as i32 - target) as f32 * 30.0
                + if target < start { 30.0 } else { 0.0 })
            .clamp(0.0, list.h - 3.0);
            p.fill_rect(
                Rect::new(list.x + 2.0, list.y + line_y, list.w - 4.0, 3.0),
                p.colors.ink,
            );
        }
        p.pop_clip();

        if visible_rows > 0 {
            self.widgets.push(HitWidget {
                rect: Rect::new(list.x, list.y, list.w, visible_rows as f32 * 30.0),
                kind: WidgetKind::LayerList {
                    list_rect: list,
                    rows,
                },
            });
        }

        let bot_y = rect.y + rect.h - 24.0;
        let bw = (rect.w - 6.0) / 3.0;
        let sel = self.bench.layer_index;
        self.draw_button(
            p,
            Rect::new(rect.x, bot_y, bw, 24.0),
            "↑",
            None,
            false,
            sel.is_some_and(|s| s + 1 < len),
            false,
            false,
            false,
            ClickOp::Action(BenchAction::LayerUp),
        );
        self.draw_button(
            p,
            Rect::new(rect.x + bw + 3.0, bot_y, bw, 24.0),
            "↓",
            None,
            false,
            sel.is_some_and(|s| s > 0),
            false,
            false,
            false,
            ClickOp::Action(BenchAction::LayerDown),
        );
        self.draw_button(
            p,
            Rect::new(rect.x + 2.0 * (bw + 3.0), bot_y, bw, 24.0),
            "×",
            None,
            false,
            sel.is_some(),
            false,
            false,
            false,
            ClickOp::Action(BenchAction::LayerDelete),
        );
    }

    fn draw_lettering_console(&mut self, p: &mut PaintSurface<'_>, r: Rect, _: f32) {
        let en = self.settings.english;
        let compact = r.w < 244.;
        let group = !self.bench.lettering.editing_layer;
        let pending = self.bench.lettering.pending;
        let rows = Self::lettering_rows(r);
        let y = rows[0];
        let tokens = self.bench.lettering.tokens.clone();
        let bw = if compact { 22. } else { 28. };
        let input_w = r.w - Self::lettering_side(r);
        self.draw_readout(
            p,
            Rect::new(r.x, y, input_w, 28.),
            tr(en, "输入文字", "Enter text"),
            &tokens,
            FieldId::LetteringTokens,
        );
        for (i, (label, token)) in [("A", "{A}"), ("a", "{a}"), ("!", "{!}")]
            .into_iter()
            .enumerate()
        {
            self.draw_button(
                p,
                Rect::new(r.x + input_w + 4. + i as f32 * (bw + 4.), y, bw, 28.),
                label,
                None,
                false,
                true,
                false,
                false,
                false,
                ClickOp::AppendToken(token),
            );
        }
        let y = rows[1];
        self.draw_font_trigger(p, Rect::new(r.x, y, r.w, 28.));
        self.draw_button(
            p,
            Rect::new(r.x + r.w - 27., y, 27., 28.),
            "+",
            None,
            false,
            true,
            false,
            false,
            false,
            ClickOp::Action(BenchAction::ImportFont),
        );
        let y = rows[2];
        let hollow_w = Self::lettering_hollow_w(r, en);
        self.draw_dial(
            p,
            Rect::new(r.x, y, r.w - hollow_w - 6., 34.),
            tr(en, "字号", "Size"),
            "",
            self.bench.lettering.font_size as f32,
            4.,
            160.,
            true,
            DialTarget::LetteringSize,
        );
        self.draw_button(
            p,
            Rect::new(r.x + r.w - hollow_w, y + 3., hollow_w, 28.),
            tr(en, "中空", "Hollow"),
            None,
            self.bench.lettering.hollow,
            true,
            false,
            false,
            false,
            ClickOp::ToggleHollow,
        );
        let y = rows[3];
        let label_w = if en { 49. } else { 34. };
        p.draw_text(
            Rect::new(r.x, y, label_w, 28.),
            tr(en, "排列", "Layout"),
            11.5,
            true,
            p.colors.ink,
            Align::Start,
            Align::Center,
            false,
        );
        let cell = (r.w - label_w + 4.) / 3.;
        for (i, label) in [
            tr(en, "直线", "Line"),
            tr(en, "环绕", "Ring"),
            tr(en, "随机", "Mix"),
        ]
        .into_iter()
        .enumerate()
        {
            self.draw_button(
                p,
                Rect::new(r.x + label_w + cell * i as f32, y, cell - 4., 28.),
                label,
                None,
                group && self.bench.lettering.arrangement == i as i32,
                true,
                false,
                false,
                false,
                ClickOp::SetArrangement(i as i32),
            );
        }
        let y = rows[4];
        let half = (r.w - 4.) * 0.5;
        self.draw_dial(
            p,
            Rect::new(r.x, y, half, 34.),
            tr(en, "单字旋转", "Glyph"),
            "°",
            self.bench.lettering.rotation as f32,
            -180.,
            180.,
            true,
            DialTarget::LetteringAngle,
        );
        self.draw_dial(
            p,
            Rect::new(r.x + half + 4., y, half, 34.),
            tr(en, "整组旋转", "Group"),
            "°",
            self.bench.lettering.group_rotation as f32,
            -180.,
            180.,
            group,
            DialTarget::GroupAngle,
        );
        let y = rows[5];
        let center_w = if compact { 42. } else { 60. };
        self.draw_button(
            p,
            Rect::new(r.x, y, center_w, 28.),
            tr(en, "居中", "Center"),
            None,
            false,
            group,
            false,
            false,
            false,
            ClickOp::CenterArrange,
        );
        let step = (r.w - center_w) / 4.;
        for (i, (label, dx, dy)) in [("←", -2., 0.), ("↑", 0., -2.), ("↓", 0., 2.), ("→", 2., 0.)]
            .into_iter()
            .enumerate()
        {
            self.draw_button(
                p,
                Rect::new(r.x + center_w + 4. + step * i as f32, y, step - 4., 28.),
                label,
                None,
                false,
                group,
                false,
                false,
                false,
                ClickOp::NudgeArrange(dx, dy),
            );
        }
        let y = rows[6];
        let cell = (r.w + 4.) / 3.;
        if self.bench.lettering.error.is_empty() {
            self.draw_button(
                p,
                Rect::new(r.x, y, cell - 4., 28.),
                tr(en, "新组", "New"),
                None,
                false,
                group && self.bench.lettering.group > 0,
                false,
                false,
                false,
                ClickOp::EnterArrange,
            );
        } else {
            p.draw_text(
                Rect::new(r.x, y, cell - 4., 28.),
                &self.bench.lettering.error,
                10.,
                true,
                p.colors.error,
                Align::Start,
                Align::Center,
                true,
            );
        }
        self.draw_button(
            p,
            Rect::new(r.x + cell, y, cell - 4., 28.),
            tr(en, "复原", "Reset"),
            None,
            false,
            pending,
            false,
            false,
            false,
            ClickOp::RestoreLettering,
        );
        let apply = if group && self.bench.lettering.group == 0 {
            tr(en, "添加组", "Add")
        } else {
            tr(en, "应用", "Apply")
        };
        self.draw_button(
            p,
            Rect::new(r.x + 2. * cell, y, cell - 4., 28.),
            apply,
            None,
            pending,
            pending,
            false,
            false,
            false,
            ClickOp::CommitArrange,
        );
    }

    fn draw_dye_controls(&mut self, p: &mut PaintSurface<'_>, rect: Rect) {
        let en = self.settings.english;
        if self.bench.layer_index.is_none() {
            p.draw_text(
                rect,
                tr(en, "请先在文字页添加文字", "Add a text layer first"),
                12.,
                false,
                p.colors.secondary,
                Align::Center,
                Align::Center,
                true,
            );
            return;
        }
        let mut y = rect.y;
        let compact = rect.w < 244.;
        let ph = (rect.h - 86.).max(60.);
        self.draw_palette(p, Rect::new(rect.x, y, rect.w, ph));
        y += ph + 4.;
        let mix_width = rect.w - if compact { 63. } else { 87. };
        self.draw_dial(
            p,
            Rect::new(rect.x + mix_width + 4., y, rect.w - mix_width - 4., 30.),
            tr(en, "方向", "Tilt"),
            "°",
            self.bench.lettering.gradient_angle as f32,
            -180.,
            180.,
            true,
            DialTarget::LetteringGradient,
        );
        self.ink_slider(
            p,
            Rect::new(rect.x, y + 3., mix_width, 24.),
            tr(en, "混色", "Mix"),
            self.bench.lettering.mix,
            0.,
            1.,
            SliderTarget::LetteringChannel(0),
        );
        y += 30.;
        self.ink_slider(
            p,
            Rect::new(rect.x, y, rect.w, 24.),
            tr(en, "饱和度", "Chroma"),
            self.bench.lettering.saturation,
            0.,
            2.,
            SliderTarget::LetteringChannel(1),
        );
        y += 25.;
        if self.bench.lettering.error.is_empty() {
            self.ink_slider(
                p,
                Rect::new(rect.x, y, rect.w, 24.),
                tr(en, "透明度", "Opacity"),
                self.bench.lettering.opacity,
                0.,
                1.,
                SliderTarget::LetteringChannel(2),
            );
        } else {
            p.draw_text(
                Rect::new(rect.x, y, rect.w, 24.),
                &self.bench.lettering.error,
                11.,
                true,
                p.colors.error,
                Align::Start,
                Align::Center,
                true,
            );
        }
    }

    fn draw_pattern_console(&mut self, p: &mut PaintSurface<'_>, rect: Rect, spacing: f32) {
        let en = self.settings.english;
        let mut y = rect.y;
        let strip_w = rect.w - 52.;
        self.draw_pattern_strip(p, Rect::new(rect.x, y, strip_w, 28.));
        self.draw_button(
            p,
            Rect::new(rect.x + strip_w + 4., y, 48., 28.),
            tr(en, "导入", "Import"),
            None,
            false,
            true,
            false,
            false,
            false,
            ClickOp::Action(BenchAction::Import),
        );
        y += 28.0 + spacing;

        let workpiece = self.bench.at_station || self.bench.pattern_selection > 0;
        if !workpiece {
            return;
        }

        self.draw_dial(
            p,
            Rect::new(rect.x, y, 78.0, 40.0),
            tr(en, "缩放", "Scale"),
            "%",
            self.bench.layer_scale * 100.0,
            25.0,
            300.0,
            true,
            DialTarget::PatternScale,
        );
        self.draw_dial(
            p,
            Rect::new(rect.x + 82.0, y, 74.0, 40.0),
            tr(en, "角度", "Angle"),
            "°",
            self.bench.layer_rotation,
            -180.0,
            180.0,
            true,
            DialTarget::PatternAngle,
        );
        let (sx, sw) = if rect.w < 240. {
            y += 43.;
            (rect.x, rect.w)
        } else {
            (rect.x + 160., rect.w - 160.)
        };
        p.draw_text(
            Rect::new(sx, y, sw, 15.0),
            tr(en, "透明度", "Opacity"),
            11.0,
            false,
            p.colors.secondary,
            Align::Start,
            Align::Center,
            false,
        );
        self.draw_slider(
            p,
            Rect::new(sx, y + 16.0, sw, 24.0),
            self.bench.layer_opacity,
            0.05,
            1.0,
            true,
            SliderTarget::PatternOpacity,
        );
        y += 40.0 + spacing;

        let main_w = (rect.w - 58.0 - 5.0).max(60.0);
        let has_pat = self.bench.pattern_index.is_some();
        if self.bench.held_tool().is_none() {
            let ready = has_pat && self.bench.pattern_selection > 0;
            self.draw_button(
                p,
                Rect::new(rect.x, y, main_w, 26.0),
                &format!(
                    "{} · {}",
                    tr(en, "应用", "Apply"),
                    self.bench.pattern_selection
                ),
                None,
                false,
                ready,
                false,
                false,
                false,
                ClickOp::Action(BenchAction::PrintTray),
            );
        }
        self.draw_button(
            p,
            Rect::new(rect.x + rect.w - 58.0, y, 58.0, 26.0),
            tr(en, "复原", "Restore"),
            None,
            false,
            true,
            false,
            false,
            false,
            ClickOp::Action(BenchAction::Revert),
        );

        let choices = self.bench.effects.clone();
        let cols = if rect.w < 220. || (choices.len() == 4 && rect.w < 260.) { 2 } else { 3 };
        let w = (rect.w + 5.) / cols as f32 - 5.;
        y += 26. + spacing;
        p.draw_text(
            Rect::new(rect.x, y, rect.w, 20.),
            tr(en, "图案工艺", "Image finish"),
            12., true, p.colors.ink, Align::Start, Align::Center, false,
        );
        y += if rect.w < 220. { 19. } else { 24. };
        let rows = choices.len().div_ceil(cols);
        let pitch = ((rect.y + rect.h - y + 4.) / rows as f32).min(32.);
        for (i, &name) in choices.iter().enumerate() {
            let label = if en {
                match name {
                    "原图印刷" => "Original",
                    "边缘提取" => "Edges",
                    "双色套印" => "Duotone",
                    "漫画网点" => "Halftone",
                    "烤蓝" => "Bluing",
                    "雕刻" => "Carve",
                    "阳极氧化" => "Anodize",
                    "电蚀刻" => "Etch",
                    "锤纹" => "Hammer",
                    _ => name,
                }
            } else {
                name
            };
            self.draw_button(
                p,
                Rect::new(rect.x + (i % cols) as f32 * (w + 5.), y + (i / cols) as f32 * pitch, w, (pitch - 4.).min(27.)),
                label, None, self.bench.effect_index == i, true, false, false, false,
                ClickOp::IndexAction(BenchIndexAction::Effect, i),
            );
        }
    }

    fn draw_spray_console(&mut self, p: &mut PaintSurface<'_>, rect: Rect, spacing: f32) {
        let en = self.settings.english;
        let mut y = rect.y;
        let mode = self.bench.processing_spray_mode();
        let narrow = rect.w < 316.;
        let cols = if rect.w < 244. { 3 } else { 6 };
        let mw = (rect.w + 3.) / cols as f32 - 3.;
        for (i, label) in [
            tr(en, "喷色", if narrow { "Ink" } else { "Paint" }),
            tr(en, "染字", if narrow { "Dye" } else { "Text" }),
            tr(en, "擦除", if narrow { "Rub" } else { "Erase" }),
            tr(en, "亮面", if narrow { "Shine" } else { "Gloss" }),
            tr(en, "磨砂", if narrow { "Mat" } else { "Matte" }),
            tr(en, "渐变", if narrow { "Mix" } else { "Blend" }),
        ]
        .into_iter()
        .enumerate()
        {
            self.draw_button(
                p,
                Rect::new(
                    rect.x + (i % cols) as f32 * (mw + 3.0),
                    y + (i / cols) as f32 * 31.,
                    mw,
                    28.0,
                ),
                label,
                None,
                mode as usize == i,
                true,
                false,
                false,
                false,
                ClickOp::IndexAction(BenchIndexAction::SprayMode, i),
            );
        }
        y += 28.0 + spacing + if cols == 3 { 31. } else { 0. };

        if mode == SprayMode::Dye {
            self.draw_dye_controls(p, Rect::new(rect.x, y, rect.w, rect.y + rect.h - y));
            return;
        }
        let color = mode.uses_color();
        {
            let w = (rect.w - 6.) / 2.;
            self.draw_dial(
                p,
                Rect::new(rect.x, y, w, 36.),
                tr(en, "笔径", "Brush"),
                "",
                self.bench.spray_radius_public(),
                6.,
                48.,
                true,
                DialTarget::SprayRadius,
            );
            self.draw_dial(
                p,
                Rect::new(rect.x + w + 6., y, w, 36.),
                tr(en, "雾化", "Feather"),
                "%",
                self.bench.spray_softness_public() * 100.,
                5.,
                100.,
                true,
                DialTarget::SprayFeather,
            );
            y += 36. + spacing;
            self.ink_slider(
                p,
                Rect::new(rect.x, y, rect.w, 24.),
                tr(en, "流量", "Flow"),
                self.bench.spray_flow_public(),
                0.1,
                1.,
                SliderTarget::SprayChannel(0),
            );
            y += 24. + spacing;
        }
        if color {
            let h = (rect.y + rect.h - y - 56.).clamp(78., 157.);
            self.draw_palette(p, Rect::new(rect.x, y, rect.w, h));
            y += h + 4.;
            self.ink_slider(
                p,
                Rect::new(rect.x, y, rect.w, 24.),
                tr(en, "饱和度", "Chroma"),
                self.bench.spray_saturation_public(),
                0.,
                2.,
                SliderTarget::SprayChannel(1),
            );
            y += 25.;
        }
        self.ink_slider(
            p,
            Rect::new(rect.x, y, rect.w - 56., 24.),
            tr(en, "透明度", "Opacity"),
            self.bench.spray_opacity_public(),
            0.05,
            1.,
            SliderTarget::SprayChannel(2),
        );
        self.draw_button(
            p,
            Rect::new(rect.x + rect.w - 50., y, 50., 24.),
            tr(en, "复原", "Reset"),
            None,
            false,
            self.bench.can_revert_spray,
            false,
            false,
            false,
            ClickOp::Action(BenchAction::Revert),
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn ink_slider(
        &mut self,
        p: &mut PaintSurface<'_>,
        r: Rect,
        title: &str,
        v: f32,
        min: f32,
        max: f32,
        target: SliderTarget,
    ) {
        let w = if self.settings.english { 48. } else { 41. };
        p.draw_text(
            Rect::new(r.x, r.y, w, r.h),
            title,
            11.,
            false,
            p.colors.secondary,
            Align::Start,
            Align::Center,
            false,
        );
        self.draw_slider(
            p,
            Rect::new(r.x + w, r.y, r.w - w, r.h),
            v,
            min,
            max,
            true,
            target,
        );
    }

    fn draw_modals(&mut self, p: &mut PaintSurface<'_>) {
        let modal = self.bench.modal_public();
        if modal == Modal::Hidden {
            return;
        }
        let en = self.settings.english;
        if modal == Modal::CatalogContext {
            self.push_click(
                Rect::new(0.0, 0.0, self.width, self.height),
                ClickOp::Action(BenchAction::Dismiss),
                true,
            );
            let (cx, cy) = self.bench.context_position_public();
            let r = Rect::new(cx, cy, 126.0, 74.0);
            p.paper_sheet(r, 8.0, p.colors.sheet, 4.5);
            self.push_click(r, ClickOp::Noop, true);
            self.draw_button(
                p,
                Rect::new(r.x + 5.0, r.y + 5.0, 116.0, 30.0),
                tr(en, "复制", "Duplicate"),
                None,
                false,
                true,
                false,
                false,
                false,
                ClickOp::Action(BenchAction::CopyStyle),
            );
            self.draw_button(
                p,
                Rect::new(r.x + 5.0, r.y + 39.0, 116.0, 30.0),
                tr(en, "删除", "Delete"),
                None,
                false,
                true,
                false,
                false,
                false,
                ClickOp::Action(BenchAction::DeleteStyle),
            );
            return;
        }

        let backdrop = Rect::new(0.0, 0.0, self.width, self.height);
        p.fill_round_rect(backdrop, 18., 0xB014181C);
        self.push_click(backdrop, ClickOp::Action(BenchAction::Dismiss), true);
        let dlg = Rect::new(
            (self.width - 410.0) * 0.5,
            (self.height - 188.0) * 0.5,
            410.0,
            188.0,
        );
        p.paper_sheet(dlg, 12.0, p.colors.sheet, 6.0);
        self.push_click(dlg, ClickOp::Noop, true);
        p.draw_text(
            Rect::new(dlg.x + 14.0, dlg.y + 14.0, dlg.w - 28.0, 32.0),
            self.bench.modal_caption,
            17.0,
            true,
            p.colors.label,
            Align::Start,
            Align::Center,
            false,
        );
        if modal == Modal::SavePreset {
            let name = self.preset_name.clone();
            self.draw_readout(
                p,
                Rect::new(dlg.x + 14.0, dlg.y + 54.0, dlg.w - 28.0, 30.0),
                tr(en, "预设名称", "Preset name"),
                &name,
                FieldId::PresetName,
            );
            let kb = self.bench.keyboard_active;
            self.draw_checkbox(
                p,
                Rect::new(dlg.x + 14.0, dlg.y + 94.0, 175.0, 26.0),
                tr(en, "一同保存鼠标", "Include mouse"),
                self.preset_mouse,
                kb,
                ClickOp::TogglePresetMouse,
            );
            self.draw_checkbox(
                p,
                Rect::new(dlg.x + 198.0, dlg.y + 94.0, 175.0, 26.0),
                tr(en, "一同保存手柄", "Include gamepad"),
                self.preset_gamepad,
                kb,
                ClickOp::TogglePresetGamepad,
            );
            let bw = (dlg.w - 28.0 - 6.0) * 0.5;
            self.draw_button(
                p,
                Rect::new(dlg.x + 14.0, dlg.y + 134.0, bw, 32.0),
                tr(en, "取消", "Cancel"),
                None,
                false,
                true,
                false,
                false,
                false,
                ClickOp::Action(BenchAction::Dismiss),
            );
            self.draw_button(
                p,
                Rect::new(dlg.x + 14.0 + bw + 6.0, dlg.y + 134.0, bw, 32.0),
                tr(en, "保存", "Save"),
                None,
                true,
                true,
                false,
                false,
                false,
                ClickOp::ConfirmSavePreset,
            );
        } else if modal == Modal::DeletePreset {
            let bw = (dlg.w - 28.0 - 6.0) * 0.5;
            self.draw_button(
                p,
                Rect::new(dlg.x + 14.0, dlg.y + 134.0, bw, 32.0),
                tr(en, "取消", "Cancel"),
                None,
                false,
                true,
                false,
                false,
                false,
                ClickOp::Action(BenchAction::Dismiss),
            );
            self.draw_button(
                p,
                Rect::new(dlg.x + 14.0 + bw + 6.0, dlg.y + 134.0, bw, 32.0),
                tr(en, "删除预设", "Delete preset"),
                None,
                true,
                true,
                false,
                false,
                false,
                ClickOp::Action(BenchAction::ConfirmDelete),
            );
        }
    }

    fn settings_panel(&self) -> Rect {
        let pw = 432.0f32.min(self.width - 30.0);
        let ph = 656.0f32.min(self.height - 24.0);
        Rect::new(self.width - pw - 12.0, 12.0, pw, ph)
    }

    fn draw_settings_drawer(&mut self, p: &mut PaintSurface<'_>) {
        let en = self.settings.english;
        let backdrop = Rect::new(0.0, 0.0, self.width, self.height);
        self.push_click(backdrop, ClickOp::CloseSettings, true);
        let panel = self.settings_panel();
        self.push_click(panel, ClickOp::Noop, true);

        p.draw_icon(
            Rect::new(panel.x + 14., panel.y + 19., 20., 20.),
            IconId::Settings,
            self.settings.dark.then_some(p.colors.ink),
            1.,
        );
        p.draw_text(
            Rect::new(panel.x + 40.0, panel.y + 14.0, panel.w - 120.0, 32.0),
            tr(en, "设置", "Settings"),
            15.0,
            true,
            p.colors.label,
            Align::Start,
            Align::Center,
            false,
        );
        self.draw_button(
            p,
            Rect::new(panel.x + panel.w - 72.0, panel.y + 17.0, 58.0, 26.0),
            tr(en, "返回", "Back"),
            None,
            false,
            true,
            false,
            false,
            false,
            ClickOp::CloseSettings,
        );

        let err_h = if self.settings.error_text.is_empty() {
            0.0
        } else {
            24.0
        };
        let viewport = Rect::new(
            panel.x + 14.0,
            panel.y + 62.0,
            panel.w - 28.0,
            (panel.h - 76.0 - err_h).max(60.0),
        );
        let total_h: f32 = self
            .settings
            .rows
            .iter()
            .map(|r| if r.kind == "header" { 32.0 } else { 38.0 })
            .sum::<f32>()
            + 8.0;
        let max_scroll = (total_h - viewport.h).max(0.0);
        self.settings.scroll_y = self.settings.scroll_y.clamp(0.0, max_scroll);
        self.widgets.push(HitWidget {
            rect: viewport,
            kind: WidgetKind::SettingsScrollArea { max_scroll },
        });

        p.push_clip(viewport);
        let rows = self.settings.rows.clone();
        let content_w = viewport.w - 20. - if max_scroll > 0.0 { 10.0 } else { 0.0 };
        let left = viewport.x + 10.;
        let right = left + content_w;
        let mut menu = None;
        let mut ry = viewport.y - self.settings.scroll_y;
        for (index, row) in rows.iter().enumerate() {
            let rh = if row.kind == "header" { 28.0 } else { 34.0 };
            if row.kind == "header" {
                let count = rows[index + 1..].iter().take_while(|r| r.kind != "header").count();
                let well = Rect::new(viewport.x, ry + 30., content_w + 20., 38. * count as f32);
                if well.overlaps(viewport) {
                    p.paper_hole(well, 8., p.colors.settings_well, 2.4);
                }
            }
            let visible = ry + rh > viewport.y && ry < viewport.y + viewport.h;
            if visible {
                if row.kind == "header" {
                    p.draw_text(
                        Rect::new(left, ry + 3.0, content_w, 24.0),
                        &row.title,
                        13.0,
                        true,
                        p.colors.ink,
                        Align::Start,
                        Align::Center,
                        false,
                    );
                } else {
                    let dropdown = row.choices.len() > 4;
                    let widths: &[f32] = match row.choices.len() {
                        _ if dropdown => &[260.],
                        1 => &[86.],
                        2 => &[86., 86.],
                        3 => &[78., 94., 84.],
                        4 => &[56.; 4],
                        _ => &[],
                    };
                    let total_bw = widths.iter().sum::<f32>() + widths.len().saturating_sub(1) as f32 * 4.;
                    let mut bx = right - total_bw;
                    p.draw_text(
                        Rect::new(left, ry, if row.kind == "range" { 144. } else { bx - left - 6. }, rh),
                        &row.title,
                        13.0,
                        false,
                        if row.disabled { p.colors.muted } else { p.colors.label },
                        Align::Start,
                        Align::Center,
                        false,
                    );
                    if dropdown {
                        let r = Rect::new(bx, ry + 4., total_bw, 26.);
                        let open = self.settings.device_menu.as_ref() == Some(&row.key);
                        let label = row.choices.iter().find(|c| c.value == row.selected)
                            .map_or("", |c| c.name.as_str());
                        p.draw_button_shell(r, open, self.control_hover(r), false, true);
                        let ink = if open { p.colors.on_ink } else { p.colors.ink };
                        p.draw_text(Rect::new(bx + 8., r.y, r.w - 30., r.h), label, 12.,
                            false, ink, Align::Start, Align::Center, false);
                        p.draw_chevron(right - 16., r.y + 10., open, ink);
                        if let Some(clipped) = clip_hit(r, viewport) {
                            self.push_click(clipped, ClickOp::DeviceMenu(Some(row.key.clone())), true);
                            if open {
                                menu = Some((row, r));
                            }
                        }
                    } else if row.kind == "choices" {
                        for (opt, &btn_w) in row.choices.iter().zip(widths) {
                            let r = Rect::new(bx, ry + 4.0, btn_w, 26.0);
                            let selected = opt.value == row.selected;
                            let hovered = !row.disabled && self.control_hover(r);
                            let pressed = hovered
                                && self.primary_down_at.is_some_and(|(x, y)| r.contains(x, y));
                            let text = if row.disabled {
                                // The saved manual choice stays legible while automatic is on.
                                let (paper, ink) = if selected {
                                    (p.colors.disabled_selected, p.colors.secondary)
                                } else {
                                    (p.colors.recess, p.colors.muted)
                                };
                                p.paper_sheet(r, 6.0, paper, 0.0);
                                ink
                            } else {
                                p.draw_button_shell(r, selected, hovered, pressed, true);
                                if selected { p.colors.on_ink } else { p.colors.ink }
                            };
                            p.draw_text(
                                Rect::new(r.x + 4.0, r.y, r.w - 8.0, r.h),
                                &opt.name,
                                12.0,
                                selected,
                                text,
                                Align::Center,
                                Align::Center,
                                false,
                            );
                            if let Some(clipped) = clip_hit(r, viewport) {
                                self.push_click(
                                    clipped,
                                    ClickOp::SettingChoice(row.key.clone(), opt.value.clone()),
                                    !row.disabled,
                                );
                            }
                            bx += btn_w + 4.0;
                        }
                    } else if row.kind == "range" {
                        let sr = Rect::new(
                            left + 148.0,
                            ry + 5.0,
                            (content_w - 148.0).max(84.0),
                            24.0,
                        );
                        self.draw_slider_clipped(
                            p,
                            sr,
                            Some(viewport),
                            row.amount,
                            row.minimum,
                            row.maximum,
                            true,
                            SliderTarget::Setting(row.key.clone()),
                        );
                    }
                }
            }
            ry += rh + 4.0;
        }
        p.pop_clip();

        // Subtle scrollbar indicator when scrollable
        if max_scroll > 0.0 {
            let track = Rect::new(viewport.x + viewport.w - 4.0, viewport.y, 4.0, viewport.h);
            p.paper_hole(track, 2.0, p.colors.well, 1.0);
            let thumb_h = (viewport.h * (viewport.h / total_h)).max(28.0);
            let thumb_y =
                viewport.y + (viewport.h - thumb_h) * (self.settings.scroll_y / max_scroll);
            p.paper_sheet(Rect::new(track.x, thumb_y, 4.0, thumb_h), 2.0, p.colors.muted, 0.8);
        }

        if !self.settings.error_text.is_empty() {
            let err = self.settings.error_text.clone();
            p.draw_text(
                Rect::new(panel.x + 14.0, panel.y + panel.h - 28.0, panel.w - 28.0, 20.0),
                &err,
                12.0,
                false,
                p.colors.error,
                Align::Start,
                Align::Center,
                false,
            );
        }
        if let Some((row, anchor)) = menu {
            self.push_click(backdrop, ClickOp::DeviceMenu(None), true);
            let h = 12. + 31. * row.choices.len() as f32;
            let y = if anchor.y + anchor.h + 4. + h <= panel.y + panel.h - 6. {
                anchor.y + anchor.h + 4.
            } else {
                (anchor.y - 4. - h).max(panel.y + 6.)
            };
            let popup = Rect::new(left - 4., y, content_w + 8., h);
            p.paper_sheet(popup, 9., p.colors.sheet, 4.5);
            for (index, opt) in row.choices.iter().enumerate() {
                let rect = Rect::new(popup.x + 6., y + 6. + index as f32 * 31., popup.w - 12., 27.);
                let selected = opt.value == row.selected;
                self.draw_button(p, rect, &opt.name, None, selected,
                    true, false, false, false, ClickOp::SettingChoice(row.key.clone(), opt.value.clone()));
            }
        }
    }

    // --- Primitive Widget Renderers ---

    fn push_click(&mut self, rect: Rect, op: ClickOp, available: bool) {
        self.widgets.push(HitWidget {
            rect,
            kind: WidgetKind::Click { op, available },
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_button(
        &mut self,
        p: &mut PaintSurface<'_>,
        rect: Rect,
        label: &str,
        icon: Option<IconId>,
        active: bool,
        available: bool,
        vertical: bool,
        tool_slot: bool,
        empty_hook: bool,
        op: ClickOp,
    ) {
        let hovered = available && self.control_hover(rect);
        let pressed = hovered
            && self
                .primary_down_at
                .is_some_and(|(px, py)| rect.contains(px, py));
        p.draw_button_shell(rect, active, hovered, pressed, available);
        let press_dy = if pressed { 1.0 } else { 0.0 };

        if let Some(ic) = icon {
            if tool_slot && active && !empty_hook {
                let badge = (rect.h - 10.0).min(38.0);
                let bx = (rect.x + ((rect.w - badge - 34.0) * 0.5 - 4.0).max(4.0)).max(rect.x + 4.0);
                p.paper_sheet(
                    Rect::new(bx, rect.y + (rect.h - badge) * 0.5 - 1.0 + press_dy, badge, badge),
                    6.0,
                    p.colors.card,
                    1.2,
                );
            }
            let side = if vertical {
                20.0
            } else if tool_slot {
                (rect.h - 12.0).min(rect.w * 0.40).min(36.0)
            } else {
                15.0
            };
            let ix = if vertical {
                rect.x + (rect.w - side) * 0.5
            } else if tool_slot {
                rect.x + ((rect.w - side - 34.0) * 0.5 - 3.0).max(5.0)
            } else {
                rect.x + 8.0
            };
            let iy = (if vertical {
                rect.y + 5.0
            } else {
                rect.y + (rect.h - side) * 0.5 - 1.0
            }) + press_dy;
            let tint = if !tool_slot {
                Some(if !available {
                    p.colors.muted
                } else if active {
                    p.colors.on_ink
                } else {
                    p.colors.ink
                })
            } else if empty_hook {
                Some(p.colors.on_ink)
            } else {
                None
            };
            let op_a = if empty_hook {
                0.34
            } else if available {
                1.0
            } else {
                0.52
            };
            p.draw_icon(Rect::new(ix, iy, side, side), ic, tint, op_a);
        }

        let tx = if icon.is_some() && !vertical {
            if tool_slot {
                rect.x + rect.w * 0.45
            } else {
                rect.x + 24.0
            }
        } else {
            rect.x + 2.0
        };
        let tw = (rect.x + rect.w - tx - if tool_slot { 4.0 } else { 2.0 }).max(4.0);
        let ty = (if vertical { rect.y + 23.0 } else { rect.y }) + press_dy;
        let th = (rect.y + rect.h - ty - 2.0).max(4.0);
        let fs = if tool_slot { 14.0 } else { 12.0 };
        let color = if !available {
            p.colors.muted
        } else if active {
            p.colors.on_ink
        } else {
            p.colors.label
        };
        p.draw_text(
            Rect::new(tx, ty, tw, th),
            label,
            fs,
            active || tool_slot,
            color,
            Align::Center,
            Align::Center,
            false,
        );
        self.push_click(rect, op, available);
    }

    fn draw_pattern_strip(&mut self, p: &mut PaintSurface<'_>, rect: Rect) {
        let len = self.bench.patterns.len();
        let current = self.bench.pattern_index;
        let mut track = rect;
        if len as f32 * 30. > rect.w {
            for (x, label, delta) in [(rect.x, "‹", -1), (rect.x + rect.w - 20., "›", 1)] {
                let arrow = Rect::new(x, rect.y, 20., rect.h);
                p.draw_button_shell(arrow, false, self.control_hover(arrow), false, true);
                p.draw_text(arrow, label, 19., true, p.colors.ink, Align::Center, Align::Center, false);
                self.push_click(arrow, ClickOp::StepPattern(delta), true);
            }
            track = Rect::new(rect.x + 22., rect.y, rect.w - 44., rect.h);
        }
        p.draw_recess(track, false);
        let stamp = (len == 0).then(|| self.bench.active_stamp_path()).flatten();
        if len == 0 && stamp.is_none() {
            p.draw_icon(Rect::new(track.x + 7., track.y + 6., 16., 16.),
                IconId::PatternTool, Some(p.colors.secondary), 0.85);
            p.draw_text(Rect::new(track.x + 29., track.y, track.w - 32., track.h),
                tr(self.settings.english, "暂无图案", "No images"), 11., false,
                p.colors.secondary, Align::Start, Align::Center, false);
            return;
        }

        let count = ((track.w / 26.) as usize).max(1).min(len.max(1));
        let first = (current.unwrap_or(0) / count * count).min(len.saturating_sub(count));
        let pitch = (track.w / count as f32).min(38.);
        for index in first..(first + count).min(len.max(1)) {
            let target = Rect::new(track.x + pitch * (index - first) as f32, track.y, pitch, track.h);
            let selected = current == Some(index);
            let tile = Rect::new(target.x + 1.5, target.y + 1., target.w - 3., target.h - 2.);
            p.draw_button_shell(tile, selected, len > 0 && self.control_hover(target), false, true);
            let inset = if selected { 2.5 } else { 4. };
            let face = Rect::new(tile.x + inset, tile.y + inset, tile.w - inset * 2., tile.h - inset * 2.);
            // Keep transparent images legible on both themes. Never resize the
            // original again while painting the same strip or dragging a cap.
            let path = stamp.as_ref().unwrap_or_else(|| &self.bench.patterns[index]);
            let bitmap = self.thumbnails.entry(path.clone()).or_insert_with(|| {
                let Ok(image) = image::open(path) else { return Bitmap::empty() };
                let thumb = image.thumbnail(80, 80).into_rgba8();
                Bitmap::from_rgba8(thumb.width(), thumb.height(), &thumb)
            });
            if bitmap.is_empty() {
                p.draw_text(face, "?", 12., true, p.colors.secondary, Align::Center, Align::Center, false);
            } else {
                p.paper_sheet(face, 2., 0xffc9ccce, 0.);
                p.draw_bitmap_contain(face, bitmap, 1.);
            }
            if selected {
                p.paper_disc(tile.x + tile.w - 3., tile.y + 3., 3.2, 0xffff8a46, 1.);
            }
            if len > 0 {
                self.widgets.push(HitWidget {
                    rect: target,
                    kind: WidgetKind::ScrollStep {
                        op_up: ClickOp::StepPattern(-1), op_down: ClickOp::StepPattern(1),
                        click: ClickOp::IndexAction(BenchIndexAction::Pattern, index),
                        available: !bitmap.is_empty(),
                    },
                });
            }
        }
        if stamp.is_some() {
            p.draw_text(Rect::new(track.x + pitch + 4., track.y, track.w - pitch - 6., track.h),
                tr(self.settings.english, "当前图层", "Layer"), 11., false,
                p.colors.secondary, Align::Start, Align::Center, false);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_choice_trigger(
        &mut self,
        p: &mut PaintSurface<'_>,
        rect: Rect,
        choices: &[String],
        current: i32,
        placeholder: &str,
        open: bool,
        toggle_op: ClickOp,
        is_layout: bool,
    ) {
        let hovered = self.control_hover(rect);
        let pressed = hovered
            && self
                .primary_down_at
                .is_some_and(|(px, py)| rect.contains(px, py));
        p.draw_button_shell(rect, open, hovered, pressed, true);
        let txt = if current >= 0 && (current as usize) < choices.len() {
            choices[current as usize].as_str()
        } else {
            placeholder
        };
        p.draw_text(
            Rect::new(rect.x + 9.0, rect.y, rect.w - 26.0, rect.h - 2.0),
            txt,
            12.0,
            true,
            if open { p.colors.on_ink } else { p.colors.label },
            Align::Start,
            Align::Center,
            false,
        );
        p.draw_chevron(
            rect.x + rect.w - 15.0,
            rect.y + (rect.h - 5.0) * 0.5 - 1.0,
            open,
            if open { p.colors.on_ink } else { p.colors.secondary },
        );
        let len = choices.len();
        let prev = step_index(current, -1, len);
        let next = step_index(current, 1, len);
        let mk = |idx| {
            if is_layout {
                ClickOp::SelectLayout(idx)
            } else {
                ClickOp::SelectMaterialFilter(idx)
            }
        };
        self.widgets.push(HitWidget {
            rect,
            kind: WidgetKind::ScrollStep {
                op_up: if len > 1 { mk(prev) } else { ClickOp::Noop },
                op_down: if len > 1 { mk(next) } else { ClickOp::Noop },
                click: toggle_op,
                available: true,
            },
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_dial(
        &mut self,
        p: &mut PaintSurface<'_>,
        rect: Rect,
        title: &str,
        unit: &str,
        value: f32,
        min: f32,
        max: f32,
        available: bool,
        target: DialTarget,
    ) {
        let hovered = available && self.control_hover(rect);
        let side = (rect.h - 4.0)
            .clamp(28.0, 32.0)
            .min((rect.w - 35.).max(19.));
        let cx = rect.x + side * 0.5;
        let cy = rect.y + rect.h * 0.5;
        let alpha = if available { 1.0 } else { 0.5 };
        p.paper_disc(
            cx,
            cy,
            side * 0.5,
            with_alpha(if hovered { p.colors.dial_hover } else { p.colors.dial_base }, alpha),
            if available { 1.6 } else { 0.0 },
        );
        let in_r = (side - 5.0) * 0.5;
        p.paper_disc(
            cx,
            cy - 0.5,
            in_r,
            with_alpha(p.colors.dial, alpha),
            if available && hovered { 1.8 } else { 1.0 },
        );

        let frac = ((value - min) / (max - min).max(0.001)).clamp(0.0, 1.0);
        let deg = -140.0 + 280.0 * frac;
        let (sin, cos) = deg.to_radians().sin_cos();
        let dot_dist = in_r * 2.0 * 0.31;
        p.paper_disc(
            cx + sin * dot_dist,
            cy - 0.5 - cos * dot_dist,
            2.6,
            with_alpha(p.colors.ink, alpha),
            0.0,
        );

        let tx = rect.x + side + 4.0;
        let tw = (rect.w - side - 1.0).max(16.0);
        p.draw_text(
            Rect::new(tx, rect.y, tw, rect.h * 0.5),
            title,
            11.0,
            false,
            with_alpha(p.colors.secondary, alpha),
            Align::Start,
            Align::Center,
            false,
        );
        let val_txt = format!("{}{}", value.round() as i32, unit);
        p.draw_text(
            Rect::new(tx, rect.y + rect.h * 0.5, tw, rect.h * 0.5),
            &val_txt,
            12.0,
            true,
            with_alpha(p.colors.label, alpha),
            Align::Start,
            Align::Center,
            false,
        );
        self.widgets.push(HitWidget {
            rect,
            kind: WidgetKind::Dial {
                target,
                value,
                min,
                max,
                available,
            },
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_slider(
        &mut self,
        p: &mut PaintSurface<'_>,
        rect: Rect,
        value: f32,
        min: f32,
        max: f32,
        available: bool,
        target: SliderTarget,
    ) {
        self.draw_slider_clipped(p, rect, None, value, min, max, available, target);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_slider_clipped(
        &mut self,
        p: &mut PaintSurface<'_>,
        rect: Rect,
        clip: Option<Rect>,
        value: f32,
        min: f32,
        max: f32,
        available: bool,
        target: SliderTarget,
    ) {
        let alpha = if available { 1.0 } else { 0.48 };
        let track_x = rect.x + 6.0;
        let track_w = (rect.w - 52.0).max(24.0);
        let track_y = rect.y + (rect.h - 4.0) * 0.5;
        let slot = Rect::new(track_x - 1.0, track_y - 1.0, track_w + 2.0, 6.0);
        if available {
            p.paper_hole(slot, 3.0, p.colors.track, 1.4);
        } else {
            p.fill_round_rect(slot, 3.0, with_alpha(p.colors.track, alpha));
        }
        let frac = ((value - min) / (max - min).max(0.001)).clamp(0.0, 1.0);
        let fill_w = track_w * frac;
        if fill_w > 0.5 {
            p.paper_sheet(
                Rect::new(track_x, track_y, fill_w, 4.0),
                2.0,
                with_alpha(p.colors.ink, alpha),
                0.0,
            );
        }
        let thumb_cx = track_x + fill_w;
        let thumb_cy = rect.y + rect.h * 0.5;
        p.paper_disc(
            thumb_cx,
            thumb_cy,
            6.8,
            with_alpha(p.colors.button, alpha),
            if available { 1.8 } else { 0.0 },
        );
        p.paper_disc(thumb_cx, thumb_cy, 2.4, with_alpha(p.colors.ink, alpha), 0.0);

        let pct = format!("{}%", (value * 100.0).round() as i32);
        p.draw_text(
            Rect::new(rect.x + rect.w - 39.0, rect.y, 39.0, rect.h),
            &pct,
            11.0,
            true,
            with_alpha(p.colors.ink, alpha),
            Align::End,
            Align::Center,
            false,
        );
        let hit_r = Rect::new(rect.x, rect.y, (rect.w - 38.0).max(24.0), rect.h);
        let final_hit = match clip {
            Some(c) => clip_hit(hit_r, c),
            None => Some(hit_r),
        };
        if let Some(hr) = final_hit {
            self.widgets.push(HitWidget {
                rect: hr,
                kind: WidgetKind::Slider {
                    target,
                    track_x,
                    track_w,
                    value,
                    min,
                    max,
                    available,
                },
            });
        }
    }

    fn draw_readout(
        &mut self,
        p: &mut PaintSurface<'_>,
        rect: Rect,
        placeholder: &str,
        value: &str,
        id: FieldId,
    ) {
        let focused = self.active_field == Some(id);
        p.draw_recess(rect, focused);
        if value.is_empty() && !focused {
            p.draw_text(
                Rect::new(rect.x + 6.0, rect.y, rect.w - 10.0, rect.h),
                placeholder,
                12.0,
                false,
                p.colors.muted,
                Align::Start,
                Align::Center,
                false,
            );
        } else {
            let display = if focused {
                format!("{value}|")
            } else {
                value.to_owned()
            };
            p.draw_text(
                Rect::new(rect.x + 6.0, rect.y, rect.w - 12.0, rect.h),
                &display,
                12.0,
                false,
                p.colors.label,
                Align::Start,
                Align::Center,
                false,
            );
        }
        self.push_click(rect, ClickOp::FocusField(id), true);
    }

    fn active_ink(&self) -> (&str, FieldId) {
        if self.bench.dyeing() {
            if self.secondary_ink {
                (&self.bench.lettering.secondary, FieldId::LetteringSecondary)
            } else {
                (&self.bench.lettering.primary, FieldId::LetteringPrimary)
            }
        } else {
            (&self.bench.body_color, FieldId::SprayHex)
        }
    }

    fn apply_ink(&mut self, hex: &str) {
        if self.bench.dyeing() {
            let l = &mut self.bench.lettering;
            if self.secondary_ink {
                l.secondary = hex.into();
                if l.mix == 0. {
                    l.mix = 0.5;
                }
            } else {
                l.primary = hex.into();
            }
            l.edit();
        } else {
            self.bench.text_action(BenchTextAction::BodyColor, hex);
            self.finish_bench();
        }
    }

    fn hsv(&self) -> (f32, f32, f32) {
        let rgb = parse_hex_color(self.active_ink().0, 255).unwrap_or(0xffdae0e4);
        let [r, g, b] = [16, 8, 0].map(|shift| ((rgb >> shift) & 255u32) as f32 / 255.);
        let v = r.max(g).max(b);
        let d = v - r.min(g).min(b);
        if d == 0. {
            return (self.hue, 0., v);
        }
        let h = if v == r {
            (g - b) / d
        } else if v == g {
            2. + (b - r) / d
        } else {
            4. + (r - g) / d
        };
        (h.rem_euclid(6.) / 6., d / v, v)
    }

    fn spectrum(h: f32, s: f32, v: f32) -> u32 {
        let channel = |n: f32| {
            let k = (n + h * 6.) % 6.;
            ((v - v * s * k.min(4. - k).clamp(0., 1.)) * 255.).round() as u32
        };
        0xff000000 | channel(5.) << 16 | channel(3.) << 8 | channel(1.)
    }

    fn pick_ink(&mut self, r: Rect, hue: bool, x: f32, y: f32) {
        let (mut h, mut s, mut v) = self.hsv();
        let u = ((x - r.x) / r.w).clamp(0., 1.);
        let t = ((y - r.y) / r.h).clamp(0., 1.);
        if hue {
            h = t;
        } else {
            s = u;
            v = 1. - t;
        }
        self.hue = h;
        let rgb = Self::spectrum(h, s, v) & 0xffffff;
        self.apply_ink(&format!("#{rgb:06x}"));
    }

    fn draw_palette(&mut self, p: &mut PaintSurface<'_>, r: Rect) {
        let en = self.settings.english;
        let (h, s, v) = self.hsv();
        let (value, id) = self.active_ink();
        let value = value.to_owned();
        let tool = self.bench.tool_public();
        let gradient =
            tool == Tool::Color && self.bench.processing_spray_mode() == SprayMode::Gradient;
        let stops = self.bench.dyeing() || gradient;
        let active = if gradient {
            self.bench.gradient_end_selected()
        } else {
            self.secondary_ink
        };
        let hex_w = if r.w < 220. { 68. } else { 84. };
        let area = r.w - hex_w - 5.;
        if stops {
            let sw = (area - 4.) * 0.5;
            let colors = if gradient {
                self.bench.gradient_colors().map(str::to_owned)
            } else {
                [
                    self.bench.lettering.primary.clone(),
                    self.bench.lettering.secondary.clone(),
                ]
            };
            for (i, col) in colors.iter().enumerate() {
                let rect = Rect::new(r.x + (sw + 4.) * i as f32, r.y, sw, 24.);
                let end = i == 1;
                let label = match (gradient, end) {
                    (true, false) => tr(en, "起色", "From"),
                    (true, true) => tr(en, "终色", "To"),
                    (false, false) => tr(en, "主色", "Main"),
                    (false, true) => tr(en, "次色", "Alt"),
                };
                let on = active == end;
                let op = if gradient {
                    ClickOp::EditGradientStop(end)
                } else {
                    ClickOp::TextStop(end)
                };
                p.draw_button_shell(rect, on, self.control_hover(rect), false, true);
                p.paper_disc(rect.x + 11., rect.y + 12., 8., 0xfff5f5f2, 1.);
                p.paper_disc(
                    rect.x + 11.,
                    rect.y + 12.,
                    6.7,
                    parse_hex_color(col, 255).unwrap_or(0xFF2B3036),
                    0.,
                );
                p.draw_text(
                    Rect::new(rect.x + 20., rect.y, sw - 20., 24.),
                    label,
                    if sw < 54. { 10. } else { 11. },
                    true,
                    if on { p.colors.on_ink } else { p.colors.ink },
                    Align::Center,
                    Align::Center,
                    false,
                );
                self.push_click(rect, op, true);
            }
        } else {
            let label = if tool == Tool::Material {
                tr(en, "材质颜色", "Base color")
            } else {
                tr(en, "喷涂颜色", "Paint color")
            };
            p.paper_disc(
                r.x + 11.,
                r.y + 12.,
                10.,
                parse_hex_color(&value, 255).unwrap_or(0xffdae0e4),
                1.2,
            );
            p.draw_text(
                Rect::new(r.x + 27., r.y, area - 28., 24.),
                label,
                12.,
                true,
                p.colors.ink,
                Align::Start,
                Align::Center,
                false,
            );
        }
        self.draw_readout(
            p,
            Rect::new(r.x + r.w - hex_w, r.y, hex_w, 24.),
            tr(en, "原色", "Default"),
            &value,
            id,
        );
        let swatches = (r.w * 0.28).clamp(68., 95.);
        let board = Rect::new(r.x, r.y + 30., r.w - swatches - 30., r.h - 30.);
        let strip = Rect::new(board.x + board.w + 6., board.y, 16., board.h);
        for (rect, hue) in [(board, false), (strip, true)] {
            let width = if hue { 2 } else { 168 };
            let height = 96;
            let mut bmp = Bitmap {
                width,
                height,
                data: Vec::with_capacity((width * height) as usize),
            };
            for j in 0..height {
                let t = j as f32 / (height - 1) as f32;
                for i in 0..width {
                    bmp.data.push(if hue {
                        Self::spectrum(t, 1., 1.)
                    } else {
                        Self::spectrum(h, i as f32 / (width - 1) as f32, 1. - t)
                    });
                }
            }
            p.paper_swatch(rect, &bmp);
            self.widgets.push(HitWidget {
                rect,
                kind: WidgetKind::ColorField(hue),
            });
        }
        let (cx, cy) = (board.x + s * board.w, board.y + (1. - v) * board.h);
        p.paper_disc(cx, cy, 5., 0xffffffff, 1.);
        p.paper_disc(cx, cy, 3.2, Self::spectrum(h, s, v), 0.);
        p.paper_sheet(
            Rect::new(strip.x - 1., strip.y + h * strip.h - 1.5, strip.w + 2., 3.),
            1.,
            0xffffffff,
            1.,
        );
        let dx = swatches / 4.;
        let dy = board.h / 3.;
        for (i, hex) in COLOR_DOTS.iter().enumerate() {
            let cell = Rect::new(
                r.x + r.w - swatches + (i % 4) as f32 * dx,
                board.y + (i / 4) as f32 * dy,
                dx,
                dy,
            );
            let a = cell.x + dx / 2.;
            let b = cell.y + dy / 2.;
            let radius = (dx.min(dy) * 0.41).min(10.);
            if value.eq_ignore_ascii_case(hex) {
                p.paper_disc(a, b, radius + 1.6, p.colors.ink, 1.);
            }
            p.paper_disc(a, b, radius, parse_hex_color(hex, 255).unwrap(), 1.4);
            self.push_click(cell, ClickOp::Swatch(hex), true);
        }
    }

    fn draw_checkbox(
        &mut self,
        p: &mut PaintSurface<'_>,
        rect: Rect,
        label: &str,
        checked: bool,
        available: bool,
        op: ClickOp,
    ) {
        let alpha = if available { 1.0 } else { 0.48 };
        let box_r = Rect::new(rect.x, rect.y + (rect.h - 16.0) * 0.5, 16.0, 16.0);
        if checked {
            p.paper_sheet(box_r, 4.0, with_alpha(p.colors.ink, alpha), 1.0);
        } else {
            p.paper_hole(box_r, 4.0, with_alpha(p.colors.recess, alpha), 1.6);
        }
        if checked {
            p.draw_text(
                box_r,
                "✓",
                12.0,
                true,
                with_alpha(p.colors.on_ink, alpha),
                Align::Center,
                Align::Center,
                false,
            );
        }
        p.draw_text(
            Rect::new(rect.x + 22.0, rect.y, rect.w - 22.0, rect.h),
            label,
            12.0,
            false,
            with_alpha(p.colors.label, alpha),
            Align::Start,
            Align::Center,
            false,
        );
        self.push_click(rect, op, available);
    }

    fn draw_sheet(p: &mut PaintSurface<'_>, s: &Sheet) {
        let r = Rect::new(s.x, s.y, s.w, s.h);
        let radius = if s.kind == SheetKind::Preview {
            8.0
        } else {
            6.0
        };
        if s.kind != SheetKind::Label {
            // Sockets are holes punched through the sheet; every other kind
            // is a card laid on top of it.
            match s.kind {
                SheetKind::Socket => p.paper_hole(r, radius, p.colors.socket, 2.0),
                SheetKind::Preview => p.paper_sheet(r, radius, p.colors.card, 2.4),
                SheetKind::Popup => p.paper_sheet(r, radius, p.colors.sheet, 3.6),
                _ => p.paper_sheet(r, radius, p.colors.module, 1.6),
            }
            if s.invalid {
                p.paper_outline(r, radius, 2.0, p.colors.error);
            } else if s.selected {
                p.paper_outline(r, radius, 2.0, p.colors.ink);
            }
        }
        if !s.label.is_empty() {
            let th = if s.kind == SheetKind::Preview {
                28.0
            } else {
                (r.h - 4.0).max(4.0)
            };
            let align = if matches!(s.kind, SheetKind::Label | SheetKind::Socket) {
                Align::Center
            } else {
                Align::Start
            };
            let pad = if s.kind == SheetKind::Label { 0.0 } else { 6.0 };
            p.draw_text(
                Rect::new(r.x + pad, r.y + 2.0, (r.w - pad * 2.0).max(4.0), th),
                &s.label,
                if s.kind == SheetKind::Preview {
                    13.0
                } else {
                    11.0
                },
                s.kind == SheetKind::Preview,
                p.colors.ink,
                align,
                Align::Center,
                false,
            );
        }
        if !s.detail.is_empty() {
            p.draw_text(
                Rect::new(r.x + 8.0, r.y + r.h - 22.0, (r.w - 16.0).max(4.0), 18.0),
                &s.detail,
                11.0,
                false,
                p.colors.secondary,
                Align::Start,
                Align::Center,
                false,
            );
        }
    }

    fn draw_cap_face(p: &mut PaintSurface<'_>, data: &CapTile) {
        if data.hiding || data.w <= 0.0 || data.h <= 0.0 {
            return;
        }
        let unit = data.w.min(data.h);
        let press = if data.bare_switch { 0. } else { data.pressure };
        let r = Rect::new(
            data.x,
            data.y - data.lift + unit * 0.117 * press,
            data.w,
            data.h,
        );
        let radius = (r.h * 0.16).min(7.0);
        if data.on_board && !data.bare_switch {
            let shadow = (1. - press.clamp(0., 1.) * 0.83)
                * if data.transmission > 0. { 0.19 } else { 0.38 };
            p.fill_round_rect(
                Rect::new(
                    data.x + unit * 0.045,
                    data.y + unit * 0.13,
                    data.w - unit * 0.073,
                    data.h - unit * 0.125,
                ),
                unit * 0.11,
                with_alpha(0xff19212b, shadow),
            );
        }
        if data.bare_switch || (data.transmission > 0. && data.on_board) {
            let sw_w = r.w * 0.78;
            let sw_h = r.h * 0.78;
            let side = sw_w.min(sw_h);
            p.draw_icon(
                Rect::new(
                    r.x + (r.w - side) * 0.5,
                    r.y + (r.h - side) * 0.5,
                    side,
                    side,
                ),
                IconId::Switch,
                None,
                if data.bare_switch {
                    data.opacity
                } else {
                    data.opacity * data.transmission
                },
            );
        }
        if let Some(ref bmp) = data.bitmap {
            let dst = Rect::new(
                r.x - data.bitmap_pad_x,
                r.y - data.bitmap_pad_y,
                r.w + 2.0 * data.bitmap_pad_x,
                r.h + 2.0 * data.bitmap_pad_y,
            );
            p.draw_bitmap(dst, bmp, data.opacity);
        } else if !data.bare_switch {
            p.fill_round_rect(r, radius, with_alpha(0xFFCBD2D6, data.opacity));
            if !data.label.is_empty() {
                p.draw_text(
                    Rect::new(r.x + 2.0, r.y, (r.w - 4.0).max(2.0), r.h),
                    &data.label,
                    (r.h * 0.37).clamp(8.0, 14.0),
                    false,
                    with_alpha(0xFF262C32, data.opacity),
                    Align::Center,
                    Align::Center,
                    false,
                );
            }
        }
    }
}

fn cap_bounds(c: &CapTile) -> Rect {
    // Include rotated bitmap padding, selection stroke and bicubic filter support.
    let dx = c.bitmap_pad_x + 4.;
    let dy = c.bitmap_pad_y + 4.;
    Rect::new(c.x - dx, c.y - c.lift - dy, c.w + 2. * dx, c.h + 2. * dy)
}

fn clip_hit(a: Rect, b: Rect) -> Option<Rect> {
    let x = a.x.max(b.x);
    let y = a.y.max(b.y);
    let w = (a.x + a.w).min(b.x + b.w) - x;
    let h = (a.y + a.h).min(b.y + b.h) - y;
    (w > 0.0 && h > 0.0).then(|| Rect::new(x, y, w, h))
}
