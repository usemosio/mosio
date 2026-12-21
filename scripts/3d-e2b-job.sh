#!/usr/bin/env bash
# One E2B job for the 3D evidence (template mosio-engine-blender): build, fixture assets, then the given work.
#   scripts/3d-e2b-job.sh gates                      # build/clippy/fmt/test logs
#   scripts/3d-e2b-job.sh ci [stages...]             # scripts/ci.sh (shared CI)
#   scripts/3d-e2b-job.sh ts                         # npm ci, typecheck, npm test, build:3d (root workspace)
#   scripts/3d-e2b-job.sh acceptance <step>...       # scripts/3d-acceptance.sh steps
#   scripts/3d-e2b-job.sh bench <part>...            # scripts/3d-benchmark.sh parts (three webgpu blender)
#   scripts/3d-e2b-job.sh showcase                   # CPU render of showcase/speaker-qris (Blender hero + Three.js), probe, stills
# Evidence: out/3d/ (pull it). MOSIO_COMMIT must name the commit that was pushed (no .git in the sandbox).
set -uo pipefail
REPO="$(cd "$(dirname "$0")/.." && pwd)"; cd "$REPO"
export MOSIO_HOME="${MOSIO_HOME:-/opt/mosio}" EVID="$REPO/out/3d" TMP3D=/work/tmp3d
# the uploaded commit is authoritative (scripts/e2b.sh writes it); a hand-typed MOSIO_COMMIT never overrides it
if [ -f "$REPO/.mosio-provenance.json" ]; then
  real=$(python3 -c "import json,sys; print(json.load(open(sys.argv[1]))['commit'][:7])" "$REPO/.mosio-provenance.json")
  [ -n "${MOSIO_COMMIT:-}" ] && [ "$MOSIO_COMMIT" != "$real" ] && echo "note: MOSIO_COMMIT=$MOSIO_COMMIT ignored; uploaded commit is $real" >&2
  export MOSIO_COMMIT="$real"
  mkdir -p "$EVID"; cp "$REPO/.mosio-provenance.json" "$EVID/provenance.json"
fi
mkdir -p "$EVID"; echo "${MOSIO_COMMIT:-unknown}" > "$EVID/commit.txt"
{ echo "commit ${MOSIO_COMMIT:-unknown}"; date -u +%FT%TZ; grep -m1 "model name" /proc/cpuinfo; nproc; free -g | head -2; } > "$EVID/host.txt"
. "$HOME/.cargo/env" 2>/dev/null || true
kind=$1; shift
if [ "$kind" = gates ]; then exec scripts/3d-gates.sh; fi
if [ "$kind" = ci ]; then  # the shared Core CI (scripts/ci.sh, default stages), evidence under out/3d/ci
  scripts/ci.sh "$@"; rc=$?; mkdir -p "$EVID/ci"; cp -r out/ci/. "$EVID/ci/" 2>/dev/null; exit $rc
fi
if [ "$kind" = ts ]; then  # root npm workspace (SDK-owned manifest + lock): install, typecheck, tests, 3D build
  rc=0; : > "$EVID/ts-summary.txt"
  for step in "npm ci --no-audit --no-fund" "npm run typecheck" "npm test" "npm run build:3d"; do
    log="$EVID/ts-$(echo "$step" | tr ' :' '__').log"
    { echo "commit ${MOSIO_COMMIT:-unknown}"; echo "\$ $step"; } > "$log"
    if $step >> "$log" 2>&1; then r="PASS $step"; else r="FAIL $step"; rc=1; fi
    echo "$r" | tee -a "$EVID/ts-summary.txt"   # no pipe around the loop: rc must survive (it ran in a subshell before)
  done
  exit $rc
fi
cargo build --release --locked -q 2>&1 | tail -3
mkdir -p "$MOSIO_HOME/downloads"
scripts/gen-assets.sh 2>&1 | tail -1
scripts/gen-3d-assets.sh 2>&1 | tail -1
[ "$kind" = acceptance ] && { npm ci --no-audit --no-fund >/dev/null 2>&1 || echo "note: npm ci failed" >&2; }
id mosio >/dev/null 2>&1 || useradd -m mosio
chown -R mosio "$REPO"; chmod -R o+rX "$REPO"; mkdir -p "$TMP3D"; chmod 777 "$TMP3D"
case "$kind" in
  acceptance) scripts/3d-acceptance.sh "$@" 2>&1 | tee "$EVID/acceptance.log" ;;
  bench) PARTS="$*" scripts/3d-benchmark.sh 2>&1 | tee "$EVID/bench.log" ;;
  showcase)
    S="$TMP3D/speaker-qris"; rm -rf "$S"; cp -r showcase/speaker-qris "$S"; rm -rf "$S/.mosio" "$S/out"; chown -R mosio "$S"
    U() { scripts/as-user.sh "$*"; }
    U "mosio check $S" > "$EVID/showcase-check.json"
    t0=$(date +%s); U "mosio render $S --no-canary" > "$EVID/showcase-render.json" 2> "$EVID/showcase-render.stderr"; rc=$?
    echo "{\"wall_s\": $(( $(date +%s) - t0 )), \"rc\": $rc}" > "$EVID/showcase-timing.json"
    out=$(ls "$S"/out/*.mp4 2>/dev/null | head -1)
    U "mosio oracle probe $out --fps 30" > "$EVID/showcase-probe.json"
    mkdir -p "$EVID/showcase-stills"
    for f in 45 150 300 450 600; do ffmpeg -v error -y -i "$out" -vf "select=eq(n\,$f)" -frames:v 1 "$EVID/showcase-stills/f$f.png"; done
    ffmpeg -v error -y -i "$out" -vf "fps=1/3,scale=480:-1,tile=4x2" -frames:v 1 "$EVID/showcase-contact.png"
    cp "$out" "$EVID/speaker-qris.mp4"
    exit $rc ;;
  *) echo "unknown job $kind" >&2; exit 2 ;;
esac
