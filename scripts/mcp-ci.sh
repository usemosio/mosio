#!/usr/bin/env bash
# MCP lane verification in a sandbox (E2B template mosio-engine-ci, run as root).
#   scripts/mcp-ci.sh [OUT]   (default out/mcp-ci)
# Stages: build, fmt, clippy, config-writer unit tests (golden files), direct MCP server unit + protocol tests (the
# protocol suite twice: as root for the Core-only tests, then as the unprivileged `mosio` user with Chromium for
# inspect/stills/render), `mosio mcp` end to end (handshake through the exec'd server), scripts/install.sh into a
# throwaway HOME (dry run, apply, idempotence, uninstall). Exit status: number of failed stages.
set -uo pipefail
REPO="$(cd "$(dirname "$0")/.." && pwd)"; cd "$REPO"
OUT="${1:-out/mcp-ci}"; mkdir -p "$OUT"
fails=0
stage() {
  local name="$1"; shift
  local t0; t0=$(date +%s)
  { echo "stage $name · $(date -u +%FT%TZ)"; "$@"; } > "$OUT/$name.log" 2>&1
  local rc=$?
  printf '%s\t%s\t%ss\n' "$name" "$([ $rc = 0 ] && echo PASS || echo FAIL)" "$(( $(date +%s) - t0 ))" | tee -a "$OUT/stages.tsv"
  [ $rc = 0 ] || fails=$((fails + 1))
}
[ -f .mosio-provenance.json ] && cp .mosio-provenance.json "$OUT/provenance.json"
stage build cargo build --workspace
stage fmt cargo fmt --all -- --check
stage clippy cargo clippy --workspace --all-targets -- -D warnings
stage test-config-writers cargo test -p mosio mcp::
stage test-direct-unit cargo test -p mosio-agent --lib direct::
stage test-agent-all cargo test -p mosio-agent -- --include-ignored --skip inspect_and_stills
stage test-core cargo test -p mosio

direct_as_user() {
  local bin
  bin=$(cargo test -p mosio-agent --test direct_mcp --no-run --message-format=json 2>/dev/null | python3 -c 'import json,sys
for l in sys.stdin:
    m=json.loads(l)
    if m.get("reason")=="compiler-artifact" and m.get("executable") and m["target"]["name"]=="direct_mcp": print(m["executable"])' | tail -1)
  [ -n "$bin" ] || { echo "direct_mcp test binary not found"; return 1; }
  id mosio >/dev/null 2>&1 || useradd -m mosio
  local mh="${MOSIO_HOME:-$REPO/.mosio-home}"
  chmod o+x /work "$REPO" 2>/dev/null; chmod -R o+rX "$REPO/target/debug" "$REPO/crates" "$REPO/toolchain.lock.json" "$mh" 2>/dev/null
  local h; h=$(mktemp -d); chown mosio "$h"
  runuser -u mosio -- env HOME="$h" TMPDIR="$h" MOSIO_BIN="$REPO/target/debug/mosio" MOSIO_HOME="$mh" MOSIO_LOCK="$REPO/toolchain.lock.json" MOSIO_MCP_TEST_RENDER=1 \
    PATH=/usr/local/bin:/usr/bin:/bin "$bin" --include-ignored --test-threads 2 --nocapture
}
stage test-direct-as-user direct_as_user

serve_smoke() {
  local d; d=$(mktemp -d); cp -r crates/mosio-agent/fixtures/agent-mini/. "$d/"
  printf '%s\n' \
    '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"smoke","version":"0"}}}' \
    '{"jsonrpc":"2.0","method":"notifications/initialized"}' \
    '{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"check","arguments":{}}}' \
    | MOSIO_AGENT_BIN="$REPO/target/debug/mosio-agent" "$REPO/target/debug/mosio" mcp --project "$d" | tee "$OUT/serve-smoke.jsonl"
  grep -q '"serverInfo"' "$OUT/serve-smoke.jsonl" && grep -q '"id":2' "$OUT/serve-smoke.jsonl" && ! grep -q '"isError":true' "$OUT/serve-smoke.jsonl"
}
stage serve-smoke serve_smoke

install_flow() (
  must() { "$@" || { echo "ASSERT FAILED: $*"; exit 1; }; }
  mustnot() { if "$@"; then echo "ASSERT FAILED (should not hold): $*"; exit 1; fi; }
  h=$(mktemp -d); p=$(mktemp -d)
  mkdir -p "$h/.claude" "$h/.codex" "$h/.cursor"
  echo '{"mcpServers":{"other":{"command":"x"}}}' > "$h/.cursor/mcp.json"
  printf '[mcp_servers.other]\ncommand = "y"\n' > "$h/.codex/config.toml"
  export HOME="$h"
  set -e
  # a truncated pipe defines nothing runnable; --help works piped; nothing is applied without a terminal or --yes
  if head -n 70 scripts/install.sh | bash >/dev/null 2>&1; then echo "ASSERT FAILED: truncated script ran"; exit 1; fi
  mustnot test -e "$h/.local/bin/mosio"
  cat scripts/install.sh | bash -s -- --help | must grep -q "Install Mosio"
  scripts/install.sh --skip-toolchain --yes --no-mcp --prefix "$h/prefix"
  scripts/install.sh --skip-toolchain --prefix "$h/prefix" </dev/null
  mustnot grep -q mosio "$h/.cursor/mcp.json"
  mustnot test -e "$h/.claude.json"
  M="$REPO/target/release/mosio"
  # dry run changes nothing
  "$M" mcp install --client all --dry-run --kit "$REPO" | tee "$OUT/install-dry-run.json"
  mustnot test -e "$h/.claude.json"
  mustnot grep -q mosio "$h/.cursor/mcp.json"
  scripts/install.sh --skip-toolchain --yes --prefix "$h/prefix"
  must grep -q '"mosio"' "$h/.cursor/mcp.json"; must grep -q '"other"' "$h/.cursor/mcp.json"
  must grep -q '\[mcp_servers.mosio\]' "$h/.codex/config.toml"; must grep -q '\[mcp_servers.other\]' "$h/.codex/config.toml"
  must grep -q '"mosio"' "$h/.claude.json"
  must test -f "$h/.claude/skills/mosio-engine/SKILL.md"; must test -f "$h/.claude/skills/mosio-engine/.mosio-skill.json"
  ls "$h/.cursor" "$h/.codex" > "$OUT/install-backups.txt"; must grep -q mosio-bak "$OUT/install-backups.txt"
  # idempotent: nothing is added or updated the second time
  "$M" mcp install --client all --kit "$REPO" > "$OUT/install-again.json"
  mustnot grep -Eq '"action": "(add|update|create)"' "$OUT/install-again.json"
  # project scope
  (cd "$p" && "$M" mcp install --client all --scope project --kit "$REPO" >/dev/null)
  must test -f "$p/.mcp.json"; must test -f "$p/.cursor/mcp.json"; must test -f "$p/.codex/config.toml"
  # uninstall restores the others
  "$M" mcp uninstall --client all >/dev/null
  mustnot grep -q '"mosio"' "$h/.cursor/mcp.json"; must grep -q '"other"' "$h/.cursor/mcp.json"
  mustnot grep -q 'mcp_servers.mosio' "$h/.codex/config.toml"; must grep -q 'mcp_servers.other' "$h/.codex/config.toml"
  mustnot test -e "$h/.claude/skills/mosio-engine"
)
stage install-flow install_flow
echo "failed stages: $fails"
exit "$fails"
