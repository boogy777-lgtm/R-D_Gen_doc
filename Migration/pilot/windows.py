"""Windows-only release probes. No dependency on Python on the target machine."""
import hashlib
import sqlite3
from contextlib import closing, contextmanager
import ctypes
from ctypes import wintypes
import json
import os
from pathlib import Path
import re
import shutil
import struct
import subprocess
import time

APP_ID = "RDGenDoc.RustPilot.x64"
SETUP = "rdgen-pilot-win-x64-setup.exe"
MCP_CLIENT = "GenDoc_CLI.exe"
EXES = ("rdgen.exe", "GenDoc.exe", MCP_CLIENT)


def executable_imports(executable: Path):
    # The COFF machine field is independent of dumpbin's localized display.
    with executable.open("rb") as binary:
        if binary.read(2) != b"MZ":
            raise ValueError(f"{executable.name}: DOS header missing")
        binary.seek(0x3C)
        binary.seek(struct.unpack("<I", binary.read(4))[0])
        if binary.read(6) != b"PE\0\0\x64\x86":
            raise ValueError(f"{executable.name}: expected AMD64")
        # A native PE32+ image has no managed runtime header (directory 14).
        binary.seek(18, os.SEEK_CUR)
        header = binary.read(232)
        if len(header) != 232 or header[:2] != b"\x0b\x02" or any(header[224:232]):
            raise ValueError(f"{executable.name}: expected a native PE32+ image")
    dumpbin = shutil.which("dumpbin.exe")
    if not dumpbin:
        locator = Path(os.environ["ProgramFiles(x86)"]) / "Microsoft Visual Studio/Installer/vswhere.exe"
        matches = subprocess.check_output([
            locator, "-latest", "-products", "*", "-utf8",
            "-requires", "Microsoft.VisualStudio.Component.VC.Tools.x86.x64", "-find",
            r"VC\Tools\MSVC\**\bin\Hostx64\x64\dumpbin.exe",
        ]).decode("utf-8-sig").splitlines()
        if not matches:
            raise RuntimeError("Visual Studio AMD64 dumpbin.exe not found")
        dumpbin = matches[-1]
    result = subprocess.check_output([dumpbin, "/NOLOGO", "/DEPENDENTS", executable])
    libraries = sorted(set(m.decode("ascii").lower()
                           for m in re.findall(rb"(?im)^\s*([-_.a-z0-9]+\.dll)\s*$", result)))
    if not libraries:
        raise RuntimeError("Missing import table")
    system = Path(os.environ["SystemRoot"]) / "System32"
    forbidden = [name for name in libraries if
                 re.match(r"(node|python|winword|webview2|vcruntime|msvcp\d)", name)
                 or not (name.startswith(("api-ms-", "ext-ms-")) or (system / name).is_file())]
    if forbidden:
        raise RuntimeError(f"{executable.name}: non-system dependencies {forbidden}")
    return {"machine": "AMD64", "directImports": libraries}


def runtime_env():
    env = os.environ.copy()
    # Do not let build tools, Cargo shims or another rdgen resolve via PATH.
    if os.name == "nt":
        system_root = os.environ["SystemRoot"]
        env["PATH"] = system_root + r"\System32;" + system_root
    env["RUNE_CPU_FIRST"] = "only"
    for name in list(env):
        if name.startswith("RDGEN_"):
            del env[name]
    return env


