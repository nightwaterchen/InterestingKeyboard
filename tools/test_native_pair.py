"""在独立的 Windows 桌面验证托盘、桌宠和工作台在同一进程中的交互。"""
import argparse
from contextlib import suppress
import ctypes
from ctypes import wintypes
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time
import traceback


class StartupInfo(ctypes.Structure):
    _fields_ = [
        ("size", wintypes.DWORD), ("reserved", wintypes.LPWSTR),
        ("desktop", wintypes.LPWSTR), ("title", wintypes.LPWSTR),
        *[(key, wintypes.DWORD) for key in
          ("x", "y", "width", "height", "columns", "rows", "fill", "flags")],
        ("show", wintypes.WORD), ("reserved_size", wintypes.WORD),
        ("reserved_ptr", wintypes.LPVOID),
        *[(key, wintypes.HANDLE) for key in ("stdin", "stdout", "stderr")],
    ]


class ProcessInfo(ctypes.Structure):
    _fields_ = [("process", wintypes.HANDLE), ("thread", wintypes.HANDLE),
                ("pid", wintypes.DWORD), ("tid", wintypes.DWORD)]


user32 = ctypes.WinDLL("user32", use_last_error=True)
kernel = ctypes.WinDLL("kernel32", use_last_error=True)
enum_callback = ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)


def signature(api, result, *args):
    api.restype = result
    api.argtypes = args


H, D, W, B = wintypes.HANDLE, wintypes.DWORD, wintypes.LPWSTR, wintypes.BOOL
signature(user32.CreateDesktopW, H, W, W, ctypes.c_void_p, D, D, ctypes.c_void_p)
signature(user32.CloseDesktop, B, H)
signature(kernel.CreateProcessW, B, W, W, ctypes.c_void_p, ctypes.c_void_p, B, D,
          ctypes.c_void_p, W, ctypes.POINTER(StartupInfo), ctypes.POINTER(ProcessInfo))
signature(kernel.CloseHandle, B, H)
signature(kernel.WaitForSingleObject, D, H, D)
signature(kernel.GetExitCodeProcess, B, H, ctypes.POINTER(D))
signature(kernel.OpenProcess, H, D, B, D)
signature(user32.EnumWindows, B, enum_callback, wintypes.LPARAM)
signature(user32.GetWindowThreadProcessId, D, H, ctypes.POINTER(D))
signature(user32.GetWindowTextW, ctypes.c_int, H, W, ctypes.c_int)
signature(user32.GetClassNameW, ctypes.c_int, H, W, ctypes.c_int)
signature(user32.GetMenuStringW, ctypes.c_int, H, D, W, ctypes.c_int, D)
signature(user32.GetMenuState, D, H, D, D)
signature(user32.SendMessageTimeoutW, wintypes.LPARAM, H, D, wintypes.WPARAM, wintypes.LPARAM,
          D, D, ctypes.POINTER(ctypes.c_size_t))
signature(user32.GetWindow, H, H, D)
signature(user32.GetWindowLongW, ctypes.c_long, H, ctypes.c_int)
signature(user32.GetPropW, H, H, W)
signature(user32.SetWindowPos, B, H, H, *([ctypes.c_int] * 4), D)
signature(user32.GetForegroundWindow, H)
signature(user32.SendMessageW, wintypes.LPARAM, H,D,wintypes.WPARAM,wintypes.LPARAM)
signature(user32.GetWindowRect, B, H, ctypes.POINTER(wintypes.RECT))
signature(user32.WindowFromPoint, H, wintypes.POINT)
signature(user32.SetProcessDpiAwarenessContext, B, H)
signature(user32.PostMessageW, B, H, wintypes.UINT, wintypes.WPARAM, wintypes.LPARAM)
signature(user32.ShowWindow, B, H, ctypes.c_int)
for api in (user32.IsIconic, user32.IsWindowVisible, user32.IsWindow):
    signature(api, B, H)


def checked(ok):
    if not ok:
        raise ctypes.WinError(ctypes.get_last_error())
    return ok


