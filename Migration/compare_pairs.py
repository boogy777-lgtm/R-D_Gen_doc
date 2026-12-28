"""Audit synthetic RDGEN_PAIRS. Optional page comparison needs LibreOffice, PyMuPDF and ImageMagick."""
import argparse
import difflib
import hashlib
import json
from pathlib import Path
import shutil
import subprocess
import tempfile
import xml.etree.ElementTree as ET
import zipfile

W = "{http://schemas.openxmlformats.org/wordprocessingml/2006/main}"
KINDS = ("Code", "Policy", "BP", "ST", "PM", "WM", "Basis")


def fingerprint(data):
    return hashlib.sha256(data).hexdigest()


def part(root):
    def texts(tag):
        return ["".join(el.itertext()) for el in root.iter(W + tag)]

    def paragraphs(el):
        return ["".join(t.text or "" for t in p.iter(W + "t")) for p in el.iter(W + "p")]

    return {
        "paragraphs": paragraphs(root),
        "paragraph_styles": [el.get(W + "val") for el in root.iter(W + "pStyle")],
        "tables": [[[([el.get(W + "val") for el in cell.iter(W + "gridSpan")],
                      [el.get(W + "val", "continue") for el in cell.iter(W + "vMerge")],
                      paragraphs(cell)) for cell in row.findall(W + "tc")]
                    for row in table.findall(W + "tr")] for table in root.iter(W + "tbl")],
        "page_breaks": [i for i, p in enumerate(root.iter(W + "p"))
                        for br in p.iter(W + "br") if br.get(W + "type") == "page"],
        "drawings": len(list(root.iter(W + "drawing"))),
        "links": len(list(root.iter(W + "hyperlink"))),
        "fields": texts("instrText"),
        "numbered_paragraphs": len(list(root.iter(W + "numPr"))),
        "geometry": [dict(tag=el.tag[len(W):], **{k.removeprefix(W): v for k, v in el.attrib.items()})
                     for el in root.iter() if el.tag in (W + "pgSz", W + "pgMar")],
    }


def audit(file):
    with zipfile.ZipFile(file) as package:
        parts = sorted(package.namelist())
        assert len(set(parts)) == len(parts)
        styles = ET.fromstring(package.read("word/styles.xml"))
        out = {
            "parts": parts,
            "style_ids": sorted(el.get(W + "styleId") for el in styles.iter(W + "style")),
            "styles": {el.get(W + "styleId"): fingerprint(ET.canonicalize(ET.tostring(el)).encode()) for el in styles.iter(W + "style")},
            "media": {k: fingerprint(package.read(k)) for k in parts if k.startswith("word/media/")},
            "document": part(ET.fromstring(package.read("word/document.xml"))),
            "markdown_sha256": fingerprint(file.with_suffix(".md").read_bytes()),
        }
        for kind in ("header", "footer"):
            out[kind] = [part(ET.fromstring(package.read(p))) for p in parts
                         if p.startswith("word/" + kind) and p.endswith(".xml")]
        return out


def render(pairs, output):
    import fitz

    compare = ["magick", "compare"] if shutil.which("magick") else ["compare"]

    with tempfile.TemporaryDirectory() as work:
        for name in ("csharp", "rust"):
            dest = output / name
            dest.mkdir()
            sources = [pairs / name / f"{kind}-009.docx" for kind in KINDS]
            subprocess.run(["soffice", "-env:UserInstallation=" + Path(work).resolve().as_uri(),
                            "--headless", "--convert-to", "pdf", "--outdir", dest, *sources],
                           check=True, timeout=180)
        for kind in KINDS:
            docs = [fitz.open(output / name / f"{kind}-009.pdf") for name in ("csharp", "rust")]
            for index in range(max(map(len, docs))):
                prefix = f"{kind}-{index + 1:02d}"
                images = []
                for i, doc in enumerate(docs):
                    if index < len(doc):
                        pix = doc[index].get_pixmap(dpi=96, alpha=False)
                        path = Path(work) / f"{i}.png"
                        pix.save(str(path))
                        images.append((path, pix.width, pix.height))
                if len(images) < 2 or images[0][1:] != images[1][1:]:
                    yield kind, {"page": index + 1, "size_or_page_mismatch": True}
                    continue
                dest = output / f"{prefix}-diff.png"
                # Absolute error counts pixels, not bytes or changed glyphs. No tolerances.
                result = subprocess.run([*compare, "-metric", "AE", "-fuzz", "0%",
                                         images[0][0], images[1][0], dest], capture_output=True, text=True)
                if result.returncode not in (0, 1):
                    raise RuntimeError(result.stderr)
                changed = int(float(result.stderr.split()[0]))
                yield kind, {"page": index + 1, "different_pixels": changed,
                             "pixels": images[0][1] * images[0][2], "map": dest.name}
            for doc in docs:
                doc.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("pairs", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--render", action="store_true")
    args = parser.parse_args()
    args.output.mkdir()
    report = {}
    for kind in KINDS:
        a, b = [audit(args.pairs / name / f"{kind}-009.docx") for name in ("csharp", "rust")]
        different = [key for key in a if key != "document" and a[key] != b[key]]
        x, y = a["document"], b["document"]
        different += ["document." + key for key in x if x[key] != y[key]]
        report[kind] = {"csharp": a, "rust": b, "different": different, "pages": [],
                        "paragraph_diff": list(difflib.unified_diff(x["paragraphs"], y["paragraphs"],
                                                                  "C#", "Rust", lineterm=""))}
        print(kind, len(x["paragraphs"]), len(y["paragraphs"]), different)
    if args.render:
        for kind, data in render(args.pairs, args.output):
            report[kind]["pages"].append(data)
    (args.output / "comparison.json").write_text(json.dumps(report, indent=2, ensure_ascii=False), encoding="utf-8")


if __name__ == "__main__":
    main()
