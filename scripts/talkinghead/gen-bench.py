#!/usr/bin/env python3
"""Talking-head benchmark project generator (nothing from the footage is committed).

Builds a 1080x1920 30 fps edit of a 16:9 talking-head clip: ~10 jump cuts on the pauses, 3 punch-in zooms,
word-by-word captions, and (variant `full`) a title card, a lower third, a glass panel with `backdrop-filter: blur`
and a text with `mix-blend-mode: screen`. The variant `captions` keeps the cuts, the zooms and the captions only.

  MOSIO_TH_SOURCE=/path/talking-head.mp4  MOSIO_TH_WORDS=/path/words.json \
    scripts/talkinghead/gen-bench.py --out ~/th-bench --variant full

Inputs
  --source / $MOSIO_TH_SOURCE   the footage (a copy goes into the project: the format wants declared assets inside it).
                                Without one, a synthetic clip is generated (moving subject, grain, speech-like bursts).
  --words  / $MOSIO_TH_WORDS    word timings, {"words":[{"text","start","end"}]} in source seconds (the shape of
                                `mosio media transcribe --json`). Without it the synthetic clip's own word list is used.
  --silences / $MOSIO_TH_SILENCES  `mosio media silences` JSON; when absent the script runs `$MOSIO media silences`.
  --font   / $MOSIO_TH_FONT     a font file for the overlays (default: $MOSIO_HOME/fonts/InterVariable.ttf).
Needs python3, ffmpeg/ffprobe on PATH (or $MOSIO_HOME/ffmpeg/bin) and, for silences, a mosio binary ($MOSIO).
"""
import argparse, json, os, shutil, subprocess, sys
from pathlib import Path

FPS, W, H = 30, 1080, 1920


def tool(name):
    home = os.environ.get("MOSIO_HOME", "")
    cand = Path(home) / "ffmpeg" / "bin" / name
    return str(cand) if cand.exists() else name


def synth(dst: Path):
    """A stand-in clip: a moving subject over a textured, noisy background, tone bursts as speech. Returns words."""
    words, t, filt, n = [], 0.6, [], 0
    lorem = "this is a synthetic stand in clip so the benchmark can run anywhere and still cut on real pauses".split()
    bursts = []
    while t < 58.0:
        d = 2.6 + (n % 4) * 0.7
        bursts.append((t, min(t + d, 59.0)))
        for i in range(int(d / 0.42)):
            words.append({"text": lorem[(len(words)) % len(lorem)], "start": round(t + i * 0.42, 2), "end": round(t + i * 0.42 + 0.36, 2)})
        t += d + 0.45 + (n % 3) * 0.15
        n += 1
    gate = "+".join(f"between(t,{a:.2f},{b:.2f})" for a, b in bursts)
    cmd = [tool("ffmpeg"), "-hide_banner", "-loglevel", "error", "-y",
           "-f", "lavfi", "-i", "testsrc2=s=1920x1080:r=30000/1001:d=61", "-f", "lavfi", "-i", "sine=f=180:d=61:r=48000",
           "-filter_complex",
           "[0:v]noise=alls=18:allf=t,gblur=sigma=1.2,format=yuv420p[v];"
           f"[1:a]volume='if({gate},0.5,0.0)':eval=frame,aformat=channel_layouts=stereo[a]",
           "-map", "[v]", "-map", "[a]", "-c:v", "libx264", "-preset", "medium", "-crf", "20", "-g", "60", "-pix_fmt", "yuv420p",
           "-color_primaries", "bt709", "-color_trc", "bt709", "-colorspace", "bt709", "-color_range", "tv", "-c:a", "aac", "-b:a", "128k", str(dst)]
    subprocess.run(cmd, check=True)
    return words


def pauses(source: Path, args):
    p = args.silences or os.environ.get("MOSIO_TH_SILENCES")
    if p:
        return json.load(open(p))["silences"]
    mosio = os.environ.get("MOSIO", "mosio")
    out = subprocess.run([mosio, "media", "silences", str(source), "--min-ms", "250"], check=True, capture_output=True, text=True).stdout
    return json.loads(out)["silences"]


