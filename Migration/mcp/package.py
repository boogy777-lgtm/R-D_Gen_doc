"""Assemble and exercise an offline copy. No installation or global configuration."""
import hashlib
import json
from pathlib import Path
import shutil
import subprocess as sp
import sys
import tempfile

from native import HERE, Server, executable_imports, verify_workspace


def check(dest):
    with tempfile.TemporaryDirectory() as test:
        root = Path(test).resolve(strict=True) / "Проверка комплекта"
        shutil.copytree(dest, root)
        command = ["cmd.exe", "/d", "/c", "Prepare-Demo.cmd"]
        sp.run(command, cwd=root, check=True, timeout=60)
        demo = root / "Demo"
        work = demo / "Workspace"
        verify_workspace(work)
        source = work / "docs/ST-001.md"
        assert source.read_bytes() == (HERE / source.name).read_bytes()
        oc = json.loads((demo / "opencode.json").read_text(encoding="utf-8"))
        ds = json.loads((demo / "dsh-client.json").read_text(encoding="utf-8"))
        cfg = oc["mcp"]["servers"]["demo"]
        assert oc["experimental"]["mcp_apps"] and cfg["protocol"] == "legacy" and not cfg["codemode"]
        assert [ds["command"], *ds["args"]] == cfg["command"]
        exe, flag, workspace = cfg["command"]
        assert flag == "--workspace" and Path(exe).is_absolute() and Path(workspace).is_absolute()
        assert Path(exe).samefile(root / "rdgen-mcp.exe") and Path(workspace).samefile(work)
        client = Server(Path(ds["command"]), work)
        try:
            assert client.tool("open", document="ST-001", section="4.1")["document"] == "ST-001"
            resource = client.rpc("resources/read", {"uri": "ui://rdgen/editor"})["contents"][0]
            assert resource["mimeType"] == "text/html;profile=mcp-app"
            assert resource["text"].encode() == (HERE.parents[1] / "rust/crates/rdgen-mcp/ui/editor.html").read_bytes()
        finally:
            client.close()
        source.write_bytes(b"keep")
        assert sp.run(command, cwd=root, timeout=60).returncode == 2
        assert source.read_bytes() == b"keep"


def package(root, dest):
    dest.mkdir(parents=True, exist_ok=False)
    for name in ("rdgen.exe", "rdgen-mcp.exe", "rdgen-desktop.exe"):
        executable_imports(root / name)
        shutil.copyfile(root / name, dest / name)
    for name in ("ST-001.md", "README.md", "hosts.md", "Prepare-Demo.cmd"):
        shutil.copyfile(HERE / name, dest / name)
    check(dest)
    sums = "".join(f"{hashlib.sha256(p.read_bytes()).hexdigest()}  {p.name}\n" for p in sorted(dest.iterdir()))
    (dest / "SHA256SUMS.txt").write_text(sums, encoding="utf-8", newline="\n")


if __name__ == "__main__":
    package(Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve())
