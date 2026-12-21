#!/usr/bin/env bash
# Studio + @mosio/ui evidence run inside an E2B `mosio-engine-ci` sandbox (as root; tests run as `mosio`).
#   STUDIO_COMMIT=$(git rev-parse --short HEAD) scripts/e2b.sh run --timeout 55m --label studio-<what> \
#     --pull out/studio -- 'STUDIO_COMMIT=<sha> apps/studio/scripts/e2b-job.sh <mode>'
# modes:
#   bootstrap  npm install (regenerates package-lock.json) + ui:tokens (writes src/generated/*); outputs are copied
#              to out/studio/bootstrap/ to be committed. Then the quick checks.
#   quick      npm ci, ui:tokens:check, check:ui-duplicates, typecheck (root, studio, agent), unit tests (SDK, studio/ui, agent),
#              build:libs + check:ssr, Studio build
#   e2e        quick setup + Core build + fixtures (incl. Native Media and 3D: the timeline e2e opens nm-hybrid-demo)
#              + Studio Playwright against the real Core + Wonder pixel diff
#   sdk-vitest Core build + fixtures (assets, native media, 3D) + SDK vitest author + review (CI shard of `full`)
#   sdk-pw     Core build + fixtures + playground build + SDK Playwright author + review (CI shard of `full`)
#   agent-e2e  npm ci, ui-duplicates, studio typecheck + unit tests, Studio build, Core + mosio-agent build, then the Studio
#              Agent panel Playwright (playwright.studio-agent.config.ts: real Core + real mosio-agent serve with the mock agent)
#   full       e2e + the SDK suites (vitest review, Playwright author + review) to prove the player-react migration
# The e2e modes also run the remote-mode Studio e2e (playwright.studio-remote.config.ts, local reverse proxy).
# STUDIO_E2E_ONLY=remote runs only the remote-mode e2e. STUDIO_E2E_ONLY=<playwright file filter> (mode e2e): run only the matching Studio specs, skip the Native Media / 3D
# fixtures and the pixel diff (iteration runs; evidence runs leave it unset).
# Every log starts with the commit id; status lines in out/studio/status.tsv.
set -uo pipefail
mode="${1:?bootstrap|quick|e2e|agent-e2e|sdk-vitest|sdk-pw|full}"
cd "$(dirname "$0")/../../.."
REPO="$PWD"
OUT="$REPO/out/studio"
mkdir -p "$OUT/logs"
COMMIT="${STUDIO_COMMIT:-$(cat .git-commit 2>/dev/null || echo unknown)}"
ln -sfn /opt/mosio "$REPO/.mosio-home"
export MOSIO_HOME="$REPO/.mosio-home"
status="$OUT/status.tsv"
failed=0
: > "$status"
echo "commit $COMMIT mode $mode $(date -u +%FT%TZ)" > "$OUT/run.txt"

step() { # step <name> <command...>
  local name="$1"; shift
  local t0=$SECONDS
  { echo "# commit $COMMIT · $(date -u +%FT%TZ) · step $name"; echo "# \$ $*"; } > "$OUT/logs/$name.log"
  "$@" >> "$OUT/logs/$name.log" 2>&1
  local rc=$?
  printf '%s\t%s\t%ss\n' "$name" "$rc" "$((SECONDS - t0))" | tee -a "$status"
  [ "$rc" = 0 ] || failed=$((failed + 1))
  return 0
}
as_mosio() {
  runuser -u mosio -- env HOME=/home/mosio MOSIO_HOME="$MOSIO_HOME" PLAYWRIGHT_BROWSERS_PATH=/home/mosio/.cache/ms-playwright \
    ${MOSIO_BUILT:+MOSIO_BIN="$REPO/target/release/mosio"} STUDIO_COMMIT="$COMMIT" STUDIO_E2E_WORKSPACE=/tmp/studio-e2e \
    MOSIO_CHROME="$(ls -d "$MOSIO_HOME"/browsers/chrome-headless-shell-*/chrome-headless-shell-linux64/chrome-headless-shell 2>/dev/null | head -1)" \
    XDG_RUNTIME_DIR=/tmp/mosio-xdg PATH="/usr/local/bin:/usr/bin:/bin" bash -c "cd '$REPO' && $1"
}

id mosio >/dev/null 2>&1 || useradd -m mosio
install -d -o mosio -m 700 /tmp/mosio-xdg
step env bash -c 'cat /etc/mosio-ci/versions.txt 2>/dev/null; nproc; free -m; node -v; npm -v'
chown -R mosio "$REPO"

if [ "$mode" = bootstrap ]; then
  step npm-install as_mosio 'npm install --no-audit --no-fund'
  step ui-tokens as_mosio 'npm run ui:tokens'
  mkdir -p "$OUT/bootstrap/packages/ui/src"
  cp package-lock.json "$OUT/bootstrap/" && cp -r packages/ui/src/generated "$OUT/bootstrap/packages/ui/src/"
else
  step npm-ci as_mosio 'npm ci --no-audit --no-fund'
fi

if [ "$mode" != cmd ] && [ "$mode" != sdk-vitest ] && [ "$mode" != sdk-pw ] && [ "$mode" != agent-e2e ]; then
step ui-tokens-check as_mosio 'npm run ui:tokens:check'
step ui-duplicates as_mosio 'npm run check:ui-duplicates'
step typecheck as_mosio 'npx tsc -p tsconfig.json --noEmit'
step typecheck-studio as_mosio 'npx tsc -p apps/studio/tsconfig.json --noEmit'
step typecheck-agent as_mosio 'npx tsc -p tsconfig.agent.json --noEmit'
step vitest-agent as_mosio 'npx vitest run -c vitest.agent.config.ts'
# author SDK vitest: in full mode it runs after the Core build below, so the real-Core cases run instead of skipping
[ "$mode" = full ] || step vitest-sdk as_mosio 'npx vitest run --reporter=verbose'
step vitest-studio as_mosio 'npx vitest run -c vitest.studio.config.ts --reporter=verbose'
step build-libs as_mosio 'npm run build:libs'
step check-ssr as_mosio 'npm run check:ssr'
step build-studio as_mosio 'npm run build:studio'
fi