def private_desktop(command):
    name = f"KeycapPair{os.getpid()}"
    desktop = checked(user32.CreateDesktopW(name, None, None, 0, 0x1ff, None))
    startup = StartupInfo(size=ctypes.sizeof(StartupInfo), desktop=f"WinSta0\\{name}")
    process = ProcessInfo()
    line = ctypes.create_unicode_buffer(subprocess.list2cmdline(command))
    try:
        checked(kernel.CreateProcessW(sys.executable, line, None, None, False, 0x08000000,
                                      None, None, ctypes.byref(startup), ctypes.byref(process)))
        try:
            kernel.WaitForSingleObject(process.process, 0xffffffff)
            code = D()
            checked(kernel.GetExitCodeProcess(process.process, ctypes.byref(code)))
            return code.value
        finally:
            kernel.CloseHandle(process.thread)
            kernel.CloseHandle(process.process)
    finally:
        user32.CloseDesktop(desktop)


def windows(visible_only=True):
    found = []
    @enum_callback
    def visit(hwnd, _):
        if not visible_only or user32.IsWindowVisible(hwnd):
            pid, title = D(), ctypes.create_unicode_buffer(256)
            user32.GetWindowThreadProcessId(hwnd, ctypes.byref(pid))
            user32.GetWindowTextW(hwnd, title, len(title))
            found.append((hwnd, pid.value, title.value))
        return True
    ctypes.set_last_error(0)
    if not user32.EnumWindows(visit, 0) and ctypes.get_last_error():
        raise ctypes.WinError(ctypes.get_last_error())
    return found


def until(stage, predicate, timeout=15):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        result = predicate()
        if result:
            return result
        time.sleep(0.08)
    raise RuntimeError(f"{stage}超时，可见窗口为 {windows()}")


def bounds(hwnd):
    rect = wintypes.RECT()
    checked(user32.GetWindowRect(hwnd, ctypes.byref(rect)))
    return rect


def size(hwnd):
    rect = bounds(hwnd)
    return rect.right - rect.left, rect.bottom - rect.top


def post(hwnd, message, word=0, bits=0):
    checked(user32.PostMessageW(hwnd, message, word, bits))


def editors():
    return [w for w in windows() if w[2] in ("键帽工作台", "喷喷的核心舱", "Splat Core Cabin")]


def choose_from_tray(pid, canvas, current, target):
    # 独立桌面没有 Explorer。向受测实例投递托盘回调，再操作它实际创建的原生菜单。
    def popup():
        name = ctypes.create_unicode_buffer(80)
        for hwnd, owner, _ in windows():
            if owner == pid and user32.GetClassNameW(hwnd, name, len(name)) and name.value == "#32768":
                return hwnd

    post(canvas, 0x8004, 1, 0x205)
    hwnd = until("弹出托盘菜单", popup)
    menu = ctypes.c_size_t()
    try:
        checked(user32.SendMessageTimeoutW(hwnd, 0x1e1, 0, 0, 2, 1500, ctypes.byref(menu)))  # MN_GETHMENU
        label = ctypes.create_unicode_buffer(80)
        checked(user32.GetMenuStringW(menu.value, 106, label, len(label), 0))
        assert label.value == "键帽桌宠"
        user32.GetMenuStringW(menu.value, 108, label, len(label), 0)
        assert (label.value == "试说一句") == (current == 106), "仅桌宠应提供交流入口"
        assert [i for i in (101, 106, 107) if user32.GetMenuState(menu.value, i, 0) & 8] == [current]
        # 只给上面的菜单窗口发方向键。以高亮状态定位，菜单项目换序后仍可使用。
        def highlighted():
            for command in range(101, 109):
                state = user32.GetMenuState(menu.value, command, 0)
                if state != 0xffffffff and state & 0x80:
                    return command

        for _ in range(9):
            previous = highlighted()
            if previous == target:
                post(hwnd, 0x100, 0x0d, 1)
                until("关闭托盘菜单", lambda: not popup())
                return
            post(hwnd, 0x100, 0x28, 1)
            until("托盘菜单移动高亮", lambda: (item := highlighted()) and item != previous, 3)
        raise RuntimeError(f"找不到托盘菜单项 {target}")
    finally:
        if popup() == hwnd:
            post(hwnd, 0x100, 0x1b, 1)


