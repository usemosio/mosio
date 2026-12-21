#!/usr/bin/env bash
# Incremental-render acceptance on Chromium-rendered output. Run as root; rendering runs as `mosio`.
# Every incremental render is compared with a clean render (--no-cache, empty cache) of the same revision on
# RAW pre-encode frame hashes + mixed PCM (primary), and on decoded MP4 frames (secondary).
#   incremental-1  warm unchanged re-render: 100% hits, identical output
#   incremental-2  W6 a–e (one word, image swap, scene duration, global font, reorder): identical to clean (A2–A6 analogues)
#   incremental-3  plan == actual: units `mosio plan` predicts as misses are exactly the units render re-renders
#   incremental-4  planner precision vs edits.json `expect` (dirty scenes) — reported; over-invalidation allowed, under not
#   incremental-5  rollback to base: 100% hits, no CAS growth, identical to clean (A9)
#   incremental-6  corrupt cache blob is a miss, never served; output still identical (A15)
#   incremental-7  negative control: a key that omits the scene's reads must produce stale frames the oracle flags (A11)
set -uo pipefail
REPO="$(cd "$(dirname "$0")/../.." && pwd)"; cd "$REPO"
W=/home/mosio/acc-incremental; F="$REPO/fixtures"; E="$F/w6-revisions/edits.json"
cargo build --release --locked 2>&1 | tail -1
chmod -R o+rX "$REPO"
u() { scripts/as-user.sh "$1"; }
declare -A R; fail_a2=0; fail_a3=0
u "rm -rf $W && mkdir -p $W/out && cp -r $F/w3-promo $W/p"

render_pair() { # tag: incremental render + clean render + comparisons
  local t=$1
  u "cd $W && mosio plan p > out/$t.plan.json && mosio render p -m $t -o out/$t.mp4 > out/$t.inc.json && mosio render p --no-cache -o out/$t.clean.mp4 > out/$t.clean.json"
  u "cd $W && mosio oracle compare out/$t.frames.json out/$t.clean.frames.json > out/$t.cmp.json"
  u "cd $W && mosio oracle hash out/$t.mp4 -o out/$t.dec.json >/dev/null && mosio oracle hash out/$t.clean.mp4 -o out/$t.clean.dec.json >/dev/null && mosio oracle compare out/$t.dec.json out/$t.clean.dec.json > out/$t.deccmp.json"
  local pm am
  pm=$(jq -c '[.units[]|select(.status=="miss")|.id]|sort' $W/out/$t.plan.json)
  am=$(jq -c '[.segments[]|select(.status=="miss")|.id]|sort' $W/out/$t.inc.json)
  [ "$pm" = "$am" ] || { fail_a3=1; echo "  PLAN MISMATCH $t plan=$pm actual=$am"; }
  echo "  $t: raw==clean $(jq -r .equal $W/out/$t.cmp.json) (audio $(jq -r .audio_equal $W/out/$t.cmp.json)), decoded==clean $(jq -r .equal $W/out/$t.deccmp.json) | rendered $(jq -r .segments_rendered $W/out/$t.inc.json)/$(jq -r .segments_total $W/out/$t.inc.json) units, $(jq -r .frames_rendered $W/out/$t.inc.json) frames | inc $(jq -r '.profile.wall_ms/1000*10|floor/10' $W/out/$t.inc.json)s vs clean $(jq -r '.profile.wall_ms/1000*10|floor/10' $W/out/$t.clean.json)s"
  echo "    misses: $(jq -c '[.units[]|select(.status=="miss")|{id,reason:(.reason[0:120])}]' $W/out/$t.plan.json)"
}

# base (cold) render, then A1 warm unchanged
u "cd $W && mosio render p -m base -o out/base.mp4 > out/base.json"
BASE=$(jq -r .revision $W/out/base.json)
echo "  base: revision $BASE, $(jq -r .frames_rendered $W/out/base.json) frames in $(jq -r '.profile.wall_ms/1000|floor' $W/out/base.json)s, cache $(jq -r '.cache_bytes/1048576|floor' $W/out/base.json) MiB"
render_pair warm
jq -e '.equal' $W/out/warm.cmp.json >/dev/null && [ "$(jq -r .segments_rendered $W/out/warm.inc.json)" = 0 ] && R[incremental-1]=PASS || R[incremental-1]=FAIL

