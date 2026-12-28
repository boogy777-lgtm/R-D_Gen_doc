"""Drive the native application through X11. Verify every transition on the stdio wire."""
import csv
import io
import json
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
    output = subprocess.check_output(
        ["tesseract", str(path), "stdout", "-l", "rus+eng", "--psm", "11", "tsv"], text=True
    )
    words = csv.DictReader(io.StringIO(output), delimiter="\t", quoting=csv.QUOTE_NONE)
    hits = [(int(r["left"]) + int(r["width"]) // 2, int(r["top"]) + int(r["height"]) // 2)
            for r in words if keyword in (r["text"] or "").lower()]
    if not hits:
        raise RuntimeError(f"No {keyword} in {path.name}")
    return min(hits)


assert any(r.get("section") == "4.1" for r in reads())
assert all(not {"demo_rdgen_view", "demo_rdgen_documents", "demo_rdgen_preview", "demo_rdgen_submit"}.intersection(r["rdgen_tools"]) and not any(
    r[k] for k in ("has_body", "has_html", "has_uri", "has_meta")) for r in rows("provider.jsonl"))
baseline = len(rows("provider.jsonl"))
targets = [("4", locate(proof / "01-open.png", "норматив")), ("4.1", locate(proof / "01-open.png", "сверка"))]
for index, (section, (x, y)) in enumerate(targets * 5):
    count = len(reads())
    subprocess.run(["xdotool", "mousemove", "--sync", str(x), str(y), "click", "1"], check=True)
    for attempt in range(50):
        time.sleep(0.1)
        if len(reads()) > count and reads()[-1].get("section") == section:
            break
    else:
        raise RuntimeError(f"No confirmed click on {section}")
    time.sleep(0.35)
    if index in (0, 9):
        subprocess.run(["import", "-window", "root", str(proof / f"{index+2:02}-section-{section}.png")], check=True)

assert len(rows("provider.jsonl")) == baseline, "navigation invoked provider"
(proof / "result.json").write_text(json.dumps({
    "renderer": "OpenCode Desktop", "provider": "loopback fixture", "navigation": 10,
    "provider_calls_before": baseline, "provider_calls_added": 0, "paid_model_tokens": None,
}, indent=2))