def worker(binaries, root, hidden_start):
    user32.SetProcessDpiAwarenessContext(H(-4))
    data = root / "profile"
    log = root / "overlay.log"
    env = dict(os.environ, TEMP=str(root), TMP=str(root), KEYCAP_USER_DIR=str(data))
    hud = None
    report = {"cycles": [], "hidden_start": hidden_start}
    startup = subprocess.STARTUPINFO()
    if hidden_start:
        startup.dwFlags |= subprocess.STARTF_USESHOWWINDOW
        startup.wShowWindow = subprocess.SW_HIDE
    overlay = subprocess.Popen([binaries / "keycap-overlay.exe", "--log", log],
                               cwd=binaries, env=env, startupinfo=startup)
    try:
        hud = until("创建悬浮控件", lambda: next((h for h,p,t in windows(False)
                    if p == overlay.pid and t.endswith(" HUD")), None))
        canvas = until("创建飞行画布", lambda: next((h for h,p,t in windows(False)
                    if p == overlay.pid and t.endswith(" overlay")), None))
        assert user32.GetPropW(canvas, "NonRudeHWND") == 1, "飞帽窗口未排除全屏识别"
        report["non_fullscreen"] = True
        def topmost(hwnd):
            return bool(user32.GetWindowLongW(hwnd, -20) & 8)
        path = data / "keycap_profile.json"
        config = json.loads(path.read_text(encoding="utf-8-sig"))
        def mode():
            return json.loads(path.read_text(encoding="utf-8-sig")).get("overlay_floating", "hidden")
        def switch(target):
            ids = {"hud":101, "pet":106, "hidden":107}
            current = mode()
            if current != target:
                # 读取中的 Python 文件句柄会阻止 Windows 原子替换配置。先观察时间戳，再读取结果。
                stamp = path.stat().st_mtime_ns
                choose_from_tray(overlay.pid, canvas, ids[current], ids[target])
                until("保存悬浮模式", lambda: path.stat().st_mtime_ns != stamp)
                assert mode() == target
                until("切换模式", lambda: bool(user32.IsWindowVisible(hud)) == (target != "hidden"))
        assert not user32.IsWindowVisible(hud)
        assert not editors()
        post(canvas, 0x8004, 1, 0x202)
        hwnd, pid, _ = until("托盘左键打开工作台", lambda: next(iter(editors()), None))
        assert pid == overlay.pid
        def open_picker(owner, font):
            # Native WM_PICK_FILE message after the click releases the UI state.
            post(owner, 0x8000 + 18, int(font))
            title = "导入字体" if font else "导入图案"
            return until(title, lambda: next((h for h, p, t in windows()
                         if p == overlay.pid and t == title and user32.GetWindow(h, 4) == owner), None))

        picker = open_picker(hwnd, False)
        post(picker, 0x10)
        until("取消导入图案", lambda: not user32.IsWindow(picker))
        assert user32.IsWindowVisible(hwnd), "导入图案时误收起工作台"
        report["workbench_size"] = size(hwnd)
        assert report["workbench_size"][0] <= 2600 and report["workbench_size"][1] <= 1080
        style = user32.GetWindowLongW(hwnd, -16) & 0xffffffff
        assert style & 0x80000000 and not style & 0xcf0000, f"窗口样式 {style:x}"
        rc = bounds(hwnd)
        hit = lambda x,y: user32.SendMessageW(hwnd,0x84,0,((y & 65535)<<16)|(x & 65535))
        width, height = report["workbench_size"]
        scale = min(width / 1440, height / 680)
        bar_y = rc.top + round(44 * scale)
        assert hit(rc.right - round(220 * scale), bar_y) == 2, "分类与设置之间不能拖动"
        for dx in (156, 68):
            assert hit(rc.right - round(dx * scale), bar_y) == 1, "设置或保存被拖动区遮挡"

        # 用独立桌面上的实际设置面板切换模式，同时检查托盘菜单读取的选中项。
        def tap(dx, y):
            xy = (round(y * scale) << 16) | (width - round(dx * scale))
            user32.SendMessageW(hwnd, 0x201, 1, xy)
            user32.SendMessageW(hwnd, 0x202, 0, xy)
            user32.SendMessageW(hwnd, 0x0f, 0, 0)

        tap(156, 44)
        for dx, target, command in [(166, "hud", 101), (78, "pet", 106), (254, "hidden", 107)]:
            tap(dx, 199)
            assert mode() == target, target
            until("设置切换悬浮模式", lambda: user32.GetWindowLongW(canvas, -21) == command
                  and bool(user32.IsWindowVisible(hud)) == (target != "hidden"))
        tap(52, 41)
        report["drawer_modes"] = True
        post(hwnd, 0x1c, 0)
        until("外部激活后收起到托盘", lambda: not user32.IsWindowVisible(hwnd))
        assert user32.IsWindow(hwnd)
        report["popup_outside_hide"] = True
        extra = subprocess.Popen([binaries / "keycap-overlay.exe"], cwd=binaries, env=env)
        assert extra.wait(8) == 0
        until("再次启动还原原窗口", lambda: user32.IsWindowVisible(hwnd))
        assert len(editors()) == 1 and editors()[0][0] == hwnd
        # Esc 关闭时会同步触发失焦。工作台必须能从同一托盘进程再次打开。
        post(hwnd, 0x100, 0x1b, 0x00010001)
        until("Esc 关闭工作台", lambda: not user32.IsWindow(hwnd))
        assert overlay.poll() is None
        post(canvas, 0x8004, 1, 0x202)
        hwnd, pid, _ = until("Esc 后从托盘重新打开", lambda: next(iter(editors()), None))
        assert pid == overlay.pid
        report["esc_reopened"] = True
        post(hwnd, 0x10)
        until("关闭窗口", lambda: not user32.IsWindow(hwnd))
        assert overlay.poll() is None and not user32.IsWindowVisible(hud)
        report["single_process"] = pid
        switch("hud")
        config = json.loads(path.read_text(encoding="utf-8-sig"))
        old_scale, old_size = config.get("hud_scale", 1.), size(hud)
        for scale, pinned in ((0.65 if old_scale > 0.8 else 1.3, False), (old_scale, True)):
            config["hud_scale"] = scale
            config["overlay_always_on_top"] = pinned
            tmp = path.with_suffix(".pending")
            tmp.write_text(json.dumps(config, ensure_ascii=False), encoding="utf-8")
            tmp.replace(path)
            until("热加载尺寸", lambda: (size(hud) == old_size) == (scale == old_scale))
            until("应用置顶开关", lambda: topmost(hud) == pinned)
        report["hud_reloaded"] = True
        report["topmost_switch"] = True
        for pet in (False, True):
            switch("pet" if pet else "hud")
            post(hud, 0x205)
            hwnd, pid, _ = until("打开工作台", lambda: next(iter(editors()), None))
            assert pid == overlay.pid
            post(hud, 0x205)
            time.sleep(0.3)
            assert len(editors()) == 1 and editors()[0][0] == hwnd
            post(hwnd, 0x10)
            until("关闭工作台", lambda: not user32.IsWindow(hwnd))
            assert overlay.poll() is None
            # 只投递到测试实例的内部按键入口，用户的前台窗口收不到输入。
            vk, scan = (0x20, 0x39) if pet else (0x41, 0x1e)
            before = size(hud)
            post(hud, 0x8001, vk, scan | (1 << 17))
            if pet:
                until("桌宠戴上空格键", lambda: size(hud)[0] > before[0] * 2)
                report["space_on_head"] = size(hud)
            post(hud, 0x8001, vk, scan)
            # DXGI can report occlusion on a non-interactive desktop. Test
            # the shared recovery path on the HUD, which is always composited.
            if not pet:
                focus = user32.GetForegroundWindow()
                checked(user32.SetWindowPos(hud, -2, 0, 0, 0, 0, 0x13))
                until("悬浮层自动恢复置顶", lambda: topmost(hud))
                assert user32.GetForegroundWindow() == focus
                report["topmost_recovered"] = True
            if pet:
                until("空格键脱离轴体", lambda: size(hud) == before)
                report["switch_window"] = before
                rect = bounds(hud)
                center = wintypes.POINT((rect.left + rect.right) // 2, (rect.top + rect.bottom) // 2)
                corner = wintypes.POINT(rect.left + 1, rect.top + 1)
                until("桌宠实体命中", lambda: user32.WindowFromPoint(center) == hud)
                assert user32.WindowFromPoint(corner) != hud, "透明边缘拦截鼠标"
                report["pixel_hit_test"] = True
                until("露轴后重新戴上空格", lambda: size(hud) == report["space_on_head"])
                report["remount_last"] = True
            count = len(report["cycles"]) + 1
            until("关闭工作台后出帽", lambda: f" spawned={count} " in log.read_text(encoding="utf-8"))
            report["cycles"].append({"pet": pet, "editor_pid": pid, "restored": True, "exited": True})
        choose_from_tray(overlay.pid, canvas, 106, 108)
        def spawned():
            lines = [line for line in log.read_text(encoding="utf-8").splitlines() if line.startswith("t_ms=")]
            return int(lines[-1].split(" spawned=")[1].split()[0]) if lines else 0
        until("交流开始", lambda: spawned() >= 7)
        for ch in "TEST":
            post(canvas, 0x8001, ord(ch), 1 << 17)
            post(canvas, 0x8001, ord(ch))
        until("整句中英交流", lambda: spawned() >= 17)
        time.sleep(1.5)
        assert spawned() == 17, "交流中应暂停普通飞帽"
        assert size(hud) == report["space_on_head"]
        report["speech_caps"] = 15
        switch("hidden")
        assert not user32.IsWindowVisible(hud)
        post(canvas, 0x8001, 0x20, 0x39 | (1 << 17))
        post(canvas, 0x8001, 0x20, 0x39)
        saved = json.loads(path.read_text(encoding="utf-8-sig"))
        # 首次保存最小配置时，Profile 会补齐空的标准配列。
        for field in ("assignments", "layout_custom_styles"):
            assert saved[field] == config.get(field, {"full_104": {}}), field
        report["tray_and_keycaps"] = True

        def idle_counts():
            samples = [line.split(" paints=", 1)[1].split(" ", 1)[0]
                       for line in log.read_text(encoding="utf-8").splitlines()
                       if line.startswith("t_ms=") and " spawned=18 live=0 " in line
                       and "canvas_visible=false" in line]
            return samples[-3:] if len(samples) >= 3 else []

        counts = until("空场停止动画", idle_counts)
        assert len(set(counts)) == 1, counts
        report["idle_paint_count"] = int(counts[-1])
        switch("pet")
        post(canvas, 0x111, 104)
        hwnd, pid, _ = until("打开设置", lambda: next(iter(editors()), None))
        assert pid == overlay.pid
        picker = open_picker(hwnd, True)
        post(canvas, 0x111, 103)
        assert overlay.wait(8) == 0
        assert not user32.IsWindow(picker)
        report["picker_cancel_and_tray_exit"] = True
        assert "summary replayed=0 spawned=18 " in log.read_text(encoding="utf-8")
        report["spawned_after_closing"] = 18
        head = json.loads((data / "keycap_pet_head.json").read_text(encoding="utf-8"))
        assert head["label"] == "Space"
        report["head_saved"] = True
        # 不发送任何新按键。用宽度明显不同的长键核验跨进程还原，避免只验证文件写出。
        hud = None
        overlay = subprocess.Popen([binaries / "keycap-overlay.exe", "--log", root / "restart.log"],
                                   cwd=binaries, env=env, startupinfo=startup)
        hud = until("重启后显示桌宠", lambda: next((h for h, p, t in windows()
                    if p == overlay.pid and t.endswith(" HUD")), None))
        until("启动时还原上次长键", lambda: size(hud) == report["space_on_head"])
        assert mode() == "pet"
        report["head_restored_after_restart"] = True
        # 只向隔离桌面的程序投递滚轮消息，检查两次延迟松开都能唤醒主循环。
        for count, code in enumerate((3, 4), 1):
            post(hud, 0x8002, code)
            until("滚轮按压后出帽", lambda: f" spawned={count} " in (root / "restart.log").read_text(encoding="utf-8"))
        # 在隔离桌面同时投递工作台消息和全局输入，保持真实的窗口命中与屏幕坐标。
        post(hud, 0x205)
        hwnd, pid, _ = until("重启后从桌宠打开工作台", lambda: next(iter(editors()), None))
        assert pid == overlay.pid
        width, height = size(hwnd)
        scale = min(width / 1440, height / 680)
        tap(156, 44)
        rc = bounds(hwnd)
        previous = json.loads(path.read_text(encoding="utf-8-sig")).get("hud_scale", 1.)
        for count, (dx, y, code) in enumerate([(125, 605, 4), (125, 605, 3), (52, 41, 0)], 3):
            x, y_screen = rc.right - round(dx * scale), rc.top + round(y * scale)
            assert user32.WindowFromPoint(wintypes.POINT(x, y_screen)) == hwnd
            pos = ((y_screen & 0xffffffff) << 32) | (x & 0xffffffff)
            if code == 0:
                post(hud, 0x8002, 1 << 8, pos)
                tap(dx, y)
            else:
                delta = 120 if code == 3 else -120
                user32.SendMessageW(hwnd, 0x20a, (delta & 0xffff) << 16,
                                    ((y_screen & 0xffff) << 16) | (x & 0xffff))
            post(hud, 0x8002, code, pos)
            until("操作工作台时出帽", lambda: f" spawned={count} " in (root / "restart.log").read_text(encoding="utf-8"))
            assert json.loads(path.read_text(encoding="utf-8-sig")).get("hud_scale", 1.) == previous
        assert user32.IsWindowVisible(hwnd)
        report["workbench_mouse_caps"] = 3
        # 工作台保持打开时，将 A 的按下和松开投递到测试实例的键盘入口。
        post(hud, 0x8001, 0x41, 0x1e | (1 << 17))
        post(hud, 0x8001, 0x41, 0x1e)
        until("工作台打开时键盘出帽", lambda: " spawned=6 " in (root / "restart.log").read_text(encoding="utf-8"))
        assert user32.IsWindowVisible(hwnd)
        report["workbench_keyboard_caps"] = 1
        post(hud, 0x111, 103)
        assert overlay.wait(8) == 0
        assert "summary replayed=0 spawned=6 " in (root / "restart.log").read_text(encoding="utf-8")
        report["wheel_releases"] = 2
    finally:
        with suppress(OSError):
            for hwnd, _, _ in editors():
                user32.PostMessageW(hwnd, 0x10, 0, 0)
        if overlay.poll() is None:
            if hud:
                user32.PostMessageW(hud, 0x111, 103, 0)
            try:
                overlay.wait(3)
            except subprocess.TimeoutExpired:
                overlay.terminate()
                overlay.wait()
    (root / "result.json").write_text(json.dumps(report, indent=2), encoding="utf-8")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bin", type=Path, default=Path(__file__).resolve().parents[1] / "build/bin")
    parser.add_argument("--sample", type=Path, help="可选的旧数据目录，只复制所需文件至测试目录")
    parser.add_argument("--hidden-start", action="store_true", help="启动时指定 SW_HIDE，验证首次点击托盘仍会显示工作台")
    parser.add_argument("--worker", type=Path, help=argparse.SUPPRESS)
    args = parser.parse_args()
    base = Path(__file__).resolve().parents[1] / "build/pair-tests"
    if args.worker:
        root = args.worker.resolve()
        if root.parent != base or not (root / "profile").is_dir():
            raise ValueError("需要独立的测试目录")
        try:
            worker(args.bin.resolve(), root, args.hidden_start)
            return 0
        except Exception:
            (root / "failure.txt").write_text(traceback.format_exc(), encoding="utf-8")
            return 1
    base.mkdir(parents=True, exist_ok=True)
    root = Path(tempfile.mkdtemp(dir=base))
    data = root / "profile"
    data.mkdir()
    if args.sample:
        for item in args.sample.iterdir():
            if item.is_file() and item.suffix == ".json" and item.name != "keycap_pet_head.json":
                shutil.copy2(item, data / item.name)
            elif item.is_dir() and item.name in ("keycap_fonts", "keycap_patterns"):
                shutil.copytree(item, data / item.name)
    path = data / "keycap_profile.json"
    if not path.exists():
        path.write_text('{"gamepad_input_enabled":false}', encoding="utf-8")
    initial = json.loads(path.read_text(encoding="utf-8-sig"))
    for key in ("overlay_floating", "overlay_desktop_pet"):
        initial.pop(key, None)
    path.write_text(json.dumps(initial, ensure_ascii=False), encoding="utf-8")
    code = private_desktop([sys.executable, str(Path(__file__).resolve()), "--bin",
                            str(args.bin.resolve()), "--worker", str(root)]
                           + (["--hidden-start"] if args.hidden_start else []))
    print(f"测试目录 {root}")
    if code and (root / "failure.txt").is_file():
        print((root / "failure.txt").read_text(encoding="utf-8"), file=sys.stderr)
    return code


if __name__ == "__main__":
    sys.exit(main())
