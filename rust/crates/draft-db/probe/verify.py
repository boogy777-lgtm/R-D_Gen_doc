"""Check an isolated smoke database with the existing C# repository and Rust backup API."""
import argparse
import hashlib
from pathlib import Path
import shutil
import subprocess
import tempfile


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").digest()


def main():
    here = Path(__file__).resolve().parent
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--repo", type=Path)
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
        subprocess.run([*cargo, database, local], cwd=work, check=True)
        subprocess.run(["dotnet", executable, "seed", fixture], cwd=work, check=True)
        subprocess.run([*cargo, local, backup], cwd=work, check=True)
        local.rename(work / "seed.db")
        for suffix in ("-wal", "-shm", "-journal"):
            if Path(str(local) + suffix).exists():
                raise RuntimeError("Unexpected SQLite sidecar after probe exit")
        shutil.copyfile(backup, local)
        subprocess.run(["dotnet", executable, "read", fixture], cwd=work, check=True)
    if digest(database) != before:
        raise RuntimeError("Smoke database changed during verification")
    print("C# -> Rust snapshot -> C# passed. Original smoke database unchanged.")


if __name__ == "__main__":
    main()
