#!/bin/bash
# tests/gpu.sh <mnext> <gl dir> <lib dir>
# For a Linux machine with a graphics card: whether `--gl-device auto`, the default, uses the card, draws the same
# picture with it as on the processor, and is not slower. Seven pages with WebGL (three.js, plain WebGL 2, PixiJS)
# and two without are rendered on the processor and as auto decides: without loss for the pictures, and at the quality
# videos are made with for the time, in turns.
# Exit code 0: all good; 1: auto did not take a card that passed the test, a frame has an SSIM under 0.97, a page with
# WebGL takes over 10% longer than on the processor, a page without WebGL is not the same, or a render failed; 2: there is
# no card here that a program can open; 3: there is a card and no Vulkan driver that draws with it (the reason is printed).
# Times are compared only where auto drew on the card. With 2 and 3 nothing about cards was tested, only that two pages
# have the frames of the processor.
#   WORK=<directory for the videos, default a new one in /tmp>  RUNS=3
# Needs FFmpeg (with libx264) on PATH and nothing else. tests/gpu-bundle.sh packs it with all it reads.
WEBGL="w_3d/s02_materials w_3d/s06_instanced w_3d/s09_bloom w_3d/s13_gl2 w_3d/s15_gl2adv w_pixi/s11_displace"
# noise made of the last digits of a sine is another pattern on every card: the picture is not judged
NOISE="w_3d/s10_shaderbg"
PLAIN="w_anim/s01_timeline w_anim/s07_csskf"
[ "$1" != --cases ] || { echo $WEBGL $NOISE $PLAIN; exit; }
[ $# = 3 ] || { echo "usage: tests/gpu.sh <mnext> <gl dir> <lib dir>" >&2; exit 64; }
MNEXT=$(realpath "$1") GL=$(realpath "$2") LIB=$(realpath "$3")
cd "$(dirname "$0")" || exit 1
command -v ffmpeg > /dev/null || { echo "ffmpeg is not on PATH" >&2; exit 64; }
WORK=${WORK:-$(mktemp -d /tmp/mnext-gpu.XXXXXX)}
mkdir -p "$WORK"
unset MNEXT_GL_DEVICE MNEXT_GL_FOUND
bad=() times=()
fail() { echo "  FAILED: $*"; bad+=("$*"); }

echo "machine: $(nproc) cores; $(uname -r)"
devices=$(ls -d /dev/nvidiactl /dev/dxg /dev/kgsl-3d0 /dev/mali0 /dev/dri/renderD* 2> /dev/null | tr '\n' ' ')
echo "device files: ${devices:-none}"
nvidia-smi --query-gpu=name,driver_version --format=csv,noheader 2> /dev/null | sed 's/^/nvidia-smi: /'
echo "the test of the driver, three times:"
card='' why='' tests=''
for _ in 1 2 3; do
  "$MNEXT" gl-info --gl "$GL" > "$WORK/info" 2> "$WORK/info.err" || { fail "mnext gl-info ended with $?"; tail -3 "$WORK/info.err"; }
  grep -o '"probe":{[^}]*}' "$WORK/info" | sed 's/^"probe":/  /' || { fail "mnext gl-info says nothing of the card"; tail -c 500 "$WORK/info"; }
  case=$(grep -o '"case":"[^"]*"' "$WORK/info" | cut -d'"' -f4)
  why=$(grep -o '"what":"[^"]*"' "$WORK/info" | cut -d'"' -f4)
  tests+=" ${case:-card}"
done
case "$tests" in
  " card card card") card=1;;
  *" card"*) card=1; fail "the test of the driver does not end the same way each time:$tests";;
esac
echo

# (the last one: mnext's report ends with its own fields after those of the scenes)
text() { grep -o "\"$1\":\"[^\"]*\"" "$WORK/$2.json" | tail -1 | cut -d'"' -f4; }
# renders into $WORK/<name>.mp4; sets `ms`
render() { # <project> <name> <device> <output>
  local t
  t=$(date +%s%N)
  "$MNEXT" project "$1" --out "$WORK/$2.mp4" --gl "$GL" --lib "$LIB" --gl-device "$3" --output "$4" --workers auto --max-workers "$(nproc)" > "$WORK/$2.json" 2> "$WORK/$2.err"
  local code=$?
  ms=$((($(date +%s%N) - t) / 1000000))
  [ $code = 0 ] || { fail "$2 stopped with $code"; tail -5 "$WORK/$2.err"; return 1; }
  # (a scene that the card did not finish is drawn again on the processor, which is no failure of the render)
  ! grep "did not finish on the graphics card" "$WORK/$2.err" || fail "$2: the card stopped in the middle"
}
hash() { ffmpeg -v error -nostdin -i "$WORK/$1.mp4" -f framemd5 - | grep -v '^#' | awk '{print $NF}' | md5sum | cut -c1-16; }
ssim() { ffmpeg -v error -nostdin -i "$WORK/$1.mp4" -i "$WORK/$2.mp4" -lavfi "ssim=stats_file=-" -f null - | awk '{split($5, a, ":"); if (m == "" || a[2] < m) {m = a[2]; f = NR - 1}} END {print m, f}'; }
median() { printf '%s\n' "$@" | sort -n | sed -n "$((($# + 1) / 2))p"; }

