#!/usr/bin/env python3
"""Verify the packaged Sway backend, without starting OScreen or using ADB."""

import argparse
import json
import os
from pathlib import Path
import shutil
import signal
import subprocess
import tempfile
import time

from PIL import Image


def poll(read, timeout=8):
    deadline = time.monotonic() + timeout
    while True:
        value = read()
        if value:
            return value
        if time.monotonic() >= deadline:
            raise RuntimeError(f"Timed out waiting for {read.__name__}")
        time.sleep(0.1)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("work_dir", type=Path, help="Short, private, writable scratch directory")
    parser.add_argument("--drm", action="store_true", help="Use a disposable DRM-equipped VM")
    args = parser.parse_args()
    binaries = {name: shutil.which(name) for name in ("sway", "swaymsg", "swaybg", "grim")}
    if not all(binaries.values()):
        raise SystemExit(f"Missing packaged prerequisites: {binaries}")

    env = {key: os.environ[key] for key in ("PATH", "LD_LIBRARY_PATH", "SEATD_SOCK") if key in os.environ}
    env.update(WLR_RENDERER="pixman", WLR_LIBINPUT_NO_DEVICES="1")
    if args.drm:
        env.update(WLR_BACKENDS="drm,libinput", LIBSEAT_BACKEND="seatd")
    else:
        env.update(WLR_BACKENDS="headless", WLR_HEADLESS_OUTPUTS="0")

    work = args.work_dir.resolve(strict=True)
    if len(os.fsencode(work)) > 68:
        raise SystemExit("Choose a shorter work directory for the Sway UNIX sockets")
    with tempfile.TemporaryDirectory(dir=work, prefix="s-") as directory:
        rt = Path(directory)
        env.update(XDG_RUNTIME_DIR=str(rt), XDG_CONFIG_HOME=str(rt / "cfg"))
        config = rt / "sway.conf"
        config.write_text("xwayland disable\n")
        with (work / "sway.log").open("w") as log:
            sway = subprocess.Popen(
                [binaries["sway"], "-c", config], cwd=rt, env=env, stdout=log,
                stderr=subprocess.STDOUT, start_new_session=True,
            )
            try:
                socket = rt / f"sway-ipc.{os.getuid()}.{sway.pid}.sock"
                poll(socket.exists)

                def ipc(*command):
                    return json.loads(subprocess.check_output(
                        [binaries["swaymsg"], "-s", socket, "-r", *command], env=env, timeout=5,
                    ))

                def command(text):
                    results = ipc(text)
                    assert results and all(result["success"] for result in results), results

                def active():
                    return {row["name"]: row for row in ipc("-t", "get_outputs") if row["active"]}

                initial = active()
                if args.drm:
                    physical, = initial
                    assert not physical.startswith("HEADLESS-"), initial
                else:
                    assert not initial, initial
                    physical = None

                command("create_output")
                virtual, = active().keys() - initial.keys()
                assert virtual.startswith("HEADLESS-"), virtual
                command(f"output {virtual} mode 1920x1080 scale 1.5 bg #112233 solid_color")
                output = active()[virtual]
                assert output["scale"] == 1.5, output
                assert (output["current_mode"]["width"], output["current_mode"]["height"]) == (1920, 1080), output
                assert (output["rect"]["width"], output["rect"]["height"]) == (1280, 720), output

                display, = (p.name for p in rt.glob("wayland-*") if not p.name.endswith(".lock"))
                frame = work / "frame.png"

                def capture_virtual():
                    subprocess.run(
                        [binaries["grim"], "-s", "1.5", "-o", virtual, frame],
                        env={**env, "WAYLAND_DISPLAY": display}, check=True, timeout=5,
                    )
                    with Image.open(frame) as pixels:
                        assert pixels.size == (1920, 1080), pixels.size
                        rgb = pixels.convert("RGB").getpixel((960, 540))
                    # The older Pixman path rounds each channel down by one.
                    return rgb if max(abs(x - y) for x, y in zip(rgb, (17, 34, 51))) <= 1 else None

                rgb = poll(capture_virtual)
                if physical:
                    assert set(active()) == {virtual, physical}
                    command(f"output {physical} disable")
                    poll(lambda: set(active()) == {virtual})
                    poll(capture_virtual)
                    command(f"output {physical} enable")
                    poll(lambda: set(active()) == {virtual, physical})
                    poll(capture_virtual)
                print(json.dumps({
                    "status": "pass", "os": os.uname().sysname, "backend": env["WLR_BACKENDS"],
                    "sway": ipc("-t", "get_version")["human_readable"],
                    "virtual": virtual, "drm_fixture": physical,
                    "mode": [1920, 1080], "scale": 1.5, "logical_size": [1280, 720],
                    "rgb_center": rgb,
                    "physical_cable_hotplug_tested": False, "oscreen_code_tested": False,
                }))
            finally:
                try:
                    os.killpg(sway.pid, signal.SIGTERM)
                except ProcessLookupError:
                    pass
                try:
                    sway.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    os.killpg(sway.pid, signal.SIGKILL)
                    sway.wait(timeout=5)


if __name__ == "__main__":
    main()
