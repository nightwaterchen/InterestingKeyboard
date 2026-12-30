"""在隔离桌面回放 960 次按键，核对出帽数量。"""
import argparse
from pathlib import Path
import os
import subprocess
import sys
import tempfile

from test_native_pair import private_desktop


def result(path):
    lines = path.read_text(encoding="utf-8-sig").splitlines()
    snapshots = [dict(pair.split("=", 1) for pair in line.split())
                 for line in lines if line.startswith("t_ms=")]
    if not snapshots or any(row["replayed"] != row["spawned"] for row in snapshots):
        raise ValueError(f"{path} 的采样缺失或按键数与出帽数不符")
    final = dict(pair.split("=", 1) for pair in lines[-1].removeprefix("summary ").split())
    if not lines[-1].startswith("summary ") or (final["replayed"], final["spawned"], final["live"]) != ("960", "960", "0"):
        raise ValueError(f"{path} 的回放未完成")
    if snapshots[-1]["canvas_visible"] != "false" or snapshots[-1]["live"] != "0":
        raise ValueError(f"{path} 的活动画布未回到空场")
    return {name: int(final[name]) for name in ("replayed", "spawned", "live", "peak")}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("executable", type=Path, help="待验证的 keycap-overlay.exe")
    parser.add_argument("output", type=Path, help="本轮日志输出文件")
    parser.add_argument("--baseline", type=Path)
    parser.add_argument("--worker", action="store_true", help=argparse.SUPPRESS)
    args = parser.parse_args()
    executable = args.executable.resolve(strict=True)
    output = args.output.resolve()
    if args.worker:
        output.parent.mkdir(parents=True, exist_ok=True)
        with tempfile.TemporaryDirectory(dir=output.parent) as user_dir:
            env = dict(os.environ, KEYCAP_USER_DIR=user_dir, TEMP=user_dir, TMP=user_dir)
            subprocess.run([executable, "--replay-keys", "8", "--replay-seconds", "120",
                            "--replay-delay", "1", "--exit-after", "132", "--log", output],
                           env=env, check=True, timeout=165)
        return 0
    if args.baseline and output == args.baseline.resolve():
        parser.error("输出文件与参考日志需要使用不同路径")
    code = private_desktop([sys.executable, str(Path(__file__).resolve()), str(executable),
                            str(output), "--worker"])
    if code:
        return code
    reference = result(args.baseline) if args.baseline else {'replayed': 960, 'spawned': 960, 'live': 0, 'peak': 65}
    actual = result(output)
    if actual != reference:
        raise ValueError(f"参考值 {reference}，本次 {actual}")
    print(f"按键 {actual['replayed']}，出帽 {actual['spawned']}，峰值 {actual['peak']}，结束在场 {actual['live']}。")
    return 0


if __name__ == "__main__":
    sys.exit(main())
