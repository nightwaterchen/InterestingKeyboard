use super::{
    BenchState, Cap, Gesture, LAYOUTS, LONG_CAP_RATIO, Rect, Slot, TRAY_CUT,
    catalog::CatalogEntry,
    entries,
    layers::{TextRow, group_id, marks},
    layout,
    lettering::LetteringState,
    number, prepare_motion, text,
};
use crate::{SheetKind, Tab, Tool, canvas::Bitmap};
use keycap_profile::Profile;
use serde_json::Value;
use std::{
    collections::HashMap,
    io,
    ops::{Deref, DerefMut},
    sync::Arc,
};

#[derive(Clone, Default, PartialEq)]
pub struct CapTile {
    pub bare_switch: bool,
    pub pressure: f32,
    release_speed: f32,
    pub transmission: f32,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub label: String,
    pub bitmap: Option<Arc<Bitmap>>,
    pub bitmap_pad_x: f32,
    pub bitmap_pad_y: f32,
    pub selected: bool,
    pub lift: f32,
    pub hiding: bool,
    pub opacity: f32,
    pub on_board: bool,
    pub clip_top: f32,
    pub clip_bottom: f32,
}

#[derive(Clone, Default, PartialEq)]
pub struct Sheet {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub label: String,
    pub detail: String,
    pub kind: SheetKind,
    pub selected: bool,
    pub invalid: bool,
}

struct PatternFace {
    focus: Option<(Tool, usize)>,
    style: Value,
    legend: String,
    tile: CapTile,
    rotated: Option<(i32, CapTile)>,
}

type ImageKey = (String, String, u32, u32);

// Only the current and recently painted pages own thumbnail pixels. The
// lookup table can reuse them without extending the pages' lifetimes.
#[derive(Default)]
pub(crate) struct PreviewBatch {
    pub(crate) tiles: Vec<CapTile>,
    pending: HashMap<ImageKey, (Value, Vec<usize>)>,
}

impl PreviewBatch {
    fn add(
        &mut self,
        bench: &Bench,
        style: Value,
        label: String,
        rect: Rect,
        master: f32,
    ) -> ImageKey {
        let scale = (master / rect.w.min(rect.h).max(1.))
            .max(1.6)
            .min(1440. / rect.w.max(rect.h).max(1.));
        let w = (rect.w * scale).round().max(1.) as u32;
        let h = (rect.h * scale).round().max(1.) as u32;
        let key = (style.to_string(), label, w, h);
        let mut tile = CapTile {
            label: key.1.clone(),
            opacity: 1.,
            transmission: keycap_appearance::switch_transmission(&style),
            bitmap: bench
                .preview_images
                .get(&key)
                .and_then(std::sync::Weak::upgrade),
            ..Default::default()
        };
        tile.place(rect);
        if tile.bitmap.is_none() {
            self.pending
                .entry(key.clone())
                .or_insert_with(|| (style, Vec::new()))
                .1
                .push(self.tiles.len());
        }
        self.tiles.push(tile);
        key
    }

    /// At idle, yield to the message queue between 3D projections. The
    /// foreground uses the same queue and can reuse any completed image.
    pub(crate) fn render_next(&mut self, bench: &mut Bench) -> bool {
        let Some(key) = self.pending.keys().next().cloned() else {
            return false;
        };
        let (style, indices) = self.pending.remove(&key).unwrap();
        let image = bench
            .preview_images
            .get(&key)
            .and_then(std::sync::Weak::upgrade)
            .or_else(|| {
                let (_, ref label, w, h) = key;
                let bytes = keycap_appearance::render_workbench(
                    &style,
                    label,
                    w,
                    h,
                    &bench.state.files.dir,
                )
                .ok()?;
                let bitmap = Arc::new(Bitmap::from_rgba8(w, h, &bytes));
                bench.preview_images.insert(key, Arc::downgrade(&bitmap));
                Some(bitmap)
            });
        for index in indices {
            self.tiles[index].bitmap = image.clone();
        }
        true
    }
}

struct FaceImage {
    face: Arc<Bitmap>,
    upright: Option<Arc<Bitmap>>,
}

impl FaceImage {
    fn oriented(&mut self, rotate: bool) -> Arc<Bitmap> {
        if rotate {
            self.upright
                .get_or_insert_with(|| Arc::new(self.face.rotate90()))
                .clone()
        } else {
            self.face.clone()
        }
    }
}

pub struct Bench {
    state: BenchState,
    pub(super) history: super::history::History,
    pub lettering: LetteringState,
    pub(crate) typeset: Option<super::typeset::Draft>,
    /// Unapplied batch text, kept while its keys are not selected together.
    pub(super) typeset_stash: Option<super::typeset::Draft>,
    pub color_materials: Vec<String>,
    pub materials: Vec<String>,
    pattern_faces: Vec<Option<PatternFace>>,
    #[cfg(test)]
    pub(crate) stages: [std::time::Duration; 3],
    slot_rows: HashMap<String, usize>,
    returning: Option<(String, String)>,
    pub caps: Vec<CapTile>,
    pub sheets: Vec<Sheet>,
    pub popup_caps: Vec<CapTile>,
    pub popup_sheets: Vec<Sheet>,
    pub pattern_caps: Vec<CapTile>,
    pub pattern_dragged: Option<CapTile>,
    pub pattern_count: usize,
    pub pattern_selection: usize,
    pub pattern_moving: bool,
    pub prepare_insert: Option<CapTile>,
    pub prepare_motion_active: bool,
    pub floating: Option<CapTile>,
    hand_face: Option<CapTile>,
    board_images: HashMap<(String, String, String, u32, u32), (Arc<Bitmap>, f32)>,
    images: HashMap<ImageKey, FaceImage>,
    preview_images: HashMap<ImageKey, std::sync::Weak<Bitmap>>,
    // Reuse pending lettering across tab changes without caching the entire edit history.
    last_preview: Option<(ImageKey, FaceImage)>,
    insertion_rotation: Option<(usize, u32, Arc<Bitmap>)>,
    extraction_rotation: Option<(usize, u32, Arc<Bitmap>)>,
    tray_preview: Option<(Cap, usize)>,
    pub(super) hovered_font: Option<usize>,
    pub(crate) prepare_rows: [Option<usize>; 9],

    // Synced derived UI fields
    pub(super) prev_context: (Tool, bool, bool),
    pub modal_caption: &'static str,
    pub keyboard_active: bool,
    releasing: bool,
    pub layout_index: usize,
    pub page_label: String,
    pub selected_preview: Option<usize>,
    pub patterns: Vec<std::path::PathBuf>,
    pub pattern_index: Option<usize>,
    pub font_index: Option<usize>,
    pub effects: Vec<&'static str>,
    pub effect_index: usize,
    pub flat_cap: bool,
    pub at_station: bool,
    pub text_draft: String,
    pub font_size: f32,
    pub layer_rotation: f32,
    pub layer_scale: f32,
    pub layer_opacity: f32,
    pub body_color: String,
    pub color_material_index: Option<usize>,
    pub can_revert_spray: bool,
    pub layers: Vec<String>,
    pub layer_index: Option<usize>,
    pub thumbnails: Vec<Arc<Bitmap>>,
}

