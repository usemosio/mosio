#!/usr/bin/env bash
# Native media fixtures (NM1-NM7): original, synthetic, deterministic media generated with the pinned FFmpeg
# (+ espeak-ng for the voiceover and scripts/gen-external-render.py for the external-renderer sequence).
# Nothing here is third-party footage. Generated files are git-ignored; their SHA-256 is pinned in
# fixtures/media/assets.lock.
#
#   scripts/gen-media-fixtures.sh                 # generate + verify against the lock
#   scripts/gen-media-fixtures.sh --update-lock   # after a reviewed toolchain change
#
# Needs: ffmpeg/ffprobe (toolchain.lock.json), espeak-ng 1.52.0 (Debian 1.52.0+dfsg-5), python3, and a built
# mosio binary ($MOSIO, default target/release/mosio) to seal the external-renderer artifact.
set -euo pipefail
REPO="$(cd "$(dirname "$0")/.." && pwd)"
FX="$REPO/fixtures"
POOL="$FX/media/assets"
LOCK="$FX/media/assets.lock"
MOSIO="${MOSIO:-$REPO/target/release/mosio}"
FONT="${FONT:-/usr/share/fonts/opentype/inter/Inter-Bold.otf}"
mkdir -p "$POOL/bad" "$POOL/vo"

# -threads before -i only limits decoding; every encoder also gets an explicit thread count, so the bytes do not
# depend on the host's core count (x264 picks its threads from nproc otherwise)
FF=(ffmpeg -hide_banner -loglevel error -nostdin -y -threads 1)
BX=(-fflags +bitexact -flags:v +bitexact -flags:a +bitexact -map_metadata -1)
TAG709=(-color_primaries bt709 -color_trc bt709 -colorspace bt709 -color_range tv)
txt() { echo "drawtext=fontfile=$FONT:text='$1':fontcolor=white@0.85:fontsize=$2:x=$3:y=$4"; }

# 1. landscape camera A: 1920x1080, 30 fps CFR, 14 s, BT.709, AAC stereo ambience. Encoded exactly like a Mosio
#    segment (raw RGBA through a pipe, same scaler + x264 arguments as encode.rs), i.e. "a previous Mosio export
#    reused as footage", so whole windows of it can be stream-copied. scenecut=0 keeps keyframes on the 60 grid.
"${FF[@]}" -f lavfi -i "gradients=s=1920x1080:r=30:d=14:c0=0x1d3557:c1=0xe76f51:c2=0x2a9d8f:c3=0xf4a261:n=4:speed=0.015:type=radial:seed=7" \
  -vf "drawbox=x='mod(t*220,1920)':y=760:w=160:h=160:color=white@0.35:t=fill,$(txt 'CAM A' 64 80 70),$(txt 'f %{frame_num}' 44 80 150),format=rgba" \
  -f rawvideo -pix_fmt rgba - \
| "${FF[@]}" -f rawvideo -pix_fmt rgba -s 1920x1080 -framerate 30 -i pipe:0 \
  -vf "scale=out_color_matrix=bt709:out_range=tv:flags=accurate_rnd+full_chroma_int+bitexact,format=yuv420p,setparams=color_primaries=bt709:color_trc=bt709:colorspace=bt709:range=tv" \
  -c:v libx264 -preset medium -crf 18 -g 60 -x264-params open-gop=0:scenecut=0 -threads 2 "${TAG709[@]}" -an "${BX[@]}" "$POOL/cam-a-video.mp4"
"${FF[@]}" -i "$POOL/cam-a-video.mp4" -f lavfi -i "anoisesrc=d=14:c=pink:a=0.04:r=48000:seed=3,pan=stereo|c0=c0|c1=c0" \
  -map 0:v -map 1:a -c:v copy -c:a aac -b:a 128k -t 14 "${BX[@]}" "$POOL/cam-a.mp4"
rm -f "$POOL/cam-a-video.mp4"

# 2. smartphone clip: portrait content stored sideways (1920x1080 coded, display rotation 90° CCW -> 1080x1920
#    upright), variable frame rate (every 7th frame interval doubled), AAC mono 44.1 kHz, BT.709 tagged
"${FF[@]}" -f lavfi -i "gradients=s=1080x1920:r=30:d=9:c0=0x264653:c1=0xffb703:c2=0x8ecae6:n=3:speed=0.02:type=linear:seed=11" \
  -f lavfi -i "aevalsrc='0.08*sin(2*PI*180*t)*(0.5+0.5*sin(2*PI*0.7*t))':s=44100:d=9:c=mono" \
  -vf "drawbox=x=140:y='300+mod(t*300,1200)':w=800:h=120:color=black@0.3:t=fill,$(txt 'PHONE' 90 140 120),$(txt 'f %{frame_num}' 60 140 230),transpose=clock,setpts=(N+floor(N/7))/30/TB" \
  -fps_mode vfr -c:v libx264 -preset veryfast -crf 22 -g 45 -threads 1 -pix_fmt yuv420p "${TAG709[@]}" -c:a aac -b:a 96k -t 9 "${BX[@]}" "$POOL/phone-raw.mp4"