if [ "$mode" = agent-e2e ]; then
  step ui-duplicates as_mosio 'npm run check:ui-duplicates'
  step typecheck-studio as_mosio 'npx tsc -p apps/studio/tsconfig.json --noEmit'
  step vitest-studio as_mosio 'npx vitest run -c vitest.studio.config.ts --reporter=verbose'
  step build-studio as_mosio 'npm run build:studio'
  step cargo-build cargo build --release --locked -p mosio -p mosio-agent
  [ -x target/release/mosio ] && export MOSIO_BUILT=1
  chown -R mosio "$REPO"
  step playwright-install as_mosio 'npx playwright install chromium && npx playwright --version'
  step studio-agent-e2e as_mosio 'sb=auto; bwrap --ro-bind / / true >/dev/null 2>&1 || sb=none; echo "agent sandbox: $sb"; rm -rf /tmp/studio-e2e && mkdir -p out/studio && STUDIO_E2E_AGENT_SANDBOX=$sb npx playwright test -c playwright.studio-agent.config.ts --reporter=list'
  cp -r /tmp/studio-e2e/state "$OUT/e2e-state" 2>/dev/null || true
fi
if [ "$mode" = e2e ] || [ "$mode" = full ] || [ "$mode" = sdk-vitest ] || [ "$mode" = sdk-pw ]; then
  step cargo-build cargo build --release --locked
  [ -x target/release/mosio ] && export MOSIO_BUILT=1
  step gen-assets scripts/gen-assets.sh
  # Native Media fixtures (pinned espeak-ng + gen-media-fixtures): the media timeline e2e and the SDK suites open them
  [ -n "${STUDIO_E2E_ONLY:-}" ] || step nm-fixtures scripts/nm-ci.sh fixtures
  # 3D assets need the pinned Blender (mosio-engine-blender template): the 3D inspector e2e and the SDK suites open them;
  # an e2e run on an image without it skips them
  if [ -z "${STUDIO_E2E_ONLY:-}" ] && { [ "$mode" != e2e ] || [ -x "$MOSIO_HOME/blender/$(jq -r .blender.binary_relpath toolchain.lock.json)" ]; }; then step gen-3d-assets scripts/gen-3d-assets.sh; fi
  chown -R mosio "$REPO"
  step playwright-install as_mosio 'npx playwright install chromium && npx playwright --version'
fi
if [ "$mode" = e2e ] || [ "$mode" = full ]; then
  [ "${STUDIO_E2E_ONLY:-}" = remote ] || step studio-e2e as_mosio "rm -rf /tmp/studio-e2e && npx playwright test -c playwright.studio.config.ts --reporter=list ${STUDIO_E2E_ONLY:-}"
  # remote mode behind a local reverse proxy (real Core, full Chromium): no login, public names, per-document subdomains
  if [ -z "${STUDIO_E2E_ONLY:-}" ] || [ "$STUDIO_E2E_ONLY" = remote ]; then step studio-remote-e2e as_mosio "rm -rf /tmp/studio-e2e-remote && STUDIO_E2E_WORKSPACE=/tmp/studio-e2e-remote npx playwright test -c playwright.studio-remote.config.ts --reporter=list ${STUDIO_REMOTE_REPEAT:+--repeat-each=$STUDIO_REMOTE_REPEAT}"; fi
  [ -n "${STUDIO_E2E_ONLY:-}" ] || {
  step pixel-diff-selftest as_mosio 'node apps/studio/scripts/pixel-diff.mjs --self-test docs/studio/design'
  step pixel-diff as_mosio 'node apps/studio/scripts/pixel-diff.mjs out/studio/screens docs/studio/design out/studio/pixel-diff'
  }
  cp -r /tmp/studio-e2e/state "$OUT/e2e-state" 2>/dev/null || true
fi

if [ "$mode" = full ]; then
  step cargo-fmt cargo fmt --all -- --check
  # same invocation as scripts/acceptance/toolchain.sh (toolchain-2), over the whole workspace
  step cargo-clippy cargo clippy --workspace --all-targets --locked -- -D warnings
fi
if [ "$mode" = full ] || [ "$mode" = sdk-vitest ]; then
  step vitest-sdk as_mosio 'npx vitest run --reporter=verbose'
  step vitest-sdk-review as_mosio 'npx vitest run -c vitest.review.config.ts --reporter=verbose'
fi
if [ "$mode" = full ] || [ "$mode" = sdk-pw ]; then
  step build-playground as_mosio '[ -f apps/player-playground/public/media/barcode-30fps.webm ] || scripts/sdk-gen-media.sh; npm run build:playground'
  step playwright-sdk as_mosio 'npx playwright test --reporter=list'
  step playwright-sdk-review as_mosio "npx playwright test -c playwright.review.config.ts --reporter=list ${PW_REVIEW_ARGS:-}"
fi
# mode "cmd": one targeted command after npm ci (exploratory)
if [ "$mode" = cmd ]; then step cmd as_mosio "${2:?cmd needs a command}"; fi
echo "# commit $COMMIT · failed steps: $failed" >> "$status"
cat "$status"
exit $(( failed > 0 ? 1 : 0 ))
