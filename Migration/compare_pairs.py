"""Audit one scenario against the pinned releases and reopen every exported document."""
import argparse
import hashlib
import json
from pathlib import Path
import subprocess
import tempfile
import xml.etree.ElementTree as ET
import zipfile

W = "{http://schemas.openxmlformats.org/wordprocessingml/2006/main}"
R = "{http://schemas.openxmlformats.org/officeDocument/2006/relationships}"
KINDS = ("Code", "Policy", "BP", "ST", "PM", "WM", "Basis")
STAGES = ("rust", "reopened")


def fingerprint(data):
    return hashlib.sha256(data).hexdigest()


def audit(file):
    with zipfile.ZipFile(file) as package:
        parts = {name: package.read(name) for name in package.namelist()}
        if len(parts) != len(package.namelist()):
            raise ValueError(f"{file}: duplicate package member")
    xml = {k: ET.fromstring(v) for k, v in parts.items() if k.endswith((".xml", ".rels"))}
    for entry in xml["[Content_Types].xml"]:
        if "PartName" in entry.attrib and entry.attrib["PartName"].lstrip("/") not in parts:
            raise ValueError(f"{file}: missing part {entry.attrib}")
    doc = xml["word/document.xml"]
    if doc.find(W + "body") is None or doc.find(f".//{W}sectPr/{W}pgSz") is None:
        raise ValueError(f"{file}: missing document body or page size")
    header = "".join(xml["word/header1.xml"].itertext())
    if file.stem not in header:
        raise ValueError(f"{file}: header lacks document identifier")
    for scope, prefix in [("_rels/.rels", ""), ("word/_rels/document.xml.rels", "word/")]:
        ids = set()
        for rel in xml[scope]:
            key, target = rel.attrib["Id"], rel.attrib["Target"]
            if key in ids or (rel.get("TargetMode") != "External" and prefix + target not in parts):
                raise ValueError(f"{file}: invalid relationship in {scope}: {rel.attrib}")
            ids.add(key)
    for node in doc.iter():
        for key, value in node.attrib.items():
            if key.startswith(R) and value not in ids:
                raise ValueError(f"{file}: unresolved relationship {value}")
    return parts


def manifest(file, parts):
    """Fingerprint Markdown and each unpacked part independently of the ZIP writer.

    The PM process diagram uses system fonts. Pin its PNG size and compare all
    its bytes within each run. Supplied images are pinned byte for byte.
    """
    hashes = {name: fingerprint(data) for name, data in parts.items()}
    hashes[file.with_suffix(".md").name] = fingerprint(file.with_suffix(".md").read_bytes())
    if file.stem == "PM-009":
        diagram = "word/media/rIdImage2.png" if file.parents[1].name == "media" else "word/media/rIdImage1.png"
        if diagram in parts:
            image = parts[diagram]
            if not image.startswith(b"\x89PNG\r\n\x1a\n") or len(image) < 100:
                raise ValueError(f"{file}: invalid process diagram")
            hashes[diagram] = fingerprint(image[:24])
    return "".join(f"{digest}  {name}\n" for name, digest in sorted(hashes.items())).encode()


def render(pairs, output):
    import fitz

    with tempfile.TemporaryDirectory() as work:
        for stage in STAGES:
            dest = output / stage
            dest.mkdir()
            sources = [pairs / stage / f"{kind}-009.docx" for kind in KINDS]
            subprocess.run(["soffice", "-env:UserInstallation=" + Path(work).resolve().as_uri(),
                            "--headless", "--convert-to", "pdf", "--outdir", dest, *sources],
                           check=True, timeout=180)
        for kind in KINDS:
            a, b = [output / stage / f"{kind}-009.pdf" for stage in STAGES]
            with fitz.open(a) as first, fitz.open(b) as second:
                if not len(first) or len(first) != len(second):
                    raise ValueError(f"{a}: missing or changed page count")
                for index, (left, right) in enumerate(zip(first, second)):
                    x, y = [page.get_pixmap(dpi=96, alpha=False) for page in (left, right)]
                    if x.irect != y.irect or x.samples != y.samples:
                        x.save(str(output / f"{kind}-{index + 1}-before.png"))
                        y.save(str(output / f"{kind}-{index + 1}-after.png"))
                        raise ValueError(f"{a}: page {index + 1} differs after reopening")
                yield kind, len(first)


def compare(pairs, output, render_pages):
    output.mkdir()
    baseline = {}
    for line in Path(__file__).with_name("outputs.sha256").read_text(encoding="utf-8").splitlines():
        digest, name = line.split("  ", 1)
        baseline[name] = digest
    report = {}
    for kind in KINDS:
        a, b = [pairs / stage / f"{kind}-009.docx" for stage in STAGES]
        before, after = audit(a), audit(b)
        if before != after or a.with_suffix(".md").read_bytes() != b.with_suffix(".md").read_bytes():
            raise ValueError(f"{a}: Markdown or DOCX parts changed after reopening")
        checksum = manifest(a, before)
        name = f"{a.stem}.sha256"
        (output / name).write_bytes(checksum)
        if fingerprint(checksum) != baseline[f"{pairs.name}/{name}"]:
            raise ValueError(f"{a}: differs from verified release, inspect {output / name}")
        report[kind] = {"parts": len(before), "sha256": fingerprint(checksum)}
    if render_pages:
        for kind, pages in render(pairs, output):
            report[kind]["pages"] = pages
    return report


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("pairs", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--render", action="store_true")
    args = parser.parse_args()
    print(json.dumps(compare(args.pairs, args.output, args.render), indent=2))
