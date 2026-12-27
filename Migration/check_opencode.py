"""Linux probe using @opencode/cli-linux-x64 2.6.7 and a scripted local model.

Run with Python 3.10+ and pass the OpenCode binary, rdgen binary and release.json.
Only the supplied synthetic test job is supported. No account or real model is used.
"""
from hashlib import sha256
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import threading
import time

MODEL = "localprobe/probe"
COMMAND = "rdgen run --request release.json --json"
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
                    "function": {"name": "execute", "arguments": json.dumps({"code": PROGRAM})}}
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


def check(opencode, rdgen, fixture, work, server):
    home = work / "home"
    home.mkdir()
    (work / "release.json").write_bytes(fixture.read_bytes())
    url = f"http://127.0.0.1:{server.server_port}/v1"
    config = {
        "experimental": {"full_codemode": True},
        "enabled_providers": ["localprobe"], "model": MODEL, "small_model": MODEL,
        "provider": {"localprobe": {
            "npm": "@opencode/ai/providers/openai-compatible", "name": "Local probe",
            "options": {"baseURL": url},
            "models": {"probe": {"name": "probe", "tool_call": True,
                                 "limit": {"context": 65536, "output": 4096}}}}},
        "permission": {"*": "deny", "execute": "allow", "shell": {"*": "deny", COMMAND: "allow"}},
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
    started = time.monotonic()
    run = subprocess.run(args, cwd=work, env=env, capture_output=True, timeout=90)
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
    if state["status"] != "completed" or nested != expected or server.calls[-1][1] != state["output"]:
        raise ValueError("Code Mode did not deliver the expected shell result")
    output = json.loads(state["output"])
    manifest = json.loads((work / "out/ST-001-r1/manifest.json").read_bytes())
    expected_output = {"ok": True, "doc_id": "ST-001", "revision": "1"}
    for ext in ["md", "docx"]:
        name = f"out/ST-001-r1/ST-001.{ext}"
        expected_output[ext] = name
        artifact = {"path": name, "sha256": sha256((work / name).read_bytes()).hexdigest()}
        if manifest["files"][ext] != artifact:
            raise ValueError(f"Unexpected {ext} checksum")
    if output != expected_output or manifest["missing"]:
        raise ValueError("Unexpected release result")
    print(json.dumps({"execute": 1, "shell": 1, "retries": 0, "wall_ms": elapsed,
                      "execute_ms": state["time"]["end"] - state["time"]["start"],
                      "response_bytes": len(state["output"].encode()), "result": output}))


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as work, ThreadingHTTPServer(("127.0.0.1", 0), Provider) as server:
        server.calls = []
        threading.Thread(target=server.serve_forever, daemon=True).start()
        try:
            check(*(Path(arg).resolve() for arg in sys.argv[1:]), Path(work), server)
        finally:
            server.shutdown()
