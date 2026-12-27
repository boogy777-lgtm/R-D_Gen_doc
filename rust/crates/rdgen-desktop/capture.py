"""Render the control gallery and verify repeatability or an independent reference."""
import argparse
import hashlib
import itertools
import json
import os
from pathlib import Path
import struct
import subprocess


def capture(exe, path, scene, theme, size, scale):
    subprocess.run(
        [exe, "--snap", path, "--scene", scene, "--theme", theme,
         "--size", size, "--scale", scale],
        check=True, env={**os.environ, "RUNE_CPU_FIRST": "only", "RDGEN_GALLERY": "1"},
    )
    png = path.read_bytes()
    expected = tuple(round(int(x) * float(scale)) for x in size.split("x"))
    if png[:8] != b"\x89PNG\r\n\x1a\n" or struct.unpack(">II", png[16:24]) != expected:
        raise ValueError(f"{path} expected PNG {expected}")
    return hashlib.sha256(png).hexdigest()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("desktop", type=Path)
    parser.add_argument("comparator", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--references", type=Path,
                        help="Directory with independent frames and approved SHA-256 manifest.json")
    args = parser.parse_args()
    checksums = {}
    if args.references:
        checksums = json.loads((args.references / "manifest.json").read_text(encoding="utf-8"))
    args.output.mkdir(parents=True, exist_ok=False)
    mode = "reference" if args.references else "repeatability"
    report = {"mode": mode, "frames": {}}
    failures = []
    combinations = itertools.product(
        ("form", "settings", "table", "preview", "error", "dialog", "about"),
        ("light", "dark"), ("900x600", "1200x800"), ("1", "1.25", "1.5", "2"),
    )
    for scene in combinations:
        name = "_".join(scene)
        actual = args.output / f"{name}.png"
        digest = capture(args.desktop.resolve(), actual, *scene)
        if args.references:
            reference = args.references / actual.name
            approved = checksums.get(actual.name)
        else:
            reference = args.output / f"{name}-repeat.png"
            approved = capture(args.desktop.resolve(), reference, *scene)
        if not approved or not reference.is_file():
            raise ValueError(f"Missing approved frame or hash for {name}")
        diff = args.output / f"{name}-diff.png"
        result = subprocess.run(
            [args.comparator.resolve(), reference, approved, actual, diff],
            capture_output=True, text=True, check=False,
        )
        report["frames"][name] = {
            "sha256": digest, "match": result.returncode == 0,
            "result": (result.stdout + result.stderr).strip(),
        }
        if result.returncode:
            failures.append(name)
    (args.output / "report.json").write_text(json.dumps(report, indent=2), encoding="utf-8")
    print(f"{mode}: {len(report['frames'])} scenes, {len(failures)} failures")
    if failures:
        raise SystemExit(", ".join(failures))


if __name__ == "__main__":
    main()
