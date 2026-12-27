"""Run all eight synthetic comparisons. --render needs LibreOffice, PyMuPDF and ImageMagick."""
import argparse
import json
from pathlib import Path
import subprocess
import sys

SCENARIOS = ("minimal", "full", "empty", "appendices", "media", "history", "large", "resaved")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("corpus", type=Path)
    parser.add_argument("evidence", type=Path)
    parser.add_argument("--render", action="store_true")
    args = parser.parse_args()
    args.evidence.mkdir(parents=True, exist_ok=False)
    summary = {}
    for case in SCENARIOS:
        dest = args.evidence / case
        cmd = [sys.executable, Path(__file__).with_name("compare_pairs.py"), args.corpus / case, dest]
        subprocess.run(cmd + (["--render"] if args.render else []), check=True)
        results = json.loads((dest / "comparison.json").read_text(encoding="utf-8"))
        assert len(results) == 7
        for kind, item in results.items():
            pages = item["pages"]
            if args.render and not pages:
                raise RuntimeError(f"No rendered pages for {case}/{kind}")
            summary[f"{case}/{kind}"] = {
                "differences": item["different"],
                "pages": len(pages),
                "equal": sum(p.get("different_pixels") == 0 for p in pages),
                "unpaired": sum(bool(p.get("size_or_page_mismatch")) for p in pages),
            }
    (args.evidence / "summary.json").write_text(json.dumps(summary, indent=2), encoding="utf-8")


if __name__ == "__main__":
    main()
