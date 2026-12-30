"""Assemble and exercise an offline copy. No installation or global configuration."""
import hashlib
import json
from pathlib import Path
import shutil
import subprocess as sp
import sys
import tempfile

from native import HERE, Server, executable_imports, offline
from windows import EXES, check_disconnected, cli_command, editor, runtime_env, snapshot


def check(dest):
    with tempfile.TemporaryDirectory() as test:
        root = Path(test).resolve(strict=True) / "Проверка комплекта"
        shutil.copytree(dest, root)
        command = ["cmd.exe", "/d", "/c", "Prepare-Demo.cmd"]
        sp.run(command, cwd=root, check=True, timeout=60)
        demo = root / "Demo"
        work = demo / "Workspace"
        initial = snapshot(work)
        assert list(initial) == ["docs/ST-001.md"]
        offline(root / "rdgen-mcp.exe", work)
        check_disconnected(root / "rdgen.exe", work)
        assert snapshot(work) == initial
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
        with editor(root / "rdgen-desktop.exe", work, selected=True):
            client = Server(Path(ds["command"]), work)
            try:
                assert client.tool("open", document="ST-001", section="4.1")["document"] == "ST-001"
                client.embedded_ui()
                request = cli_command(root / "rdgen.exe", "inspect", "--input", "docs/ST-001.md",
                                      "--workspace", work, "--select", "meta.title")
                result = json.loads(sp.check_output(request, cwd=root, env=runtime_env(), timeout=20))
                assert result["ok"] and result["doc_id"] == "ST-001"
            finally:
                client.close()
        offline(root / "rdgen-mcp.exe", work)
        source.write_bytes(b"keep")
        assert sp.run(command, cwd=root, timeout=60).returncode == 2
        assert source.read_bytes() == b"keep"


def package(root, dest):
    dest.mkdir(parents=True, exist_ok=False)
    for name in EXES:
        executable_imports(root / name)
        shutil.copyfile(root / name, dest / name)
    for name in ("ST-001.md", "README.md", "hosts.md", "Prepare-Demo.cmd", "Start-Editor.cmd"):
        shutil.copyfile(HERE / name, dest / name)
    check(dest)
    sums = "".join(f"{hashlib.sha256(p.read_bytes()).hexdigest()}  {p.name}\n" for p in sorted(dest.iterdir()))
    (dest / "SHA256SUMS.txt").write_text(sums, encoding="utf-8", newline="\n")


if __name__ == "__main__":
    package(Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve())
