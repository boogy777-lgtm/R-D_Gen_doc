"""Only the throwaway ST-001 on the private Xvfb display in this Actions job."""
import csv
import hashlib
import io
import json
import os
import re
from pathlib import Path
import subprocess as sp
import sys
import time
from zipfile import ZipFile

proof = Path(sys.argv[1])
binary = Path(sys.argv[2]).resolve(strict=True)
editor_pid = int(sys.argv[3])
workspace = Path.cwd()
source = workspace / "docs/ST-001.md"
original = Path(__file__).resolve().parents[1] / "ST-001.md"
if (not __debug__ or os.getenv("GITHUB_ACTIONS") != "true" or os.getenv("RDGEN_PUBLISH_TEST") != "1"
        or not os.getenv("DISPLAY", "").startswith(":")):
    raise SystemExit("Run only in the dedicated CI session.")
assert workspace == Path.home() / "project" and source.read_bytes() == original.read_bytes()
assert not (workspace / "out").exists() or not list((workspace / "out").iterdir())


def rows():
    return [json.loads(line) for line in (proof / "stdio.jsonl").read_text().splitlines()]


def capture(name):
    time.sleep(0.7)
    path = proof / f"{name}.png"
    sp.run(["import", "-window", "root", str(path)], check=True)
    return path


def mouse(*args):
    return sp.check_output(["xdotool", *map(str, args)], text=True, timeout=5).strip()


