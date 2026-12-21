#!/usr/bin/env bash
# Exercise the Chromium-backed Mosio tools through the full agent path (host → mock ACP agent → MCP → Core):
# render_preview, get_frame, inspect_frame, plan_render. Chromium keeps its sandbox, so the host runs as an
# unprivileged user (default: mosio). Needs scripts/bootstrap.sh and `cargo build --workspace` first.
#   scripts/agent-chromium-check.sh [out.json]
set -euo pipefail
REPO="$(cd "$(dirname "$0")/.." && pwd)"
OUT="${1:-/dev/stdout}"; RUNAS="${RUNAS:-mosio}"
T="$(mktemp -d)"; chmod 755 "$T"; trap 'kill $HOST 2>/dev/null || true; rm -rf "$T"' EXIT
cp -r "$REPO/crates/mosio-agent/fixtures/agent-mini" "$T/project"; chown -R "$RUNAS" "$T"
PORT=$((7900 + RANDOM % 90))
runuser -u "$RUNAS" -- env HOME="$T" MOSIO_BIN="$REPO/target/debug/mosio" MOSIO_LOCK="$REPO/toolchain.lock.json" MOSIO_HOME="${MOSIO_HOME:-$REPO/.mosio-home}" \
  MOSIO_AGENT_LOG=warn "$REPO/target/debug/mosio-agent" serve "$T/project" --port "$PORT" --token-file "$T/token" > "$T/host.out" 2> "$T/host.err" &
HOST=$!
for _ in $(seq 50); do [ -s "$T/token" ] && grep -q '"ok":true' "$T/host.out" && break; sleep 0.2; done
TOK=$(cat "$T/token"); A=(-sf -H "Authorization: Bearer $TOK" -H 'Content-Type: application/json')
SID=$(curl "${A[@]}" -X POST "http://127.0.0.1:$PORT/api/sessions" -d '{"provider":"mock"}' | python3 -c 'import sys,json;print(json.load(sys.stdin)["session"]["id"])')
T0=$(date +%s%N)
curl "${A[@]}" -X POST "http://127.0.0.1:$PORT/api/sessions/$SID/prompt" -d '{"text":"preview the first scene"}' >/dev/null
for _ in $(seq 600); do curl "${A[@]}" "http://127.0.0.1:$PORT/api/sessions/$SID/events" | grep -q '"turn.ended"' && break; sleep 0.5; done
WALL=$(( ($(date +%s%N) - T0) / 1000000 ))
PNGS=$(find "$T/.local/state/mosio/agent/projects" -path "*/workspaces/$SID/.mosio/previews/*" -name '*.png' 2>/dev/null | wc -l)
# cancel a running workspace render; no browser may survive it.
curl "${A[@]}" -X POST "http://127.0.0.1:$PORT/api/sessions/$SID/prompt" -d '{"text":"render_cancel"}' >/dev/null
for _ in $(seq 120); do [ "$(curl "${A[@]}" "http://127.0.0.1:$PORT/api/sessions/$SID/events" | grep -o '"turn.ended"' | wc -l)" -ge 2 ] && break; sleep 0.5; done
sleep 2
SURVIVORS=$( (pgrep -u "$RUNAS" -f 'chrome-headless-shell|ffmpeg' || true) | wc -l)
curl "${A[@]}" "http://127.0.0.1:$PORT/api/sessions/$SID/events" | python3 -c '
import sys,json
ev=json.load(sys.stdin)["events"]
fin=[e["data"] for e in ev if e["kind"]=="mosio.tool.finished"]
render_cancel = next((e["data"]["text"] for e in reversed(ev) if e["kind"]=="message.chunk" and "REPORT" in e["data"].get("text","")), None)
print(json.dumps({"turn_wall_ms": int(sys.argv[1]), "pngs_written": int(sys.argv[2]), "render_cancel": render_cancel, "processes_after_cancel": int(sys.argv[3]),
  "tools": [{"tool": f["tool"], "ok": f["ok"], "ms": f.get("ms"), "error": (f.get("error") or {}).get("message")} for f in fin],
  "answer": "".join(e["data"].get("text","") for e in ev if e["kind"]=="message.chunk" and "REPORT" not in e["data"].get("text","")),
  "turn_ended": next((e["data"] for e in ev if e["kind"]=="turn.ended"), None)}, indent=2))' "$WALL" "$PNGS" "$SURVIVORS" > "$OUT"
