"""Stop a Linux save_draft process in its SQLite transaction and replay the same insert."""
import argparse
import hashlib
from pathlib import Path
import signal
import sqlite3
import subprocess
import tempfile
import time


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("executable", type=Path)
    args = parser.parse_args()
    here = Path(__file__).resolve().parent
    with tempfile.TemporaryDirectory(prefix="draft-interrupt-") as directory:
        work = Path(directory)
        source = work / "source.db"
        output = work / "copy.db"
        request = work / "draft.md"
        db = sqlite3.connect(source)
        db.executescript((here.parent / "src/schema.sql").read_text(encoding="utf-8"))
        db.close()
        before = hashlib.sha256(source.read_bytes()).digest()

        # Keep the transaction open long enough to observe its rollback journal.
        term = "- **КД** — Конструкторская документация"
        text = (here / "ST-002.md").read_text(encoding="utf-8")
        count = 25000
        request.write_text(text.replace(term, "\n".join(f"{term} {i}" for i in range(count))),
                           encoding="utf-8")
        command = [args.executable.resolve(), source, output, request]
        with subprocess.Popen(command, cwd=work) as process:
            try:
                deadline = time.monotonic() + 30
                while process.poll() is None:
                    if time.monotonic() >= deadline:
                        raise TimeoutError("No transaction observed in 30 seconds")
                    # Skip the short backup journal. Wait for a journal to persist.
                    journal = next(work.glob(".tmp*-journal"), None)
                    if journal is not None:
                        time.sleep(0.02)
                        try:
                            # The initial backup targets an empty file. Only a
                            # later transaction has original pages to journal.
                            if journal.stat().st_size > 4096 and not output.exists():
                                process.kill()
                                break
                        except FileNotFoundError:
                            pass
                    time.sleep(0.002)
            finally:
                if process.poll() is None:
                    process.kill()
            if process.wait() != -signal.SIGKILL or output.exists():
                raise RuntimeError("Missed the transaction window")

        if not any(work.glob(".tmp*-journal")) or hashlib.sha256(source.read_bytes()).digest() != before:
            raise RuntimeError("Expected an interrupted staging copy and an intact source")

        subprocess.run(command, cwd=work, check=True)
        db = sqlite3.connect(output.as_uri() + "?mode=ro", uri=True)
        counts = [db.execute(f"SELECT COUNT(*) FROM {table}").fetchone()[0] for table in (
            "documents", "document_bodies", "document_terms", "document_sections",
            "document_related_docs", "document_change_log")]
        db.close()
        if counts != [1, 1, count + 1, 2, 2, 2] or hashlib.sha256(source.read_bytes()).digest() != before:
            raise RuntimeError("Replay changed the source or produced incorrect row counts")
        print("SIGKILL and replay passed. Row counts:", counts)


if __name__ == "__main__":
    main()
