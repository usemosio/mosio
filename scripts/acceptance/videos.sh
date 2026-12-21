#!/usr/bin/env bash
# Several-videos acceptance (docs/PROJECT-FORMAT.md "Videos"), on Chromium-rendered output. Run as root; rendering runs as `mosio`.
#   videos-1 render --video: each video at its own size and frame count, into out/<id>/
#   videos-2 cache: a video's plan is hits after its own render, rendering one video never makes another stale, and the
#            two videos never share a key (their pixels differ)
#   videos-3 determinism: a single-video project renders the same bytes as BASELINE (a `mosio` built before the videos
#            feature, optional), adding a videos block leaves the primary video's output identical, and rendering A,
#            then B, then A again is all cache hits and identical
#   videos-4 frames --video: the frame size follows the video, and the guard refuses commands that are not video-aware
set -uo pipefail
REPO="$(cd "$(dirname "$0")/../.." && pwd)"; cd "$REPO"
cargo build --release --locked 2>&1 | tail -1
chmod -R o+rX "$REPO"
BASELINE="${MOSIO_BASELINE:-}"
[ -n "$BASELINE" ] && chmod o+rx "$BASELINE" "$(dirname "$BASELINE")" 2>/dev/null
u() { scripts/as-user.sh "$1"; }
declare -A R
W=/home/mosio/acc-videos
P=$W/p
u "rm -rf $W && mkdir -p $W/out $P/scenes"
for i in 0 1; do
  id=$([ $i = 0 ] && echo a || echo b)
  u "printf '%s\n' '<!doctype html><html><body style=\"margin:0;background:hsl($((i * 120)) 60% 30%)\"><h1 data-mosio-id=\"$id/t\" style=\"color:#fff;font:40px sans-serif\">$id</h1></body></html>' > $P/scenes/$id.html"
