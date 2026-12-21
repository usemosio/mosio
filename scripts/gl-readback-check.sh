#!/usr/bin/env bash
# WebGL present by readback (runtime.js presentGL): fixtures/gl-readback draws a plain WebGL canvas from onSeek, once
# shown through the readback mirror and once through the compositor. On the CPU baseline (SwiftShader) the compositor
# path is the reference, so both scenes must give the same bytes on every checked frame, and the frames must differ
# from each other (a mirror stuck on frame 0 was the Windows GPU symptom). Runs on Linux (ci-frames) and Windows (smoke).
#
#   scripts/gl-readback-check.sh <mosio> <out-dir>
set -euo pipefail
MOSIO=$1
OUT=$2
REPO=$(cd "$(dirname "$0")/.." && pwd)
PY=$(command -v python3 || command -v python)
mkdir -p "$OUT"
for s in readback compositor; do
  "$MOSIO" frames "$REPO/fixtures/gl-readback" --scene "$s" --frames 0,7,15,29 -o "$OUT/$s.json" > "$OUT/$s.log" 2>&1 || { cat "$OUT/$s.log" >&2; exit 1; }
done
"$MOSIO" oracle compare "$OUT/readback.json" "$OUT/compositor.json" > "$OUT/compare.json" || true
"$PY" - "$OUT" <<'PY'
import json, sys, os
out = sys.argv[1]
cmp = json.load(open(os.path.join(out, "compare.json")))
rb = json.load(open(os.path.join(out, "readback.json")))["frames"]
ok = cmp.get("equal") is True and len(rb) == 4 and len(set(rb)) == 4
print("[gl-readback] readback == compositor: %s; distinct frames: %d of %d" % (cmp.get("equal"), len(set(rb)), len(rb)))
sys.exit(0 if ok else 1)
PY