"${FF[@]}" -display_rotation 90 -i "$POOL/phone-raw.mp4" -c copy "${BX[@]}" "$POOL/phone.mp4"
rm -f "$POOL/phone-raw.mp4"

# 3. NTSC sync clip: 1280x720 @ 30000/1001, 300 s, a white flash frame and a 1 kHz 30 ms beep at every whole second
"${FF[@]}" -f lavfi -i "color=c=0x101418:s=1280x720:r=30000/1001:d=300" \
  -f lavfi -i "aevalsrc='if(lt(mod(t,1),0.03),0.5*sin(2*PI*1000*t),0)':s=48000:d=300:c=stereo" \
  -vf "drawbox=x=0:y=0:w=iw:h=ih:color=white:t=fill:enable='lt(mod(t+0.0001,1),1001/30000)',$(txt 'NTSC f %{frame_num}' 40 40 40)" \
  -c:v libx264 -preset ultrafast -crf 28 -g 60 -bf 2 -threads 1 -pix_fmt yuv420p "${TAG709[@]}" -c:a aac -b:a 128k "${BX[@]}" "$POOL/ntsc-2997.mp4"

# 4. lower third with alpha: VP9 yuva420p, 1000x260, 4 s
"${FF[@]}" -f lavfi -i "color=c=0x0b1626@0.0:s=1000x260:r=30:d=4,format=yuva420p,drawbox=x=0:y=40:w='min(1000,t*900)':h=180:color=0x0b1626@0.82:t=fill:replace=1,drawbox=x=0:y=40:w=14:h=180:color=0x3361f5@1:t=fill:replace=1,$(txt 'Native footage' 64 50 70),$(txt 'decoded, not screenshotted' 36 52 150)" \
  -c:v libvpx-vp9 -pix_fmt yuva420p -b:v 0 -crf 30 -auto-alt-ref 0 -row-mt 0 -deadline good -cpu-used 4 "${BX[@]}" "$POOL/lowerthird.webm"

# 5. stills: RGBA product badge (PNG, straight alpha) and a photo-like JPEG (no colour tags: tests the assumption)
"${FF[@]}" -f lavfi -i "nullsrc=s=800x800,format=rgba,geq=r='245-90*Y/800':g='158-40*X/800':b='11+180*Y/800':a='if(lt(hypot(X-400,Y-400),360),255,if(lt(hypot(X-400,Y-400),380),255*(380-hypot(X-400,Y-400))/20,0))'" \
  -frames:v 1 -pix_fmt rgba "${BX[@]}" "$POOL/badge.png"
"${FF[@]}" -f lavfi -i "gradients=s=1600x1200:c0=0x003049:c1=0xd62828:c2=0xf77f00:c3=0xfcbf49:n=4:type=radial:seed=5:d=1" \
  -vf "noise=alls=8:allf=u:all_seed=9" -frames:v 1 -q:v 3 "${BX[@]}" "$POOL/photo.jpg"

# 6. audio: music bed (original chord loop, 24 s stereo 48k), room tone (AAC 44.1k mono, audio only)
"${FF[@]}" -f lavfi -i "aevalsrc='0.10*(sin(2*PI*(220*(1+0.2*gte(mod(t,8),2)+0.12*gte(mod(t,8),4)-0.1*gte(mod(t,8),6)))*t)+0.6*sin(2*PI*330*t+0.3*sin(2*PI*0.25*t))+0.4*sin(2*PI*440*t))*(0.6+0.4*sin(2*PI*2*t)^2)|0.10*(sin(2*PI*(221*(1+0.2*gte(mod(t,8),2)+0.12*gte(mod(t,8),4)-0.1*gte(mod(t,8),6)))*t)+0.6*sin(2*PI*331*t)+0.4*sin(2*PI*441*t))*(0.6+0.4*cos(2*PI*2*t)^2)':s=48000:d=24" \
  -c:a pcm_s16le "${BX[@]}" "$POOL/music.wav"
