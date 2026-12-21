#!/usr/bin/env bash
# Native media benchmarks (NM7). Run as root in the sandbox after scripts/nm-acceptance.sh (fixtures generated).
# Evidence: out/nm-bench/*.json, summary out/nm-bench/summary.json. Timed runs take /work/BENCH_LOCK.
#   RUNS=3 scripts/nm-bench.sh
set -uo pipefail
REPO="$(cd "$(dirname "$0")/.." && pwd)"; cd "$REPO"
OUT="$REPO/out/nm-bench"; rm -rf "$OUT"; mkdir -p "$OUT"; chown mosio "$OUT"
RUNS="${RUNS:-3}"
B=fixtures/media/assets
log() { printf '[bench] %s\n' "$*" | tee -a "$OUT/run.log" >&2; }
U() { scripts/as-user.sh "cd $REPO && $1"; }
# /usr/bin/time -v around a command run as the mosio user: wall, user+sys CPU of the whole tree, max RSS of one process
T() { local name=$1; shift; scripts/as-user.sh "cd $REPO && /usr/bin/time -v -o out/nm-bench/$name.time $1" > "$OUT/$name.json" 2> "$OUT/$name.err"; }

log "environment"
{ echo "{"; echo "\"cpu\": \"$(grep -m1 'model name' /proc/cpuinfo | cut -d: -f2 | xargs)\","; echo "\"vcpus\": $(nproc),";
  echo "\"mem_gib\": $(free -g | awk '/Mem:/{print $2}'),"; echo "\"os\": \"$(. /etc/os-release; echo $PRETTY_NAME)\", \"kernel\": \"$(uname -r)\",";
  echo "\"ffmpeg\": \"$(ffmpeg -version | head -1)\", \"rustc\": \"$(rustc --version)\", \"mosio_commit\": \"${MOSIO_COMMIT:-unknown}\"}"; } > "$OUT/env.json"

log "decode: CLI pipe (mosio media bench) vs in-process (ffmpeg-next experiment), same files, same seeds"
for f in cam-a.mp4 ntsc-2997.mp4 phone.mp4; do U "mosio media bench $B/$f --seeks 40 --seed 7" > "$OUT/decode-cli-$f.json"; done
U "mosio media bench $B/cam-a.mp4 --seeks 40 --seed 7 --width 960" > "$OUT/decode-cli-cam-a-960.json"
if [ "${SKIP_INPROC:-0}" != 1 ]; then
  apt-get install -y -qq --no-install-recommends libavcodec-dev libavformat-dev libavutil-dev libswscale-dev libavfilter-dev libavdevice-dev libswresample-dev clang libclang-dev pkg-config >/dev/null 2>&1
  dpkg -l libavcodec-dev | awk '/^ii/{print $2, $3}' > "$OUT/inproc-libs.txt"
  (cd bench/nm-inprocess-decode && cargo build --release 2>&1 | tail -1) | tee -a "$OUT/run.log"
  for f in cam-a.mp4 ntsc-2997.mp4 phone.mp4; do bench/nm-inprocess-decode/target/release/nm-inprocess-decode $B/$f 40 7 > "$OUT/decode-inproc-$f.json" 2>"$OUT/decode-inproc-$f.err"; done
fi

log "footage processing: Chromium <video> screenshots (Chromium path) vs native decode (no stream copy) vs native with stream copy"
for i in $(seq 1 $RUNS); do
  T chromium-$i "mosio render fixtures/nm-footage-chromium --no-cache --no-canary -o out/nm-bench/footage-chromium.mp4"
  T native-$i "env MOSIO_NO_STREAM_COPY=1 mosio render fixtures/nm-footage-native --no-cache -o out/nm-bench/footage-native.mp4"
  T native-copy-$i "mosio render fixtures/nm-footage-native --no-cache -o out/nm-bench/footage-native-copy.mp4"
done
# quality vs the source (independent FFmpeg reference): PSNR / SSIM of each output against the source's first 300 frames
for o in footage-chromium footage-native footage-native-copy; do
  ffmpeg -v error -i out/nm-bench/$o.mp4 -i $B/cam-a.mp4 -filter_complex "[1:v]trim=end_frame=300,setpts=PTS-STARTPTS[r];[0:v]setpts=PTS-STARTPTS[d];[d][r]psnr=stats_file=-" -f null - 2>/dev/null | awk -F'psnr_avg:' '{split($2,a," "); s+=a[1]; n++} END {printf "{\"psnr_avg_db\": %.3f, \"frames\": %d}\n", s/n, n}' > "$OUT/quality-$o.json"
  ffmpeg -v info -i out/nm-bench/$o.mp4 -i $B/cam-a.mp4 -filter_complex "[1:v]trim=end_frame=300,setpts=PTS-STARTPTS[r];[0:v]setpts=PTS-STARTPTS[d];[d][r]ssim" -f null - 2>&1 | grep -o 'All:[0-9.]*' | tail -1 > "$OUT/ssim-$o.txt"
