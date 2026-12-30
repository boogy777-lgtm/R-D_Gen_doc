"""Linux probe using @opencode/cli-linux-x64 2.6.7 and a scripted local model.

Run in a graphical test session with OpenCode, rdgen (beside rdgen-desktop) and release.json.
Only the supplied synthetic test job is supported. No account or real model is used.
"""
from hashlib import sha256
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import threading
import time

MODEL = "localprobe/probe"
COMMAND = "rdgen run --request release.json --json"
INSPECT = "rdgen inspect --input docs/ST-001.md --select body.sections,missing --json"
RUN = "rdgen run --request .rdgen/job.json --json"
JOB = ".rdgen/job.json"
SCRIPTS = Path(__file__).resolve().parent / "codemode"
PROGRAM = """const r = await tools.shell({command:"rdgen run --request release.json --json"})
if (r.exitCode!==0 || r.truncated) return {exitCode:r.exitCode,error:r.output}
const result=JSON.parse(r.output)
return {ok:result.ok,doc_id:result.doc_id,revision:result.revision,md:result.files.md.path,docx:result.files.docx.path}"""


class Provider(BaseHTTPRequestHandler):
    def do_POST(self):
        if self.path != "/v1/chat/completions":
            self.send_error(404)
            return
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        tools = [item["function"]["name"] for item in body.get("tools", [])]
        result = next((msg["content"] for msg in reversed(body["messages"]) if msg["role"] == "tool"), None)
        first = not self.server.calls
        self.server.calls.append((tools, result))
        if first and tools == ["execute"]:
            call = {"index": 0, "type": "function", "id": "call_rdgen_01",
                    "function": {"name": "execute", "arguments": json.dumps({"code": self.server.program})}}
            msg = {"role": "assistant", "tool_calls": [call]}
            finish = "tool_calls"
        else:
            msg = {"role": "assistant", "content": "Test completed"}
            finish = "stop"
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        for delta, reason in [(msg, None), ({}, finish)]:
            chunk = {"id": "chatcmpl-rdgen", "object": "chat.completion.chunk",
                     "created": int(time.time()), "model": "probe",
                     "choices": [{"index": 0, "delta": delta, "finish_reason": reason}]}
            self.wfile.write(("data: " + json.dumps(chunk) + "\n\n").encode())
        self.wfile.write(b"data: [DONE]\n\n")


