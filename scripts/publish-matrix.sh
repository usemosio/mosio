#!/usr/bin/env bash
# Publish matrix: every render ends with an MP4 and records the capture it used.
#
#   scripts/publish-matrix.sh MOSIO FONTS_DIR OUT_DIR   (FONTS_DIR: Inter-ExtraBold.otf and Inter-Medium.otf, as for
#                                                    scripts/platform-smoke.sh)
#
# Builds small projects (run from the repository root): `pure` (two canvas 2D scenes) and `hybrid` (the same scenes,
# an audio track and captions), then renders each with --capture png and at the default quality (master), -o relative
# (run from the project) and absolute, with and without --no-cache, plus two renders from a very deep folder (the
# output's frames.json past Windows' 259-character limit: the staged-name bug of next.5). Every render must exit 0 and
# leave the MP4 and its frames.json, no staged leftovers, and `execution.capture.scenes` must say png | jpeg:Q per
# scene; the default quality is master on every platform. The audio preflight never reports u64::MAX as available
# memory. Runs on Linux and in Git Bash on Windows.
set -euo pipefail

MOSIO=$1
unset MOSIO_QUALITY  # the default quality is what the default cases check
FONTS=$(cd "$2" && pwd)
OUT=$3
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
MOSIO=$(cd "$(dirname "$MOSIO")" && pwd)/$(basename "$MOSIO")
PY=python3
if ! python3 -c 1 2>/dev/null; then PY=python; fi
# a native path for the binary's arguments (Git Bash passes /c/... through, the user types C:\...)
native() { if command -v cygpath >/dev/null; then cygpath -m "$1"; else printf '%s' "$1"; fi; }

