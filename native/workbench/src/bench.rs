use crate::{
    BenchAction, BenchIndexAction, BenchTextAction, Modal, Tab, Tool,
    layout::{self, LAYOUTS, Rect},
    storage::{self, Files, entries, list, new_id, number, text},
};
use keycap_profile::Profile;
use serde_json::{Value, json};
use std::io;

mod pattern_tray;
use pattern_tray::PatternTray;
mod prepare_motion;
mod spray;
use catalog::Catalog;
pub use catalog::CatalogEntry;
use craft::ProcessingStation;
pub use geometry::BoardPanel;
use geometry::{Hit, LayoutBoard};
use geometry::{LONG_CAP_RATIO, TRAY_CUT};
use hand::{Gesture, Hand};
pub use prepare_motion::Frame;
use prepare_motion::PrepareBox;
use presets::PresetBrowser;
#[cfg(feature = "ui")]
pub(crate) use spray::SprayMode;

const COPY_SLOTS: usize = 4;

const EFFECTS: &[(&str, &str)] = &[
    ("原图印刷", "print"),
    ("烤蓝", "metal_blue"),
    ("雕刻", "wood_carve"),
    ("锤纹", "metal_hammer"),
    ("阳极氧化", "metal_anodized"),
    ("电蚀刻", "electro_etch"),
];
const IMAGE_EFFECTS: &[(&str, &str)] = &[
    ("边缘提取", "edge"),
    ("双色套印", "duotone"),
    ("漫画网点", "halftone"),
];

pub enum Shortcut {
    Ignored,
    Handled,
    Close,
}

impl Tool {
    fn layer_index(self) -> usize {
        match self {
            Self::Text => 0,
            Self::Pattern | Self::Effects => 1,
            Self::Material | Self::Color => 0,
        }
    }
}

#[derive(Clone, PartialEq)]
struct Origin {
    slot: String,
    key: String,
}

#[derive(Clone, PartialEq)]
pub(crate) struct Cap {
    style: Value,
    layout: String,
    legend: String,
    origin: Option<Origin>,
    home: Option<usize>,
    ratio: f32,
    edited: bool,
    // Given on the first visit to the tray, to know a loose cap again.
    tag: Option<usize>,
}

pub(super) fn default_text_legend(legend: &str) -> String {
    if legend.len() == 1 && legend.as_bytes()[0].is_ascii_lowercase() {
        legend.to_ascii_uppercase()
    } else {
        legend.to_owned()
    }
}

#[derive(Clone)]
struct Slot {
    id: String,
    binding: String,
    legend: String,
    fitted: Rect,
    rect: Rect,
}

#[derive(Clone)]
pub struct Preview {
    pub data: Value,
    pub title: String,
    pub saved: bool,
}

pub struct BenchState {
    #[cfg(feature = "ui")]
    style_changes: Option<history::StyleChanges>,
    board_state: LayoutBoard,
    presets: PresetBrowser,
    catalog: Catalog,
    processing: ProcessingStation,
    prepare_box: PrepareBox,
    hand: Hand,
    pub profile: Profile,
    pub files: Files,
    pub layout: String,
    pub devices: Vec<keycap_profile::Device>,
    tab: Tab,
    modal: Modal,
    status: String,
    context_style: Option<(String, f32, f32)>,
    /// Caps deliberately put into the copy or ready slots since opening.
    placed: usize,
}

mod catalog;
mod craft;
mod geometry;
mod hand;
mod layers;
mod presets;

#[cfg(test)]
mod headless_tests;

#[cfg(feature = "ui")]
pub(crate) mod lettering;
#[cfg(feature = "ui")]
pub(crate) mod typeset;
#[cfg(feature = "ui")]
pub(crate) mod history;
#[cfg(feature = "ui")]
mod ui_sync;
#[cfg(feature = "ui")]
pub(crate) use ui_sync::{Bench, CapTile, PreviewBatch, Sheet};
#[cfg(all(feature = "ui", test))]
mod material_review;
#[cfg(all(feature = "ui", test))]
mod offscreen;
#[cfg(all(feature = "ui", test))]
mod pattern_offscreen;

impl BenchState {
    pub fn open_in(dir: &std::path::Path) -> io::Result<Self> {
        let profile = Profile::load_in(dir)?;
        let devices = keycap_profile::device_rows(&profile.data);
        let layout = devices.iter().find(|d| d.layout == profile.data["editing_device_layout"])
            .or_else(|| devices.first()).map(|d| d.layout.clone()).unwrap_or_default();
        let files = Files::load_in(dir)?;
        let mut bench = Self {
            #[cfg(feature = "ui")]
            style_changes: None,
            board_state: LayoutBoard::default(),
            presets: PresetBrowser::default(),
            catalog: Catalog::default(),
            processing: ProcessingStation::default(),
            prepare_box: PrepareBox::default(),
            hand: Hand::default(),
            profile,
            files,
            layout,
            devices,
            tab: Tab::Layout,
            modal: Modal::Hidden,
            status: "从「键帽」取样式，单击或按住划过键位换装。右键放回手里的键帽。".into(),
            context_style: None,
            placed: 0,
        };
        bench.refresh_fonts();
        Ok(bench)
    }

