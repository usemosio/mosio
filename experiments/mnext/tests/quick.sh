#!/bin/bash
# tests/quick.sh <lib> [<filter>]
# mnext looks at every frame it draws for what it would draw differently from Chromium (src/check.rs), and passes over
# the elements nothing has happened to. Here each look is made twice, the second time at every element, and the two
# have to find the same: on every case of tests/cases, and on the pages of tests/quick/pages.mjs, where what is found
# comes in the middle of the video and goes again. The first difference stops a render and fails the run, and so does a
# page that is not refused for what it was written for. Nothing is compared with Chromium.
# It takes an mnext built for this; the one that is shipped has none of it:
#   cargo build --release --features check-both --target-dir target/check-both
#   MNEXT=<that mnext>  MNEXT_GL=<dir with ANGLE>  WORK=<directory for the pages>  JOBS=3
# Cases whose files are not in the repository are skipped, as in tests/run.sh. FFmpeg and node on PATH.
cd "$(dirname "$0")/.." || exit 1
export LIB=$1 FILTER=${2:-.} MNEXT=${MNEXT:-$PWD/target/check-both/release/mnext} WORK=${WORK:-$PWD/tests/.work}/quick
rm -rf "$WORK"; mkdir -p "$WORK/pages" "$WORK/cases"

# what a render's messages say: "<scans> same", or the first difference
scans() { # <file>
  grep -m1 "the scans differ" "$1" || echo "$(grep -c "^mnext: scan .*: the same" "$1") same"
}
# looks at every frame (--allow all) and at the nine of --check, which jumps
page() {
  local d=$WORK/pages/$1 how got want code n=0
  for how in "--allow all" --check; do
    # (two words for the first)
    "$MNEXT" "$d/s.html" --project "$d" --size 320x180 --fps 30 --frames 36 --no-webgpu --lib "$LIB" --font tests/blobs/d8e621fcec77289903888c502bc34716.otf $how > "$d/out" 2> "$d/err"; code=$?
    got=$(scans "$d/err")
    case $got in [1-9]*" same") ;; *) echo "$1 $how: DIFFERENT: $got"; return ;; esac
    # (3: refused, as --check says it)
    [ $code = 0 ] || [ "$code$how" = 3--check ] || { echo "$1 $how: STOPPED ($code): $(tail -1 "$d/err")"; return; }
    n=$((n + ${got% same}))
    want=$(cat "$d/finding")
    [ -z "$want" ] || node -e 'const f = process.argv[2], r = JSON.parse(require("fs").readFileSync(process.argv[1], "utf8").trim().split("\n").pop()); process.exit(r.unsupported.some((u) => u.startsWith(f)) ? 0 : 1)' "$d/out" "$want" 2> /dev/null || { echo "$1 $how: NOT FOUND: $want"; return; }
  done
  echo "$1: $n same"
}
case_() {
  local d=$WORK/cases/$1 path blob got
  mkdir -p "$d"; cp -r "tests/cases/$1/." "$d/"
  if [ -f "$d/assets.tsv" ]; then
    while IFS=$'\t' read -r path blob; do
      [ -f "tests/blobs/$blob" ] || { echo "$1: skipped"; rm -rf "$d"; return; }
      mkdir -p "$(dirname "$d/$path")"; cp "tests/blobs/$blob" "$d/$path"
    done < "$d/assets.tsv"
  fi
  "$MNEXT" project "$d" --out "$d/o.mp4" --output ref --workers 1 --allow all --lib "$LIB" > "$d/out" 2> "$d/err"; local code=$?
  got=$(scans "$d/err")
  if [ $code != 0 ]; then echo "$1: DIFFERENT OR STOPPED ($code): $got $(tail -c 300 "$d/out")"; return; fi
  case $got in [1-9]*" same") echo "$1: $got"; rm -rf "$d" ;; *) echo "$1: DIFFERENT: $got" ;; esac
}
export -f scans page case_
node tests/quick/pages.mjs "$WORK/pages" | grep -- "$FILTER" | xargs -P "${JOBS:-3}" -I{} bash -c 'page {}' > "$WORK/pages.txt"
cut -f1 tests/expected.tsv | grep -- "$FILTER" | xargs -P "${JOBS:-3}" -I{} bash -c 'case_ {}' > "$WORK/cases.txt"
bad=0
for what in pages cases; do
  f=$WORK/$what.txt
  grep -v ": [0-9]* same$\|: skipped$" "$f"
  n=$(grep -cv ": [0-9]* same$\|: skipped$" "$f"); bad=$((bad + n))
  echo "$what: $(grep -c ": [0-9]* same$" "$f") with the same findings in every look ($(awk '/ same$/ {n += $(NF - 1)} END {print n + 0}' "$f") looks), $(grep -c ": skipped$" "$f") skipped, $n failed"
done
exit $((bad > 0))
