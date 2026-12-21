#!/usr/bin/env bash
# Render speed on one machine: the same 1080x1920, 300-frame scene (kinetic type, shapes, a photo, a three.js cube) at
# --quality master and fast (the draft), on the CPU (SwiftShader) and the GPU profile. Each render runs twice; the
# times and the file sizes go to $1/out/summary.tsv, the first video of each to $1/out.
# Run by .github/workflows/mac-bench.yml (and by hand anywhere `mosio` is installed).
set -u
# MOSIO=/path/to/mosio uses that binary (e.g. ./target/release/mosio after cargo build); default: mosio on PATH
MOSIO=${MOSIO:-mosio}
# MOSIO_BENCH_NO_CANARY=1 skips the determinism canary (macOS fails it on this scene at master; the time is still wanted)
CANARY=""; [ "${MOSIO_BENCH_NO_CANARY:-}" = 1 ] && CANARY=--no-canary
# MOSIO_BENCH_WORKERS=N renders with --workers N (page-count measurements)
WORKERS=""; [ -n "${MOSIO_BENCH_WORKERS:-}" ] && WORKERS="--workers $MOSIO_BENCH_WORKERS"
ROOT=${1:?work dir}; OUT=$ROOT/out; mkdir -p "$OUT"
HERE=$(cd "$(dirname "$0")" && pwd)
mk() { # mk <dir> <webgl>
  rm -rf "$1"; mkdir -p "$1/assets"; cp -r "$HERE/scenes" "$1/"; cp "$HERE/assets/scene.js" "$1/assets/scene.js"
  cp "$HERE/assets/photo-1015.jpg" "$1/assets/photo.jpg"
  local r=""; [ "$2" = gpu ] && r=', "renderer": {"webgl": "gpu"}'
  cat > "$1/mosio.json" <<JSON
{"mosio": 1, "name": "bench", "width": 1080, "height": 1920, "fps": 30, "seed": 1, "background": "#0b0b0f",
 "libraries": ["three@0.187.0"], "assets": ["assets/photo.jpg", "assets/scene.js"], "audio": [], "shared": [],
 "transitions": [], "scenes": [{"id": "main", "frames": 300, "src": "scenes/main.html"}]$r}
JSON
}
mk "$ROOT/sw" swiftshader; mk "$ROOT/gpu" gpu
printf 'project\tquality\trun\tsecs\tok\tcode\tcapture\tbytes\n' > "$OUT/summary.tsv"
one() { # one <project> <quality> <run>
  local p=$1 q=$2 n=$3 name="$1-$2-$3"
  local t0 t1; t0=$(date +%s.%N 2>/dev/null || date +%s)
  ( cd "$ROOT/$p" && "$MOSIO" render . --no-cache $CANARY $WORKERS --quality "$q" -o "out/$name.mp4" > "$OUT/$name.json" 2> "$OUT/$name.err" )
  t1=$(date +%s.%N 2>/dev/null || date +%s)
  node -e '
    const [f, p, q, n, t0, t1, mp4] = process.argv.slice(1); const fs = require("fs");
    let j = {}; try { j = JSON.parse(fs.readFileSync(f, "utf8")); } catch {}
    const e = j.execution || {};
    let bytes = ""; try { bytes = fs.statSync(mp4).size; } catch {}
    console.log([p, q, n, (t1 - t0).toFixed(1), j.ok, j.code || "", (e.capture || {}).mode || "", bytes].join("\t"));
  ' "$OUT/$name.json" "$p" "$q" "$n" "$t0" "$t1" "$ROOT/$p/out/$name.mp4" >> "$OUT/summary.tsv"
  [ "$n" = 1 ] && cp "$ROOT/$p/out/$name.mp4" "$OUT/" 2>/dev/null
  tail -1 "$OUT/summary.tsv"
}
# MOSIO_BENCH_QUICK=1: only the fast renders (sw and gpu, 2 runs each), for A/B runs of one setting
if [ "${MOSIO_BENCH_QUICK:-}" = 1 ]; then
  for p in sw gpu; do for n in 1 2; do one $p fast $n; done; done
else
  for p in sw gpu; do for n in 1 2; do one $p master $n; one $p fast $n; done; done
fi
column -t -s $'\t' "$OUT/summary.tsv" || cat "$OUT/summary.tsv"
# Quality: VMAF of every first-run video against the CPU master render, when ffmpeg has libvmaf
REF="$OUT/sw-master-1.mp4"
if [ -f "$REF" ] && ffmpeg -hide_banner -filters 2>/dev/null | grep -q libvmaf; then
  printf 'video\tvmaf_vs_cpu_master\n' > "$OUT/vmaf.tsv"
  for v in "$OUT"/*-1.mp4; do
    s=$(ffmpeg -i "$v" -i "$REF" -lavfi "[0:v]scale=out_range=tv,format=yuv420p[a];[1:v]format=yuv420p[b];[a][b]libvmaf" -f null - 2>&1 | grep -oE 'VMAF score: [0-9.]+' | grep -oE '[0-9.]+$')
    printf '%s\t%s\n' "$(basename "$v" .mp4)" "${s:-?}" >> "$OUT/vmaf.tsv"
  done
  column -t -s $'\t' "$OUT/vmaf.tsv" || cat "$OUT/vmaf.tsv"
else
  echo "VMAF skipped (no libvmaf in ffmpeg, or the CPU master render failed)"
fi
