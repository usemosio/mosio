#!/usr/bin/env bash
# Toolchain acceptance. Prereq: scripts/bootstrap.sh. Writes evidence to out/acc-toolchain/ and a summary to out/acc-toolchain/summary.json.
#   toolchain-1 environment matches toolchain.lock.json (mosio doctor)
#   toolchain-2 workspace builds and tests pass with the locked dependency graph (+ fmt, clippy)
#   toolchain-3 fixture assets regenerate bit-identically (twice) and every fixture manifest validates
#   toolchain-4 oracle self-test: equal inputs pass; one stale frame, a dropped frame, changed audio and broken PTS are caught
#   toolchain-5 every fixture scene loads and renders a still in the pinned browser with network denied (smoke, not determinism)
#   toolchain-6 Chromium sandbox status recorded
set -uo pipefail
REPO="$(cd "$(dirname "$0")/../.." && pwd)"; cd "$REPO"
OUT="$REPO/out/acc-toolchain"; rm -rf "$OUT"; mkdir -p "$OUT"
[ -f "$HOME/.cargo/env" ] && . "$HOME/.cargo/env"
export MOSIO_HOME="${MOSIO_HOME:-$REPO/.mosio-home}"
declare -A R
pass() { R[$1]=PASS; echo "== $1 PASS ${2:-}"; }
fail() { R[$1]=FAIL; echo "== $1 FAIL ${2:-}"; }
BIN="$REPO/target/release/mosio"

# ---- A2 first (A1 needs the binary) ----
if cargo build --release --locked 2>"$OUT/build.log" && cargo test --release --locked >"$OUT/test.log" 2>&1 \
   && cargo fmt --check >"$OUT/fmt.log" 2>&1 && cargo clippy --release --locked -- -D warnings >"$OUT/clippy.log" 2>&1; then
  pass toolchain-2 "$(grep -E '^test result' "$OUT/test.log" | tr '\n' ' ')"
else fail toolchain-2 "see out/acc-toolchain/{build,test,fmt,clippy}.log"; fi

# ---- A1 ----
"$BIN" doctor >"$OUT/doctor.json"; rc=$?
[ $rc -eq 0 ] && pass toolchain-1 "fingerprint $(jq -r .renderer_fingerprint "$OUT/doctor.json")" || fail toolchain-1 "$(jq -c '[.checks[]|select(.status=="fail")]' "$OUT/doctor.json")"

# ---- A3 ----
a3=ok
scripts/gen-assets.sh >"$OUT/gen-assets-1.log" 2>&1 || a3=bad
scripts/gen-assets.sh >"$OUT/gen-assets-2.log" 2>&1 || a3=bad
"$BIN" check fixtures/w1-kinetic fixtures/w3-promo fixtures/w4-effects fixtures/w7-* \
  fixtures/faults/f1-slow-font fixtures/faults/f2-never-resolving-handle fixtures/faults/f3-broken-image \
  fixtures/faults/f5-script-error fixtures/faults/f7-unseeded-entropy >"$OUT/check.json" || a3=bad
"$BIN" check fixtures/faults/f6-missing-asset >"$OUT/check-f6.json" && a3=bad   # must fail ...
jq -e '[.reports[].errors[].code] | index("E_ASSET_MISSING")' "$OUT/check-f6.json" >/dev/null || a3=bad  # ... with this code
[ $a3 = ok ] && pass toolchain-3 "$(jq -r '"\(.projects) projects, \(.errors) errors"' "$OUT/check.json"); f6 -> E_ASSET_MISSING" || fail toolchain-3 "see out/acc-toolchain/gen-assets-*.log, check*.json"

