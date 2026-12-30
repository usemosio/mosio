#!/usr/bin/env bash
# Runs the whole benchmark and writes results.json. Bash 3.2 or later; Linux or macOS.
#   ./run.sh                 every phase, one after another (about 80 minutes on 4 cores)
#   ./run.sh full edit       only those phases: setup tune full video engine edit scenes example hard memory ssim
# A run that is already in results.json is not repeated, so a stopped benchmark goes on where it was. --fresh starts over.
# Close other programs first: two renders at once, or a busy browser, make every number wrong.
set -euo pipefail
cd "$(dirname "$0")"
for tool in node python3 ffmpeg ffprobe mosio hyperframes; do
  command -v "$tool" >/dev/null || { echo "missing: $tool (see README.md, Install)" >&2; exit 1; }
done
# Neither tool sends usage data while it is being timed.
export MOSIO_TELEMETRY=off HYPERFRAMES_NO_TELEMETRY=1 DO_NOT_TRACK=1 HYPERFRAMES_NO_UPDATE_CHECK=1
exec python3 -I tools/bench.py "$@"
