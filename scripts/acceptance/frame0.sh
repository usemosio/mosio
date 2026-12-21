#!/usr/bin/env bash
# frames-4: frame 0 is the same state whether it is the first frame a fresh page renders or is reached by seeking back.
#   fixtures/gsap-frame0: paused GSAP timelines with zero-duration `tl.set(el, {autoAlpha: 1}, 0)`. GSAP does not
#   render a zero-duration tween at time 0 when the playhead is already there, and reverts it when 0 is reached by
#   rewinding, so frame 0 used to depend on the path taken. Frame 0 must show the elements the set makes visible.
#   Also: faults/f8-shared-syntax-error names the broken shared module in its message.
# Run as root in the sandbox (rendering happens as the `mosio` user); standalone or from frames.sh.
set -uo pipefail
REPO="$(cd "$(dirname "$0")/../.." && pwd)"; cd "$REPO"
OUT=/home/mosio/acc-frame0; F="$REPO/fixtures"
[ -x target/release/mosio ] || cargo build --release --locked 2>&1 | tail -1
chmod -R o+rX "$REPO"
scripts/as-user.sh "rm -rf $OUT && mkdir -p $OUT"
fails=0
run() { scripts/as-user.sh "$1"; }
for sc in s sets; do
  for order in "0" "1,0" "5,0" "9,0"; do
    tag=$sc-$(echo "$order" | tr , _)
    run "mosio frames $F/gsap-frame0 --scene $sc --frames $order --order seq --pages 1 --png-dir $OUT/png-$tag -o $OUT/f-$tag.json > $OUT/f-$tag.log 2>&1" || { fails=$((fails+1)); echo "  frames $sc --frames $order failed: $(tail -c 300 $OUT/f-$tag.log)"; }
  done
  h0=$(jq -r '.frames[0]' $OUT/f-$sc-0.json 2>/dev/null)
  # a fresh page and a page that rendered a later frame first must agree on frame 0 (manifests list frames by number)
  for t in 1_0 5_0 9_0; do
    h=$(jq -r '.frames[0]' $OUT/f-$sc-$t.json 2>/dev/null)
    if [ -n "$h0" ] && [ "$h0" = "$h" ]; then echo "  $sc: frame 0 fresh == frame 0 after $t"; else fails=$((fails+1)); echo "  MISMATCH $sc: frame 0 fresh $h0 vs after $t $h"; fi
  done
  # the box the set makes visible is on screen at frame 0 (pixel inside it is yellow, not the #102030 background)
  px=$(python3 -I - "$OUT/png-$sc-0/$sc-00000.png" <<'PY'
import sys, zlib, struct
d = open(sys.argv[1], 'rb').read(); i = 8; idat = b''
while i < len(d):
    n, t = struct.unpack('>I4s', d[i:i+8]); b = d[i+8:i+8+n]
    if t == b'IHDR': w, h, bd, ct = struct.unpack('>IIBB', b[:10])
    if t == b'IDAT': idat += b
    i += 12 + n
bpp = {2: 3, 6: 4}[ct]; raw = zlib.decompress(idat); st = w * bpp; prev = bytearray(st); rows = []; p = 0
for _ in range(h):
    f = raw[p]; line = bytearray(raw[p+1:p+1+st]); p += 1 + st
    for k in range(st):
        a = line[k-bpp] if k >= bpp else 0; b = prev[k]; c = prev[k-bpp] if k >= bpp else 0
        if f == 1: line[k] = (line[k] + a) & 255
        elif f == 2: line[k] = (line[k] + b) & 255
        elif f == 3: line[k] = (line[k] + (a + b) // 2) & 255
        elif f == 4:
            pa, pb, pc = abs(b - c), abs(a - c), abs(a + b - 2 * c)
            line[k] = (line[k] + (a if pa <= pb and pa <= pc else b if pb <= pc else c)) & 255
    rows.append(line); prev = line
x, y = 50, 90
print(rows[y][x*bpp], rows[y][x*bpp+1], rows[y][x*bpp+2])
PY
  )
  if [ "$px" = "255 204 0" ]; then echo "  $sc: frame 0 shows the box made visible by tl.set at 0 (pixel $px)"; else fails=$((fails+1)); echo "  $sc: frame 0 is missing the box (pixel at 50,90 = '$px', want '255 204 0')"; fi
done
fault() { # fixture expected-code message-fragment
  run "mosio frames $F/faults/$1 --frames 0 --png-dir $OUT/fault-$1 > $OUT/fault-$1.json 2>&1"
  code=$(jq -r .code $OUT/fault-$1.json 2>/dev/null); msg=$(jq -r .error $OUT/fault-$1.json 2>/dev/null)
  if [ "$code" = "$2" ] && [[ "$msg" == *"$3"* ]]; then echo "  $1 -> $code names $3"; else fails=$((fails+1)); echo "  $1 -> got '$code': $msg (expected $2 naming $3)"; fi
}
fault f8-shared-syntax-error E_SCENE_SCRIPT_ERROR shared/broken.js
[ $fails = 0 ] && echo "== frames-4 PASS" || echo "== frames-4 FAIL"
[ $fails = 0 ]
