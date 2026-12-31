#!/bin/bash
# tests/measure.sh <mnext> <gl dir> <lib dir> [<case>...]
# For a Linux machine, with a graphics card or without: how long pages take on the processor with 1, 2, 4 and 8 workers
# and on the card with 1, 2 and 4 (MNEXT_GL_CARD_WORKERS=1), never with more workers than the machine has cores. These
# are the numbers a rule for choosing between them needs. Without cases: the seven pages with WebGL of tests/gpu.sh and
# its two without; those are drawn on the processor only, since mnext never asks for a card there.
# Each configuration of a page is first rendered once without loss, for the pictures (the same frames as with one worker?
# the SSIM of the card's frames and the processor's) and for the card's memory, and then RUNS times at the quality videos
# are made with, for the time: all configurations in turns, so that a machine that slows down slows all of them.
#   QUICK=1  a first look: three pages, RUNS=1        RUNS=3  timed runs of each configuration
#   OUT=<directory for the results, default ./mnext-measure-<time>>: results.tsv, results.json (each run and the machine;
#        both are written after every page) and table.md, which is printed at the end
#   WORK=<directory for the videos, default a new one in /tmp that is taken away>   CARD=0  the card nvidia-smi looks at
# The time is that of `mnext project`, from its start to the finished file, with its check of the page before.
# Exit code 0: measured, also without a card; 1: a render failed or frames differ between numbers of workers, and the
# rest is measured all the same; 64: called wrongly.
# Needs FFmpeg (with libx264) on PATH; nvidia-smi is used when it is there. tests/gpu-bundle.sh packs it with all it reads.
export LC_ALL=C
DEFAULT="w_3d/s02_materials w_3d/s06_instanced w_3d/s09_bloom w_3d/s13_gl2 w_3d/s15_gl2adv w_pixi/s11_displace w_3d/s10_shaderbg w_anim/s01_timeline w_anim/s07_csskf"
QUICK_PAGES="w_3d/s13_gl2 w_3d/s02_materials w_anim/s01_timeline"
# for the estimate: a page with one worker on the processor of a machine with four cores
seconds() { case $1 in */s02_materials) echo 35;; */s06_instanced) echo 12;; */s09_bloom) echo 14;; */s13_gl2) echo 4;; */s15_gl2adv) echo 10;; */s11_displace) echo 10;; */s10_shaderbg) echo 9;; w_anim/*) echo 1;; *) echo 12;; esac; }
[ $# -ge 3 ] || { echo "usage: tests/measure.sh <mnext> <gl dir> <lib dir> [<case>...]" >&2; exit 64; }
MNEXT=$(realpath "$1") GL=$(realpath "$2") LIB=$(realpath "$3"); shift 3
[ -x "$MNEXT" ] && [ -d "$GL" ] && [ -d "$LIB" ] || { echo "tests/measure.sh: the program, the gl directory or the lib directory is not there" >&2; exit 64; }
command -v ffmpeg > /dev/null || { echo "ffmpeg is not on PATH" >&2; exit 64; }
OUT=$(realpath -m "${OUT:-mnext-measure-$(date -u +%Y%m%d-%H%M%S)}")
[ -z "$WORK" ] || WORK=$(realpath -m "$WORK")
cd "$(dirname "$0")" || exit 64
[ -z "$QUICK" ] || RUNS=${RUNS:-1}
RUNS=${RUNS:-3}
[ $# -gt 0 ] || set -- $([ -n "$QUICK" ] && echo "$QUICK_PAGES" || echo "$DEFAULT")
for c; do [ -f "cases/$c/mosio.json" ] || { echo "tests/measure.sh: no case $c" >&2; exit 64; }; done
mkdir -p "$OUT" || exit 64
own=''; [ -n "$WORK" ] || { WORK=$(mktemp -d /tmp/mnext-measure.XXXXXX) || exit 64; own=1; }
mkdir -p "$WORK/pages" || exit 64
smi=''
trap '[ -z "$smi" ] || kill "$smi" 2> /dev/null; [ -z "$own" ] || rm -rf "${WORK:?}"' EXIT
trap 'exit 130' INT TERM
unset MNEXT_GL_DEVICE MNEXT_GL_FOUND MNEXT_GL_CARD_WORKERS MNEXT_AUTO MNEXT_PIECE
bad=()
fail() { echo "  FAILED: $*"; bad+=("$*"); }
word() { tr -d '"\\\n\t' <<< "$1" | sed 's/^ *//; s/ *$//'; }

