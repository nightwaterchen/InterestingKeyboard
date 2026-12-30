mod collections;
mod legend;
pub use legend::text_for;

use serde_json::{Value, json};
use std::{
    collections::HashSet,
    env, fs, io,
    path::{Path, PathBuf},
    sync::OnceLock,
};

const PROFILE: &str = "keycap_profile.json";
const CUSTOM: &str = "keycap_custom_styles.json";
pub const PORTABLE: bool = cfg!(feature = "portable");

mod devices;
pub use devices::{Device, DeviceKind, device_rows, template};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RandomMode {
    Off,
    Selected,
    All,
}

fn random_device_key(layout: &str) -> String {
    let kind = match DeviceKind::from_layout(layout) {
        DeviceKind::Keyboard => "keyboard",
        DeviceKind::Mouse => "mouse",
        DeviceKind::Gamepad => "gamepad",
    };
    match layout.split_once('@') {
        Some((_, source)) => format!("{kind}@{source}"),
        None => kind.to_owned(),
    }
}

/// Keep the three original file values readable when editing either switch.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Boundaries {
    pub taskbar: bool,
    pub fall_off: bool,
}

impl Boundaries {
    pub fn read(data: &Value) -> Self {
        let mode = data["taskbar_intercept_mode"].as_str();
        Self {
            taskbar: !matches!(mode, Some("none" | "screen" | "off")),
            fall_off: matches!(mode, Some("off" | "taskbar_only")),
        }
    }

    pub fn mode(self) -> &'static str {
        match (self.taskbar, self.fall_off) {
            (true, false) => "all",
            (false, false) => "none",
            (false, true) => "off",
            (true, true) => "taskbar_only",
        }
    }
}

/// Factory colours are a visual fallback. They never become saved assignments.
pub fn default_cap_style(key: &str) -> Value {
    let (body, ink) = match key {
        "Esc" | "Enter" => ("#ed753e", "#352017"),
        "Backspace" | "Tab" | "Caps" | "LeftShift" | "RightShift" | "LeftCtrl" | "RightCtrl"
        | "LeftAlt" | "RightAlt" | "LeftWin" | "Fn" | "Menu" | "Del" | "End" | "PgDn" | "PgUp"
        | "Home" | "Ins" | "NumLock" | "NumSlash" | "NumStar" | "NumMinus" | "NumPlus"
        | "NumEnter" | "Prt" | "Scr" | "Pause" | "F5" | "F6" | "F7" | "F8" => {
            ("#c5ccd0", "#263136")
        }
        "ArrowUp" | "ArrowDown" | "ArrowLeft" | "ArrowRight" => ("#637783", "#ffffff"),
        _ => ("#f6f4ec", "#28343b"),
    };
    json!({"title": "默认键帽", "color": body, "text_color": ink, "material": "opaque"})
}

pub fn user_dir() -> PathBuf {
    if let Some(path) = env::var_os("KEYCAP_USER_DIR").filter(|p| !p.is_empty()) {
        return PathBuf::from(path);
    }
    if PORTABLE {
        return env::current_exe()
            .expect("无法定位便携版程序")
            .with_file_name("data");
    }
    PathBuf::from(env::var_os("APPDATA").unwrap_or_default())
        .join("Godot/app_userdata/键帽替换框架版")
}

fn catalog() -> &'static Value {
    static CATALOG: OnceLock<Value> = OnceLock::new();
    CATALOG.get_or_init(|| {
        let mut data = serde_json::from_str(include_str!(
            "../data/keycap_catalog.json"
        ))
        .expect("内置键帽目录无效");
        collections::extend(&mut data);
        data
    })
}

fn items(value: &Value) -> &[Value] {
    value.as_array().map(Vec::as_slice).unwrap_or_default()
}

/// Retired catalog entries remain addressable by existing assignments.
pub fn catalog_visible(style: &Value) -> bool {
    !matches!(style["id"].as_str(), Some(
        "blank_special" | "blank_icon" | "icon_star" | "icon_arrow" | "icon_badge"
    ))
}