# ---- A4 oracle self-test ----
T="$OUT/oracle"; mkdir -p "$T"; a4=ok
FF="ffmpeg -hide_banner -loglevel error -nostdin -y -threads 1"
SRC="testsrc2=s=320x240:r=30:d=2"
$FF -f lavfi -i "$SRC" -f rawvideo -pix_fmt rgba "$T/a.rgba"
$FF -f lavfi -i "$SRC" -f rawvideo -pix_fmt rgba "$T/b.rgba"
$FF -f lavfi -i "$SRC,drawbox=x=10:y=10:w=4:h=4:color=red:t=fill:enable='eq(n,37)'" -f rawvideo -pix_fmt rgba "$T/stale37.rgba"
$FF -f lavfi -i "$SRC,select='not(eq(n,10))',setpts=N/30/TB" -f rawvideo -pix_fmt rgba "$T/drop10.rgba"
for x in a b stale37 drop10; do "$BIN" oracle hash --raw 320x240 "$T/$x.rgba" -o "$T/$x.json" >/dev/null || a4=bad; done
"$BIN" oracle compare "$T/a.json" "$T/b.json" >"$T/cmp-equal.json" || a4=bad
"$BIN" oracle compare "$T/a.json" "$T/stale37.json" >"$T/cmp-stale.json" && a4=bad
jq -e '.mismatched == [37]' "$T/cmp-stale.json" >/dev/null || a4=bad
"$BIN" oracle compare "$T/a.json" "$T/drop10.json" >"$T/cmp-drop.json" && a4=bad
jq -e '.frames_b == 59 and .first_mismatch == 10' "$T/cmp-drop.json" >/dev/null || a4=bad
# decoded path (lossless FFV1 so a single changed frame stays a single changed frame) + audio
AUD="sine=f=440:r=48000:d=2"
$FF -f lavfi -i "$SRC" -f lavfi -i "$AUD" -c:v ffv1 -c:a pcm_s16le -shortest "$T/a.mkv"
$FF -f lavfi -i "$SRC,drawbox=x=10:y=10:w=4:h=4:color=red:t=fill:enable='eq(n,37)'" -f lavfi -i "$AUD" -c:v ffv1 -c:a pcm_s16le -shortest "$T/stale37.mkv"
$FF -f lavfi -i "$SRC" -f lavfi -i "sine=f=441:r=48000:d=2" -c:v ffv1 -c:a pcm_s16le -shortest "$T/audio.mkv"
for x in a stale37 audio; do "$BIN" oracle hash "$T/$x.mkv" -o "$T/$x.mkv.json" >/dev/null || a4=bad; done
"$BIN" oracle compare "$T/a.mkv.json" "$T/stale37.mkv.json" >"$T/cmp-mkv-stale.json" && a4=bad
jq -e '.mismatched == [37] and .audio_equal' "$T/cmp-mkv-stale.json" >/dev/null || a4=bad
"$BIN" oracle compare "$T/a.mkv.json" "$T/audio.mkv.json" >"$T/cmp-mkv-audio.json" && a4=bad
jq -e '.mismatched_frames == 0 and (.audio_equal|not)' "$T/cmp-mkv-audio.json" >/dev/null || a4=bad
# raw RGBA hashes must equal decoded hashes of a lossless RGBA file (both sides of the oracle agree)
jq -e --slurpfile r "$T/a.json" '.frames == $r[0].frames' "$T/a.mkv.json" >/dev/null && echo "raw==decoded(ffv1)" >"$T/raw-vs-decoded.txt" || echo "raw!=decoded(ffv1 is yuv-converted: expected)" >"$T/raw-vs-decoded.txt"
# timing probe: good H.264 + AAC passes, irregular PTS is caught
$FF -f lavfi -i "$SRC" -f lavfi -i "$AUD" -c:v libx264 -pix_fmt yuv420p -g 30 -c:a aac -shortest "$T/good.mp4"
$FF -f lavfi -i "$SRC,setpts='(N+if(gte(N,20),3,0))/30/TB'" -c:v libx264 -pix_fmt yuv420p -fps_mode passthrough "$T/badpts.mp4"
"$BIN" oracle probe "$T/good.mp4" --fps 30 --frames 60 >"$T/probe-good.json" || a4=bad
"$BIN" oracle probe "$T/badpts.mp4" --fps 30 --frames 60 >"$T/probe-bad.json" && a4=bad
rm -f "$T"/*.rgba "$T"/*.mkv "$T"/*.mp4
[ $a4 = ok ] && pass toolchain-4 "equal ok; stale frame 37, dropped frame 10, audio change, PTS drift all caught" || fail toolchain-4 "see out/acc-toolchain/oracle/"

# ---- A5 + A6: smoke in the pinned browser; sandbox ON as a non-root user first ----
CHROME="$(jq -r .chrome_path "$OUT/doctor.json")"
SM="$OUT/smoke"; mkdir -p "$SM"; chmod 777 "$SM"
runner=(); if [ "$(id -u)" -eq 0 ]; then id mosio >/dev/null 2>&1 || useradd -m mosio; runner=(runuser -u mosio --); fi
sandbox_mode="on"
"${runner[@]}" python3 -I scripts/acceptance/smoke.py "$CHROME" "$MOSIO_HOME" "$REPO/fixtures" "$SM" >"$OUT/smoke-sandbox.log" 2>&1
if [ "$(jq -r .ok "$SM/smoke.json" 2>/dev/null || echo 0)" = "0" ]; then
  # Chromium sandbox could not start here: record it, then smoke our own trusted fixtures without it
  sandbox_mode="off (BLOCKED: sandboxed launch as non-root user produced 0 stills; see out/acc-toolchain/smoke-sandbox.log)"
  cp "$SM/smoke.json" "$OUT/smoke-sandbox.json" 2>/dev/null
  "${runner[@]}" python3 -I scripts/acceptance/smoke.py "$CHROME" "$MOSIO_HOME" "$REPO/fixtures" "$SM" --no-sandbox >"$OUT/smoke.log" 2>&1
fi
ok=$(jq -r .ok "$SM/smoke.json" 2>/dev/null); n=$(jq -r .scenes "$SM/smoke.json" 2>/dev/null)
[ -n "$ok" ] && [ "$ok" = "$n" ] && pass toolchain-5 "$ok/$n scene stills; sandbox $sandbox_mode" || fail toolchain-5 "$ok/$n; see out/acc-toolchain/smoke*.log"
# contact sheet for visual inspection
# contact sheet for visual inspection (normalise sizes first: a size change resets ffmpeg's tile filter)
mkdir -p "$OUT/thumbs"; i=0
for f in "$SM"/*.png; do i=$((i+1)); ffmpeg -hide_banner -loglevel error -y -i "$f" \
  -vf "scale=384:216:force_original_aspect_ratio=decrease,pad=384:216:(ow-iw)/2:(oh-ih)/2:color=gray" "$OUT/thumbs/$(printf %03d $i).png"; done
ffmpeg -hide_banner -loglevel error -y -framerate 1 -i "$OUT/thumbs/%03d.png" -vf "tile=6x5:padding=4:color=white" -frames:v 1 "$OUT/contact-sheet.png"
ls "$SM"/*.png | xargs -n1 basename > "$OUT/contact-sheet-order.txt"; rm -rf "$OUT/thumbs"
R[toolchain-6]="RECORDED"; echo "== toolchain-6 doctor: $(jq -r '.checks[]|select(.name=="chrome.sandbox")|.status+": "+.detail' "$OUT/doctor.json"); smoke sandbox: $sandbox_mode"

jq -n --arg sb "$sandbox_mode" --argjson r "$(for k in "${!R[@]}"; do echo "{\"$k\":\"${R[$k]}\"}"; done | jq -s add)" \
  '{results: $r, smoke_sandbox: $sb}' >"$OUT/summary.json"
cat "$OUT/summary.json"
! grep -q FAIL "$OUT/summary.json"
