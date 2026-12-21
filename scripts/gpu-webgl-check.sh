#!/usr/bin/env bash
# WebGL on the GPU profile, on a machine with a GPU (CI Macs; by hand on a Windows/Linux GPU machine):
#   1. `mosio caps --gpu-profiles`: the webgl-gpu profile has a WebGL 2 context and it is no software rasteriser
#      (SwiftShader, llvmpipe, WARP)
#   2. fixtures/gl-readback with "renderer": {"webgl": "gpu"}: a plain WebGL canvas drawn from onSeek is captured on
#      the GPU (readback present): the canvas area is not the page background and the frames change
#
#   scripts/gpu-webgl-check.sh <mosio> <out-dir>
set -euo pipefail
MOSIO=$1
OUT=$2
REPO=$(cd "$(dirname "$0")/.." && pwd)
PY=$(command -v python3 || command -v python)
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
"$MOSIO" caps --gpu-profiles --no-webgpu > "$OUT/caps.json"
"$PY" - "$OUT/caps.json" <<'PY'
import json, sys
v = json.load(open(sys.argv[1]))
g = v["chromium"].get("webgl-gpu", {})
w = g.get("webgl2", {})
print("[gpu-webgl] host gpu_present:", v["host"].get("gpu_present"), "| webgl-gpu flags:", g.get("flags"))
print("[gpu-webgl] webgl-gpu renderer:", w.get("renderer"), "| software:", (g.get("software") or {}).get("webgl"), "| error:", g.get("error"))
sys.exit(0 if w.get("available") and (g.get("software") or {}).get("webgl") is False else 1)
PY
P="$OUT/gl-readback-gpu"
rm -rf "$P" && cp -R "$REPO/fixtures/gl-readback" "$P"
"$PY" - "$P/mosio.json" <<'PY'
import json, sys
p = json.load(open(sys.argv[1])); p["renderer"] = {"webgl": "gpu"}
json.dump(p, open(sys.argv[1], "w"), indent=1)
PY
"$MOSIO" frames "$P" --scene readback --frames 0,7,15,29 --png-dir "$OUT/png" -o "$OUT/frames.json" > "$OUT/frames.log" 2>&1 || { cat "$OUT/frames.log" >&2; exit 1; }
# the canvas content box starts at (64, 44) in the 640x360 page; (200, 120) is inside it
for f in "$OUT"/png/*.png; do
  ffmpeg -v error -i "$f" -vf "crop=1:1:200:120" -f rawvideo -pix_fmt rgb24 - | od -An -tu1 | tr -s ' ' | sed 's/^ //' > "$f.px"
done
"$PY" - "$OUT" <<'PY'
import json, glob, os, sys
out = sys.argv[1]
frames = json.load(open(os.path.join(out, "frames.json")))["frames"]
px = [open(f).read().split() for f in sorted(glob.glob(os.path.join(out, "png", "*.px")))]
bg = ["32", "32", "32"]
print("[gpu-webgl] canvas pixel per frame:", px, "| distinct frames:", len(set(frames)), "of", len(frames))
ok = len(frames) == 4 and len(set(frames)) == 4 and len(px) == 4 and all(p and p != bg for p in px)
sys.exit(0 if ok else 1)
PY
