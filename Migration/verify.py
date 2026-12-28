"""Run from a disposable checkout, with a .NET 10 SDK and Python 3.10+."""
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile
import xml.etree.ElementTree as ET
import zipfile

ROOT = Path(__file__).resolve().parents[1]
FIXTURES = ROOT / "Migration/fixtures"


def normalize(file):
    # The reference package has two relationship scopes. Preserve link identity
    # by numbering definitions in order, then replacing the matching references.
    with zipfile.ZipFile(file) as package:
        parts = {name: package.read(name) for name in package.namelist()}
    for rels, source in [("_rels/.rels", None), ("word/_rels/document.xml.rels", "word/document.xml")]:
        nodes = ET.fromstring(parts[rels])
        ids = [node.attrib["Id"] for node in nodes]
        if len(set(ids)) != len(ids):
            raise ValueError(f"duplicate relationship in {rels}")
        for index, key in enumerate(ids):
            for name in filter(None, [rels, source]):
                attribute = "Id" if name == rels else "r:id"
                parts[name] = parts[name].replace(
                    f'{attribute}="{key}"'.encode(), f'{attribute}="rel{index}"'.encode())
    return {name: hashlib.sha256(data).hexdigest() for name, data in parts.items()}


def check(a, b):
    for name in ("ST-001.md", "contract.json"):
        expected = (FIXTURES / "csharp" / name).read_text(encoding="utf-8")
        if name == "contract.json":
            # Keep the original M0 results and change only the expected parser output.
            # The ST fixture already has one appendix before the test adds the second.
            baseline = json.loads(expected)
            baseline["Reopened"] = json.loads(
                (FIXTURES / "csharp/reopened-fixed.json").read_text(encoding="utf-8"))
            expected = json.dumps(baseline, ensure_ascii=False, indent=2) + "\n"
        if not expected == (a / name).read_text(encoding="utf-8") == (b / name).read_text(encoding="utf-8"):
            raise ValueError(f"{name} differs from the C# baseline")
    one = normalize(a / "ST-001.docx")
    if one != normalize(b / "ST-001.docx"):
        raise ValueError("non-deterministic DOCX parts")
    print(json.dumps(one, sort_keys=True, indent=2))


def capture(directory):
    subprocess.run(["dotnet", "test", "AvaloniaApp.Tests", "--no-build",
                    "--filter", "FullyQualifiedName~MigrationReferenceTests"],
                   env={**os.environ, "RDGEN_CAPTURE": str(directory)}, cwd=ROOT, check=True)


if __name__ == "__main__":
    for line in (ROOT / "Migration/inputs.sha256").read_text(encoding="utf-8").splitlines():
        digest, name = line.split("  ", 1)
        if hashlib.sha256((ROOT / name).read_bytes()).hexdigest() != digest:
            raise ValueError(f"changed fixture or asset: {name}")
    subprocess.run(["dotnet", "build", "AvaloniaApp.slnx"], cwd=ROOT, check=True)
    target = ROOT / "AvaloniaApp.Tests/bin/Debug/net10.0/docs/_шаблоны/T_Стандарт.md"
    target.parent.mkdir(parents=True, exist_ok=True)
    with target.open("xb") as file:
        file.write((FIXTURES / target.name).read_bytes())
    try:
        with tempfile.TemporaryDirectory() as work:
            first, second = Path(work) / "first", Path(work) / "second"
            capture(first)
            capture(second)
            check(first, second)
    finally:
        target.unlink()
