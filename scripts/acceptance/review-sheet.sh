#!/usr/bin/env bash
# Review-sheet acceptance (`mosio review-sheet`), through real CLI processes and a real Chromium. Run as root in the
# sandbox; Mosio runs as `mosio`.
#   review-sheet-1 W3 promo (6 scenes, 5 crossfades/wipes): 12 tiles (first, last, before/after of every seam), the
#                  sheet, the phone sheet and the manifest are written; tiles are labelled with roles in film order
#   review-sheet-2 a cut seam (one transition removed): before = the last frame, after = frame 0, kind "cut"
#   review-sheet-3 determinism: a second run gives byte-identical sheets and manifest
#   review-sheet-4 --ids changes the sheet; a single-scene film gives two tiles (first, last)
set -uo pipefail
REPO="$(cd "$(dirname "$0")/../.." && pwd)"; cd "$REPO"
W=/home/mosio/acc-review-sheet; F="$REPO/fixtures"
cargo build --release --locked 2>&1 | tail -1
chmod -R o+rX "$REPO"
u() { scripts/as-user.sh "$1"; }
declare -A R
u "rm -rf $W && mkdir -p $W"

# review-sheet-1
u "mosio review-sheet $F/w3-promo --phone -o $W/a > $W/a.json"
m=$W/a/review-sheet.json
echo "  w3: $(jq -c '{ok,tiles,seams,blake3}' $W/a.json)"
echo "  roles: $(u "jq -c '[.tiles[]|.roles|join(\"+\")]' $m")"
tiles=$(jq .tiles $W/a.json); seams=$(jq .seams $W/a.json)
order=$(u "jq '[.tiles[].film_frame] as \$f | \$f == (\$f|sort)' $m")
pw=$(u "jq .phone_sheet.phone_width $m"); fmt=$(u "jq -r .format $m")
s1=$(u "jq -c '.seams[0]|{kind,before:.before.frame,after:.after.frame,film_frame}' $m")
echo "  seam 1: $s1; phone width $pw; format $fmt"
[ "$tiles" = 12 ] && [ "$seams" = 5 ] && [ "$order" = true ] && [ "$pw" = 390 ] && [ "$fmt" = mosio.review-sheet/1 ] \
  && [ "$s1" = '{"kind":"crossfade","before":300,"after":15,"film_frame":300}' ] \
  && u "test -s $W/a/review-sheet.png && test -s $W/a/review-sheet-phone.png" && R[review-sheet-1]=PASS || R[review-sheet-1]=FAIL

# review-sheet-2: features -> demo becomes a cut
u "cp -r $F/w3-promo $W/cut && jq 'del(.transitions[2])' $F/w3-promo/mosio.json > $W/cut/mosio.json"
u "mosio review-sheet $W/cut -o $W/c > $W/c.json"
s3=$(u "jq -c '.seams[2]|{kind,before:.before.frame,after:.after.frame,film_frame}' $W/c/review-sheet.json")
echo "  cut seam: $s3"
[ "$s3" = '{"kind":"cut","before":314,"after":0,"film_frame":915}' ] && R[review-sheet-2]=PASS || R[review-sheet-2]=FAIL

# review-sheet-3: same project, same bytes
u "mosio review-sheet $F/w3-promo --phone -o $W/b > $W/b.json"
same=0
for f in review-sheet.png review-sheet-phone.png review-sheet.json; do u "cmp -s $W/a/$f $W/b/$f" && same=$((same+1)) || echo "  DIFFERS: $f"; done
echo "  identical outputs on a second run: $same/3"
[ "$same" = 3 ] && R[review-sheet-3]=PASS || R[review-sheet-3]=FAIL

# review-sheet-4
u "mosio review-sheet $F/w3-promo --ids -o $W/ids > $W/ids.json"
u "mosio review-sheet $F/w1-kinetic -o $W/w1 > $W/w1.json"
roles1=$(u "jq -c '[.tiles[].roles]' $W/w1/review-sheet.json")
echo "  --ids blake3 $(jq -r .blake3 $W/ids.json) vs $(jq -r .blake3 $W/a.json); w1 roles $roles1"
[ "$(jq -r .blake3 $W/ids.json)" != "$(jq -r .blake3 $W/a.json)" ] && [ "$roles1" = '[["first"],["last"]]' ] \
  && R[review-sheet-4]=PASS || R[review-sheet-4]=FAIL

for k in review-sheet-1 review-sheet-2 review-sheet-3 review-sheet-4; do echo "== $k ${R[$k]}"; done
jq -n '$ARGS.named' --arg A1 "${R[review-sheet-1]}" --arg A2 "${R[review-sheet-2]}" --arg A3 "${R[review-sheet-3]}" \
  --arg A4 "${R[review-sheet-4]}" > /tmp/acc-review-sheet.json
u "cp /tmp/acc-review-sheet.json $W/summary.json" 2>/dev/null || cp /tmp/acc-review-sheet.json $W/summary.json
! grep -q FAIL /tmp/acc-review-sheet.json
