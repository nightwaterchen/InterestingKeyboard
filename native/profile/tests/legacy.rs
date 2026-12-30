use keycap_profile::{Device, DeviceKind, Profile, RandomMode};
use serde_json::{Value, json};
use std::{env, fs, path::PathBuf};

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        let dir = env::temp_dir().join(format!(
            "keycap-profile-{}-{}",
            std::process::id(),
            fastrand::u64(..)
        ));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn two_open_windows_preserve_independent_edits_and_unknown_legacy_fields() {
    let dir = Scratch::new();
    fs::write(
        dir.0.join("keycap_profile.json"),
        r#"{"desktop_pet_simple_mode":true,"assignments":{"full_104":{"Space":"opaque_red"}}}"#,
    )
    .unwrap();
    let mut hud = Profile::load_in(&dir.0).unwrap();
    let mut editor = Profile::load_in(&dir.0).unwrap();
    editor.set_custom_style(
        "full_104",
        "local1",
        json!({"font":"Test","font_text_logic":"symbol","text_layers":[{"text_logic":"lower"}]}),
    );
    editor.assign("full_104", "1", "local1");
    editor.save().unwrap();
    hud.data["overlay_hud_position"] = json!({"x":-72,"y":122});
    hud.save().unwrap();
    let result = Profile::load_in(&dir.0).unwrap();
    assert_eq!(result.data["overlay_hud_position"]["x"], -72);
    assert_eq!(result.data["desktop_pet_simple_mode"], true);
    assert_eq!(result.style("full_104", "1").unwrap()["font_text"], "!");
    assert_eq!(
        result.style("full_104", "1").unwrap()["text_layers"][0]["text"],
        "1"
    );
    assert_eq!(
        result.style("full_104", "Space").unwrap()["id"],
        "opaque_red"
    );
    assert_eq!(result.materials().len(), 9);
}

#[test]
fn repeated_drags_match_legacy_bytes_and_merge_same_length_external_edits() {
    let dir = Scratch::new();
    let file = dir.0.join("keycap_profile.json");
    fs::write(&file, "\u{feff}{\"note\":\"red\",\"version\":11}").unwrap();
    let mut editor = Profile::load_in(&dir.0).unwrap();
    for key in ["A", "S", "D"] {
        editor.assign("full_104", key, "ice_purple");
        editor.save().unwrap();
        let bytes = fs::read(&file).unwrap();
        assert_eq!(bytes, serde_json::to_vec_pretty(&editor.data).unwrap());
        let mut reopened = Profile::load_in(&dir.0).unwrap();
        assert_eq!(reopened.data, editor.data);
        if key == "S" {
            reopened.data["note"] = json!("sky");
            reopened.save().unwrap();
            assert_eq!(fs::metadata(&file).unwrap().len(), bytes.len() as u64);
        }
    }
    assert_eq!(editor.data["note"], "sky");
    for key in ["A", "S", "D"] {
        assert_eq!(editor.data["assignments"]["full_104"][key], "ice_purple");
    }
}

