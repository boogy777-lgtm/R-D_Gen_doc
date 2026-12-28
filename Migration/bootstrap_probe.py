"""Inject real permission, disk quota and process termination faults on Linux."""
from pathlib import Path
import json
import shutil
import signal
import sqlite3
import sys
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "rust/crates/storage/probe"))
from publication import invoke, success


def check(binary, work):
    # Force a SIGXFSZ as SQLite builds its temporary DB. No truncated destination.
    stopped = invoke(binary, work, "init", fault="kill", limit=750)
    assert stopped.returncode == -signal.SIGXFSZ, stopped
    assert not (work / "template.db").exists()
    first = success(invoke(binary, work, "init"))
    assert first["obsidian"]["created"] == 113
    for name in ("template.db", ".rdgen-state/recovery.db"):
        with sqlite3.connect((work / name).as_uri() + "?mode=ro", uri=True) as db:
            assert db.execute("PRAGMA integrity_check").fetchall() == [("ok",)]
    docs = work / "docs"
    saved = {item.relative_to(docs): item.read_bytes() for item in docs.rglob("*") if item.is_file()}
    shutil.rmtree(docs)
    docs.mkdir(mode=0o555)
    try:
        failed = invoke(binary, work, "init")
        assert failed.returncode == 5 and not list(docs.iterdir()), failed
    finally:
        docs.chmod(0o755)
    stopped = invoke(binary, work, "init", fault="kill", limit=750)
    assert stopped.returncode == -signal.SIGXFSZ, stopped
    partial = {item.relative_to(docs): item.read_bytes() for item in docs.rglob("*")
               if item.suffix in (".md", ".base")}
    assert 0 < len(partial) < len(saved)
    assert all(saved[name] == data for name, data in partial.items())
    retry = success(invoke(binary, work, "init"))
    assert retry["obsidian"]["created"] == len(saved) - len(partial)
    assert all((docs / name).read_bytes() == data for name, data in saved.items())
    return dict(sqlite_kill="recovered", denied_exit=failed.returncode, complete_before_kill=len(partial),
                restored=retry["obsidian"]["created"], verified=len(saved))


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as root:
        print(json.dumps(check(Path(sys.argv[1]).resolve(strict=True), Path(root)), indent=2))
