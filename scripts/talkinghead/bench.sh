#!/usr/bin/env bash
# Talking-head benchmark: today's hybrid path against the fast path (MOSIO_HYBRID_FAST=1), on a dedicated host, as user mosio.
#
#   scripts/talkinghead/bench.sh PROJECT_DIR OUT_DIR [MOSIO_BIN]
#
# Per run: a cold render (project .mosio removed), wall time, CPU seconds of the whole process tree (cgroup v2, Chromium and
# FFmpeg children included), peak RSS of the tree (sampled by the render), Chromium screenshots, the stage profile.
# Then SSIM and VMAF of the fast output against the hybrid one. One JSON line per run goes to OUT_DIR/runs.jsonl.
# Run as root (cgroup accounting); the render itself runs as `mosio` with MOSIO_HOME set.
set -euo pipefail
PROJ=$(readlink -f "$1"); OUT=$(readlink -f "$2"); BIN=${3:-/home/mosio/mosio-run/bin/mosio-fast}
export MOSIO_HOME=${MOSIO_HOME:-/home/mosio/mosio-run/home}
FF=$MOSIO_HOME/ffmpeg/bin
# The render user may not be able to reach OUT (for example under /root): work in WORK, publish the MP4s to OUT at the end.
FINAL=$OUT; OUT=${MOSIO_BENCH_WORK:-$OUT}
NAME=$(basename "$PROJ")
mkdir -p "$OUT"; chown mosio "$OUT"
run() { # MODE
  local mode=$1 envs=()
  local cg=/sys/fs/cgroup/thbench-$$-$mode
  [[ $mode == fast ]] && envs=(MOSIO_HYBRID_FAST=1)
  rm -rf "$PROJ/.mosio"; rm -f "$OUT/$NAME-$mode.mp4"
  mkdir -p "$cg"
  local t0=$(date +%s.%N)
  ( echo $BASHPID > "$cg/cgroup.procs"
    exec runuser -u mosio -- env MOSIO_HOME="$MOSIO_HOME" MOSIO_NO_STREAM_COPY=1 PATH="$FF:$PATH" "${envs[@]}" \
      "$BIN" render "$PROJ" -o "$OUT/$NAME-$mode.mp4" > "$OUT/$NAME-$mode.json" 2> "$OUT/$NAME-$mode.err" )
  local t1=$(date +%s.%N)
  local cpu=$(awk '/^usage_usec/{u=$2}/^user_usec/{us=$2}/^system_usec/{sy=$2}END{printf "%.1f", u/1e6}' "$cg/cpu.stat")
  local peak=$(cat "$cg/memory.peak" 2>/dev/null || echo 0)
  rmdir "$cg" 2>/dev/null || true
  python3 - "$OUT/$NAME-$mode.json" "$NAME" "$mode" "$t0" "$t1" "$cpu" "$peak" >> "$OUT/runs.jsonl" <<'PY'
import json, sys
f, name, mode, t0, t1, cpu, peak = sys.argv[1:8]
d = json.load(open(f))
pr = d["profile"]
fast = d["execution"].get("fast", {})
captures = fast["chromium"]["captures"] if fast.get("enabled") else pr["html_screenshots"]
print(json.dumps({"project": name, "mode": mode, "wall_s": round(float(t1) - float(t0), 1), "cpu_s": float(cpu),
    "peak_rss_mb": round(pr["peak_rss_mb"]), "cgroup_peak_mb": round(int(peak) / 1048576), "chromium_captures": captures,
    "frames": d["total_frames"], "windows": d["windows_total"], "stages_ms": {k: round(v) for k, v in pr.items() if k.endswith("_ms")},
    "fast": {k: v for k, v in fast.items() if k in ("windows_fast", "fallbacks", "native_ms", "frames_with_stickers")},
    "chromium": {k: v for k, v in fast.get("chromium", {}).items() if k != "scenes"}}))
PY
}
mkdir -p "$OUT"; chown mosio "$OUT"
for m in hybrid fast; do run $m; done
for q in ssim; do
  runuser -u mosio -- "$FF/ffmpeg" -hide_banner -nostdin -i "$OUT/$NAME-fast.mp4" -i "$OUT/$NAME-hybrid.mp4" -lavfi "[0:v][1:v]ssim=stats_file=$OUT/$NAME-ssim.log" -f null - 2>&1 | grep -o "SSIM.*" | tail -1
done
runuser -u mosio -- "$FF/ffmpeg" -hide_banner -nostdin -i "$OUT/$NAME-fast.mp4" -i "$OUT/$NAME-hybrid.mp4" -lavfi "[0:v][1:v]libvmaf=n_threads=4:log_path=$OUT/$NAME-vmaf.json:log_fmt=json" -f null - 2>&1 | grep -i "vmaf score" | tail -1

if [[ $FINAL != "$OUT" ]]; then mkdir -p "$FINAL"; cp "$OUT/$NAME"-*.mp4 "$OUT/$NAME"-*.json "$OUT/$NAME"-ssim.log "$OUT/$NAME"-vmaf.json "$FINAL/" 2>/dev/null || true; fi
