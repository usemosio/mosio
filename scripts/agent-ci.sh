#!/usr/bin/env bash
# Agent runtime verification in a sandbox (E2B template mosio-engine-ci, run as root).
#   scripts/agent-ci.sh [OUT]   (default out/agent-ci)
# The commit id in every log comes from the uploaded tree: `.mosio-provenance.json` written by `scripts/e2b.sh run`
# (git archive of the commit; source, dirty flag and archive sha256 are copied to env.txt), or `git rev-parse HEAD`
# in a git checkout.
# The e2e tests are #[ignore]d in plain `cargo test --workspace`; every stage here runs them with --include-ignored.
# Stages: build, Rust unit + e2e (e2e three times), Core tests, clippy, TS typecheck + vitest + build + Playwright,
# Chromium-backed tools through the jailed agent path (as user mosio), real-provider handshake without credentials.
# Every log starts with the commit id. Exit status: number of failed stages.
set -uo pipefail
REPO="$(cd "$(dirname "$0")/.." && pwd)"; cd "$REPO"
OUT="${1:-out/agent-ci}"; mkdir -p "$OUT"
if [ -f .mosio-provenance.json ]; then
  COMMIT="$(python3 -c 'import json; p=json.load(open(".mosio-provenance.json")); print(p["commit"] + ("" if p.get("source")=="commit" and not p.get("dirty") else " (DIRTY upload)"))')"
else
  COMMIT="$(git rev-parse HEAD 2>/dev/null || echo "unknown (no provenance, not a git checkout)")"
fi
fails=0
stage() {
  local name="$1"; shift
  local t0; t0=$(date +%s)
  { echo "commit $COMMIT · stage $name · $(date -u +%FT%TZ)"; "$@"; } > "$OUT/$name.log" 2>&1
  local rc=$?
  printf '%s\t%s\t%ss\n' "$name" "$([ $rc = 0 ] && echo PASS || echo FAIL)" "$(( $(date +%s) - t0 ))" | tee -a "$OUT/stages.tsv"
  [ $rc = 0 ] || fails=$((fails + 1))
}
{ echo "commit $COMMIT"; if [ -f .mosio-provenance.json ]; then cat .mosio-provenance.json; else echo "tree: $(git status --porcelain 2>/dev/null | grep -q . && echo DIRTY || echo clean)"; fi; } > "$OUT/env.txt"
uname -a >> "$OUT/env.txt"; bwrap --version >> "$OUT/env.txt" 2>&1; node -v >> "$OUT/env.txt"; npm -v >> "$OUT/env.txt"
stage build cargo build --workspace
cp Cargo.lock "$OUT/Cargo.lock"
stage test-core cargo test -p mosio
stage test-agent cargo test -p mosio-agent -- --include-ignored
stage test-agent-e2e-2 cargo test -p mosio-agent --test e2e -- --include-ignored
stage test-agent-e2e-3 cargo test -p mosio-agent --test e2e -- --include-ignored
# The whole e2e (all adversarial tests included) again as the unprivileged `mosio` user (the realistic desktop case; root can bypass modes).
e2e_as_user() {
  local bin
  bin=$(cargo test -p mosio-agent --test e2e --no-run --message-format=json 2>/dev/null | python3 -c 'import json,sys
for l in sys.stdin:
    m=json.loads(l)
    if m.get("reason")=="compiler-artifact" and m.get("executable") and m["target"]["name"]=="e2e": print(m["executable"])' | tail -1)
  [ -n "$bin" ] || { echo "e2e test binary not found"; return 1; }
  id mosio >/dev/null 2>&1 || useradd -m mosio
  chmod o+x /work "$REPO" 2>/dev/null; chmod -R o+rX "$REPO/target/debug" "$REPO/crates" "$REPO/toolchain.lock.json" 2>/dev/null
  local h; h=$(mktemp -d); chown mosio "$h"
  echo "running $bin as $(runuser -u mosio -- id)"
  runuser -u mosio -- env HOME="$h" TMPDIR="$h" MOSIO_BIN="$REPO/target/debug/mosio" PATH=/usr/local/bin:/usr/bin:/bin "$bin" --include-ignored --test-threads 4
}
stage test-agent-e2e-mosio e2e_as_user
stage clippy bash -c 'cargo clippy --workspace --all-targets -- -D warnings > "$0" 2>&1; rc=$?; cat "$0"; [ $rc = 0 ] && ! grep -qE "^(warning|error)" "$0"' "$OUT/clippy.out"
stage npm-ci npm ci --no-audit --no-fund
stage tsc npm run typecheck:agent
stage tsc-workspace npm run typecheck   # the SDK-owned root config also compiles the agent packages
stage vitest npm run test:agent
stage build-ui npm run build:agent
stage playwright-install npx playwright install chromium
stage playwright npm run test:agent-browser
cp test-results/agent-browser-results.json "$OUT/" 2>/dev/null
mkdir -p docs/agent/screens && cp docs/agent/screens/*.png "$OUT/" 2>/dev/null
chmod o+x /work "$REPO" "$REPO/target" 2>/dev/null; chmod -R o+rX "$REPO/target/debug" "$REPO/toolchain.lock.json" 2>/dev/null
stage chromium-jail bash -c "scripts/agent-chromium-check.sh '$OUT/chromium-tools.json' && cat '$OUT/chromium-tools.json' && python3 -c \"import json,sys; d=json.load(open('$OUT/chromium-tools.json')); ok=all(t['ok'] for t in d['tools']) and d['pngs_written']>0 and d['processes_after_cancel']==0 and 'images: preview=true frame=true' in d['answer'] and '\\\"cancel_status\\\":\\\"cancelled\\\"' in (d['render_cancel'] or ''); sys.exit(0 if ok else 1)\""
for p in codex claude; do
  stage "provider-$p" bash -c "scripts/agent-provider-check.sh $p '$OUT/provider-$p.json'; cat '$OUT/provider-$p.json'; grep -q '\"code\": \"E_AUTH_REQUIRED\"' '$OUT/provider-$p.json'"
done
echo "failed stages: $fails" | tee -a "$OUT/stages.tsv"
exit "$fails"
