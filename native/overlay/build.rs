fn main() {
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    let source = "src/pet/switch.hlsl";
    println!("cargo:rerun-if-changed={source}");
    for (entry, profile) in [("vertex", "vs_5_0"), ("pixel", "ps_5_0")] {
        let status = std::process::Command::new("fxc")
            .args(["/nologo", "/O3", "/Ges", "/T", profile, "/E", entry, "/Fo"])
            .arg(out.join(format!("pet_{entry}")))
            .arg(source)
            .status()
            .expect("编译桌宠需要 Windows SDK 的 fxc.exe");
        assert!(status.success(), "桌宠着色器 {entry} 编译失败");
    }
    println!("cargo:rerun-if-changed=keycap.rc");
    println!("cargo:rerun-if-changed=keycap.ico");
    let resource = out.join("keycap.res");
    let status = std::process::Command::new("rc.exe")
        .args(["/nologo", "/fo"])
        .arg(&resource)
        .arg("keycap.rc")
        .status()
        .expect("编译程序图标与版本信息需要 Windows SDK 的 rc.exe");
    assert!(status.success(), "编译程序资源失败");
    println!("cargo:rustc-link-arg-bin=keycap-overlay={}", resource.display());
}
