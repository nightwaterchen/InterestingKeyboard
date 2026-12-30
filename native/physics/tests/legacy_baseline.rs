//! Compiles the unchanged overlay physics directly. This harness can run before the new crate exists.
#![allow(dead_code)]

#[path = "support/legacy_scene.rs"]
mod legacy;
#[path = "support/scenes.rs"]
mod scenes;

use legacy::record;
use scenes::{FRAMES, SCENES};
use std::{env, fs, path::PathBuf};

#[test]
fn legacy_records_all_three_scenes() {
    let expected = [
        include_bytes!("baselines/single.bin").as_slice(),
        include_bytes!("baselines/burst.bin").as_slice(),
        include_bytes!("baselines/mixed.bin").as_slice(),
    ];
    let output = env::var_os("KEYCAP_PHYSICS_BASELINE_OUT").map(PathBuf::from);
    for (scene, expected) in SCENES.into_iter().zip(expected) {
        let trace = record(scene);
        let poses = (trace.len() - 8 - FRAMES) / 13;
        println!("{}: {FRAMES} frames, {poses} poses", scene.name());
        if let Some(dir) = &output {
            fs::create_dir_all(dir).unwrap();
            fs::write(dir.join(format!("{}.bin", scene.name())), trace).unwrap();
        } else {
            assert_eq!(poses, (expected.len() - 8 - FRAMES) / 13);
            // Floating-point execution can diverge after repeated collisions across build modes.
            if cfg!(all(
                target_os = "windows",
                target_arch = "x86_64",
                target_env = "msvc",
                not(debug_assertions),
            )) {
                let mismatch = trace.iter().zip(expected).position(|(a, b)| a != b);
                assert_eq!(mismatch, None, "{} first differing byte", scene.name());
            }
        }
    }
}
