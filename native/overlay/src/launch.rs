use keycap_physics::Direction;
use keycap_profile::Boundaries;
use keycap_spec::{Material, PhysicsMaterial, layout::key_units};
use serde_json::Value;
use windows_sys::Win32::Foundation::RECT;

pub(crate) fn number_setting(value: &Value, default: f32, min: f32, max: f32) -> f32 {
    value
        .as_f64()
        .map_or(default, |n| (n as f32).clamp(min, max))
}

pub(crate) fn keycap_scale(profile: &Value) -> f32 {
    number_setting(&profile["keycap_ui_scale"], 1., 0.55, 1.35)
}

pub(crate) struct LaunchSettings {
    pub intercept: Boundaries,
    direction: Direction,
    gravity_sign: f32,
    automatic: bool,
    force: f32,
    pub scale: f32,
}

impl From<&Value> for LaunchSettings {
    fn from(profile: &Value) -> Self {
        Self {
            intercept: Boundaries::read(profile),
            direction: Direction::from(profile["keycap_launch_direction"].as_str().unwrap_or("up")),
            gravity_sign: if profile["keycap_gravity_direction"] == "up" {
                -1.0
            } else {
                1.0
            },
            automatic: profile["keycap_effect_auto_enabled"] == true,
            force: number_setting(&profile["keycap_launch_force_scale"], 1.0, 0.5, 1.5),
            scale: keycap_scale(profile),
        }
    }
}

impl LaunchSettings {
    pub fn size(&self, layout: &str, key_id: &str) -> (u32, u32) {
        let (width, height) = key_units(layout, key_id);
        // 1U is 108 physical pixels before the user scale, independent of DPI.
        let pixels = |units: f32| (units * 108. * self.scale).round() as u32;
        (pixels(width), pixels(height))
    }
}

pub(crate) struct LaunchPlan {
    pub size: (u32, u32),
    pub direction: Direction,
    pub gravity: f32,
    pub force: f32,
    pub material: PhysicsMaterial,
}

pub(crate) fn launch_plan(
    settings: &LaunchSettings,
    size: (u32, u32),
    material: Material,
    hud: RECT,
    work: RECT,
) -> LaunchPlan {
    let mut direction = settings.direction;
    let mut gravity = settings.gravity_sign;
    if settings.automatic {
        direction = [
            ((hud.left - work.left).abs(), Direction::Right),
            ((work.right - hud.right).abs(), Direction::Left),
            ((hud.top - work.top).abs(), Direction::Down),
            ((work.bottom - hud.bottom).abs(), Direction::Up),
        ]
        .into_iter()
        .min_by_key(|(distance, _)| *distance)
        .unwrap()
        .1;
        // Compare centres without rounding, independently of the nearest edge.
        gravity = if hud.top + hud.bottom < work.top + work.bottom {
            -1.0
        } else {
            1.0
        };
    }
    LaunchPlan {
        size,
        direction,
        gravity,
        force: settings.force,
        material: material.physics(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use keycap_spec::BaseMaterial;
    use serde_json::json;

    const FINISH: Material = Material::Standard(BaseMaterial::Metal);
    #[test]
    fn taskbar_and_fall_off_are_independent_and_read_legacy_modes() {
        assert_eq!(LaunchSettings::from(&Value::Null).intercept.mode(), "all");
        for (mode, taskbar, fall_off) in [
            ("all", true, false),
            ("legacy", true, false),
            ("none", false, false),
            ("screen", false, false),
            ("off", false, true),
            ("taskbar_only", true, true),
        ] {
            let settings = LaunchSettings::from(&json!({"taskbar_intercept_mode": mode}));
            assert_eq!(settings.intercept, Boundaries { taskbar, fall_off });
        }
    }

    #[test]
    fn hardware_key_aliases_select_the_same_faces_as_the_workbench() {
        use crate::input::Key;
        let settings = LaunchSettings::from(&Value::Null);
        for (vk, extended, id, pixels) in [
            (0x08, false, "Backspace", (216, 108)),
            (0x0d, false, "Enter", (243, 108)),
            (0xa1, false, "RightShift", (297, 108)),
            (0x5d, true, "Menu", (135, 108)),
            (0x6b, false, "NumPlus", (108, 221)),
            (0x0d, true, "NumEnter", (108, 221)),
            (0xdc, false, "Backslash", (162, 108)),
            (0xe2, false, "Backslash", (162, 108)),
        ] {
            let key = Key::new(vk, 0, extended);
            assert_eq!(key.id(), id);
            let plan = launch_plan(
                &settings,
                settings.size("full_104", &key.id()),
                FINISH,
                RECT::default(),
                RECT::default(),
            );
            assert_eq!(plan.size, pixels, "{id}");
        }
    }

    #[test]
    fn manual_settings_clamp_to_physical_pixel_baseline_without_dpi_inflation() {
        let settings = LaunchSettings::from(
            &json!({"keycap_ui_scale":2, "keycap_gravity_direction":"up",
            "keycap_launch_direction":"right", "keycap_launch_force_scale":0.1}),
        );
        let plan = launch_plan(
            &settings,
            settings.size("full_104", "RightShift"),
            FINISH,
            RECT::default(),
            RECT::default(),
        );
        assert_eq!(plan.size, (401, 146));
        assert_eq!(plan.direction, Direction::Right);
        assert_eq!((plan.force, plan.gravity), (0.5, -1.0));
        assert_eq!(plan.material, FINISH.physics());
    }
    #[test]
    fn automatic_launch_uses_the_nearest_edge_in_desktop_coordinates() {
        let work = RECT {
            left: -1920,
            top: -200,
            right: 0,
            bottom: 880,
        };
        for manual in ["up", "down"] {
            let settings = LaunchSettings::from(
                &json!({"keycap_effect_auto_enabled":true,"keycap_gravity_direction":manual}),
            );
            // This monitor's work area has its midline at desktop y = 340.
            for (x, y, dir, g) in [
                (-1910, 339, Direction::Right, -1.0),
                (-1910, 340, Direction::Right, 1.0),
                (-1910, 341, Direction::Right, 1.0),
                (-10, 339, Direction::Left, -1.0),
                (-10, 341, Direction::Left, 1.0),
                (-960, -180, Direction::Down, -1.0),
                (-960, 860, Direction::Up, 1.0),
                (-1900, -180, Direction::Right, -1.0),
            ] {
                let hud = RECT {
                    left: x - 10,
                    top: y - 10,
                    right: x + 10,
                    bottom: y + 10,
                };
                let plan =
                    launch_plan(&settings, settings.size("full_104", "A"), FINISH, hud, work);
                assert_eq!((plan.direction, plan.gravity), (dir, g), "{manual} {x} {y}");
            }
        }
    }
}
