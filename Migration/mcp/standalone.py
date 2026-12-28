"""Verify the two release executables separately, without the pilot installation."""
import json
import os
from pathlib import Path
import shutil
import subprocess as sp
import sys
import tempfile

from native import exercise, executable_imports, runtime_env
from windows import digest, native_window, preserved, snapshot


def desktop(binary, output):
    # No pilot-version.json and no arguments. Bootstrap must use the current folder.
    home = binary.parent
    report = {"imports": executable_imports(binary)}
    report["first"] = native_window(binary, home, output / "desktop.png")
    assert len(list((home / "docs").rglob("*.md"))) == 110
    before = snapshot(home)
    report["restart"] = native_window(binary, home)
    preserved(home, before)
    report["filesPreserved"] = len(before)
    return report


def mcp(binary, output):
    home = binary.parent
    cli = sp.run([binary, "--cli", "schema", "--json"], cwd=home, env=runtime_env(),
                 stdout=sp.PIPE, check=True, timeout=30)
    schema = json.loads(cli.stdout)
    assert schema["ok"] and schema["v"] == 1
    assert set(schema["types"]) == {"Code", "Policy", "BP", "ST", "PM", "WM", "Basis"}
    assert list(home.iterdir()) == [binary]
    exercise(home, output, home.parent / "Рабочая папка", standalone=True)
    assert list(home.iterdir()) == [binary]
    return {"types": schema["types"], "native": "native.json"}


def check(directory, output):
    reports = {}
    for program, probe in (("rdgen-desktop.exe", desktop), ("rdgen-mcp.exe", mcp)):
        # Destroy the first directory before testing the other program.
        with tempfile.TemporaryDirectory() as test:
            home = Path(test).resolve(strict=True) / "Автономный запуск"
            home.mkdir()
            binary = home / program
            expected = digest(directory / program)
            shutil.copyfile(directory / program, binary)
            assert list(home.iterdir()) == [binary] and digest(binary) == expected
            reports[program] = {"sha256": expected, **probe(binary, output)}
            assert digest(binary) == expected
            print(f"Standalone {program} SHA-256 {expected} OK")
    (output / "standalone.json").write_text(json.dumps(reports, indent=2, ensure_ascii=False), encoding="utf-8")


if __name__ == "__main__":
    if not __debug__ or os.name != "nt" or os.environ.get("GITHUB_ACTIONS") != "true":
        raise SystemExit("Run only in the dedicated Windows CI session with assertions enabled.")
    destination = Path(sys.argv[2]).resolve()
    destination.mkdir(parents=True, exist_ok=True)
    check(Path(sys.argv[1]).resolve(strict=True), destination)
