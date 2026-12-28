"""Exercise C# and Rust SQLite draft operations on isolated copies of the smoke database."""
import argparse
import hashlib
import json
from contextlib import closing
import sqlite3
import os
from pathlib import Path
import shutil
import subprocess
import tempfile


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").digest()


CATALOGS = {
    "types": ("doc_type_registry", "code, label_ru, description"),
    "departments": ("org_structure", "domain, is_root, position, comps"),
}


def seed_sql(table, columns, rows):
    # Quote using SQLite. The only input here is the built-in ReferenceData
    # returned by the isolated .NET probe, never the contents of a user DB.
    literals = []
    with closing(sqlite3.connect(":memory:")) as db:
        for row in rows:
            values = [db.execute("SELECT quote(?)", (cell,)).fetchone()[0] for cell in row]
            literals.append("    (" + ", ".join(values) + ")")
    return ("-- Generated from Services/Defaults/ReferenceData.cs by probe/verify.py --refresh.\n"
            f"INSERT INTO {table} ({columns}) VALUES\n"
            + ",\n".join(literals)
            + f"\nON CONFLICT({columns.split(',')[0]}) DO NOTHING;\n")


def catalogs(path):
    with closing(sqlite3.connect(path.as_uri() + "?mode=ro", uri=True)) as db:
        if db.execute("PRAGMA integrity_check").fetchall() != [("ok",)]:
            raise RuntimeError("SQLite integrity check failed")
        return {name: db.execute(f"SELECT * FROM {table} ORDER BY id").fetchall()
                for name, (table, _) in CATALOGS.items()}


