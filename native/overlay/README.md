# 键帽模拟器桌面常驻程序

在仓库根目录用 PowerShell 7 运行 `./tools/build_native.ps1`。工作台以 Rust 库的形式链接进桌面程序，发布目录包含一个可执行文件和素材。`--workbench` 在启动时打开工作台，`--settings` 直接进入设置。

双击 `keycap-overlay.exe` 后，首次启动显示键帽桌宠和系统托盘图标，默认开启自动方向、窗口置顶、深色主题、掉出屏幕和任务栏拦截，各设备随机样式默认关闭。开机启动默认关闭。只有在「设置 → 常规 → 开机启动」主动开启后，程序才创建当前用户登录时启动的 Windows 计划任务。关闭会移除本程序的计划任务，开关状态以 Windows 中的实际任务状态为准。左键点图标打开工作台。最小化会收起窗口，关闭会释放工作台，桌面出帽继续运行。右键选择「仅托盘图标」「组合键 HUD」或「键帽桌宠」，下次启动保留选择。选择「退出键帽模拟器」结束程序。

HUD 和桌宠沿用原来的屏幕位置，左键拖动，右键打开工作台。两者和工作台都不增加任务栏按钮。[Windows 任务栏设置](https://support.microsoft.com/zh-cn/windows/experience/personalization/customize-the-taskbar-in-windows)决定托盘图标是否折叠到隐藏菜单。

开启鼠标输入后，工作台内的点击与滚轮同步出帽，设置滚动和配列缩放照常生效。配列工具条按设备标识保存 `device_random_modes`。开启随机后，每次按键从当前配列已装样式或完整目录抽取一次，配列本身保持原样。实体键绑定使用 `KeycapWorkbenchBinding` 屏蔽相应全局键盘事件。键鼠钩子继续把系统输入传给目标程序。配列菜单通过 `input_devices` 保存物理设备标识、显示名称与配列模板。单独加入键鼠后按 Raw Input 设备句柄分流，未单独加入的设备沿用原键鼠配列。手柄优先通过 Windows.Gaming.Input 的 Gamepad 获取标准映射，按 NonRoamableId 合并 RawGameController 列表，后者使用按钮标签或顺序、方向开关和前两轴。Steam Controller Triton 通过 Raw Input 被动读取状态包，只显示活跃通道。接收器上的键鼠接口不作为候选设备。协议参考 [SDL 的 Triton 输入实现](https://github.com/libsdl-org/SDL/blob/main/src/joystick/hidapi/SDL_hidapi_steam_triton.c)。配置和素材变化由目录通知触发重读。

## 合成路径

透明穿透窗口固定在虚拟桌面。实际绘制范围由投影决定。D3D11 渲染有键帽的区域，DirectComposition 在同一笔提交中更新表面和坐标。飞行过程中不移动宿主窗口，空场隐藏并释放动态表面。跨屏时仅在显示器相接的高度内穿越。参见 [DirectComposition 合成表面](https://learn.microsoft.com/en-us/windows/win32/directcomp/composition-surface)。

| 启动参数 | 活动画面 |
| --- | --- |
| `--bounded-canvas`、`--small-surface` | 默认「桌面散落」，以物理像素跟踪可见键帽，边界按 128 像素对齐。 |
| `--local-canvas`、`--local-composite`、`--local-visuals` | 「悬浮窗附近」，活动区宽高各不超过该屏的一半。 |
| `--full-surface` | 测量对照，绘制整个虚拟桌面。 |

## 性能复测

在仓库根目录运行 `./native/overlay/measure.ps1 -ReferenceSmall -Burst`。有界与整幅两轮分别以每秒 8 键回放 120 秒，每次 960 键，第二轮调换顺序。每轮先采关闭程序的基线。第一轮另采各模式静置，`-ReferenceSmall` 增加整桌 HWND 小表面对照。`-Burst` 在有界与整幅各回放每秒 30 键持续 20 秒、共 600 键，继续采样观察消退。

局部落键复测使用 `./native/overlay/measure.ps1 -Modes local -Rounds 1 -Burst`。采样使用仓库 `tools/measure_overlay.ps1`，回放在程序进程内通过出帽入口。保持屏幕拓扑、前台和电源模式一致，关闭其他键帽实例及额外图形负载。合并版的提交数记录应用端成功提交情况。通过应用的持续逐秒日志检查实际画布坐标、窗口是否可见、回放数、空场后提交计数、GPU 内容尺寸和帧率。物理显示器逐帧呈现率需单独采集。