impl Deref for Bench {
    type Target = BenchState;

    fn deref(&self) -> &Self::Target {
        &self.state
    }
}

impl DerefMut for Bench {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.state
    }
}

impl Bench {
    pub fn open() -> io::Result<Self> {
        Self::open_in(&keycap_profile::user_dir())
    }

    pub fn open_in(dir: &std::path::Path) -> io::Result<Self> {
        let state = BenchState::open_in(dir)?;
        let titles: Vec<String> = state
            .profile
            .materials()
            .iter()
            .filter(|m| !matches!(text(m, "id", ""), "icon" | "custom"))
            .map(|m| text(m, "title", text(m, "id", "")).to_owned())
            .collect();
        let materials = std::iter::once("所有材质".to_owned())
            .chain(titles)
            .collect();
        let color_materials = state
            .finishes()
            .map(|(_, label, _)| label.to_owned())
            .collect();
        let prev_context = (state.processing.tool, false, false);
        let mut bench = Self {
            history: Default::default(),
            state,
            lettering: LetteringState::default(),
            typeset: None,
            typeset_stash: None,
            color_materials,
            materials,
            pattern_faces: Vec::new(),
            #[cfg(test)]
            stages: [std::time::Duration::ZERO; 3],
            slot_rows: HashMap::new(),
            returning: None,
            caps: Vec::new(),
            sheets: Vec::new(),
            popup_caps: Vec::new(),
            popup_sheets: Vec::new(),
            pattern_caps: Vec::new(),
            pattern_dragged: None,
            pattern_count: 0,
            pattern_selection: 0,
            pattern_moving: false,
            prepare_insert: None,
            prepare_motion_active: false,
            floating: None,
            hand_face: None,
            board_images: HashMap::new(),
            images: HashMap::new(),
            preview_images: HashMap::new(),
            last_preview: None,
            insertion_rotation: None,
            extraction_rotation: None,
            tray_preview: None,
            hovered_font: None,
            prepare_rows: [None; 9],
            prev_context,
            modal_caption: "",
            keyboard_active: true,
            releasing: false,
            layout_index: 0,
            page_label: String::new(),
            selected_preview: None,
            patterns: Vec::new(),
            pattern_index: None,
            font_index: None,
            effects: Vec::new(),
            effect_index: 0,
            flat_cap: false,
            at_station: false,
            text_draft: String::new(),
            font_size: 30.0,
            layer_rotation: 0.0,
            layer_scale: 1.0,
            layer_opacity: 1.0,
            body_color: String::new(),
            color_material_index: None,
            can_revert_spray: false,
            layers: Vec::new(),
            layer_index: None,
            thumbnails: Vec::new(),
        };
        bench.sync();
        Ok(bench)
    }

    pub(crate) fn font_choices(&self) -> &[(String, String)] {
        &self.state.processing.fonts
    }

    pub fn english(&self) -> bool {
        self.profile.data["ui_language"] == "en"
    }

    pub fn take_flight(&mut self) -> Option<(CapTile, Rect, Rect)> {
        let (cap, start, end) = self.state.hand.flight.take()?;
        self.finish_return();
        // Take the original aspect ratio, even when leaving a narrow upright
        // tray pocket. Re-rasterizing at pocket dimensions stalls the first frame.
        let mounted = cap
            .origin
            .as_ref()
            .and_then(|origin| self.slot_rows.get(&origin.slot))
            .and_then(|&row| self.caps.get(row))
            .filter(|c| c.bitmap.is_some())
            .cloned();
        let mut tile = if let Some(mounted) = mounted {
            let mut copy = self.tile(None, &cap.legend, start, false);
            copy.bitmap = mounted.bitmap;
            copy.transmission = mounted.transmission;
            copy
        } else {
            self.tile(Some(&cap.style), &cap.legend, end, false)
        };
        tile.place(start);
        if let Some(origin) = cap.origin {
            self.returning = Some((cap.layout, origin.slot));
            self.update_destination(true);
        }
        Some((tile, start, end))
    }

    // The profile is already updated. Keep the switch exposed until the
    // moving cap reaches it, including across other UI redraws in between.
    fn update_destination(&mut self, flying: bool) -> bool {
        let Some((layout, id)) = self.returning.take() else {
            return false;
        };
        let row = self.slot_rows.get(&id).copied();
        let slot = self
            .state
            .board_state
            .slots
            .iter()
            .find(|s| s.id == id && self.state.layout == layout)
            .cloned();
        if flying {
            self.returning = Some((layout, id));
        }
        if let (Some(row), Some(slot)) = (row, slot) {
            self.caps[row] = self.board_tile(&slot);
            return true;
        }
        false
    }

    pub fn return_target(&self) -> Option<Rect> {
        let (layout, id) = self.returning.as_ref()?;
        if layout != &self.state.layout {
            return None;
        }
        self.state
            .board_state
            .slots
            .iter()
            .find(|s| s.id == *id)
            .map(|s| s.rect)
    }

    pub fn finish_return(&mut self) -> bool {
        self.update_destination(false)
    }

    pub fn pickup_pending(&self) -> bool {
        matches!(self.state.hand.gesture, Some(Gesture::Candidate { .. }))
    }

    pub fn lifting_from_tray(&self) -> bool {
        matches!(
            self.state.hand.gesture,
            Some(Gesture::Candidate {
                hit: super::Hit::Tray(_),
                ..
            })
        )
    }

    pub fn preparation_count(&self) -> usize {
        self.state.prepare_box.cells.iter().flatten().count()
    }

    pub fn preparation_tiles(&self) -> (&[Sheet], &[CapTile]) {
        // tray_models appends the nine sockets and their occupied faces first.
        let cells = &self.state.prepare_box.cells;
        (
            &self.sheets[..cells.len()],
            &self.caps[..cells.iter().flatten().count()],
        )
    }

    pub fn lifting_from_board(&self) -> bool {
        matches!(
            self.state.hand.gesture,
            Some(Gesture::Candidate {
                hit: super::Hit::Key(_),
                ..
            })
        )
    }

    pub fn update_float(&mut self) {
        if std::mem::take(&mut self.state.hand.face_changed) {
            self.hand_face = None;
        }
        if let Some(frame) = self.state.long_hand_frame() {
            let cap = self.state.hand.held.as_ref().unwrap().clone();
            self.floating = Some(self.prepare_tile(&cap, frame, true));
            self.sync_prepare_motion();
            return;
        }
        self.sync_prepare_motion();
        let Some(cap) = self.state.hand.held.as_ref() else {
            self.hand_face = None;
            self.floating = None;
            return;
        };
        let rect = self.state.hand.hand_rect(cap);
        let mut tile = if let Some(tile) = &self.hand_face {
            tile.clone()
        } else {
            let cap = cap.clone();
            let tile = self.tile(Some(&cap.style), &cap.legend, rect, false);
            self.hand_face = Some(tile.clone());
            tile
        };
        tile.x = rect.x;
        tile.y = rect.y;
        tile.opacity = 0.93;
        self.floating = Some(tile);
    }