fn defaults() -> Value {
    json!({
        "version": 11, "current_layout_id": "full_104",
        "assignments": {"full_104": {}}, "layout_custom_styles": {"full_104": {}},
        "taskbar_intercept_mode": "all", "overlay_screen_index": 0,
        "overlay_hud_has_saved_position": false, "overlay_hud_position": {"x":0,"y":0},
        "overlay_always_on_top": true, "start_with_windows": false, "show_taskbar_icon": true,
        "ui_language": "zh", "gamepad_visual_layout_id": "gamepad_xbox",
        "mouse_input_enabled": true, "gamepad_input_enabled": true,
        "keyboard_random_play_enabled": false, "mouse_random_play_enabled": true,
        "gamepad_random_play_enabled": true, "keycap_effect_auto_enabled": false,
        "device_random_modes": {},
        "keycap_launch_direction": "up", "keycap_gravity_direction": "down",
        "keycap_launch_force_scale": 1.0, "keycap_ui_scale": 1.0, "hud_scale": 1.0,
        "hud_pop_enabled": true
    })
}

fn read_bytes(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err),
    }
}

fn parse_object(path: &Path, bytes: Option<&[u8]>) -> io::Result<Option<Value>> {
    let Some(bytes) = bytes else { return Ok(None) };
    let value: Value = serde_json::from_slice(
        bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes),
    )
    .map_err(|err| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{} · {err}", path.display()),
        )
    })?;
    if !value.is_object() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{} 需要 JSON 对象", path.display()),
        ));
    }
    Ok(Some(value))
}

fn load_data(dir: &Path, bytes: Option<&[u8]>) -> io::Result<Value> {
    let mut data = defaults();
    if let Some(Value::Object(saved)) = parse_object(&dir.join(PROFILE), bytes)? {
        data.as_object_mut().unwrap().extend(saved);
    } else {
        // A missing field in a saved profile still uses its historical default.
        data["overlay_floating"] = json!("pet");
        // The lesson to resume, counted from one. Older profiles have none.
        data["overlay_tutorial"] = json!(1);
        data["keycap_effect_auto_enabled"] = json!(true);
        data["workbench_plate_skin"] = json!("graphite");
        data["taskbar_intercept_mode"] = json!("taskbar_only");
        data["mouse_random_play_enabled"] = json!(false);
        data["gamepad_random_play_enabled"] = json!(false);
    }
    for field in ["assignments", "layout_custom_styles"] {
        if !data[field].is_object() {
            data[field] = json!({});
        }
        if let Some(layouts) = data[field].as_object_mut() {
            for keys in layouts.values_mut() {
                if !keys.is_object() {
                    *keys = json!({});
                }
            }
        }
    }
    if !data["device_random_modes"].is_object() {
        data["device_random_modes"] = json!({});
    }
    // Split the old shared controller artwork once, including offline pads.
    if !data["input_devices"].is_array() && data["gamepad_devices"].is_array() {
        let rows = device_rows(&data);
        for device in rows.iter().filter(|d| d.kind == DeviceKind::Gamepad) {
            for field in ["assignments", "layout_custom_styles"] {
                if let Some(saved) = data[field].get(template(&device.layout)).cloned() {
                    data[field][&device.layout] = saved;
                }
            }
        }
        data["input_devices"] = Value::Array(rows.iter().map(Device::saved).collect());
    }
    Ok(data)
}

fn load_catalog(dir: &Path) -> io::Result<Value> {
    let path = dir.join(CUSTOM);
    let mut data = parse_object(&path, read_bytes(&path)?.as_deref())?
        .unwrap_or_else(|| json!({"version": 1}));
    if data.get("styles").is_none() {
        data["styles"] = json!([]);
    }
    if !data["styles"].is_array() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "自定义键帽目录需要样式列表",
        ));
    }
    Ok(data)
}

