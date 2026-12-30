use keycap_profile::{Boundaries, Profile};
use serde_json::{Value, json};
use std::io;

type OptionSpec = (&'static str, &'static str, &'static str);

enum Setting {
    Header,
    Screen,
    Choice(&'static [OptionSpec]),
    Toggle,
    Scale(f32, f32),
}

struct Field(&'static str, &'static str, &'static str, Setting);

const FIELDS: &[Field] = &[
    Field("_desktop", "桌面表现", "Desktop", Setting::Header),
    Field(
        "overlay_always_on_top",
        "窗口置顶",
        "Always on top",
        Setting::Toggle,
    ),
    Field(
        "overlay_screen_index",
        "所在屏幕",
        "Display",
        Setting::Screen,
    ),
    Field(
        "overlay_floating",
        "悬浮模式",
        "Floating mode",
        Setting::Choice(&[
            ("hidden", "仅托盘图标", "Tray only"),
            ("hud", "组合键 HUD", "Combo HUD"),
            ("pet", "键帽桌宠", "Keycap pet"),
        ]),
    ),
    Field("hud_pop_enabled", "HUD 弹动", "HUD bounce", Setting::Toggle),
    Field(
        "intercept_taskbar",
        "任务栏拦截",
        "Block at taskbar",
        Setting::Toggle,
    ),
    Field(
        "fall_off_screen",
        "掉出屏幕",
        "Fall off screen",
        Setting::Toggle,
    ),
    Field(
        "_effect",
        "键帽喷出效果",
        "Launch & Gravity",
        Setting::Header,
    ),
    Field(
        "keycap_effect_auto_enabled",
        "自动切换效果",
        "Auto by screen edge",
        Setting::Toggle,
    ),
    Field(
        "keycap_launch_direction",
        "喷出方向",
        "Launch direction",
        Setting::Choice(&[
            ("up", "上", "Up"),
            ("down", "下", "Down"),
            ("left", "左", "Left"),
            ("right", "右", "Right"),
        ]),
    ),
    Field(
        "keycap_gravity_direction",
        "重力方向",
        "Gravity direction",
        Setting::Choice(&[("down", "下", "Down"), ("up", "上", "Up")]),
    ),
    Field(
        "keycap_launch_force_scale",
        "弹出力度",
        "Launch force",
        Setting::Scale(0.5, 1.5),
    ),
    Field("_scale", "尺寸缩放", "Sizing", Setting::Header),
    Field(
        "keycap_ui_scale",
        "键帽与桌宠尺寸",
        "Keycap & pet size",
        Setting::Scale(0.55, 1.35),
    ),
    Field(
        "hud_scale",
        "组合键 HUD 尺寸",
        "Shortcut HUD size",
        Setting::Scale(0.65, 1.45),
    ),
    Field("_input", "输入", "Input", Setting::Header),
    Field(
        "mouse_input_enabled",
        "鼠标输入",
        "Mouse input",
        Setting::Toggle,
    ),
    Field("_general", "常规", "General", Setting::Header),
    Field(
        crate::theme::KEY,
        "界面主题",
        "Theme",
        Setting::Choice(&[("fog", "浅色", "Light"), ("graphite", "深色", "Dark")]),
    ),
    Field(
        "ui_language",
        "界面语言",
        "Language",
        Setting::Choice(&[("zh", "中文", "中文"), ("en", "English", "English")]),
    ),
    Field(
        "start_with_windows",
        "开机启动",
        "Launch at sign-in",
        Setting::Toggle,
    ),
];

#[derive(Clone, Debug)]
pub struct SettingsChoice {
    pub name: String,
    pub value: String,
}

#[derive(Clone, Debug, Default)]
pub struct SettingsItem {
    pub key: String,
    pub title: String,
    pub kind: &'static str,
    pub disabled: bool,
    pub selected: String,
    pub choices: Vec<SettingsChoice>,
    pub amount: f32,
    pub minimum: f32,
    pub maximum: f32,
}

#[derive(Default)]
pub struct SettingsState {
    pub rows: Vec<SettingsItem>,
    pub error_text: String,
    pub english: bool,
    pub scroll_y: f32,
    pub device_menu: Option<String>,
    pub dark: bool,
    profile: Option<Profile>,
    startup: Option<bool>,
}

fn screen_count() -> usize {
    if std::env::var_os("KEYCAP_WORKBENCH_OFFSCREEN_CHILD").is_some() {
        return 2;
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::{
            Foundation::{LPARAM, RECT},
            Graphics::Gdi::{EnumDisplayMonitors, HDC, HMONITOR},
        };
        unsafe extern "system" fn count_cb(
            _: HMONITOR,
            _: HDC,
            _: *mut RECT,
            data: LPARAM,
        ) -> windows_sys::core::BOOL {
            unsafe { *(data as *mut usize) += 1 };
            1
        }
        let mut count = 0usize;
        unsafe {
            EnumDisplayMonitors(
                std::ptr::null_mut(),
                std::ptr::null(),
                Some(count_cb),
                &mut count as *mut _ as LPARAM,
            );
        }
        return count.max(1);
    }
    #[cfg(not(windows))]
    {
        1
    }
}

fn choices(options: &[OptionSpec], english: bool) -> Vec<SettingsChoice> {
    options
        .iter()
        .map(|(value, zh, en)| SettingsChoice {
            name: (if english { *en } else { *zh }).into(),
            value: (*value).into(),
        })
        .collect()
}

impl SettingsState {
    pub fn new() -> Self {
        let mut s = Self::default();
        s.load_profile();
        s
    }

    pub fn refresh(&mut self) {
        // Query only on opening the drawer or after the user toggles startup.
        // A saved preference from a previous installation is not consent.
        let isolated = std::env::var_os("KEYCAP_USER_DIR").is_some_and(|p| !p.is_empty())
            || std::env::var_os("KEYCAP_WORKBENCH_OFFSCREEN_CHILD").is_some();
        let startup = (!isolated).then(crate::startup::enabled).transpose();
        self.startup = startup.as_ref().ok().copied().flatten();
        self.load_profile();
        if let Err(e) = startup {
            self.error_text = format!("无法读取开机启动任务。{e}");
        }
    }

    fn load_profile(&mut self) {
        match self.current_profile() {
            Ok(profile) => self.populate(profile),
            Err(e) => {
                self.profile = None;
                self.error_text = e.to_string();
            }
        }
    }

    fn current_profile(&mut self) -> io::Result<Profile> {
        if let Some(mut profile) = self.profile.take() {
            profile.reload_settings()?;
            Ok(profile)
        } else {
            Profile::load()
        }
    }

    fn populate(&mut self, profile: Profile) {
        let english = profile.data["ui_language"] == "en";
        let automatic = profile.data["keycap_effect_auto_enabled"] == true;
        let bounds = Boundaries::read(&profile.data);
        let screens = screen_count();
        let mut rows = Vec::with_capacity(FIELDS.len());
        for Field(key, zh, en, kind) in FIELDS {
            let saved = &profile.data[*key];
            let mut row = SettingsItem {
                key: (*key).into(),
                title: (if english { *en } else { *zh }).into(),
                kind: "choices",
                disabled: automatic
                    && matches!(*key, "keycap_launch_direction" | "keycap_gravity_direction"),
                ..Default::default()
            };
            match kind {
                Setting::Header => {
                    row.kind = "header";
                }
                Setting::Screen => {
                    let current = saved
                        .as_u64()
                        .unwrap_or(0)
                        .min(screens.saturating_sub(1) as u64);
                    row.selected = current.to_string();
                    row.choices = (0..screens)
                        .map(|index| SettingsChoice {
                            name: if english {
                                format!("Screen {}", index + 1)
                            } else {
                                format!("屏幕 {}", index + 1)
                            },
                            value: index.to_string(),
                        })
                        .collect();
                }
                Setting::Toggle => {
                    let on = match *key {
                        "start_with_windows" => {
                            row.disabled = self.startup.is_none();
                            self.startup.unwrap_or(false)
                        }
                        "intercept_taskbar" => bounds.taskbar,
                        "fall_off_screen" => bounds.fall_off,
                        _ => saved == true,
                    };
                    row.selected = on.to_string();
                    row.choices = choices(&[("true", "开", "On"), ("false", "关", "Off")], english);
                }
                Setting::Choice(options) => {
                    let current = saved.as_str().unwrap_or("");
                    row.selected = options
                        .iter()
                        .find(|o| o.0 == current)
                        .unwrap_or(&options[0])
                        .0
                        .into();
                    row.choices = choices(options, english);
                }
                Setting::Scale(min, max) => {
                    row.kind = "range";
                    row.minimum = *min;
                    row.maximum = *max;
                    row.amount = (saved.as_f64().unwrap_or(1.0) as f32).clamp(*min, *max);
                }
            }
            rows.push(row);
        }
        self.rows = rows;
        self.english = english;
        self.dark = profile.data[crate::theme::KEY] == "graphite";
        self.error_text.clear();
        self.profile = Some(profile);
    }

    pub fn change_value(&mut self, key: &str, value: &str) {
        if self.rows.iter().any(|row| row.key == key && row.disabled) {
            return;
        }
        if key == "start_with_windows" {
            let Ok(enable) = value.parse::<bool>() else {
                return;
            };
            if self.startup.is_some_and(|current| current != enable) {
                let result = crate::startup::set_enabled(enable);
                self.refresh();
                if let Err(e) = result {
                    self.error_text = format!("无法更新开机启动任务。{e}");
                }
            }
            return;
        }
        let Some(field) = FIELDS.iter().find(|field| field.0 == key) else {
            return;
        };
        let next = match &field.3 {
            Setting::Toggle => json!(value == "true"),
            Setting::Screen => {
                let Ok(index) = value.parse::<usize>() else {
                    return;
                };
                if index >= screen_count() {
                    return;
                }
                json!(index)
            }
            Setting::Choice(opts) if opts.iter().any(|o| o.0 == value) => json!(value),
            _ => return,
        };
        self.apply_update(key, next);
    }

    pub fn change_scale(&mut self, key: &str, amount: f32) {
        let Some(Field(_, _, _, Setting::Scale(min, max))) =
            FIELDS.iter().find(|field| field.0 == key)
        else {
            return;
        };
        let rounded = (amount.clamp(*min, *max) as f64 * 100.0).round() / 100.0;
        self.apply_update(key, json!(rounded));
    }

    fn apply_update(&mut self, key: &str, value: Value) {
        let result = (|| -> io::Result<Profile> {
            // Profile::save checks the original bytes under the file lock
            // and merges concurrent tray edits. Reuse that same snapshot.
            let mut profile = self.current_profile()?;
            let (key, value) = if matches!(key, "intercept_taskbar" | "fall_off_screen") {
                let mut bounds = Boundaries::read(&profile.data);
                if key == "intercept_taskbar" {
                    bounds.taskbar = value == true;
                } else {
                    bounds.fall_off = value == true;
                }
                ("taskbar_intercept_mode", json!(bounds.mode()))
            } else {
                (key, value)
            };
            if key == "overlay_screen_index" {
                if profile.data[key] == value
                    && profile.data["overlay_hud_has_saved_position"] != true
                {
                    return Ok(profile);
                }
                profile.data[key] = value;
                profile.data["overlay_hud_has_saved_position"] = json!(false);
            } else {
                if profile.data[key] == value {
                    return Ok(profile);
                }
                profile.data[key] = value;
            }
            profile.save()?;
            Ok(profile)
        })();
        match result {
            Ok(profile) => self.populate(profile),
            Err(e) => {
                self.profile = None;
                self.error_text = e.to_string();
            }
        }
    }
}

#[test]
fn startup_switch_uses_windows_state_instead_of_legacy_preferences() {
    for (task, saved, expected) in [
        (Some(false), true, "false"),
        (Some(true), false, "true"),
        (None, true, "false"),
    ] {
        let mut profile = Profile::load_in(std::env::temp_dir().join("keycap-startup-test")).unwrap();
        profile.data["start_with_windows"] = json!(saved);
        let mut settings = SettingsState {
            startup: task,
            ..SettingsState::default()
        };
        settings.populate(profile);
        let row = settings.rows.iter().find(|row| row.key == "start_with_windows").unwrap();
        assert_eq!(row.selected, expected);
        assert_eq!(row.disabled, task.is_none());
    }
}
