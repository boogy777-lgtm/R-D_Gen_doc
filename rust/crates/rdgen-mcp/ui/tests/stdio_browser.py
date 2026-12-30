"""Use an isolated Chromium frame and the actual stdio server with no native writes.

The frame boundary is a fixture transport. This is supplementary evidence, not
an OpenCode or DSH run. Requires Playwright, Chromium and both desktop and MCP executables.
"""
import argparse
from contextlib import contextmanager
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time

from playwright.sync_api import expect, sync_playwright
from sandbox import HTML, TYPES, XSS, mount

MIME = "text/html;profile=mcp-app"
URI = "ui://rdgen/editor"
DOC = {"document": "ST-001", "section": "4.1"}


def encode(obj):
    return json.dumps(obj, ensure_ascii=False, separators=(",", ":")).encode() + b"\n"


def digest(data):
    return hashlib.sha256(data).hexdigest()


def snapshot(root):
    return {f.relative_to(root).as_posix(): digest(f.read_bytes()) for f in root.rglob("*") if f.is_file()}


class Connection:
    def __init__(self, process):
        self.process = process
        self.trace = []

    def rpc(self, method, params, origin="test"):
        sequence = len(self.trace) + 1
        raw = encode({"jsonrpc": "2.0", "id": sequence, "method": method, "params": params})
        t0 = time.perf_counter_ns()
        self.process.stdin.write(raw)
        self.process.stdin.flush()
        result = self.process.stdout.readline()
        elapsed = (time.perf_counter_ns() - t0) / 1e6
        reply = json.loads(result)
        assert reply["id"] == sequence and "error" not in reply, reply.get("error")
        self.trace.append({
            "sequence": sequence, "caller": origin, "method": method, "tool": params.get("name"),
            "bytes_out": len(raw), "bytes_in": len(result), "elapsed_ms": round(elapsed, 3),
            "isError": reply["result"].get("isError", False),
        })
        return reply["result"]

    def connect(self):
        init = self.rpc("initialize", {
            "clientInfo": {"name": "rdgen-test", "version": "1"}, "protocolVersion": "2025-11-25",
            "capabilities": {"extensions": {"io.modelcontextprotocol/ui": {"mimeTypes": [MIME]}}}
        })
        self.process.stdin.write(encode({"jsonrpc": "2.0", "method": "notifications/initialized"}))
        self.process.stdin.flush()
        tools = {t["name"]: t for t in self.rpc("tools/list", {})["tools"]}
        assert tools["rdgen_open"]["_meta"]["ui"]["resourceUri"] == URI
        assert tools["rdgen_view"]["_meta"]["ui"]["visibility"] == ["app"]
        assert self.rpc("resources/list", {})["resources"][0]["uri"] == URI
        item = self.rpc("resources/read", {"uri": URI})["contents"][0]
        assert item["mimeType"] == MIME
        self.html = item["text"]
        assert self.html.replace("\r\n", "\n") == HTML, "Rebuild rdgen-mcp after the HTML changes."
        return init

    def call(self, name, args):
        return self.rpc("tools/call", {"name": name, "arguments": args}, "iframe")

    def driver(self, name, args):
        result = self.rpc("tools/call", {"name": name, "arguments": args}, "test")
        assert not result.get("isError"), result
        return json.loads(result["content"][0]["text"])

    def opened(self):
        self.initial = self.driver("rdgen_open", DOC)
        assert "Сверить состав" not in str(self.initial)
        return self.initial


def screenshot(page, q, output):
    height = min(880, q("body").evaluate("body => body.scrollHeight"))
    page.screenshot(path=output, clip={"x": 2, "y": 2, "width": 790, "height": height})


