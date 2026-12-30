"""Connect an unmodified Windows release to OpenCode in a clean project."""
import os
from pathlib import Path
import re
import secrets
import subprocess as sp
import sys
import tempfile
import time
import zipfile

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "pilot"))
from windows import MCP_CLIENT, check_disconnected, digest, editor


def connected(cli, project, profile):
    env = dict(os.environ, OPENCODE_DISABLE_AUTOUPDATE="true", OPENCODE_DISABLE_MODELS_FETCH="true",
               OPENCODE_DISABLE_FILEWATCHER="true", OPENCODE_TEST_HOME=str(profile),
               OPENCODE_SERVER_PASSWORD=secrets.token_urlsafe(24), OPENCODE_DB=str(profile / "test.db"))
    for kind in ("CONFIG", "CACHE", "DATA", "STATE"):
        env[f"XDG_{kind}_HOME"] = str(profile / kind)
    # Keep one host alive while the asynchronous stdio handshake completes.
    host = sp.Popen([cli, "serve", "--hostname", "127.0.0.1", "--port", "4148"],
                    cwd=project, env=env, stdin=sp.DEVNULL)
    try:
        deadline = time.monotonic() + 60
        while time.monotonic() < deadline:
            time.sleep(1)
            if host.poll() is not None:
                raise RuntimeError(f"OpenCode closed with {host.returncode}")
            status = sp.run([cli, "mcp", "list", "--server", "http://127.0.0.1:4148"],
                            cwd=project, env=env, capture_output=True, timeout=30)
            if status.returncode == 0 and re.search(rb"(?m)\bgendoc[ \t]+connected[ \t]*\r?$", status.stdout):
                print("OpenCode: gendoc connected using the packaged opencode.json")
                return
        raise RuntimeError(f"OpenCode did not connect: {status.stdout!r} {status.stderr!r}")
    finally:
        if host.poll() is None:
            sp.run(["taskkill.exe", "/T", "/F", "/PID", str(host.pid)], check=True, timeout=15)
        host.wait(timeout=10)


def check(kit, cli):
    with tempfile.TemporaryDirectory() as test:
        root = Path(test).resolve(strict=True)
        project = root / "Проект GenDoc"
        profile = root / "profile"
        profile.mkdir()
        with zipfile.ZipFile(kit / "GenDoc-win-x64.zip") as archive:
            archive.extractall(project)
        for name in ("GenDoc.exe", MCP_CLIENT, "opencode.json"):
            assert digest(kit / name) == digest(project / name)
        check_disconnected(project / MCP_CLIENT, project)
        with editor(project / "GenDoc.exe", project):
            connected(cli, project, profile)
        check_disconnected(project / MCP_CLIENT, project)
        assert digest(kit / "opencode.json") == digest(project / "opencode.json")


if __name__ == "__main__":
    if not __debug__ or os.name != "nt" or os.environ.get("GITHUB_ACTIONS") != "true":
        raise SystemExit("Run in the dedicated Windows CI session.")
    check(*(Path(arg).resolve(strict=True) for arg in sys.argv[1:]))
