"""Verify the shipped pair with no installer, build tree or test driver present."""
import json
import os
from pathlib import Path
import shutil
import sys
import tempfile

from native import exercise, executable_imports
from windows import digest, editor, preserved, snapshot


def desktop(binary, output):
    # No pilot-version.json and no arguments. Bootstrap must use the current folder.
    home = binary.parent
    report = {"imports": executable_imports(binary)}
    with editor(binary, home, output / "desktop.png") as (_, first):
        report["first"] = first
    assert len(list((home / "docs").rglob("*.md"))) == 110
    before = snapshot(home)
    with editor(binary, home) as (_, restart):
        report["restart"] = restart
    preserved(home, before)
    report["filesPreserved"] = len(before)
    return report


def check(directory, output):
    reports = {}
    with tempfile.TemporaryDirectory() as test:
        root = Path(test).resolve(strict=True)
        home = root / "Сборка"
        home.mkdir()
        for name in ("rdgen-desktop.exe", "rdgen-mcp.exe"):
            binary = home / name
            expected = digest(directory / name)
            shutil.copyfile(directory / name, binary)
            assert digest(binary) == expected
            reports[name] = {"sha256": expected}
        pair = snapshot(home)
        report = exercise(home, output, root / "Рабочая папка")
        assert snapshot(home) == pair
        reports["rdgen-mcp.exe"].update(types=report["types"], native="native.json")
        # Confirm editor startup and restart without either client.
        (home / "rdgen-mcp.exe").unlink()
        binary = home / "rdgen-desktop.exe"
        reports[binary.name].update(desktop(binary, output))
        assert digest(binary) == reports[binary.name]["sha256"]
    (output / "standalone.json").write_text(json.dumps(reports, indent=2, ensure_ascii=False), encoding="utf-8")


if __name__ == "__main__":
    if not __debug__ or os.name != "nt" or os.environ.get("GITHUB_ACTIONS") != "true":
        raise SystemExit("Run only in the dedicated Windows CI session with assertions enabled.")
    destination = Path(sys.argv[2]).resolve()
    destination.mkdir(parents=True, exist_ok=True)
    check(Path(sys.argv[1]).resolve(strict=True), destination)