def exercise(browser, conn, source, out):
    home = source.parent.parent
    before = snapshot(home)
    page, q, errors = mount(browser, conn, html=conn.html, raw=True, theme="light")
    expect(q("#body")).to_have_value("Сверить состав комплекта с ведомостью.")
    expect(q("#meta")).to_contain_text("ST-001")
    start = len(conn.trace)
    for _ in range(5):
        for number in ("4", "4.1"):
            q(f'[data-section="{number}"]').click()
            expect(q(f'[data-section="{number}"]')).to_have_attribute("aria-current", "true")
    moves = conn.trace[start:]
    assert len(moves) == 10 and all(t["tool"] == "rdgen_view" and not t["isError"] for t in moves)
    assert page.evaluate("window.deliveries") == []
    conn.driver("rdgen_propose", {"session": conn.initial["session"], "changes": [
        {"id": "s4.1", "value": "Сверить состав комплекта с ведомостью до передачи документации."},
        {"id": "meta.title", "value": XSS}
    ]})
    q("#suggestions").click()
    q("#refresh").click()
    expect(q("#proposals")).to_contain_text(XSS)
    expect(q("img")).to_have_count(0)
    q("#proposals .comparison").last.get_by_text("Отклонить").click()
    rejected = snapshot(home)
    assert before == rejected
    q("#outline").click()
    expect(q("#suggested")).to_contain_text("до передачи")
    screenshot(page, q, out / "01-test-frame.png")
    q("#suggested button").click()
    q("#proposals").get_by_text("Принять").click()
    q("#outline").click()
    expect(q("#body")).to_have_value("Сверить состав комплекта с ведомостью до передачи документации.")
    q("#body").evaluate("e => e.setSelectionRange(0,7)")
    q("#ask").click()
    q("#question").fill("Достаточно?")
    packet = json.loads(q("#packet").input_value())
    assert packet == {"document": "ST-001", "revision": "1", "etag": conn.initial["etag"],
                      "fragment": "Сверить", "question": "Достаточно?"}
    expect(q("#send")).to_be_hidden()
    expect(q("#context")).to_be_hidden()
    expect(q("#delivery")).to_contain_text("Скопируйте")
    q("#cancel-question").click()
    q("#markdown").click()
    expect(q("#source")).to_contain_text("до передачи документации.")
    expect(q("#preview-release")).to_be_disabled()
    expect(q("#submit")).to_have_text("Сохранить черновик")
    q("#render summary").click()
    screenshot(page, q, out / "02-test-dry-run.png")
    preview = snapshot(home)
    assert before == preview

    # Simulate an external Markdown editor in the test directory only.
    source.write_bytes(source.read_bytes().replace("Сверить состав".encode(), "Сверить полный состав".encode()))
    external = snapshot(home)
    assert external != before
    q("#preview-save").click()
    expect(q("#conflict")).to_be_visible()
    q("#compare").click()
    expect(q("#versions")).to_contain_text("Сверить полный состав")
    expect(q("#versions")).to_contain_text("до передачи документации.")
    screenshot(page, q, out / "03-test-conflict.png")
    q("#discard-version").click()
    expect(q("#body")).to_have_value("Сверить полный состав комплекта с ведомостью.")
    q("#tab-checks").click()
    q("#preview-release").click()
    expect(q("#targets")).to_contain_text(".docx")
    expect(q("#targets")).to_contain_text("manifest.json")
    expect(q("#submit")).to_have_text("Выпустить Markdown и DOCX")
    screenshot(page, q, out / "04-test-release-preview.png")

    if source.with_suffix(".MD").exists() and not source.with_suffix(".MD").samefile(source):
        q("#tab-documents").click()
        q("#documents-list").get_by_text("docs/ST-001.MD", exact=False).click()
        expect(q("#title")).to_have_text("Другой файл")

    for kind in TYPES:
        q("#tab-documents").click()
        expect(q("#documents-list")).to_contain_text("ST-001")
        if not q("#kind").is_visible():
            q("#documents summary").click()
        q("#kind").select_option(kind)
        proposed = q("#code").input_value()
        assert proposed
        q("#create").click()
        if kind != TYPES[0]:
            q("#discard-yes").click()
        expect(q("#meta")).to_contain_text(proposed)
        q("#properties").click()
        q('[data-field="meta.title"]').fill("Документ " + kind)
        if kind == "ST":
            footer = q('textarea[data-field="meta.footer_text"]')
            footer.fill("Стандарт\nСТ-01")
            q("#outline").click()
            q("#properties").click()
            expect(footer).to_have_value("Стандарт\nСТ-01")
            division_codes = q('[data-field="meta.division_code"]')
            def choices():
                return division_codes.evaluate("e => Array.from(e.list.options, option => option.value)")
            assert "DCS" in choices() and "NNB" not in choices()
            q('[data-field="meta.department"]').fill("SD")
            assert "DCS" not in choices() and "NNB" in choices()
            division_codes.fill("NNB")
            q('[data-field="meta.division_enabled"]').check()
        expect(q("#title")).to_have_text("Документ " + kind)
        q("#outline").click()
        q("#markdown").click()
        expect(q("#source")).to_contain_text("Документ " + kind)
    assert snapshot(home) == external
    assert not any(t["tool"] == "rdgen_submit" for t in conn.trace)
    assert not page.evaluate("window.deliveries")
    assert not errors, errors
    methods = page.evaluate("window.methods")
    assert methods[:2] == ["ui/initialize", "ui/notifications/initialized"]
    assert set(methods) <= {"ui/initialize", "ui/notifications/initialized",
                            "ui/notifications/size-changed", "tools/call"}
    page.close()
    return {
        "test_transport": "Playwright sandboxed iframe with stdio, no real host or model",
        "browser": browser.version, "resource_sha256": digest(conn.html.encode()),
        "sections_navigated": len(moves), "tool_calls_per_navigation": 1,
        "navigation_response_bytes_including_framing": sum(r["bytes_in"] for r in moves),
        "ui_message_count": methods.count("ui/message"),
        "ui_context_count": methods.count("ui/update-model-context"),
        "ui_methods": methods, "unexpected_network_requests_or_console_messages": errors,
        "workspace_sha256": {"before": before, "after_rejection": rejected, "after_preview": preview,
                             "after_external_edit": external, "after_tests": snapshot(home)},
        "division_suggestions": ["RD → DCS", "SD → NNB"], "new_forms_dry_run": TYPES, "publication": "preview only", "trace": conn.trace
    }