make_project() { # DIR KIND
  local d=$1 kind=$2
  mkdir -p "$d/scenes" "$d/audio" "$d/assets/fonts"
  for s in a b; do
    cat > "$d/scenes/$s.html" <<EOF
<!doctype html><html><head><meta charset="utf-8"><style>* { margin: 0; padding: 0; } html, body { width: 360px; height: 640px; overflow: hidden; background: #101820; }</style></head>
<body><canvas width="360" height="640" data-mosio-id="$s/canvas"></canvas>
<script>
  const c = document.querySelector("canvas").getContext("2d");
  __mosio.onSeek((t, f) => {
    c.fillStyle = "#101820"; c.fillRect(0, 0, 360, 640);
    c.fillStyle = "hsl(" + ((f * 9 + ("$s" === "a" ? 0 : 180)) % 360) + " 80% 55%)"; c.fillRect((f * 5) % 300, 200 + (f % 30) * 4, 60, 60);
    c.fillStyle = "#ffffff"; c.fillRect(0, 620, Math.round((f / 29) * 360), 20);
  });
</script></body></html>
EOF
  done
  if [ "$kind" = hybrid ] || [ "$kind" = audio ]; then
    "$PY" - "$d/audio/tone.wav" <<'PY'
import math, struct, sys, wave
w = wave.open(sys.argv[1], "wb"); w.setnchannels(2); w.setsampwidth(2); w.setframerate(48000)
w.writeframes(b"".join(struct.pack("<hh", v, v) for v in (int(8000 * math.sin(2 * math.pi * 440 * i / 48000)) for i in range(48000 * 2))))
w.close()
PY
    if [ "$kind" = audio ]; then
      # audio tracks only: not a hybrid render at the master quality (the scene pipeline, the timeline's audio mix)
      cat > "$d/mosio.json" <<'EOF'
{ "mosio": 0, "name": "pm-audio", "width": 360, "height": 640, "fps": 30, "seed": 1, "background": "#101820",
  "assets": ["audio/tone.wav"],
  "scenes": [ { "id": "a", "src": "scenes/a.html", "frames": 30 }, { "id": "b", "src": "scenes/b.html", "frames": 30 } ],
  "tracks": [ { "id": "music", "kind": "audio", "clips": [ { "id": "tone", "src": "audio/tone.wav", "start": 0, "frames": 60, "fade_out": 10 } ] } ] }
EOF
      return
    fi
    cp "$FONTS/Inter-ExtraBold.otf" "$FONTS/Inter-Medium.otf" "$d/assets/fonts/"
    printf '1\n00:00:00,100 --> 00:00:00,900\nPublish first\n\n2\n00:00:01,000 --> 00:00:01,900\nthen the manifest\n' > "$d/captions.srt"
    cat > "$d/mosio.json" <<'EOF'
{ "mosio": 0, "name": "pm-hybrid", "width": 360, "height": 640, "fps": 30, "seed": 1, "background": "#101820",
  "assets": ["audio/tone.wav", "captions.srt", "assets/fonts/Inter-ExtraBold.otf", "assets/fonts/Inter-Medium.otf"],
  "scenes": [ { "id": "a", "src": "scenes/a.html", "frames": 30 }, { "id": "b", "src": "scenes/b.html", "frames": 30 } ],
  "tracks": [ { "id": "music", "kind": "audio", "clips": [ { "id": "tone", "src": "audio/tone.wav", "start": 0, "frames": 60, "fade_out": 10 } ] } ],
  "captions": [ { "id": "cc", "src": "captions.srt", "z": 100, "fonts": ["assets/fonts/Inter-ExtraBold.otf", "assets/fonts/Inter-Medium.otf"],
                  "style": { "font": "Inter", "size_px": 28, "color": "#FAFAFA", "outline_color": "#000000", "outline_px": 2, "bold": true } } ] }
EOF
  else
    cat > "$d/mosio.json" <<'EOF'
{ "mosio": 0, "name": "pm-pure", "width": 360, "height": 640, "fps": 30, "seed": 1, "background": "#101820",
  "libraries": [], "shared": [], "assets": [],
  "scenes": [ { "id": "a", "src": "scenes/a.html", "frames": 30 }, { "id": "b", "src": "scenes/b.html", "frames": 30 } ],
  "transitions": [], "audio": [] }
EOF
  fi
}

fail=0
results=$OUT/results.tsv
printf 'case\trc\tseconds\tcapture.scenes\n' > "$results"

# render CASE PROJECT_DIR KIND CAPTURE REL|ABS CACHE|NOCACHE OUTNAME
# CAPTURE: png (--capture png), default (no flag) or master (--quality master)
render() {
  local name=$1 dir=$2 kind=$3 cap=$4 how=$5 cache=$6 base=$7
  local flags=(--capture "$cap") o rc=0 t0 t1
  case $cap in default) flags=() ;; master) flags=(--quality master) ;; esac
  [ "$cache" = nocache ] && flags+=(--no-cache)
  if [ "$how" = rel ]; then o="out/$base.mp4"; else o="$(native "$dir")/out/$base.mp4"; fi
  t0=$(date +%s)
  # rel: run from the project (-o relative to it); abs: run from a short folder with the project and -o absolute
  # (Windows cannot start a process whose working directory is over 259 characters)
  if [ "$how" = rel ]; then
    (cd "$dir" && "$MOSIO" render . -o "$o" "${flags[@]}" > "$OUT/$name.json" 2> "$OUT/$name.err") || rc=$?
  else
    (cd "$OUT" && "$MOSIO" render "$(native "$dir")" -o "$o" "${flags[@]}" > "$OUT/$name.json" 2> "$OUT/$name.err") || rc=$?
  fi
  t1=$(date +%s)
  local summary
  summary=$("$PY" - "$(native "$OUT/$name.json")" "$(native "$dir/out")" "$base" "$kind" "$cap" "$rc" <<'PY'
import json, os, sys
path, outdir, base, kind, cap, rc = sys.argv[1:]
if os.name == "nt":  # past 259 characters Python needs the verbatim form (LongPathsEnabled may be off)
    outdir = os.path.abspath(outdir).replace("/", "\\")
    if not outdir.startswith("\\\\?\\"):
        outdir = "\\\\?\\" + outdir
errs = []
try:
    v = json.load(open(path))
except Exception as e:
    v = {}
    errs.append(f"no JSON result ({e})")
if rc != "0":
    errs.append(f"exit {rc}: {v.get('code')} {v.get('error')}")
mp4, man = os.path.join(outdir, base + ".mp4"), os.path.join(outdir, base + ".frames.json")
if not (os.path.isfile(mp4) and os.path.getsize(mp4) > 0):
    errs.append(f"no MP4 at {mp4}")
if not os.path.isfile(man):
    errs.append(f"no frames.json at {man}")
left = [f for f in os.listdir(outdir) if ".tmp-" in f] if os.path.isdir(outdir) else []
if left:
    errs.append(f"staged leftovers {left}")
scenes = (v.get("execution") or {}).get("capture", {}).get("scenes") or []
caps = [s.get("capture", "") for s in scenes]
if len(caps) != 2:
    errs.append(f"execution.capture.scenes has {len(caps)} entries: {scenes}")
elif cap == "png" and caps != ["png", "png"]:
    errs.append(f"png render records {caps}")
elif cap in ("default", "master") and not all(c == "png" or c.startswith("jpeg:") for c in caps):
    errs.append(f"{cap} render records {caps} (want png or jpeg:Q per scene)")
capj = (v.get("execution") or {}).get("capture") or {}
if rc == "0" and cap in ("default", "master") and capj.get("quality") != "high":
    errs.append(f"execution.capture.quality {capj.get('quality')!r}, want 'high'")
if cap == "default" and rc == "0" and capj.get("defaulted") is not True:
    errs.append(f"execution.capture.defaulted {capj.get('defaulted')!r}")
if kind == "audio" and rc == "0" and not v.get("audio_pcm"):
    errs.append("no audio_pcm: the audio track was not mixed")
if kind == "hybrid" and rc == "0":
    pre = ((v.get("audio") or {}).get("preflight") or {})
    a = pre.get("available_bytes")
    if a is not None and a >= 2**63:
        errs.append(f"audio preflight available_bytes {a}")
    if a is None and not pre.get("available_note"):
        errs.append(f"available_bytes null without a note: {pre}")
print(",".join(caps) or "-")
for e in errs:
    print("ERROR " + e)
PY
)
  local caps=${summary%%$'\n'*}
  printf '%s\t%s\t%s\t%s\n' "$name" "$rc" "$((t1 - t0))" "$caps" >> "$results"
  if grep -q '^ERROR' <<<"$summary"; then
    echo "::error::$name: $(grep '^ERROR' <<<"$summary" | tr '\n' ' ')"
    tail -5 "$OUT/$name.err" || true
    fail=1
  else
    echo "ok $name ($caps, $((t1 - t0)) s)"
  fi
}