    pub fn update_painted(&mut self) -> bool {
        if !matches!(self.state.hand.gesture, Some(Gesture::Paint(_))) {
            return false;
        }
        let painted = std::mem::take(&mut self.state.hand.paint_updates);
        let affected: Vec<_> = self
            .state
            .board_state
            .slots
            .iter()
            .filter(|slot| painted.contains(&slot.binding))
            .cloned()
            .collect();
        for slot in affected {
            if let Some(row) = self.slot_rows.get(&slot.id).copied() {
                let tile = self.board_tile(&slot);
                if row < self.caps.len() {
                    self.caps[row] = tile;
                }
            }
        }
        self.update_float();
        true
    }

    fn sheet(rect: Rect, title: impl Into<String>, kind: SheetKind) -> Sheet {
        Sheet {
            x: rect.x,
            y: rect.y,
            w: rect.w,
            h: rect.h,
            label: title.into(),
            kind,
            ..Default::default()
        }
    }

    pub(crate) fn tile(
        &mut self,
        style: Option<&Value>,
        legend: &str,
        rect: Rect,
        rotate: bool,
    ) -> CapTile {
        let mut tile = CapTile {
            x: rect.x,
            y: rect.y,
            w: rect.w,
            h: rect.h,
            label: legend.into(),
            opacity: 1.0,
            ..Default::default()
        };
        let Some(style) = style else { return tile };
        tile.transmission = keycap_appearance::switch_transmission(style);
        let (w, h) = if rotate {
            (rect.h, rect.w)
        } else {
            (rect.w, rect.h)
        };
        // During batch editing render for the current zoom. Apply and the
        // ordinary picker still use the full size master image.
        let edge = if self.typeset.is_some() && style.get("_preview").is_some() {
            72.
        } else {
            160.
        };
        let scale = (edge / w.min(h).max(1.))
            .max(1.6)
            .min(1440. / w.max(h).max(1.));
        let (rw, rh) = (
            (w * scale).round().max(1.) as u32,
            (h * scale).round().max(1.) as u32,
        );
        let key = (style.to_string(), legend.to_owned(), rw, rh);
        let preview = style.get("_preview").is_some();
        let cached = if preview {
            self.last_preview
                .as_mut()
                .filter(|(old, _)| old == &key)
                .map(|(_, bitmap)| bitmap)
        } else {
            self.images.get_mut(&key)
        };
        if let Some(image) = cached {
            tile.bitmap = Some(image.oriented(rotate));
            return tile;
        }
        if let Ok(bytes) =
            keycap_appearance::render_workbench(style, legend, rw, rh, &self.state.files.dir)
        {
            let mut image = FaceImage {
                face: Arc::new(Bitmap::from_rgba8(rw, rh, &bytes)),
                upright: None,
            };
            tile.bitmap = Some(image.oriented(rotate));
            if preview {
                self.last_preview = Some((key, image));
            } else if style.get("spray").is_none() || !self.state.spray_active() {
                if self.images.len() >= 384 {
                    self.images.clear();
                }
                self.images.insert(key, image);
            }
        }
        tile
    }

    pub fn replace_profile(&mut self, profile: Profile) {
        if !self.state.profile.same_caps(&profile) {
            self.last_preview = None;
            self.board_images.clear();
            self.state.catalog.cache_key = None;
        }
        self.state.profile = profile;
    }

    fn board_tile(&mut self, slot: &Slot) -> CapTile {
        let pending = self.state.board_state.waiting_key.as_deref() == Some(&slot.id);
        let empty = pending
            || self
                .returning
                .as_ref()
                .is_some_and(|(layout, id)| layout == &self.state.layout && id == &slot.id)
            || self.state.is_lifted(&slot.id)
            || self.state.suppressed(slot)
            || slot.binding.is_empty();
        let mut tile = self.tile(None, "", slot.rect, false);
        if empty {
            tile.bare_switch = layout::is_keyboard(&self.state.layout);
        } else {
            let id = self.state.profile.data["assignments"][&self.state.layout][&slot.binding]
                .as_str()
                .unwrap_or_default();
            let key = (
                self.state.layout.clone(),
                slot.binding.clone(),
                id.to_owned(),
                quantize(slot.fitted.w),
                quantize(slot.fitted.h),
            );
            if let Some(bitmap) = self.board_images.get(&key) {
                tile.bitmap = Some(bitmap.0.clone());
                tile.transmission = bitmap.1;
            } else {
                let style = self
                    .state
                    .profile
                    .style(&self.state.layout, &slot.binding)
                    .unwrap_or_else(|| keycap_profile::default_cap_style(&slot.binding));
                // Use the same dimension fields as pick() so a drag can reuse the mounted face.
                let cap = self.state.new_cap(style, slot);
                tile = self.tile(Some(&cap.style), &slot.legend, slot.fitted, false);
                if let Some(ref bmp) = tile.bitmap {
                    if self.board_images.len() >= 384 {
                        self.board_images.clear();
                    }
                    self.board_images
                        .insert(key, (bmp.clone(), tile.transmission));
                }
            }
        }
        tile.selected = pending;
        tile.on_board = true;
        tile.place(slot.rect);
        tile.pressure = super::geometry::edge_pressure(slot.rect, self.state.board_state.board());
        tile
    }

    pub fn board_animating(&self) -> bool {
        self.releasing || self.state.board_state.zooming()
    }

    pub(crate) fn can_pan(&self, x: f32, y: f32) -> bool {
        self.keyboard_active
            && self.state.tab == Tab::Layout
            && self.state.hand.held.is_none()
            && self.state.hand.tool.is_none()
            && self.state.hand.gesture.is_none()
            && self.state.hit(x, y) == super::Hit::Board
    }

    pub(crate) fn pan_by(&mut self, dx: f32, dy: f32) {
        self.state.board_state.pan_by(dx, dy);
        self.tick_board(0.);
    }

    pub fn tick_board(&mut self, dt: f32) {
        let board = &mut self.state.board_state;
        board.advance_zoom(dt);
        let frame = board.board();
        self.releasing = false;
        let dt = dt.clamp(0., 0.08);
        for (slot, tile) in board
            .slots
            .iter()
            .zip(self.caps.iter_mut().filter(|c| c.on_board))
        {
            tile.place(slot.rect);
            let goal = super::geometry::edge_pressure(slot.rect, frame);
            // The lip pushes the switch directly. Only the return stroke is free to oscillate.
            if goal > tile.pressure && goal > 0. {
                tile.pressure = goal;
                tile.release_speed = 0.;
            } else if (goal - tile.pressure).abs() + tile.release_speed.abs() * 0.02 > 0.002 {
                let (sin, cos) = (38. * dt).sin_cos();
                let d = tile.pressure - goal;
                let v = tile.release_speed;
                let decay = (-28. * dt).exp();
                tile.pressure = goal + decay * (d * cos + (v + 28. * d) / 38. * sin);
                tile.release_speed = decay * (v * cos - (2228. * d + 28. * v) / 38. * sin);
                self.releasing = true;
            } else {
                tile.pressure = goal;
                tile.release_speed = 0.;
            }
        }
    }

