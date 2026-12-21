#!/usr/bin/env bash
# Camera acceptance (docs/PROJECT-FORMAT.md "Camera"), run as root in the sandbox; rendering happens as the `mosio` user.
#   camera-1 fixtures/camera (earth-zoom, tour with hold auto + parallax, zoom-through + shake): every frame of each scene
#            rendered twice sequentially (identical frame hashes), the middle frame rendered by a direct seek on a fresh
#            page equals the same frame of the straight render, and 12 frames in seeded random order on 3 browsers equal
#            the sequential ones. The camera really moves (many distinct frames).
#   camera-2 typed errors reach the render: unknown target, overlapping shots, a bad shot
# Stills for the report go to $OUT/stills/.
set -uo pipefail
REPO="$(cd "$(dirname "$0")/../.." && pwd)"; cd "$REPO"
OUT=/home/mosio/acc-camera; F="$REPO/fixtures"
[ -x target/release/mosio ] || cargo build --release --locked 2>&1 | tail -1
chmod -R o+rX "$REPO"
scripts/as-user.sh "rm -rf $OUT && mkdir -p $OUT"
fails=0
run() { scripts/as-user.sh "$1"; }
for sc in earth tour through; do
  n=$(jq -r --arg s "$sc" '.scenes[]|select(.id==$s).frames' "$F/camera/mosio.json"); mid=$((n / 2))
  sub=$(awk -v n="$n" -v seed="$(printf %s "$sc" | cksum | cut -d" " -f1)" 'BEGIN{srand(seed); for(i=0;i<11;i++) printf "%d,", int(rand()*n); print n-1}')
  run "mosio frames $F/camera --scene $sc --order seq --pages 1 -o $OUT/$sc.seq.json > $OUT/$sc.seq.log 2>&1" || { fails=$((fails+1)); echo "  $sc: render failed: $(tail -c 400 $OUT/$sc.seq.log)"; continue; }
  run "mosio frames $F/camera --scene $sc --order seq --pages 1 -o $OUT/$sc.seq2.json > $OUT/$sc.seq2.log 2>&1"
  run "mosio frames $F/camera --scene $sc --frames $mid --pages 1 --png-dir $OUT/png-$sc-mid -o $OUT/$sc.mid.json > $OUT/$sc.mid.log 2>&1"
  run "mosio frames $F/camera --scene $sc --frames $sub --order random --pages 3 -o $OUT/$sc.rnd.json > $OUT/$sc.rnd.log 2>&1"
  uniq=$(echo "$sub" | tr , '\n' | sort -n | uniq | paste -sd,)
  run "jq --argjson i $mid '.frames = [.frames[\$i]]' $OUT/$sc.seq.json > $OUT/$sc.seqmid.json"
  run "jq --argjson idx '[$uniq]' '.frames = [.frames[\$idx[]]]' $OUT/$sc.seq.json > $OUT/$sc.seqsub.json"
  ok=1
  run "mosio oracle compare $OUT/$sc.seq.json $OUT/$sc.seq2.json > $OUT/$sc.cmp-twice.json" || { ok=0; echo "  $sc: two renders differ"; }
  run "mosio oracle compare $OUT/$sc.seqmid.json $OUT/$sc.mid.json > $OUT/$sc.cmp-mid.json" || { ok=0; echo "  $sc: seek to frame $mid != straight render"; }
  run "mosio oracle compare $OUT/$sc.seqsub.json $OUT/$sc.rnd.json > $OUT/$sc.cmp-rnd.json" || { ok=0; echo "  $sc: random-order frames differ from the straight render"; }
  d=$(jq -r '.frames|unique|length' "$OUT/$sc.seq.json")
  [ "$d" -ge $((n / 6)) ] || { ok=0; echo "  $sc: only $d distinct frames of $n: the camera does not move"; }
  [ $ok = 1 ] && echo "  $sc: $n frames x2 identical; seek to $mid == straight; random [$sub] on 3 browsers equal; $d distinct frames" || fails=$((fails+1))
done
# stills: a spread of frames per scene
run "mkdir -p $OUT/stills"
for pair in earth:0,30,55,99 tour:0,45,100,230 through:0,40,70,89; do
  sc=${pair%%:*}; fr=${pair##*:}
  run "mosio frames $F/camera --scene $sc --frames $fr --pages 1 --png-dir $OUT/stills/$sc -o $OUT/stills/$sc.json > $OUT/stills/$sc.log 2>&1" || echo "  stills $sc failed"
done
# typed errors
fault() { # name project-dir expected-code
  run "mosio frames $2 --frames 0 --png-dir $OUT/fault-$1 > $OUT/fault-$1.json 2>&1"
  code=$(jq -r .code $OUT/fault-$1.json 2>/dev/null); n=$(ls $OUT/fault-$1 2>/dev/null | wc -l)
  if [ "$code" = "$3" ] && [ "$n" = 0 ]; then echo "  $1 -> $code, 0 frames: $(jq -r .error $OUT/fault-$1.json | head -c 160)"; else fails=$((fails+1)); echo "  $1 -> got '$code' ($n frames), expected $3: $(jq -r .error $OUT/fault-$1.json 2>/dev/null | head -c 300)"; fi
}
fault unknown-target "$F/faults/f9-camera-unknown-target" E_CAMERA_UNKNOWN_TARGET
for v in overlap:E_CAMERA_OVERLAP:'[{"shot":"zoom-in","to":"here","dur":2},{"shot":"pan","to":"here","at":1,"dur":1}]' bad-shot:E_CAMERA_BAD_SHOT:'[{"shot":"fly","to":"here"}]'; do
  name=${v%%:*}; rest=${v#*:}; want=${rest%%:*}; json=${rest#*:}
  w=$OUT/src-$name; run "rm -rf $w && cp -r $F/faults/f9-camera-unknown-target $w"
  python3 -I - "$w/scenes/s.html" "$json" <<'PY'
import re, sys
p, j = sys.argv[1], sys.argv[2]
s = open(p).read()
open(p, "w").write(re.sub(r'(<script type="application/mosio-camera">).*?(</script>)', lambda m: m.group(1) + j + m.group(2), s, flags=re.S))
PY
  chmod -R o+rX "$w"
  fault "$name" "$w" "$want"
done
[ $fails = 0 ] && echo "== camera PASS" || echo "== camera FAIL"
[ $fails = 0 ]
