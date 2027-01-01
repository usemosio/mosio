#!/bin/bash
# tests/film.sh <lib>
# Mosio's own film (tests/film: 20 s, 1920x1080, five scenes, four transitions) as a test of the whole: WebGL canvases of
# three.js and one by hand that draws into a framebuffer of its own, drops that run together (an SVG filter), paths that
# are drawn, a 2D canvas, twenty pictures, and a transform that GSAP and the page both write. It is rendered without
# loss with 1, 3 and 4 workers and with `--workers auto --max-workers 3`, and the frames of the videos are compared by
# their hashes. Another frame, a scene that is refused or a file left beside the video fails the run. Of each render the
# time and the processor time are printed (the programs it started too; on Windows that is not known).
# Then the film is compared with Chromium's: every frame of every scene at SSIM 0.99 or more. So is the film at half the
# size, which is what `mosio render --draft` has drawn.
#   MNEXT=<mnext binary>  MNEXT_GL=<dir with ANGLE>  WORK=<directory for the videos>
#   REF=<Chromium's render of the film>  HALF=<the same with the output `half`>, or MOSIO=<mosio binary> (and MOSIO_HOME) to make it, kept in tests/.refpng;
#   with neither that part is left out. SSIM=print only says the numbers (another system draws WebGL with another driver).
#   RUNS="1 3 4 auto"  which renders, the first is what the others are compared with
# FFmpeg and node on PATH. The pictures are in the repository; tests/film/images.mjs draws them.
cd "$(dirname "$0")/.." || exit 1
LIB=$1
MNEXT=${MNEXT:-target/release/mnext}
# (a space in every path, on purpose)
WORK="${WORK:-tests/.work}/the film"
rm -rf "$WORK"; mkdir -p "$WORK/film"
failed=0
say() { echo "$*"; [ -z "$GITHUB_STEP_SUMMARY" ] || echo "$*" >> "$GITHUB_STEP_SUMMARY"; }
fail() { say "FAILED: $*"; [ -z "$GITHUB_ACTIONS" ] || echo "::error::$*"; failed=1; }

node tests/film/images.mjs --check || fail "the pictures are not those of tests/film/images.mjs"

# the film with its files
cp -r tests/film/. "$WORK/film"
while IFS=$'\t' read -r path blob; do
  mkdir -p "$(dirname "$WORK/film/$path")"; cp "tests/blobs/$blob" "$WORK/film/$path"
done < tests/film/assets.tsv

# "<first frame> <scene>" for each scene, a transition counted to the scene it leads to, and then "<frames> end"
scenes=$(node -e '
  const p = JSON.parse(require("fs").readFileSync("tests/film/mosio.json", "utf8")); let at = 0;
  p.scenes.forEach((s, i) => { console.log(at, s.id); at += s.frames - (p.transitions[i] ? p.transitions[i].frames : 0); });
  console.log(at, "end");' | tr -d '\r')
want=$(tail -1 <<< "$scenes" | cut -d' ' -f1)
# how many workers each scene had, and whether the video was made a second time
REPORT='
  const r = JSON.parse(require("fs").readFileSync(process.argv[1], "utf8").trim().split("\n").pop()), s = r.scene_stats;
  console.log(Math.min(...s.map((x) => x.workers || 1)), "workers " + s.map((x) => x.workers || 1).join("+") + ", webgl " + (s.find((x) => x.webgl_renderer) || s[0]).webgl +
    (s.some((x) => x.rendered_again) ? ", rendered again without jumps" : ""));'
TIMEFORMAT='%R %U %S'
first=
for n in ${RUNS:-1 3 4 auto}; do
  out=$WORK/out/$n; mkdir -p "$out"
  asked=$n; [ $n != auto ] || asked="auto --max-workers 3"
  # (two words for auto)
  { time "$MNEXT" project "$WORK/film" --out "$out/o.mp4" --output ref --workers $asked --lib "$LIB" > "$WORK/$n.txt" 2> "$WORK/$n.err"; } 2> "$WORK/$n.time"
  grep -q '"scene_stats"' "$WORK/$n.txt" && [ -f "$out/o.mp4" ] || { fail "film, $n workers: not rendered"; tail -30 "$WORK/$n.err"; tail -c 2000 "$WORK/$n.txt"; continue; }
  left=$(ls -A "$out" | grep -vx o.mp4)
  [ -z "$left" ] || fail "film, $n workers: files left behind: $left"
  read -r wall user sys < <(tail -1 "$WORK/$n.time")
  cpu="$(awk "BEGIN {printf \"%.1f\", $user + $sys}") s of processor time"
  case $(uname) in MINGW* | MSYS*) cpu="processor time not known" ;; esac
  read -r least how < <(node -e "$REPORT" "$WORK/$n.txt" | tr -d '\r')
  [ $n = auto ] || [ "$least" = $n ] || fail "film, $n workers: a scene was drawn by $least"
  ffmpeg -v error -nostdin -i "$out/o.mp4" -f framemd5 - | tr -d '\r' | grep -v '^#' | awk '{print $NF}' > "$WORK/$n.md5"
  got=$(wc -l < "$WORK/$n.md5" | tr -d ' ')
  [ "$got" = "$want" ] || fail "film, $n workers: $got frames, not $want"
  if [ -z "$first" ]; then
    first=$n same="$(sort -u "$WORK/$n.md5" | wc -l | tr -d ' ') of them different"
    # (a film that stands still would be the same everywhere)
    [ "$(sort -u "$WORK/$n.md5" | wc -l)" -gt $((want * 9 / 10)) ] || fail "the film does not move"
  elif cmp -s "$WORK/$first.md5" "$WORK/$n.md5"; then same="identical"
  else
    same=$(paste "$WORK/$first.md5" "$WORK/$n.md5" | awk '$1 != $2 {n++; if (n <= 12) l = l " " NR - 1} END {print n " frames differ, the first:" l}')
    fail "film, $n workers against $first: $same"
  fi
  say "- film, $n workers: $want frames, $same; $wall s, $cpu ($how)"
