#!/usr/bin/env bash
# 3D fixture assets, generated with the pinned Blender from fixtures/3d/_shared/speaker.py (original procedural model):
#   fixtures/3d/_generated/speaker.glb  -> copied to every Three.js project as assets/speaker.glb
#   fixtures/3d/_shared/speaker.py      -> copied to every Blender project as blender/speaker.py
# Blender 5.2.5's glTF export is not byte-reproducible (a few BIN bytes differ between runs), so the lock pins the
# STRUCTURE (semantic ids, clips, triangle count, bounds) and the copies are verified against the generated file.
#   scripts/gen-3d-assets.sh            # generate if missing/stale, copy, verify against the lock
#   WRITE_LOCK=1 scripts/gen-3d-assets.sh
set -euo pipefail
REPO="$(cd "$(dirname "$0")/.." && pwd)"
LOCK="$REPO/toolchain.lock.json"
MOSIO_HOME="${MOSIO_HOME:-$REPO/.mosio-home}"
B="${MOSIO_BLENDER:-$MOSIO_HOME/blender/$(jq -r .blender.binary_relpath "$LOCK")}"
MOSIO="${MOSIO_BIN:-$REPO/target/release/mosio}"
F="$REPO/fixtures/3d"
G="$F/_generated"
mkdir -p "$G"
if [ ! -f "$G/speaker.glb" ] || [ "$F/_shared/speaker.py" -nt "$G/speaker.glb" ]; then
  "$B" -b --factory-startup -noaudio --disable-autoexec --python "$F/_shared/speaker.py" -- --export "$G/speaker.glb" 2>&1 | grep -E "MOSIO_EXPORTED|Error|Traceback" >&2
fi
for p in t1-turntable t2-exploded t3-clips t4-html t5-webgpu f1-missing-texture f5-bscene-bad bscene-hero bscene-exploded bscene-cycles; do mkdir -p "$F/$p/assets"; cp "$G/speaker.glb" "$F/$p/assets/speaker.glb"; done
for p in "$REPO/showcase/speaker-qris"; do [ -d "$p" ] && { mkdir -p "$p/assets" "$p/blender"; cp "$G/speaker.glb" "$p/assets/speaker.glb"; cp "$F/_shared/speaker.py" "$p/blender/speaker.py"; }; done
FONT_DIR="${FONT_DIR:-/usr/share/fonts/opentype/inter}"
for p in "$F/t4-html" "$REPO/showcase/speaker-qris" "$F/b1-blender"; do
  [ -d "$p" ] || continue; mkdir -p "$p/assets/fonts"
  for f in Inter-Regular Inter-Bold InterDisplay-Bold; do cp "$FONT_DIR/$f.otf" "$p/assets/fonts/$f.otf"; done
done
for p in b1-blender b3-alpha; do mkdir -p "$F/$p/blender"; cp "$F/_shared/speaker.py" "$F/$p/blender/speaker.py"; done
# f1: a glTF whose texture is missing (static + runtime E_ASSET_MISSING)
cat > "$F/f1-missing-texture/assets/broken.gltf" <<'GLTF'
{"asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0]}],"nodes":[{"name":"label","mesh":0}],"meshes":[{"primitives":[{"attributes":{"POSITION":0,"TEXCOORD_0":1},"material":0}]}],"materials":[{"pbrMetallicRoughness":{"baseColorTexture":{"index":0}}}],"textures":[{"source":0}],"images":[{"uri":"missing-label.png"}],"accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]},{"bufferView":1,"componentType":5126,"count":3,"type":"VEC2"}],"bufferViews":[{"buffer":0,"byteOffset":0,"byteLength":36},{"buffer":0,"byteOffset":36,"byteLength":24}],"buffers":[{"byteLength":60,"uri":"data:application/octet-stream;base64,AAAAAAAAAAAAAAAAAACAPwAAAAAAAAAAAAAAAAAAgD8AAAAAAAAAAAAAAAAAAIA/AAAAAAAAAAAAAIA/"}]}
GLTF
summary=$("$MOSIO" assets3d "$F/t1-turntable" --asset assets/speaker.glb | python3 -c '
import json, sys
r = json.load(sys.stdin)["reports"][0]
rnd = lambda b: [[round(v, 4) for v in p] for p in b] if b else None
print(json.dumps({"semantic_ids": r["semantic_ids"], "clips": [[c["name"], c["duration_s"], c["channels"]] for c in r["clips"]],
  "triangles": r["triangles"], "meshes": r["meshes"], "bbox": rnd(r["bbox"]), "extensions_used": r["extensions_used"],
  "errors": r["errors"]}, indent=1, sort_keys=True))')
if [ "${WRITE_LOCK:-0}" = 1 ]; then echo "$summary" > "$F/assets3d.lock.json"; echo "[gen-3d-assets] lock written" >&2; fi
if [ "$summary" = "$(cat "$F/assets3d.lock.json" 2>/dev/null)" ]; then echo "[gen-3d-assets] OK: speaker.glb structure matches fixtures/3d/assets3d.lock.json"
else echo "[gen-3d-assets] MISMATCH: speaker.glb structure differs from the lock" >&2; diff <(echo "$summary") "$F/assets3d.lock.json" >&2 || true; exit 1; fi