@contextmanager
def editor(server, workspace):
    binary = server.with_name("rdgen-desktop" + server.suffix)
    probe = [server, "--cli", "schema", "--workspace", workspace, "--json"]

    def ready():
        result = subprocess.run(probe, capture_output=True, timeout=10)
        if result.returncode == 6 and b"APP_NOT_RUNNING" in result.stderr + result.stdout:
            return False
        result.check_returncode()
        schema = json.loads(result.stdout)
        assert schema["ok"] and "ST" in schema["types"]
        return True

    assert not ready(), "Disconnected client unexpectedly succeeded"
    with subprocess.Popen([binary, "--workspace", workspace], stdin=subprocess.DEVNULL,
                          stdout=subprocess.DEVNULL) as process:
        try:
            deadline = time.monotonic() + 45
            while not ready():
                if process.poll() is not None or time.monotonic() >= deadline:
                    raise RuntimeError("Editor did not become ready")
                time.sleep(0.15)
            yield binary
            assert process.poll() is None, "Editor exited during the browser test"
        finally:
            process.terminate()
            try:
                process.wait(timeout=5)
            except subprocess.TimeoutExpired:
                process.kill()
    assert not ready(), "Client remained connected after closing the editor"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--server", required=True, type=Path)
    parser.add_argument("--fixture", type=Path, default=Path(__file__).resolve().parents[5] / "Migration/mcp/ST-001.md")
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    args.out.mkdir(exist_ok=True, parents=True)
    with tempfile.TemporaryDirectory() as tmp, sync_playwright() as pw:
        source = Path(tmp) / "docs/ST-001.md"
        source.parent.mkdir()
        source.write_bytes(args.fixture.read_bytes())
        upper = source.with_suffix(".MD")
        if not upper.exists():
            upper.write_text(source.read_text(encoding="utf-8").replace(
                "title: Проверка комплекта документации", "title: Другой файл"), encoding="utf-8")
        server = args.server.resolve(strict=True)
        with editor(server, tmp) as binary:
            browser = pw.chromium.launch(executable_path=os.environ.get("RDGEN_CHROMIUM"))
            with subprocess.Popen([server, "--workspace", tmp], stdin=subprocess.PIPE,
                                  stdout=subprocess.PIPE) as process:
                try:
                    conn = Connection(process)
                    metadata = conn.connect()
                    report = exercise(browser, conn, source, args.out)
                    report["server"] = metadata["serverInfo"]
                    report["protocol"] = metadata["protocolVersion"]
                    report["server_sha256"] = digest(server.read_bytes())
                    report["desktop_sha256"] = digest(binary.read_bytes())
                    (args.out / "test-frame.json").write_text(json.dumps(report, indent=2), encoding="utf-8")
                    print("OK", len(conn.trace), "stdio requests")
                finally:
                    process.stdin.close()
                    try:
                        process.wait(timeout=5)
                    except subprocess.TimeoutExpired:
                        process.kill()
                        raise
                    finally:
                        browser.close()


if __name__ == "__main__":
    main()