    fn board_models(&mut self, sheets: &mut Vec<Sheet>, caps: &mut Vec<CapTile>) {
        #[cfg(test)]
        let time = std::time::Instant::now();
        let panels = self.state.rebuild_board();
        for panel in panels {
            let mut sheet = Self::sheet(panel.rect, panel.title, panel.kind);
            sheet.selected = panel.selected;
            sheet.invalid = panel.invalid;
            sheets.push(sheet);
        }
        #[cfg(test)]
        {
            self.stages[0] = time.elapsed();
        }
        #[cfg(test)]
        let styles_time = std::time::Instant::now();
        self.slot_rows.clear();
        let slots = std::mem::take(&mut self.state.board_state.slots);
        caps.reserve(slots.len());
        for slot in &slots {
            self.slot_rows.insert(slot.id.clone(), caps.len());
            caps.push(self.board_tile(slot));
        }
        self.state.board_state.slots = slots;
        #[cfg(test)]
        {
            self.stages[1] = styles_time.elapsed();
        }
    }

    fn tray_models(&mut self, sheets: &mut Vec<Sheet>, caps: &mut Vec<CapTile>) {
        for i in 0..9 {
            let rect = self.state.board_state.tray_rect(i);
            sheets.push(Self::sheet(rect, "", SheetKind::Socket));
            if let Some(cap) = self.state.prepare_box.cells[i].clone() {
                let long = cap.ratio > LONG_CAP_RATIO;
                let mut face = self.tile(
                    Some(&cap.style),
                    &cap.legend,
                    self.state.board_state.tray_face(i, &cap),
                    long,
                );
                if long {
                    face.clip_bottom = TRAY_CUT;
                    face.clip_top = 0.;
                    face.lift = self.state.prepare_box.motion.lift_at(i);
                    face.hiding = self.state.prepare_box.motion.inserting(i);
                    self.prepare_rows[i] = Some(caps.len());
                }
                caps.push(face);
            }
        }
    }

    fn catalog_models(&mut self, sheets: &mut Vec<Sheet>, caps: &mut PreviewBatch) {
        for entry in self.state.catalog_page() {
            match entry {
                CatalogEntry::Label(rect, title) => {
                    sheets.push(Self::sheet(rect, title, SheetKind::Label))
                }
                CatalogEntry::Cap(index, x, y) => self.catalog_tile(index, x, y, sheets, caps),
            }
        }
    }

    fn catalog_tile(
        &mut self,
        index: usize,
        x: f32,
        y: f32,
        sheets: &mut Vec<Sheet>,
        caps: &mut PreviewBatch,
    ) {
        let Some(cap) = self.state.catalog.cap(index, &self.state.layout) else {
            return;
        };
        let cell_w = self
            .state
            .catalog
            .visible
            .iter()
            .find(|(i, _)| *i == index)
            .map_or(78., |(_, r)| r.w);
        let box_h = super::geometry::PREVIEW_SIDE;
        let box_w = (cell_w - 10.).max(box_h);
        let h = box_h.min(box_w / cap.ratio);
        let w = h * cap.ratio;
        let rect = Rect::new(x + (cell_w - w) / 2., y + (box_h - h) / 2., w, h);
        sheets.push(Self::sheet(
            Rect::new(x, y + 55., cell_w, 19.),
            text(&cap.style, "title", ""),
            SheetKind::Label,
        ));
        caps.add(self, cap.style, cap.legend, rect, 160.);
    }

    pub(crate) fn saved_presets_only(&self) -> bool {
        self.state.presets.saved_only
    }

    pub(crate) fn page_buttons(&self) -> (bool, bool) {
        let catalog = &self.state.catalog;
        (catalog.page > 0, catalog.page + 1 < catalog.pages)
    }

    fn preset_models(&mut self, sheets: &mut Vec<Sheet>, caps: &mut PreviewBatch) {
        self.state.prepare_preview_page();
        if self.saved_presets_only() && self.state.presets.previews.is_empty() {
            let message = if self.english() {
                "No saved presets yet"
            } else {
                "还没有自定义预设"
            };
            sheets.push(Self::sheet(self.state.board_state.board(), message, SheetKind::Label));
        }
        for (index, rect) in self.state.presets.visible.clone() {
            let preview = self.state.presets.previews[index].clone();
            let mut sheet = Self::sheet(rect, preview.title, SheetKind::Preview);
            sheet.selected =
                self.state.presets.selected.as_deref() == preview.data["id"].as_str();
            sheet.detail = text(
                &preview.data,
                "hint",
                if preview.saved {
                    "本地保存"
                } else {
                    "内置预设"
                },
            )
            .into();
            sheets.push(sheet);
            self.preview_keys(
                &preview.data,
                Rect::new(rect.x + 10., rect.y + 31., rect.w - 20., rect.h - 56.),
                caps,
            );
        }
    }

    fn preview_keys(&mut self, preset: &Value, rect: Rect, caps: &mut PreviewBatch) {
        let layout = text(preset, "layout_id", "full_104");
        if !LAYOUTS.iter().any(|(known, _)| *known == layout) {
            return;
        }
        let modules = layout::modules(layout, &preset["extra_keys"], &preset["instances"]);
        let Some(bounds) = modules.iter().map(|m| m.rect).reduce(Rect::union) else {
            return;
        };
        let fit = (rect.w / bounds.w).min(rect.h / bounds.h);
        let assignments = match text(preset, "target", "") {
            "mouse" => &preset["mouse_assignments"],
            "gamepad" => &preset["gamepad_assignments"][layout],
            _ => &preset["assignments"],
        };
        // A preset repeats a few finishes across many equal-size keys.
        // Resolve them once per card, including the fallback binding when
        // there is no assigned style.
        let mut faces: HashMap<_, (usize, ImageKey)> = HashMap::new();
        for (module, key) in modules
            .iter()
            .flat_map(|m| m.keys.iter().map(move |k| (m, k)))
        {
            let x =
                rect.x + (rect.w - bounds.w * fit) * 0.5 + (module.rect.x + key.x - bounds.x) * fit;
            let y =
                rect.y + (rect.h - bounds.h * fit) * 0.5 + (module.rect.y + key.y - bounds.y) * fit;
            let id = text(
                assignments,
                &key.id,
                super::presets::rule(&preset["rules"], &key.id, &key.group),
            );
            let rect = Rect::new(
                x,
                y,
                (key.w * fit - 0.8).max(2.),
                (key.h * fit - 0.8).max(2.),
            );
            let style = preset["custom_styles"][layout]
                .get(id)
                .or_else(|| self.state.profile.style_by_id(layout, id));
            let fallback = style.is_none().then_some(key.id.as_str());
            let cache_key = (id, fallback, rect.w.to_bits(), rect.h.to_bits());
            if let Some((index, image_key)) = faces.get(&cache_key) {
                let mut tile = caps.tiles[*index].clone();
                tile.place(rect);
                if let Some((_, indices)) = caps.pending.get_mut(image_key) {
                    indices.push(caps.tiles.len());
                }
                caps.tiles.push(tile);
                continue;
            }
            let style = style
                .cloned()
                .unwrap_or_else(|| keycap_profile::default_cap_style(&key.id));
            // Only the miniature on the card uses a smaller supersampled
            // projection. A picked or installed key still uses its full master.
            let index = caps.tiles.len();
            let image_key = caps.add(self, style, String::new(), rect, 48.);
            faces.insert(cache_key, (index, image_key));
        }
    }

