#!/usr/bin/env bash
# SDK/Player evidence run inside an E2B `mosio-engine-ci` sandbox (as root; tests run as `mosio`).
#   E2B_API_KEY=... scripts/e2b.sh run --template mosio-engine-blender --timeout 55m \
#     --label sdk-verify --pull out/sdk-verify -- scripts/sdk-e2b.sh verify
#   ... --label sdk-measure --pull out/sdk-measure -- scripts/sdk-e2b.sh measure
# verify : Native Media + 3D fixtures, regenerate package-lock (npm 11) + v2 JSON Schema, typecheck, unit + review
#          vitest, author + review Playwright (local-isolation on full Chromium), library build + SSR check
# measure: headed A/V gate (Xvfb + PulseAudio null sink, captured audio) + autoplay test, parity (w3, alpha, fonts)
# Every log starts with the commit id; outputs land in out/sdk-<mode>/.
set -uo pipefail
mode="${1:?verify|measure|av|cmd|land}"
cd "$(dirname "$0")/.."
REPO="$PWD"
OUT="$REPO/out/sdk-$mode"
mkdir -p "$OUT"
# provenance written by scripts/e2b.sh (the uploaded tree is `git archive <commit>`)
COMMIT="$(jq -r '.commit + (if .dirty then " DIRTY" else "" end)' .mosio-provenance.json 2>/dev/null | cut -c1-18 || true)"
[ -n "$COMMIT" ] || COMMIT="$(git rev-parse --short HEAD 2>/dev/null || echo unknown)"
ln -sfn /opt/mosio "$REPO/.mosio-home"   # template MOSIO_HOME: chrome-headless-shell 158, GSAP, libs
export MOSIO_HOME="$REPO/.mosio-home"
status="$OUT/status.tsv"
: > "$status"

step() { # step <name> <command...>  (as root)
  local name="$1"; shift
  local t0=$SECONDS
  { echo "# commit $COMMIT · $(date -u +%FT%TZ) · step $name"; echo "# \$ $*"; } > "$OUT/$name.log"
  "$@" >> "$OUT/$name.log" 2>&1
  local rc=$?
  printf '%s\t%s\t%ss\n' "$name" "$rc" "$((SECONDS - t0))" | tee -a "$status"
  return 0
}
as_mosio() { # run a shell string as `mosio` with the test env
  runuser -u mosio -- env HOME=/home/mosio MOSIO_HOME="$MOSIO_HOME" PLAYWRIGHT_BROWSERS_PATH=/home/mosio/.cache/ms-playwright \
    MOSIO_BIN="$REPO/target/release/mosio" \
    MOSIO_CHROME="$(ls -d "$MOSIO_HOME"/browsers/chrome-headless-shell-*/chrome-headless-shell-linux64/chrome-headless-shell 2>/dev/null | head -1)" \
    ${DISPLAY:+DISPLAY=$DISPLAY} XDG_RUNTIME_DIR=/tmp/mosio-xdg PATH="/usr/local/bin:/usr/bin:/bin" bash -c "cd '$REPO' && $1"
}

id mosio >/dev/null 2>&1 || useradd -m mosio
install -d -o mosio -m 700 /tmp/mosio-xdg   # one runtime dir for the PulseAudio daemon and its clients
step env bash -c 'cat /etc/mosio-ci/versions.txt 2>/dev/null; nproc; free -m; node -v; npm -v; lscpu | head -15'
step cargo-build cargo build --release --locked
step gen-assets scripts/gen-assets.sh
# media and 3D fixtures: the media suites and the Core layout parity walk every fixture, so every mode that runs the
# vitest suites generates them; 3D needs Blender (template mosio-engine-blender)
if [ "$mode" = land ] || [ "$mode" = verify ] || [ "$mode" = cmd ]; then
  step nm-fixtures scripts/nm-ci.sh fixtures
  step gen-3d-assets scripts/gen-3d-assets.sh
fi
chown -R mosio "$REPO"
# npm ci FIRST, on the committed lock: proves package.json and package-lock.json are consistent (fails otherwise)
step npm-ci as_mosio 'npm ci --no-audit --no-fund && npm ls --workspaces --depth=0 >/dev/null && echo lock-consistent'
# verify mode also regenerates the lock (npm 11) for review; the run itself keeps using the npm-ci install
[ "$mode" = verify ] && step npm-install as_mosio 'npm install --no-audit --no-fund --package-lock-only && cp package-lock.json out/sdk-verify/package-lock.json'
step playwright-install as_mosio 'npx playwright install chromium && npx playwright --version'
step media as_mosio '[ -f apps/player-playground/public/media/barcode-30fps.webm ] || scripts/sdk-gen-media.sh'
step build-playground as_mosio 'npm run build:playground'

