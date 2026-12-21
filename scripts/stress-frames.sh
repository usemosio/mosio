#!/usr/bin/env bash
# Determinism under load: render the same scene frames K times in parallel (sequential runs) and list frames that differ.
# usage (as the mosio user): stress-frames.sh <project> <scene> <frames-spec> <K> <outdir>
set -uo pipefail
P=$1; S=$2; FR=$3; K=$4; O=$5
rm -rf "$O"; mkdir -p "$O"
for i in $(seq 1 "$K"); do mosio frames "$P" --scene "$S" --frames "$FR" -o "$O/$i.json" ${KEEP_PNG:+--png-dir "$O/p$i"} > "$O/$i.log" 2>&1 & done
wait
python3 - "$O" "$K" <<'PY'
import json, sys
o, k = sys.argv[1], int(sys.argv[2])
r = [json.load(open(f"{o}/{i}.json"))["frames"] for i in range(1, k + 1)]
bad = [(f, [x[f][:8] for x in r]) for f in range(len(r[0])) if len(set(x[f] for x in r)) > 1]
print(json.dumps({"runs": k, "frames": len(r[0]), "differing_frames": len(bad), "detail": bad[:20]}))
PY
