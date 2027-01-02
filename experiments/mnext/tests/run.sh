#!/bin/bash
# tests/run.sh [--update] [filter]
# Every case in tests/cases is a small Mosio project that one difference from Chromium was cut down to
# (or a whole scene of what a video can hold). Each is rendered by `mosio render --preset ref --capture png`
# (Chromium, PNG screenshots encoded without loss: the reference, kept in tests/.refpng) and by mnext, also
# without loss, so the score is the drawing and not an encoder; the worst frame's SSIM is compared with
# tests/expected.tsv. "none" there means mnext refuses the case. A case that got worse fails the run.
#   MOSIO=<mosio binary>  MNEXT=<mnext binary>  MOSIO_HOME=<dir with lib/>  MNEXT_GL=<dir with ANGLE>  JOBS=3
# Chromium does not always seek a <video> to the same frame twice: delete a case's file in tests/.refpng and
# run again before believing that a case with footage got worse.
# Files a case shares with others are in tests/blobs under their hash (assets.tsv says where they go); a
# video over 1 MB or a system font is not in the repository and its cases are skipped.
cd "$(dirname "$0")"; HERE=$PWD
UPDATE=; [ "$1" = --update ] && { UPDATE=1; shift; }
export FILTER=${1:-} HERE MOSIO=${MOSIO:-mosio} MNEXT=${MNEXT:-$HERE/../target/release/mnext}
mkdir -p .refpng .work
one() {
  c=$1; w=$HERE/.work/$c; rm -rf "$w"; mkdir -p "$w"; cp -r "$HERE/cases/$c/." "$w/"
  if [ -f "$w/assets.tsv" ]; then
    while IFS=$'\t' read -r path blob; do
      [ -f "$HERE/blobs/$blob" ] || { echo -e "$c\tskipped"; rm -rf "$w"; return; }
      mkdir -p "$(dirname "$w/$path")"; cp "$HERE/blobs/$blob" "$w/$path"
    done < "$w/assets.tsv"
  fi
  ref=$HERE/.refpng/$(echo "$c" | tr / _).mp4
  # Chromium does not show the same video frame on every page it opens, and with PNG its own check of that is exact
  # and stops the render: those cases keep the JPEG capture, whose check allows a small difference
  [ -f "$ref" ] || "$MOSIO" render "$w" --preset ref --capture png --no-cache --workers 1 -o "$ref" >/dev/null 2>&1 ||
    "$MOSIO" render "$w" --preset ref --no-cache --workers 1 -o "$ref" >/dev/null 2>&1 || { echo -e "$c\tnoref"; rm -rf "$w"; return; }
  # (an output with a `scale` is made at that size only when mnext is asked for it, as `mosio render` does)
  scale=$(sed -n 's/.*"scale": *\([0-9.]*\).*/\1/p' "$w/mosio.json" | head -1)
  if timeout 600 "$MNEXT" project "$w" --out "$w/o.mp4" --output ref ${scale:+--scale $scale} --workers 1 >/dev/null 2>&1; then
    s=$(ffmpeg -v error -i "$w/o.mp4" -i "$ref" -lavfi "ssim=stats_file=-" -f null - 2>/dev/null | awk '{split($5,a,":"); if(m==""||a[2]<m)m=a[2]} END{printf "%.4f", m}')
  else s=none; fi
  echo -e "$c\t$s"; rm -rf "$w"
}
export -f one
cut -f1 expected.tsv | { [ -n "$FILTER" ] && grep -- "$FILTER" || cat; } | xargs -P "${JOBS:-3}" -I{} bash -c 'one {}' | sort > .work/got.tsv
awk -F'\t' 'NR==FNR{e[$1]=$2; next} {
  g=$2; x=e[$1]; n++
  if (g=="noref" && ENVIRON["NOREF_FAILS"]!="") { print "NO REFERENCE", $1; bad++; next }
  if (g=="skipped"||g=="noref") { sk++; next }
  if (g=="none") { if (x!="none") { print "WORSE (now refused)", $1, x; bad++ } else r++; next }
  if (g>=0.99) ok++
  if (x=="none") { print "now drawn", $1, g; next }
  if (g < x-0.005) { print "WORSE", $1, x, "->", g; bad++ } else if (g > x+0.005) print "better", $1, x, "->", g
} END { printf "%d cases: %d match Chromium (0.99 or more), %d refused, %d skipped, %d worse\n", n, ok, r, sk, bad; exit bad>0 }' expected.tsv .work/got.tsv; code=$?
[ -n "$UPDATE" ] && awk -F'\t' 'FILENAME==ARGV[1]{if($2!="skipped"&&$2!="noref")g[$1]=$2; next} {print $1 "\t" (($1 in g)?g[$1]:$2)}' .work/got.tsv expected.tsv > .work/e && mv .work/e expected.tsv
exit $code
