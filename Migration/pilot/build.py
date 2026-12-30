"""Build and verify a portable kit and per-user Inno installer on Windows CI."""
import faulthandler
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import tomllib
import zipfile

from notices import notices
from windows import (EXES, SETUP, check_disconnected, cli_command, compile_setup, editor,
                     executable_imports, install_cycle, runtime_env)

ROOT = Path(__file__).resolve().parents[2]
TARGET = "x86_64-pc-windows-msvc"
TYPES = {"Code", "Policy", "BP", "ST", "PM", "WM", "Basis"}
SUMS = "SHA256SUMS.txt"


def write_json(file, value):
    file.write_text(json.dumps(value, indent=2, ensure_ascii=False) + "\n", encoding="utf-8", newline="\n")


def checksum(file):
    with file.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def manifest(directory):
    hashes = {p.relative_to(directory).as_posix(): checksum(p)
              for p in sorted(directory.rglob("*")) if p.is_file() and p != directory / SUMS}
    (directory / SUMS).write_text(
        "".join(f"{digest}  {name}\n" for name, digest in hashes.items()),
        encoding="utf-8", newline="\n"
    )
    hashes[SUMS] = checksum(directory / SUMS)
    return hashes


def verify(home, expected):
    for name, digest in expected.items():
        if checksum(home / name) != digest:
            raise RuntimeError(f"Payload hash mismatch for {name}")


def pack(path, payload):
    verified = manifest(payload)
    with zipfile.ZipFile(path, "x") as archive:
        for name in sorted(verified):
            # Canonical ordering and timestamps for a given input set.
            entry = zipfile.ZipInfo(name)
            entry.compress_type = zipfile.ZIP_DEFLATED
            entry.create_system = 0
            entry.external_attr = 0x20
            with (payload / name).open("rb") as src, archive.open(entry, "w") as dst:
                shutil.copyfileobj(src, dst)
    return verified


def invoke(client, work, *args):
    command = cli_command(client, *args)
    result = subprocess.run(command, cwd=work, env=runtime_env(), capture_output=True, timeout=60)
    if result.returncode:
        raise RuntimeError(f"{args} failed: {result.stdout!r} {result.stderr!r}")
    response = json.loads(result.stdout)
    if response["v"] != 1 or not response["ok"]:
        raise RuntimeError(f"Bad v1 response: {response}")
    return response


def exercise_cli(home, work):
    work.mkdir(exist_ok=True)
    job = work / "release.json"
    if not job.exists():
        shutil.copyfile(home / "examples/release.json", job)
    if set(invoke(home / EXES[0], work, "schema")["types"]) != TYPES:
        raise RuntimeError("Unexpected document catalog")
    request = ["--request", job.name]
    result = invoke(home / EXES[0], work, "run", *request)
    for action in ("status", "run"):
        repeat = invoke(home / EXES[0], work, action, *request)
        if repeat["state"] != "completed" or result["files"] != repeat["files"]:
            raise RuntimeError("Request replay produced a different release")
    for kind in ("md", "docx"):
        file = result["files"][kind]
        if checksum(work / file["path"]) != file["sha256"]:
            raise RuntimeError(f"Manifest differs for {kind}")
    read = invoke(home / EXES[0], work, "inspect", "--input", result["files"]["md"]["path"],
                  "--select", "body.sections,missing", "--limit", "2")
    if read["doc_id"] != "ST-001" or len(read["sections"]) != 2 or read["missing"]:
        raise RuntimeError(f"Unexpected released document: {read}")
    return result["files"]


