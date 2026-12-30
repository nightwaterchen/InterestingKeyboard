use std::{
    env,
    path::{Path, PathBuf},
    process::ExitCode,
};

const USAGE: &str =
    "用法：keycap-base-preview <底图.png> <材质> [输出目录] [参数.json] [--scale 倍数]";

fn main() -> ExitCode {
    let args: Vec<_> = env::args_os().skip(1).collect();
    if args.len() == 1 && (args[0] == "--help" || args[0] == "-h") {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    let (args, scale) = match args.as_slice() {
        [args @ .., flag, value] if flag == "--scale" => {
            let Ok(scale) = value.to_string_lossy().parse::<f32>() else {
                eprintln!("{USAGE}");
                return ExitCode::FAILURE;
            };
            (args, scale)
        }
        args if !args.iter().any(|a| a == "--scale") => (args, 1.),
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::FAILURE;
        }
    };
    let (image, material, output, metadata) = match args {
        [image, material] => (image, material, None, None),
        [image, material, output] => (image, material, Some(output), None),
        [image, material, output, metadata] => {
            (image, material, Some(output), Some(Path::new(metadata)))
        }
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::FAILURE;
        }
    };
    let output = output.map(PathBuf::from).unwrap_or_else(|| {
        env::var_os("CARGO_TARGET_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("target"))
            .join("keycap-base-preview")
    });
    match keycap_appearance::write_scaled_base_previews(
        Path::new(image),
        &material.to_string_lossy(),
        &output,
        metadata,
        scale,
    ) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("预览失败：{error}");
            ExitCode::FAILURE
        }
    }
}
