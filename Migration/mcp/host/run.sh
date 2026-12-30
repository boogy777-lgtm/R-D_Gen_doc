#!/usr/bin/env bash
# The real OpenCode server must stay alive between the tool call and the GUI.
set -euo pipefail
export LC_ALL=C.UTF-8
root=$(realpath "$1")
mkdir -p "$2"
proof=$(realpath "$2")
here=$(realpath "$(dirname "$0")")
server=$(realpath "${RDGEN_MCP:-rust/target/debug/rdgen-mcp}")
editor=$(realpath "$(dirname "$server")/rdgen-desktop")
cli="$root/app/usr/share/opencode/opencode-cli"
desktop="$root/app/usr/bin/opencode"
profile=$(mktemp -d)
export HOME="$profile"
export XDG_CONFIG_HOME="$HOME/.config" XDG_STATE_HOME="$HOME/.local/state" XDG_DATA_HOME="$HOME/.local/share" XDG_CACHE_HOME="$HOME/.cache"
export OPENCODE_DISABLE_AUTOUPDATE=true OPENCODE_DISABLE_MODELS_FETCH=true
export OPENCODE_SERVER_PASSWORD="$(python3 -c 'import secrets;print(secrets.token_urlsafe())')"
export LP_NUM_THREADS=3 RAYON_NUM_THREADS=3
workspace="$HOME/project"
mkdir -p "$workspace/docs" "$XDG_CONFIG_HOME/opencode"
cleanup() {
  for pid in "${gui:-}" "${host:-}" "${provider:-}" "${editor_pid:-}"; do
    if [[ -n "$pid" ]]; then kill "$pid" 2>/dev/null || true; fi
  done
  wait || true
  rm -rf "$profile"
}
trap cleanup EXIT
cp "$here/../ST-001.md" "$workspace/docs/"
"$editor" --workspace "$workspace" > "$proof/editor.log" 2>&1 & editor_pid=$!
for i in {1..120}; do
  kill -0 "$editor_pid"
  if timeout 10s "$server" --cli schema --workspace "$workspace" --json > "$HOME/schema.json" 2> "$HOME/schema.log"; then
    break
  fi
  sleep 0.25
done
test -s "$HOME/schema.json"
jq -e '.ok and (.types | index("ST") != null)' "$HOME/schema.json" >/dev/null
# Keep the editor running but outside the OpenCode screenshot and OCR area.
for win in $(xdotool search --onlyvisible --pid "$editor_pid" 2>/dev/null || true); do
  xdotool windowmove "$win" 1700 0
done
engine="$XDG_STATE_HOME/co.anomaly.opencode/browser-engine"
mkdir -p "$engine"
if [[ -d "$root/engine" ]]; then cp -a "$root/engine" "$engine/158.0.7.76"; fi
cd "$workspace"
"$cli" --version | tee "$proof/version.txt"
provider_port=4149
url=http://127.0.0.1:4148
jq -n --arg py "$(command -v python3)" --arg adapter "$here/adapter.py" --arg server "$server" \
      --arg log "$proof/stdio.jsonl" --arg workspace "$workspace" --arg endpoint "http://127.0.0.1:$provider_port/v1" '{
  model:"offline/rdgen-lab", small_model:"offline/rdgen-lab",enabled_providers:["offline"],
  provider:{offline:{name:"Offline",npm:"@ai-sdk/openai-compatible",options:{baseURL:$endpoint,apiKey:"test-only"},
    models:{"rdgen-lab":{name:"rdgen-lab",limit:{context:65536,output:1024},tool_call:true}}}},
  experimental:{mcp_apps:true},permission:{"demo_rdgen_*":"allow"},
  mcp:{servers:{demo:{type:"local",command:[$py,$adapter,"tap",$log,$server,$workspace],codemode:false,protocol:"legacy"}}}
}' > "$XDG_CONFIG_HOME/opencode/opencode.json"
python3 "$here/adapter.py" serve "$provider_port" "$proof/provider.jsonl" > "$HOME/provider.log" 2>&1 & provider=$!
"$cli" serve --hostname 127.0.0.1 --port 4148 > "$HOME/server.log" 2>&1 & host=$!
for i in {1..20}; do
  sleep 1
  "$cli" mcp list --server "$url" > "$HOME/mcp.txt" 2>&1 || continue
  if grep -q 'rdgen_open' "$proof/stdio.jsonl" 2>/dev/null; then break; fi
done
grep 'rdgen_open' "$proof/stdio.jsonl"
sleep 1
timeout 60s "$cli" run --server "$url" -m offline/rdgen-lab --format json --title 'R-D Gen Doc' \
   'Открой стандарт ST-001. Покажи незаполненные поля и предложи правку раздела 4.1' > "$HOME/run.jsonl"
session=$(head -1 "$HOME/run.jsonl" | jq -er .sessionID)
grep -q 'ui://rdgen/editor' "$HOME/run.jsonl"
if grep -q 'rdgen_propose' "$proof/stdio.jsonl"; then
  grep -q '"tool": "rdgen_propose".*"error": false' "$proof/stdio.jsonl"
fi
"$desktop" --server "$url" --session "$session" --directory "$workspace" --size 1540x1040 >"$HOME/desktop.log" 2>&1 & gui=$!
for i in {1..18}; do
  sleep 2
  if grep -q '"tool": "rdgen_view".*"error": false' "$proof/stdio.jsonl"; then break; fi
  kill -0 "$gui" || break
done
sleep 2
import -window root "$proof/01-open.png"
if ! grep -q '"tool": "rdgen_view".*"error": false' "$proof/stdio.jsonl"; then
  grep -Ei 'browser engine|[Cc][Ee][Ff]|error|fail' "$HOME/desktop.log" | tail -15 | sed 's@https\?://[^ ]*@<url>@g' || true
  echo 'No successful UI-initiated read. Inspect the screenshot and sanitized trace.'
  exit 1
fi
python3 "$here/interact.py" "$proof"

if [[ "${RDGEN_PUBLISH_TEST:-}" == 1 ]]; then
  python3 "$here/publish.py" "$proof" "$editor" "$editor_pid"
fi