def check(opencode, rdgen, work, server, *, edit, detailed=False):
    server.calls = []
    server.program = (SCRIPTS / "edit.js.txt").read_text(encoding="utf-8") if edit else PROGRAM
    if detailed:
        server.program = server.program.replace("const pathsOnly = true", "const pathsOnly = false")
    actions = [INSPECT, RUN] if edit else [COMMAND]
    permission = {"*": "deny", "execute": "allow", "shell": {"*": "deny", **dict.fromkeys(actions, "allow")}}
    if edit:
        permission["edit"] = {"*": "deny", JOB: "allow", str(work / JOB): "allow"}
    home = work / "home"
    home.mkdir()
    url = f"http://127.0.0.1:{server.server_port}/v1"
    config = {
        "experimental": {"full_codemode": True},
        "enabled_providers": ["localprobe"], "model": MODEL, "small_model": MODEL,
        "provider": {"localprobe": {
            "npm": "@opencode/ai/providers/openai-compatible", "name": "Local probe",
            "options": {"baseURL": url},
            "models": {"probe": {"name": "probe", "tool_call": True,
                                 "limit": {"context": 65536, "output": 4096}}}}},
        "permission": permission,
        "snapshot": False, "autoupdate": False,
    }
    (work / "opencode.json").write_text(json.dumps(config), encoding="utf-8")
    env = {
        "HOME": str(home), "PATH": f"{rdgen.parent}:/usr/bin:/bin:/usr/local/bin",
        "SHELL": "/bin/bash", "LANG": "C.UTF-8", "OPENCODE_TEST_HOME": str(home),
        "NO_PROXY": "127.0.0.1,localhost", "HTTP_PROXY": "http://127.0.0.1:1",
        "HTTPS_PROXY": "http://127.0.0.1:1", "OPENCODE_MODELS_URL": url, "DO_NOT_TRACK": "1",
        **{"OPENCODE_DISABLE_" + key: "1" for key in
           ("MODELS_FETCH", "AUTOUPDATE", "DEFAULT_PLUGINS", "LSP", "CLAUDE_CODE", "SHARE", "TELEMETRY")},
    }
    if rdgen.name != "rdgen" or not rdgen.is_file():
        raise ValueError("Expected the built Linux rdgen binary")
    args = [opencode, "run", "--standalone", "--format", "json", "--title", "RDGEN QA",
            "--model", MODEL, "Test the synthetic isolated ST release."]
    editor = subprocess.Popen([rdgen.with_name("rdgen-desktop"), "--workspace", work],
                              cwd=work, env={**os.environ, "RUNE_CPU_FIRST": "only"})
    try:
        until = time.monotonic() + 45
        while subprocess.run([rdgen, "schema", "--json"], cwd=work, capture_output=True, timeout=5).returncode:
            if editor.poll() is not None or time.monotonic() >= until:
                raise RuntimeError("The test editor did not open the workspace")
            time.sleep(0.1)
        started = time.monotonic()
        run = subprocess.run(args, cwd=work, env=env, capture_output=True, timeout=90)
    finally:
        if editor.poll() is None:
            editor.kill()
        editor.wait()
    elapsed = round(1000 * (time.monotonic() - started))
    if run.returncode:
        raise RuntimeError(run.stderr.decode()[-1500:])
    events = [json.loads(line) for line in run.stdout.splitlines()]
    steps = [e["part"] for e in events if e["type"] == "tool_use"]
    if len(steps) != 1 or steps[0]["tool"] != "execute" or len(server.calls) != 2:
        raise ValueError(f"Expected one execute and two model requests. Observed {server.calls}")
    state = steps[0]["state"]
    nested = state["metadata"]["metadata"]["toolCalls"]
    expected = [{"tool": "shell", "status": "completed", "input": {"command": COMMAND}}]
    if edit:
        content = (work / JOB).read_text(encoding="utf-8")
        if len(json.loads(content)["ops"]) != 6:
            raise ValueError("Expected a single batch of six operations")
        expected = [
            {"tool": "shell", "status": "completed", "input": {"command": INSPECT}},
            {"tool": "write", "status": "completed", "input": {"path": JOB, "content": content}},
            {"tool": "shell", "status": "completed", "input": {"command": RUN, "timeout": 60000}},
        ]
    if state["status"] != "completed" or nested != expected or server.calls[-1][1] != state["output"]:
        raise ValueError("Code Mode did not deliver the expected tool calls and response")
    output = json.loads(state["output"])
    folder = "out/ST-001-r2" if edit else "out/ST-001-r1"
    manifest = json.loads((work / folder / "manifest.json").read_bytes())
    expected_output = {"doc_id": "ST-001", "revision": "1"}
    if detailed:
        expected_output["files"] = manifest["files"]
    elif not edit:
        expected_output["ok"] = True
    for ext in ["md", "docx"]:
        name = f"{folder}/ST-001.{ext}"
        if not detailed:
            expected_output[ext] = name
        artifact = {"path": name, "sha256": sha256((work / name).read_bytes()).hexdigest()}
        if manifest["files"][ext] != artifact:
            raise ValueError(f"Unexpected {ext} checksum")
    if output != expected_output or manifest["missing"]:
        raise ValueError("Unexpected release result")
    print(json.dumps({"scenario": "edit" if detailed else "edit-paths" if edit else "create", "execute": 1,
                      "calls": [step["tool"] for step in nested], "retries": 0, "wall_ms": elapsed,
                      "execute_ms": state["time"]["end"] - state["time"]["start"],
                      "response_bytes": len(state["output"].encode()), "result": output}))
    return work / folder


def examples(opencode, rdgen, fixture, root, server):
    create, edit = root / "create", root / "edit"
    create.mkdir()
    (create / "release.json").write_bytes(fixture.read_bytes())
    first = check(opencode, rdgen, create, server, edit=False)
    original = (first / "ST-001.md").read_text(encoding="utf-8")
    for remove, replace in (
        ("Проверка комплекта документации", "Исходное название"),
        ("Комплекты проектной документации.", "Исходная область."),
        ("Проверить комплектность перед передачей документации.", "Исходная цель."),
        ("- **ЛРИ** — Лист регистрации изменений\n", ""),
        ("## 4.1 Сверка\n\nСверить состав комплекта с ведомостью.\n\n", ""),
    ):
        if original.count(remove) != 1:
            raise ValueError("Unexpected ST fixture")
        original = original.replace(remove, replace)
    (edit / "docs").mkdir(parents=True)
    (edit / ".rdgen").mkdir()
    source = edit / "docs/ST-001.md"
    source.write_bytes(original.encode())
    second = check(opencode, rdgen, edit, server, edit=True)
    full = root / "full"
    (full / "docs").mkdir(parents=True)
    (full / ".rdgen").mkdir()
    (full / "docs/ST-001.md").write_bytes(original.encode())
    detailed = check(opencode, rdgen, full, server, edit=True, detailed=True)
    for name in ("ST-001.md", "ST-001.docx"):
        if (second / name).read_bytes() != (detailed / name).read_bytes():
            raise ValueError(f"Different content for {name}")
    if source.read_bytes() != original.encode():
        raise ValueError("Release modified the input Markdown")
    subprocess.run([sys.executable, SCRIPTS / "check_edit.py", second / "ST-001.md",
                    second / "ST-001.docx"], check=True)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as work, ThreadingHTTPServer(("127.0.0.1", 0), Provider) as server:
        threading.Thread(target=server.serve_forever, daemon=True).start()
        try:
            examples(*(Path(arg).resolve() for arg in sys.argv[1:]), Path(work), server)
        finally:
            server.shutdown()
