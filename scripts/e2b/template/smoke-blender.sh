#!/usr/bin/env bash
# Smoke test of the mosio-engine-blender template (run as root): Blender version, one headless EEVEE frame as
# `mosio`, the same frame inside a hardened bubblewrap jail, then check.sh. Output: out/blender-smoke/.
set -u
. /etc/profile.d/mosio-ci.sh
BL=/opt/mosio/blender/blender-5.2.5-linux-x64/blender
REPO="$(cd "$(dirname "$0")/../../.." && pwd)"
OUT="$REPO/out/blender-smoke"; mkdir -p $OUT; chmod 777 $OUT
cat > /tmp/eevee.py <<'PY'
import bpy, sys
items = bpy.types.RenderSettings.bl_rna.properties['engine'].enum_items.keys()
eng = 'BLENDER_EEVEE_NEXT' if 'BLENDER_EEVEE_NEXT' in items else 'BLENDER_EEVEE'
s = bpy.context.scene; s.render.engine = eng
s.render.resolution_x, s.render.resolution_y, s.render.resolution_percentage = 640, 360, 100
s.render.filepath = sys.argv[sys.argv.index('--') + 1]
bpy.ops.render.render(write_still=True)
import gpu
print('ENGINE', eng, 'GPU', gpu.platform.backend_type_get(), gpu.platform.renderer_get(), gpu.platform.version_get())
PY
chmod 644 /tmp/eevee.py
echo "--- version"; $BL --version | head -1
echo "--- EEVEE frame, as mosio, no display"; t0=$(date +%s.%N)
runuser -u mosio -- env HOME=/tmp $BL -b --factory-startup --python /tmp/eevee.py -- $OUT/eevee.png 2>&1 | grep -E "ENGINE|Error|error|Saved" | head -5
echo "wall $(awk -v a=$t0 -v b=$(date +%s.%N) 'BEGIN{printf "%.1f", b-a}')s"; ls -la $OUT/eevee.png
echo "--- EEVEE frame in hardened bwrap (3D style), as mosio"
runuser -u mosio -- env HOME=/tmp bwrap --unshare-all --unshare-user --disable-userns --cap-drop ALL --ro-bind / / --dev /dev --proc /proc --tmpfs /tmp --bind $OUT $OUT --ro-bind /tmp/eevee.py /tmp/eevee.py $BL -b --factory-startup --python /tmp/eevee.py -- $OUT/eevee-jail.png 2>&1 | grep -E "ENGINE|Error|error|Saved" | head -5
ls -la $OUT/eevee-jail.png
echo "--- template check"; cd "$REPO" && scripts/e2b/template/check.sh $OUT/check >/dev/null; cat $OUT/check/summary.json
grep -E "blender|three" /etc/mosio-ci/versions.txt; ls /opt/mosio/lib
