#!/usr/bin/env bash
# SDK/Player: full reproduction in a sandbox or container (never on a developer host: it runs npm/Playwright).
#   scripts/bootstrap.sh && cargo build --release && scripts/gen-assets.sh   # once (root), pinned Core toolchain
#   scripts/sdk-test.sh [unit|browser|review|measure|bench|all]              # as an unprivileged user
# measure needs DISPLAY (Xvfb) and a PulseAudio null sink "mosio_null" (headed A/V gate); all = unit+browser+review+libs
# Env: MOSIO_BIN (built Core; enables real-Core tests), MOSIO_CHROME (pinned chrome-headless-shell for browser tests),
#      PLAYWRIGHT_BROWSERS_PATH (where `npx playwright install chromium` put its browser).
set -euo pipefail
cd "$(dirname "$0")/.."
REPO="$PWD"
export MOSIO_BIN="${MOSIO_BIN:-$REPO/target/release/mosio}"
[ -x "$MOSIO_BIN" ] || unset MOSIO_BIN
CHROME="$REPO/.mosio-home/browsers/chrome-headless-shell-$(jq -r .chrome_headless_shell.version toolchain.lock.json)/chrome-headless-shell-linux64/chrome-headless-shell"
[ -z "${MOSIO_CHROME:-}" ] && [ -x "$CHROME" ] && export MOSIO_CHROME="$CHROME"
export SDK_EVIDENCE_DIR="$REPO/out/sdk-player/raw"
mkdir -p "$SDK_EVIDENCE_DIR"
what="${1:-all}"

npm ci --no-audit --no-fund
npx tsc -p tsconfig.json --noEmit
npm run schema:check   # the committed JSON Schema must match the zod contracts
[ -f apps/player-playground/public/media/barcode-30fps.webm ] || scripts/sdk-gen-media.sh
npm run build:playground

if [ "$what" = unit ] || [ "$what" = all ]; then npx vitest run; fi
if [ "$what" = browser ] || [ "$what" = all ]; then npx playwright test; fi
# review suites: expected-fail markers stay only for defects still open (cross-process race: Core project lock)
if [ "$what" = review ] || [ "$what" = all ]; then npx vitest run -c vitest.review.config.ts; npx playwright test -c playwright.review.config.ts; fi
if [ "$what" = all ]; then npm run build:libs && npm run check:ssr; fi
if [ "$what" = measure ]; then npx playwright test -c playwright.measure.config.ts tests/review/measure/av-gate.measure.ts tests/review/measure/parity.measure.ts tests/review/measure/parity-ext.measure.ts; fi
if [ "$what" = bench ] || [ "$what" = all ]; then npx playwright test -c playwright.bench.config.ts; fi
echo "evidence: $SDK_EVIDENCE_DIR"