    pub(crate) fn can_pan_tray(&self, x: f32, y: f32) -> bool {
        self.state.hand.held.is_none()
            && self.state.hand.tool.is_none()
            && self.state.hit(x, y) == super::Hit::PatternSurface
            && self.state.board_state.tray_scale() > 1.
    }

    pub(crate) fn pan_tray(&mut self, dx: f32, dy: f32) {
        self.state.board_state.pan_tray(dx, dy);
        self.sync_pattern_tray();
    }

    pub(crate) fn zoom_station(&mut self, steps: f32, x: f32, y: f32) -> bool {
        let before = self.state.board_state.tray_scale();
        self.state.board_state.zoom_tray(steps, x, y);
        if before == self.state.board_state.tray_scale() || self.pattern_count == 0 {
            return false;
        }
        self.sync_pattern_tray();
        true
    }

    pub fn sync_station_face(&mut self) {
        self.tray_preview = None;
        self.sync_pattern_tray();
    }

    pub(super) fn show_station(&mut self, mut cap: Cap, layer: usize) {
        cap.style["_preview"] = Value::Bool(true);
        self.tray_preview = Some((cap, layer));
        self.sync_pattern_tray();
    }

    pub fn set_cap_flat(&mut self, flat: bool) {
        self.state.set_cap_flat(flat);
    }

    pub fn sync(&mut self) {
        if std::mem::take(&mut self.state.board_state.refresh_images) {
            self.board_images.clear();
        }
        let mut sheets = Vec::new();
        let mut caps = Vec::new();
        self.state.catalog.visible.clear();
        self.state.presets.visible.clear();
        self.prepare_rows.fill(None);
        self.tray_preview = None;
        self.hovered_font = None;
        self.tray_models(&mut sheets, &mut caps);
        self.board_models(&mut sheets, &mut caps);
        self.state.hand.paint_updates.clear();
        self.caps = caps;
        self.sheets = sheets;
        self.sync_page();
        #[cfg(test)]
        let model_time = std::time::Instant::now();

        let cur_context = (
            self.state.processing.tool,
            self.state.held_tool().is_some(),
            self.state.processing.pattern_cap().is_some(),
        );
        let new_context = cur_context != self.prev_context;
        self.prev_context = cur_context;

        self.modal_caption = self.state.modal_caption();
        self.keyboard_active = layout::is_keyboard(&self.state.layout);
        self.layout_index = self.state.devices.iter().position(|d| d.layout == self.state.layout).unwrap_or(0);
        self.sync_controls(new_context);
        #[cfg(test)]
        {
            self.stages[2] = model_time.elapsed();
        }
    }

    pub(crate) fn scroll_page(&mut self, dy: f32, x: f32, y: f32) -> bool {
        let page = self.state.catalog.page;
        self.state.scroll(dy, x, y);
        if page == self.state.catalog.page {
            return false;
        }
        self.sync_page();
        true
    }

    /// Build the same page as a tab click without changing the visible
    /// catalogue, selection, page number, hit boxes or editing history.
    pub(crate) fn upcoming_page(
        &mut self,
        tab: Tab,
        page: usize,
    ) -> Option<(Vec<Sheet>, PreviewBatch)> {
        let previous = std::mem::replace(&mut self.state.tab, tab);
        let catalog = std::mem::take(&mut self.state.catalog);
        let presets = std::mem::take(&mut self.state.presets);
        self.state.catalog.page = page;
        let models = self.page_models();
        let valid = page < self.state.catalog.pages;
        self.state.presets = presets;
        self.state.catalog = catalog;
        self.state.tab = previous;
        valid.then_some(models)
    }

    fn page_models(&mut self) -> (Vec<Sheet>, PreviewBatch) {
        self.preview_images
            .retain(|_, image| image.strong_count() > 0);
        let mut front_sheets = Vec::new();
        let mut front_caps = PreviewBatch::default();
        if self.state.tab != Tab::Layout {
            front_sheets.push(Self::sheet(
                self.state.board_state.board(),
                "",
                SheetKind::Popup,
            ));
            match self.state.tab {
                Tab::Caps | Tab::Icons | Tab::Custom => {
                    self.catalog_models(&mut front_sheets, &mut front_caps)
                }
                _ => self.preset_models(&mut front_sheets, &mut front_caps),
            }
        }
        (front_sheets, front_caps)
    }

    fn sync_page(&mut self) {
        let (sheets, mut previews) = self.page_models();
        while previews.render_next(self) {}
        self.popup_sheets = sheets;
        self.popup_caps = previews.tiles;
        self.page_label = if self.state.tab == Tab::Presets || self.state.catalog.pages > 1 {
            format!(
                "{} / {}",
                self.state.catalog.page + 1,
                self.state.catalog.pages
            )
        } else {
            String::new()
        };
        let selected_preview = self.state.presets.previews.iter().position(|p| {
            self.state.presets.selected.as_deref() == p.data["id"].as_str()
                && p.data["id"].is_string()
        });
        self.selected_preview = selected_preview.filter(|_| self.state.tab == Tab::Presets);
    }

    fn sync_controls(&mut self, new_context: bool) {
        self.patterns = entries(&self.state.files.patterns["patterns"])
            .iter()
            .map(|v| self.state.files.pattern_source(text(v, "image_path", "")))
            .collect();
        self.pattern_index = entries(&self.state.files.patterns["patterns"])
            .iter()
            .position(|v| {
                self.state
                    .processing
                    .pattern
                    .as_ref()
                    .is_some_and(|p| p["id"] == v["id"])
            });
        self.sync_tools();
        let mut lettering = std::mem::take(&mut self.lettering);
        super::lettering::sync(&mut lettering, self, new_context);
        self.lettering = lettering;

        self.sync_layers();
        self.sync_typeset();
        self.sync_pattern_tray();
        self.update_float();
    }

