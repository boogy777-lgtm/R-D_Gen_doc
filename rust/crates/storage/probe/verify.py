"""Generate clean C# defaults and compare them to the Rust CLI in a temporary vault."""
import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile


HERE = Path(__file__).resolve().parent
SEED = HERE.parent / "src/obsidian-v1.json"
RESERVED = "_справочники/дисциплины/CON.md"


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
        raise RuntimeError("Recovered vault differs from C#")
    print(f"SIGXFSZ after {len(expected) - result['created']} files, "
          f"recovered {result['created']} files.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--refresh", action="store_true",
                        help="Replace the tracked snapshot with fresh C# output")
    args = parser.parse_args()
    root = HERE.parents[3]
    with tempfile.TemporaryDirectory(prefix="rdgen-index-") as scratch:
        tmp = Path(scratch)
        lib = tmp / "lib"
        lib.mkdir()
        for dll in ("AvaloniaApp.dll", "CommunityToolkit.Mvvm.dll", "YamlDotNet.dll"):
            shutil.copyfile(root / "bin/Debug/net10.0" / dll, lib / dll)
        for name in ("Probe.csproj", "Program.cs"):
            shutil.copyfile(HERE / (name + ".txt"), tmp / name)
        subprocess.run(["dotnet", "build", "Probe.csproj", "--source", "lib"],
                       cwd=tmp, check=True)
        sandbox = tmp / "bin/Debug/net10.0"
        probe = sandbox / ("Probe.exe" if os.name == "nt" else "Probe")
        docs = sandbox / "docs"
        reference = json.loads(subprocess.check_output([probe, "defaults"], cwd=sandbox))
        if os.name == "nt":
            # Never ask the legacy generator to write a reserved Windows device.
            if args.refresh:
                parser.error("Use Linux to refresh the snapshot from the C# generator")
            snapshot = json.loads(SEED.read_text(encoding="utf-8"))
            expected = {}
            for name, text in snapshot.items():
                text = text.replace("\n", "\r\n")
                if name.endswith(".md"):
                    text = text.rstrip("\r\n") + "\n"
                expected[name] = text.encode("utf-8-sig")
        else:
            generated = json.loads(subprocess.check_output([probe, "generate"], cwd=sandbox))
            if generated != reference:
                raise RuntimeError("C# generated rows differ from ReferenceData")
            expected = files(docs)
            # C# merges this discipline from ReferenceData at read time.
            expected.pop(RESERVED)
            snapshot = {p: text.decode("utf-8-sig").replace("\r\n", "\n")
                        for p, text in expected.items()}
            if args.refresh:
                SEED.write_text(json.dumps(snapshot, ensure_ascii=False, indent=2,
                                           sort_keys=True) + "\n", encoding="utf-8", newline="\n")
            if json.loads(SEED.read_text(encoding="utf-8")) != snapshot:
                raise RuntimeError("C# seed changed. Review it before running --refresh.")
            docs.rename(tmp / "reference")
        build = subprocess.check_output(
            ["cargo", "build", "--locked", "--message-format", "json", "--manifest-path",
             root / "rust/crates/rdgen/Cargo.toml"], cwd=sandbox)
        artifacts = (json.loads(line) for line in build.splitlines())
        binary = next(item["executable"] for item in artifacts
                      if item.get("executable") and item["target"]["name"] == "rdgen")
        command = [binary, "index", "--json"]
        preview = json.loads(subprocess.check_output(command, cwd=sandbox))
        if docs.exists():
            raise RuntimeError("Read-only index command wrote files")
        subprocess.run([*command, "--if-match", preview["etag"]], cwd=sandbox, check=True)
        got = files(docs)
        different = sorted(p for p in got.keys() | expected.keys()
                           if got.get(p) != expected.get(p))
        if different:
            raise RuntimeError(f"Different or missing files: {different}")
        if json.loads(subprocess.check_output([probe], cwd=sandbox)) != reference:
            raise RuntimeError("C# ReferenceDataService returned different rows")
        print(f"{len(got)} identical files. C# readback passed.",
              {k: len(rows) for k, rows in reference.items()})
        if os.name == "posix":
            check_interruption(binary, tmp / "interrupted", expected)


if __name__ == "__main__":
    main()