# the machine
cores=$(nproc)
cpu=$(word "$(grep -m1 '^model name' /proc/cpuinfo | cut -d: -f2)"); cpu=${cpu:-$(uname -m)}
ram=$(awk '/^MemTotal/ {print int($2 / 1024)}' /proc/meminfo)
"$MNEXT" gl-info --gl "$GL" > "$WORK/info" 2> "$WORK/info.err"
probe=$(grep -o '"probe":{[^}]*}' "$WORK/info" | cut -d: -f2-)
what=$(grep -o '"what":"[^"]*"' <<< "$probe" | cut -d'"' -f4)
card=''; grep -q '"card":true' <<< "$probe" && card=1
driver=''; memory=''
if [ -n "$card" ] && command -v nvidia-smi > /dev/null; then
  driver=$(word "$(nvidia-smi -i "${CARD:-0}" --query-gpu=name,driver_version,memory.total --format=csv,noheader 2> /dev/null)")
  [ -z "$driver" ] || memory=1
fi
echo "machine: $cpu, $cores cores, $ram MB"
if [ -n "$card" ]; then echo "card: $what${driver:+; $driver}"
else echo "NO CARD IS USED HERE: ${what:-mnext gl-info says nothing of one}"; echo "only the processor is measured"; fi

upto() { local n; for n; do [ "$n" -gt "$cores" ] || printf '%s ' "$n"; done; }
on_cpu=$(for n in $(upto 1 2 4 8); do printf 'cpu-%s ' "$n"; done)
on_card=''; [ -z "$card" ] || on_card=$(for n in $(upto 1 2 4); do printf 'card-%s ' "$n"; done)
configs() { case $1 in w_anim/*) echo "$on_cpu";; *) echo "$on_cpu $on_card";; esac; }

copy() { # <case>: the case as a project with its files; sets `dir`
  local path blob
  dir=$WORK/pages/$1
  [ ! -d "$dir" ] || return 0
  mkdir -p "$dir"; cp -r "cases/$1/." "$dir/"
  [ ! -f "$dir/assets.tsv" ] || while IFS=$'\t' read -r path blob; do mkdir -p "$(dirname "$dir/$path")"; cp "blobs/$blob" "$dir/$path"; done < "$dir/assets.tsv"
}
# (the last one: the project's own fields come after those of its scenes)
text() { grep -o "\"$1\":\"[^\"]*\"" "$WORK/$2.json" | tail -1 | cut -d'"' -f4; }
number() { grep -o "\"$1\":[0-9.e+-]*" "$WORK/$2.json" | head -1 | cut -d: -f2; }
# renders `dir` into $WORK/<name>.mp4; sets `ms`
render() { # <name> <configuration> <output>
  local t code device=cpu more=()
  case $2 in card-1) device=auto;; card-*) device=auto; more=(MNEXT_GL_CARD_WORKERS=1);; esac
  t=$(date +%s%N)
  env "${more[@]}" "$MNEXT" project "$dir" --out "$WORK/$1.mp4" --gl "$GL" --lib "$LIB" --gl-device $device --output "$3" --workers "${2#*-}" > "$WORK/$1.json" 2> "$WORK/$1.err"
  code=$?
  ms=$((($(date +%s%N) - t) / 1000000))
  [ $code = 0 ] || { fail "$page $2 stopped with $code"; tail -5 "$WORK/$1.err"; return 1; }
}
hash() { ffmpeg -v error -nostdin -i "$WORK/$1.mp4" -f framemd5 - | grep -v '^#' | awk '{print $NF}' | md5sum | cut -c1-16; }
ssim() { ffmpeg -v error -nostdin -i "$WORK/$1.mp4" -i "$WORK/$2.mp4" -lavfi "ssim=stats_file=-" -f null - | awk '{split($5, a, ":"); if (m == "" || a[2] < m) m = a[2]} END {print m}'; }

page=w_3d/s13_gl2; copy $page
render first cpu-1 default || { echo "nothing can be measured: a first render failed"; exit 1; }
mnext_cores=$(number cores first)
total=0; for c; do n=$(configs "$c" | wc -w); total=$((total + n * ($(seconds "$c") * (RUNS + 1) + 4))); done
awk "BEGIN {t = $total * $ms / 4000 / 60; printf \"pages: $#, timed runs of each configuration: $RUNS\nexpected: %.0f to %.0f minutes (a first render took %.1f s, and 4 s on the machine this is reckoned from)\n\n\", t * .5 + .5, t * 1.2 + 1, $ms / 1000}"
began=$(date +%s)

columns="page draws_on workers frames wall_ms_median wall_ms_min wall_ms_max fps speedup check_ms open_ms frames_ms webgl_ms webgl_read_ms page_ms encode_ms webgl_share same_frames ssim_worst card_memory_mb card_busy_percent note"
tr ' ' '\t' <<< "$columns" > "$OUT/results.tsv"
json=''
results() { # <true when all is measured>
  printf '{"format":1,"date":"%s","mnext_sha256":"%s","machine":{"cpu":"%s","cores":%s,"mnext_cores":%s,"ram_mb":%s,"kernel":"%s","card":%s,"nvidia_smi":"%s","probe":%s},"runs_each":%s,"finished":%s,"results":[%s]}\n' \
    "$(date -u +%FT%TZ)" "$(sha256sum "$MNEXT" | cut -c1-16)" "$cpu" "$cores" "${mnext_cores:-null}" "$ram" "$(uname -r)" "$([ -n "$card" ] && echo true || echo false)" "$driver" "${probe:-null}" "$RUNS" "$1" "$json" > "$OUT/results.json"
}

measure() { # <case>
  local c k frames all='' hash1 h base='' split row none='{}'
  local -A note=() same=() worst=() used=() busy=() times=() raw=() on=()
  page=$1; copy "$page"
  frames=$(grep -o '"frames": *[0-9]*' "$dir/mosio.json" | grep -o '[0-9]*$' | awk '{n += $1} END {print n}')
  echo "$page ($frames frames)"
  # the pictures
  for c in $(configs "$page"); do
    if [ -n "$memory" ] && [[ $c = card-* ]]; then
      base=$(nvidia-smi -i "${CARD:-0}" --query-gpu=memory.used --format=csv,noheader,nounits 2> /dev/null)
      nvidia-smi -i "${CARD:-0}" --query-gpu=memory.used,utilization.gpu --format=csv,noheader,nounits -lms 200 > "$WORK/smi" 2> /dev/null & smi=$!
    fi
    render "$c" "$c" ref; k=$?
    if [ -n "$smi" ]; then
      kill "$smi" 2> /dev/null; wait "$smi" 2> /dev/null; smi=''
      # (what was in use before is not the render's)
      read -r used[$c] busy[$c] < <(awk -F', *' -v b="${base:-0}" '$1 + 0 > m {m = $1 + 0} {u += $2; n++} END {if (n) printf "%d %d\n", m - b, u / n}' "$WORK/smi")
    fi
    [ $k = 0 ] || continue
    all+="$c "
    on[$c]=$(text webgl "$c")
    [[ $c != card-* ]] || [ "${on[$c]}" = gpu ] || [ "${on[$c]}" = none ] || { note[$c]="the card did not finish: drawn on the processor"; fail "$page $c: not drawn on the card"; }
    ! grep -q '"rendered_again":true' "$WORK/$c.json" && ! grep -q "rendering again without jumps" "$WORK/$c.err" || note[$c]+="${note[$c]:+; }drawn twice: a frame depends on the ones before"
    h=$(hash "$c")
    if [ "$c" = "${c%-*}-1" ]; then hash1=$h; same[$c]=-
    elif [ "$h" = "$hash1" ]; then same[$c]=yes
    else same[$c]=NO; fail "$page $c: not the frames of one worker"; fi
    if [[ $c = card-* ]] && [ -f "$WORK/cpu-1.mp4" ]; then
      if [ "${same[$c]}" = yes ]; then worst[$c]=${worst[card-1]}; else worst[$c]=$(ssim "$c" cpu-1); fi
    fi
    [ "$c" = cpu-1 ] || rm -f "${WORK:?}/${c:?}.mp4"
  done
  # the time
  for k in $(seq "$RUNS"); do
    for c in $all; do
      render now "$c" default || continue
      split=$(grep -o '"time":{[^}]*}' "$WORK/now.json" | tail -1 | cut -d: -f2-)
      times[$c]+="$ms $(number check_ms now) ${split:-$none}"$'\n'
      raw[$c]+="${raw[$c]:+,}{\"wall_ms\":$ms,\"check_ms\":$(number check_ms now),\"webgl\":\"$(text webgl now)\",\"time\":${split:-null}}"
    done
  done
  base=''
  for c in $all; do
    [ -n "${times[$c]}" ] || continue
    # the split is that of the run in the middle
    row=$(printf %s "${times[$c]}" | sort -n | awk -v frames="$frames" -v base="$base" '
      function of(s, key) { return match(s, "\"" key "\":[0-9.e+-]+") ? substr(s, RSTART + length(key) + 3, RLENGTH - length(key) - 3) + 0 : 0 }
      {ms[NR] = $1; check[NR] = $2; time[NR] = $3}
      END {m = int((NR + 1) / 2); t = time[m]
        printf "%d\t%d\t%d\t%.2f\t%.2f\t%d", ms[m], ms[1], ms[NR], frames * 1000 / ms[m], (base == "" ? 1 : base / ms[m]), check[m]
        n = split("open_ms frames_ms webgl_ms webgl_read_ms page_ms encode_ms", k, " ")
        for (i = 1; i <= n; i++) printf "\t%d", of(t, k[i])
        printf "\t%.3f\n", of(t, "webgl_share")}')
    [ -n "$base" ] || base=$(cut -f1 <<< "$row")
    printf '%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\n' "$page" "${on[$c]}" "${c#*-}" "$frames" "$row" "${same[$c]}" "${worst[$c]:--}" "${used[$c]:--}" "${busy[$c]:--}" "${note[$c]:--}" >> "$OUT/results.tsv"
    json+="${json:+,}{\"page\":\"$page\",\"asked\":\"${c%-*}\",\"draws_on\":\"${on[$c]}\",\"workers\":${c#*-},\"frames\":$frames,\"same_frames\":$(case ${same[$c]} in yes) echo true;; NO) echo false;; *) echo null;; esac),\"ssim_worst\":${worst[$c]:-null},\"card_memory_mb\":${used[$c]:-null},\"card_busy_percent\":${busy[$c]:-null},\"note\":\"${note[$c]}\",\"runs\":[${raw[$c]}]}"
    awk -F'\t' -v c="$c" '{printf "  %-7s %7d ms (%d-%d)\n", c, $1, $2, $3}' <<< "$row"
  done
  results false
  rm -f "${WORK:?}/cpu-1.mp4" "${WORK:?}/now.mp4"
}
for c; do measure "$c"; done
results true

{
  echo "$cpu, $cores cores, $ram MB; $([ -n "$card" ] && echo "$what${driver:+; $driver}" || echo "no card"); median of $RUNS run(s)"
  echo
  echo "| Page | Drawn on | Workers | Wall time (min-max) | Frames/s | Against 1 on the processor | Opening / WebGL / page / encoder | WebGL's share of a frame | Same frames as 1 worker | Worst SSIM to the processor | Card memory, busy | |"
  echo "|---|---|---|---|---|---|---|---|---|---|---|---|"
  awk -F'\t' 'NR > 1 {s = $11 + $12; if (!s) s = 1
    printf "| %s | %s | %s | %.1f s (%.1f-%.1f) | %.1f | %.2fx | %d / %d / %d / %d %% | %d %% | %s | %s | %s | %s |\n", $1, ($2 == "gpu" ? "card" : "processor"), $3, $5 / 1000, $6 / 1000, $7 / 1000, $8, $9,
      $11 * 100 / s + .5, $13 * 100 / s + .5, $15 * 100 / s + .5, $16 * 100 / s + .5, $17 * 100 + .5, $18, $19, ($20 == "-" ? "-" : $20 " MB, " $21 " %"), ($22 == "-" ? "" : $22)}' "$OUT/results.tsv"
} > "$OUT/table.md"
echo; cat "$OUT/table.md"; echo
echo "took $((($(date +%s) - began + 30) / 60)) minutes; results: $OUT (results.json has everything)"
[ -n "$card" ] || echo "NO CARD WAS MEASURED: ${what:-mnext gl-info says nothing of one}"
[ ${#bad[@]} = 0 ] || { echo "FAILED:"; printf '  %s\n' "${bad[@]}"; exit 1; }
