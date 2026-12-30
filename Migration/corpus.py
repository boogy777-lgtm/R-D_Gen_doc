"""Check 56 release/reopen pairs. --render needs LibreOffice and PyMuPDF."""
import argparse
import json
from pathlib import Path

from compare_pairs import compare

SCENARIOS = ("minimal", "full", "empty", "appendices", "media", "history", "large", "resaved")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("corpus", type=Path)
    parser.add_argument("evidence", type=Path)
    parser.add_argument("--render", action="store_true")
    args = parser.parse_args()
    args.evidence.mkdir(parents=True)
    summary = {}
    for case in SCENARIOS:
        results = compare(args.corpus / case, args.evidence / case, args.render)
        summary.update({f"{case}/{kind}": item for kind, item in results.items()})
    if len(summary) != 56:
        raise ValueError("Incomplete corpus")
    (args.evidence / "summary.json").write_text(json.dumps(summary, indent=2), encoding="utf-8")
    print(f"{len(summary)} pairs match the baseline before and after reopening")
    if args.render:
        print(sum(item["pages"] for item in summary.values()), "pages with identical rendering")


if __name__ == "__main__":
    main()