def main():
    here = Path(__file__).resolve().parent
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--repo", type=Path)
    parser.add_argument("--refresh", action="store_true",
                        help="Regenerate SQL snapshots from C# ReferenceData")
    args = parser.parse_args()
    root = (args.repo or here.parents[3]).resolve()
    assemblies = root / "bin/Debug/net10.0"
    database = assemblies / "template.db"
    fixture = root / "Migration/fixtures/csharp/ST-001.md"
    before = digest(database)
    with tempfile.TemporaryDirectory(prefix="rdgen-probe-") as directory:
        work = Path(directory)
        (work / "lib").mkdir()
        for dll in ("AvaloniaApp.dll", "CommunityToolkit.Mvvm.dll"):
            shutil.copyfile(assemblies / dll, work / "lib" / dll)
        for name in ("Probe.csproj", "Program.cs"):
            shutil.copyfile(here / (name + ".txt"), work / name)

        # The application build has already populated the global NuGet cache.
        subprocess.run(["dotnet", "build", "Probe.csproj", "--source", "lib"],
                       cwd=work, check=True)
        executable = work / "bin/Debug/net10.0/Probe.dll"
        local = executable.parent / "template.db"
        backup = work / "backup.db"
        if local.exists() or (local.parent / "appsettings.json").exists():
            raise RuntimeError("Probe output directory is not empty")
        cargo = ["cargo", "run", "--locked", "--manifest-path", here.parent / "Cargo.toml",
                 "--example", "check_drafts", "--"]
        defaults = json.loads(subprocess.check_output(["dotnet", executable, "defaults"], cwd=work))
        for name, (table, columns) in CATALOGS.items():
            snapshot = here.parent / "src" / f"seed_{name}.sql"
            expected = seed_sql(table, columns, defaults[name])
            if args.refresh:
                snapshot.write_text(expected, encoding="utf-8", newline="\n")
            if snapshot.read_text(encoding="utf-8") != expected:
                raise RuntimeError(f"Review C# ReferenceData changes and refresh {snapshot.name}")

        # Keep the original smoke snapshot test. Use the actual rdgen init DB
        # for every C# repository operation below, including all seven resaves.
        subprocess.run([*cargo, database, work / "smoke-copy.db"], cwd=work, check=True)
        subprocess.run(["cargo", "run", "--locked", "--manifest-path", root / "rust/Cargo.toml",
                        "-p", "rdgen", "--", "init", "--json"], cwd=local.parent, check=True)
        if catalogs(local) != catalogs(database):
            raise RuntimeError("Rust seed differs from ReferenceDataService.SeedIfEmptyAsync")
        print("Rust bootstrap and C# smoke catalogs match, including IDs, order and NULLs.")
        subprocess.run(["dotnet", executable, "seed", fixture], cwd=work, check=True)
        subprocess.run([*cargo, local, backup], cwd=work, check=True)
        local.rename(work / "seed.db")
        for suffix in ("-wal", "-shm", "-journal"):
            if Path(str(local) + suffix).exists():
                raise RuntimeError("Unexpected SQLite sidecar after probe exit")
        shutil.copyfile(backup, local)
        subprocess.run(["dotnet", executable, "read", fixture], cwd=work, check=True)

        # Exercise only representable flat documents for full two-way comparisons.
        flat = here / "ST-002.md"
        text = flat.read_text(encoding="utf-8")
        revised = work / "revised.md"
        new = work / "new.md"
        revised.write_text(text.replace("Проверка черновика", "Редакция Rust")
                           .replace("Сверить поля черновика.", "Сверить данные после обновления.")
                           .replace("КД** — Конструкторская документация", "КД** — Комплект документов")
                           .replace("Сверить комплект.", "Новый текст раздела.")
                           .replace("ST-005", "ST-006").replace("Повторная проверка", "Изменение"),
                           encoding="utf-8")
        new.write_text(text.replace("ST-002", "ST-003"), encoding="utf-8")
        save = [*cargo[:-2], "save_draft", "--"]
        subprocess.run(["dotnet", executable, "seed", flat], cwd=work, check=True)

        # Rune imports an actual C# record, edits it, recovers the form from
        # SQLite after restart, then exports to a new C#-compatible copy.
        gui = work / "rune"
        gui.mkdir()
        shutil.copyfile(local, gui / "template.db")
        subprocess.run(["cargo", "test", "--locked", "--manifest-path", root / "rust/Cargo.toml",
                        "-p", "rdgen-desktop", "rune_reads_and_exports_csharp_draft"],
                       env={**os.environ, "RDGEN_CSHARP_RUNE": str(gui)}, cwd=work, check=True)
        result, = (gui / "out").glob("draft-*.db")
        expected = gui / "expected.md"
        expected.write_text(text.replace("Проверка черновика", "Проверка Rune"), encoding="utf-8")
        local.rename(work / "before-gui.db")
        shutil.copyfile(result, local)
        subprocess.run(["dotnet", executable, "read", expected], cwd=work, check=True)
        local.rename(work / "after-gui.db")
        (work / "before-gui.db").rename(local)
        print("C# -> Rune -> autosave -> restart -> SQLite copy -> C# passed.")

        def publish(label, *documents):
            original = digest(local)
            output = work / (label + ".db")
            subprocess.run([*save, local, output, *documents], cwd=work, check=True)
            if digest(local) != original:
                raise RuntimeError("Rust modified the input database")
            for suffix in ("-wal", "-shm", "-journal"):
                if Path(str(local) + suffix).exists() or Path(str(output) + suffix).exists():
                    raise RuntimeError("Unexpected SQLite sidecar after save")
            local.rename(work / (label + "-before.db"))
            output.rename(local)

        publish("update", revised, flat)
        subprocess.run(["dotnet", executable, "resave", revised], cwd=work, check=True)
        publish("reopen", revised, revised)
        publish("insert", new)
        for document in (fixture, revised, new):
            subprocess.run(["dotnet", executable, "read", document], cwd=work, check=True)

        # Exercise the same flat schema through both writers for every form.
        for kind in ("Code", "Policy", "BP", "ST", "PM", "WM", "Basis"):
            example = work / f"{kind}-010.md"
            example.write_text(text.replace("ST-002", example.stem)
                               .replace("doc_type: ST", f"doc_type: {kind}"), encoding="utf-8")
            publish(kind + "-insert", example)
            subprocess.run(["dotnet", executable, "resave", example], cwd=work, check=True)
            publish(kind + "-reopen", example, example)
            subprocess.run(["dotnet", executable, "read", example], cwd=work, check=True)

        if catalogs(local) != catalogs(database):
            raise RuntimeError("Document exchange changed reference catalogs")
    if digest(database) != before:
        raise RuntimeError("Smoke database changed during verification")
    print("Snapshot, C# -> Rust update -> C# resave -> Rust, Rust insert -> C# passed. Original smoke database unchanged.")


if __name__ == "__main__":
    main()
