#!/usr/bin/env bash
# Stills acceptance, run as root in the sandbox; rendering happens as the `mosio` user.
#   stills-1 a batch preview (`mosio preview --at SCENE=F,F ...`, scenes in parallel, replayed frames skipping
#         screenshots and video seeks) returns, for every scene and frame, exactly the pixels of the same frame of a
#         sequential render of that scene (raw RGBA hash), on every scene of the frames acceptance projects
#   stills-2 one `still` progress event per still on stderr, each with the image and hash of the result
set -uo pipefail
REPO="$(cd "$(dirname "$0")/../.." && pwd)"; cd "$REPO"
OUT=/home/mosio/acc-stills; F="$REPO/fixtures"
cargo build --release --locked 2>&1 | tail -1
chmod -R o+rX "$REPO"
scripts/as-user.sh "rm -rf $OUT && mkdir -p $OUT"
declare -A R; fails=0
run() { scripts/as-user.sh "$1"; }
projects=( "w1-kinetic:main" "w7-vartime:vt" "w7-entropy:e" "w3-promo:hook product features demo chart cta" "w4-effects:filters css3d svgfx masks canvas webgl webgpu" )
for pr in "${projects[@]}"; do
  proj=${pr%%:*}; scenes=${pr#*:}; at=""; plan=()
  for sc in $scenes; do
    n=$(jq -r --arg s "$sc" '.scenes[]|select(.id==$s).frames' "$F/$proj/mosio.json")
    mid=$(awk -v n="$n" -v seed="$(printf %s "$proj/$sc" | cksum | cut -d" " -f1)" 'BEGIN{srand(seed); print 1+int(rand()*(n-2))}')
    at="$at --at $sc=$mid,$((n-1))"; plan+=("$sc:$mid:$((n-1)):$n")
    run "mosio frames $F/$proj --scene $sc --frames 0..$n -o $OUT/$proj-$sc.seq.json > /dev/null 2>&1"
  done
  run "mosio preview $F/$proj $at -o $OUT/$proj-img --progress jsonl > $OUT/$proj.json 2> $OUT/$proj.err"
  bad=0
  for e in "${plan[@]}"; do
    IFS=: read -r sc a b n <<<"$e"
    for f in $a $b; do
      want=$(jq -r ".frames[$f]" $OUT/$proj-$sc.seq.json)
      got=$(jq -r --arg s "$sc" --argjson f "$f" '.stills[]|select(.scene==$s and .frame==$f).hash' $OUT/$proj.json)
      [ -n "$want" ] && [ "$want" = "$got" ] || { bad=$((bad+1)); echo "  MISMATCH: $proj/$sc frame $f sequential=${want:0:12} still=${got:0:12}"; }
    done
  done
  want_ev=$(jq '.stills|length' $OUT/$proj.json); got_ev=$(grep -c '"event":"still"' $OUT/$proj.err)
  if [ $bad = 0 ]; then echo "  stills == sequential frames: $proj ($want_ev stills, $got_ev progress events)"; else fails=$((fails+1)); fi
  [ "$want_ev" = "$got_ev" ] || { R[stills-2]=FAIL; echo "  EVENTS: $proj $got_ev events for $want_ev stills"; }
done
[ $fails = 0 ] && R[stills-1]=PASS || R[stills-1]=FAIL
[ -n "${R[stills-2]:-}" ] || R[stills-2]=PASS
for k in stills-1 stills-2; do echo "== $k ${R[$k]}"; done
jq -n --arg a1 "${R[stills-1]}" --arg a2 "${R[stills-2]}" '{"stills-1":$a1,"stills-2":$a2}' > $OUT/summary.json
! grep -q FAIL $OUT/summary.json
