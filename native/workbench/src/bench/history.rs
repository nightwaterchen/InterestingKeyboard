//! One edit spans a whole pointer gesture, including any deferred long-key drop.
//! Store the objects being edited, never the render caches, cursor path or desktop settings.
use super::{
    Bench, BenchState, Cap, Hand, ProcessingStation, Tool, Value, lettering::LetteringState,
    storage,
};
use std::{
    collections::{BTreeMap, VecDeque},
    mem,
};

const LIMIT: usize = 50;
pub(super) type StyleChanges = BTreeMap<(String, String), Option<Value>>;

#[derive(Default)]
pub(super) struct History {
    past: VecDeque<Edit>,
    future: Vec<Edit>,
    pending: Option<Box<Edit>>,
    typing: bool,
}

struct Edit {
    station: ProcessingStation,
    cells: [Option<Cap>; 9],
    tool: Option<Tool>,
    lettering: LetteringState,
    layout: String,
    assignments: Option<Value>,
    devices: Option<Vec<keycap_profile::Device>>,
    styles: StyleChanges,
    custom: Option<Vec<Value>>,
    library: Option<Value>,
    presets: Option<Value>,
    patterns: Option<Value>,
    font_library: Option<Value>,
    tray_drag: bool,
}

impl Bench {
    pub(crate) fn holding_cap(&self) -> bool {
        self.hand.held.is_some()
    }

    // Between two clicks a lifted cap still belongs to its original socket.
    // The cursor is transient and must never become an undo or redo destination.
    fn settled_cells(&self) -> [Option<&Cap>; 9] {
        let mut cells = self.prepare_box.cells.each_ref().map(Option::as_ref);
        if let Some(cap) = &self.hand.held
            && let Some(slot) = cap.home
            && cells[slot].is_none()
        {
            cells[slot] = Some(cap);
        }
        cells
    }

    pub(crate) fn history_buttons(&self) -> (bool, bool) {
        (
            !self.history.past.is_empty() || self.hand.held.as_ref().is_some_and(|c| c.home.is_some()),
            !self.history.future.is_empty(),
        )
    }

    pub(crate) fn begin_edit(&mut self) -> bool {
        // If the next command arrives during the lift, finish the previous drop
        // at its release position before deciding what that command can undo.
        if self.prepare_box.motion.drop_pending() {
            self.settle_pending_drop();
            self.end_edit(false);
            self.sync();
        }
        if self.history.pending.is_some() {
            return false;
        }
        self.style_changes = Some(Default::default());
        self.history.pending = Some(Box::new(Edit {
            station: self.processing.clone(),
            cells: self.settled_cells().map(|c| c.cloned()),
            tool: self.hand.tool,
            lettering: self.lettering.clone(),
            layout: self.layout.clone(),
            assignments: Some(self.profile.data["assignments"].clone()),
            devices: Some(self.devices.clone()),
            styles: Default::default(),
            custom: None,
            library: Some(self.files.library.clone()),
            presets: matches!(
                self.modal,
                super::Modal::DeletePreset | super::Modal::SavePreset
            )
            .then(|| self.files.presets.clone()),
            patterns: Some(self.files.patterns.clone()),
            font_library: None,
            tray_drag: false,
        }));
        true
    }

    pub(crate) fn remember_fonts(&mut self) {
        let library = crate::fonts::library(&self.files.dir).ok();
        if let Some(edit) = &mut self.history.pending {
            edit.font_library = library;
        }
    }

    // A user's collections may contain large images. Only copy one when a
    // command is about to modify that collection.
    pub(crate) fn remember_custom_styles(&mut self) {
        let styles = self.profile.user_styles().to_vec();
        if let Some(edit) = &mut self.history.pending {
            edit.custom = Some(styles);
        }
    }

    pub(crate) fn mark_tray_drag(&mut self) {
        if let Some(edit) = &mut self.history.pending {
            edit.tray_drag = true;
        }
    }

    pub(crate) fn end_edit(&mut self, typing: bool) {
        if self.prepare_box.motion.drop_pending() {
            return;
        }
        let Some(mut edit) = self.history.pending.take() else {
            return;
        };
        edit.styles = self.style_changes.take().unwrap_or_default();
        let merge = typing && self.history.typing;
        self.history.typing = false;
        if !edit.changed(self) {
            return;
        }
        self.history.typing = typing;
        self.history.future.clear();
        if !merge {
            if self.history.past.len() == LIMIT {
                self.history.past.pop_front();
            }
            self.history.past.push_back(*edit);
        }
    }

    pub(crate) fn step_history(&mut self, redo: bool) {
        self.history.pending = None;
        self.style_changes = None;
        self.history.typing = false;
        // After a copy stroke the edit itself is undoable. Its settled snapshot
        // already puts the source back in the copy slot with an empty hand.
        if !redo && self.hand.copy_style_id.is_none()
            && self.hand.held.as_ref().is_some_and(|c| c.home.is_some())
        {
            self.prepare_box.cells = self.settled_cells().map(|c| c.cloned());
            self.hand.held = None;
            self.hand.face_changed = true;
            self.prepare_box.motion = Default::default();
            self.prepare_box.hovered = None;
            return;
        }
        let Some(mut edit) = (if redo {
            self.history.future.pop()
        } else {
            self.history.past.pop_back()
        }) else {
            return;
        };
        self.finish_return();
        edit.exchange(self);
        if redo {
            self.history.past.push_back(edit);
        } else {
            self.history.future.push(edit);
        }
    }
}