page() { # <case> <1 with WebGL> [<1 where the picture is not judged>]
  local name=${1//\//_} dir=$WORK/pages/$1 path blob cpu=() auto=() one two worst frame on a b
  mkdir -p "$dir"; cp -r "cases/$1/." "$dir/"
  while IFS=$'\t' read -r path blob; do mkdir -p "$(dirname "$dir/$path")"; cp "blobs/$blob" "$dir/$path"; done < "$dir/assets.tsv"
  echo "$1"
  render "$dir" "$name-cpu" cpu ref && render "$dir" "$name-auto" auto ref && render "$dir" "$name-auto2" auto ref || return
  on=$(text webgl "$name-auto")
  echo "  auto drew WebGL with: $on, $(text webgl_renderer "$name-auto")"
  grep -o '"webgl_probe":{[^}]*}' "$WORK/$name-auto.json" | tail -1 | sed 's/^/  /'
  one=$(hash "$name-auto") two=$(hash "$name-auto2")
  read -r worst frame < <(ssim "$name-auto" "$name-cpu")
  echo "  frames: processor $(hash "$name-cpu"), auto $one, auto again $two: $([ "$one" = "$two" ] && echo identical || echo "NOT the same twice")"
  echo "  SSIM of auto and the processor, worst frame: $worst (frame $frame)"
  [ -n "$card" ] || [ "$one" = "$(hash "$name-cpu")" ] || fail "$1: no card was used, and the frames are not those of the processor"
  [ -n "$3" ] || awk "BEGIN {exit !(\"$worst\" + 0 >= 0.97)}" || fail "$1: SSIM $worst in frame $frame"
  [ "$(text webgl "$name-cpu")" != gpu ] || fail "$1: drawn on the card when the processor was asked for"
  if [ -n "$2" ]; then
    [ -z "$card" ] || [ "$on" = gpu ] || fail "$1: auto did not take the card"
  else
    [ "$on" = none ] && [ "$one" = "$(hash "$name-cpu")" ] || fail "$1: a page without WebGL is not the same"
  fi
  # (a page with WebGL that auto drew on the processor is the same render twice: its times say nothing)
  [ -n "$card" ] && { [ -z "$2" ] || [ "$on" = gpu ]; } || return
  for _ in $(seq "${RUNS:-3}"); do
    render "$dir" "$name-time" cpu default || return; cpu+=("$ms")
    render "$dir" "$name-time" auto default || return; auto+=("$ms")
  done
  a=$(median "${cpu[@]}") b=$(median "${auto[@]}")
  echo "  time: processor $a ms (${cpu[*]}), auto $b ms (${auto[*]})"
  times+=("$(printf '%-20s %-12s %8s %8s %+6d%%  %s' "$1" "$on" "$a" "$b" $(((b - a) * 100 / a)) "$worst${3:+ (noise, not judged)}")")
  [ -z "$2" ] || [ $((b * 100)) -le $((a * 110)) ] || fail "$1: auto takes $b ms, the processor $a ms"
}
[ -n "$card" ] || { WEBGL=w_3d/s13_gl2 NOISE='' PLAIN=w_anim/s01_timeline; }
for c in $WEBGL; do page "$c" 1; done
for c in $NOISE; do page "$c" 1 1; done
for c in $PLAIN; do page "$c" ""; done

# without a driver, on this machine too, a video comes out all the same
if VK_DRIVER_FILES=/nonexistent.json VK_ICD_FILENAMES=/nonexistent.json render "$WORK/pages/w_3d/s13_gl2" no-driver auto ref; then
  echo "without a driver: $(text webgl no-driver), $ms ms"
  [ "$(hash no-driver)" = "$(hash w_3d_s13_gl2-cpu)" ] || fail "without a driver: not the frames of the processor"
fi

if [ -n "$card" ]; then
  echo
  printf '%-20s %-12s %8s %8s %7s  %s\n' page "auto drew on" "cpu ms" "auto ms" "" "worst SSIM"
  printf '%s\n' "${times[@]}"
fi
echo
echo "videos and reports: $WORK"
if [ ${#bad[@]} -gt 0 ]; then echo "VERDICT: FAILED"; printf '  %s\n' "${bad[@]}"; exit 1; fi
if [ -z "$card" ] && [ "$case" = no-device ]; then echo "VERDICT: NO CARD HERE; auto drew on the processor, and nothing about cards was tested"; exit 2; fi
if [ -z "$card" ]; then
  echo "VERDICT: CARD FOUND, NO USABLE VULKAN DRIVER; auto drew on the processor, and nothing about cards was tested"
  echo "  $why"
  exit 3
fi
echo "VERDICT: GOOD: auto draws WebGL on the card"