def verify_workspace(work):
    results = {}
    for name in ("template.db", ".rdgen-state/recovery.db"):
        with closing(sqlite3.connect((work / name).as_uri() + "?mode=ro", uri=True)) as db:
            if db.execute("PRAGMA integrity_check").fetchall() != [("ok",)]:
                raise RuntimeError(f"Corrupt {name}")
            results[name] = "ok"
            if name == "template.db":
                tables = db.execute("SELECT COUNT(*) FROM sqlite_schema WHERE type='table' AND name NOT LIKE 'sqlite_%'").fetchone()[0]
                counts = [db.execute(f"SELECT COUNT(*) FROM {table}").fetchone()[0]
                          for table in ("doc_type_registry", "org_structure")]
                if tables != 8 or counts != [34, 45]:
                    raise RuntimeError(f"Unexpected workspace catalogues {tables}, {counts}")
                results["counts"] = counts
    for filename in ("documents.base", "_справочники/типы_документов.base", "_справочники/подразделения.base"):
        if not (work / "docs" / filename).is_file():
            raise RuntimeError(f"Missing {filename}")
    return results


def capture_window(handle, owner, destination):
    """Capture only the known window of this test process."""
    from PIL import ImageGrab

    user = ctypes.WinDLL("user32", use_last_error=True)
    user.GetWindowThreadProcessId.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.DWORD)]

    def check_owner():
        pid = wintypes.DWORD()
        if not handle or not user.GetWindowThreadProcessId(handle, ctypes.byref(pid)) or pid.value != owner:
            raise RuntimeError("Unexpected window owner during capture")

    for _ in range(5):
        check_owner()
        frame = ImageGrab.grab(window=handle)
        check_owner()
        if min(frame.size) >= 100 and frame.getcolors(15) is None:
            frame.save(destination, format="PNG")
            return
        time.sleep(0.25)
    raise RuntimeError("The Windows session returned a blank frame")


def cli_command(client, *args):
    prefix = ["--cli"] if client.name == MCP_CLIENT else []
    return [client, *prefix, *args, "--json"]


def check_disconnected(client, work):
    result = subprocess.run(cli_command(client, "schema", "--workspace", work), cwd=client.parent,
                            env=runtime_env(), capture_output=True, timeout=15)
    if result.returncode != 6 or json.loads(result.stdout)["errors"][0]["code"] != "APP_NOT_RUNNING":
        raise RuntimeError(f"CLI accepted a disconnected workspace: {result!r}")


def wait_client(client, work):
    deadline = time.monotonic() + 30
    while True:
        result = subprocess.run(cli_command(client, "schema", "--workspace", work), cwd=client.parent,
                                env=runtime_env(), capture_output=True, timeout=15)
        if result.returncode == 0 and json.loads(result.stdout)["ok"]:
            return
        if result.returncode != 6 or time.monotonic() >= deadline:
            raise RuntimeError(f"Editor did not accept CLI connections: {result!r}")
        time.sleep(0.1)


