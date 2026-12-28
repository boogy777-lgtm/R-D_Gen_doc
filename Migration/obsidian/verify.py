"""Open a synthetic rdgen vault in the installed Linux Obsidian desktop client."""
import argparse
import difflib
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import time

FIXTURE = Path(__file__).resolve().parents[1] / "fixtures/release.json"
CLIENT = Path("/opt/Obsidian/obsidian")
CLI = CLIENT.with_name("obsidian-cli")
FORMS = {
    "Code": "Кодекс поведения",
    "Policy": "Политика в области качества",
    "BP": "Взаимодействие подразделений",
    "ST": "Проверка комплекта документации",
    "PM": "Согласование изменений",
    "WM": "Проверка измерительного канала",
    "Basis": "Основание для разработки",
}
VIEWS = ("Все документы", "По статусу", "По типу документа", "По подразделению")


def prepare(rdgen, work):
    def invoke(*args, request=None):
        data = None if request is None else json.dumps(request).encode()
        response = subprocess.check_output([rdgen, *args, "--json"], cwd=work, input=data, timeout=30)
        return json.loads(response)

    invoke("init")
    docs = work / "docs"
    base = "documents.base"
    queries = {}
    for folder, name, count in [
        ("подразделения", "Подразделения БурСервис", 45),
        ("типы_документов", "Типы документов ИСМ", 34),
    ]:
        prefix = f"_справочники/{folder}"
        cards = {p.relative_to(docs).as_posix() for p in (docs / prefix).glob("*.md")}
        if len(cards) != count:
            raise RuntimeError(f"Expected {count} cards in {prefix}")
        queries[prefix + ".base"] = {name: cards}

    # CLI releases are immutable out/ packages. Copy their unmodified Markdown
    # to the isolated vault, exactly where the editor keeps working documents.
    notes = set()
    for kind, title in FORMS.items():
        job = json.loads(FIXTURE.read_text(encoding="utf-8"))
        code = f"{kind}-001"
        job["source"]["new"] = {"type": kind, "doc_id": code}
        job["request_id"] = f"{code}-obsidian"
        job["output"]["dir"] = f"out/{code}"
        next(op for op in job["ops"] if op.get("field") == "meta.title")["value"] = title
        result = invoke("run", "--request", "-", request=job)
        note = work / result["files"]["md"]["path"]
        shutil.copyfile(note, docs / note.name)
        notes.add(note.name)
    if len(notes) != 7 or (docs / ".obsidian").exists():
        raise RuntimeError("The test requires a fresh vault and seven documents")
    queries[base] = {view: notes for view in VIEWS}
    return docs, queries


def snapshot(docs):
    return {p.relative_to(docs): p.read_bytes()
            for p in docs.rglob("*") if p.is_file() and p.suffix in (".base", ".md")
            and ".obsidian" not in p.parts}