def pick_cuts(sil, total, n=10):
    """The n longest pauses away from the ends, in time order. A cut keeps 0.10 s of each side of the pause."""
    cand = [s for s in sil if s["start_s"] > 2.0 and s["end_s"] < total - 2.0 and s["dur_s"] >= 0.25]
    cand = sorted(cand, key=lambda s: -s["dur_s"])[:n]
    return sorted(cand, key=lambda s: s["start_s"])


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", required=True)
    ap.add_argument("--variant", choices=["full", "captions"], default="full")
    ap.add_argument("--source", default=os.environ.get("MOSIO_TH_SOURCE"))
    ap.add_argument("--words", default=os.environ.get("MOSIO_TH_WORDS"))
    ap.add_argument("--silences")
    ap.add_argument("--font", default=os.environ.get("MOSIO_TH_FONT") or str(Path(os.environ.get("MOSIO_HOME", ".")) / "fonts" / "InterVariable.ttf"))
    ap.add_argument("--max-seconds", type=float, default=60.0)
    a = ap.parse_args()
    out = Path(a.out)
    (out / "assets" / "fonts").mkdir(parents=True, exist_ok=True)
    (out / "scenes").mkdir(exist_ok=True)
    dst = out / "assets" / "source.mp4"
    if a.source:
        shutil.copyfile(a.source, dst)
        words = json.load(open(a.words))["words"] if a.words else []
        ensure_words = bool(words)
    else:
        words, ensure_words = synth(dst), True
    if not ensure_words:
        sys.exit("--words (or $MOSIO_TH_WORDS) is required with real footage")
    shutil.copyfile(a.font, out / "assets" / "fonts" / "Overlay.ttf")
    total = float(subprocess.run([tool("ffprobe"), "-v", "error", "-show_entries", "format=duration", "-of", "csv=p=0", str(dst)], capture_output=True, text=True).stdout)

    # --- cuts: keep the speech, drop the pauses
    cuts = pick_cuts(pauses(dst, a), total)
    keep, t0 = [], 0.0
    for c in cuts:
        keep.append((t0, c["start_s"] + 0.10))
        t0 = c["end_s"] - 0.10
    keep.append((t0, total))
    clips, at = [], 0
    for i, (s, e) in enumerate(keep):
        frames = int(round((e - s) * FPS))
        if at + frames > a.max_seconds * FPS:
            frames = int(a.max_seconds * FPS) - at
        if frames < 6:
            break
        clips.append({"id": f"c{i+1:02d}", "src": "assets/source.mp4", "start": at, "frames": frames, "source_in": f"{s:.3f}", "fit": "cover", "_src": (s, e)})
        at += frames
    total_frames = at
    # --- three punch-in zooms (a push in over 9 frames, held to the end of the clip)
    zooms = [2, 5, 8]
    for zi in zooms:
        if zi < len(clips):
            c = clips[zi]
            f0 = min(c["frames"] // 3, 60)
            c["transform_keys"] = [{"frame": 0, "scale": 1.0}, {"frame": f0, "scale": 1.0}, {"frame": f0 + 9, "scale": 1.22, "ease": "in-out"}]

    def tl_frame(t):
        for c in clips:
            s, e = c["_src"]
            if s <= t < e:
                return c["start"] + int(round((t - s) * FPS)), c["start"] + c["frames"]
        return None, None

    # --- words on the timeline
    tw = []
    for w in words:
        txt = w["text"].strip()
        if not txt:
            continue
        f, end_clip = tl_frame(w["start"])
        if f is None or f >= total_frames:
            continue
        if tw and not (txt[0].isalnum() or txt[0] in "'\"$("):
            tw[-1]["text"] += txt
            tw[-1]["end"] = max(tw[-1]["end"], min(int(round(tl_frame(w["end"] - 0.001)[0] or f)), end_clip))
            continue
        e = tl_frame(max(w["end"] - 0.001, w["start"]))[0] or f + 6
        tw.append({"text": txt, "start": f, "end": max(f + 4, min(e + 1, end_clip))})
    for i, w in enumerate(tw[:-1]):
        w["end"] = min(w["end"], tw[i + 1]["start"]) if tw[i + 1]["start"] > w["start"] else w["end"]

    # --- scenes of 15 s
    n_scenes = max(1, -(-total_frames // 450))
    bounds = [(i * 450, min((i + 1) * 450, total_frames)) for i in range(n_scenes)]
    scenes = []
    for si, (fs, fe) in enumerate(bounds):
        ws = [{"t": (w["start"] - fs) / FPS, "e": (min(w["end"], fe) - fs) / FPS, "w": w["text"]} for w in tw if fs <= w["start"] < fe]
        pages, cur = [], []
        for w in ws:
            if cur and (len(cur) >= 3 or w["t"] - cur[-1]["e"] > 0.6 or cur[-1]["w"][-1] in ".!?"):
                pages.append(cur)
                cur = []
            cur.append(w)
        if cur:
            pages.append(cur)
        for pi, pg in enumerate(pages):
            pg_end = pages[pi + 1][0]["t"] if pi + 1 < len(pages) else pg[-1]["e"]
            for k, w in enumerate(pg):
                w["pe"] = pg_end if k == len(pg) - 1 else None
        html = scene_html(si, fs, fe, pages, a.variant, bounds)
        (out / "scenes" / f"s{si+1}.html").write_text(html)
        scenes.append({"id": f"s{si+1}", "src": f"scenes/s{si+1}.html", "frames": fe - fs})

    proj = {
        "mosio": 0, "name": f"th-bench-{a.variant}", "width": W, "height": H, "fps": FPS, "seed": 7, "background": "#000000",
        "libraries": ["gsap@3.15.1"],
        "assets": ["assets/source.mp4", "assets/fonts/Overlay.ttf"],
        "scenes": scenes, "html_layer": {"z": 0},
        "tracks": [{"id": "cam", "kind": "video", "z": -10, "clips": [{k: v for k, v in c.items() if k != "_src"} for c in clips]}],
    }
    (out / "mosio.json").write_text(json.dumps(proj, indent=2))
    print(json.dumps({"project": str(out), "variant": a.variant, "frames": total_frames, "seconds": total_frames / FPS, "clips": len(clips),
                      "cuts": len(clips) - 1, "zooms": [z for z in zooms if z < len(clips)], "words": len(tw), "scenes": len(scenes)}))


def scene_html(si, fs, fe, pages, variant, bounds):
    full = variant == "full"
    sec = lambda f: f / FPS
    extras_css, extras_html, extras_js = "", "", ""
    # absolute timeline seconds -> scene-local
    loc = lambda t: t - fs / FPS
    inside = lambda a, b: a >= fs / FPS and b <= fe / FPS
    if full and si == 0:
        extras_css += """
#scrim{position:absolute;left:0;top:0;width:1080px;height:760px;background:linear-gradient(#0a0a0fcc,#0a0a0f00);opacity:0}
#title{position:absolute;left:80px;top:230px;width:920px;opacity:0}
#kicker{display:inline-block;font-size:34px;letter-spacing:.18em;padding:12px 22px;border-radius:10px;background:#3361f5;color:#fff}
#headline{margin-top:26px;font-size:100px;line-height:1.02;font-weight:800;color:#fafafa;text-shadow:0 6px 24px rgba(0,0,0,.45)}
#headline span{display:inline-block;opacity:0}
#lower{position:absolute;left:0;top:1560px;width:700px;height:150px;border-radius:0 24px 24px 0;background:#3361f5;color:#fff;padding:26px 40px;opacity:0;box-shadow:0 10px 30px rgba(0,0,0,.35)}
#lower b{display:block;font-size:52px;font-weight:800}#lower i{display:block;font-style:normal;font-size:32px;opacity:.9;margin-top:6px}"""
        extras_html += """<div id="scrim"></div><div id="title"><div id="kicker">EBAY &rarr; AMAZON</div><div id="headline"><span>12,000</span> <span>products</span> <span>resold</span></div></div>
<div id="lower"><b>Seller story</b><i>eBay to Amazon flipping</i></div>"""
        extras_js += """
tl.to('#scrim',{opacity:1,duration:.5,ease:'none'},.2);
tl.to('#title',{opacity:1,duration:.01},.3);
tl.fromTo('#headline span',{opacity:0,y:70},{opacity:1,y:0,duration:.6,stagger:.16,ease:'power3.out'},.5);
tl.to('#title,#scrim',{opacity:0,y:-40,duration:.5,ease:'power2.in'},3.2);
tl.fromTo('#lower',{opacity:1,x:-720},{x:0,duration:.5,ease:'power3.out'},5.0);
tl.to('#lower',{x:-720,duration:.45,ease:'power2.in'},9.0);
tl.set('#lower',{opacity:0},9.5);"""
    if full and si == 1:
        extras_css += """
#blend{position:absolute;left:40px;top:640px;width:1000px;text-align:center;font-size:190px;line-height:.95;font-weight:800;color:#ff8a3d;mix-blend-mode:screen;opacity:0}"""
        extras_html += '<div id="blend">SIX<br>FIGURES</div>'
        extras_js += """
tl.fromTo('#blend',{opacity:0},{opacity:1,duration:.4,ease:'none'},2.0);
tl.to('#blend',{opacity:0,duration:.4,ease:'none'},8.0);"""
    if full and si == 2:
        extras_css += """
#glass{position:absolute;left:90px;top:420px;width:900px;height:360px;border-radius:44px;backdrop-filter:blur(26px);-webkit-backdrop-filter:blur(26px);
background:rgba(255,255,255,.12);border:2px solid rgba(255,255,255,.35);box-shadow:0 20px 60px rgba(0,0,0,.25);opacity:0;color:#fff;padding:56px 64px}
#glass b{display:block;font-size:150px;line-height:1;font-weight:800}#glass i{display:block;font-style:normal;font-size:46px;margin-top:14px;opacity:.95}"""
        extras_html += '<div id="glass"><b>12,000+</b><i>physical products resold</i></div>'
        extras_js += """
tl.fromTo('#glass',{opacity:0},{opacity:1,duration:.3,ease:'none'},3.0);
tl.to('#glass',{opacity:0,duration:.3,ease:'none'},11.0);"""
    cap_js = []
    for pi, pg in enumerate(pages):
        cap_js.append({"words": pg, "start": pg[0]["t"], "end": pg[-1]["pe"] if pg[-1]["pe"] is not None else pg[-1]["e"]})
    return f"""<!doctype html>
<html lang="en"><head><meta charset="utf-8">
<script src="/_lib/gsap@3.15.1/gsap.min.js"></script>
<style>
@font-face{{font-family:"Ov";font-weight:100 900;src:url("/assets/fonts/Overlay.ttf") format("truetype")}}
*{{margin:0;padding:0;box-sizing:border-box}}
html,body{{width:1080px;height:1920px;overflow:hidden;background:transparent;font-family:"Ov",sans-serif}}
#caps{{position:absolute;left:50px;top:1250px;width:980px;height:200px}}
.page{{position:absolute;left:0;top:0;width:980px;text-align:center;font-size:88px;line-height:1.1;font-weight:800;color:#fff;opacity:0;text-shadow:0 4px 14px rgba(0,0,0,.65)}}
.page span{{display:inline-block;margin:0 .14em}}
{extras_css}
</style></head><body>
{extras_html}
<div id="caps"></div>
<script>
const PAGES={json.dumps(cap_js)};
const tl=gsap.timeline({{paused:true}});
const caps=document.getElementById('caps');
PAGES.forEach((pg,pi)=>{{
  const d=document.createElement('div');d.className='page';
  const spans=pg.words.map(w=>{{const s=document.createElement('span');s.textContent=w.w;d.appendChild(s);return s}});
  caps.appendChild(d);
  tl.set(d,{{opacity:1}},pg.start);tl.set(d,{{opacity:0}},pg.end);
  pg.words.forEach((w,k)=>{{
    const s=spans[k];
    tl.set(s,{{color:'#FFD400'}},w.t);
    tl.fromTo(s,{{scale:.78}},{{scale:1,duration:.14,ease:'back.out(2.2)'}},w.t);
    tl.set(s,{{color:'#ffffff'}},Math.max(w.e,w.t+.05));
  }});
}});
{extras_js}
tl.to({{}},{{duration:{(fe-fs)/FPS}}},0);
__mosio.timeline(tl);
</script></body></html>"""


if __name__ == "__main__":
    main()
