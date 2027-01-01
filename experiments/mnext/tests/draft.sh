#!/bin/bash
# tests/draft.sh <lib>
# A draft is encoded by mnext itself (src/h264.rs) where the processor has AVX2 and the draft is drawn at exactly half the
# size. Mosio's own film (tests/film) is rendered as a draft with 1, 3 and 4 workers and with `--workers auto
# --max-workers 3`, at two qualities. Each video has to play in FFmpeg without an error or a warning, have all its frames,
# its size, rate, pixel format and colours, a key frame at least every two seconds, and nothing beside it. Against the same
# draft without loss it may be at most 0.004 worse in SSIM than the draft x264 makes (the worst frame 0.015), and at most
# 1.4 times as large (x264 with its preset `ultrafast`, which is the one that works like this encoder). Then: what it does not encode still goes to x264, and the whole of what is drawn is left as it was.
# (That a decoder has to the last sample the pictures the encoder goes on from is a test of src/h264.rs: `cargo test`.)
#   MNEXT=<mnext binary>  MNEXT_GL=<dir with ANGLE>  WORK=<directory for the videos>  RUNS="1 3 4 auto"
# FFmpeg and node on PATH.
cd "$(dirname "$0")/.." || exit 1
LIB=$1
MNEXT=${MNEXT:-target/release/mnext}
# (a space in every path, on purpose)
WORK="${WORK:-tests/.work}/the drafts"
rm -rf "$WORK"; mkdir -p "$WORK/film" "$WORK/out"
unset MNEXT_ENC
failed=0
say() { echo "$*"; [ -z "$GITHUB_STEP_SUMMARY" ] || echo "$*" >> "$GITHUB_STEP_SUMMARY"; }
fail() { say "FAILED: $*"; [ -z "$GITHUB_ACTIONS" ] || echo "::error::$*"; failed=1; }

# the film with its files, and with two qualities more
cp -r tests/film/. "$WORK/film"
while IFS=$'\t' read -r path blob; do
  mkdir -p "$(dirname "$WORK/film/$path")"; cp "tests/blobs/$blob" "$WORK/film/$path"
done < tests/film/assets.tsv
change() { node -e 'const fs=require("fs"),f=process.argv[1],p=JSON.parse(fs.readFileSync(f));eval(process.argv[2]);fs.writeFileSync(f,JSON.stringify(p,null,1))' "$1/mosio.json" "$2"; }
change "$WORK/film" 'p.output.good = {codec: "h264", preset: "ultrafast", crf: 18}; p.output.small = {codec: "h264", preset: "ultrafast", crf: 28}'

render() { # <name> <project> <options...>
  local out=$WORK/out/$1.mp4 project=$2 name=$1 left; shift 2
  rm -f "$WORK/out/"*
  "$MNEXT" project "$project" --out "$out" --draft --lib "$LIB" "$@" > "$WORK/$name.txt" 2> "$WORK/$name.err" && [ -f "$out" ] || { fail "$name: not rendered"; tail -20 "$WORK/$name.err"; return 1; }
  left=$(ls -A "$WORK/out" | grep -vxF "$name.mp4")
  [ -z "$left" ] || fail "$name: files left behind: $left"
  mv "$out" "$WORK/$name.mp4"
}
# what encoded the scenes
encoder() { node -e 'const r=JSON.parse(require("fs").readFileSync(process.argv[1],"utf8").trim().split("\n").pop());console.log([...new Set(r.scene_stats.map(s=>s.encoder))].join("+"))' "$WORK/$1.txt" | tr -d '\r'; }
plays() { # <name> <width,height> <frames>
  local said got key
  said=$(ffmpeg -v warning -xerror -nostdin -i "$WORK/$1.mp4" -f null - 2>&1) || fail "$1: FFmpeg does not play it"
  [ -z "$said" ] || fail "$1: FFmpeg says: $said"
  got=$(ffprobe -v error -count_frames -select_streams v:0 -show_entries stream=codec_name,width,height,pix_fmt,color_range,color_space,r_frame_rate,nb_read_frames -of csv=p=0 "$WORK/$1.mp4" | tr -d '\r')
  [ "$got" = "h264,$2,yuv420p,tv,bt709,30/1,$3" ] || fail "$1: it is $got"
  # (the last frame counts as a key frame: a stretch without one at the end is one too)
  key=$(ffprobe -v error -select_streams v:0 -show_entries packet=flags -of csv=p=0 "$WORK/$1.mp4" | tr -d '\r' | awk '/K/ {if (NR - at > m) m = NR - at; at = NR} END {if (NR + 1 - at > m) m = NR + 1 - at; print m}')
  [ "$key" -le 60 ] || fail "$1: $key frames from one key frame to the next"
}
size() { wc -c < "$WORK/$1.mp4" | tr -d ' '; }
ssim() { # <name> -> mean and worst frame against the draft without loss
  ffmpeg -v error -nostdin -i "$WORK/$1.mp4" -i "$WORK/lossless.mp4" -lavfi "ssim=stats_file=-" -f null - | tr -d '\r' |
    awk '{split($5, a, ":"); s += a[2]; if (NR == 1 || a[2] < m) m = a[2]} END {if (NR) printf "%.4f %.4f\n", s / NR, m}'
}