    pub fn active_stamp_path(&self) -> Option<std::path::PathBuf> {
        let station = &self.state.processing;
        let index = station.layer[1];
        let stamp = if let Some(cap) = station.pattern_cap() {
            entries(&cap.style["stamps"]).get(index)?
        } else {
            *station.shared_layers().get(index)?
        };
        Some(self.state.files.pattern_source(stamp["image_path"].as_str()?))
    }

    fn sync_tools(&mut self) {
        let effects = self.state.available_effects();
        if !effects
            .iter()
            .any(|&(_, code)| code == self.state.processing.effect)
        {
            self.state.processing.effect = "print";
        }
        self.effects = effects.iter().map(|&(label, _)| label).collect();
        let no_style = Value::Null;
        let cap = self
            .state
            .processing
            .pattern_tray
            .items
            .iter()
            .find(|i| i.selected)
            .map(|i| &i.cap);
        let style = cap.map_or(&no_style, |cap| &cap.style);
        let layer_idx = self.state.processing.layer[self.state.processing.tool.layer_index()];
        let text_rows = self
            .state
            .processing
            .pattern_cap()
            .filter(|_| matches!(self.state.processing.tool, Tool::Text | Tool::Color))
            .map(Cap::text_rows);
        let records: Vec<&Value> = if self.state.processing.pattern_cap().is_none() {
            if matches!(self.state.processing.tool, Tool::Pattern | Tool::Effects) {
                self.state.processing.shared_layers()
            } else {
                vec![]
            }
        } else if let (Some(rows), Some(cap)) = (&text_rows, cap) {
            rows.iter().map(|&row| cap.text_record(row)).collect()
        } else {
            entries(&style[self.state.processing.layer_key()])
                .iter()
                .collect()
        };
        let record = records.get(layer_idx).copied().unwrap_or(&no_style);
        let record = if self.state.held_tool() == Some(Tool::Text) {
            self.state.processing.text_tool_draft().unwrap_or(record)
        } else {
            record
        };
        self.flat_cap = matches!(style["profile"].as_str(), Some("flat" | "membrane"));
        self.at_station = self.state.processing.pattern_cap().is_some();
        self.text_draft = text(record, "text", text(style, "font_text", "")).to_owned();
        let font = text(
            record,
            "font_id",
            text(
                record,
                "font_model",
                text(style, "font_id", text(style, "font_model", "")),
            ),
        );
        self.font_index = self
            .state
            .processing
            .fonts
            .iter()
            .position(|(id, _)| *id == font)
            .or_else(|| self.font_choices().iter().position(|(_, title)| *title == record["font"]))
            .or_else(|| (font.is_empty() && self.at_station).then_some(0));
        self.font_size = number(record, "font_size", 30.);
        let effective = if self.state.processing.tool == Tool::Effects
            || self.state.held_tool() == Some(Tool::Pattern)
        {
            self.state.processing.effect
        } else {
            text(record, "effect", self.state.processing.effect)
        };
        self.effect_index = effects
            .iter()
            .position(|(_, code)| *code == effective)
            .unwrap_or(0);
        self.layer_rotation = if self.state.held_tool() == Some(Tool::Pattern)
            || record.is_null() && self.state.processing.tool == Tool::Pattern
        {
            self.state.processing.pattern_rotation
        } else {
            number(record, "rotation", 0.).to_degrees()
        };
        self.layer_scale = if self.state.held_tool() == Some(Tool::Pattern)
        {
            self.state.processing.pattern_scale
        } else {
            number(record, "scale", self.state.processing.pattern_scale)
        };
        self.layer_opacity = if self.state.held_tool() == Some(Tool::Pattern)
        {
            self.state.processing.pattern_opacity
        } else {
            number(record, "opacity", self.state.processing.pattern_opacity)
        };
        self.body_color = if self.state.processing.tool == Tool::Color
            && self.state.processing.spray_mode == super::SprayMode::Gradient
        {
            self.state.gradient_colors()[usize::from(self.state.gradient_end_selected())].to_owned()
        } else if self.state.processing.tool == Tool::Color {
            self.state
                .processing
                .spray_color
                .as_deref()
                .unwrap_or(super::spray::DEFAULT_SPRAY_COLOR)
                .to_owned()
        } else {
            text(style, "color", "").to_owned()
        };
        let base = keycap_spec::Material::from(style).base();
        let kind = match base {
            keycap_spec::BaseMaterial::Special(keycap_spec::SpecialKind::Jelly) => Some("jelly"),
            keycap_spec::BaseMaterial::Special(keycap_spec::SpecialKind::Yarn) => Some("yarn"),
            keycap_spec::BaseMaterial::Special(keycap_spec::SpecialKind::Lace) => Some("lace"),
            _ => None,
        };
        self.color_material_index = cap.and_then(|_| {
            self.state
                .finishes()
                .position(|(id, _, subtype)| id == base.id() && subtype == kind)
        });
        if self.state.held_tool() == Some(Tool::Material)
            && let Some((idx, color)) = &self.state.processing.material_sample
        {
            self.color_material_index = Some(*idx);
            self.body_color = color.clone().unwrap_or_default();
        }
        self.can_revert_spray = self.state.processing.spray_snapshot.is_some()
            || style.get("spray").is_some_and(|v| !v.is_null());

        let legend = cap.map_or("", |c| c.legend.as_str());
        self.layers = records
            .iter()
            .enumerate()
            .map(|(i, r)| {
                let title = if text_rows.as_deref() == Some(&[TextRow::Legend]) {
                    let t = text(style, "font_text", "");
                    if t.is_empty() { legend } else { t }
                } else {
                    text(
                        r,
                        "arrangement_tokens",
                        text(r, "text", text(r, "title", "图层")),
                    )
                };
                format!("{} · {}", i + 1, title)
            })
            .collect();
        let has_spray = self.state.processing.tool == Tool::Color
            && !self.dyeing()
            && style.get("spray").is_some_and(|v| !v.is_null());
        self.layer_index = (layer_idx < records.len()).then_some(layer_idx);
        if has_spray {
            if self.state.processing.spray_layer_selected || self.layer_index.is_none() {
                self.layer_index = Some(self.layers.len());
                self.state.processing.spray_layer_selected = true;
            }
            self.layers.push("喷涂层".into());
        } else {
            self.state.processing.spray_layer_selected = false;
        }
    }

