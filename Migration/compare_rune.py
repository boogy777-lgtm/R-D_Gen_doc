"""Pair PRs 15/18/22 and HEAD on one host. Needs full git history. No checkout changes."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import shutil
import subprocess
import tempfile
import zipfile

from rune_probe import probe

ROOT = Path(__file__).resolve().parents[1]
DESKTOP = Path("rust/crates/rdgen-desktop")
PROBE = DESKTOP / "src/desktop/tests/timing.rs"
BASES = {
    "pr15": "e41b54b07a9fbb051091f10b6c800e76e9e2dfe1",
    "pr18": "ed95d2df5d8cae7ff951b4f9a563c9fb613a54d1",
    "pr22": "506c6295a82871eb8418ffb1583ab88d03178703",
}


def harness(root):
    """Use one timing module, with stats_alloc from the current lock, even on PR15."""
    probe_path = root / PROBE
    probe_path.parent.mkdir(exist_ok=True)
    shutil.copyfile(ROOT / PROBE, probe_path)
    tests = probe_path.parent.with_suffix(".rs")
    code = tests.read_text(encoding="utf-8")
    if "mod timing;" not in code:
        tests.write_text("mod timing;\n" + code, encoding="utf-8")
    manifest = root / DESKTOP / "Cargo.toml"
    cargo = manifest.read_text(encoding="utf-8")
    if "stats_alloc =" in cargo:
        return
    manifest.write_text(cargo.replace("[dev-dependencies]", '[dev-dependencies]\nstats_alloc = "0.1.10"'),
                        encoding="utf-8")
    block, = [b for b in (ROOT / "rust/Cargo.lock").read_text().split("[[package]]")
              if 'name = "stats_alloc"' in b]
    lock = root / "rust/Cargo.lock"
    packages = lock.read_text().split("[[package]]")
    i, = [i for i, b in enumerate(packages) if 'name = "rdgen-desktop"' in b]
    packages[i] = packages[i].replace(' "storage",', ' "stats_alloc",\n "storage",')
    j, = [j for j, b in enumerate(packages) if 'name = "storage"' in b]
    packages.insert(j, block)
    lock.write_text("[[package]]".join(packages), encoding="utf-8", newline="\n")


def build(work, tag, sha, env, evidence):
    root = work / tag
    archive = work / f"{tag}.zip"
    subprocess.run(["git", "archive", "--format=zip", f"--output={archive}", sha,
                    "Assets", "Migration/fixtures", "rust"], cwd=ROOT, check=True)
    with zipfile.ZipFile(archive) as source:
        source.extractall(root)
    harness(root)
    # A path dependency with identical name/version can otherwise be considered
    # fresh across two checkout paths. Retain only external dependency artifacts.
    subprocess.run(["cargo", "clean", "--profile", "test", "--workspace", "--locked"],
                   env=env, cwd=root / "rust", check=True)
    lines = subprocess.check_output(
        ["cargo", "test", "--locked", "--no-run", "-p", "rdgen-desktop", "--bin",
         "rdgen-desktop", "--message-format=json-render-diagnostics"],
        env=env, cwd=root / "rust", text=True, encoding="utf-8")
    local = [row for row in map(json.loads, lines.splitlines())
             if row.get("reason") == "compiler-artifact" and row["package_id"].startswith("path+")]
    stale = [row["target"]["name"] for row in local if row["fresh"]]
    if stale:
        raise RuntimeError(f"{tag}: cached local crates: {stale}")
    exe, = [row["executable"] for row in local
            if row.get("executable") and row["target"]["name"] == "rdgen-desktop"]
    with Path(exe).open("rb") as binary:
        digest = hashlib.file_digest(binary, "sha256").hexdigest()
    result = {"sha": sha, "test_sha256": digest,
              "rebuilt": sorted(row["target"]["name"] for row in local)}
    (evidence / f"{tag}-build.json").write_text(json.dumps(result, indent=2))
    # Later builds may reuse Cargo's output path. Keep each binary separate.
    return shutil.copy2(exe, root / Path(exe).name)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("destination", type=Path)
    parser.add_argument("--large", action="store_true", help="include the slow 5000-row case")
    parser.add_argument("--samples", type=int, default=20)
    args = parser.parse_args()
    args.destination.mkdir(parents=True, exist_ok=False)
    head = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip()
    versions = {**BASES, "current": head}
    settings = dict(CARGO_PROFILE_DEV_DEBUG="0", CARGO_PROFILE_TEST_DEBUG="0",
                    CARGO_INCREMENTAL="0")
    env = dict(os.environ, **settings)
    bench = Path(os.environ.get("RDGEN_BENCH_TARGET_DIR", ROOT / "rust/target/rune-comparison"))
    env["CARGO_TARGET_DIR"] = str(bench.resolve())
    info = {"versions": versions, "profile": "test", "env": settings,
            "platform": platform.platform(), "cpu": platform.processor(),
            "rustc": subprocess.check_output(["rustc", "-vV"], text=True).strip(),
            "probe_sha256": hashlib.sha256((ROOT / PROBE).read_bytes()).hexdigest()}
    (args.destination / "host.json").write_text(json.dumps(info, indent=2))
    sizes = [0, 200, 1000] + ([5000] if args.large else [])
    with tempfile.TemporaryDirectory() as work:
        binaries = {tag: build(Path(work), tag, sha, env, args.destination)
                    for tag, sha in versions.items()}
        reports = {}
        for tag, exe in binaries.items():
            dest = args.destination / tag
            print(f"Rune test profile, {tag}, {versions[tag]}", flush=True)
            probe(exe, dest, args.samples, sizes)
            reports[tag] = json.loads((dest / "summary.json").read_text())
        for size in sizes:
            hashes = {v[str(size)]["input_sha256"] for v in reports.values()}
            if len(hashes) != 1:
                raise RuntimeError(f"Different source Markdown for {size} children")
        (args.destination / "summary.json").write_text(json.dumps(reports, indent=2))


if __name__ == "__main__":
    main()