def add_examples(payload, work, examples, probe):
    """Keep the seven training profiles outside the live vault."""
    profiles = {
        "Code": (0, "Принципы поведения"),
        "Policy": (1, "Цели и обязательства"),
        "BP": (2, "Входы и результаты процесса"),
        "ST": (3, "Технические требования"),
        "PM": (4, "Ответственные и порядок согласования"),
        "WM": (5, "Последовательность операций"),
        "Basis": (-1, "Исходные данные"),
    }
    root = work / "docs" / "_шаблоны"
    (root / "_shields").mkdir(parents=True)
    (root / "_shields/Shield_training.md").write_text(
        "> [!shield] Учебный пример · {{DocId}}\n", encoding="utf-8")
    for kind, (_, section) in profiles.items():
        (root / f"T_{kind}.md").write_text(
            f"---\ndoc_type: {kind}\napprover_role: Комиссия\n---\n"
            '<% tp.file.include("[[Shield_training]]") %>\n# {{Title}}\n'
            f"## 4 {section}\n<% tp.file.cursor(1) %>\n", encoding="utf-8")
    items = invoke(probe, work, "templates")["templates"]
    if {r["doc_type"]: r["hms_level"] for r in items} != {k: v[0] for k, v in profiles.items()}:
        raise RuntimeError("Unexpected training profiles")
    for kind, name in examples.items():
        doc = work / "docs" / name
        before = checksum(doc)
        result = invoke(probe, work, "templates", "--input", "docs/" + name)
        preview = result["preview"]
        if (f"Учебный пример · {doc.stem}" not in preview or profiles[kind][1] not in preview
                or "{{Title}}" in preview or "tp.file." in preview or checksum(doc) != before):
            raise RuntimeError(f"Incorrect preview for {name}")
    shutil.copytree(root, payload / "examples/factory")


def prepare(payload, work, binary, examples):
    payload.mkdir()
    work.mkdir()
    probe = binary / "rdgen-probe.exe"
    for name in EXES:
        shutil.copy2(binary / name, payload / name)
    schemas = payload / "schemas"
    schemas.mkdir()
    protocol = invoke(probe, work, "schema", "--protocol")["protocol"]
    for entry in ("request", "response"):
        if "$schema" not in protocol[entry]:
            raise RuntimeError(f"No {entry} schema")
        write_json(schemas / f"{entry}.schema.json", protocol[entry])
    for kind in sorted(TYPES):
        write_json(schemas / f"{kind}.json", invoke(probe, work, "schema", "--type", kind))
    samples = payload / "examples"
    samples.mkdir()
    for fixture in ("draft.json", "release.json", "T_Стандарт.md"):
        shutil.copyfile(ROOT / "Migration/fixtures" / fixture, samples / fixture)
    shutil.copyfile(ROOT / "Migration/codemode/edit.js.txt", samples / "edit.js.txt")
    shutil.copyfile(ROOT / "Migration/codemode/compact.js.txt", samples / "compact.js.txt")
    shutil.copyfile(ROOT / "Migration/recovery.md", payload / "recovery.md")
    for doc in ("README.md", "CHANGELOG.md"):
        shutil.copyfile(ROOT / "Migration/pilot" / doc, payload / doc)
    shutil.copyfile(ROOT / "rust/README.md", payload / "CLI.md")
    shutil.copyfile(ROOT / "rust/Cargo.lock", payload / "Cargo.lock")
    notices(ROOT, TARGET, payload / "licenses")
    seen = {}
    docs = work / "docs"
    docs.mkdir(exist_ok=True)
    samples = samples / "documents"
    samples.mkdir()
    for md in sorted(examples.rglob("*.md")):
        shutil.copyfile(md, docs / md.name)
        kind = invoke(probe, work, "inspect", "--input", "docs/" + md.name)["type"]
        if kind in seen or kind not in TYPES:
            raise ValueError(f"Unexpected example {md.name}: {kind}")
        seen[kind] = md.name
        docx = md.with_suffix(".docx")
        with zipfile.ZipFile(docx) as package:
            package.getinfo("word/document.xml")
            if package.testzip():
                raise RuntimeError(f"Corrupt DOCX: {docx.name}")
        for src in (md, docx):
            shutil.copyfile(src, samples / src.name)
    if seen.keys() != TYPES:
        raise RuntimeError(f"Missing document examples: {TYPES - seen.keys()}")
    add_examples(payload, work, seen, probe)


