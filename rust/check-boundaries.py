"""Validate the actual resolved Cargo graph, including transitive CLI dependencies."""
import subprocess

def dependencies(name, *features):
    lines = subprocess.check_output(
        ["cargo", "tree", "--locked", "--edges", "normal,build", "--prefix", "none",
         "--format", "{p}", "--target", "all", "-p", name, *features], text=True)
    return {line.split()[0] for line in lines.splitlines() if line.strip()}


for package, forbidden in {
    "rdgen": {"apple-kit", "rdgen-desktop", "wgpu", "winit", "ash", "glutin"},
    "rdgen-mcp": {"apple-kit", "rdgen-desktop", "wgpu", "winit", "ash", "glutin"},
    "bootstrap": {"rdgen", "rdgen-desktop", "apple-kit", "document-io", "editor", "word"},
    "document-io": {"rdgen", "rdgen-desktop", "apple-kit", "draft-db", "rusqlite"},
    "editor": {"document-io", "rdgen", "storage", "word", "markdown", "apple-kit", "draft-db"},
    "document-core": {"document-io", "editor", "word", "storage", "rdgen", "markdown", "apple-kit", "draft-db", "rusqlite"},
}.items():
    bad = [name for name in dependencies(package) if name in forbidden or name.startswith("rune")]
    if bad:
        raise SystemExit(f"{package} imports {bad}")
    print(f"{package} OK")

# Only the standalone transport may bring the native Rune approval window.
# It still cannot depend on the desktop application or run its startup.
standalone = dependencies("rdgen-mcp", "--features", "standalone")
if "rdgen-approval" not in standalone or "rdgen-desktop" in standalone:
    raise SystemExit("standalone MCP must embed approval without the desktop application")
forbidden = {"rdgen", "rdgen-desktop", "rdgen-mcp", "bootstrap", "storage",
             "document-io", "editor", "word", "draft-db", "rusqlite"}
bad = forbidden.intersection(dependencies("rdgen-approval"))
if bad:
    raise SystemExit(f"native approval imports {sorted(bad)}")
print("standalone MCP and native approval OK")
