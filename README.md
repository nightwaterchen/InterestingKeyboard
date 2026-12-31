# 更有趣的键盘 · 键帽模拟器

> 把你的按键操作实时变成从桌宠头顶弹出的 3D 键帽，在桌面上翻滚、碰撞——既可以桌面娱乐，也方便在直播或录屏时展示按键和快捷键。

<a href="docs/keycap-demo.gif?raw=true"><picture><source type="image/webp" srcset="docs/keycap-demo.webp"><img src="docs/keycap-demo.gif" alt="更有趣的键盘演示：键帽说话与飞落" width="800"></picture></a>

桌宠拖到屏幕边上会抓住边沿，我特别喜欢这个桌宠「说话」时的小创意，你可以亲自体验一下，也可以自己把它接入 AI 模型里。

> ps：围绕功能我顺手做了一整套键帽外观与物理材质自定义，希望你会喜欢。

---

## 快速开始

支持 **Windows x64**（Direct3D 11 原生应用，安装到当前账户，无需管理员权限）。

1. 前往 [Releases](https://github.com/nightwaterchen/InterestingKeyboard/releases/tag/v1.0) 下载安装包（[直接下载 1.0 安装包](https://github.com/nightwaterchen/InterestingKeyboard/releases/download/v1.0/KeycapSimulator-1.0-windows-x64-setup.exe)），按默认目录安装后从开始菜单打开「键帽模拟器」。
2. 随便按下再松开一个键，跟着桌宠体验一下（也可以右键点托盘图标跳过教程）。
3. **左键**托盘图标打开工作台自定义键帽，**右键**托盘图标切换桌宠、组合键面板、仅托盘模式或退出。

## 里面有什么

- **3D 物理键帽与多种手感**：内置果冻、毛线、蕾丝等材质，落在桌面上各有不同物理反馈（果冻会弹起、毛线会留压痕、蕾丝会压扁再恢复）。
- **键盘 / 鼠标 / 手柄自由定制**：在工作台把键帽取下放进左侧浅盘，可以换材质、排字、喷色或印图；也可以在配列上划线成批取下，把一张图分印到多颗键帽上。
- **组合键面板**：需要演示快捷键时，从托盘一键切到组合键面板即可。

![键帽模拟器的工作台](native/workbench/tests/workbench-20261216/01-104.png)

## 使用提示

- 程序会在后台监听按键以弹出键帽，**录屏或共享桌面时请注意避免暴露密码等敏感输入**（需要暂时隐藏时从托盘退出即可）。
- 开机自启默认关闭，可在「设置 → 常规」中按需开启。

<details>
<summary>进阶说明：数据目录、卸载与从源码构建</summary>

### 数据与卸载

- 设置、配列与导入素材保存在 `%APPDATA%\Godot\app_userdata\键帽替换框架版`。
- 卸载前先从托盘退出，再到 Windows「设置 → 应用」卸载（不会主动删掉你的个人设置和素材）。
- 完整操作说明见 [native/overlay/使用说明.txt](native/overlay/使用说明.txt)。

### 从源码构建

需要 Windows x64、PowerShell 7、Rust 稳定版 MSVC、VS C++ 构建工具与 Windows SDK（打包安装包另需 Inno Setup 7）：

```powershell
./tools/build_native.ps1 -WithFonts
./tools/build_installer.ps1 -Compiler '<InnoSetup7路径>\ISCC.exe'
```

</details>

## 开源许可

本项目采用 [GPL-3.0](LICENSE) 开源许可。