#[test]
fn legacy_global_styles_and_layered_custom_text_survive_round_trip() {
    let dir = Scratch::new();
    fs::write(dir.0.join("keycap_custom_styles.json"),r#"{"styles":[{"id":"glyph","font_mode":"unique","font_text_custom":true,"font_text":"字","text_layers":[{"text":"obsolete"}]}]}"#).unwrap();
    let mut profile = Profile::load_in(&dir.0).unwrap();
    profile.assign("mouse_device", "MouseRight", "glyph");
    profile.set_random_mode("mouse_device", RandomMode::Off);
    profile.save().unwrap();
    let glyph = profile.runtime_style("mouse_device", "MouseRight").unwrap();
    assert_eq!(glyph["font_text"], "字");
    assert_eq!(glyph["text_layers"], json!([]));
    assert!(profile.runtime_style("full_104", "A").is_none());
    profile.set_random_mode("mouse_device", RandomMode::Selected);
    assert_eq!(profile.runtime_style("mouse_device", "MouseLeft").unwrap()["font_text"], "字");
    profile.assign("mouse_device", "MouseRight", "");
    profile.save().unwrap();
    assert!(
        Profile::load_in(&dir.0)
            .unwrap()
            .style("mouse_device", "MouseRight")
            .is_none()
    );
}

#[test]
fn initial_desktop_defaults_do_not_override_existing_profiles() {
    let dir = Scratch::new();
    let mut p = Profile::load_in(&dir.0).unwrap();
    assert!(p.is_new());
    assert_eq!(p.data["overlay_floating"], "pet");
    assert_eq!(p.data["overlay_tutorial"], 1);
    assert_eq!(p.data["workbench_plate_skin"], "graphite");
    assert_eq!(p.data["start_with_windows"], false);
    for key in ["keycap_effect_auto_enabled", "overlay_always_on_top"] {
        assert_eq!(p.data[key], true);
    }
    let bounds = keycap_profile::Boundaries::read(&p.data);
    assert!(bounds.taskbar && bounds.fall_off);
    for device in ["full_104", "mouse_device", "gamepad_xbox@a"] {
        assert_eq!(p.random_mode(device), RandomMode::Off);
    }
    p.data["overlay_floating"] = json!("hud");
    p.save().unwrap();
    let saved = Profile::load_in(&dir.0).unwrap();
    assert!(!saved.is_new());
    assert_eq!(saved.data, p.data);
    fs::write(dir.0.join("keycap_profile.json"), "{}").unwrap();
    let legacy = Profile::load_in(&dir.0).unwrap();
    assert!(!legacy.is_new());
    assert_eq!(legacy.data["start_with_windows"], false);
    assert!(legacy.data["overlay_floating"].is_null());
    assert!(legacy.data["overlay_tutorial"].is_null());
    assert_eq!(legacy.random_mode("mouse_device"), RandomMode::All);
}

#[test]
fn random_modes_are_independent_across_devices_templates_and_legacy_defaults() {
    let dir = Scratch::new();
    fs::write(dir.0.join("keycap_profile.json"), r#"{
        "keyboard_random_play_enabled":true,
        "mouse_random_play_enabled":false,
        "gamepad_random_play_enabled":true
    }"#).unwrap();
    let mut profile = Profile::load_in(&dir.0).unwrap();
    let mut a = Device::new(DeviceKind::Keyboard, "a".into(), "Keyboard A".into());
    let b = Device::new(DeviceKind::Keyboard, "b".into(), "Keyboard B".into());
    let pad = Device::new(DeviceKind::Gamepad, "a".into(), "Pad".into());
    assert_eq!(profile.random_mode(&a.layout), RandomMode::Selected);
    assert_eq!(profile.random_mode(&b.layout), RandomMode::Selected);
    assert_eq!(profile.random_mode(&pad.layout), RandomMode::All);
    assert_eq!(profile.random_mode("mouse_device"), RandomMode::Off);
    assert_eq!(profile.random_mode("full_104"), RandomMode::Selected);
    let old = Profile::load_in(&dir.0).unwrap();
    profile.set_random_mode(&a.layout, RandomMode::All);
    profile.set_random_mode(&b.layout, RandomMode::Off);
    profile.set_random_mode("mouse_device", RandomMode::Selected);
    assert!(!profile.same_caps(&old));
    assert_eq!(Profile::load_in(&dir.0).unwrap().random_mode(&a.layout), RandomMode::Selected);
    a.set_template("layout_60");
    profile.data["input_devices"] = json!([b.saved(), pad.saved(), a.saved()]);
    profile.save().unwrap();
    let profile = Profile::load_in(&dir.0).unwrap();
    assert_eq!(profile.random_mode(&a.layout), RandomMode::All);
    assert_eq!(profile.random_mode(&b.layout), RandomMode::Off);
    assert_eq!(profile.random_mode(&pad.layout), RandomMode::All);
    assert_eq!(profile.random_mode("mouse_device"), RandomMode::Selected);
    assert_eq!(profile.random_mode("full_104"), RandomMode::Selected);
}

#[test]
fn selected_random_uses_only_current_layout_and_keeps_installed_appearance() {
    let dir = Scratch::new();
    let mut profile = Profile::load_in(&dir.0).unwrap();
    let a = "full_104@000000000000000a";
    let b = "full_104@000000000000000b";
    profile.set_random_mode(a, RandomMode::Selected);
    profile.set_random_mode(b, RandomMode::Selected);
    profile.assign(b, "A", "opaque_red");
    assert!(profile.runtime_style(a, "A").is_none());
    profile.assign(a, "A", "missing_style");
    assert!(profile.runtime_style(a, "A").is_none());
    profile.set_custom_style(a, "own", json!({"font_text_logic":"lower"}));
    profile.assign(a, "B", "own");
    assert_eq!(profile.runtime_style(a, "A").unwrap()["font_text"], "a");
    assert_eq!(profile.runtime_style(a, "C").unwrap()["font_text"], "c");
    profile.assign(a, "B", "blank_opaque");
    assert_eq!(profile.runtime_style(a, "A").unwrap()["id"], "blank_opaque");
    let preset = profile.styles(a).into_iter().find(|s| s["preset_only"] == true).unwrap();
    profile.assign(a, "B", preset["id"].as_str().unwrap());
    assert_eq!(profile.runtime_style(a, "A").unwrap()["id"], preset["id"]);
    profile.assign(a, "A", "own");
    profile.set_random_mode(a, RandomMode::Off);
    assert_eq!(profile.runtime_style(a, "A").unwrap()["id"], "own");
    assert_eq!(profile.style(a, "B").unwrap()["id"], preset["id"]);
}

#[test]
fn all_random_uses_catalog_styles_for_assigned_keys_and_preserves_custom_legends() {
    let dir = Scratch::new();
    let mut profile = Profile::load_in(&dir.0).unwrap();
    profile.save_global_style(json!({"id":"own", "font_text_custom":true, "font_text":"字"})).unwrap();
    profile.assign("full_104", "A", "blank_opaque");
    profile.set_random_mode("full_104", RandomMode::All);
    fastrand::seed(1234);
    let mut custom = false;
    let mut geometry = false;
    let mut blank = std::collections::HashSet::new();
    for _ in 0..2048 {
        let style = profile.runtime_style("full_104", "A").unwrap();
        assert!(keycap_profile::catalog_visible(&style));
        assert_ne!(style["preset_only"], true);
        if style["blank"] == true {
            blank.insert(style["id"].as_str().unwrap().to_owned());
        }
        if style["id"] == "own" {
            assert_eq!(style["font_text"], "字");
            custom = true;
        }
        geometry |= style["id"].as_str().unwrap().starts_with("paint_");
    }
    assert!(custom && geometry);
    assert_eq!(blank.len(), 6);
    assert_eq!(profile.style("full_104", "A").unwrap()["id"], "blank_opaque");
}

#[test]
fn old_special_styles_keep_their_subtype_when_ids_are_replaced() {
    let dir = Scratch::new();
    let mut profile = Profile::load_in(&dir.0).unwrap();
    let jelly = profile
        .style_by_id("full_104", "special_jelly")
        .unwrap()
        .clone();
    profile.set_custom_style("full_104", "single", jelly);
    profile.save().unwrap();
    profile
        .save_global_style(json!({"id":"custom","material":"custom",
        "base_material":"special","copied_from":"special_jelly"}))
        .unwrap();
    profile.duplicate_global_style("custom", "second").unwrap();
    profile.duplicate_global_style("second", "third").unwrap();
    let reopened = Profile::load_in(&dir.0).unwrap();
    for id in ["single", "second", "third"] {
        let style = reopened.style_by_id("full_104", id).unwrap();
        assert_eq!(style["special_kind"], "jelly");
        assert_eq!(
            keycap_spec::Material::from(style).base(),
            keycap_spec::BaseMaterial::Special(keycap_spec::SpecialKind::Jelly)
        );
    }
}

#[test]
fn invalid_legacy_json_is_reported_before_overwriting() {
    let dir = Scratch::new();
    let mut stale = Profile::load_in(&dir.0).unwrap();
    fs::write(dir.0.join("keycap_profile.json"), "{").unwrap();
    assert!(Profile::load_in(&dir.0).is_err());
    assert!(stale.save().is_err());
    assert_eq!(fs::read(dir.0.join("keycap_profile.json")).unwrap(), b"{");
}

#[test]
fn global_collection_copy_and_deletion_work_across_layouts_after_reopening() {
    let dir = Scratch::new();
    fs::write(
        dir.0.join("keycap_custom_styles.json"),
        r#"{"version":1,"note":"保留","styles":[]}"#,
    )
    .unwrap();
    let mut editor = Profile::load_in(&dir.0).unwrap();
    editor
        .save_global_style(json!({"id":"handmade","title":"松石","stamps":[{"unknown":42}]}))
        .unwrap();
    editor.duplicate_global_style("handmade", "second").unwrap();
    let second = editor.style_by_id("gamepad_xbox", "second").unwrap();
    assert_eq!(second["title"], "复制-松石");
    assert_eq!(second["copied_from"], "handmade");
    assert_eq!(second["stamps"][0]["unknown"], 42);
    let mut other = Profile::load_in(&dir.0).unwrap();
    other.assign("full_104", "F", "handmade");
    other.assign("mouse_device", "MouseRight", "handmade");
    other.assign("full_104", "G", "second");
    other.save().unwrap();
    assert!(editor.delete_global_style("opaque_red").is_err());
    editor.delete_global_style("handmade").unwrap();
    let reopened = Profile::load_in(&dir.0).unwrap();
    assert!(!reopened.is_global_custom("handmade"));
    assert!(reopened.is_global_custom("second"));
    assert!(
        reopened.data["assignments"]["mouse_device"]
            .get("MouseRight")
            .is_none()
    );
    assert!(reopened.data["assignments"]["full_104"].get("F").is_none());
    assert_eq!(reopened.data["assignments"]["full_104"]["G"], "second");
    let data: Value =
        serde_json::from_slice(&fs::read(dir.0.join("keycap_custom_styles.json")).unwrap())
            .unwrap();
    assert_eq!(data["note"], "保留");
}