done
u "cat > $P/mosio.json <<'JSON'
{ \"mosio\": 1, \"name\": \"vid\", \"width\": 320, \"height\": 180, \"fps\": 30, \"seed\": 3,
  \"scenes\": [ { \"id\": \"a\", \"src\": \"scenes/a.html\", \"frames\": 12 }, { \"id\": \"b\", \"src\": \"scenes/b.html\", \"frames\": 18 } ],
  \"transitions\": [ { \"from\": \"a\", \"to\": \"b\", \"kind\": \"crossfade\", \"frames\": 4 } ],
  \"output\": { \"default\": { \"codec\": \"h264\", \"crf\": 28, \"preset\": \"ultrafast\", \"pix_fmt\": \"yuv420p\", \"gop_frames\": 30 } } }
JSON"
u "mosio commit $P --message=base > /dev/null"
probe() { u "ffprobe -v error -select_streams v:0 -count_frames -show_entries stream=width,height,nb_read_frames -of csv=p=0 $1"; }
sha() { sha256sum "$1" | cut -c1-16; }

# videos-3 (first half): the single-video project against the baseline binary
base_ok=skipped
if [ -n "$BASELINE" ]; then
  u "$BASELINE render $P --no-cache -o $W/out/baseline.mp4 > $W/out/baseline.json && $BASELINE frames $P --scene a --frames all -o $W/out/baseline.frames.json > /dev/null"
  u "cd $W && mosio render p --no-cache -o out/single.mp4 > out/single.json && mosio frames p --scene a --frames all -o out/single.frames.json > /dev/null"
  u "cd $W && mosio oracle compare out/baseline.frames.json out/single.frames.json > out/single.cmp.json"
  if [ "$(sha $W/out/baseline.mp4)" = "$(sha $W/out/single.mp4)" ] && [ "$(jq -r .equal $W/out/single.cmp.json)" = true ]; then base_ok=PASS; else base_ok=FAIL; fi
  echo "  single-video vs baseline: mp4 $(sha $W/out/baseline.mp4) / $(sha $W/out/single.mp4), raw frames equal $(jq -r .equal $W/out/single.cmp.json), output $(jq -r .output $W/out/single.json | sed "s|$W/||")"
else
  u "cd $W && mosio render p --no-cache -o out/single.mp4 > out/single.json"
  echo "  no MOSIO_BASELINE: single-video bytes not compared with a pre-videos binary"
fi

# a 9:16 copy of the 16:9 video
tree=$(u "mosio log $P" | jq -r .tree)
u "mosio videos $P duplicate main --as vertical --ratio 9:16 --name '9:16' --base-tree $tree > $W/out/dup.json"
echo "  duplicate: $(jq -c '{video,files,revision}' $W/out/dup.json)"
u "cd $W && mosio render p --video main -m wide > out/wide.json && mosio render p --video vertical -m tall > out/tall.json"
abs() { case "$1" in /*) echo "$1" ;; *) echo "$W/$1" ;; esac; }
wide=$(abs "$(jq -r .output $W/out/wide.json)"); tall=$(abs "$(jq -r .output $W/out/tall.json)")
echo "  wide: $(probe $wide) -> ${wide#$W/}; tall: $(probe $tall) -> ${tall#$W/}"
if [ "$(probe $wide)" = "320,180,26" ] && [ "$(probe $tall)" = "180,320,26" ] && [[ "$wide" == */out/main/* ]] && [[ "$tall" == */out/vertical/* ]] \
   && [ "$(jq -r .video.id $W/out/tall.json)" = vertical ] && [ "$(jq -r .video.width $W/out/tall.json)" = 180 ]; then R[videos-1]=PASS; else R[videos-1]=FAIL; fi

# videos-2: cache per video
u "cd $W && mosio plan p --video main > out/plan.main.json && mosio plan p --video vertical > out/plan.tall.json"
u "cd $W && mosio cache explain p --video main > out/key.main.json && mosio cache explain p --video vertical > out/key.tall.json"
keys_main=$(jq -c '[.units[].key]' $W/out/key.main.json); keys_tall=$(jq -c '[.units[].key]' $W/out/key.tall.json)
echo "  plans: main $(jq -c '[.units[].status]' $W/out/plan.main.json) vertical $(jq -c '[.units[].status]' $W/out/plan.tall.json); keys differ: $([ "$keys_main" != "$keys_tall" ] && echo yes || echo NO)"
if [ "$(jq -r .frames_to_render $W/out/plan.main.json)" = 0 ] && [ "$(jq -r .frames_to_render $W/out/plan.tall.json)" = 0 ] && [ "$keys_main" != "$keys_tall" ] \
   && [ "$(jq -r .video.id $W/out/plan.tall.json)" = vertical ]; then R[videos-2]=PASS; else R[videos-2]=FAIL; fi

# videos-3: the primary video of the multi-video project is the single-video output; A, B, A is all hits and identical
u "cd $W && mosio render p --video main -m again -o out/main2.mp4 > out/main2.json"
echo "  single $(sha $W/out/single.mp4) | main after the block $(sha $wide) | main again $(sha $W/out/main2.mp4), units rendered $(jq -r .segments_rendered $W/out/main2.json)"
if [ "$(sha $W/out/single.mp4)" = "$(sha $wide)" ] && [ "$(sha $wide)" = "$(sha $W/out/main2.mp4)" ] && [ "$(jq -r .segments_rendered $W/out/main2.json)" = 0 ] \
   && [ "$base_ok" != FAIL ]; then R[videos-3]=PASS; else R[videos-3]=FAIL; fi
[ "$base_ok" = skipped ] && R[videos-3]="${R[videos-3]} (baseline not compared)"

# videos-4: frames follow the video, the guard refuses what is not video-aware, and set-active steers commands without --video
u "cd $W && mosio frames p --video vertical --scene a --frames 0 > out/f.tall.json && mosio frames p --video main --scene a --frames 0 -o out/f.wide.m.json > out/f.wide.json && mosio frames p --video vertical --scene a --frames 0 -o out/f.tall.m.json > /dev/null"
u "cd $W && mosio stills p --at 0 > out/guard.json; true"
u "mosio videos $P set-active vertical > /dev/null && cd $W && mosio plan p > out/plan.active.json"
echo "  frames: vertical $(jq -c '[.width,.height]' $W/out/f.tall.json) wide $(jq -c '[.width,.height]' $W/out/f.wide.json); guard: $(jq -r .code $W/out/guard.json); active plan: $(jq -r .video.id $W/out/plan.active.json)"
if [ "$(jq -c '[.width,.height]' $W/out/f.tall.json)" = "[180,320]" ] && [ "$(jq -c '[.width,.height]' $W/out/f.wide.json)" = "[320,180]" ] \
   && [ "$(jq -r .code $W/out/guard.json)" = E_VIDEO_UNSUPPORTED ] && [ "$(jq -r .video.id $W/out/plan.active.json)" = vertical ] \
   && [ "$(jq -r '.frames[0]' $W/out/f.wide.m.json 2>/dev/null)" != "$(jq -r '.frames[0]' $W/out/f.tall.m.json 2>/dev/null)" ]; then R[videos-4]=PASS; else R[videos-4]=FAIL; fi

echo "== videos acceptance"; rc=0
for k in videos-1 videos-2 videos-3 videos-4; do echo "  $k: ${R[$k]:-FAIL}"; [[ "${R[$k]:-FAIL}" == PASS* ]] || rc=1; done
exit $rc
