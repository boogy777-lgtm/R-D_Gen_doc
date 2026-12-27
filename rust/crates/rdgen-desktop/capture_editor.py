"""Capture genuine Rune editor frames on the CPU, not the component gallery."""
import argparse
from concurrent.futures import ThreadPoolExecutor
import hashlib
import itertools
import json
import os
from pathlib import Path
import struct
import subprocess
import tempfile

SCENES = (
    "editor", "editor-settings", "editor-list", "editor-preview", "editor-appendix",
    "editor-log", "editor-about", "editor-release", "editor-file", "editor-preferences",
    "editor-templates",
)
THEMES = ("light", "dark")
SIZES = ("900x600", "1200x800")
SCALES = ("1", "1.25", "1.5", "2")


def capture(exe, output, case):
    scene, theme, size, scale = case
    filename = "_".join(case) + ".png"
    target = output / filename
    env = dict(os.environ, RUNE_CPU_FIRST="only")
    env.pop("RDGEN_GALLERY", None)
    with tempfile.TemporaryDirectory() as work:
        result = subprocess.run(
            [exe, "--snap", target, "--scene", scene, "--theme", theme,
             "--size", size, "--scale", scale],
            env=env, cwd=work, capture_output=True, timeout=120, check=False,
        )
        if result.returncode:
            raise RuntimeError(f"{filename}: {result.stdout!r} {result.stderr!r}")
    png = target.read_bytes()
    expected = tuple(round(int(x) * float(scale)) for x in size.split("x"))
    if png[:8] != b"\x89PNG\r\n\x1a\n" or struct.unpack(">II", png[16:24]) != expected:
        raise ValueError(f"{filename} expected PNG {expected}")
    return filename, {"sha256": hashlib.sha256(png).hexdigest(), "size": expected}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("desktop", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--workers", type=int, default=1)
    args = parser.parse_args()
    exe = args.desktop.resolve(strict=True)
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=False)
    report = {
        "mode": "Rune CPU snapshot, no independent UIKit reference",
        "executable_sha256": hashlib.sha256(exe.read_bytes()).hexdigest(),
        "frames": {},
    }
    frames = report["frames"]
    cases = itertools.product(SCENES, THEMES, SIZES, SCALES)
    with ThreadPoolExecutor(max_workers=args.workers) as pool:
        for name, result in pool.map(lambda case: capture(exe, output, case), cases):
            frames[name] = result
            print(name, flush=True)
    for name in frames:
        if "_light_" in name and frames[name] == frames[name.replace("_light_", "_dark_")]:
            raise RuntimeError(f"Indistinguishable light and dark {name}")
    (output / "report.json").write_text(json.dumps(report, indent=2), encoding="utf-8")
    print(f"{len(frames)} editor frames, verified dimensions and theme changes")


if __name__ == "__main__":
    main()
