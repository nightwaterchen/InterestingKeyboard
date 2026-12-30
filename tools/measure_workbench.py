"""在独立 Windows 桌面回放工作台操作，按输入消息到同步绘制返回计时。"""
import argparse
import csv
import json
import math
import os
from pathlib import Path
import shutil
import statistics
import subprocess
import sys
import time
import traceback

sys.dont_write_bytecode = True
from test_native_pair import bounds, editors, private_desktop, size, until, user32


def run(exe, root, count, tray_only):
    user32.SetProcessDpiAwarenessContext(-4)
    data = root / "profile"
    env = dict(os.environ, KEYCAP_USER_DIR=str(data), TMP=str(root), TEMP=str(root))
    app = subprocess.Popen([exe], cwd=exe.parent, env=env)
    samples = []
    hwnd = None
    try:
        hwnd = until("打开工作台", lambda: next((h for h, pid, _ in editors() if pid == app.pid), None))
        win = bounds(hwnd)
        w, h = size(hwnd)
        scale = min(w / 1440, h / 680)
        width = w / scale
        board = 36 + min(740, max(354, width * .355))
        right = width - 24
        log = (root / "samples.csv").open("w", newline="", encoding="utf-8")
        writer = csv.writer(log)
        writer.writerow(["action", "event", "input_ms", "total_ms"])
        send = user32.SendMessageW
        send(hwnd, 15, 0, 0)
        time.sleep(.35)

        def event(name, kind, x, y, direction=0):
            a, b = round(x * scale), round(y * scale)
            if direction:
                a += win.left
                b += win.top
            coord = (a & 65535) | ((b & 65535) << 16)
            word = ((direction * 120) & 65535) << 16 if direction else int(kind == 513)
            start = time.perf_counter_ns()
            send(hwnd, kind, word, coord)
            middle = time.perf_counter_ns()
            send(hwnd, 15, 0, 0)  # WM_PAINT，处理仍待绘制的脏区
            end = time.perf_counter_ns()
            entry = (name, kind, (middle - start) / 1e6, (end - start) / 1e6)
            samples.append(entry)
            writer.writerow(entry)
            log.flush()

        def click(name, x, y):
            event(name, 512, x, y)
            event(name, 513, x, y)
            event(name, 514, x, y)
            samples.append((name, 0, *[sum(s[k] for s in samples[-2:]) for k in (2, 3)]))
            writer.writerow(samples[-1])

        def wheel(name, x, y, dirs):
            for d in dirs:
                event(name, 522, x, y, d)
                time.sleep(.008)

        def tab(index):
            click(["layout", "caps", "icons", "custom", "presets"][index], board + 25 + 72 * index, 42)

        for _ in range(0 if tray_only else count):
            click("open_settings", right - 132, 42)
            wheel("settings_scroll", width - 360, 240, [-1] * 18 + [1] * 18)
            click("toggle", width - 180, 237)
            click("toggle", width - 90, 237)
            click("close_settings", width - 56, 42)
            for i in (0, 2, 3, 4, 1):
                click("tool", 78, 233 + i * 93)
            wheel("tray_zoom", 305, 267, [1] * 4 + [-1] * 4)
            for i in (1, 2, 3, 4, 0):
                tab(i)
                if i in (2, 4):
                    wheel("icons_page" if i == 2 else "preset_page", board + 190, 296, [-1, 1] * 2)
                if i == 4:
                    click("select_preset", board + 110, 195)
            for row in (1, 0):
                click("menu", board + 50, 91)
                click("device", board + 50, 132 + row * 36)
            wheel("board_zoom", board + 300, 370, [1] * 6 + [-1] * 6)
            time.sleep(.35)
        # 从键帽目录拖一颗普通键到浅盘，带帽测量双向缩放和撤销重做。
        click("to_tray", board + 97, 42)
        origin = board + (102 if right - board >= 760 else 134)
        event("pickup", 512, origin, 155)
        event("pickup", 513, origin, 155)
        for step in range(1, 17):
            event("drag", 512, origin + (305 - origin) * step / 16, 155 + 112 * step / 16)
        event("drop", 514, 305, 267)
        time.sleep(.45)
        for _ in range(count):
            wheel("loaded_tray_zoom", 305, 267, [1] * 5 + [-1] * 5)
        # 拿起目录样品会切回配列，104 键工具栏右侧留出添加和删除区。
        button = 42 if right - board < 650 else 52
        click("undo", right - 178 - 6 - button * 1.5, 91)
        click("redo", right - 178 - button / 2, 91)
        log.close()
        summary = {"size": [w, h]}
        for key in dict.fromkeys(s[0] for s in samples):
            group = [s for s in samples if s[0] == key and s[1] in (0, 522)]
            if not group:
                kind = {"pickup": 513, "drag": 512, "drop": 514}[key]
                group = [s for s in samples if s[0] == key and s[1] == kind]
            values = sorted(s[3] for s in group)
            summary[key] = [len(group), *[round(x, 2) for x in (
                group[0][3], statistics.median(s[2] for s in group),
                statistics.median(values), values[math.ceil(len(group) * .95) - 1], max(values))]]
        (root / "summary.json").write_text(json.dumps(summary, indent=2))
    finally:
        if hwnd and app.poll() is None:
            user32.PostMessageW(hwnd, 16, 0, 0)
        app.wait(timeout=15)
        assert app.returncode == 0


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("exe", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--sample", type=Path)
    parser.add_argument("--rounds", type=int, default=4)
    parser.add_argument("--tray-only", action="store_true", help="只回放拿取、浅盘缩放及撤销重做")
    parser.add_argument("--child", action="store_true", help=argparse.SUPPRESS)
    args = parser.parse_args()
    if args.rounds <= 0:
        parser.error("轮数必须为正数")
    root = args.output.resolve()
    if args.child:
        try:
            run(args.exe.resolve(), root, args.rounds, args.tray_only)
        except Exception:
            (root / "error.txt").write_text(traceback.format_exc(), encoding="utf-8")
            raise
        return
    root.mkdir(parents=True)
    if args.sample:
        shutil.copytree(args.sample, root / "profile")
    else:
        (root / "profile").mkdir()
    rc = private_desktop([sys.executable, __file__, *sys.argv[1:], "--child"])
    if rc:
        raise RuntimeError((root / "error.txt").read_text(encoding="utf-8"))
    print("每行依次为次数、首次、输入中位数、总耗时中位数、P95、最大值，单位毫秒")
    for name, values in json.loads((root / "summary.json").read_text()).items():
        print(name, *values)


if __name__ == "__main__":
    main()
