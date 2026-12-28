"""Line-preserving stdio tap and deterministic loopback provider. Only synthetic pilot data."""
import json
import os
import re
import subprocess
import sys
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path


def log(file, **fields):
    with open(file, "a", encoding="utf-8") as out:
        out.write(json.dumps(dict(ms=time.monotonic_ns() // 1_000_000, **fields)) + "\n")


def forward(trace, binary, workspace):
    child = subprocess.Popen([binary, "--workspace", workspace], stdin=subprocess.PIPE, stdout=subprocess.PIPE)
    pending = {}

    def copy(source, dest, inbound):
        for line in source:
            data = json.loads(line)
            if inbound:
                method = data.get("method")
                params = data.get("params", {})
                fields = dict(method=method, request_bytes=len(line), pid=os.getpid())
                if method == "initialize":
                    fields.update(
                        client=params["clientInfo"].get("version"), protocol=params["protocolVersion"],
                        apps=params["capabilities"].get("extensions", {}).get("io.modelcontextprotocol/ui"),
                    )
                if method == "tools/call":
                    args = params.get("arguments", {})
                    fields.update(tool=params["name"], section=args.get("section"), server_pid=child.pid)
                    if params["name"] in ("rdgen_propose", "rdgen_preview", "rdgen_submit"):
                        fields.update(mode=args.get("mode"), change_ids=[c["id"] for c in args["changes"]])
                if method == "resources/read":
                    fields.update(uri=params.get("uri"))
                if "id" in data:
                    pending[data["id"]] = fields
                else:
                    log(trace, **fields)
            elif "id" in data:
                fields = pending.pop(data["id"], {})
                result = data.get("result") or {}
                fields.update(response_bytes=len(line), error="error" in data or bool(result.get("isError")))
                if fields.get("tool") in ("rdgen_view", "rdgen_preview", "rdgen_submit", "rdgen_status") and not fields["error"]:
                    payload = result.get("structuredContent") or json.loads(result["content"][0]["text"])
                    if fields["tool"] == "rdgen_view":
                        fields["proposal_ids"] = [c["id"] for c in payload.get("proposals", [])]
                    else:
                        fields.update(state=payload.get("state"), phase=payload.get("phase"))
                if "tools" in result:
                    fields["tools"] = [t["name"] for t in result["tools"]]
                if "contents" in result:
                    fields["mime"] = result["contents"][0].get("mimeType")
                if fields.get("error"):
                    try:
                        fields["code"] = json.loads(result["content"][0]["text"])["code"]
                    except (KeyError, IndexError, ValueError):
                        fields["code"] = data.get("error", {}).get("code")
                log(trace, **fields)
            dest.write(line)
            dest.flush()
        dest.close()

    thread = threading.Thread(target=copy, args=(child.stdout, sys.stdout.buffer, False), daemon=True)
    thread.start()
    try:
        copy(sys.stdin.buffer, child.stdin, True)
    finally:
        child.wait(timeout=10)
        thread.join(timeout=3)


class Provider(BaseHTTPRequestHandler):
    def do_POST(self):
        raw = self.rfile.read(int(self.headers["Content-Length"]))
        request = json.loads(raw)
        tools = request.get("tools") or []
        names = [t["function"]["name"] for t in tools]
        names = [n for n in names if "rdgen" in n]
        messages = request.get("messages", [])
        results = [m for m in messages if m["role"] == "tool"]
        name = next((n for n in names if n.endswith("rdgen_open")), None)
        arguments = {"document": "ST-001", "section": "4.1"}
        if results:
            propose = next((n for n in names if n.endswith("rdgen_propose")), None)
            match = re.search(r'"session"\s*:\s*"([0-9a-f]{32})"', str(results[0].get("content")))
            name = propose if match and len(results) == 1 else None
            if name:
                arguments = {"session": match[1], "changes": [
                    {"id": "s4.1", "value": "Проверить комплектность по ведомости и указать редакцию каждого документа."},
                    {"id": "meta.title", "value": "Контроль комплекта документации"},
                ]}
        call = bool(name)
        delta = {"role": "assistant", "content": "ST-001 · Проверка комплекта документации"}
        if call:
            args = json.dumps(arguments)
            delta = {"role": "assistant", "tool_calls": [
                {"index": 0, "id": f"call_demo_{len(results)}", "type": "function",
                 "function": {"name": name, "arguments": args}}
            ]}
        finish = "tool_calls" if call else "stop"
        text = json.dumps(request, ensure_ascii=False)
        log(self.server.trace, provider="loopback fixture", model=request.get("model"), request_bytes=len(raw),
            rdgen_tools=names, schema_bytes=len(json.dumps([t for t in tools if t["function"]["name"] in names]).encode()),
            tool_results=len(results), has_body="Сверить состав комплекта" in text,
            has_html="<!doctype html" in text.lower(), has_uri="ui://rdgen/editor" in text,
            has_meta="mcpApp" in text, has_structured="structuredContent" in text, finish=finish, requested_tool=name)
        stream = request.get("stream")
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream" if stream else "application/json")
        self.end_headers()
        base = dict(id="chatcmpl-demo", model=request["model"], created=int(time.time()))
        if stream:
            for chunk, reason in [(delta, None), ({}, finish)]:
                choice = dict(index=0, delta=chunk, finish_reason=reason)
                packet = dict(**base, object="chat.completion.chunk", choices=[choice])
                self.wfile.write(("data: " + json.dumps(packet) + "\n\n").encode())
            self.wfile.write(b"data: [DONE]\n\n")
        else:
            choice = dict(index=0, message=delta, finish_reason=finish)
            self.wfile.write(json.dumps(dict(**base, object="chat.completion", choices=[choice])).encode())


if __name__ == "__main__":
    if sys.argv[1] == "tap":
        forward(*sys.argv[2:])
    else:
        with ThreadingHTTPServer(("127.0.0.1", int(sys.argv[2])), Provider) as server:
            server.trace = Path(sys.argv[3])
            server.serve_forever()
