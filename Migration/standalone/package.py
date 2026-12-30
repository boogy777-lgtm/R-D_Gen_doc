"""Package the verified editor, thin client and portable OpenCode project."""
import json
import os
from pathlib import Path
import shutil
import subprocess as sp
import sys
import tempfile
import zipfile

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "Migration/pilot"))
from notices import notices
from windows import MCP_CLIENT, digest, runtime_env


def build(binary, proof, dest):
    version = os.environ["RDGEN_PILOT_VERSION"]
    reports = json.loads((proof / "standalone.json").read_bytes())
    native = json.loads((proof / "native.json").read_bytes())
    assert set(reports) == {"GenDoc.exe", MCP_CLIENT}
    assert set(native["approvalExecutables"]) == {"cancel", "save", "release"}
    assert set(native["approvalExecutables"].values()) == {"GenDoc.exe"}
    assert native["disconnected"]
    assert native["cancel"]["state"] == "rejected"
    assert native["save"]["state"] == native["release"]["state"] == "completed"
    dest.mkdir()
    for name, result in reports.items():
        exe = dest / name
        shutil.copyfile(binary / name, exe)
        assert digest(exe) == result["sha256"]
    client = dest / MCP_CLIENT
    assert sp.check_output([client, "--version"], env=runtime_env(), text=True).strip() == f"GenDoc_CLI {version}"
    for name in ("README.md", "opencode.json"):
        shutil.copyfile(Path(__file__).with_name(name), dest / name)
    config = json.loads((dest / "opencode.json").read_bytes())
    assert config["mcp"]["servers"]["gendoc"]["command"] == ["./" + MCP_CLIENT, "--workspace", "."]
    with tempfile.TemporaryDirectory() as tmp:
        licenses = Path(tmp) / "licenses"
        notices(ROOT, "x86_64-pc-windows-msvc", licenses)
        texts = (licenses / "THIRD-PARTY-NOTICES.txt").read_text(encoding="utf-8")
        ui = (ROOT / "rust/crates/rdgen-mcp/ui/editor.html").read_text(encoding="utf-8")
        _, sep, web = ui.rpartition("<!-- Bundled dependencies")
        assert sep and web.rstrip().endswith("-->")
        (dest / "THIRD-PARTY-NOTICES.txt").write_text(texts + web.rstrip()[:-3] + "\n", encoding="utf-8", newline="\n")
    files = sorted(dest.iterdir())
    with zipfile.ZipFile(dest / "GenDoc-win-x64.zip", "x", zipfile.ZIP_DEFLATED) as archive:
        for path in files:
            archive.write(path, path.name)
    sums = "".join(f"{digest(p)}  {p.name}\n" for p in sorted(dest.iterdir()))
    (dest / "SHA256SUMS.txt").write_text(sums, encoding="utf-8", newline="\n")
    print(sums)


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("Assertions required")
    build(*(Path(p).resolve() for p in sys.argv[1:]))
