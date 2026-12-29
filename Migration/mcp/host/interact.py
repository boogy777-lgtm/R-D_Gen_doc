"""Drive the native application through X11. Verify every transition on the stdio wire."""
import csv
import io
import json
import os
import subprocess
import sys
import time
from pathlib import Path

proof = Path(sys.argv[1])


def rows(name):
    return [json.loads(line) for line in (proof / name).read_text().splitlines()]


def reads():
    return [r for r in rows("stdio.jsonl") if r.get("tool") == "rdgen_view" and not r["error"]]


def locate(path, keyword):
    for scale in [2, 1]:
        pixels = subprocess.check_output(["convert", str(path), "-colorspace", "gray", "-resize", f"{100 * scale}%", "png:-"])
        output = subprocess.check_output(
            ["tesseract", "stdin", "stdout", "-l", "rus+eng", "--psm", "11", "tsv"], input=pixels
        )
        words = csv.DictReader(io.StringIO(output.decode()), delimiter="\t", quoting=csv.QUOTE_NONE)
        hits = [((int(r["left"]) + int(r["width"]) // 2) // scale,
                 (int(r["top"]) + int(r["height"]) // 2) // scale)
                for r in words if keyword in (r["text"] or "").lower()]
        if hits:
            return min(hits)
    raise RuntimeError(f"No {keyword} in {path.name}")


def click(x, y):
    subprocess.run(["xdotool", "mousemove", str(x), str(y), "sleep", "0.15", "click", "1"], check=True, timeout=5)


def repaint_panel():
    # Xvfb can keep the Desktop chrome but lose the entire embedded surface.
    # Briefly resize the same top-level window to request a fresh CEF frame.
    # No click, tool call, document reload or change to the final geometry.
    wins = subprocess.check_output(["xdotool", "search", "--onlyvisible", "--maxdepth", "1",
                                    "--name", ".*"], text=True, timeout=5)
    for win in wins.splitlines():
        bounds = subprocess.check_output(["xdotool", "getwindowgeometry", "--shell", win], text=True, timeout=5)
        geometry = dict(line.split("=", 1) for line in bounds.splitlines())
        w, h = int(geometry["WIDTH"]), int(geometry["HEIGHT"])
        if w < 1200 or h < 700 or (w, h) == (1600, 1080):  # exclude the Xvfb root
            continue
        print(f"Blank side panel, requesting Desktop repaint ({w}x{h})", flush=True)
        subprocess.run(["xdotool", "windowsize", win, str(w - 2), str(h), "sleep", "0.3",
                        "windowsize", win, str(w), str(h)], check=True, timeout=5)
        return
    raise RuntimeError("No visible Desktop window on the private display")


def rendered(section):
    # The stdio response can precede the browser repaint. While work() owns
    # the editor, clicks are inert. In the publication fixture only 4.1 has
    # an inline suggestion. Check its panel colour in either application theme.
    if os.getenv("RDGEN_PUBLISH_TEST") != "1":
        return
    path = proof / "transition.png"
    for attempt in range(25):
        subprocess.run(["import", "-window", "root", str(path)], check=True)
        raw = subprocess.check_output(["convert", str(path), "-crop", "520x480+890+436", "+repage",
                                       "-depth", "8", "rgb:-"])
        visible = any(raw.count(bytes.fromhex(tint)) > 5000 for tint in ("e8f7ef", "16392f"))
        # A blank panel also lacks the suggestion. Require the editor itself
        # (the 1px textarea border in both themes) even when checking section 4.
        editor = raw.count(bytes.fromhex("6b7280")) > 500
        if editor and visible == (section == "4.1"):
            path.unlink()
            return
        if not editor and attempt in (2, 10, 18):
            repaint_panel()
        # Xvfb can retain the previous frame until Desktop sees pointer motion.
        # Hover over the known outline rows without replaying the click.
        x, y = (child, parent)[attempt % 2]
        subprocess.run(["xdotool", "mousemove", str(x), str(y)], check=True, timeout=5)
        time.sleep(0.2)
    raise RuntimeError(f"No rendered transition to {section}")


assert any(r.get("section") == "4.1" for r in reads())
assert all(not {"demo_rdgen_view", "demo_rdgen_documents", "demo_rdgen_preview", "demo_rdgen_submit"}.intersection(r["rdgen_tools"]) and not any(
    r[k] for k in ("has_body", "has_html", "has_uri", "has_meta")) for r in rows("provider.jsonl"))
baseline = len(rows("provider.jsonl"))
# The first inline viewport can be as short as 158 px. Ask Desktop to move
# the *same* app to its own panel before choosing anything in the outline.
click(*locate(proof / "01-open.png", "panel"))
time.sleep(3)
panel = proof / "01-panel.png"
subprocess.run(["import", "-window", "root", str(panel)], check=True)
parent = locate(panel, "норматив")
child = locate(panel, "сверка")
# A second 'Сверка' can be the heading. Select the child immediately below
# the first row if the small navigation label did not survive OCR.
if abs(child[0] - parent[0]) > 120 or child[1] <= parent[1]:
    child = (parent[0], parent[1] + 33)
targets = [("4", parent), ("4.1", child)]
rendered("4.1")
for index, (section, (x, y)) in enumerate(targets * 5):
    count = len(reads())
    click(x, y)
    for attempt in range(50):
        time.sleep(0.1)
        replies = reads()
        if len(replies) > count and replies[-1].get("section") == section:
            break
    else:
        subprocess.run(["import", "-window", "root", str(proof / "click-error.png")], check=True)
        raise RuntimeError(f"No confirmed click on {section} at {x},{y}")
    time.sleep(0.35)
    rendered(section)
    if index in (0, 9):
        subprocess.run(["import", "-window", "root", str(proof / f"{index+2:02}-section-{section}.png")], check=True)

assert len(rows("provider.jsonl")) == baseline, "navigation invoked provider"
(proof / "result.json").write_text(json.dumps({
    "renderer": "OpenCode Desktop", "provider": "loopback fixture", "navigation": 10,
    "provider_calls_before": baseline, "provider_calls_added": 0, "paid_model_tokens": None,
}, indent=2))
