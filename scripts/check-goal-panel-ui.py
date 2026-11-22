#!/usr/bin/env python3
"""Exercise the built goal-panel fixture under an isolated Linux Xvfb display.

Requires Xvfb, xwininfo, Mesa's Vulkan screenshot layer, and
Pillow. Build the example with the zeron-dev Conda environment first.
"""

import argparse
import ctypes
import os
from pathlib import Path
import re
import select
import shutil
import subprocess
import sys
import tempfile
import time

from PIL import Image, ImageChops, ImageStat


ROOT = Path(__file__).resolve().parents[1]
FIXTURE = ROOT / "target/debug/examples/goal-panel-fixture"


def stop(process):
    if process is None or process.poll() is not None:
        return
    process.terminate()
    try:
        process.wait(timeout=5)
    except subprocess.TimeoutExpired:
        process.kill()
        process.wait(timeout=5)


def check_image(path):
    with Image.open(path) as image:
        image = image.convert("RGB")
        stats = ImageStat.Stat(image)
        if max(stats.mean) <= 3 or max(stats.stddev) <= 5:
            raise RuntimeError(f"blank or black screenshot: {path}")


def check_panel_changed(first, second):
    # Compare the right-hand session information area to catch stale frames.
    with Image.open(first) as a, Image.open(second) as b:
        a, b = a.convert("RGB"), b.convert("RGB")
        width = min(a.width, b.width)
        height = min(a.height, b.height)
        panel_width = min(320, width)
        box = (width - panel_width, 60, width - 8, height - 20)
        diff = ImageChops.difference(a.crop(box), b.crop(box)).convert("L")
        changed = sum(count for intensity, count in enumerate(diff.histogram()) if intensity >= 16)
        if changed < 100:
            raise RuntimeError(f"session information did not visibly change: {first} -> {second}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mode", choices=("dark", "light", "compact"), nargs="?", default="dark")
    parser.add_argument("--output-dir", type=Path, help="directory for screenshots and native.log")
    args = parser.parse_args()
    if not FIXTURE.is_file():
        raise RuntimeError(f"fixture not found: {FIXTURE}; build the example first")
    for command in ("Xvfb", "xwininfo"):
        if shutil.which(command) is None:
            raise RuntimeError(f"required command not found: {command}")
    icd = os.environ.get("VK_ICD_FILENAMES", "/usr/share/vulkan/icd.d/lvp_icd.json")
    if not all(Path(path).is_file() for path in icd.split(":")):
        raise RuntimeError(f"Vulkan ICD not found: {icd}")

    out = args.output_dir or Path(tempfile.mkdtemp(prefix=f"zeron-goal-panel-{args.mode}-"))
    out.mkdir(parents=True, exist_ok=True)
    server = None
    app = None
    display = None
    x11 = None
    with tempfile.TemporaryDirectory(prefix="zeron-goal-panel-frames-") as frames:
        with (out / "native.log").open("w") as app_log, (out / "xvfb.log").open("w") as xlog:
            try:
                server = subprocess.Popen(
                    ["Xvfb", "-displayfd", "1", "-screen", "0", "1440x1080x24", "-nolisten", "tcp"],
                    stdout=subprocess.PIPE,
                    stderr=xlog,
                    text=True,
                )
                if not select.select([server.stdout], [], [], 10)[0]:
                    raise RuntimeError("Xvfb did not report a display within 10 seconds")
                number = server.stdout.readline().strip()
                if not number.isdecimal():
                    raise RuntimeError(f"Xvfb did not start: see {out / 'xvfb.log'}")
                display_name = ":" + number
                env = os.environ.copy()
                env.pop("WAYLAND_DISPLAY", None)
                env.update(
                    DISPLAY=display_name,
                    VK_ICD_FILENAMES=icd,
                    VK_INSTANCE_LAYERS="VK_LAYER_MESA_screenshot",
                    VK_LAYER_MESA_SCREENSHOT_CONFIG=(
                        "frames=" + "/".join(str(frame) for frame in range(1, 400))
                        + ",output_dir=" + frames
                    ),
                    ZERON_FIXTURE_GPU_FRAMES=frames,
                )
                app = subprocess.Popen(
                    [str(FIXTURE), str(out)] + ([] if args.mode == "dark" else [args.mode]),
                    env=env,
                    stdout=app_log,
                    stderr=app_log,
                )
                x11 = ctypes.CDLL("libX11.so.6")
                x11.XOpenDisplay.argtypes = [ctypes.c_char_p]
                x11.XOpenDisplay.restype = ctypes.c_void_p
                x11.XRaiseWindow.argtypes = [ctypes.c_void_p, ctypes.c_ulong]
                x11.XResizeWindow.argtypes = [ctypes.c_void_p, ctypes.c_ulong, ctypes.c_uint, ctypes.c_uint]
                x11.XSetInputFocus.argtypes = [ctypes.c_void_p, ctypes.c_ulong, ctypes.c_int, ctypes.c_ulong]
                x11.XFlush.argtypes = [ctypes.c_void_p]
                x11.XCloseDisplay.argtypes = [ctypes.c_void_p]
                handler_type = ctypes.CFUNCTYPE(ctypes.c_int, ctypes.c_void_p, ctypes.c_void_p)
                error_handler = handler_type(lambda *_: 0)
                x11.XSetErrorHandler.argtypes = [handler_type]
                x11.XSetErrorHandler(error_handler)
                display = x11.XOpenDisplay(display_name.encode())
                if not display:
                    raise RuntimeError("could not connect to private Xvfb display")
                window = None
                count = 0
                deadline = time.monotonic() + 35
                while app.poll() is None and time.monotonic() < deadline:
                    if window is None:
                        tree = subprocess.check_output(
                            ["xwininfo", "-root", "-tree"], env=env, text=True, timeout=2
                        )
                        match = re.search(
                            r'(0x[0-9a-f]+) \(has no name\):.*? [1-9][0-9]{2,}x[1-9][0-9]{2,}\+',
                            tree,
                        )
                        if match:
                            window = int(match.group(1), 16)
                            x11.XRaiseWindow(display, window)
                            x11.XSetInputFocus(display, window, 1, 0)
                    if window:
                        width, height = (960, 720) if args.mode == "compact" else (1400, 1000)
                        x11.XResizeWindow(display, window, width + count % 2, height)
                        x11.XFlush(display)
                        count += 1
                    time.sleep(0.08)
                if app.poll() is None:
                    raise RuntimeError("fixture timed out")
                if app.returncode != 0:
                    raise RuntimeError(f"fixture exited {app.returncode}: see {out / 'native.log'}")
                if window is None:
                    raise RuntimeError("fixture window was not found")
                result = (out / "result.txt").read_text()
                for expected in (
                    "active snapshot delivered: true",
                    "paused snapshot delivered: true",
                    "long snapshot delivered: true",
                    "cleared snapshot delivered: true",
                    "card visibility verified: true",
                    "surface stayed closed: true",
                ):
                    if expected not in result:
                        raise RuntimeError(f"missing {expected!r} in {out / 'result.txt'}")
                for stage in ("active", "paused", "long", "cleared"):
                    check_image(out / f"{stage}.png")
                check_panel_changed(out / "active.png", out / "paused.png")
                check_panel_changed(out / "paused.png", out / "cleared.png")
                print(f"PASS {args.mode}: {out}")
            finally:
                if display and x11:
                    x11.XCloseDisplay(display)
                stop(app)
                stop(server)


if __name__ == "__main__":
    try:
        main()
    except (OSError, RuntimeError, subprocess.SubprocessError) as error:
        print(f"FAIL: {error}", file=sys.stderr)
        sys.exit(1)
