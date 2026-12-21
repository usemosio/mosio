#!/usr/bin/env bash
# Native media acceptance (NM1-NM7). Run as root in the sandbox/container from the repo root:
#   scripts/nm-acceptance.sh            # everything; evidence in out/nm-acc/, summary in out/nm-acc/summary.json
# Every incremental output is compared with a clean render by the oracle (raw frames + PCM), and stream-copied
# frames are compared with an independent FFmpeg decode of the source.
set -uo pipefail
REPO="$(cd "$(dirname "$0")/.." && pwd)"; cd "$REPO"
OUT="$REPO/out/nm-acc"; rm -rf "$OUT"; mkdir -p "$OUT"
declare -A R; declare -A NOTE
log() { printf '[nm] %s\n' "$*" | tee -a "$OUT/run.log" >&2; }
U() { scripts/as-user.sh "cd $REPO && $1"; }
J() { python3 -c "import json,sys; d=json.load(open(sys.argv[1])); print(eval(sys.argv[2]))" "$@"; }
pass() { R[$1]=PASS; NOTE[$1]="$2"; log "$1 PASS $2"; }
fail() { R[$1]=FAIL; NOTE[$1]="$2"; log "$1 FAIL $2"; }
# NM_ONLY="NM-A3 NM-A13 …" runs only those criteria (NM-A1 build/tests and NM-A2 fixtures always run). NM-A5 reads
# NM-A6's render, so select both. Used to split the suite across 1 h sandboxes.
want() { [ -z "${NM_ONLY:-}" ] || [[ " $NM_ONLY " == *" $1 "* ]]; }
chk() { if [ "$2" = "True" ] || [ "$2" = "true" ]; then pass "$1" "$3"; else fail "$1" "$3"; fi; }

log "build + unit tests"
cargo build --release 2>&1 | tail -1
cargo test --release -p mosio 2>&1 | tee "$OUT/unit.log" | grep -E "test result" | tee -a "$OUT/run.log"
chk NM-A1 "$(grep -q FAILED "$OUT/unit.log" && echo False || echo True)" "$(grep -E 'test result' "$OUT/unit.log" | head -1)"

log "fixtures deterministic (regenerate, compare with the lock)"
scripts/gen-media-fixtures.sh > "$OUT/gen.log" 2>&1; chk NM-A2 "$(grep -q 'match the lock' "$OUT/gen.log" && echo True || echo False)" "$(tail -1 "$OUT/gen.log")"
find fixtures -path '*/.mosio' -prune -exec rm -rf {} + ; chown -R mosio "$REPO"
B=fixtures/media/assets

if want NM-A3; then
log "typed errors for damaged and unsupported media"
for f in truncated garbage empty subtitles-only; do U "mosio media probe $B/bad/$f.mp4" > "$OUT/err-$f.json"; done
U "mosio media probe $B/bad/hdr-pq.mp4" > "$OUT/probe-hdr.json"
U "mosio media verify $B/bad/midcorrupt.mp4" > "$OUT/err-midcorrupt.json"
U "mosio media verify $B/cam-a.mp4" > "$OUT/verify-cam-a.json"
U "mosio media still $B/bad/hdr-pq.mp4 --frame 0 -o /tmp/hdr.png" > "$OUT/err-hdr.json"
codes=$(for f in truncated garbage empty subtitles-only midcorrupt hdr; do J "$OUT/err-$f.json" 'd.get("code")'; done | tr '\n' ' ')
chk NM-A3 "$([ "$codes" = "E_MEDIA_CORRUPT E_MEDIA_CORRUPT E_MEDIA_CORRUPT E_MEDIA_NO_STREAMS E_MEDIA_CORRUPT E_MEDIA_HDR_UNSUPPORTED " ] && [ "$(J "$OUT/verify-cam-a.json" 'd["ok"]')" = True ] && echo True || echo False)" "codes: $codes; intact file verifies"

fi
if want NM-A4; then
log "frame-accurate seeks (every seek verified by pts and by hash against a sequential decode)"
ok=True; s=""
for f in cam-a.mp4 phone.mp4 ntsc-2997.mp4 lowerthird.webm; do
  U "mosio media bench $B/$f --seeks 40" > "$OUT/bench-$f.json"
  r=$(J "$OUT/bench-$f.json" 'str(d.get("ok"))+":"+str(len(d.get("random_seek",{}).get("mismatched_frames",[1])))+"mm,vfr="+str(d.get("vfr"))')
  s+="$f=$r "; [[ "$r" == True:0mm* ]] || ok=False
done
chk NM-A4 $ok "$s"
fi

render_pair() { # project name -> incremental (cold) + clean, oracle compare
  local p=$1 n=$2
  U "mosio render fixtures/$p -o out/nm-acc/$n.mp4" > "$OUT/$n.json" 2> "$OUT/$n.err"
  U "mosio render fixtures/$p --no-cache -o out/nm-acc/$n-clean.mp4" > "$OUT/$n-clean.json" 2>/dev/null
  U "mosio oracle compare out/nm-acc/$n.frames.json out/nm-acc/$n-clean.frames.json" > "$OUT/$n.cmp.json"
}

if want NM-A6; then
log "renders: incremental == clean on every fixture (portrait and landscape)"
ok=True; s=""
for p in nm-footage nm-overlay nm-mixed nm-external nm-audio; do
  render_pair $p $p
  e=$(J "$OUT/$p.cmp.json" 'd["equal"]'); w=$(J "$OUT/$p.json" 'round(d["profile"]["wall_ms"])'); s+="$p=$e(${w}ms) "
  [ "$e" = True ] || ok=False
done
chk NM-A6 $ok "$s"

