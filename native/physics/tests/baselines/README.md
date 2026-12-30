# 第 0 步旧物理逐帧基准

使用旧构造函数的固定种子 `0x98af01c3`、合成的 1920×1080 场地、1040 px 地板、固定发射位置和 120 Hz 步进，每帧依次发射、清除寿命到期的键帽、步进、记录。在 Windows x64、rustc 1.99.1 的优化构建中生成并重新运行校验。场景不读取真实桌面、配置或用户路径。

| 场景 | 输入 | 步数 | 位置与角度记录数 |
| --- | --- | ---: | ---: |
| `single.bin` | 1 颗 1U 向上发射 | 1320 | 961 |
| `burst.bin` | 80 颗 1U，每 4 步向上发射一颗 | 1320 | 76880 |
| `mixed.bin` | 8 颗横向长键、竖向长键及 1U，每 8 步发射一颗，覆盖四个方向 | 1320 | 7688 |

二进制格式为 `KPB1`、小端 `u32` 步数，随后每步一个 `u8` 键帽数，再按发射顺序写入每颗的 `u8` ID 和三个小端 `f32`（横坐标、纵坐标、弧度）。最后的空帧也保留。从仓库根目录运行以下命令，`$exe` 指向构建盘上的测试程序。默认读取提交的基准，设置 `KEYCAP_PHYSICS_BASELINE_OUT` 可写出一份新的记录用于比对。

```powershell
rustc --edition=2024 --test -O native/physics/tests/legacy_baseline.rs -o $exe
& $exe --nocapture
```

## 已确认的面积计重基准

`mixed-area-mass.bin` 使用同一场地、种子、发射顺序、固定步长和寿命调度，由独立包在 Windows x64 MSVC、rustc 1.99.1 的 Release 构建生成。质量按面积乘密度计算，以 108×108 px、密度为 1 的键帽作为 1 个质量单位。默认密度、回弹、摩擦和软度分别为 1.0、0.12、0.40、0.0。旧 `mixed.bin` 继续用于比较首碰前的轨迹和重现旧新偏差。

Windows x64 MSVC 每步校验数量、ID、位置和角度。Release 要求各数值一致，Debug 每轴最大允差为 0.001 px、角度允差为 0.0001 rad。其他平台用本地编译的旧实现校验单颗和 80 颗等质量连发的全程，以及混合场景首次接触前的帧。混合场景全程还检查数量、ID、有限坐标、落地和桌面边界。

在 Windows x64 MSVC 工具链下，可按需指定独立的 `CARGO_TARGET_DIR` 构建目录。在仓库根目录执行下列命令可生成候选文件，并与已确认的基准比较。打开 `KEYCAP_PHYSICS_COMPARE_OUT` 还可另存逐帧旧新差值的 CSV。

```powershell
$env:KEYCAP_PHYSICS_MIXED_BASELINE_OUT = Join-Path $env:CARGO_TARGET_DIR 'mixed-area-mass.bin'
cargo test --locked --release --manifest-path native/physics/Cargo.toml --test trajectory default_material -- --nocapture
Get-FileHash $env:KEYCAP_PHYSICS_MIXED_BASELINE_OUT, native/physics/tests/baselines/mixed-area-mass.bin
Remove-Item Env:KEYCAP_PHYSICS_MIXED_BASELINE_OUT
```

已确认的 7688 条位置与角度记录采用上方的 `KPB1` 格式，SHA-256 为 `fcfcd8a6102c2ddc6557bee1a6411de2c6f6fabb3378e154a9da59de0ff1ae78`。