for kind in pure hybrid; do
  d=$OUT/p/$kind
  rm -rf "$d"
  make_project "$d" "$kind"
  render "$kind-png-rel-nocache" "$d" "$kind" png rel nocache "final-png-rel"
  render "$kind-png-abs-cache" "$d" "$kind" png abs cache "final-png-abs"
  render "$kind-default-rel-nocache" "$d" "$kind" default rel nocache "final-default-rel"
  render "$kind-master-abs-cache" "$d" "$kind" master abs cache "final-master-abs"
done

# a GPU renderer profile (only on a machine with a GPU: MOSIO_MATRIX_GPU=1): the default render is high there too
if [ "${MOSIO_MATRIX_GPU:-0}" = 1 ]; then
  d=$OUT/p/gpu
  rm -rf "$d"
  make_project "$d" pure
  "$PY" - "$(native "$d")/mosio.json" <<'PYEOF'
import json, sys
p = sys.argv[1]; j = json.load(open(p)); j["renderer"] = {"webgl": "gpu"}; json.dump(j, open(p, "w"))
PYEOF
  render "gpu-default-rel-nocache" "$d" pure default rel nocache "final-default-rel"
fi

# audio tracks only: the default render takes the scene pipeline and mixes the same audio as --capture png
d=$OUT/p/audio
rm -rf "$d"
make_project "$d" audio
render audio-default-rel-nocache "$d" audio default rel nocache audio-default
render audio-png-rel-nocache "$d" audio png rel nocache audio-png
if "$PY" - "$(native "$OUT/audio-default-rel-nocache.json")" "$(native "$OUT/audio-png-rel-nocache.json")" <<'PY'
import json, sys
a, b = (json.load(open(f)) for f in sys.argv[1:3])
print("audio_pcm default", a.get("audio_pcm"), "png", b.get("audio_pcm"))
sys.exit(0 if a.get("audio_pcm") and a.get("audio_pcm") == b.get("audio_pcm") else 1)
PY
then echo "ok audio-only: the default render mixes the same audio as --capture png"; else
  echo "::error::audio-only: default and png renders mix different audio"; fail=1; fi