    pub(crate) fn sync_layers(&mut self) {
        if self.layers.is_empty() {
            self.thumbnails.clear();
            return;
        }
        let cap = self.state.processing.pattern_cap().cloned();
        if matches!(self.state.processing.tool, Tool::Color | Tool::Text) {
            let Some(cap) = cap else {
                self.thumbnails.clear();
                return;
            };
            let rows = cap.text_rows();
            let height = (64. / cap.ratio).min(40.);
            let rect = Rect::new(0., 0., height * cap.ratio, height);
            self.thumbnails = (0..self.layers.len())
                .map(|index| {
                    let mut preview = cap.style.clone();
                    for key in [
                        "stamps",
                        "text_layers",
                        "arrange_marks",
                        "type_marks",
                        "spray",
                        "keep_base_legend",
                    ] {
                        preview.as_object_mut().unwrap().remove(key);
                    }
                    match rows.get(index) {
                        Some(TextRow::Legend) => {}
                        Some(TextRow::Text(i)) => {
                            preview["text_layers"] =
                                Value::Array(vec![cap.style["text_layers"][*i].clone()])
                        }
                        Some(TextRow::Group(id)) => {
                            preview["arrange_marks"] = Value::Array(
                                marks(&cap.style)
                                    .iter()
                                    .filter(|m| group_id(m) == *id)
                                    .cloned()
                                    .collect(),
                            )
                        }
                        None => {
                            preview["spray"] = cap.style["spray"].clone();
                            preview["blank"] = Value::Bool(true);
                        }
                    }
                    self.tile(Some(&preview), &cap.legend, rect, false)
                        .bitmap
                        .unwrap_or_else(|| Arc::new(Bitmap::empty()))
                })
                .collect();
            return;
        }
        let field = self.state.processing.layer_key();
        let combined = cap.is_none();
        let cap = if combined {
            self.state
                .processing
                .pattern_tray
                .items
                .iter()
                .find(|i| i.selected)
                .map(|i| {
                    let mut cap = i.cap.clone();
                    cap.style["stamps"] = Value::Array(
                        self.state
                            .processing
                            .shared_layers()
                            .into_iter()
                            .cloned()
                            .collect(),
                    );
                    cap
                })
        } else {
            cap
        };
        let Some(cap) = cap.filter(|cap| !entries(&cap.style[field]).is_empty()) else {
            self.thumbnails.clear();
            return;
        };
        let mut base = cap.style.clone();
        for key in [
            "stamps",
            "text_layers",
            "arrange_marks",
            "type_marks",
            "spray",
            "font_text",
            "keep_base_legend",
        ] {
            base.as_object_mut().unwrap().remove(key);
        }
        base["font_mode"] = Value::from("text_layers");
        let height = (64. / cap.ratio).min(40.);
        let rect = Rect::new(0., 0., height * cap.ratio, height);
        self.thumbnails = entries(&cap.style[field])
            .iter()
            .map(|record| {
                base[field] = Value::Array(vec![record.clone()]);
                self.tile(Some(&base), "", rect, false)
                    .bitmap
                    .unwrap_or_else(|| Arc::new(Bitmap::empty()))
            })
            .collect();
    }

    pub fn order_layer(&mut self, from: i32, to: i32) {
        self.lettering.reset();
        let count = self.layers.len() as i32;
        if (0..count).contains(&from) && (0..count).contains(&to) {
            self.state
                .index_action(crate::BenchIndexAction::Layer, from as usize);
            if from != to {
                self.state.processing.move_layer(to - from, true);
            }
        }
    }

    fn prepare_tile(
        &mut self,
        cap: &Cap,
        frame: prepare_motion::Frame,
        extracting: bool,
    ) -> CapTile {
        let mut tile = self.tile(Some(&cap.style), &cap.legend, frame.source, false);
        if frame.degrees != 0
            && let Some(ref src) = tile.bitmap
        {
            let ptr_id = Arc::as_ptr(src) as usize;
            let cache = if extracting {
                &mut self.extraction_rotation
            } else {
                &mut self.insertion_rotation
            };
            if let Some((_, _, cached)) = cache
                .as_ref()
                .filter(|(id, angle, _)| *id == ptr_id && *angle == frame.degrees)
            {
                tile.bitmap = Some(cached.clone());
            } else {
                let rotated = Arc::new(src.rotate_degrees(frame.degrees));
                *cache = Some((ptr_id, frame.degrees, rotated.clone()));
                tile.bitmap = Some(rotated);
            }
        }
        tile.x = frame.rect.x;
        tile.y = frame.rect.y;
        tile.w = frame.rect.w;
        tile.h = frame.rect.h;
        tile.clip_bottom = if frame.clipped { TRAY_CUT } else { 0.0 };
        tile
    }

    fn sync_prepare_motion(&mut self) {
        self.state.update_prepare_hover();
        let insertion = self.state.insertion_frame();
        if let Some((slot, frame)) = insertion {
            let cap = self.state.prepare_box.cells[slot].as_ref().unwrap().clone();
            self.prepare_insert = Some(self.prepare_tile(&cap, frame, false));
        } else {
            self.prepare_insert = None;
        }
        self.prepare_motion_active = self.state.prepare_moving();
    }

    pub fn tick_prepare_motion(&mut self, dt: f32) -> (bool, bool) {
        // Returns (needs_full_sync, lifted_rows_changed).
        let mut lifted = false;
        let before: [f32; 9] =
            std::array::from_fn(|index| self.state.prepare_box.motion.lift_at(index));
        let changed = self.state.advance_prepare_motion(dt);
        for (index, (row, previous)) in self.prepare_rows.iter().zip(before).enumerate() {
            let lift = self.state.prepare_box.motion.lift_at(index);
            if lift != previous
                && let Some(row) = *row
                && row < self.caps.len()
            {
                self.caps[row].lift = lift;
                lifted = true;
            }
        }
        if changed {
            self.sync();
        } else {
            self.update_float();
        }
        (changed, lifted)
    }

    pub fn tick_pattern_tray(&mut self, dt: f32) -> bool {
        if !self.state.processing.pattern_tray.moving() {
            self.pattern_moving = false;
            return false;
        }
        let moving = self.state.advance_pattern_tray(dt);
        if !moving {
            // Loose caps are joined where they came to rest.
            self.sync_typeset();
        }
        self.sync_pattern_tray();
        moving
    }