    /// Cap in hand, caps in the left tray, and caps put into slots so far.
    #[cfg(feature = "ui")]
    pub(crate) fn whereabouts(&self) -> (bool, usize, usize) {
        (self.hand.held.is_some(), self.processing.pattern_tray.items.len(), self.placed)
    }

    pub fn waiting_for_binding(&self) -> bool {
        self.board_state.waiting_key.is_some()
    }

    pub fn change_random_mode(&mut self, mode: keycap_profile::RandomMode) {
        let previous = self.profile.random_mode(&self.layout);
        if self.layout.is_empty() || mode == previous {
            return;
        }
        self.profile.set_random_mode(&self.layout, mode);
        if !self.save_profile() {
            self.profile.set_random_mode(&self.layout, previous);
        }
    }

    pub fn resize(&mut self, width: f32, height: f32) {
        if width >= 900. && height >= 600. {
            self.board_state.width = width;
            self.board_state.height = height;
            self.resize_pattern_tray();
        }
    }

    #[cfg(feature = "ui")]
    fn modal_caption(&self) -> &'static str {
        match self.modal {
            Modal::SavePreset => "保存当前配列",
            Modal::DeletePreset => "删除这个预设？",
            _ => "",
        }
    }

    pub fn layout_changed(&mut self, index: usize) {
        let Some(d) = self.devices.get(index) else { return };
        if d.layout != self.layout {
            self.switch_to(&d.layout.clone());
            self.save_profile();
        }
    }

    fn sync_devices(&mut self) {
        use keycap_profile::{Device, DeviceKind};
        let data = &mut self.profile.data;
        data["input_devices"] = Value::Array(self.devices.iter().map(Device::saved).collect());
        data["gamepad_input_enabled"] = json!(self.devices.iter().any(|d| d.kind == DeviceKind::Gamepad));
        if let Some(d) = self.devices.iter().find(|d| d.kind == DeviceKind::Keyboard && d.source == 0) {
            data["current_layout_id"] = json!(d.layout);
        }
    }

    pub fn add_device(&mut self, mut d: keycap_profile::Device) {
        use keycap_profile::DeviceKind;
        if self.devices.iter().any(|row| d.id == row.id && d.kind == row.kind) { return; }
        if d.kind == DeviceKind::Gamepad {
            let lower = d.name.to_ascii_lowercase();
            let default = if lower.contains("dualsense") || lower.contains("dualshock") {
                "gamepad_ps5"
            } else if lower.contains("nintendo") || lower.contains("switch pro") {
                "gamepad_nintendo"
            } else {
                "gamepad_xbox"
            };
            d.set_template(default);
        }
        if let Some(saved) = self.profile.data["device_templates"][d.source.to_string()].as_str() {
            d.set_template(saved);
        }
        if d.kind == DeviceKind::Mouse { self.profile.data["mouse_input_enabled"] = json!(true); }
        let layout = d.layout.clone();
        self.devices.push(d);
        self.sync_devices();
        self.switch_to(&layout);
        self.save_profile();
    }

    pub fn move_device(&mut self, index: usize, delta: isize) {
        let Some(next) = index.checked_add_signed(delta) else { return; };
        if index < self.devices.len() && next < self.devices.len() {
            self.devices.swap(index, next);
            self.sync_devices();
            self.save_profile();
        }
    }

    pub fn remove_device(&mut self, index: usize) {
        if index >= self.devices.len() { return; }
        let d = self.devices.remove(index);
        if d.source != 0 {
            self.profile.data["device_templates"][d.source.to_string()] = json!(keycap_profile::template(&d.layout));
        }
        self.sync_devices();
        if d.layout == self.layout {
            let next = self.devices.get(index).or_else(||self.devices.last())
                .map(|d|d.layout.clone()).unwrap_or_default();
            self.switch_to(&next);
        }
        self.save_profile();
    }

    pub fn choose_template(&mut self, index: usize, base: &str) {
        let Some(device) = self.devices.get_mut(index) else { return; };
        device.set_template(base);
        let layout = device.layout.clone();
        self.sync_devices();
        self.switch_to(&layout);
        self.save_profile();
    }

    fn switch_to(&mut self, next: &str) {
        if self.layout != next {
            self.stop_tool_press();
            self.cancel_pattern_drag();
            if self.hand.cancel_gesture() {
                self.save_profile();
            }
            self.return_hand(false);
            self.layout = next.into();
            self.board_state.reset_zoom();
            self.board_state.waiting_key = None;
        }
        self.profile.data["editing_device_layout"] = json!(next);
        if layout::is_keyboard(next) && !next.contains('@') {
            self.profile.data["current_layout_id"] = json!(next);
        }
        self.tab = Tab::Layout;
    }

    fn install_style(&mut self, layout: &str, id: &str, style: Value) {
        // A profile can hold megabytes of artwork. Remember only styles this edit writes.
        #[cfg(feature = "ui")]
        if let Some(changes) = &mut self.style_changes {
            changes.entry((layout.to_owned(), id.to_owned())).or_insert_with(|| {
                self.profile.data["layout_custom_styles"][layout].get(id).cloned()
            });
        }
        self.profile.set_custom_style(layout, id, style);
    }

    fn save_profile(&mut self) -> bool {
        match self.profile.save() {
            Ok(()) => true,
            Err(error) => {
                self.status = format!("保存键帽配置失败 · {error}");
                false
            }
        }
    }

    fn save_file(&mut self, file: &str) -> bool {
        match self.files.save(file) {
            Ok(()) => true,
            Err(error) => {
                self.status = format!("保存 {file} 失败 · {error}");
                false
            }
        }
    }

    pub fn close(&mut self) -> bool {
        self.stop_tool_press();
        self.return_pattern_origins();
        self.return_hand(false);
        self.save_profile()
    }

    pub fn action(&mut self, action: BenchAction) {
        match action {
            BenchAction::Save => {
                self.stop_tool_press();
                self.save_profile();
            }
            BenchAction::ReturnStation => {
                self.stop_tool_press();
                self.return_pattern_selection();
            }
            BenchAction::Collect => {
                self.stop_tool_press();
                self.collect();
            }
            BenchAction::AddKey => self.add_extra_key(),
            BenchAction::PresetDialog => self.modal = Modal::SavePreset,
            BenchAction::ToggleSavedPresets => self.toggle_saved_presets(),
            BenchAction::Dismiss => {
                self.modal = Modal::Hidden;
                self.context_style = None;
            }
            BenchAction::CopyStyle => self.custom_catalog_action(false),
            BenchAction::DeleteStyle => self.custom_catalog_action(true),
            BenchAction::ApplyPreset => self.apply_preset(),
            BenchAction::DeletePreset => self.modal = Modal::DeletePreset,
            BenchAction::ConfirmDelete => self.delete_preset(),
            BenchAction::ApplySurface => self.apply_surface(),
            BenchAction::PrintTray => {
                if self.held_tool().is_none() {
                    self.print_pattern_tray();
                }
            }
            BenchAction::LayerUp => self.processing.move_layer(1, true),
            BenchAction::LayerDown => self.processing.move_layer(-1, true),
            BenchAction::LayerDelete => self.processing.delete_layer(),
            BenchAction::AddText => {
                let Some(cap) = self.processing.pattern_cap() else {
                    return;
                };
                let legend = default_text_legend(&cap.legend);
                if self.held_tool() == Some(Tool::Text) {
                    let draft = self.processing.text_tool_draft_mut();
                    draft["text"] = json!(legend);
                    let fields = draft.as_object_mut().unwrap();
                    fields.remove("text_logic");
                    fields.remove("arrangement_tokens");
                } else {
                    self.processing.text_draft = None;
                    if self
                        .processing
                        .pattern_cap()
                        .is_some_and(|c| c.text_rows() == [layers::TextRow::Legend])
                    {
                        self.processing.ensure_text();
                    }
                    self.processing.add_text(&legend);
                }
            }
            BenchAction::PreviousPage | BenchAction::NextPage => {
                let page = self.catalog.page;
                self.catalog.turn_page(if matches!(action, BenchAction::NextPage) { 1 } else { -1 });
                if self.catalog.page != page {
                    self.presets.selected = None;
                }
            }
            BenchAction::SettingsOpened => {
                self.board_state.waiting_key = None;
                self.stop_tool_press();
            }
            BenchAction::Revert => self.revert_tool_edits(),
            BenchAction::Import | BenchAction::ImportFont => {}
        }
    }

    pub fn index_action(&mut self, action: BenchIndexAction, index: usize) {
        match action {
            BenchIndexAction::Filter => {
                self.catalog.material = index;
                self.catalog.page = 0;
            }
            BenchIndexAction::Pattern => self.choose_pattern(index),
            BenchIndexAction::Effect => self.set_effect(index),
            BenchIndexAction::Layer => {
                self.processing.highlight_layer = true;
                match self.processing.tool {
                    Tool::Text => {
                        self.processing.layer[0] = index;
                        self.processing.text_draft = None;
                    }
                    Tool::Pattern | Tool::Effects => self.processing.choose_layer(index),
                    Tool::Material => {}
                    Tool::Color => {
                        self.processing.spray_layer_selected = self.processing.pattern_cap()
                            .is_some_and(|cap| cap.style.get("spray").is_some_and(|v| !v.is_null())
                                && index == cap.text_rows().len());
                        if !self.processing.spray_layer_selected {
                            self.processing.layer[0] = index;
                        }
                    }
                }
            }
            BenchIndexAction::Font => self.choose_text_font(index),
            BenchIndexAction::Material => self.choose_material(index),
            BenchIndexAction::SprayMode => self.set_spray_mode(index),
        }
    }

    pub fn text_action(&mut self, action: BenchTextAction, argument: &str) {
        match action {
            BenchTextAction::Text => {
                if let Some(record) = self.text_controls_record() {
                    record["text"] = json!(argument);
                    if let Some(fields) = record.as_object_mut() {
                        fields.remove("text_logic");
                    }
                }
            }
            BenchTextAction::BodyColor => self.change_color(true, argument),
            BenchTextAction::LegendColor => self.change_color(false, argument),
        }
    }

    pub fn tab_changed(&mut self, tab: Tab) {
        self.stop_tool_press();
        self.board_state.waiting_key = None;
        self.tab = tab;
        self.catalog.page = 0;
        self.presets = PresetBrowser::default();
    }

    #[cfg(feature = "ui")]
    pub(crate) fn binding_target(&self) -> Option<Rect> {
        let id = self.board_state.waiting_key.as_ref()?;
        self.board_state.slots.iter().find(|s| &s.id == id).map(|s| s.rect)
    }
    #[cfg(feature = "ui")]
    pub(crate) fn machine_rect_public(&self) -> Rect {
        self.board_state.machine()
    }
    #[cfg(feature = "ui")]
    pub(crate) fn tray_divider(&self) -> f32 {
        let left = self.board_state.tray_rect(COPY_SLOTS - 1);
        let right = self.board_state.tray_rect(COPY_SLOTS);
        (left.x + left.w + right.x) * 0.5
    }
    #[cfg(feature = "ui")]
    pub(crate) fn board_rect_public(&self) -> Rect {
        self.board_state.board()
    }
    #[cfg(feature = "ui")]
    pub(crate) fn station_rect_public(&self) -> Rect {
        self.board_state.station_rect()
    }
    #[cfg(feature = "ui")]
    pub(crate) fn tool_rect_public(&self, tool: Tool) -> Rect {
        self.board_state.tool_rect(tool)
    }
    #[cfg(feature = "ui")]
    pub(crate) fn tab_public(&self) -> Tab {
        self.tab
    }
    #[cfg(feature = "ui")]
    pub(crate) fn tool_public(&self) -> Tool {
        self.processing.tool
    }
    #[cfg(feature = "ui")]
    pub(crate) fn modal_public(&self) -> Modal {
        self.modal
    }
    #[cfg(feature = "ui")]
    pub(crate) fn material_filter_public(&self) -> usize {
        self.catalog.material
    }
    #[cfg(feature = "ui")]
    pub(crate) fn context_position_public(&self) -> (f32, f32) {
        self.context_style
            .as_ref()
            .map_or((0.0, 0.0), |(_, x, y)| (*x, *y))
    }
    #[cfg(feature = "ui")]
    pub(crate) fn processing_spray_mode(&self) -> SprayMode {
        self.processing.spray_mode
    }
    #[cfg(feature = "ui")]
    pub(crate) fn choose_gradient_stop(&mut self, end: bool) {
        self.processing.edit_end = end;
    }

    #[cfg(feature = "ui")]
    pub(crate) fn gradient_colors(&self) -> [&str; 2] {
        [
            self.processing
                .spray_color
                .as_deref()
                .unwrap_or(spray::DEFAULT_SPRAY_COLOR),
            &self.processing.gradient_end,
        ]
    }
    #[cfg(feature = "ui")]
    pub(crate) fn gradient_end_selected(&self) -> bool {
        self.processing.spray_mode == SprayMode::Gradient && self.processing.edit_end
    }

    #[cfg(feature = "ui")]
    pub(crate) fn spray_radius_public(&self) -> f32 {
        self.processing.spray_radius
    }
    #[cfg(feature = "ui")]
    pub(crate) fn spray_softness_public(&self) -> f32 {
        self.processing.spray_softness
    }
    #[cfg(feature = "ui")]
    pub(crate) fn spray_flow_public(&self) -> f32 {
        self.processing.spray_flow
    }
    #[cfg(feature = "ui")]
    pub(crate) fn spray_saturation_public(&self) -> f32 {
        self.processing.spray_saturation
    }
    #[cfg(feature = "ui")]
    pub(crate) fn spray_opacity_public(&self) -> f32 {
        self.processing.spray_opacity
    }
}
