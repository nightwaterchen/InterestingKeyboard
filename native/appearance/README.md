# 键帽外观共享库

原生工作台和桌面层共用 D3D11 帽体、字面和材质。工作台通过 `render_workbench_typed` 获取带透明度的投影视图，桌面层用相同网格和着色器直接绘制翻滚中的键帽。常规字面通过 `render_ink` 生成透明印刷层，避免把已经画过的倒角和侧壁再次贴到帽面。

毛线共用 `bake_knit.rs` 在编译时生成的连续线圈纹理，初次绘制时按需创建并生成缩放层级。顶点着色器采样线圈高度，像素着色器使用同一块纹理表现线股、短绒和更密的织字。桌面和工作台通过 `gpu::ink_pixels` 准备染色数据。只含字面的键帽沿用透明字面。文字与喷色、图案或整面纹理共存时，RGB 存合成后的毛线颜色，透明通道单独记录文字覆盖率。

兼容预览工具通过 Cargo 路径依赖使用 `keycap-appearance`。调用 `render_typed` 时传入 `keycap_spec::KeycapStyle`、默认字面、目标整数像素尺寸和用户数据目录。接收旧 JSON 的 `render` 会构造同一强类型样式后调用 `render_typed`。返回自上而下、无行填充的非预乘 RGBA8。键帽整体的旋转由调用方执行。尺寸有一边为零时返回空图，超过 16,777,216 像素时返回错误。

绘制顺序为材质底座、整颗键帽的特效、喷涂、图案、字面。`surface_finish` 的 `effect` 标记工艺，`seed` 决定这次生成的纹理。每次应用重新抽取，同一次多选共用该值。工作台和桌面在键帽局部坐标中沿帽肩展开纹理，顶面、侧壁和底面共同受光。旧记录仍按 `image_path` 读取已保存的纹理。图案图层的工艺仍随原图保存。图案和喷涂沿用键帽外接矩形坐标，超出帽面的部分会被裁切。标准帽和矮轴帽的旧文字锚点按比例映射到帽面，新文字记录用 `placement: "cap"` 使印字对准外接矩形上的点击坐标。旧标准冰晶沿用原有的裁切与文字位置。图案读取 PNG、JPEG、WebP 和 BMP，原图及边缘图遵循记录中的路径和着色。解码图案、字库索引和字体文件在进程内缓存，文件元数据变化后重载。缺图时跳过图案，缺字体时回退到内置字体。

喷涂写入样式的 `spray` 对象，其中 `width`、`height` 各为 1 至 224 的整数，`rgba` 为小写十六进制编码的 RGBA8，按行从左到右、从上到下排列。外观库按带透明度的双线性采样叠印。

可选的 `spray.finish` 和颜色使用相同尺寸，每个像素用四个十六进制数字依次编码亮面和磨砂的覆盖率。未喷涂处使用材质原本的粗糙度，旧记录没有这个字段时只读取喷色。渐变沿用颜色通道。

字形和图案在 CPU 上栅格化。Windows 上的内置字体缺字时使用系统字体补字。字形抗锯齿和系统补字由本库的字体栅格化器与可用字体决定。

`assets/caps/opaque/base.png` 保留了原有底图，供历史对照和预览工具使用。该图由项目的 `icon.svg` 栅格化而来，作者为 Andrea Calabró（2017），遵循 [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/)。图标来源见 [Godot 4.6.2 版权清单](https://github.com/godotengine/godot/blob/4.6.2-stable/COPYRIGHT.txt)。

`OpenSans-SemiBold.ttf` 由 Godot 4.6.2 随附的 Open Sans SemiBold WOFF2 解包而来。版权归 The Open Sans Project Authors 所有，按照 [SIL Open Font License 1.1](assets/OpenSans-OFL.txt) 分发。

## 随包字体

完整发行目录包含 `assets/fonts/font-pack.json` 和来自 [Google Fonts](https://github.com/google/fonts) 的 64 份原始字体。每款字体所在目录保留独立的 OFL.txt、版权与授权声明。清单记录来源版本、文件名和字体及许可的 SHA-256。两端从程序同目录读取，按需加载，无需安装到系统字体库。新增字体的标识使用 `gf_` 前缀，旧字体库和导入功能继续使用。

## 底座与预览

正常运行由程序绘制帽体。样式顶层的 `profile` 写为 `flat` 或 `membrane` 时使用薄平板造型，其余值使用标准键帽。倒角、侧壁和裙边按图像短边缩放，长键增加直边长度。帽体与字面优先使用样式指定的颜色，未设置的常规字面按帽体亮度选墨色。

候选 PNG 可单独通过预览工具检查。其九宫格与裁切参数格式见 [原有底图参数](assets/caps/opaque/base.json)。

- `nine_slice` 是源图像素边距，按左、上、右、下排列。四个值为零时沿用原来整张拉伸的画法。有边距时，长键只拉伸对应的中段。两侧边距之和必须小于源图对应边长和 1U 边长。
- `unit_px` 表示源图中 1U 的像素边长，省略时取源图短边。使用九宫格时，四角两轴共用「目标短边 ÷ `unit_px`」的比例。缩小时按覆盖面积和透明度加权，放大时在每块内部插值。阴影、高光和底图共用采样位置。
- `legend_safe_insets` 是字面及图案裁切边距，顺序同上。启用九宫格时，边距与圆角的 `min`、`max` 用源图像素表示，统一随 1U 缩放。旧图的四条九宫格边距都是零，仍用输出像素。`corner_radius` 的半径按裁切区短边乘 `ratio` 计算，再限制在 `min` 和 `max` 之间且不超过短边一半。
- `tint` 可设为 `multiply` 或 `none`。用可选的 `shadow`、`highlight` 指定同目录且尺寸与底图相同的 PNG，依次叠在底图上，再与样式色相乘。

```powershell
cargo run --manifest-path native/appearance/Cargo.toml --bin keycap-base-preview -- <底图.png> opaque <输出目录> --scale 2
```

输出 `1u.png`、`2u.png`、`6.25u.png`、`2-row.png`。命令读取底图旁同名的 JSON，也可在输出目录之后传入指定 JSON。没有 JSON 时，每条九宫格边距取源图短边的四分之一。可在末尾加 `--scale 0.5` 等参数，默认倍率为 1，对应 1U 为 74 像素。省略输出目录时，预览写入 `CARGO_TARGET_DIR` 或当前目录 `target` 下的 `keycap-base-preview/`。

## 像素基准

`tests/baseline/` 的 10 张历史 PNG 由旧 `render` 在 Windows 上直接生成。其中 4 个标准冰晶样本继续与历史 PNG 逐像素比较。`tests/surface-baseline/` 收录新帽型的 12 张 PNG，涵盖矮轴、薄膜、长键、高键、透明、旧文字及图案。测试用独立的样式和图案文件，字面使用内置字体，输入见 [样本](tests/fixtures/samples.json)。

```powershell
cargo test --manifest-path native/appearance/Cargo.toml
cargo test --manifest-path native/appearance/Cargo.toml --test baseline export_render_samples -- --ignored
```

测试解码基准 PNG 并逐像素比较 RGBA。导出命令默认写到 Cargo 构建目录的 `appearance-samples/`，可用 `KEYCAP_APPEARANCE_SAMPLE_DIR` 指定目录。
