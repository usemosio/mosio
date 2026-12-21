#!/usr/bin/env bash
# Deterministic-frames acceptance, run as root in the sandbox; rendering happens as the `mosio` user.
#   frames-1 frame-order independence: every frame of each scene rendered sequentially twice (identical), and 12
#         frames in seeded random order spread over 3 browsers == the same frames of the sequential run (raw RGBA)
#         on W1 (GSAP), W3 x6 (CSS, WAAPI, GSAP, video, rAF+async data, transitions), W4 x7, W7-vartime, W7-entropy (seeded random/crypto, Date, spring)
#   frames-2 fault fixtures yield the right error code and no frame: f1 slow font, f2 handle, f3 broken image,
#         f4 undeclared read, f5 script error
#   frames-4 frame 0 on a fresh page == frame 0 after seeking elsewhere (GSAP tl.set at 0); a shared-module syntax error names its file (frame0.sh)
#   frames-3 doctor reports the pinned renderer; pages run with the Chromium sandbox on (non-root)
#   frames-5 single frames seek straight to the frame with --direct or "seek": "direct"; stateful scenes fall back to
#         replay; a long replay reports progress on stderr; media frame seeks one scene frame (direct-seek.sh)
#   frames-6 a plain WebGL canvas through the readback present == through the compositor, frames change (gl-readback-check.sh)
set -uo pipefail
REPO="$(cd "$(dirname "$0")/../.." && pwd)"; cd "$REPO"
OUT=/home/mosio/acc-frames; F="$REPO/fixtures"
cargo build --release --locked 2>&1 | tail -1
chmod -R o+rX "$REPO"
scripts/as-user.sh "rm -rf $OUT && mkdir -p $OUT"
declare -A R; fails=0
run() { scripts/as-user.sh "$1"; }
pairs=( "w1-kinetic:main" "w7-vartime:vt" "w7-entropy:e" )
for s in hook product features demo chart cta; do pairs+=("w3-promo:$s"); done
for s in filters css3d svgfx masks canvas webgl webgpu; do pairs+=("w4-effects:$s"); done
for pr in "${pairs[@]}"; do
  proj=${pr%%:*}; sc=${pr##*:}; tag="$proj-$sc"
  n=$(jq -r --arg s "$sc" '.scenes[]|select(.id==$s).frames' "$F/$proj/mosio.json")
  # 12 frames in seeded random order (always including the last), spread over 3 independent browsers
  sub=$(awk -v n="$n" -v seed="$(printf %s "$tag" | cksum | cut -d" " -f1)" 'BEGIN{srand(seed); for(i=0;i<11;i++) printf "%d,", int(rand()*n); print n-1}')
  run "mosio frames $F/$proj --scene $sc --order seq --pages 1 -o $OUT/$tag.seq.json > $OUT/$tag.seq.log 2>&1"
  run "mosio frames $F/$proj --scene $sc --order seq --pages 1 -o $OUT/$tag.seq2.json > $OUT/$tag.seq2.log 2>&1"
  run "mosio frames $F/$proj --scene $sc --frames $sub --order random --pages 3 -o $OUT/$tag.rnd.json > $OUT/$tag.rnd.log 2>&1"
  uniq=$(echo "$sub" | tr , '\n' | sort -n | uniq | paste -sd,)
  run "jq --argjson idx '[$uniq]' '.frames = [.frames[\$idx[]]]' $OUT/$tag.seq.json > $OUT/$tag.seqsub.json"
  if run "mosio oracle compare $OUT/$tag.seq.json $OUT/$tag.seq2.json > $OUT/$tag.cmp2.json" && run "mosio oracle compare $OUT/$tag.seqsub.json $OUT/$tag.rnd.json > $OUT/$tag.cmp.json"; then
    echo "  order-independent + repeatable: $tag ($n frames seq x2; random [$sub] on 3 browsers; replayed $(jq -r .stages.replayed_frames $OUT/$tag.rnd.log); seq $(jq -r '.wall_ms/1000|floor' $OUT/$tag.seq.log)s)"
  else
    fails=$((fails+1)); echo "  MISMATCH: $tag seq2=$(jq -c '{equal,mismatched_frames}' $OUT/$tag.cmp2.json 2>/dev/null) rnd=$(jq -c '{equal,mismatched,frames_b}' $OUT/$tag.cmp.json 2>/dev/null) $(tail -c 300 $OUT/$tag.rnd.log)"
  fi
done
[ $fails = 0 ] && R[frames-1]=PASS || R[frames-1]=FAIL
a2=0
fault() { # name expected-code extra-args
  run "mosio frames $F/faults/$1 --frames 0 $3 --png-dir $OUT/fault-$1 > $OUT/fault-$1.json 2>&1"; local code
  code=$(jq -r .code $OUT/fault-$1.json 2>/dev/null); n=$(ls $OUT/fault-$1 2>/dev/null | wc -l)
  if [ "$code" = "$2" ] && [ "$n" = 0 ]; then echo "  $1 -> $code, 0 frames"; else a2=1; echo "  $1 -> got '$code' ($n frames), expected $2: $(jq -r .error $OUT/fault-$1.json 2>/dev/null | head -c 300)"; fi
}
fault f1-slow-font E_BARRIER_TIMEOUT "--timeout-ms 5000 --delay /assets/fonts/Inter-Bold.otf=60000"
fault f2-never-resolving-handle E_BARRIER_TIMEOUT "--timeout-ms 5000"
fault f3-broken-image E_ASSET_DECODE ""
fault f4-undeclared-fetch E_UNDECLARED_READ ""
fault f5-script-error E_SCENE_SCRIPT_ERROR ""
[ $a2 = 0 ] && R[frames-2]=PASS || R[frames-2]=FAIL
for f in f1-slow-font f2-never-resolving-handle; do echo "  $f detail: $(jq -r .error $OUT/fault-$f.json | head -c 220)"; done
scripts/as-user.sh "mosio doctor > $OUT/doctor.json" ; R[frames-3]=$( [ "$(jq -r '.checks[]|select(.name=="chrome.sandbox").status' $OUT/doctor.json)" = ok ] && echo PASS || echo FAIL)
scripts/acceptance/frame0.sh && R[frames-4]=PASS || R[frames-4]=FAIL
scripts/acceptance/direct-seek.sh && R[frames-5]=PASS || R[frames-5]=FAIL
run "$REPO/scripts/gl-readback-check.sh \$(command -v mosio) $OUT/gl-readback" && R[frames-6]=PASS || R[frames-6]=FAIL
for k in frames-1 frames-2 frames-3 frames-4 frames-5 frames-6; do echo "== $k ${R[$k]}"; done
jq -n --arg a1 "${R[frames-1]}" --arg a2 "${R[frames-2]}" --arg a3 "${R[frames-3]}" --arg a4 "${R[frames-4]}" --arg a5 "${R[frames-5]}" --arg a6 "${R[frames-6]}" '{"frames-1":$a1,"frames-2":$a2,"frames-3":$a3,"frames-4":$a4,"frames-5":$a5,"frames-6":$a6}' > $OUT/summary.json
! grep -q FAIL $OUT/summary.json