def check_client(before, after, output):
    # Some desktop builds reserialize a view on open. Preserve the diff,
    # check every YAML field and require byte equality for all Markdown.
    changes = []
    errors = []
    for path in sorted(before.keys() | after.keys()):
        old, new = before.get(path), after.get(path)
        if old == new:
            continue
        def fingerprint(data):
            return hashlib.sha256(data).hexdigest() if data is not None else None
        record = {"path": str(path), "before": fingerprint(old), "after": fingerprint(new)}
        if old is not None and new is not None:
            diff = difflib.unified_diff(old.decode().splitlines(), new.decode().splitlines(),
                                        fromfile=str(path), tofile=str(path), lineterm="")
            record["diff"] = list(diff)
            if path.suffix == ".base":
                import yaml
                record["yaml_equal"] = yaml.safe_load(old) == yaml.safe_load(new)
        changes.append(record)
        print(json.dumps(record, ensure_ascii=False), flush=True)
        if not record.get("yaml_equal"):
            errors.append(str(path))
    (output / "client-changes.json").write_text(
        json.dumps(changes, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    if errors:
        raise RuntimeError(f"Unexpected Obsidian edits: {errors}")


def exercise(docs, queries, output):
    # Register only in the throwaway client profile. No vault settings, custom
    # plugins, saved views or manual edits to rdgen's .base files.
    home = docs.parent / "home"
    config = home / ".config" / "obsidian"
    config.mkdir(parents=True)
    profile = {"cli": True, "autoUpdate": False, "vaults": {
        "0123456789abcdef": {"path": str(docs), "open": True, "ts": int(time.time() * 1000)}
    }}
    (config / "obsidian.json").write_text(json.dumps(profile), encoding="utf-8")
    env = {k: os.environ[k] for k in ("PATH", "DISPLAY", "XAUTHORITY", "DBUS_SESSION_BUS_ADDRESS")
           if k in os.environ}
    env.update(HOME=str(home), XDG_CONFIG_HOME=str(config.parent), LANG="C.UTF-8",
               HTTPS_PROXY="http://127.0.0.1:9", HTTP_PROXY="http://127.0.0.1:9")
    results = []

    def capture(name):
        subprocess.run(["import", "-window", "root", output / f"{name}.png"],
                       env=env, check=True, timeout=15)

    def cli(*args):
        reply = subprocess.run([CLI, *args], env=env, cwd=docs, timeout=15,
                               capture_output=True, text=True)
        if reply.returncode:
            raise RuntimeError(f"{args} failed: {reply.stdout} {reply.stderr}")
        return reply.stdout.strip()

    def wait_for(command, valid, timeout=30):
        until = time.monotonic() + timeout
        while client.poll() is None:
            try:
                response = cli(*command)
                if valid(response):
                    return response
            except (RuntimeError, subprocess.TimeoutExpired) as error:
                response = str(error)
            if time.monotonic() >= until:
                raise RuntimeError(f"{command} did not return expected data: {response}")
            time.sleep(0.5)
        raise RuntimeError(f"Obsidian exited with code {client.returncode}")

    with (output / "client.log").open("w") as log:
        client = subprocess.Popen([CLIENT, "--disable-gpu", "--disable-background-networking",
                                   "--proxy-server=http://127.0.0.1:9"],
                                  cwd=home, env=env, stdout=log, stderr=subprocess.STDOUT)
        try:
            bases = wait_for(["bases"], lambda text: all(name in text for name in queries), 60)
            print("Obsidian desktop", cli("version"), bases, sep="\n", flush=True)
            for path, views in queries.items():
                cli("open", f"path={path}")
                wait_for(["file"], lambda text: path in text)
                time.sleep(1)
                capture(Path(path).stem)
                for view, expected in views.items():
                    command = ["base:query", f"path={path}", f"view={view}", "format=paths"]
                    response = wait_for(command, lambda text: sorted(text.splitlines()) == sorted(expected))
                    record = {"base": path, "view": view, "paths": sorted(response.splitlines())}
                    results.append(record)
                    print(path, view, len(record["paths"]), flush=True)
            for kind in FORMS:
                note = f"{kind}-001.md"
                cli("open", f"path={note}")
                wait_for(["file"], lambda text: note in text)
                if kind == "ST":
                    time.sleep(1)
                    capture("ST-001")
            (output / "queries.json").write_text(
                json.dumps(results, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
        except Exception:
            capture("failed")
            raise
        finally:
            client.terminate()
            try:
                client.wait(timeout=10)
            except subprocess.TimeoutExpired:
                client.kill()
                client.wait()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("rdgen", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    output = args.output.resolve()
    output.mkdir()
    with tempfile.TemporaryDirectory(prefix="rdgen-obsidian-") as work:
        docs, queries = prepare(args.rdgen.resolve(), Path(work))
        before = snapshot(docs)
        exercise(docs, queries, output)
        check_client(before, snapshot(docs), output)
        print(f"Verified {len(queries)} bases, {sum(map(len, queries.values()))} views, "
              f"{len(FORMS)} open notes and {len(before)} verified files.")


if __name__ == "__main__":
    main()