@contextmanager
def editor(binary: Path, work: Path, capture=None, *, selected=False):
    user = ctypes.WinDLL("user32", use_last_error=True)
    callback = ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
    user.EnumWindows.argtypes = [callback, wintypes.LPARAM]
    user.GetWindowThreadProcessId.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.DWORD)]
    user.GetWindowTextW.argtypes = [wintypes.HWND, wintypes.LPWSTR, ctypes.c_int]
    user.IsWindowVisible.argtypes = [wintypes.HWND]
    message = [wintypes.HWND, wintypes.UINT, wintypes.WPARAM, wintypes.LPARAM]
    user.PostMessageW.argtypes = message
    user.SendMessageTimeoutW.argtypes = message + [
        wintypes.UINT, wintypes.UINT, ctypes.POINTER(ctypes.c_size_t)
    ]
    user.SendMessageTimeoutW.restype = ctypes.c_ssize_t
    found = []
    observed = set()
    started = time.monotonic()
    args = [binary, "--workspace", work] if selected else [binary]
    process = subprocess.Popen(args, cwd=binary.parent if selected else work, env=runtime_env())

    def editor_visible(handle):
        pid = wintypes.DWORD()
        user.GetWindowThreadProcessId(handle, ctypes.byref(pid))
        if pid.value == process.pid and user.IsWindowVisible(handle):
            title = ctypes.create_unicode_buffer(512)
            user.GetWindowTextW(handle, title, len(title))
            observed.add(title.value)
            # Rune Event Target is a separate, sometimes visible helper.
            return title.value == "Генератор документации"
        return False

    @callback
    def visit(handle, _):
        if editor_visible(handle):
            found.append(handle)
            return False
        return True

    try:
        while process.poll() is None and time.monotonic() - started < 45:
            user.EnumWindows(visit, 0)
            if found:
                break
            time.sleep(0.05)
        if not found:
            raise RuntimeError(f"Native editor window not found: {observed}")
        elapsed = round(1000 * (time.monotonic() - started))
        for _ in range(2):
            time.sleep(0.25)
            if process.poll() is not None or not editor_visible(found[0]):
                raise RuntimeError("Editor window disappeared")
            response = ctypes.c_size_t()
            if not user.SendMessageTimeoutW(found[0], 0, 0, 0, 2, 10000, ctypes.byref(response)):
                raise RuntimeError("Editor did not respond to WM_NULL")
        ready = ("docs/documents.base", ".rdgen-state/recovery.db", "template.db",
                 "docs/_справочники/типы_документов.base", "docs/_справочники/подразделения.base")
        while not all((work / f).is_file() for f in ready) and time.monotonic() - started < 45:
            time.sleep(0.05)
        for name in ("rdgen.exe", MCP_CLIENT):
            client = binary.parent / name
            if client.is_file():
                wait_client(client, work)
                break
        workspace = verify_workspace(work)
        workspace["observedMs"] = round(1000 * (time.monotonic() - started))
        if capture is not None:
            capture_window(found[0], process.pid, capture)
        evidence = {"workspace": workspace, "windowHandleMs": elapsed, "observed": sorted(observed)}
        yield process, evidence
        if process.poll() is not None or not editor_visible(found[0]):
            raise RuntimeError("Editor exited before WM_CLOSE")
        if not user.PostMessageW(found[0], 0x0010, 0, 0) or process.wait(timeout=20):
            raise RuntimeError("Editor did not close normally")
        evidence["exitCode"] = process.returncode
    finally:
        if process.poll() is None:
            process.kill()
            process.wait()


def compiler():
    for key in ("ProgramFiles(x86)", "ProgramFiles"):
        iscc = Path(os.environ[key]) / "Inno Setup 6/ISCC.exe"
        if iscc.exists():
            return iscc
    if iscc := shutil.which("ISCC.exe"):
        return Path(iscc)
    raise RuntimeError("Install Inno Setup 6 with ISCC.exe before packaging")


def compile_setup(stage, version):
    # Pass version parameters through a local .iss rather than interpolating
    # paths or arbitrary text in Pascal code or a shell.
    directives = f'#define PilotVersion "{version}"\n#define PilotId "{APP_ID}"\n'
    template = Path(__file__).with_name("Pilot.iss").read_text(encoding="utf-8")
    (stage / "Pilot.iss").write_text(directives + template, encoding="utf-8-sig")
    subprocess.run([compiler(), "Pilot.iss"], check=True, cwd=stage, timeout=300)
    return stage / SETUP


def installed_version():
    import winreg
    key = rf"Software\Microsoft\Windows\CurrentVersion\Uninstall\{APP_ID}_is1"
    try:
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, key, 0, winreg.KEY_READ | winreg.KEY_WOW64_64KEY) as app:
            return winreg.QueryValueEx(app, "DisplayVersion")[0]
    except FileNotFoundError:
        return None


def await_uninstall_log(log: Path, timeout=30):
    """Inno's temporary worker can still own its log after the launcher exits."""
    closed = log.with_suffix(".closed.log")
    start = time.monotonic()
    while True:
        try:
            # A Windows handle without FILE_SHARE_DELETE prevents this rename.
            log.rename(closed)
            if closed.stat().st_size == 0:
                raise RuntimeError("Empty uninstall log")
            return round(1000 * (time.monotonic() - start))
        except PermissionError as exc:
            if getattr(exc, "winerror", None) not in (32, 33) or time.monotonic() - start >= timeout:
                raise
            time.sleep(0.1)


