# 3D 工作台截图基准

在 Windows 的 x64 MSVC 开发环境运行以下命令。先清空 KEYCAP_FONT_DIR 和 KEYCAP_WORKBENCH_OFFSCREEN_CAPTURE，保持测试与原截图采用相同的字体来源。

~~~powershell
cargo test --locked --release --manifest-path native/workbench/Cargo.toml --lib workbench_offscreen -- --nocapture
~~~

默认逐像素比较本目录的 28 张图。用 KEYCAP_WORKBENCH_OFFSCREEN_DIR 指定新截图输出目录，KEYCAP_WORKBENCH_OFFSCREEN_COMPARE 指定其他参考目录。KEYCAP_WORKBENCH_OFFSCREEN_CAPTURE=1 只采集，不写入基准。

单独检查发布版预设时，设置 KEYCAP_FONT_DIR 为安装目录下的 assets\fonts，再运行以下命令。

~~~powershell
cargo test --locked --release --manifest-path native/workbench/Cargo.toml --lib all_preset_legends_clear_the_face_edges -- --ignored --nocapture
~~~