# W6 a–e
prec=()
for step in a-one-word b-image-swap c-duration d-global-font e-reorder; do
  u "python3 -I $REPO/scripts/apply-edit.py $E $step $W/p >/dev/null"
  render_pair "$step"
  jq -e '.equal' $W/out/$step.cmp.json >/dev/null || fail_a2=1
  exp=$(jq -c --arg s "$step" '.steps[]|select(.id==$s).expect.dirty_scenes|sort' $E)
  got=$(jq -c '[.segments[]|select(.status=="miss" and .kind=="body")|.id|ltrimstr("body:")]|sort' $W/out/$step.inc.json)
  prec+=("$step expected_dirty=$exp actual_dirty=$got")
done
[ $fail_a2 = 0 ] && R[incremental-2]=PASS || R[incremental-2]=FAIL
[ $fail_a3 = 0 ] && R[incremental-3]=PASS || R[incremental-3]=FAIL
under=0; for l in "${prec[@]}"; do echo "  precision: $l"; done
for step in a-one-word b-image-swap c-duration d-global-font e-reorder; do
  missing=$(jq -n --argjson e "$(jq -c --arg s "$step" '.steps[]|select(.id==$s).expect.dirty_scenes' $E)" --argjson g "$(jq -c '[.segments[]|select(.status=="miss" and .kind=="body")|.id|ltrimstr("body:")]' $W/out/$step.inc.json)" '$e - $g | length')
  [ "$missing" = 0 ] || under=1
done
[ $under = 0 ] && R[incremental-4]=PASS || R[incremental-4]=FAIL

# A5 rollback
before=$(u "du -sb $W/p/.mosio/cache/cas | cut -f1")
u "cd $W && mosio rollback p $BASE > out/rollback.json"
render_pair rollback
after=$(u "du -sb $W/p/.mosio/cache/cas | cut -f1")
echo "  rollback CAS growth: $((after - before)) bytes (the new revision record and plan files are outside cas/)"
jq -e '.equal' $W/out/rollback.cmp.json >/dev/null && [ "$(jq -r .segments_rendered $W/out/rollback.inc.json)" = 0 ] && [ "$after" = "$before" ] && R[incremental-5]=PASS || R[incremental-5]=FAIL
u "cd $W && mosio oracle compare out/rollback.frames.json out/base.frames.json > out/rollback-vs-base.cmp.json"
echo "  rollback == original base render: $(jq -r .equal $W/out/rollback-vs-base.cmp.json)"

# A6 corruption: truncate the blob of one cached body segment
# a blob the CURRENT plan uses (first scene run of the last render), not a stale entry
key=$(u "jq -r '.segments[0].key' $W/p/.mosio/last-render.json")
blob=$(u "jq -r .blob $W/p/.mosio/cache/ac/${key:0:2}/$key.json")
u "f=$W/p/.mosio/cache/cas/${blob:0:2}/$blob; head -c 1000 \$f > \$f.t && mv \$f.t \$f"
render_pair corrupt
jq -e '.equal' $W/out/corrupt.cmp.json >/dev/null && [ "$(jq -r .segments_rendered $W/out/corrupt.inc.json)" -ge 1 ] && R[incremental-6]=PASS || R[incremental-6]=FAIL

# A7 negative control: broken key schema + image swap -> stale frames must be flagged
u "rm -rf $W/mut && cp -r $F/w3-promo $W/mut && cd $W && MOSIO_KEY_MUTANT=omit_reads mosio render mut -o out/mut-base.mp4 > out/mut-base.json && python3 -I $REPO/scripts/apply-edit.py $E b-image-swap mut > /dev/null && MOSIO_KEY_MUTANT=omit_reads mosio render mut -o out/mut.mp4 > out/mut.json && mosio render mut --no-cache -o out/mut.clean.mp4 > out/mut.clean.json"
u "cd $W && mosio oracle compare out/mut.frames.json out/mut.clean.frames.json > out/mut.cmp.json"
echo "  mutant omit_reads after image swap: equal=$(jq -r .equal $W/out/mut.cmp.json), stale frames=$(jq -r .mismatched_frames $W/out/mut.cmp.json), rendered units=$(jq -r .segments_rendered $W/out/mut.json)"
jq -e '.equal|not' $W/out/mut.cmp.json >/dev/null && R[incremental-7]=PASS || R[incremental-7]=FAIL

for k in incremental-1 incremental-2 incremental-3 incremental-4 incremental-5 incremental-6 incremental-7; do echo "== $k ${R[$k]}"; done
jq -n '$ARGS.named' --arg A1 "${R[incremental-1]}" --arg A2 "${R[incremental-2]}" --arg A3 "${R[incremental-3]}" --arg A4 "${R[incremental-4]}" --arg A5 "${R[incremental-5]}" --arg A6 "${R[incremental-6]}" --arg A7 "${R[incremental-7]}" > /tmp/acc-incremental.json
cp /tmp/acc-incremental.json $W/summary.json
! grep -q FAIL $W/summary.json
