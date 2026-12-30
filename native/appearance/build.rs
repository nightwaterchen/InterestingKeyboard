mod bake_knit;

fn main() {
    if std::env::var_os("CARGO_CFG_WINDOWS").is_none() {
        return;
    }

    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    println!("cargo:rerun-if-changed=bake_knit.rs");
    std::fs::write(out.join("knit.rgba"), bake_knit::tile()).unwrap();
    let plate = [("vertex", "vs_5_0"), ("pixel", "ps_5_0")];
    let cap = [
        plate[0],
        plate[1],
        ("contact_vs", "vs_5_0"),
        ("contact_ps", "ps_5_0"),
        ("textile_vs", "vs_5_0"),
    ];
    for (file, prefix, shaders) in [
        ("src/desktop_cap.hlsl", "", &cap[..]),
        ("src/plate.hlsl", "plate-", &plate[..]),
    ] {
        println!("cargo:rerun-if-changed={file}");
        for &(entry, profile) in shaders {
            let status = std::process::Command::new("fxc")
                .args(["/nologo", "/O3", "/Ges", "/T", profile, "/E", entry, "/Fo"])
                .arg(out.join(format!("{prefix}{entry}")))
                .arg(file)
                .status()
                .expect("编译键帽着色器需要 Windows SDK 的 fxc.exe");
            assert!(status.success(), "键帽着色器 {file} {entry} 编译失败");
        }
    }
}