"${FF[@]}" -f lavfi -i "anoisesrc=d=20:c=brown:a=0.06:r=44100:seed=5" -c:a aac -b:a 64k "${BX[@]}" "$POOL/room.m4a"

# 7. voiceover (espeak-ng, deterministic synthesis) + matching SRT captions
VO_LINES=(
  "This is native footage, decoded straight from the file."
  "The title above it is H T M L, rendered by Chromium."
  "The spinning logo comes from an external renderer."
  "Captions, music and voice are mixed on one frame clock."
  "Change one caption, and only that moment is rendered again."
)
SRT="$POOL/captions.srt"; : > "$SRT"
t=0.5
for i in "${!VO_LINES[@]}"; do
  espeak-ng -v en-us -s 165 -p 45 -w "$POOL/vo/line-$i.wav" "${VO_LINES[$i]}"
  d=$(ffprobe -v error -show_entries format=duration -of csv=p=0 "$POOL/vo/line-$i.wav")
  python3 - "$i" "$t" "$d" "${VO_LINES[$i]}" >> "$SRT" <<'PY'
import sys
i, t, d, text = int(sys.argv[1]), float(sys.argv[2]), float(sys.argv[3]), sys.argv[4]
ts = lambda s: "%02d:%02d:%02d,%03d" % (s // 3600, s % 3600 // 60, int(s % 60), round((s - int(s)) * 1000) % 1000)
print(f"{i+1}\n{ts(t)} --> {ts(t+d)}\n{text.replace('H T M L', 'HTML')}\n")
PY
  echo "$t" > "$POOL/vo/line-$i.start"
  t=$(python3 -c "print(round($t + $d + 0.55, 3))")
done
# one voiceover track: lines placed at their start times (silence between), mono 22.05 kHz as espeak writes it
inputs=(); filt=""; n=${#VO_LINES[@]}
for i in $(seq 0 $((n-1))); do inputs+=(-i "$POOL/vo/line-$i.wav"); s=$(cat "$POOL/vo/line-$i.start"); filt+="[$i:a]adelay=delays=$(python3 -c "print(round($s*22050))")S:all=1[d$i];"; done
for i in $(seq 0 $((n-1))); do filt+="[d$i]"; done
"${FF[@]}" "${inputs[@]}" -filter_complex "${filt}amix=inputs=$n:normalize=0:duration=longest" -ar 22050 -ac 1 -c:a pcm_s16le "${BX[@]}" "$POOL/voiceover.wav"

# 8. damaged and unsupported inputs (typed-error tests)
head -c 40000 "$POOL/cam-a.mp4" > "$POOL/bad/truncated.mp4"
printf 'not a media file\n' > "$POOL/bad/garbage.mp4"
: > "$POOL/bad/empty.mp4"
"${FF[@]}" -f lavfi -i "color=c=black:s=64x64:d=1" -f srt -i "$SRT" -map 1:0 -c:s mov_text "${BX[@]}" "$POOL/bad/subtitles-only.mp4"
# HDR as phones deliver it: HEVC Main10, PQ transfer, BT.2020, tagged in the bitstream VUI and the MP4 colr atom
"${FF[@]}" -f lavfi -i "testsrc2=s=640x360:r=30:d=1" -vf "format=yuv420p10le,setparams=color_primaries=bt2020:color_trc=smpte2084:colorspace=bt2020nc:range=tv" \
  -c:v libx265 -x265-params "log-level=error:colorprim=bt2020:transfer=smpte2084:colormatrix=bt2020nc:range=limited:pools=1:frame-threads=1" \
  -pix_fmt yuv420p10le -color_primaries bt2020 -color_trc smpte2084 -colorspace bt2020nc -color_range tv -tag:v hvc1 "${BX[@]}" "$POOL/bad/hdr-pq.mp4"
# mid-stream corruption: overwrite 20 KB in the middle of the file with zeros (container intact, packets broken)
cp "$POOL/cam-a.mp4" "$POOL/bad/midcorrupt.mp4"
python3 -c "import os;p='$POOL/bad/midcorrupt.mp4';f=open(p,'r+b');f.seek(os.path.getsize(p)//2);f.write(b'\0'*20000)"

# 9. external renderer sequence (cube, 24 fps, straight alpha) + a deliberately partial one
python3 "$REPO/scripts/gen-external-render.py" "$POOL/cube" --frames 48 --rate 24 --size 480
python3 "$REPO/scripts/gen-external-render.py" "$POOL/cube-partial" --frames 48 --rate 24 --size 480 --state partial
python3 "$REPO/scripts/gen-external-render.py" "$POOL/cube-8s" --frames 192 --rate 24 --size 420 --hue 225
python3 "$REPO/scripts/gen-external-render.py" "$POOL/cube-v1" --frames 24 --rate 24 --size 120 --v1
if [ -x "$MOSIO" ]; then
  "$MOSIO" media artifact "$POOL/cube/artifact.json" --seal >/dev/null
  "$MOSIO" media artifact "$POOL/cube-8s/artifact.json" --seal >/dev/null
  "$MOSIO" media artifact "$POOL/cube-v1/artifact.json" --seal >/dev/null && cp "$POOL/cube-v1/artifact.json" "$POOL/cube-v1/sealed-v2.json"
  python3 "$REPO/scripts/gen-external-render.py" "$POOL/cube-v1" --frames 24 --rate 24 --size 120 --v1  # restore the v1 manifest
  python3 - "$POOL/cube-v1" <<'PY'
import json, sys
d = sys.argv[1]; v2 = json.load(open(f"{d}/sealed-v2.json")); v1 = json.load(open(f"{d}/artifact.json"))
for f, g in zip(v1["output"]["files"], v2["output"]["files"]): f["blake3"] = g["blake3"]
json.dump(v1, open(f"{d}/artifact.json", "w"), indent=2)
PY
  rm -f "$POOL/cube-v1/sealed-v2.json"
  "$MOSIO" media artifact "$POOL/cube-partial/artifact.json" --seal >/dev/null || true
else
  echo "[gen-media] $MOSIO not built: artifacts not sealed" >&2
fi

# fonts for native captions (declared per project; never system fonts)
cp "$FONT" "$POOL/Inter-Bold.otf"

# copy into the fixture projects (git-ignored assets/ dirs)
place() { local proj="$1"; shift; for pair in "$@"; do local dst="${pair%%=*}" src="${pair#*=}";
  mkdir -p "$FX/$proj/$(dirname "$dst")"; rm -rf "${FX:?}/$proj/$dst"; cp -r "$POOL/$src" "$FX/$proj/$dst"; done; }
place nm-footage assets/cam-a.mp4=cam-a.mp4
place nm-footage-native assets/cam-a.mp4=cam-a.mp4
place nm-footage-chromium assets/cam-a.mp4=cam-a.mp4
place nm-mixed assets/photo.jpg=photo.jpg assets/cam-a.mp4=cam-a.mp4 assets/badge.png=badge.png
place nm-external assets/phone.mp4=phone.mp4 assets/cube=cube
place nm-audio assets/music.wav=music.wav assets/voiceover.wav=voiceover.wav assets/room.m4a=room.m4a assets/cam-a.mp4=cam-a.mp4 assets/photo.jpg=photo.jpg
place nm-sync assets/ntsc-2997.mp4=ntsc-2997.mp4
place direct-seek-media assets/dot.png=badge.png
place nm-speed assets/ntsc-2997.mp4=ntsc-2997.mp4
place nm-entropy assets/photo.jpg=photo.jpg
place nm-hybrid-demo assets/phone.mp4=phone.mp4 assets/cam-a.mp4=cam-a.mp4 assets/lowerthird.webm=lowerthird.webm \
  assets/cube=cube-8s assets/captions.srt=captions.srt assets/voiceover.wav=voiceover.wav assets/music.wav=music.wav \
  assets/fonts/Inter-Bold.otf=Inter-Bold.otf assets/badge.png=badge.png
place nm-overlay assets/phone.mp4=phone.mp4 assets/lowerthird.webm=lowerthird.webm assets/fonts/Inter-Bold.otf=Inter-Bold.otf
place word-captions-916 assets/phone.mp4=phone.mp4 assets/fonts/Inter-Bold.otf=Inter-Bold.otf

cd "$FX/media"
current="$(find assets -type f | LC_ALL=C sort | xargs sha256sum)"
if [ "${1:-}" = "--update-lock" ]; then
  { echo "# SHA-256 of generated native-media fixtures. Generator: scripts/gen-media-fixtures.sh"; echo "$current"; } > "$LOCK"
  echo "[gen-media] lock written: $(echo "$current" | wc -l) files"
elif [ -f "$LOCK" ]; then
  if diff <(grep -v '^#' "$LOCK") <(echo "$current") >/dev/null; then echo "[gen-media] OK: $(echo "$current" | wc -l) files match the lock"
  else echo "[gen-media] MISMATCH vs fixtures/media/assets.lock:" >&2; diff <(grep -v '^#' "$LOCK") <(echo "$current") >&2 || true; exit 1; fi
else
  echo "[gen-media] no lock yet; run with --update-lock" >&2; exit 1
fi