def words(path, scale):
    pixels = sp.check_output(["convert", str(path), "-crop", "782x682+641+242", "+repage",
                              "-colorspace", "gray", "-resize", f"{scale * 100}%", "png:-"])
    out = sp.check_output(["tesseract", "stdin", "stdout", "-l", "rus+eng", "--psm", "11", "tsv"], input=pixels)
    for r in csv.DictReader(io.StringIO(out.decode()), delimiter="\t", quoting=csv.QUOTE_NONE):
        if r["level"] == "5":
            x = 641 + (int(r["left"]) + int(r["width"]) // 2) // scale
            y = 242 + (int(r["top"]) + int(r["height"]) // 2) // scale
            yield r["text"].lower(), x, y


def click(name, x, y):
    print("Click", name, x, y, flush=True)
    mouse("mousemove", x, y, "sleep", 0.15, "click", 1)


def press(name, keyword, last=False):
    path = capture(name)
    for scale in [2, 1, 3]:
        matches = [(x, y) for word, x, y in words(path, scale) if word.startswith(keyword)]
        if matches:
            click(name, *matches[-1 if last else 0])
            return
    raise RuntimeError(f"No {keyword} button in {path.name}")


def primary(name, adjacent=False):
    # Tesseract can skip button captions. Match the regular and hover
    # fills of button.primary in both themes, excluding the 3px tab underline.
    fills = {tuple(bytes.fromhex(color)) for color in ("cc2400", "a31d00", "ff4d1a", "ff6e40")}
    for attempt in range(2):
        path = capture(name + ("-scroll" if attempt else ""))
        raw = sp.check_output(["convert", str(path), "-crop", "320x510+641+414", "+repage", "-depth", "8", "rgb:-"])
        for y in range(510 - 20):
            row = raw[y * 960:(y + 1) * 960]
            mask = bytes(pixel in fills for pixel in zip(row[::3], row[1::3], row[2::3]))
            match = re.search(rb"\x01{65,}", mask)
            if match:
                middle = (match.start() + match.end()) // 2
                below = (y + 5) * 960 + middle * 3
                if tuple(raw[below:below + 3]) not in fills:
                    continue
                # The rejection control is immediately to the right of Accept.
                x = match.end() + 40 if adjacent else middle
                click(name, 641 + x, 414 + y + 16)
                return
        mouse("mousemove", 1200, 715, "click", "--repeat", 3, 5)
    raise RuntimeError(f"No primary action in {path.name}")


def wait_for(predicate, failure):
    for _ in range(100):
        if result := predicate():
            return result
        time.sleep(0.2)
    capture("error")
    raise RuntimeError(failure)


def confirm(mode):
    # Bind the submission to the traced client and the dialog to its editor.
    # Reject an unrelated editor, workspace or child even with the same window title.
    expected = ["s4.1"] if mode == "save" else []
    entry = wait_for(lambda: next((r for r in reversed(rows()) if r.get("tool") == "rdgen_submit"
                                   and r.get("mode") == mode), None), "No matching submission")
    assert entry["change_ids"] == expected and entry.get("state") == "pending"
    assert entry["phase"] == "confirm" and entry["server_pid"] == proposal["server_pid"]
    assert any(r.get("tool") == "rdgen_preview" and r["mode"] == mode and r["change_ids"] == expected
               and r.get("state") == "dry_run" for r in rows())
    if mode == "save":
        assert source.read_bytes() == original.read_bytes()
    assert not list((workspace / "out").rglob("*.docx"))
    editor = Path("/proc") / str(editor_pid)
    assert (editor / "exe").resolve(strict=True) == binary
    assert (editor / "cmdline").read_bytes().split(b"\0")[1:3] == [b"--workspace", os.fsencode(workspace)]

    def window():
        for path in Path("/proc").glob("[0-9]*/exe"):
            try:
                if path.resolve(strict=True) != binary:
                    continue
                pid = path.parent.name
                if int((path.parent / "stat").read_text().split(") ")[1].split()[1]) != editor_pid:
                    continue
                if b"--confirm-mcp" not in (path.parent / "cmdline").read_bytes().split(b"\0"):
                    continue
                wins = mouse("search", "--onlyvisible", "--pid", pid).splitlines()
                for win in wins:
                    if "R-D Gen Doc" in mouse("getwindowname", win):
                        return win, pid
            except (OSError, sp.CalledProcessError):
                continue
        return None

    win, pid = wait_for(window, "No native Rune confirmation window")
    mouse("windowraise", win)
    time.sleep(1)
    bounds = dict(line.split("=", 1) for line in mouse("getwindowgeometry", "--shell", win).splitlines())
    capture("16-draft-confirm" if mode == "save" else "20-release-confirm")
    assert mouse("getwindowpid", win) == pid
    scale = int(bounds["WIDTH"]) / 810
    x, y = round(176 * scale), int(bounds["HEIGHT"]) - round(36 * scale)
    mouse("mousemove", "--window", win, x, y, "sleep", 0.15)
    assert mouse("getwindowpid", win) == pid
    mouse("click", 1)
    wait_for(lambda: not Path(f"/proc/{pid}").exists(), "Rune is still waiting for the decision")
    wait_for(lambda: any(r.get("state") == "completed" and r["ms"] >= entry["ms"]
                         for r in rows()), "No completion receipt after confirmation")
    time.sleep(1)


proposal = next(r for r in rows() if r.get("tool") == "rdgen_propose" and not r["error"])
assert proposal["change_ids"] == ["s4.1", "meta.title"]
assert any(r.get("proposal_ids") == proposal["change_ids"] and r["server_pid"] == proposal["server_pid"]
           for r in rows()), "the card did not receive both proposals"
press("12-card", "предложения")
primary("13-review")
primary("14-reject-title", adjacent=True)
assert source.read_bytes() == original.read_bytes()
press("14-reviewed", "выпуск")
press("15-changes", "черновик")
primary("15-preview")
confirm("save")
assert "указать редакцию каждого документа." in source.read_text()
assert "title: Проверка комплекта документации" in source.read_text()
assert not list((workspace / "out").rglob("*.docx"))
press("17-saved", "проверить", last=True)
primary("19-release")
confirm("release")
capture("21-completed")
assert len((proof / "provider.jsonl").read_text().splitlines()) == json.loads(
    (proof / "result.json").read_text())["provider_calls_before"]
manifests = list((workspace / "out").rglob("manifest.json"))
assert len(manifests) == 1
manifest = json.loads(manifests[0].read_text())
output = proof / "ST-001"
output.mkdir()
(output / "manifest.json").write_bytes(manifests[0].read_bytes())
for kind in ["md", "docx"]:
    item = manifest["files"][kind]
    path = (workspace / item["path"]).resolve()
    assert path.is_relative_to(workspace / "out")
    assert hashlib.sha256(path.read_bytes()).hexdigest() == item["sha256"]
    (output / path.name).write_bytes(path.read_bytes())
    if kind == "docx":
        with ZipFile(path) as archive:
            assert "комплектность" in archive.read("word/document.xml").decode()
    else:
        assert "указать редакцию каждого документа." in path.read_text()
(proof / "publication.json").write_text(json.dumps({
    "accepted": ["s4.1"], "rejected": ["meta.title"], "draft": True, "release": True,
    "provider_calls_added": 0, "manifest": str(manifests[0].relative_to(workspace)), "files": manifest["files"],
}, indent=2))