done

log "composite stage: Mosio CPU compositor vs an FFmpeg filter graph doing the same layer work (nm-mixed)"
for i in $(seq 1 $RUNS); do
  T mixed-$i "mosio render fixtures/nm-mixed --no-cache -o out/nm-bench/mixed.mp4"
  /usr/bin/time -v -o "$OUT/ffmpeg-mixed-$i.time" ffmpeg -v error -y -loop 1 -framerate 30 -i $B/photo.jpg -ss 2 -i $B/cam-a.mp4 -loop 1 -framerate 30 -i $B/badge.png -filter_complex \
    "[0:v]scale=1920:1440,crop=1920:1080,format=rgba[bg];[1:v]crop=1440:1080:240:0,scale=792:594,format=rgba,rotate=-4*PI/180:c=none:ow=rotw(iw):oh=roth(ih)[pip];[2:v]scale=400:400,format=rgba,rotate=12*PI/180:c=none:ow=rotw(iw):oh=roth(ih),colorchannelmixer=aa=0.85[b];[bg][pip]overlay=(W-w)/2-420:(H-h)/2+40:enable='between(n,15,164)'[t];[t][b]overlay=(W-w)/2+560:(H-h)/2-200:enable='gte(n,30)',format=yuv420p" \
    -frames:v 180 -c:v libx264 -preset medium -crf 18 -g 60 -threads 2 out/nm-bench/mixed-ffmpeg.mp4 2> "$OUT/ffmpeg-mixed-$i.err"
done

log "cold export of every fixture (render-to-duration, CPU utilisation, peak memory)"
for p in nm-footage nm-overlay nm-external nm-audio nm-hybrid-demo nm-sync; do
  n=$([ "$p" = nm-sync ] && echo 1 || echo $RUNS)
  for i in $(seq 1 $n); do T cold-$p-$i "mosio render fixtures/$p --no-cache -o out/nm-bench/$p.mp4"; done
done

log "revision render speed on the demo (warm cache): caption edit, music gain, rollback"
rm -rf /tmp/nm-rev && cp -r fixtures/nm-hybrid-demo /tmp/nm-rev && rm -rf /tmp/nm-rev/.mosio && chown -R mosio /tmp/nm-rev
T rev-v1 "mosio render /tmp/nm-rev -o /tmp/nm-rev/v1.mp4"
U "mosio media edit /tmp/nm-rev caption-text cc 2 'The 3D logo is rendered outside the browser.'" > /dev/null
T rev-caption "mosio render /tmp/nm-rev -o /tmp/nm-rev/v2.mp4"
U "mosio media edit /tmp/nm-rev gain voiceover 3" > /dev/null
T rev-audio "mosio render /tmp/nm-rev -o /tmp/nm-rev/v3.mp4"
U "mosio media edit /tmp/nm-rev transform cube --y -120 --scale 1.3" > /dev/null
T rev-transform "mosio render /tmp/nm-rev -o /tmp/nm-rev/v4.mp4"

python3 - "$OUT" "$RUNS" <<'PY'
import json, glob, os, re, statistics, sys
o, runs = sys.argv[1], int(sys.argv[2])
def tm(name):
    t = open(f"{o}/{name}.time").read()
    g = lambda k: re.search(k + r":\s*(.+)", t).group(1).strip()
    e = g("Elapsed \\(wall clock\\) time \\(h:mm:ss or m:ss\\)").split(":")
    wall = float(e[-1]) + 60 * float(e[-2]) + (3600 * float(e[-3]) if len(e) > 2 else 0)
    cpu = float(g("User time \\(seconds\\)")) + float(g("System time \\(seconds\\)"))
    return {"wall_s": wall, "cpu_s": cpu, "cpu_util": cpu / wall if wall else 0, "max_rss_single_process_mb": int(g("Maximum resident set size \\(kbytes\\)")) / 1024}
def rj(name):
    try: return json.load(open(f"{o}/{name}.json"))
    except Exception: return {}
