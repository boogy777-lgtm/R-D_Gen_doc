"""Check workspace bootstrap, isolated draft copies and all seven flat document types."""
from contextlib import closing
import hashlib
import json
from pathlib import Path
import sqlite3
import subprocess
import tempfile


HERE = Path(__file__).resolve().parent
RUST = HERE.parents[2]


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").digest()


def catalogues(db):
    if db.execute("PRAGMA integrity_check").fetchall() != [("ok",)]:
        raise RuntimeError("SQLite integrity check failed")
    if db.execute("PRAGMA foreign_key_check").fetchall():
        raise RuntimeError("Broken foreign keys")
    return [db.execute(f"SELECT * FROM {table} ORDER BY id").fetchall()
            for table in ("doc_type_registry", "org_structure")]


def verify_catalogues(path, expected):
    with closing(sqlite3.connect(path.as_uri() + "?mode=ro", uri=True)) as db:
        if catalogues(db) != expected:
            raise RuntimeError("Catalogue values, IDs or row order changed")


def check_rows(db, code, revised):
    # Read the projection independently of the Rust writer and reader.
    ident, kind, title, department = db.execute(
        "SELECT id,doc_type,title,domain FROM documents WHERE doc_id=?", (code,)).fetchone()
    if (kind, title, department) != (code.split("-")[0], "Редакция" if revised else "Проверка черновика",
                                     "Подразделение стенда"):
        raise RuntimeError(f"Incorrect metadata for {code}")
    fields = {
        "bodies": ("purpose", ["Сверить данные после обновления." if revised else "Сверить поля черновика."]),
        "terms": ("definition", ["Лист регистрации изменений",
                                "Комплект документов" if revised else "Конструкторская документация"]),
        "sections": ("body", ["Новый текст раздела." if revised else "Сверить комплект.",
                              "Проверить лист регистрации изменений."]),
        "related_docs": ("reference", ["ST-004", "ST-006" if revised else "ST-005"]),
        "change_log": ("description", ["Выпуск", "Изменение" if revised else "Повторная проверка"]),
    }
    for table, (column, expected) in fields.items():
        sql = f"SELECT {column} FROM document_{table} WHERE document_id=?"
        if table != "bodies":
            sql += " ORDER BY position"
        if [row[0] for row in db.execute(sql, (ident,))] != expected:
            raise RuntimeError(f"Incorrect {table} for {code}")


def main():
    build = subprocess.check_output(
        ["cargo", "build", "--locked", "-p", "rdgen-engine", "-p", "draft-db",
         "--features", "rdgen-engine/test-driver", "--bin", "rdgen-probe",
         "--example", "check_drafts", "--example", "save_draft", "--message-format", "json"],
        cwd=RUST)
    tools = {item["target"]["name"]: item["executable"]
             for item in map(json.loads, build.splitlines()) if item.get("executable")}
    with closing(sqlite3.connect(":memory:")) as db:
        for name in ("schema", "seed_types", "seed_departments"):
            db.executescript((HERE.parent / "src" / f"{name}.sql").read_text(encoding="utf-8"))
        expected = catalogues(db)
        if list(map(len, expected)) != [34, 45]:
            raise RuntimeError("Unexpected catalogue sizes")

    with tempfile.TemporaryDirectory(prefix="rdgen-probe-") as directory:
        work = Path(directory)
        subprocess.run([tools["rdgen-probe"], "init", "--json"], cwd=work, check=True)
        database = work / "template.db"
        before = digest(database)
        verify_catalogues(database, expected)
        local = work / "snapshot.db"
        subprocess.run([tools["check_drafts"], database, local], cwd=work, check=True)

        def publish(label, *documents):
            original = digest(local)
            output = work / (label + ".db")
            subprocess.run([tools["save_draft"], local, output, *documents], cwd=work, check=True)
            if digest(local) != original:
                raise RuntimeError("Modified input database")
            for suffix in ("-wal", "-shm", "-journal"):
                if Path(str(local) + suffix).exists() or Path(str(output) + suffix).exists():
                    raise RuntimeError("Unexpected SQLite sidecar after save")
            output.replace(local)

        # The nested reference document cannot be represented in a flat database.
        fixture = RUST.parent / "Migration/fixtures/reference/ST-001.md"
        refused = work / "unsupported.db"
        prior = digest(local)
        result = subprocess.run([tools["save_draft"], local, refused, fixture],
                                cwd=work, capture_output=True)
        if (result.returncode == 0 or b"body.sections" not in result.stderr
                or refused.exists() or digest(local) != prior):
            raise RuntimeError(f"Unsafe handling of nested sections: {result.stderr!r}")

        flat = HERE / "ST-002.md"
        text = flat.read_text(encoding="utf-8")
        revised = work / "revised.md"
        new = work / "new.md"
        revised.write_text(text.replace("Проверка черновика", "Редакция")
                           .replace("Сверить поля черновика.", "Сверить данные после обновления.")
                           .replace("КД** — Конструкторская документация", "КД** — Комплект документов")
                           .replace("Сверить комплект.", "Новый текст раздела.")
                           .replace("ST-005", "ST-006").replace("Повторная проверка", "Изменение"),
                           encoding="utf-8")
        new.write_text(text.replace("ST-002", "ST-003"), encoding="utf-8")
        publish("original", flat)
        publish("update", revised, flat)
        publish("reopen", revised, revised)
        publish("insert", new)
        codes = ["ST-002", "ST-003"]
        for kind in ("Code", "Policy", "BP", "ST", "PM", "WM", "Basis"):
            example = work / f"{kind}-010.md"
            example.write_text(text.replace("ST-002", example.stem)
                               .replace("doc_type: ST", f"doc_type: {kind}"), encoding="utf-8")
            publish(kind + "-insert", example)
            publish(kind + "-reopen", example, example)
            codes.append(example.stem)

        with closing(sqlite3.connect(local.as_uri() + "?mode=ro", uri=True)) as db:
            if [r[0] for r in db.execute("SELECT doc_id FROM documents ORDER BY id")] != codes:
                raise RuntimeError("Unexpected documents or ID order")
            for code in codes:
                check_rows(db, code, code == "ST-002")
        verify_catalogues(local, expected)
        if digest(database) != before:
            raise RuntimeError("Bootstrap database changed during verification")
    print("Draft copies, seven forms, six tables and both catalogues verified.")


if __name__ == "__main__":
    main()
