"""Check the resolved production graph. Tests may host the real service."""
import subprocess


def dependencies(name):
    lines = subprocess.check_output(
        ["cargo", "tree", "--locked", "--edges", "normal,build", "--prefix", "none",
         "--format", "{p}", "--target", "all", "-p", name], text=True)
    return {line.split()[0] for line in lines.splitlines() if line.strip()}


ui = {"apple-kit", "rdgen-desktop", "rdgen-approval", "wgpu", "winit", "ash", "glutin"}
domain = {"bootstrap", "document-core", "document-io", "editor", "word", "markdown",
          "storage", "draft-db", "rusqlite", "docx-rs", "rdgen-engine", "rdgen-service", "rmcp"}
for package, forbidden in {
    "rdgen": ui | domain,
    "rdgen-mcp": ui | domain,
    "rdgen-ipc": ui | domain,
    "rdgen-engine": ui | {"rdgen", "rdgen-mcp", "rdgen-service"},
    "rdgen-service": ui | {"rdgen", "rdgen-mcp"},
    "bootstrap": {"rdgen", "rdgen-desktop", "apple-kit", "document-io", "editor", "word"},
    "document-io": {"rdgen", "rdgen-desktop", "apple-kit", "draft-db", "rusqlite"},
    "editor": {"document-io", "rdgen", "storage", "word", "markdown", "apple-kit", "draft-db"},
    "document-core": {"document-io", "editor", "word", "storage", "rdgen", "markdown", "apple-kit", "draft-db", "rusqlite"},
}.items():
    bad = [name for name in dependencies(package) if name in forbidden or name.startswith("rune")]
    if bad:
        raise SystemExit(f"{package} imports {bad}")
    print(f"{package} OK")

bad = (domain | {"rdgen", "rdgen-desktop", "rdgen-mcp"}) & dependencies("rdgen-approval")
if bad:
    raise SystemExit(f"native approval imports {sorted(bad)}")
if not {"rdgen-service", "rdgen-engine", "rdgen-approval"} <= dependencies("rdgen-desktop"):
    raise SystemExit("The editor must own the document engine, MCP sessions and approval")
print("desktop host and native approval OK")