// Drop unchanged persistent data immediately. A tray move must never overwrite a
// newer profile on disk, and unrelated edits need no copies of saved presets.
fn discard_unchanged<T: PartialEq>(before: &mut Option<T>, current: &T) {
    if before.as_ref() == Some(current) {
        *before = None;
    }
}

impl Edit {
    fn changed(&mut self, b: &Bench) -> bool {
        discard_unchanged(&mut self.assignments, &b.profile.data["assignments"]);
        discard_unchanged(&mut self.devices, &b.devices);
        discard_unchanged(&mut self.library, &b.files.library);
        discard_unchanged(&mut self.presets, &b.files.presets);
        discard_unchanged(&mut self.patterns, &b.files.patterns);
        if self.custom.as_deref() == Some(b.profile.user_styles()) {
            self.custom = None;
        }
        self.styles.retain(|(layout, id), old| {
            old.as_ref() != b.profile.data["layout_custom_styles"][layout].get(id)
        });
        let old = &self.station;
        let now = &b.processing;
        if old.fonts == now.fonts {
            self.font_library = None;
        }
        let tray = &old.pattern_tray.items;
        let items = &now.pattern_tray.items;
        self.devices.is_some()
            || self.assignments.is_some()
            || self.library.is_some()
            || !self.styles.is_empty()
            || self.custom.is_some()
            || self.presets.is_some()
            || self.patterns.is_some()
            || self.font_library.is_some()
            || self.cells.each_ref().map(Option::as_ref) != b.settled_cells()
            || tray.len() != items.len()
            || tray.iter().zip(items).any(|(a, z)| {
                a.cap != z.cap || (self.tray_drag && (a.center != z.center || a.angle != z.angle))
            })
            || old.text_draft != now.text_draft
            || old.spray_color != now.spray_color
            || old.gradient_end != now.gradient_end
            || old.spray_radius != now.spray_radius
            || old.spray_softness != now.spray_softness
            || old.spray_flow != now.spray_flow
            || old.spray_saturation != now.spray_saturation
            || old.spray_opacity != now.spray_opacity
            || old.pattern_scale != now.pattern_scale
            || old.pattern_rotation != now.pattern_rotation
            || old.pattern_opacity != now.pattern_opacity
            || old.pattern_offset != now.pattern_offset
            || (b.lettering.pending && self.lettering != b.lettering)
    }

    // Swapping leaves the inverse operation in this same entry, including newly
    // generated style IDs. Redo does not execute the original gesture a second time.
    fn exchange(&mut self, b: &mut Bench) {
        let cells = b.settled_cells().map(|c| c.cloned());
        let state: &mut BenchState = b;
        let mut save = false;
        if self.layout != state.layout {
            mem::swap(&mut self.layout, &mut state.layout);
            state.board_state.reset_zoom();
            state.profile.data["editing_device_layout"] = Value::from(state.layout.clone());
            save = true;
        }
        if let Some(rows) = &mut self.devices {
            mem::swap(rows, &mut state.devices);
            state.sync_devices();
            save = true;
        }
        if let Some(value) = &mut self.assignments {
            mem::swap(value, &mut state.profile.data["assignments"]);
            save = true;
        }
        for ((layout, id), value) in &mut self.styles {
            let map = &mut state.profile.data["layout_custom_styles"][layout];
            let current = map.as_object_mut().and_then(|entries| entries.remove(id));
            if let Some(previous) = mem::replace(value, current) {
                map[id] = previous;
            }
            save = true;
        }
        if let Some(styles) = &mut self.custom {
            let current = state.profile.user_styles().to_vec();
            match state.profile.restore_user_styles(styles.clone()) {
                Ok(()) => *styles = current,
                Err(error) => state.status = format!("恢复自定义键帽失败 · {error}"),
            }
        }
        if save {
            state.save_profile();
        }
        let files = &mut state.files;
        for (key, prior, current) in [
            (storage::LIBRARY, &mut self.library, &mut files.library),
            (storage::PRESETS, &mut self.presets, &mut files.presets),
            (storage::PATTERNS, &mut self.patterns, &mut files.patterns),
        ] {
            if let Some(value) = prior {
                mem::swap(value, current);
                if let Err(error) = storage::write(&files.dir, key, current) {
                    state.status = format!("保存 {key} 失败 · {error}");
                }
            }
        }
        mem::swap(&mut self.station, &mut state.processing);
        mem::swap(&mut self.station.fonts, &mut state.processing.fonts);
        // Undo only the import record. Keep the resource available for redo.
        if let Some(previous) = &mut self.font_library {
            let dir = &state.files.dir;
            match crate::fonts::library(dir).and_then(|current| {
                storage::write(dir, crate::fonts::LIBRARY, previous)?;
                Ok(current)
            }) {
                Ok(current) => {
                    *previous = current;
                    state.refresh_fonts();
                }
                Err(error) => state.status = format!("恢复字体库失败 · {error}"),
            }
        }
        state.prepare_box.cells = mem::replace(&mut self.cells, cells);
        mem::swap(&mut self.tool, &mut state.hand.tool);
        state.hand = Hand {
            tool: state.hand.tool,
            cursor: state.hand.cursor,
            face_changed: true,
            ..Hand::default()
        };
        state.prepare_box.motion = Default::default();
        state.prepare_box.hovered = None;
        state.processing.spray = None;
        state.board_state.waiting_key = None;
        if self.custom.is_some() || !self.styles.is_empty() {
            state.board_state.refresh_images = true;
            state.catalog.cache_key = None;
        }
        state.resize_pattern_tray();
        mem::swap(&mut self.lettering, &mut b.lettering);
        b.prev_context = (
            b.processing.tool,
            b.held_tool().is_some(),
            b.processing.pattern_cap().is_some(),
        );
    }
}
