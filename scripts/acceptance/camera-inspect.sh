#!/usr/bin/env bash
# Camera readability checks of `mosio inspect` (docs/CLI.md "Camera checks"), run as root in the sandbox; Mosio runs as `mosio`.
#   camera-inspect-1 fixtures/camera-inspect: the clean scene has no W_CAMERA_* finding, and every other scene has exactly the
#                    one code it was built to trigger (read time, text cut, move speed, motion behind text, shake, empty edges)
#   camera-inspect-2 fixtures/camera-inspect-vertical (9:16): the clean tour has none, the text in the top band is W_CAMERA_SAFE_ZONE
#   camera-inspect-3 every camera finding names its scene, shot, time range and a numeric fix, and points at the source
#   camera-inspect-4 deterministic: a second run gives identical camera findings
set -uo pipefail
REPO="$(cd "$(dirname "$0")/../.." && pwd)"; cd "$REPO"
W=/home/mosio/acc-camera-inspect; F="$REPO/fixtures"
[ -x target/release/mosio ] || cargo build --release --locked 2>&1 | tail -1
chmod -R o+rX "$REPO"
u() { scripts/as-user.sh "$1"; }
u "rm -rf $W && mkdir -p $W"
fails=0
cam='[.findings[]|select(.code|startswith("W_CAMERA_"))]'
u "mosio inspect $F/camera-inspect --timeout-ms 5000 -o $W/a > $W/a.json 2> $W/a.err"
u "mosio inspect $F/camera-inspect-vertical --timeout-ms 5000 -o $W/v > $W/v.json 2> $W/v.err"
u "mosio inspect $F/camera-inspect --timeout-ms 5000 -o $W/a2 > $W/a2.json 2> $W/a2.err"
check() { # json scene expected-codes (sorted, comma separated, empty for none)
  got=$(jq -r --arg s "$2" "[$cam[]|select(.scene==\$s)|.code]|unique|join(\",\")" "$1")
  if [ "$got" = "$3" ]; then echo "  $2: ${got:-no camera findings}"; else fails=$((fails+1)); echo "  $2: got '$got', expected '$3'"; fi
}
check $W/a.json good ""
check $W/a.json read W_CAMERA_READ_TIME
check $W/a.json cut W_CAMERA_TEXT_CUT
check $W/a.json speed W_CAMERA_MOVE_SPEED
check $W/a.json behind W_CAMERA_MOTION_BEHIND_TEXT
check $W/a.json shake W_CAMERA_SHAKE
check $W/a.json edges W_CAMERA_EMPTY_EDGES
check $W/v.json good ""
check $W/v.json safe W_CAMERA_SAFE_ZONE
# the shake scene has both a long shake and a repeated one
n=$(jq -r '[.findings[]|select(.code=="W_CAMERA_SHAKE")|.reason]|sort|join(",")' $W/a.json)
[ "$n" = "long,repeated" ] || { fails=$((fails+1)); echo "  shake reasons: '$n', expected long,repeated"; }
# inspect-level: no error findings and no skipped pass
for j in a v; do
  e=$(jq '.errors' $W/$j.json); k=$(jq '[.findings[]|select(.code=="W_CAMERA_SKIPPED")]|length' $W/$j.json)
  [ "$e" = 0 ] && [ "$k" = 0 ] || { fails=$((fails+1)); echo "  $j: errors=$e skipped=$k: $(jq -c '[.findings[]|select(.severity=="error" or .code=="W_CAMERA_SKIPPED")|{code,scene,detail}]' $W/$j.json | head -c 600)"; }
done
# actionable fields
bad=$(jq -s "[.[]|$cam[]|select((.shot|type)!=\"number\" or (.range_s|length)!=2 or (.fix|test(\"[0-9]\")|not) or (.fix_options|length)==0 or (.at|type)!=\"string\" or (.camera_at|type)!=\"string\")]|length" $W/a.json $W/v.json)
[ "$bad" = 0 ] && echo "  every camera finding has shot, range_s, a numeric fix, fix_options and its source" || { fails=$((fails+1)); echo "  $bad camera findings lack shot, range_s, a numeric fix or a source"; }
# deterministic
d1=$(jq -S "$cam|map(del(.evidence_image))" $W/a.json | sha256sum); d2=$(jq -S "$cam|map(del(.evidence_image))" $W/a2.json | sha256sum)
[ "$d1" = "$d2" ] && echo "  second run: identical camera findings" || { fails=$((fails+1)); echo "  camera findings differ between two runs"; }
echo "  $(jq -c "[$cam[]|{code,scene,shot,range_s,fix}]" $W/a.json $W/v.json | head -c 4000)"
[ $fails = 0 ] && echo "== camera-inspect PASS" || echo "== camera-inspect FAIL"
[ $fails = 0 ]