fn write_json(dir: &Path, name: &str, data: &Value) -> io::Result<Vec<u8>> {
    let tmp = dir.join(format!("{name}.tmp"));
    let bytes = serde_json::to_vec_pretty(data)?;
    fs::write(&tmp, &bytes)?;
    fs::rename(tmp, dir.join(name))?;
    Ok(bytes)
}

/// Both the HUD and the editor save this same legacy file. Apply only the
/// fields changed by this instance to the latest version under the file lock.
fn merge_edits(base: &Value, edited: &Value, latest: &mut Value) {
    if base == edited {
        return;
    }
    if let (Some(before), Some(after), Some(target)) =
        (base.as_object(), edited.as_object(), latest.as_object_mut())
    {
        for key in before.keys().filter(|key| !after.contains_key(*key)) {
            target.remove(key);
        }
        for (key, value) in after {
            if before.get(key) == Some(value) {
                continue;
            }
            if let Some(old) = before.get(key) {
                merge_edits(old, value, target.entry(key).or_insert(Value::Null));
            } else if value.is_object() && target.get(key).is_some_and(Value::is_object) {
                merge_edits(&json!({}), value, target.get_mut(key).unwrap());
            } else {
                target.insert(key.clone(), value.clone());
            }
        }
    } else {
        *latest = edited.clone();
    }
}

pub struct Profile {
    pub data: Value,
    original: Option<Vec<u8>>,
    user_styles: Vec<Value>,
    dir: PathBuf,
}

impl Profile {
    pub fn is_new(&self) -> bool {
        self.original.is_none()
    }

    pub fn load() -> io::Result<Self> {
        Self::load_in(user_dir())
    }

    pub fn load_in(dir: impl AsRef<Path>) -> io::Result<Self> {
        let dir = dir.as_ref().to_owned();
        let original = read_bytes(&dir.join(PROFILE))?;
        let data = load_data(&dir, original.as_deref())?;
        let custom = load_catalog(&dir)?;
        let user_styles = items(&custom["styles"]).to_owned();
        Ok(Self {
            original,
            data,
            user_styles,
            dir,
        })
    }

    /// Settings edit a clean snapshot. Re-read it only if another writer
    /// has changed the document, e.g. via the tray while the window was hidden.
    pub fn reload_settings(&mut self) -> io::Result<()> {
        let disk = read_bytes(&self.dir.join(PROFILE))?;
        if disk != self.original {
            self.data = load_data(&self.dir, disk.as_deref())?;
            self.original = disk;
        }
        Ok(())
    }