def med(prefix, n):
    xs = [tm(f"{prefix}-{i}") for i in range(1, n + 1) if os.path.exists(f"{o}/{prefix}-{i}.time")]
    if not xs: return None
    m = {k: statistics.median(x[k] for x in xs) for k in xs[0]}
    m["runs"] = len(xs); m["wall_s_all"] = [round(x["wall_s"], 2) for x in xs]
    r = rj(f"{prefix}-1"); prof = r.get("profile", {})
    m["mosio_peak_tree_rss_mb"] = prof.get("peak_rss_mb"); m["ok"] = r.get("ok"); m["frames"] = r.get("total_frames")
    return m
S = {"env": json.load(open(f"{o}/env.json")), "decode": {}, "footage": {}, "composite_stage": {}, "cold": {}, "revisions": {}}
for f in ["cam-a.mp4", "ntsc-2997.mp4", "phone.mp4"]:
    c, ip = rj(f"decode-cli-{f}"), rj(f"decode-inproc-{f}")
    S["decode"][f] = {"cli": {"first_frame_ms": c.get("first_frame_ms"), "sequential_fps": c.get("sequential", {}).get("fps"), "seek_p50_ms": c.get("random_seek", {}).get("p50_ms"),
                               "seek_p95_ms": c.get("random_seek", {}).get("p95_ms"), "mismatched": c.get("random_seek", {}).get("mismatched_frames"), "cpu_util": c.get("ffmpeg_children", {}).get("cpu_utilisation"),
                               "child_max_rss_mb": c.get("ffmpeg_children", {}).get("max_rss_mb")},
                       "in_process": {k: ip.get(k) for k in ["first_frame_ms", "sequential_fps", "seek_p50_ms", "seek_p95_ms", "mismatched_frames"]}}
c = rj("decode-cli-cam-a-960"); S["decode"]["cam-a.mp4@960"] = {"cli": {"sequential_fps": c.get("sequential", {}).get("fps"), "seek_p50_ms": c.get("random_seek", {}).get("p50_ms")}}
for k in ["chromium", "native", "native-copy"]:
    m = med(k, runs); q = rj(f"quality-footage-{'chromium' if k=='chromium' else k.replace('native','footage-native').replace('footage-native','native')}") if False else None
    S["footage"][k] = m
for k, f in [("chromium", "footage-chromium"), ("native", "footage-native"), ("native-copy", "footage-native-copy")]:
    q = json.load(open(f"{o}/quality-{f}.json")); s = open(f"{o}/ssim-{f}.txt").read().strip()
    S["footage"][k]["psnr_vs_source_db"] = q["psnr_avg_db"]; S["footage"][k]["ssim_vs_source"] = s; S["footage"][k]["render_to_duration"] = S["footage"][k]["wall_s"] / 10.0
S["composite_stage"]["mosio"] = med("mixed", runs)
S["composite_stage"]["mosio"]["profile_composite_ms_per_frame"] = rj("mixed-1").get("profile", {}).get("composite_ms", 0) / 180
xs = [tm(f"ffmpeg-mixed-{i}") for i in range(1, runs + 1)]
S["composite_stage"]["ffmpeg_filtergraph"] = {k: statistics.median(x[k] for x in xs) for k in xs[0]}
S["composite_stage"]["note"] = "Same layers (cover photo, cropped+rotated+scaled PiP, rotated badge at 0.85) and encoder settings; FFmpeg graph is single-pass, Mosio decodes per clip and composites premultiplied. Pixel output differs (different resamplers): compare speed, not bytes."
dur = {"nm-footage": 10, "nm-overlay": 8, "nm-external": 4, "nm-audio": 20, "nm-hybrid-demo": 22, "nm-sync": 299.7}
for p in dur:
    m = med(f"cold-{p}", 1 if p == "nm-sync" else runs)
    if m: m["render_to_duration"] = m["wall_s"] / dur[p]; S["cold"][p] = m
for k in ["rev-v1", "rev-caption", "rev-audio", "rev-transform"]:
    r = rj(k); t = tm(k)
    S["revisions"][k] = {"wall_s": t["wall_s"], "windows_composited": r.get("windows_composited"), "windows_reused": r.get("windows_reused"), "scene_runs": r.get("scene_runs_rendered"),
                         "rerendered": [w["id"] + ": " + w["reason"] for w in r.get("windows", []) if w["status"] == "miss"]}
json.dump(S, open(f"{o}/summary.json", "w"), indent=1)
print(json.dumps({k: (v if k != "env" else v["cpu"]) for k, v in S.items()}, indent=1)[:6000])
PY
