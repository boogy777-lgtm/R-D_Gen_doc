"""Verify the provisioned Obsidian vault and all five catalogues in a fresh workspace."""
from contextlib import closing
import json
import os
from pathlib import Path
import sqlite3
import subprocess
import tempfile


HERE = Path(__file__).resolve().parent
SEED = HERE.parent / "src/obsidian-v1.json"
SQL = HERE.parents[1] / "draft-db/src"


def files(root):
    return {p.relative_to(root).as_posix(): p.read_bytes()
            for p in root.rglob("*") if p.is_file()}


def check_interruption(binary, work, expected):
    import resource
    import signal

    def stop_on_large_file():
        # Force termination midway through an atomic write to a staging file.
        signal.signal(signal.SIGXFSZ, signal.SIG_DFL)
        resource.setrlimit(resource.RLIMIT_FSIZE, (750, 750))

    work.mkdir()
    command = [binary, "index", "--json"]
    preview = json.loads(subprocess.check_output(command, cwd=work))
    failed = subprocess.run([*command, "--if-match", preview["etag"]],
                            cwd=work, preexec_fn=stop_on_large_file)
    partial = json.loads(subprocess.check_output(command, cwd=work))
    if failed.returncode != -signal.SIGXFSZ or not 0 < partial["pending"] < len(expected):
        raise RuntimeError("The fault did not interrupt a partially published vault")
    result = json.loads(subprocess.check_output(
        [*command, "--if-match", partial["etag"]], cwd=work))
    if result["created"] != partial["pending"] or result["pending"] != 0:
        raise RuntimeError("A retry did not resume from the missing files")
    # A kill can leave an unpublished tempfile. No partial Markdown or Base may survive.
    published = {p: b for p, b in files(work / "docs").items() if p.endswith((".base", ".md"))}
    if published != expected:
        raise RuntimeError("Recovered vault differs from the seed")
    print(f"SIGXFSZ after {len(expected) - result['created']} files, "
          f"recovered {result['created']} files.")


def expected_bytes(name, text):
    if os.name == "nt":
        text = text.replace("\n", "\r\n")
        if name.endswith(".md"):
            text = text.rstrip("\r\n") + "\n"
    return text.encode("utf-8-sig")


def catalogues(seed):
    # Compare parsed card codes and labels to the independent SQLite seeds.
    with closing(sqlite3.connect(":memory:")) as db:
        for name in ("schema", "seed_types", "seed_departments"):
            db.executescript((SQL / f"{name}.sql").read_text(encoding="utf-8"))
        yield "types", db.execute("SELECT code, label_ru FROM doc_type_registry ORDER BY code").fetchall()
        yield "departments", db.execute("SELECT domain, position FROM org_structure ORDER BY domain").fetchall()
    for key, name in (("statuses", "статусы"), ("roles", "роли"), ("disciplines", "дисциплины")):
        labels = seed[f"_справочники/{name}.md"].splitlines()
        yield key, sorted((s[2:], s[2:]) for s in labels if s.startswith("- "))


def main():
    seed = json.loads(SEED.read_text(encoding="utf-8"))
    expected = {p: expected_bytes(p, text) for p, text in seed.items()}
    if len(expected) != 113 or "_справочники/дисциплины/CON.md" in expected:
        raise RuntimeError("Unexpected seed size or a reserved device path")
    build = subprocess.check_output(
        ["cargo", "build", "--locked", "-p", "rdgen-engine", "--features", "test-driver",
         "--bin", "rdgen-probe", "--message-format", "json"], cwd=HERE.parents[2])
    artifacts = (json.loads(line) for line in build.splitlines())
    binary = next(item["executable"] for item in artifacts
                  if item.get("executable") and item["target"]["name"] == "rdgen-probe")
    with tempfile.TemporaryDirectory(prefix="rdgen-index-") as scratch:
        tmp = Path(scratch)
        docs = tmp / "docs"
        command = [binary, "index", "--json"]
        preview = json.loads(subprocess.check_output(command, cwd=tmp))
        if docs.exists() or preview["pending"] != len(expected):
            raise RuntimeError("Unexpected initial read-only index")
        result = json.loads(subprocess.check_output(
            [*command, "--if-match", preview["etag"]], cwd=tmp))
        got = files(docs)
        different = sorted(p for p in got.keys() | expected.keys()
                           if got.get(p) != expected.get(p))
        if different or result["pending"] != 0 or result["created"] != len(expected):
            raise RuntimeError(f"Different or missing files: {different}")
        for key, rows in catalogues(seed):
            reply = json.loads(subprocess.check_output([*command, "--catalog", key], cwd=tmp))
            if [(r["code"], r["label"]) for r in reply["rows"]] != rows:
                raise RuntimeError(f"Catalogue differs from defaults: {key}")
        print(f"{len(got)} identical files. All five catalogues match.")
        if os.name == "posix":
            check_interruption(binary, tmp / "interrupted", expected)


if __name__ == "__main__":
    main()