fi
if want NM-A5; then
log "stream copy: eligible windows copied, decoded frames identical to an independent decode of the source"
python3 - "$OUT" > "$OUT/streamcopy-check.json" <<'PY'
import json, subprocess, hashlib, sys
out = sys.argv[1]
def dec(path, a, n):
    raw = subprocess.run(["ffmpeg", "-v", "error", "-i", path, "-map", "0:v:0", "-vf", f"select=between(n\\,{a}\\,{a+n-1})", "-fps_mode", "passthrough", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"], capture_output=True).stdout
    fs = 1920 * 1080 * 3
    return [hashlib.md5(raw[i:i + fs]).hexdigest() for i in range(0, len(raw), fs)]
r = json.load(open(f"{out}/nm-footage.json"))
copied = [w for w in r["windows"] if w["path"] == "stream_copy"]
res = []
for w in copied:
    s0 = w["stream_copy"]["source_frame"]; n = w["end"] - w["start"]
    res.append({"window": w["id"], "identical": dec(f"{out}/nm-footage.mp4", w["start"], n) == dec("fixtures/media/assets/cam-a.mp4", s0, n), "frames": n})
print(json.dumps({"windows_copied": len(copied), "composited": r["windows_composited"], "checks": res, "ok": len(copied) == 4 and all(x["identical"] for x in res)}))
PY
chk NM-A5 "$(J "$OUT/streamcopy-check.json" 'd["ok"]')" "$(J "$OUT/streamcopy-check.json" 'str(d["windows_copied"])+" windows copied, all identical: "+str(all(x["identical"] for x in d["checks"]))')"

fi
if want NM-A7; then
log "E2E demo: cold render, edits, partial invalidation, revisions, rollback (each verified against a clean render)"
# the E2E sequence edits the project, so it runs on a fresh copy (the committed fixture is never mutated)
rm -rf /tmp/nm-demo && cp -r fixtures/nm-hybrid-demo /tmp/nm-demo && rm -rf /tmp/nm-demo/.mosio && chown -R mosio /tmp/nm-demo
D=/tmp/nm-demo
step() { # name -> plan + render + clean + compare; prints composited count
  local n=$1
  U "mosio plan $D" > "$OUT/demo-$n.plan.json"
  U "mosio render $D -o out/nm-acc/demo-$n.mp4 -m $n --progress jsonl" > "$OUT/demo-$n.json" 2> "$OUT/demo-$n.progress.jsonl"
  U "mosio render $D --no-cache -o out/nm-acc/demo-$n-clean.mp4" > "$OUT/demo-$n-clean.json" 2>/dev/null
  U "mosio oracle compare out/nm-acc/demo-$n.frames.json out/nm-acc/demo-$n-clean.frames.json" > "$OUT/demo-$n.cmp.json"
}
step v1
V1PCM=$(J "$OUT/demo-v1.json" 'd["audio_pcm"]')
U "mosio media edit $D caption-text cc 4 'Edit one caption: only its windows render again.'" > "$OUT/demo-e1.edit.json"
step e1-caption
U "mosio media edit $D track music --gain-db -10" > "$OUT/demo-e2.edit.json"
step e2-music
U "mosio media edit $D trim cam-slow --tail 30" > "$OUT/demo-e3a.edit.json"
U "mosio media edit $D crop cam --left 120 --right 0" > "$OUT/demo-e3b.edit.json"
step e3-trim-crop
U "mosio media edit $D opacity lower 0.7" > "$OUT/demo-e4.edit.json"
step e4-opacity
U "mosio log $D" > "$OUT/demo-log.json"
V1REV=$(J "$OUT/demo-v1.json" 'd["revision"]')
U "mosio rollback $D $V1REV" > "$OUT/demo-rollback.json"
U "mosio plan $D" > "$OUT/demo-rb.plan.json"
U "mosio render $D -o out/nm-acc/demo-rb.mp4 -m rollback" > "$OUT/demo-rb.json" 2>/dev/null
U "mosio oracle compare out/nm-acc/demo-rb.frames.json out/nm-acc/demo-v1.frames.json" > "$OUT/demo-rb.cmp.json"
python3 - "$OUT" "$V1PCM" > "$OUT/demo-summary.json" <<'PY'
import json, sys
o, v1pcm = sys.argv[1], sys.argv[2]
L = lambda n: json.load(open(f"{o}/{n}"))
rows = {}
for n in ["v1", "e1-caption", "e2-music", "e3-trim-crop", "e4-opacity"]:
    r, c, cl = L(f"demo-{n}.json"), L(f"demo-{n}.cmp.json"), L(f"demo-{n}-clean.json")
    rows[n] = {"composited": r["windows_composited"], "reused": r["windows_reused"], "scene_runs": r["scene_runs_rendered"],
               "wall_ms": round(r["profile"]["wall_ms"]), "clean_wall_ms": round(cl["profile"]["wall_ms"]), "equal_to_clean": c["equal"],
               "pcm_changed_vs_v1": r["audio_pcm"] != v1pcm,
               "rerendered": [w["id"] + ": " + w["reason"] for w in r["windows"] if w["status"] == "miss"]}
rb, rbc = L("demo-rb.json"), L("demo-rb.cmp.json")
rows["rollback"] = {"composited": rb["windows_composited"], "reused": rb["windows_reused"], "equal_to_v1": rbc["equal"], "wall_ms": round(rb["profile"]["wall_ms"])}
exp = {"e1-caption": lambda r: 1 <= r["composited"] <= 3 and not r["pcm_changed_vs_v1"] and r["scene_runs"] == [],
       "e2-music": lambda r: r["composited"] == 0 and r["pcm_changed_vs_v1"],
       "e3-trim-crop": lambda r: 1 <= r["composited"] <= 7 and r["scene_runs"] == [],
       "e4-opacity": lambda r: 1 <= r["composited"] <= 3 and r["scene_runs"] == []}
ok = all(rows[k]["equal_to_clean"] for k in rows if k != "rollback") and all(f(rows[k]) for k, f in exp.items()) \
     and rows["rollback"]["composited"] == 0 and rows["rollback"]["equal_to_v1"]
print(json.dumps({"ok": ok, "steps": rows}, indent=1))
PY
chk NM-A7 "$(J "$OUT/demo-summary.json" 'd["ok"]')" "$(J "$OUT/demo-summary.json" '" ".join(k+":"+str(v["composited"])+"/"+str(v["composited"]+v["reused"]) for k,v in d["steps"].items())')"

fi
if want NM-A8; then
log "A/V sync: 5 min of 29.97 fps footage in a 30 fps project, flash frames vs beep onsets in the output"
U "mosio render fixtures/nm-sync -o out/nm-acc/sync.mp4" > "$OUT/sync.json" 2>/dev/null
python3 - "$OUT" > "$OUT/sync-drift.json" <<'PY'
import json, subprocess, struct, sys
o = sys.argv[1]; f = f"{o}/sync.mp4"
y = subprocess.run(["ffmpeg", "-v", "error", "-i", f, "-vf", "scale=32:18,format=gray", "-f", "rawvideo", "-"], capture_output=True).stdout
lum = [sum(y[i:i + 576]) / 576 for i in range(0, len(y), 576)]
flashes = [i for i in range(len(lum)) if lum[i] > 180 and (i == 0 or lum[i - 1] <= 180)]
a = subprocess.run(["ffmpeg", "-v", "error", "-i", f, "-map", "0:a", "-ac", "1", "-f", "s16le", "-ar", "48000", "-"], capture_output=True).stdout
s = struct.unpack(f"<{len(a)//2}h", a)
beeps, quiet = [], 10**9
for i, v in enumerate(s):
    if abs(v) > 6000:
        if quiet > 9600: beeps.append(i)
        quiet = 0
    else: quiet += 1
n = min(len(flashes), len(beeps))
drift = [beeps[k] / 48.0 - flashes[k] * 1000 / 30 for k in range(n)]
frame_ms = 1000 / 30
# least-squares slope of drift over time: accumulation would show as a slope; sample-and-hold quantisation shows as
# a bounded sawtooth within one output frame (the source runs at 29.97, the output at 30)
xs = [beeps[k] / 48000 / 60 for k in range(n)]
mx, my = sum(xs) / n, sum(drift) / n
slope = sum((x - mx) * (y - my) for x, y in zip(xs, drift)) / sum((x - mx) ** 2 for x in xs)
print(json.dumps({"frames": len(lum), "flashes": len(flashes), "beeps": len(beeps), "pairs": n, "drift_ms_first": drift[0], "drift_ms_last": drift[-1],
  "drift_ms_min": min(drift), "drift_ms_max": max(drift), "slope_ms_per_min": slope, "drift_ms_all": [round(d, 2) for d in drift],
  "ok": len(flashes) >= 299 and len(beeps) >= 299 and max(abs(d) for d in drift) <= frame_ms + 0.5 and abs(slope) * 5 <= frame_ms}))
PY
chk NM-A8 "$(J "$OUT/sync-drift.json" 'd["ok"]')" "$(J "$OUT/sync-drift.json" '"pairs="+str(d["pairs"])+" drift ms min/max "+str(round(d["drift_ms_min"],2))+"/"+str(round(d["drift_ms_max"],2))+" slope ms/min "+str(round(d["slope_ms_per_min"],3))')"

fi
if want NM-A9; then
log "external renderer contract"
U "mosio media artifact $B/cube/artifact.json" > "$OUT/art-ok.json"
U "mosio media artifact $B/cube-partial/artifact.json" > "$OUT/art-partial.json"
rm -rf /tmp/cube-tamper && cp -r $B/cube /tmp/cube-tamper && printf 'x' >> /tmp/cube-tamper/frames/00010.png && chmod -R o+rX /tmp/cube-tamper
U "mosio media artifact /tmp/cube-tamper/artifact.json" > "$OUT/art-tamper.json"
rm -rf /tmp/nm-ext-partial && cp -r fixtures/nm-external /tmp/nm-ext-partial && rm -rf /tmp/nm-ext-partial/assets/cube /tmp/nm-ext-partial/.mosio && cp -r $B/cube-partial /tmp/nm-ext-partial/assets/cube && chown -R mosio /tmp/nm-ext-partial
U "mosio render /tmp/nm-ext-partial -o /tmp/nm-ext-partial/out.mp4" > "$OUT/art-render-partial.json" 2>/dev/null
# the 3D renderer's Blender manifest layout (docs/3d/RENDER-ARTIFACTS.md), built from the sealed cube
rm -rf /tmp/nm-ext-blender && cp -r fixtures/nm-external /tmp/nm-ext-blender && rm -rf /tmp/nm-ext-blender/.mosio /tmp/nm-ext-blender/assets/cube
python3 - $B/cube /tmp/nm-ext-blender/assets/speaker <<'PY'
import json, os, shutil, sys
src, dst = sys.argv[1], sys.argv[2]
a = json.load(open(f"{src}/artifact.json")); os.makedirs(dst)
frames = []
for f in a["output"]["files"]:
    name = "%06d.png" % f["index"]; shutil.copy(f"{src}/{f['path']}", f"{dst}/{name}")
    frames.append({"index": f["index"], "pts": [f["index"], 24], "file": name, "blake3": f["blake3"], "bytes": os.path.getsize(f"{dst}/{name}"), "render_ms": 0})
m = {"schema": "mosio.render-artifact/1", "id": "speaker", "key": "c0ffee" * 10 + "abcd", "complete": True, "quality": "final",
     "renderer": {"kind": "blender", "version": "fixture", "engine": "BLENDER_EEVEE_NEXT", "device": "CPU", "gpu_backend": None, "samples": 1, "driver_blake3": "n/a", "sandbox": True},
     "revision": None, "timebase": [1, 24], "fps": 24, "frame_count": len(frames), "width": a["width"], "height": a["height"], "pixel_format": "rgba8",
     "alpha": "straight", "color": {"primaries": "bt709", "transfer": "srgb", "view_transform": "Standard", "display": "sRGB", "note": "fixture"},
     "frames": frames, "inputs": {}, "settings": {}, "files": {"scene_snapshot": None, "glb_proxy": None}}
json.dump(m, open(f"{dst}/manifest.json", "w"), indent=1)
PY
sed -i 's#assets/cube/artifact.json#assets/speaker/manifest.json#g' /tmp/nm-ext-blender/mosio.json && chown -R mosio /tmp/nm-ext-blender
U "mosio media artifact /tmp/nm-ext-blender/assets/speaker/manifest.json" > "$OUT/art-blender.json"
U "mosio render /tmp/nm-ext-blender -o /tmp/nm-ext-blender/out.mp4" > "$OUT/art-render-blender.json" 2>/dev/null
python3 -c "import json;p='/tmp/nm-ext-blender/assets/speaker/manifest.json';m=json.load(open(p));m['frames'][3]['blake3']='0'*64;json.dump(m,open(p,'w'))"
U "mosio media artifact /tmp/nm-ext-blender/assets/speaker/manifest.json" > "$OUT/art-blender-tamper.json"
chk NM-A9 "$([ "$(J "$OUT/art-ok.json" 'd["ok"]')" = True ] && [ "$(J "$OUT/art-blender.json" 'd["ok"]')" = True ] && [ "$(J "$OUT/art-render-blender.json" 'd["ok"]')" = True ] && [ "$(J "$OUT/art-blender-tamper.json" 'd["errors"][0]["code"]')" = E_ARTIFACT_HASH ] && [ "$(J "$OUT/art-partial.json" 'd["errors"][0]["code"]')" = E_ARTIFACT_INCOMPLETE ] && [ "$(J "$OUT/art-tamper.json" 'd["errors"][0]["code"]')" = E_ARTIFACT_HASH ] && [ "$(J "$OUT/art-render-partial.json" 'd["code"]')" = E_ARTIFACT_INCOMPLETE ] && echo True || echo False)" \
  "valid=$(J "$OUT/art-ok.json" 'd["ok"]') partial=$(J "$OUT/art-partial.json" 'd["errors"][0]["code"]') tampered=$(J "$OUT/art-tamper.json" 'd["errors"][0]["code"]') render-with-partial=$(J "$OUT/art-render-partial.json" 'd["code"]') blender-layout=$(J "$OUT/art-blender.json" 'd["ok"]')/render=$(J "$OUT/art-render-blender.json" 'd["ok"]')/tamper=$(J "$OUT/art-blender-tamper.json" 'd["errors"][0]["code"]')"

fi
if want NM-A10; then
log "cancellation (SIGTERM mid-render) and recovery from the cache"
rm -rf /tmp/nm-cancel && cp -r fixtures/nm-hybrid-demo /tmp/nm-cancel && rm -rf /tmp/nm-cancel/.mosio && chown -R mosio /tmp/nm-cancel
runuser -u mosio -- env HOME=/home/mosio MOSIO_HOME="${MOSIO_HOME:-$REPO/.mosio-home}" MOSIO_LOCK="$REPO/toolchain.lock.json" "$REPO/target/release/mosio" render /tmp/nm-cancel -o /tmp/nm-cancel/out.mp4 --progress jsonl > "$OUT/cancel.json" 2> "$OUT/cancel.progress.jsonl" &
pid=$!
for _ in $(seq 1 600); do n=$(grep -c '"stage":"window"' "$OUT/cancel.progress.jsonl" 2>/dev/null || true); [ "${n:-0}" -ge 3 ] && break; sleep 0.2; done
mpid=$(pgrep -P $pid -f 'mosio render' || pgrep -f 'mosio render /tmp/nm-cancel' | head -1)
kill -TERM ${mpid:-$pid} 2>/dev/null; wait $pid; rc=$?
leftover=$(ls -a /tmp/nm-cancel | grep -c partial || true)
noout=$([ -f /tmp/nm-cancel/out.mp4 ] && echo False || echo True)
U "mosio render /tmp/nm-cancel -o /tmp/nm-cancel/out.mp4" > "$OUT/cancel-resume.json" 2>/dev/null
# its own clean reference (no cache), so the criterion does not depend on NM-A7 running in the same sandbox
rm -rf /tmp/nm-cancel-ref && cp -r fixtures/nm-hybrid-demo /tmp/nm-cancel-ref && rm -rf /tmp/nm-cancel-ref/.mosio && chown -R mosio /tmp/nm-cancel-ref
U "mosio render /tmp/nm-cancel-ref --no-cache -o /tmp/nm-cancel-ref/clean.mp4" > "$OUT/cancel-ref.json" 2>/dev/null
U "mosio oracle compare /tmp/nm-cancel/out.frames.json /tmp/nm-cancel-ref/clean.frames.json" > "$OUT/cancel-resume.cmp.json"
chk NM-A10 "$([ "$(J "$OUT/cancel.json" 'd.get("code")')" = E_CANCELLED ] && [ "$noout" = True ] && [ "$leftover" = 0 ] && [ "$(J "$OUT/cancel-resume.json" 'd["windows_reused"]>0')" = True ] && [ "$(J "$OUT/cancel-resume.cmp.json" 'd["equal"]')" = True ] && echo True || echo False)" \
  "exit=$rc code=$(J "$OUT/cancel.json" 'd.get("code")') no_output=$noout partial_files=$leftover resumed_reused=$(J "$OUT/cancel-resume.json" 'd["windows_reused"]') resumed_equal_clean=$(J "$OUT/cancel-resume.cmp.json" 'd["equal"]')"

fi
if want NM-A11; then
log "audio routes: solo(vo) == mute(music)+mute(fx)"
rm -rf /tmp/nm-mix && cp -r fixtures/nm-audio /tmp/nm-mix && chown -R mosio /tmp/nm-mix
U "mosio media mix /tmp/nm-mix -o /tmp/nm-mix/base.wav" > "$OUT/mix-base.json"
U "mosio media edit /tmp/nm-mix track vo --solo true" > /dev/null; U "mosio media mix /tmp/nm-mix -o /tmp/nm-mix/solo.wav" > "$OUT/mix-solo.json"
U "mosio media edit /tmp/nm-mix track vo --solo false" > /dev/null; U "mosio media edit /tmp/nm-mix track music --mute true" > /dev/null; U "mosio media edit /tmp/nm-mix track fx --mute true" > /dev/null
U "mosio media mix /tmp/nm-mix -o /tmp/nm-mix/mute.wav" > "$OUT/mix-mute.json"
chk NM-A11 "$([ "$(J "$OUT/mix-solo.json" 'd["pcm_blake3"]')" = "$(J "$OUT/mix-mute.json" 'd["pcm_blake3"]')" ] && [ "$(J "$OUT/mix-solo.json" 'd["pcm_blake3"]')" != "$(J "$OUT/mix-base.json" 'd["pcm_blake3"]')" ] && echo True || echo False)" \
  "crossfades=$(J "$OUT/mix-base.json" 'd["mix"]["crossfades"]')"

fi
if want NM-A12; then
log "filmstrip, waveform, proxy"
U "mosio media filmstrip $B/phone.mp4 --count 8 --height 120 -o out/nm-acc/filmstrip-phone.jpg" > "$OUT/filmstrip.json"
U "mosio media waveform $B/voiceover.wav --samples-per-pixel 480 -o out/nm-acc/vo.peaks.json" > "$OUT/waveform.json"
U "mosio media proxy $B/cam-a.mp4 --height 540 -o out/nm-acc/cam-a.proxy.mp4" > "$OUT/proxy.json"
U "mosio media probe out/nm-acc/cam-a.proxy.mp4 --index" > "$OUT/proxy-probe.json"
U "mosio media probe $B/cam-a.mp4 --index" > "$OUT/cam-a-probe.json"
python3 - "$OUT" > "$OUT/aux-check.json" <<'PY'
import json, sys
o = sys.argv[1]; L = lambda n: json.load(open(f"{o}/{n}"))
f, w, pp, sp = L("filmstrip.json"), L("waveform.json"), L("proxy-probe.json"), L("cam-a-probe.json")
t = lambda d: [(p - d["index"]["pts"][0]) * d["index"]["time_base"]["num"] / d["index"]["time_base"]["den"] for p in d["index"]["pts"]]
print(json.dumps({"filmstrip_tiles": len(f["tiles"]), "waveform_length": w["length"], "proxy_frames": len(pp["index"]["pts"]), "source_frames": len(sp["index"]["pts"]),
  "proxy_times_equal_source": [round(x, 6) for x in t(pp)] == [round(x, 6) for x in t(sp)],
  "ok": len(f["tiles"]) == 8 and w["length"] > 1000 and t(pp) and [round(x, 6) for x in t(pp)] == [round(x, 6) for x in t(sp)]}))
PY
chk NM-A12 "$(J "$OUT/aux-check.json" 'd["ok"]')" "$(cat "$OUT/aux-check.json")"

fi
if want NM-A13; then
log "NM-A13: clips with audio at 1/2 and 1/4 speed render; beeps land every 2 s and 4 s"
U "mosio render fixtures/nm-speed -o out/nm-acc/speed.mp4" > "$OUT/speed.json" 2>/dev/null
python3 - "$OUT" > "$OUT/speed-check.json" <<'PY'
import json, struct, subprocess, sys
o = sys.argv[1]; r = json.load(open(f"{o}/speed.json"))
if not r.get("ok"):
    print(json.dumps({"ok": False, "render": r})); sys.exit()
a = subprocess.run(["ffmpeg", "-v", "error", "-i", f"{o}/../nm-acc/speed.mp4" if False else "out/nm-acc/speed.mp4", "-map", "0:a", "-ac", "1", "-f", "s16le", "-ar", "48000", "-"], capture_output=True).stdout
s = struct.unpack(f"<{len(a)//2}h", a)
beeps, quiet = [], 10**9
for i, v in enumerate(s):
    if abs(v) > 6000:
        if quiet > 24000: beeps.append(i)
        quiet = 0
    else: quiet += 1
# half: source beep k (k=1..) at source k s -> output (k-1)*2 s from frame 0; quarter from frame 240: source 10+k -> 8 + 4k s
def onsets(pcm):
    s = struct.unpack(f"<{len(pcm)//2}h", pcm); out, quiet = [], 10**9
    for i, v in enumerate(s):
        if abs(v) > 6000:
            if quiet > 24000: out.append(i)
            quiet = 0
        else: quiet += 1
    return out
# ideal: half: source beep k (k=1..) at source k s -> output (k-1)*2 s from frame 0; quarter from frame 240: source 10+k -> 8 + 4k s
exp = [round(2 * k * 48000) for k in range(4)] + [round((8 + 4 * k) * 48000) for k in range(4)]
# atempo reference: the same filter chain Mosio uses (decode from the file start, stretch, then take the samples from
# source_in/speed on), applied by plain FFmpeg. Output vs reference isolates Mosio's placement; reference vs ideal is
# the onset shift atempo (WSOLA) itself introduces.
def ref(chain, source_in, speed, clip_start_s, clip_len_s):
    # stretch, then the same AAC encode the export uses (aac 192k, encode.rs), then decode like the output
    m4a = f"/tmp/nm-a13-ref-{source_in}.m4a"
    subprocess.run(["ffmpeg", "-v", "error", "-y", "-threads", "1", "-i", "fixtures/media/assets/ntsc-2997.mp4", "-map", "0:a", "-af",
                    "aresample=48000:resampler=soxr:precision=28," + chain, "-ac", "2", "-c:a", "aac", "-b:a", "192k", m4a], check=True)
    pcm = subprocess.run(["ffmpeg", "-v", "error", "-i", m4a, "-ac", "1", "-f", "s16le", "-ar", "48000", "-"], capture_output=True).stdout
    skip = round(source_in / speed * 48000)
    # interior beats only: a beat at a clip edge is cut by the edge in the output (its onset becomes the edge), so
    # it cannot be compared with the uncut reference; edge beats are still bounded against the ideal beat below
    lo, hi = skip + 24000, skip + round(clip_len_s * 48000) - 24000
    return [o - skip + round(clip_start_s * 48000) for o in onsets(pcm) if lo <= o < hi]
reference = ref("atempo=0.5", 1, 0.5, 0, 8) + ref("atempo=0.5,atempo=0.5", 10, 0.25, 8, 16)
def err_to(targets):
    return [min(abs(b - e) for b in beeps) / 48.0 for e in targets] if beeps else [1e9]
err, err_ref = err_to(exp), err_to(reference)
# atempo's own onset shift: each ideal beat vs the nearest reference onset (signed, negative = earlier)
atempo_shift = [(lambda r: round((r - e) / 48.0, 2) if abs(r - e) < 24000 else None)(min(reference, key=lambda r: abs(r - e))) for e in exp] if reference else []
# placement gate: within 1 ms of the reference (measured 0.02 ms); product bound vs the ideal beat, so a stretcher
# change shows up: <= 50 ms at 1/2x, <= 130 ms at 1/4x (atempo/WSOLA leads by 34-44 and 98-118 ms)
ideal_ok = max(err[:4]) <= 50.0 and max(err[4:]) <= 130.0
print(json.dumps({"ok": len(reference) == 6 and max(err_ref) <= 1.0 and ideal_ok, "reference_beats": len(reference), "ideal_bound_ok": ideal_ok, "beeps": len(beeps), "expected": len(exp),
  "max_onset_error_vs_atempo_reference_ms": round(max(err_ref), 2), "onset_errors_vs_reference_ms": [round(x, 2) for x in err_ref],
  "max_onset_error_vs_ideal_ms": round(max(err), 2), "onset_errors_vs_ideal_ms": [round(x, 2) for x in err],
  "atempo_reference_shift_ms": atempo_shift,
  "criterion": "placement: onsets within 1 ms of plain FFmpeg atempo + AAC applied to the same source; product bound vs the ideal beat: <= 50 ms at 1/2x, <= 130 ms at 1/4x"}))
PY
chk NM-A13 "$(J "$OUT/speed-check.json" 'd["ok"]')" "$(J "$OUT/speed-check.json" '"beeps="+str(d.get("beeps"))+" vs atempo reference max ms="+str(d.get("max_onset_error_vs_atempo_reference_ms"))+" vs ideal max ms="+str(d.get("max_onset_error_vs_ideal_ms"))+" atempo shift ms="+str(d.get("atempo_reference_shift_ms"))')"

fi
if want NM-A14; then
log "NM-A14 hardening: playlist-as-mp4 refused, corrupt AAC bounded, cancel at every stage, no survivors after SIGKILL"
mkdir -p /tmp/nm-evil && printf '#EXTM3U\n#EXTINF:1,\n%s\n#EXT-X-ENDLIST\n' "$REPO/$B/cam-a.mp4" > /tmp/nm-evil/evil.mp4 && chmod -R o+rX /tmp/nm-evil
U "mosio media probe /tmp/nm-evil/evil.mp4" > "$OUT/evil.json"
# positive control: an ffconcat list next to a real file, which FFmpeg itself opens as video
cp "$B/cam-a.mp4" /tmp/nm-evil/cam-a.mp4 && printf 'ffconcat version 1.0\nfile cam-a.mp4\n' > /tmp/nm-evil/evil2.mp4 && chmod -R o+rX /tmp/nm-evil
plain_cc=$(ffprobe -v error -show_entries stream=codec_type -of csv=p=0 /tmp/nm-evil/evil2.mp4 2>/dev/null | head -1)
U "mosio media probe /tmp/nm-evil/evil2.mp4" > "$OUT/evil2.json"
ffmpeg -v error -y -f lavfi -i sine=d=600 -c:a aac /tmp/nm-evil/a.m4a && ffmpeg -v error -y -i /tmp/nm-evil/a.m4a -c copy -bsf:a noise=amount=200 /tmp/nm-evil/bad.m4a; chmod -R o+rX /tmp/nm-evil
t0=$(date +%s); timeout 300 runuser -u mosio -- "$REPO/target/release/mosio" media waveform /tmp/nm-evil/bad.m4a > "$OUT/bad-aac.json" 2>/dev/null; brc=$?; bt=$(( $(date +%s) - t0 ))
stages=""; sok=True
for st in scene window audio mux; do
  rm -rf /tmp/nm-fault && cp -r fixtures/nm-overlay /tmp/nm-fault && rm -rf /tmp/nm-fault/.mosio && chown -R mosio /tmp/nm-fault
  runuser -u mosio -- env HOME=/home/mosio MOSIO_HOME="${MOSIO_HOME:-$REPO/.mosio-home}" MOSIO_LOCK="$REPO/toolchain.lock.json" MOSIO_FAULT="cancel@$st:1" "$REPO/target/release/mosio" render /tmp/nm-fault -o /tmp/nm-fault/out.mp4 > "$OUT/fault-$st.json" 2>/dev/null
  sleep 1
  code=$(J "$OUT/fault-$st.json" 'd.get("code")'); left=$(ls -a /tmp/nm-fault | grep -c "tmp" || true); surv=$(pgrep -u mosio -c ffmpeg || true); work=$(ls /tmp | grep -c "^mosio-work-" || true)
  stages+="$st:$code/out=$([ -f /tmp/nm-fault/out.mp4 ] && echo 1 || echo 0)/tmp=$left/ffmpeg=$surv/workdirs=$work "
  { [ "$code" = E_CANCELLED ] && [ ! -f /tmp/nm-fault/out.mp4 ] && [ "$left" = 0 ] && [ "$surv" = 0 ] && [ "$work" = 0 ]; } || sok=False
done
rm -rf /tmp/nm-kill && cp -r fixtures/nm-hybrid-demo /tmp/nm-kill && rm -rf /tmp/nm-kill/.mosio && chown -R mosio /tmp/nm-kill
runuser -u mosio -- env HOME=/home/mosio MOSIO_HOME="${MOSIO_HOME:-$REPO/.mosio-home}" MOSIO_LOCK="$REPO/toolchain.lock.json" "$REPO/target/release/mosio" render /tmp/nm-kill -o /tmp/nm-kill/out.mp4 --progress jsonl > /dev/null 2> "$OUT/kill.progress.jsonl" &
for _ in $(seq 1 900); do grep -q '"stage":"composite"' "$OUT/kill.progress.jsonl" 2>/dev/null && break; sleep 0.2; done
mp=$(pgrep -u mosio -f "mosio render /tmp/nm-kill" | head -1); kill -9 $mp 2>/dev/null; sleep 1
ksurv=$(( $(pgrep -u mosio -c ffmpeg || true) + $(pgrep -u mosio -c chrome-headless || true) ))
python3 - "$OUT" "$brc" "$bt" "$stages" "$sok" "$ksurv" "$plain_cc" > "$OUT/hardening.json" <<'PY'
import json, sys
o, brc, bt, stages, sok, ks, plain = sys.argv[1], int(sys.argv[2]), int(sys.argv[3]), sys.argv[4], sys.argv[5] == "True", int(sys.argv[6]), sys.argv[7]
evil = json.load(open(f"{o}/evil.json")); evil2 = json.load(open(f"{o}/evil2.json"))
try: bad = json.load(open(f"{o}/bad-aac.json"))
except Exception: bad = {}
print(json.dumps({"playlist_as_mp4": evil.get("code"), "ffconcat_plain_ffprobe": plain, "ffconcat_as_mp4": evil2.get("code"),
  "corrupt_aac": {"exit": brc, "seconds": bt, "code": bad.get("code"), "ok": bad.get("ok")},
  "cancel_stages": stages, "kill9_survivors": ks,
  "ok": evil.get("code") == "E_MEDIA_UNSUPPORTED" and plain == "video" and evil2.get("code") == "E_MEDIA_UNSUPPORTED"
        and brc != 124 and (bad.get("ok") is True or str(bad.get("code", "")).startswith("E_")) and sok and ks == 0}))
PY
chk NM-A14 "$(J "$OUT/hardening.json" 'd["ok"]')" "$(cat "$OUT/hardening.json" | cut -c1-400)"

fi
if want NM-A15; then
log "NM-A15 cache and edit correctness: nondeterministic HTML refused, undeclared font refused, cue text cannot split, 20 parallel edits"
rm -rf /tmp/nm-ent && cp -r fixtures/nm-entropy /tmp/nm-ent && rm -rf /tmp/nm-ent/.mosio && chown -R mosio /tmp/nm-ent
U "mosio render /tmp/nm-ent -o /tmp/nm-ent/out.mp4" > "$OUT/entropy.json" 2>/dev/null
diag=$(find /tmp/nm-ent/out.mp4.canary -name '*-diff.png' 2>/dev/null | wc -l)
entries=$(find /tmp/nm-ent/.mosio/cache/ac -name '*.json' 2>/dev/null | wc -l)
rm -rf /tmp/nm-font && cp -r fixtures/nm-hybrid-demo /tmp/nm-font && rm -rf /tmp/nm-font/.mosio && python3 -c "import json;p='/tmp/nm-font/mosio.json';m=json.load(open(p));m['captions'][0]['style']['font']='Comic Neue';json.dump(m,open(p,'w'))" && chown -R mosio /tmp/nm-font
U "mosio plan /tmp/nm-font" > "$OUT/font.json"
rm -rf /tmp/nm-cue && cp -r fixtures/nm-hybrid-demo /tmp/nm-cue && rm -rf /tmp/nm-cue/.mosio && chown -R mosio /tmp/nm-cue
before=$(sha256sum /tmp/nm-cue/assets/captions.srt | cut -c1-16)
runuser -u mosio -- "$REPO/target/release/mosio" media edit /tmp/nm-cue caption-text cc 1 "$(printf 'a\n\nb')" > "$OUT/cue.json"
after=$(sha256sum /tmp/nm-cue/assets/captions.srt | cut -c1-16)
for i in $(seq 1 20); do runuser -u mosio -- "$REPO/target/release/mosio" media edit /tmp/nm-cue opacity lower "0.$((50 + i))" > "$OUT/par-$i.json" & done; wait
pok=$(for i in $(seq 1 20); do J "$OUT/par-$i.json" 'd.get("ok")'; done | grep -c True)
nrev=$(runuser -u mosio -- "$REPO/target/release/mosio" log /tmp/nm-cue | python3 -c "import json,sys; print(len(json.load(sys.stdin)['revisions']))")
jvalid=$(python3 -c "import json; json.load(open('/tmp/nm-cue/mosio.json')); print(True)" 2>/dev/null || echo False)
python3 - "$OUT" "$entries" "$before" "$after" "$pok" "$nrev" "$jvalid" "$diag" > "$OUT/correctness.json" <<'PY'
import json, sys
o, entries, before, after, pok, nrev, jv, diag = sys.argv[1], int(sys.argv[2]), sys.argv[3], sys.argv[4], int(sys.argv[5]), int(sys.argv[6]), sys.argv[7] == "True", int(sys.argv[8])
ent, font, cue = (json.load(open(f"{o}/{n}.json")) for n in ("entropy", "font", "cue"))
r = {"entropy": ent.get("code"), "scene_cache_entries": entries, "undeclared_font": font.get("code"), "cue_text": cue.get("code"), "srt_unchanged": before == after,
     "parallel_edits_ok": pok, "revisions": nrev, "mosio_json_valid": jv,
     "exact_message": "pixels differ" in json.dumps(ent) and "exact comparison" in json.dumps(ent), "diag_images": diag}
r["ok"] = r["entropy"] == "E_NONDETERMINISTIC" and r["exact_message"] and diag >= 1 and str(r["scene_cache_entries"]) == "0" and r["undeclared_font"] == "E_CAPTION_FONT" and r["cue_text"] == "E_CAPTION_TEXT" and r["srt_unchanged"] and pok == 20 and jv and nrev >= 20
print(json.dumps(r))
PY
chk NM-A15 "$(J "$OUT/correctness.json" 'd["ok"]')" "$(cat "$OUT/correctness.json")"

fi
if want NM-A16; then
log "NM-A16 render-artifact/2: v1 layouts load with W_ARTIFACT_V1, upgrade, hash on read after the plan, symlink and path refusals, proxy refused"
U "mosio media artifact $B/cube-v1/artifact.json" > "$OUT/v1-nm.json"
rm -rf /tmp/nm-up && cp -r $B/cube-v1 /tmp/nm-up && chown -R mosio /tmp/nm-up && U "mosio media artifact /tmp/nm-up/artifact.json --upgrade" > "$OUT/v1-upgrade.json"
rm -rf /tmp/nm-toctou && cp -r fixtures/nm-external /tmp/nm-toctou && rm -rf /tmp/nm-toctou/.mosio && chown -R mosio /tmp/nm-toctou
U "mosio plan /tmp/nm-toctou" > /dev/null
python3 -c "
import struct,zlib
p='/tmp/nm-toctou/assets/cube/frames/00012.png'; d=bytearray(open(p,'rb').read()); d[-20]^=0xff; open(p,'wb').write(bytes(d))"
U "mosio render /tmp/nm-toctou -o /tmp/nm-toctou/out.mp4" > "$OUT/toctou.json" 2>/dev/null
rm -rf /tmp/nm-sym && cp -r $B/cube /tmp/nm-sym && rm /tmp/nm-sym/frames/00003.png && ln -s /etc/hostname /tmp/nm-sym/frames/00003.png && chown -R mosio /tmp/nm-sym
U "mosio media artifact /tmp/nm-sym/artifact.json" > "$OUT/symlink.json"
rm -rf /tmp/nm-trav && cp -r $B/cube /tmp/nm-trav && python3 -c "import json;p='/tmp/nm-trav/artifact.json';m=json.load(open(p));m['output']['files'][0]['path']='../x.png';json.dump(m,open(p,'w'))" && chown -R mosio /tmp/nm-trav
U "mosio media artifact /tmp/nm-trav/artifact.json" > "$OUT/traversal.json"
rm -rf /tmp/nm-proxy && cp -r $B/cube /tmp/nm-proxy && python3 -c "import json;p='/tmp/nm-proxy/artifact.json';m=json.load(open(p));m['quality']='proxy';json.dump(m,open(p,'w'))" && chown -R mosio /tmp/nm-proxy
U "mosio media artifact /tmp/nm-proxy/artifact.json" > "$OUT/proxyq.json"
python3 - "$OUT" > "$OUT/artifact-v2.json" <<'PY'
import json, sys
o = sys.argv[1]; L = lambda n: json.load(open(f"{o}/{n}.json"))
codes = lambda d: [e["code"] for e in d.get("errors", [])]
v1, up, tt, sy, tr, pq = L("v1-nm"), L("v1-upgrade"), L("toctou"), L("symlink"), L("traversal"), L("proxyq")
r = {"v1_nm_layout": v1.get("layout"), "v1_ok": v1.get("ok"), "v1_warning": [w["code"] for w in v1.get("warnings", [])], "upgrade": [up.get("ok"), up.get("layout")],
     "changed_after_plan": tt.get("code"), "symlink": codes(sy), "traversal": codes(tr), "proxy": codes(pq)}
r["ok"] = (v1.get("layout") == "v1-nm" and v1.get("ok") and "W_ARTIFACT_V1" in r["v1_warning"] and up.get("ok") and up.get("layout") == "v2"
           and tt.get("code") == "E_ARTIFACT_HASH" and "E_ARTIFACT_PATH" in codes(sy) and "E_PATH" in codes(tr) and "E_ARTIFACT_PROXY" in codes(pq))
print(json.dumps(r))
PY
chk NM-A16 "$(J "$OUT/artifact-v2.json" 'd["ok"]')" "$(cat "$OUT/artifact-v2.json")"
fi

if want NM-A17; then
log "NM-A17 verification adversarial checks: --seal/--upgrade through planted links, DASH manifest as captions, zero denominators, ffconcat"
scripts/nm-adversarial.sh "$REPO/target/release/mosio" > "$OUT/adversarial.log" 2>&1; cp out/nm-adv/adversarial.json "$OUT/adversarial.json" 2>/dev/null
chk NM-A17 "$(J "$OUT/adversarial.json" 'd["ok"]')" "$(cat "$OUT/adversarial.json" | tr -d '\n' | cut -c1-500)"
fi

python3 - "$OUT" <<PY
import json
r = {$(for k in "${!R[@]}"; do printf '"%s": {"result": "%s", "note": %s},' "$k" "${R[$k]}" "$(printf '%s' "${NOTE[$k]}" | python3 -c 'import json,sys; print(json.dumps(sys.stdin.read()))')"; done)}
s = {"criteria": dict(sorted(r.items())), "passed": sum(v["result"] == "PASS" for v in r.values()), "total": len(r)}
json.dump(s, open("$OUT/summary.json", "w"), indent=1)
print(f"[nm] {s['passed']}/{s['total']} criteria pass")
PY