if [ "$mode" = land ]; then
  # landing evidence: workspace Rust gates + every TS gate (the playback-rate guard runs inside the review suite)
  step cargo-fmt cargo fmt --all --check
  step cargo-clippy cargo clippy --workspace --all-targets --locked -- -D warnings
  step cargo-test cargo test --workspace --locked
  step schema-check as_mosio 'npm run schema:check'
  step typecheck as_mosio 'npx tsc -p tsconfig.json --noEmit'
  step vitest-author as_mosio 'npx vitest run --reporter=verbose'
  step vitest-review as_mosio 'npx vitest run -c vitest.review.config.ts --reporter=verbose'
  step playwright-author as_mosio 'npx playwright test --reporter=list'
  step playwright-review as_mosio 'npx playwright test -c playwright.review.config.ts --reporter=list'
  step build-libs as_mosio 'npm run build:libs'
  step check-ssr as_mosio 'npm run check:ssr'
  cp out/review/playback-rate.json "$OUT/" 2>/dev/null || true
fi

if [ "$mode" = verify ]; then
  step schema as_mosio 'npm run schema && cp packages/protocol/schema/mosio-protocol.schema.json out/sdk-verify/ && grep -c "additionalProperties\": false" packages/protocol/schema/mosio-protocol.schema.json || true'
  step typecheck as_mosio 'npx tsc -p tsconfig.json --noEmit'
  step vitest-author as_mosio 'npx vitest run --reporter=verbose'
  step vitest-review as_mosio 'npx vitest run -c vitest.review.config.ts --reporter=verbose'
  step playwright-author as_mosio 'npx playwright test --reporter=list'
  step playwright-review as_mosio 'npx playwright test -c playwright.review.config.ts --reporter=list'
  step build-libs as_mosio 'npm run build:libs'
  step check-ssr as_mosio 'npm run check:ssr'
  cp -r out/review/review-browser.json out/sdk-player/raw "$OUT/" 2>/dev/null || true
fi

if [ "$mode" = measure ] || [ "$mode" = av ] || [ "$mode" = land ]; then
  step av-deps bash -c 'apt-get update -q >/dev/null && DEBIAN_FRONTEND=noninteractive apt-get install -y -q --no-install-recommends xvfb xauth pulseaudio pulseaudio-utils >/dev/null && which Xvfb parec'
  # display + PulseAudio null sink owned by mosio
  as_mosio '(Xvfb :99 -screen 0 1920x1080x24 >/tmp/xvfb.log 2>&1 &) ; sleep 1; pulseaudio -D --exit-idle-time=-1 2>/dev/null; sleep 1; pactl load-module module-null-sink sink_name=mosio_null >/dev/null; pactl set-default-sink mosio_null; pactl list short sinks' > "$OUT/av-setup.log" 2>&1
  export DISPLAY=:99
  [ "$mode" = land ] && step playback-rate-headed as_mosio 'npx playwright test -c playwright.measure.config.ts tests/review/measure/playback-rate.measure.ts --reporter=list'
  [ "$mode" = land ] || step av-gate as_mosio 'npx playwright test -c playwright.measure.config.ts tests/review/measure/av-gate.measure.ts --reporter=list'
  [ "$mode" = measure ] && step parity as_mosio 'npx playwright test -c playwright.measure.config.ts tests/review/measure/parity.measure.ts tests/review/measure/parity-ext.measure.ts --reporter=list'
  mkdir -p "$OUT/evidence"
  cp out/review/{av-gate.json,av-autoplay.json,parity.json,parity-ext.json,playback-rate-headed.json} "$OUT/evidence/" 2>/dev/null || true
  for f in w7-alpha-live-20 w7-alpha-exact-20 w7-fontfallback-live-0 w7-fontfallback-exact-0; do cp "out/review/parity-ext/$f.png" "$OUT/evidence/" 2>/dev/null; done
fi
# cmd: one targeted command (e.g. a single test file) after the common setup; log = out/sdk-cmd/cmd.log
if [ "$mode" = cmd ]; then step cmd as_mosio "${2:?cmd needs a command}"; fi
echo "# commit $COMMIT" >> "$status"
cat "$status"
