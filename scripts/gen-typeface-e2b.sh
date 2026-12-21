#!/usr/bin/env bash
# Sandbox helper: scripts/e2b.sh run --pull out/typeface -- scripts/gen-typeface-e2b.sh
set -euo pipefail
cd "$(dirname "$0")/.."; export MOSIO_HOME="${MOSIO_HOME:-/opt/mosio}"
B="$(command -v blender || find "$MOSIO_HOME" /opt -name blender -type f -perm -u+x 2>/dev/null | head -1)"
echo "blender: $B"; mkdir -p out/typeface
for w in Bold ExtraBold; do
  lw=$(echo $w | tr A-Z a-z)
  "$B" -b --factory-startup --python scripts/gen-typeface.py -- "/usr/share/fonts/opentype/inter/Inter-$w.otf" "out/typeface/inter-$lw.typeface.json" "Inter $w" 2>&1 | tail -3
done
ls -l out/typeface
