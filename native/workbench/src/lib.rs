//! Pure-Rust keycap workbench state and native Win32/GDI+ UI.
mod bench;
mod fonts;
mod layout;
#[cfg(feature = "ui")]
mod theme;
mod storage;

pub use bench::{BenchState, BoardPanel, CatalogEntry, Frame, Preview, Shortcut};
pub use layout::Rect;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tab {
    #[default]
    Layout,
    Caps,
    Icons,
    Custom,
    Presets,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tool {
    #[default]
    Text,
    Material,
    Color,
    Pattern,
    Effects,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Modal {
    #[default]
    Hidden,
    SavePreset,
    DeletePreset,
    CatalogContext,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SheetKind {
    #[default]
    Module,
    Socket,
    Preview,
    Label,
    Popup,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PointerAction {
    Motion,
    PrimaryDown,
    PrimaryUp,
    SecondaryDown,
    SecondaryUp,
    Cancel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BenchAction {
    Import,
    ImportFont,
    Save,
    ReturnStation,
    Collect,
    AddKey,
    PresetDialog,
    ToggleSavedPresets,
    Dismiss,
    CopyStyle,
    DeleteStyle,
    ApplyPreset,
    DeletePreset,
    ConfirmDelete,
    PrintTray,
    ApplySurface,
    LayerUp,
    LayerDown,
    LayerDelete,
    AddText,
    SettingsOpened,
    PreviousPage,
    NextPage,
    Revert,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BenchIndexAction {
    Filter,
    Pattern,
    Effect,
    Layer,
    Font,
    Material,
    SprayMode,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BenchTextAction {
    Text,
    BodyColor,
    LegendColor,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Adjustment {
    FontSize,
    Rotation,
    Opacity,
    Scale,
    SprayRadius,
    SpraySoftness,
    SprayFlow,
    SpraySaturation,
    SprayOpacity,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Left,
    Up,
    Down,
    Right,
}

#[cfg(feature = "ui")]
mod canvas;
#[cfg(feature = "ui")]
pub mod frame_clock;
#[cfg(feature = "ui")]
mod plate;
#[cfg(feature = "ui")]
mod settings;
#[cfg(feature = "ui")]
mod startup;
#[cfg(feature = "ui")]
mod view;
#[cfg(feature = "ui")]
mod win_app;
#[cfg(feature = "ui")]
pub use win_app::{Report, WM_BIND_KEY, WM_DEVICES_CHANGED, WM_REPORT, run, run_embedded};
#[cfg(feature = "ui")]
static CONNECTED: std::sync::Mutex<Vec<keycap_profile::Device>> = std::sync::Mutex::new(Vec::new());

#[cfg(feature = "ui")]
pub fn update_devices(devices: Vec<keycap_profile::Device>) -> bool {
    let mut live = CONNECTED.lock().unwrap();
    if *live == devices { return false; }
    *live = devices;
    true
}

#[cfg(feature = "ui")]
pub fn tray_icon_pixels(side: u32) -> std::io::Result<Vec<u32>> {
    let mut rt = canvas::GdiRuntime::new()?;
    Ok(rt.icon(canvas::IconId::Mark, side, None).data.clone())
}
