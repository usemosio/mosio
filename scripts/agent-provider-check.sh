#!/usr/bin/env bash
# Real-provider check without credentials (no spend): start the host on a copy of crates/mosio-agent/fixtures/agent-mini, open a
# session with a real ACP provider, send one prompt, and record what happens (handshake, attach, auth error).
#   scripts/agent-provider-check.sh codex|claude [out.json]
set -euo pipefail
REPO="$(cd "$(dirname "$0")/.." && pwd)"
P="${1:?provider}"; OUT="${2:-/dev/stdout}"
T="$(mktemp -d)"; trap 'kill $HOST 2>/dev/null || true; rm -rf "$T"' EXIT
cp -r "$REPO/crates/mosio-agent/fixtures/agent-mini" "$T/project"
PORT=$((7500 + RANDOM % 400))
env -u OPENAI_API_KEY -u CODEX_API_KEY -u ANTHROPIC_API_KEY MOSIO_BIN="$REPO/target/debug/mosio" \
  "$REPO/target/debug/mosio-agent" serve "$T/project" --port "$PORT" --token-file "$T/token" > "$T/host.out" 2> "$T/host.err" &
HOST=$!
for _ in $(seq 50); do [ -s "$T/token" ] && grep -q '"ok":true' "$T/host.out" && break; sleep 0.2; done
TOK=$(cat "$T/token"); A=(-sf -H "Authorization: Bearer $TOK" -H 'Content-Type: application/json')
SID=$(curl "${A[@]}" -X POST "http://127.0.0.1:$PORT/api/sessions" -d "{\"provider\":\"$P\"}" | python3 -c 'import sys,json;print(json.load(sys.stdin)["session"]["id"])')
curl "${A[@]}" -X POST "http://127.0.0.1:$PORT/api/sessions/$SID/prompt" -d '{"text":"Read the project and summarise it."}' >/dev/null
for _ in $(seq 300); do curl "${A[@]}" "http://127.0.0.1:$PORT/api/sessions/$SID/events" | grep -q '"turn.ended"' && break; sleep 0.5; done
curl "${A[@]}" "http://127.0.0.1:$PORT/api/sessions/$SID/events" | python3 -c '
import sys,json
ev=json.load(sys.stdin)["events"]
print(json.dumps({"provider": sys.argv[1], "kinds": [e["kind"] for e in ev],
  "ready": next((e["data"]["capabilities"]["agent_name"]+" "+str(e["data"]["capabilities"]["agent_version"]) for e in ev if e["kind"]=="provider.ready"), None),
  "attached": next((e["data"] for e in ev if e["kind"]=="session.attached"), None),
  "errors": [e["data"] for e in ev if e["kind"]=="error"],
  "turn_ended": next((e["data"] for e in ev if e["kind"]=="turn.ended"), None)}, indent=2))' "$P" > "$OUT"
