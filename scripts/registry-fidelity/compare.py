#!/usr/bin/env python3
# Compare original vs Mosio renders. Usage: compare.py SAMPLE OUT_ORIG OUT_MOSIO RES_DIR
import json, os, re, subprocess, sys
S, OO, OM, R = sys.argv[1:5]
os.makedirs(R + "/sbs", exist_ok=True); os.makedirs(R + "/cells", exist_ok=True)
sample = json.load(open(S + "/sample.json"))["items"]
orig = json.load(open(OO + "/orig.json"))
def run(cmd, **k): return subprocess.run(cmd, capture_output=True, **k)
def ssim_psnr(a, b):
    p = run(["ffmpeg", "-hide_banner", "-i", a, "-i", b, "-lavfi", "[0:v][1:v]scale2ref=flags=bicubic[a][b];[a]split[a1][a2];[b]split[b1][b2];[a1][b1]ssim;[a2][b2]psnr", "-f", "null", "-"], text=True)
    s = re.search(r"SSIM.*All:([\d.]+)", p.stderr); q = re.search(r"PSNR.*average:([\d.inf]+)", p.stderr)
    return (float(s.group(1)) if s else None, (999.0 if q and q.group(1) == "inf" else float(q.group(1))) if q else None)
def mean_rgb(a):
    p = run(["ffmpeg", "-v", "error", "-i", a, "-vf", "scale=1:1:flags=area", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"])
    return list(p.stdout[:3]) if len(p.stdout) >= 3 else None
def sig(cmd):
    p = run(cmd); d = p.stdout; n = 24 * 42
    return [d[i:i + n] for i in range(0, len(d) - n + 1, n)]
def onset(frames, thr=6):
    if not frames: return None, None
    f0 = frames[0]; first = last = None
    for i, f in enumerate(frames):
        dmax = max(abs(a - b) for a, b in zip(f, f0))
        if dmax > thr and first is None: first = i
    for i in range(len(frames) - 1, 0, -1):
        if max(abs(a - b) for a, b in zip(frames[i], frames[i - 1])) > thr: last = i; break
    return first, last
def probe(a):
    p = run(["ffprobe", "-v", "error", "-show_entries", "stream=width,height,duration,r_frame_rate", "-of", "json", a], text=True)
    try: return json.loads(p.stdout)["streams"][0]
    except Exception: return {}
rows = []
for it in sample:
    id = it["id"]; o = orig.get(id, {}); mp = f"{OM}/{id}.mp4"
    add = {}
    try: add = json.load(open(f"{OM}/{id}.add.json"))
    except Exception: pass
    row = dict(id=id, category=it["category"], geist=it["geist"], W=it["W"], H=it["H"], du=it["du"], webgl=it["webgl"], vars=list(it["vars"]),
               orig_ok=o.get("ok"), orig_errs=o.get("errs"), add_ok=add.get("ok"), add_err=add.get("error"), warnings=[w.split(":")[0] for w in add.get("warnings", [])],
               fonts_missing=add.get("fonts"), fonts_declared=add.get("fonts_declared"), mosio_frames=add.get("frames"), has_mp4=os.path.exists(mp))
    pr = probe(mp) if row["has_mp4"] else {}
    row["mosio_dur"] = float(pr["duration"]) if pr.get("duration") else None; row["mosio_size"] = [pr.get("width"), pr.get("height")]
    sc = []
    for f in (o.get("marks") or []):
        a = f"{OO}/{id}/t{f}.png"; b = f"{OM}/{id}.png/{id}-{f:05d}.png"
        if os.path.exists(a) and os.path.exists(b):
            s, q = ssim_psnr(a, b); sc.append(dict(f=f, ssim=s, psnr=q, rgb_o=mean_rgb(a), rgb_m=mean_rgb(b)))
    row["frames"] = sc
    ss = [x["ssim"] for x in sc if x["ssim"] is not None]
    row["ssim_min"] = min(ss) if ss else None; row["ssim_mean"] = sum(ss) / len(ss) if ss else None
    # motion timing at 10 fps
    if row["has_mp4"] and os.path.isdir(f"{OO}/{id}"):
        so = sig(["ffmpeg", "-v", "error", "-framerate", "10", "-i", f"{OO}/{id}/f%05d.jpg", "-vf", "scale=24:42,format=gray", "-f", "rawvideo", "-"])
        sm = sig(["ffmpeg", "-v", "error", "-i", mp, "-vf", "fps=10,scale=24:42,format=gray", "-f", "rawvideo", "-"])
        row["onset_o"], row["last_o"] = [x / 10 if x is not None else None for x in onset(so)]
        row["onset_m"], row["last_m"] = [x / 10 if x is not None else None for x in onset(sm)]
        # side-by-side: original | Mosio, 10 fps, 640 high
        p = run(["ffmpeg", "-y", "-v", "error", "-framerate", "10", "-i", f"{OO}/{id}/f%05d.jpg", "-i", mp, "-filter_complex",
                 "[0:v]scale=-2:640,setsar=1[a];[1:v]fps=10,scale=-2:640,setsar=1[b];[a][b]hstack=shortest=1,format=yuv420p", "-c:v", "libx264", "-crf", "26", "-preset", "veryfast", "-movflags", "+faststart", f"{R}/sbs/{id}.mp4"], text=True)
        row["sbs"] = os.path.exists(f"{R}/sbs/{id}.mp4")
    # contact cell: orig above mosio at the middle mark
    if sc:
        mid = sc[len(sc) // 2]["f"]
        run(["ffmpeg", "-y", "-v", "error", "-i", f"{OO}/{id}/t{mid}.png", "-i", f"{OM}/{id}.png/{id}-{mid:05d}.png", "-filter_complex",
             "[0:v]scale=216:384[a];[1:v]scale=216:384[b];[a][b]vstack,drawbox=x=0:y=0:w=216:h=768:color=gray@0.6:t=1", f"{R}/cells/{id}.png"])
    rows.append(row); print(id, row["ssim_min"], row["ssim_mean"], flush=True)
json.dump(rows, open(R + "/results.json", "w"), indent=1)