# --quality fast is the draft: master with cheaper settings, accepted without a warning
d=$OUT/p/pure
rc=0
(cd "$d" && "$MOSIO" render . -o out/fast.mp4 --quality fast --no-cache > "$OUT/fast.json" 2> "$OUT/fast.err") || rc=$?
if [ "$rc" = 0 ] && "$PY" - "$(native "$OUT/fast.json")" <<'PY'
import json, sys
v = json.load(open(sys.argv[1]))
c = (v.get("execution") or {}).get("capture") or {}
print("fast quality", c.get("quality"), "warnings", v.get("warnings"))
sys.exit(0 if c.get("quality") == "fast" and not v.get("warnings") else 1)
PY
then echo "ok fast: the draft quality, no warning"; else
  echo "::error::--quality fast render (rc $rc) is not a warning-free draft"; tail -5 "$OUT/fast.err"; fail=1; fi

# a deep folder: the project ~215 characters (a reported 208), so <out>/final-master.frames.json plus the old staged
# name went past 259; and one whose outputs are past 259 themselves (rendered from a short working directory)
for depth in 215 250; do
  d=$OUT/deep
  # long segments while they fit, then /x up to the depth: the native path ends at depth or depth+1, never 20 past it.
  # The rel render runs from this folder, and Windows starts no process from a working directory over 258 characters:
  # overshooting there failed on GitHub's runner (D:\a\mosio\mosio) and passed on a shorter workspace by luck.
  while [ $(( ${#d} + 21 )) -le "$depth" ]; do d=$d/a-rather-long-folder; done
  w=$(native "$d")
  # the length that matters on Windows is the native one
  while [ "${#w}" -lt "$depth" ]; do d=$d/x; w=$(native "$d"); done
  rm -rf "$d"
  make_project "$d" hybrid
  render "deep$depth-hybrid-master-rel" "$d" hybrid master rel nocache "final-master"
  make_project "$d/pure" pure
  render "deep$depth-pure-master-abs" "$d/pure" pure master abs nocache "final-master"
done

column -t -s $'\t' "$results" 2>/dev/null || cat "$results"
# the job summary is best effort (a step running as another user may not write it)
if [ -n "${GITHUB_STEP_SUMMARY:-}" ] && [ -w "$GITHUB_STEP_SUMMARY" ]; then
  { echo "### publish matrix ($(uname -s))"; echo; echo "| case | rc | s | capture.scenes |"; echo "|---|---|---|---|";
    tail -n +2 "$results" | tr -d '\r' | while IFS=$'\t' read -r a b c e; do echo "| $a | $b | $c | $e |"; done; } >> "$GITHUB_STEP_SUMMARY" || true
fi
exit $fail