    fn lock_files(&self) -> io::Result<fs::File> {
        fs::create_dir_all(&self.dir)?;
        let lock = fs::File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.dir.join("keycap_profile.lock"))?;
        lock.lock()?;
        Ok(lock)
    }

    fn merged_data(&self, disk: Option<&[u8]>) -> io::Result<Value> {
        let mut latest = load_data(&self.dir, disk)?;
        let base = load_data(&self.dir, self.original.as_deref())?;
        merge_edits(&base, &self.data, &mut latest);
        Ok(latest)
    }

    pub fn save(&mut self) -> io::Result<()> {
        let _lock = self.lock_files()?;
        // A drag usually changes only this editor. Check exact bytes under the
        // existing lock and parse the two snapshots only after an external edit.
        let disk = read_bytes(&self.dir.join(PROFILE))?;
        if disk == self.original {
            self.original = Some(write_json(&self.dir, PROFILE, &self.data)?);
        } else {
            let latest = self.merged_data(disk.as_deref())?;
            self.original = Some(write_json(&self.dir, PROFILE, &latest)?);
            self.data = latest;
        }
        Ok(())
    }

    /// Moving the pet also writes the profile. Keep the warmed textures
    /// unless the source for a cap or its printed legend actually changed.
    pub fn same_caps(&self, other: &Self) -> bool {
        self.user_styles == other.user_styles
            && [
                "current_layout_id",
                "input_devices",
                "gamepad_visual_layout_id",
                "keycap_ui_scale",
                "keyboard_random_play_enabled",
                "mouse_random_play_enabled",
                "gamepad_random_play_enabled",
                "device_random_modes",
                "assignments",
                "layout_custom_styles",
            ]
            .iter()
            .all(|&field| self.data[field] == other.data[field])
    }

    /// A single appearance, separate from the large shared editor document.
    /// It contains no input timestamps or key history.
    pub fn pet_head(&self) -> io::Result<Option<Value>> {
        let path = self.dir.join("keycap_pet_head.json");
        parse_object(&path, read_bytes(&path)?.as_deref())
    }

    pub fn save_pet_head(&self, head: &Value) -> io::Result<()> {
        fs::create_dir_all(&self.dir)?;
        write_json(&self.dir, "keycap_pet_head.json", head).map(drop)
    }

    pub fn materials(&self) -> &[Value] {
        items(&catalog()["materials"])
    }

    pub fn is_global_custom(&self, id: &str) -> bool {
        self.user_styles.iter().any(|style| style["id"] == id)
    }

    pub fn user_styles(&self) -> &[Value] {
        &self.user_styles
    }

    pub fn restore_user_styles(&mut self, styles: Vec<Value>) -> io::Result<()> {
        let _lock = self.lock_files()?;
        let mut catalog = load_catalog(&self.dir)?;
        catalog["styles"] = Value::Array(styles);
        self.write_catalog(catalog)
    }

    fn write_catalog(&mut self, mut catalog: Value) -> io::Result<()> {
        write_json(&self.dir, CUSTOM, &catalog)?;
        self.user_styles = std::mem::take(catalog["styles"].as_array_mut().unwrap());
        Ok(())
    }

    pub fn save_global_style(&mut self, style: Value) -> io::Result<()> {
        let id = style["id"]
            .as_str()
            .filter(|id| !id.is_empty())
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "自定义键帽缺少编号"))?;
        let _lock = self.lock_files()?;
        let mut catalog = load_catalog(&self.dir)?;
        let styles = catalog["styles"].as_array_mut().unwrap();
        if let Some(old) = styles.iter_mut().find(|old| old["id"] == id) {
            *old = style;
        } else {
            styles.push(style);
        }
        self.write_catalog(catalog)
    }

    pub fn duplicate_global_style(&mut self, id: &str, new_id: &str) -> io::Result<()> {
        let _lock = self.lock_files()?;
        let mut catalog = load_catalog(&self.dir)?;
        let styles = catalog["styles"].as_array_mut().unwrap();
        let mut copy = styles
            .iter()
            .find(|s| s["id"] == id)
            .cloned()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "没有找到自定义键帽"))?;
        if new_id.is_empty() || styles.iter().any(|s| s["id"] == new_id) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "新键帽需要独立编号",
            ));
        }
        keycap_spec::SpecialKind::preserve(&mut copy);
        copy["id"] = json!(new_id);
        copy["title"] = json!(format!("复制-{}", copy["title"].as_str().unwrap_or(id)));
        copy["custom"] = json!(true);
        copy["copied_from"] = json!(id);
        copy["workbench_editing"] = json!(false);
        styles.push(copy);
        self.write_catalog(catalog)
    }

    pub fn delete_global_style(&mut self, id: &str) -> io::Result<()> {
        let _lock = self.lock_files()?;
        let mut catalog = load_catalog(&self.dir)?;
        let styles = catalog["styles"].as_array_mut().unwrap();
        let index = styles
            .iter()
            .position(|s| s["id"] == id)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "没有找到自定义键帽"))?;
        styles.remove(index);
        let mut latest = self.merged_data(read_bytes(&self.dir.join(PROFILE))?.as_deref())?;
        for keys in latest["assignments"].as_object_mut().unwrap().values_mut() {
            if let Some(keys) = keys.as_object_mut() {
                keys.retain(|_, style| style != id);
            }
        }
        // Persist assignments first so a retry can never leave a missing style on the board.
        self.original = Some(write_json(&self.dir, PROFILE, &latest)?);
        self.data = latest;
        self.write_catalog(catalog)
    }
    pub fn presets(&self) -> &[Value] {
        items(&catalog()["presets"])
    }

    fn global_styles(&self) -> impl Iterator<Item = &Value> {
        items(&catalog()["blank_styles"])
            .iter()
            .chain(items(&catalog()["styles"]))
            .chain(&self.user_styles)
    }

    pub fn styles(&self, layout: &str) -> Vec<Value> {
        self.iter_styles(layout).cloned().collect()
    }

    pub fn iter_styles(&self, layout: &str) -> impl Iterator<Item = &Value> {
        self.global_styles()
            .chain(
                self.data["layout_custom_styles"][layout]
                    .as_object()
                    .into_iter()
                    .flat_map(|styles| styles.values()),
            )
    }

    pub fn style_by_id(&self, layout: &str, id: &str) -> Option<&Value> {
        self.global_styles()
            .find(|style| style["id"] == id)
            .or_else(|| {
                self.data["layout_custom_styles"][layout]
                    .get(id)
                    .filter(|v| v.is_object())
            })
    }

    pub fn style(&self, layout: &str, key: &str) -> Option<Value> {
        let id = self.data["assignments"][layout][key].as_str()?;
        Some(legend::resolve(self.style_by_id(layout, id)?.clone(), key))
    }

    pub fn random_mode(&self, layout: &str) -> RandomMode {
        match self.data["device_random_modes"][random_device_key(layout)].as_str() {
            Some("off") => RandomMode::Off,
            Some("selected") => RandomMode::Selected,
            Some("all") => RandomMode::All,
            _ => match DeviceKind::from_layout(layout) {
                DeviceKind::Keyboard if self.data["keyboard_random_play_enabled"] == true => {
                    RandomMode::Selected
                }
                DeviceKind::Mouse if self.data["mouse_random_play_enabled"] == true => {
                    RandomMode::All
                }
                DeviceKind::Gamepad if self.data["gamepad_random_play_enabled"] == true => {
                    RandomMode::All
                }
                _ => RandomMode::Off,
            },
        }
    }

    pub fn set_random_mode(&mut self, layout: &str, mode: RandomMode) {
        let value = match mode {
            RandomMode::Off => "off",
            RandomMode::Selected => "selected",
            RandomMode::All => "all",
        };
        self.data["device_random_modes"][random_device_key(layout)] = json!(value);
    }

    /// Random playback applies to every runtime key, without changing assignments.
    pub fn runtime_style(&self, layout: &str, key: &str) -> Option<Value> {
        let pool: Vec<&Value> = match self.random_mode(layout) {
            RandomMode::Off => return self.style(layout, key),
            RandomMode::All => self.global_styles()
                .filter(|s| catalog_visible(s) && s["preset_only"] != true)
                .collect(),
            RandomMode::Selected => {
                let mut seen = HashSet::new();
                self.data["assignments"][layout]
                    .as_object()
                    .into_iter()
                    .flat_map(|keys| keys.values())
                    .filter_map(Value::as_str)
                    .filter(|id| seen.insert(*id))
                    .filter_map(|id| self.style_by_id(layout, id))
                    .collect()
            }
        };
        fastrand::choice(pool)
            .map(|style| legend::resolve(style.clone(), key))
            .or_else(|| self.style(layout, key))
    }

    pub fn assign(&mut self, layout: &str, key: &str, id: &str) {
        if id.is_empty() {
            if let Some(keys) = self.data["assignments"][layout].as_object_mut() {
                keys.remove(key);
            }
        } else {
            self.data["assignments"][layout][key] = json!(id);
        }
    }

    pub fn set_custom_style(&mut self, layout: &str, id: &str, mut style: Value) {
        if id.is_empty() || !style.is_object() {
            return;
        }
        keycap_spec::SpecialKind::preserve(&mut style);
        style["id"] = json!(id);
        style["layout_id"] = json!(layout);
        style["layout_local"] = json!(true);
        style["custom"] = json!(true);
        self.data["layout_custom_styles"][layout][id] = style;
    }
}
