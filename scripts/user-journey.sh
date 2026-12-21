#!/usr/bin/env bash
# A user's first hour on a Mac or Windows PC (run by .github/workflows/mac-test.yml; Windows in Git Bash): install the CLI from npm, set it up, check the
# machine, make and render a project twice, then a plain three.js scene (a WebGLRenderer drawn from __mosio.onSeek, as
# users write it) on the CPU and on the GPU. Each step's output and time go to $1/out/journey.md; the videos too. Every
# step runs even when one before it failed; the script fails at the end when any did.
set -u
ROOT=${1:?work dir}; OUT=$ROOT/out; mkdir -p "$OUT"; REPORT=$OUT/journey.md; FAILED=0
CLI=${CLI:-@usemosio/cli@next}
OSV=$( (sw_vers -productVersion 2>/dev/null && echo macOS) || (cmd //c ver 2>/dev/null | tr -d "\r" | grep -o "Version.*") || uname -sr)
echo "# User journey ($(uname -m), $OSV, $CLI)" > "$REPORT"

step() { # step <name> <command...>
  local name=$1; shift; local t0=$(date +%s); local log=$OUT/$name.log
  "$@" > "$log" 2>&1; local rc=$?; local dt=$(( $(date +%s) - t0 ))
  [ $rc -eq 0 ] && s=ok || { s="FAILED ($rc)"; FAILED=1; }
  printf '\n## %s: %s, %ss\n\n```\n%s\n```\n' "$name" "$s" "$dt" "$(tail -40 "$log")" >> "$REPORT"
  echo "$name: $s ${dt}s"
}

step install npm i -g "$CLI"
step version mosio --version
step setup mosio setup
step doctor mosio doctor
step caps mosio caps

P=$ROOT/promo; mkdir -p "$P"
step init bash -c "cd '$P' && mosio init ."
step check bash -c "cd '$P' && mosio check ."
step render bash -c "cd '$P' && mosio render . -o out/promo.mp4"
step render-again bash -c "cd '$P' && mosio render . -o out/promo-again.mp4"
cp "$P"/out/*.mp4 "$OUT/" 2>/dev/null

# three.js the way users write it (plain WebGLRenderer, preserveDrawingBuffer), first on the CPU, then on the GPU
T=$ROOT/three; mkdir -p "$T/scenes"
cat > "$T/scenes/cube.html" <<'HTML'
<!doctype html>
<html><head><meta charset="utf-8"><style>html,body{margin:0;width:1280px;height:720px;overflow:hidden;background:#0b0d12}</style>
<script type="importmap">{"imports":{"three":"/_lib/three@0.187.0/build/three.module.js"}}</script></head>
<body><canvas id="c" width="1280" height="720"></canvas>
<script type="module">
import * as THREE from "three";
const renderer = new THREE.WebGLRenderer({ canvas: document.getElementById("c"), antialias: true, preserveDrawingBuffer: true });
const scene = new THREE.Scene(); scene.background = new THREE.Color("#0b0d12");
const camera = new THREE.PerspectiveCamera(45, 1280 / 720, 0.1, 100); camera.position.set(0, 1.2, 5); camera.lookAt(0, 0, 0);
scene.add(new THREE.HemisphereLight("#ffffff", "#334155", 1.2));
const sun = new THREE.DirectionalLight("#ffffff", 2); sun.position.set(3, 4, 5); scene.add(sun);
const cube = new THREE.Mesh(new THREE.BoxGeometry(1.6, 1.6, 1.6), new THREE.MeshStandardMaterial({ color: "#38bdf8", metalness: .3, roughness: .4 }));
scene.add(cube);
__mosio.onSeek(t => { cube.rotation.set(t * 0.6, t * 1.1, 0); renderer.render(scene, camera); });
</script></body></html>
HTML
mk() { # mk <webgl>
  cat > "$T/mosio.json" <<JSON
{ "mosio": 0, "name": "three-$1", "width": 1280, "height": 720, "fps": 30, "seed": 1, "background": "#0b0d12",
  "libraries": ["three@0.187.0"], "renderer": { "webgl": "$1" },
  "scenes": [ { "id": "cube", "src": "scenes/cube.html", "frames": 90 } ] }
JSON
}
mk swiftshader
step three-check bash -c "cd '$T' && mosio check ."
step three-render-cpu bash -c "cd '$T' && mosio render . -o out/three-cpu.mp4"
mk gpu
step three-render-gpu bash -c "cd '$T' && mosio render . -o out/three-gpu.mp4"
step three-still-gpu bash -c "cd '$T' && mosio stills . --at scene.end --scene cube"
cp "$T"/out/*.mp4 "$T"/out/*.png "$OUT/" 2>/dev/null

echo; cat "$REPORT"
exit $FAILED