def digest(path):
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def snapshot(root):
    return {f.relative_to(root).as_posix(): digest(f) for f in root.rglob("*") if f.is_file()}


def preserved(work, before):
    after = snapshot(work)
    changed = [p for p, sha in before.items() if after.get(p) != sha]
    if changed:
        raise RuntimeError(f"Workspace files changed or lost: {changed}")


def install_cycle(stage, current, version, run_cli, verify):
    """Install, edit a seeded workspace, reinstall, replay and uninstall in isolation."""
    if installed_version() is not None:
        raise RuntimeError("Use a fresh Windows test account with no installed Rust pilot")
    home = stage / "Clean install"
    work = home / "Workspace"
    options = ["/VERYSILENT", "/NORESTART", "/SUPPRESSMSGBOXES"]

    def install(label):
        print(f"Checking installation ({label})")
        subprocess.run([current, *options, "/SP-", f"/DIR={home}", f"/LOG={stage / (label + '.log')}"],
                       check=True, timeout=180)
        recorded = json.loads((home / "pilot-version.json").read_bytes())["version"]
        if recorded != version or installed_version() != version:
            raise RuntimeError(f"{label} registration mismatch, expected {version}")
        verify(home)

    install("clean")
    if list(work.iterdir()):
        raise RuntimeError("First GUI launch must start with an empty workspace")
    check_disconnected(home / EXES[0], work)
    with editor(home / EXES[1], work) as (_, first):
        if len(list((work / "docs").rglob("*.md"))) != 110:
            raise RuntimeError("Missing or unexpected reference cards")
        cli = run_cli(home, work)
    check_disconnected(home / EXES[0], work)

    with closing(sqlite3.connect(work / "template.db")) as db:
        db.execute("UPDATE doc_type_registry SET label_ru='Мой стандарт' WHERE code='ST'")
        db.commit()
    docs = work / "docs"
    shutil.copyfile(next((home / "examples/documents").rglob("*.md")), docs / "KEEP.md")
    for item in ("documents.base", "_справочники/типы_документов/ST.md"):
        with (docs / item).open("a", encoding="utf-8") as f:
            f.write("\n# Пользовательская правка\n")
    missing = docs / "_справочники/подразделения.base"
    missing.unlink()
    before = snapshot(work)
    # Recreate the earlier installation layout without shipping old executables.
    previous = {"GenDoc.exe": "rdgen-desktop.exe", MCP_CLIENT: "rdgen-mcp.exe"}
    for new, old in previous.items():
        (home / new).rename(home / old)
    install("reinstall")
    if any((home / old).exists() for old in previous.values()):
        raise RuntimeError("Installer left a superseded editor or client")
    preserved(work, before)
    with editor(home / EXES[1], work) as (_, restarted):
        if not missing.is_file() or run_cli(home, work) != cli:
            raise RuntimeError("Missing restored Base or different result on CLI replay")
    preserved(work, before)

    installed = snapshot(work)
    print("Checking uninstall and workspace preservation")
    log = stage / "uninstall.log"
    subprocess.run([home / "unins000.exe", *options, f"/LOG={log}"], check=True, timeout=180)
    close_ms = await_uninstall_log(log)
    if installed_version() is not None or any((home / name).exists() for name in EXES):
        raise RuntimeError("Uninstall left program files or registration")
    preserved(work, installed)
    return {"clean": {"version": version, "gui": first, "cli": cli},
            "reinstall": {"gui": restarted, "previousFilesPreserved": len(before),
                          "restoredBase": missing.name, "cliReplay": cli},
            "uninstall": {"binariesRemoved": True, "workspaceFilesPreserved": len(installed),
                          "uninstallLogClosedMs": close_ms}}