def package(stage, output, binary, corpus, build, commit):
    print("Preparing the Windows payload, schemas and examples")
    payload = stage / "payload"
    prepare(payload, stage / "inspect", binary, corpus)
    imports = {exe: executable_imports(binary / exe) for exe in EXES}
    write_json(output / "dependencies.json", imports)
    base = tomllib.loads((ROOT / "rust/crates/rdgen/Cargo.toml").read_text(encoding="utf-8"))["package"]["version"]
    version = f"{base}.{build}"
    if version != os.environ["RDGEN_PILOT_VERSION"]:
        raise RuntimeError("The About dialog must show the same version as Inno Setup")
    metadata = dict(channel="pilot", version=version, commit=commit,
                    target=TARGET, cargoLock=checksum(payload / "Cargo.lock"))
    write_json(payload / "pilot-version.json", metadata)

    shutil.copytree(ROOT / "Assets", payload / "Assets")
    launcher = (ROOT / "Migration/pilot/Start-Editor.cmd").read_text(encoding="ascii")
    (payload / "Start-Editor.cmd").write_text(launcher, encoding="ascii", newline="\r\n")
    if {p.relative_to(payload).as_posix() for p in payload.rglob("*.exe")} != set(EXES):
        raise RuntimeError("Unexpected executable in the portable kit")
    bundle = output / "rdgen-pilot-win-x64-portable.zip"
    print("Packaging and checking the portable archive")
    expected = pack(bundle, payload)
    extracted = stage / "portable"
    with zipfile.ZipFile(bundle) as archive:
        archive.extractall(extracted)
    verify(extracted, expected)
    work = extracted / "Workspace"
    work.mkdir()
    client = extracted / EXES[0]
    app = extracted / EXES[1]
    print("Checking portable startup, CLI replay and restart")
    check_disconnected(client, work)
    with editor(app, work, output / "native-editor.png") as (_, gui):
        result = exercise_cli(extracted, work)
        again = invoke(client, work, "init")
        if again["obsidian"]["created"] or again["database"]["created"] or again["recovery_created"]:
            raise RuntimeError("Restart unexpectedly recreated workspace data")
    check_disconnected(client, work)
    selected = stage / "Мои документы"
    print("Checking workspace isolation")
    with editor(app, selected, selected=True) as (_, alternate):
        check_disconnected(client, work)
        if set(invoke(client, selected, "schema")["types"]) != TYPES:
            raise RuntimeError("CLI connected to the wrong workspace")
    evidence = dict(metadata)
    evidence["portable"] = {"gui": gui, "cli": result, "selected": alternate}
    print("Compiling the installer")
    current = compile_setup(stage, version)
    evidence["setup"] = install_cycle(stage, current, version, exercise_cli,
                                      lambda home: verify(home, expected))
    for exe in EXES:
        shutil.copyfile(payload / exe, output / exe)
    shutil.copyfile(current, output / SETUP)
    shutil.copytree(payload / "schemas", output / "schemas")
    shutil.copytree(payload / "examples", output / "examples")
    write_json(output / "windows-smoke.json", evidence)
    manifest(output)


def main():
    if os.name != "nt":
        raise RuntimeError("Installation tests require an isolated Windows x64 runner")
    build = int(os.environ["GITHUB_RUN_NUMBER"])
    if not 1 <= build <= 65535:
        raise ValueError("Build number outside Windows four-part version range")
    temp = Path(os.environ["RUNNER_TEMP"]).resolve()
    target = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "rust" / "target")).resolve()
    binary = target / TARGET / "release"
    corpus = temp / "evidence/corpus/full/rust"
    destination = temp / "pilot"
    if destination.exists():
        raise FileExistsError(destination)
    commit = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip()
    with tempfile.TemporaryDirectory(dir=temp, prefix="pilot-build-") as directory:
        stage = Path(directory)
        output = stage / "artifacts"
        output.mkdir()
        package(stage, output, binary, corpus, build, commit)
        # Expose an artifact directory only after all checks have succeeded.
        output.rename(destination)
    print(f"Pilot packages verified in {destination}")


if __name__ == "__main__":
    # Report the waiting call even if an external tool or a window stops responding.
    faulthandler.dump_traceback_later(120, repeat=True)
    try:
        main()
    finally:
        faulthandler.cancel_dump_traceback_later()