done

# the film at half the size, as `mosio render --draft` has it drawn (with 3 workers)
mkdir -p "$WORK/out/half"
"$MNEXT" project "$WORK/film" --out "$WORK/out/half/o.mp4" --output half --scale 0.5 --workers 3 --lib "$LIB" > "$WORK/half.txt" 2> "$WORK/half.err" || { fail "film, half the size: not rendered"; tail -30 "$WORK/half.err"; }
is=$(ffprobe -v error -select_streams v:0 -count_packets -show_entries stream=width,height,nb_read_packets -of csv=p=0 "$WORK/out/half/o.mp4" | tr -d '\r')
[ "${is%,}" = "960,540,$want" ] || fail "film, half the size: $is, not 960,540,$want"

# Chromium's, by the released Mosio or the one that is named
against() { # <what> <video> <Chromium's> <preset>
  local what=$1 video=$2 ref=$3 line last=
  if [ -z "$ref" ] && [ -n "$MOSIO" ]; then
    ref=tests/.refpng/$1.mp4; mkdir -p tests/.refpng
    [ -f "$ref" ] || "$MOSIO" render "$WORK/film" --preset "$4" --capture png --no-cache --workers 1 -o "$ref" > "$WORK/ref.txt" 2>&1 || { fail "Chromium did not render the $what"; tail -5 "$WORK/ref.txt"; }
  fi
  if [ -z "$ref" ]; then say "- $what: not compared with Chromium (REF or MOSIO)"; return; fi
  if [ ! -f "$ref" ]; then fail "$what: no Chromium render at $ref"; return; fi
  [ -f "$video" ] || return
  ffmpeg -v error -nostdin -i "$video" -i "$ref" -lavfi "ssim=stats_file=-" -f null - | tr -d '\r' > "$WORK/ssim.txt"
  [ "$(wc -l < "$WORK/ssim.txt")" -eq "$want" ] || fail "$what: $(wc -l < "$WORK/ssim.txt") frames compared with Chromium's, not $want"
  while read -r line; do
    last=$line
    say "- $what against Chromium, $line"
    case $line in *below*) [ "$SSIM" = print ] || fail "$what: $line" ;; esac
  done < <(awk '
    FNR == NR { at[NR] = $1; id[NR] = $2; n = NR; next }
    { split($5, a, ":"); while (s + 1 < n && FNR - 1 >= at[s + 1]) { s++; low[s] = 2 }
      sum[s] += a[2]; c[s]++; if (a[2] < low[s]) { low[s] = a[2]; where[s] = FNR - 1 } total += a[2]; all++ }
    END { worst = 1; for (s = 1; s < n; s++) { printf "%s: mean %.4f, worst frame %.4f (%d)%s\n", id[s], sum[s] / c[s], low[s], where[s], (low[s] < .99 ? ", below 0.99" : ""); if (low[s] < worst) worst = low[s] }
      printf "whole: mean %.4f, worst frame %.4f\n", total / all, worst }' <(echo "$scenes") "$WORK/ssim.txt")
  [[ $last == whole:* ]] || fail "$what: not compared with Chromium's"
}
[ -z "$first" ] || against film "$WORK/out/$first/o.mp4" "$REF" ref
against film-half "$WORK/out/half/o.mp4" "$HALF" half
exit $failed