    pub fn sync_pattern_tray(&mut self) {
        let unit = self.state.processing.pattern_tray.fitted_unit(self.state.pattern_bounds());
        let mut rows = Vec::new();
        let mut dragged = None;
        let drag = self.state.dragged_pattern_index();
        let station = &self.state.processing;
        // A new group or an impression can be previewed before its row
        // exists in the layer list. Outline its actual row in the preview.
        let focus = self
            .tray_preview
            .as_ref()
            .map(|(_, layer)| *layer)
            .or(self.layer_index)
            .filter(|_| station.highlight_layer)
            .map(|i| (station.tool, i));
        let shared = if matches!(focus, Some((Tool::Pattern, _))) && station.pattern_cap().is_none()
        {
            station
                .shared_layers()
                .get(station.layer[1])
                .map(|m| m["layer_uid"].clone())
        } else {
            None
        };
        let tray = std::mem::take(&mut self.state.processing.pattern_tray);
        for (i, item) in tray.items.iter().enumerate() {
            let rect = self.state.board_state.tray_project(item.rect(unit));
            let preview = self
                .tray_preview
                .as_ref()
                .filter(|_| item.selected)
                .map(|(cap, _)| cap.clone());
            let preview = preview.or_else(|| self.typeset.as_ref()?.preview.get(&i).cloned());
            let cap = preview.as_ref().unwrap_or(&item.cap);
            if self.pattern_faces.len() <= i {
                self.pattern_faces.resize_with(i + 1, || None);
            }
            let focus = focus.filter(|_| item.selected && self.typeset.is_none()).and_then(|(tool, index)| {
                if let Some(uid) = &shared {
                    entries(&cap.style["stamps"])
                        .iter()
                        .position(|s| &s["layer_uid"] == uid)
                        .map(|i| (tool, i))
                } else {
                    Some((tool, index))
                }
            });
            let fresh = self.pattern_faces[i].as_ref().is_some_and(|face| {
                face.focus == focus
                    && face.style == cap.style
                    && face.legend == cap.legend
                    && face.tile.selected == item.selected
                    && face.tile.w == rect.w
                    && face.tile.h == rect.h
            });
            if !fresh {
                // Keep temporary colors and lettering out of the board image cache.
                let mut dye_preview;
                let style = if item.selected && (self.dyeing() || preview.is_some()) {
                    dye_preview = cap.style.clone();
                    dye_preview["_preview"] = Value::Bool(true);
                    &dye_preview
                } else {
                    &cap.style
                };
                let mut tile = self.tile(Some(style), &cap.legend, rect, false);
                tile.selected = item.selected;
                if item.selected
                    && let Some(bitmap) = &mut tile.bitmap
                {
                    if let Some((tool, index)) = focus {
                        let mut under = cap.clone();
                        if tool == Tool::Pattern {
                            if let Some(stamps) = under.style["stamps"].as_array_mut()
                                && index < stamps.len()
                            {
                                stamps.remove(index);
                            }
                            if cap.text_rows().is_empty() {
                                under.style["blank"] = Value::Bool(true);
                            }
                        } else if let Some(&row) = cap.text_rows().get(index) {
                            under.remove_text_row(row);
                            if row == TextRow::Legend {
                                under
                                    .style
                                    .as_object_mut()
                                    .unwrap()
                                    .retain(|k, _| !k.starts_with("text_"));
                            }
                        } else {
                            under.style.as_object_mut().unwrap().remove("spray");
                        }
                        under.style.as_object_mut().unwrap().remove("_preview");
                        if let Some(base) = self
                            .tile(Some(&under.style), &under.legend, rect, false)
                            .bitmap
                        {
                            highlight_contour(Arc::make_mut(bitmap), &base);
                        }
                    }
                    // Lighten the premultiplied cap once, before rotating it. The
                    // untouched cache remains usable on return and on the board.
                    for px in &mut Arc::make_mut(bitmap).data {
                        let a = *px >> 24;
                        let lighter = |shift: u32| {
                            let value = (*px >> shift) & 255;
                            (value + (a.saturating_sub(value) * 17 + 50) / 100) << shift
                        };
                        *px = a << 24 | lighter(16) | lighter(8) | lighter(0);
                    }
                }
                self.pattern_faces[i] = Some(PatternFace {
                    focus,
                    style: cap.style.clone(),
                    legend: cap.legend.clone(),
                    tile,
                    rotated: None,
                });
            }
            let face = self.pattern_faces[i].as_mut().unwrap();
            let degrees = item.angle.to_degrees().round() as i32;
            let mut row = if degrees == 0 || face.tile.bitmap.is_none() {
                face.tile.clone()
            } else {
                if !face
                    .rotated
                    .as_ref()
                    .is_some_and(|(angle, _)| *angle == degrees)
                {
                    face.rotated = Some((degrees, rotate_face(&face.tile, degrees)));
                }
                face.rotated.as_ref().unwrap().1.clone()
            };
            let elastic = item.deformation.scale();
            row.w = rect.w * elastic.x;
            row.h = rect.h * elastic.y;
            row.x = rect.x + (rect.w - row.w) * 0.5;
            row.y = rect.y + (rect.h - row.h) * 0.5;
            row.bitmap_pad_x *= elastic.x;
            row.bitmap_pad_y *= elastic.y;
            if drag == Some(i) {
                dragged = Some(row);
            } else {
                rows.push(row);
            }
        }
        self.pattern_faces.truncate(tray.items.len());
        self.state.processing.pattern_tray = tray;
        self.pattern_caps = rows;
        self.pattern_dragged = dragged;
        let tray = &self.state.processing.pattern_tray;
        self.pattern_count = tray.items.len();
        self.pattern_selection = tray.items.iter().filter(|item| item.selected).count();
        self.pattern_moving = tray.moving();
    }
}

fn quantize(value: f32) -> u32 {
    ((value / 4.).round().clamp(2., 160.) as u32) * 4
}

impl CapTile {
    fn place(&mut self, rect: Rect) {
        self.x = rect.x;
        self.y = rect.y;
        self.w = rect.w;
        self.h = rect.h;
    }
}

// The two renders use the same cap, projection and material. Their difference
// excludes transparent holes and pixels covered by another layer. Draw the rim
// outside the printed pixels so the user can still judge the selected ink.
fn highlight_contour(face: &mut Bitmap, under: &Bitmap) {
    let (w, h) = (face.width as usize, face.height as usize);
    let mask: Vec<bool> = face
        .data
        .iter()
        .zip(&under.data)
        .map(|(&a, &b)| {
            a.to_le_bytes()
                .into_iter()
                .zip(b.to_le_bytes())
                .any(|(x, y)| x.abs_diff(y) > 5)
        })
        .collect();
    let radius = (w.min(h) / 76).clamp(2, 5);
    for (i, &inside) in mask.iter().enumerate() {
        if !inside {
            continue;
        }
        let (x, y) = (i % w, i / w);
        for ny in y.saturating_sub(radius)..=(y + radius).min(h - 1) {
            for nx in x.saturating_sub(radius)..=(x + radius).min(w - 1) {
                let j = ny * w + nx;
                if mask[j] || nx.abs_diff(x).pow(2) + ny.abs_diff(y).pow(2) > radius * radius {
                    continue;
                }
                let [b, g, r, _] = under.data[j].to_le_bytes();
                face.data[j] = if u32::from(r) + 2 * u32::from(g) + u32::from(b) > 650 {
                    0xff0065ad
                } else {
                    0xff49edff
                };
            }
        }
    }
}

fn rotate_face(face: &CapTile, degrees: i32) -> CapTile {
    let mut rotated = face.clone();
    let Some(ref src) = face.bitmap else {
        return rotated;
    };
    let (bmp, pad_x, pad_y) = src.rotate_padded(degrees, face.w, face.h);
    rotated.bitmap = Some(Arc::new(bmp));
    rotated.bitmap_pad_x = pad_x;
    rotated.bitmap_pad_y = pad_y;
    rotated
}
