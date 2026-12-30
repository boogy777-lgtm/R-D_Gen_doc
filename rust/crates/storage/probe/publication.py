"""Linux probe. Use a disposable workspace and the real Rust CLI (no test hooks).

The per-process file limit simulates quota exhaustion, without filling a disk.
Run as an ordinary user for an actual directory permission failure.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import resource
import signal
import subprocess
import tempfile

FIXTURES = Path(__file__).resolve().parents[4] / "Migration" / "fixtures"


def limit_file(kill, limit=4096):
    signal.signal(signal.SIGXFSZ, signal.SIG_DFL if kill else signal.SIG_IGN)
    resource.setrlimit(resource.RLIMIT_FSIZE, (limit, limit))


def invoke(binary, root, *args, fault=None, limit=4096):
    before = None
    if fault in ("kill", "limit"):
        before = lambda: limit_file(fault == "kill", limit)
    return subprocess.run([binary, *args, "--json"], cwd=root, preexec_fn=before,
                          capture_output=True, timeout=30)


def success(result):
    result.check_returncode()
    reply = json.loads(result.stdout)
    if not reply["ok"]:
        raise RuntimeError(reply)
    return reply


def probe(binary, root, mode, fault):
    job = json.loads((FIXTURES / "release.json").read_text(encoding="utf-8"))
    docs = root / "docs"
    docs.mkdir()
    dest = root / job["output"]["dir"]
    dest.parent.mkdir()
    input_path = docs / "ST-001.md"
    original = (FIXTURES / "reference" / "ST-001.md").read_bytes()
    if mode == "update":
        input_path.write_bytes(original)
        read = success(invoke(binary, root, "inspect", "--input", "docs/ST-001.md"))
        job["source"] = {"file": "docs/ST-001.md", "if_match": read["etag"]}
        job["ops"] = []
        job["output"] = {"mode": "update", "formats": ["md"]}
    job["ops"].append({"op": "set", "field": "body.scope", "value": "контроль " * 2048 + "конец"})
    (root / "job.json").write_text(json.dumps(job), encoding="utf-8")
    directory = docs if mode == "update" else dest.parent
    args = ("--request", "job.json")
    if fault == "denied":
        directory.chmod(0o555)
    try:
        error = invoke(binary, root, "run", *args, fault=fault)
    finally:
        if fault == "denied":
            directory.chmod(0o755)
    if fault == "kill":
        if error.returncode != -signal.SIGXFSZ:
            raise RuntimeError(f"SIGXFSZ not observed: {error}")
    elif error.returncode != 5 or json.loads(error.stdout)["errors"][0]["code"] != "STORAGE_ERROR":
        raise RuntimeError(f"Expected OS I/O failure: {error}")
    if dest.exists() or (mode == "update" and input_path.read_bytes() != original):
        raise RuntimeError("Partial publication or changed input")
    retry = success(invoke(binary, root, "run", *args))
    if (retry != success(invoke(binary, root, "status", *args)) or
            retry != success(invoke(binary, root, "run", *args))):
        raise RuntimeError("Retry was not idempotent")
    for item in retry["files"].values():
        if hashlib.sha256((root / item["path"]).read_bytes()).hexdigest() != item["sha256"]:
            raise RuntimeError("Result digest mismatch")
    if mode == "update" and (root / retry["backup"]["path"]).read_bytes() != original:
        raise RuntimeError("Backup differs from original")
    return {"mode": mode, "fault": fault, "exit": error.returncode,
            "retry": retry["state"], "replay_unchanged": True, "partial_publication": False}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    binary = parser.parse_args().binary.resolve(strict=True)
    if os.geteuid() == 0:
        parser.error("Use an unprivileged user to verify permission denial.")
    results = []
    for mode in ("release", "update"):
        for fault in ("kill", "limit", "denied"):
            with tempfile.TemporaryDirectory(prefix="rdgen-publication-") as directory:
                results.append(probe(binary, Path(directory), mode, fault))
    print(json.dumps(results, indent=2))


if __name__ == "__main__":
    main()
