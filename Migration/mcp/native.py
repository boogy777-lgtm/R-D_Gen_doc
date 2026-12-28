"""Drive only the synthetic CI workspace and its own native confirmation windows."""
import ctypes
from ctypes import wintypes as w
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess as sp
import sys
import tempfile
import time

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "pilot"))
from windows import runtime_env, verify_workspace, executable_imports


class Server:
    def __init__(self, binary, workspace):
        self.proc = sp.Popen([binary, "--workspace", workspace], cwd=binary.parent, env=runtime_env(),
                             stdin=sp.PIPE, stdout=sp.PIPE, encoding="utf-8")
        self.sequence = 0
        self.rpc("initialize", {
            "protocolVersion": "2025-11-25",
            "capabilities": {"extensions": {"io.modelcontextprotocol/ui": {
                "mimeTypes": ["text/html;profile=mcp-app"]}}},
            "clientInfo": {"name": "rdgen-windows-test", "version": "1"}})
        self.rpc("notifications/initialized", {}, notify=True)

    def rpc(self, method, params, notify=False):
        self.sequence += 1
        data = {"jsonrpc": "2.0", "method": method, "params": params}
        if not notify:
            data["id"] = self.sequence
        print(json.dumps(data), file=self.proc.stdin, flush=True)
        if not notify:
            reply = json.loads(self.proc.stdout.readline())
            assert reply["id"] == self.sequence and "result" in reply, reply
            return reply["result"]

    def tool(self, tool, **params):
        reply = self.rpc("tools/call", {"name": "rdgen_" + tool, "arguments": params})
        assert not reply.get("isError"), reply
        return reply.get("structuredContent") or json.loads(reply["content"][0]["text"])

    def embedded_ui(self):
        uri = "ui://rdgen/editor"
        resource = self.rpc("resources/read", {"uri": uri})["contents"][0]
        assert resource["uri"] == uri and resource["mimeType"] == "text/html;profile=mcp-app"
        csp = resource["_meta"]["ui"]["csp"]
        assert not csp["resourceDomains"] and not csp["connectDomains"]
        html = resource["text"].encode()
        assert html == (HERE.parents[1] / "rust/crates/rdgen-mcp/ui/editor.html").read_bytes()
        return hashlib.sha256(html).hexdigest()

    def close(self):
        self.proc.stdin.close()
        try:
            self.proc.wait(timeout=10)
        except sp.TimeoutExpired:
            self.proc.kill()
            self.proc.wait()
            raise


def press(server, capture, accept, *, standalone):
    # The window must belong to this particular MCP child. Do not send global input.
    user = ctypes.WinDLL("user32", use_last_error=True)
    user.FindWindowW.argtypes = [w.LPCWSTR, w.LPCWSTR]
    user.FindWindowW.restype = w.HWND
    user.GetWindowThreadProcessId.argtypes = [w.HWND, ctypes.POINTER(w.DWORD)]
    user.GetClientRect.argtypes = [w.HWND, ctypes.POINTER(w.RECT)]
    user.PostMessageW.argtypes = [w.HWND, w.UINT, w.WPARAM, w.LPARAM]
    pid = w.DWORD()
    for _ in range(120):
        handle = user.FindWindowW(None, "R-D Gen Doc · Подтверждение записи")
        if handle:
            break
        time.sleep(0.1)
    if not handle:
        raise RuntimeError(f"No native prompt. Status {server.tool('status', document='ST-001')}")
    user.GetWindowThreadProcessId(handle, ctypes.byref(pid))
    query = ("[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; "
             f"Get-CimInstance Win32_Process -Filter 'ProcessId={pid.value}' | "
             "Select-Object ParentProcessId,ExecutablePath,CommandLine | ConvertTo-Json -Compress")
    child = json.loads(sp.check_output(["powershell.exe", "-NoProfile", "-NonInteractive", "-Command", query],
                                       timeout=20))
    assert child["ParentProcessId"] == server.proc.pid
    assert child["CommandLine"].split()[-1].strip('"') == "--confirm-mcp"
    if standalone:
        assert Path(child["ExecutablePath"]).samefile(server.proc.args[0])
    time.sleep(0.6)
    sp.run(["powershell.exe", "-NoProfile", "-NonInteractive", "-File", HERE.parent / "pilot/capture.ps1",
            str(handle), str(pid.value), capture], check=True, timeout=30)
    bounds = w.RECT()
    assert user.GetClientRect(handle, ctypes.byref(bounds))
    scale = bounds.right / 810
    x = round(scale * (176 if accept else 53))
    y = bounds.bottom - round(36 * scale)
    for msg, buttons in [(0x0200, 0), (0x0201, 1), (0x0202, 0)]:
        owner = w.DWORD()
        user.GetWindowThreadProcessId(handle, ctypes.byref(owner))
        assert owner.value == pid.value
        assert user.PostMessageW(handle, msg, buttons, x | (y << 16))
        time.sleep(0.1)
    return Path(child["ExecutablePath"]).name