render lossless "$WORK/film" --output ref --workers 4 || exit 1
[ "$(encoder lossless)" = x264 ] || fail "a draft without loss was encoded by $(encoder lossless)"
plays lossless 1920,1080 600
for quality in good small; do
  MNEXT_ENC=x264 render "$quality-x264" "$WORK/film" --output $quality --workers 4 || continue
  [ "$(encoder "$quality-x264")" = x264 ] || fail "$quality: MNEXT_ENC=x264 is not heeded"
  read -r mean worst < <(ssim "$quality-x264"); bytes=$(size "$quality-x264")
  say "- draft, $quality, x264: $bytes bytes, SSIM mean $mean, worst frame $worst"
  for n in ${RUNS:-1 3 4 auto}; do
    asked=$n; [ $n != auto ] || asked="auto --max-workers 3"
    # (two words for auto)
    render "$quality-$n" "$WORK/film" --output $quality --workers $asked || continue
    plays "$quality-$n" 1920,1080 600
    by=$(encoder "$quality-$n")
    case $(uname -m) in x86_64) [ "$by" = own ] || fail "$quality, $n workers: encoded by $by (is there no AVX2?)" ;; esac
    read -r m w < <(ssim "$quality-$n"); b=$(size "$quality-$n")
    say "- draft, $quality, $n workers, $by: $b bytes, SSIM mean $m, worst frame $w"
    awk "BEGIN {exit !($m >= $mean - .004 && $w >= $worst - .015)}" || fail "$quality, $n workers: further from what was drawn than x264's"
    [ "$b" -le $((bytes * 14 / 10)) ] || fail "$quality, $n workers: $b bytes, x264 $bytes"
  done
done

# one still and one short scene in other sizes: whole macroblocks, none, and one that is not drawn at exactly half
mkdir -p "$WORK/small/scenes"
echo '<!doctype html><html><body style="margin:0;background:#0a5"><div id="r" style="position:absolute;left:20px;top:30px;width:90px;height:60px;background:#fd0"></div>
<script src="/_lib/gsap@3.15.1/gsap.min.js"></script><script>const tl=gsap.timeline({paused:true});tl.to("#r",{x:90,duration:1,ease:"none"},0);
window.__timelines={main:tl};if(window.__mosio)__mosio.timeline(tl);</script></body></html>' > "$WORK/small/scenes/s.html"
for shape in 320x192:own 324x180:own 1080x1920:own 1080x1350:x264; do
  s=${shape%:*} by=${shape#*:}
  echo '{"mosio": 1, "name": "small", "width": '"${s%x*}"', "height": '"${s#*x}"', "fps": 30, "seed": 1, "scenes": [{"id": "s", "src": "scenes/s.html", "frames": 75}]}' > "$WORK/small/mosio.json"
  render "$s" "$WORK/small" --workers 2 || continue
  plays "$s" "${s/x/,}" 75
  got=$(encoder "$s")
  case $(uname -m) in x86_64) ;; *) by=x264 ;; esac
  if [ "$got" = "$by" ]; then echo "ok      a draft of $s is encoded by $got"; else fail "a draft of $s was encoded by $got, not $by"; fi
done
exit $failed
