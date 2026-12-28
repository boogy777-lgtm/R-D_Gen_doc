"""Windows-only release probes. No dependency on Python on the target machine."""
import sqlite3
from contextlib import closing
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
EXES = ("rdgen.exe", "rdgen-desktop.exe")


def executable_imports(executable: Path):
    # The COFF machine field is independent of dumpbin's localized display.
    with executable.open("rb") as binary:
        if binary.read(2) != b"MZ":
            raise ValueError(f"{executable.name}: DOS header missing")
        binary.seek(0x3C)
        binary.seek(struct.unpack("<I", binary.read(4))[0])
        if binary.read(6) != b"PE\0\0\x64\x86":
            raise ValueError(f"{executable.name}: expected AMD64")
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
                 re.match(r"(mscoree|coreclr|hostfxr|dotnet|node|python|winword|webview2|vcruntime|msvcp\d)", name)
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
                    raise RuntimeError(f"Unexpected C# catalogs {tables}, {counts}")
                results["counts"] = counts
    for filename in ("documents.base", "_справочники/типы_документов.base", "_справочники/подразделения.base"):
        if not (work / "docs" / filename).is_file():
            raise RuntimeError(f"Missing {filename}")
    return results


def native_window(binary: Path, work: Path, capture=None):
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
    process = subprocess.Popen([binary], cwd=work, env=runtime_env())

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
        while not (work / "docs/documents.base").is_file() and time.monotonic() - started < 45:
            time.sleep(0.05)
        workspace = verify_workspace(work)
        if capture is not None:
            subprocess.run(["powershell.exe", "-NoProfile", "-NonInteractive", "-File",
                            Path(__file__).with_name("capture.ps1"), str(found[0]), str(process.pid), capture],
                           check=True, timeout=30)
            if capture.read_bytes()[:8] != b"\x89PNG\r\n\x1a\n":
                raise RuntimeError("No native editor frame")
        if process.poll() is not None or not editor_visible(found[0]):
            raise RuntimeError("Editor exited before WM_CLOSE")
        if not user.PostMessageW(found[0], 0x0010, 0, 0) or process.wait(timeout=20):
            raise RuntimeError("Editor did not close normally")
        return {"workspace": workspace, "windowHandleMs": elapsed, "observed": sorted(observed), "exitCode": process.returncode}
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
    closed = log.with_name("uninstall-complete.log")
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


def install_cycle(stage, previous, current, previous_version, version, run_cli, verify):
    if installed_version() is not None:
        raise RuntimeError("Use a fresh Windows test account with no installed Rust pilot")
    home = stage / "Pilot test"
    legacy = stage / "CSharp"
    legacy.mkdir()
    baseline = legacy / "template.db"
    baseline.write_bytes(b"synthetic sentinel for the parallel installation test")
    original = baseline.read_bytes()
    options = ["/VERYSILENT", "/NORESTART", "/SUPPRESSMSGBOXES"]
    evidence = {}
    work = home / "Workspace"
    for label, installer, expected in (("install", previous, previous_version), ("update", current, version)):
        subprocess.run([installer, *options, "/SP-", f"/DIR={home}", f"/LOG={stage / (label + '.log')}"],
                       check=True, timeout=180)
        recorded = json.loads((home / "pilot-version.json").read_bytes())["version"]
        if recorded != expected or installed_version() != expected:
            raise RuntimeError(f"{label} registration mismatch, expected {expected}")
        if label == "update":
            verify(home)
            if not (work / ".rdgen-state").is_dir():
                raise RuntimeError("Update removed the request journal")
            for name, saved_bytes in published.items():
                if (work / name).read_bytes() != saved_bytes:
                    raise RuntimeError("Update changed a published file")
        else:
            (work / "docs").mkdir(exist_ok=True)
            saved = work / "docs/KEEP.md"
            shutil.copyfile(next((home / "examples/documents").rglob("*.md")), saved)
            before = saved.read_bytes()
        if saved.read_bytes() != before:
            raise RuntimeError("Update changed user data")
        cli = run_cli(home, work)
        if label == "install":
            published = {entry["path"]: (work / entry["path"]).read_bytes() for entry in cli.values()}
        elif cli != evidence["install"]["cli"]:
            raise RuntimeError("Installed CLI changed the previous result on retry")
        if baseline.read_bytes() != original:
            raise RuntimeError("Parallel C# directory changed")
        evidence[label] = {"version": expected, "cli": cli, "gui": native_window(home / EXES[1], work)}
    subprocess.run([home / "unins000.exe", *options, f"/LOG={stage / 'uninstall.log'}"],
                   check=True, timeout=180)
    close_ms = await_uninstall_log(stage / "uninstall.log")
    if installed_version() is not None or any((home / name).exists() for name in EXES):
        raise RuntimeError("Uninstall left program files or registration")
    if saved.read_bytes() != before or not (work / ".rdgen-state").is_dir():
        raise RuntimeError("Uninstall changed or removed working data")
    for name, saved_bytes in published.items():
        if (work / name).read_bytes() != saved_bytes:
            raise RuntimeError("Uninstall changed a published file")
    if baseline.read_bytes() != original:
        raise RuntimeError("Uninstall changed the parallel C# sentinel")
    evidence["uninstall"] = {"binariesRemoved": True, "workspacePreserved": True, "siblingSentinelPreserved": True,
                             "uninstallLogClosedMs": close_ms}
    return evidence