def exercise(root, output, work, *, standalone=False):
    server = root / "rdgen-mcp.exe"
    reports = {"imports": executable_imports(server), "approvalExecutables": {}}
    if standalone:
        assert not work.exists()
        sp.run([server, "--init", "--workspace", work], cwd=root, env=runtime_env(), check=True, timeout=60)
        reports["before"] = verify_workspace(work)
    else:
        sp.run([root / "rdgen.exe", "init", "--workspace", work, "--json"], env=runtime_env(), check=True)
    source = work / "docs/ST-001.md"
    shutil.copyfile(HERE / source.name, source)
    initial = source.read_bytes()
    mcp = Server(server, work)
    try:
        reports["embeddedUiSha256"] = mcp.embedded_ui()
        for mode, consent in [("save", False), ("save", True), ("release", True)]:
            session = mcp.tool("open", document="ST-001", section="4.1")["session"]
            changes = [{"id": "s4.1", "value": "Проверить шифр по ведомости."}] if mode == "save" else []
            params = dict(session=session, mode=mode, changes=changes)
            dry = mcp.tool("preview", **params)
            assert dry["state"] == "dry_run"
            params["request_id"] = dry["request_id"]
            pending = mcp.tool("submit", **params)
            assert pending["state"] == "pending"
            name = mode if consent else "cancel"
            reports["approvalExecutables"][name] = press(mcp, output / f"{name}.png", consent,
                                                          standalone=standalone)
            for _ in range(100):
                job = mcp.tool("status", document="ST-001", request_id=dry["request_id"])
                if job["state"] != "pending":
                    break
                time.sleep(0.15)
            reports[name] = job
            if consent:
                assert job["state"] == "completed" and job["files"] == dry["files"], job
                for file in job["files"].values():
                    assert hashlib.sha256((work / file["path"]).read_bytes()).hexdigest() == file["sha256"]
                assert "Проверить шифр" in source.read_text(encoding="utf-8")
                assert mcp.tool("submit", **params)["files"] == job["files"]
            else:
                assert job["state"] == "rejected" and source.read_bytes() == initial, job
    finally:
        mcp.close()
    mcp = Server(server, work)
    try:
        assert mcp.tool("status", document="ST-001") == reports["release"]
        assert (work / reports["release"]["manifest"]).is_file()
        assert len(list((work / "out").iterdir())) == 1
    finally:
        mcp.close()
    reports["after"] = verify_workspace(work)
    # Retain only the synthetic release, never the temporary project or its databases.
    release = output / "ST-001"
    release.mkdir()
    # Windows TEMP can use an 8.3 alias. Compare canonical paths on both sides.
    expected = work.resolve(strict=True) / "out"
    assert expected.resolve(strict=True) == expected
    manifest = (work / reports["release"]["manifest"]).resolve(strict=True)
    assert manifest.parent.parent == expected and manifest.name == "manifest.json", manifest
    assert set(reports["release"]["files"]) == {"md", "docx"}
    for kind, file in reports["release"]["files"].items():
        path = (work / file["path"]).resolve(strict=True)
        assert path.parent == manifest.parent and path.name == f"ST-001.{kind}", path
        shutil.copyfile(path, release / path.name)
    shutil.copyfile(manifest, release / manifest.name)
    (output / "native.json").write_text(json.dumps(reports, indent=2, ensure_ascii=False), encoding="utf-8")


if __name__ == "__main__":
    if not __debug__ or os.name != "nt" or os.environ.get("GITHUB_ACTIONS") != "true":
        raise SystemExit("Run only in the dedicated Windows CI session.")
    dest = Path(sys.argv[2]).resolve()
    dest.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as test:
        exercise(Path(sys.argv[1]).resolve(), dest, Path(test).resolve(strict=True))
