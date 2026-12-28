"""Build the third-party inventory from the locked target graph, without fetching licenses."""
import json
from pathlib import Path
import shutil
import subprocess


def build_graph(metadata):
    """Follow all normal and build edges, including shared transitive crates."""
    graph = {node["id"]: node["deps"] for node in metadata["resolve"]["nodes"]}
    pending = list(metadata["workspace_members"])
    reachable = set()
    while pending:
        node = pending.pop()
        if node in reachable:
            continue
        reachable.add(node)
        for edge in graph[node]:
            if any(k["kind"] != "dev" for k in edge["dep_kinds"]):
                pending.append(edge["pkg"])
    return reachable


def notices(root: Path, target: str, dest: Path):
    # Include build and test dependencies in the inventory as a conservative superset.
    metadata = json.loads(subprocess.check_output(
        ["cargo", "metadata", "--locked", "--format-version", "1",
         "--filter-platform", target], cwd=root / "rust"
    ))
    dest.mkdir()
    production = build_graph(metadata)
    packages = []
    texts = {}
    for p in sorted(metadata["packages"], key=lambda p: (p["name"], p["version"])):
        if p["id"] in metadata["workspace_members"]:
            continue
        key = f'{p["name"]}-{p["version"]}'
        folder = Path(p["manifest_path"]).parent
        files = {f.name: f for f in folder.iterdir() if f.is_file() and
                 f.name.upper().startswith(("LICENSE", "LICENCE", "COPYING", "NOTICE", "OFL", "UNLICENSE"))}
        if p["license_file"]:
            file = folder / p["license_file"]
            files[file.name] = file
        if key == "docx-rs-0.4.22":
            # crates.io omits the repository root LICENSE. Taken from the exact
            # revision in docx-core/.cargo_vcs_info.json.
            vcs = json.loads((folder / ".cargo_vcs_info.json").read_bytes())
            if vcs["git"]["sha1"] != "f04cf8b47a925b2b6fff850dcb75069aae89dab4":
                raise ValueError("Check docx-rs license revision")
            files["LICENSE"] = Path(__file__).parent / "docx-rs-0.4.22-LICENSE"
        if (p["source"] or "").startswith("git+https://github.com/anomalyco/rune?"):
            repo = folder.parent.parent
            files["Rune/LICENSE"] = repo / "LICENSE"
            files["Rune/THIRD_PARTY_NOTICES.md"] = repo / "THIRD_PARTY_NOTICES.md"
            for f in (folder / "assets").rglob("*"):
                if f.is_file() and any(s in f.name.upper() for s in ("LICENSE", "NOTICE", "OFL.TXT")):
                    files[f.relative_to(folder).as_posix()] = f
        # Test-only instrumentation such as stats_alloc declares an SPDX
        # license in Cargo.toml but ships no text. Keep its inventory entry.
        # Missing text for any release/build dependency remains a hard error.
        test_only = p["id"] not in production
        if not files and (not test_only or not p["license"]):
            raise ValueError(f"No license text for {key}")
        indices = []
        for label, file in sorted(files.items()):
            notice = file.read_text(encoding="utf-8-sig").strip()
            if not notice:
                raise ValueError(f"Empty {key}/{label}")
            texts.setdefault(notice, []).append(f"{key}/{label}")
            indices.append(label)
        packages.append(dict(package=key, license=p["license"], source=p["source"],
                             testOnly=test_only, notices=indices))
    (dest / "packages.json").write_text(json.dumps(packages, indent=2), encoding="utf-8")
    with (dest / "THIRD-PARTY-NOTICES.txt").open("w", encoding="utf-8", newline="\n") as out:
        for text, labels in texts.items():
            out.write("\n".join(labels) + "\n\n" + text + "\n\n" + "=" * 70 + "\n\n")
    rustdoc = Path(subprocess.check_output(["rustc", "--print", "sysroot"], text=True).strip())
    copyright_file = rustdoc / "share/doc/rust/COPYRIGHT-library.html"
    if copyright_file.is_file():
        shutil.copyfile(copyright_file, dest / "Rust-stdlib-COPYRIGHT.html")
    print(f"Collected {len(packages)} package records and "
          f"{sum(bool(p['notices']) for p in packages)} sets of notices for {target}")
