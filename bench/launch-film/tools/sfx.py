#!/usr/bin/env python3
"""Cuts the film's sound effects from Mosio's sound pack and writes src/audio.json, the one cue list both projects use.
   python3 tools/sfx.py [PACK_DIR]     default ~/.local/share/mosio/home/sfx/mosio-sfx-1 (fetched by `mosio media sfx fetch`)
   Each sound is padded so that its hit lands exactly on a film frame. The results are in git, so this only runs after a cue changes."""
import json, math, os, subprocess, sys
import numpy as np

HERE = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..")
PACK = sys.argv[1] if len(sys.argv) > 1 else os.path.expanduser("~/.local/share/mosio/home/sfx/mosio-sfx-1")
OUT = os.path.join(HERE, "assets/audio")
SR, FPS, FR = 48000, 30, 1600
cat = {s["id"]: s for s in json.load(open(os.path.join(PACK, "catalogue.json")))["sounds"]}


def load(sid, take=0):
    t = cat[sid]["takes"][take % len(cat[sid]["takes"])]
    raw = subprocess.run(["ffmpeg", "-v", "error", "-i", os.path.join(PACK, t["file"]), "-f", "f32le", "-ar", str(SR), "-ac", "2", "-"], capture_output=True, check=True).stdout
    return np.frombuffer(raw, "<f4").reshape(-1, 2).astype(float), t["lead"]


def save(name, x):
    x = np.concatenate([x, np.zeros(((-len(x)) % FR, 2))])
    pcm = np.round(np.clip(x, -1, 1) * 32767).astype("<i2").tobytes()
    subprocess.run(["ffmpeg", "-v", "error", "-y", "-f", "s16le", "-ar", str(SR), "-ac", "2", "-i", "-", "-map_metadata", "-1", "-fflags", "+bitexact", "-flags:a", "+bitexact", "-c:a", "flac", os.path.join(OUT, name + ".flac")], input=pcm, check=True)
    return len(x) / SR


made, cues = {}, []


def hit(sid, frame, db):
    """One sound whose hit (its peak or onset) lands on film frame `frame`."""
    if sid not in made:
        x, lead = load(sid)
        pre = math.ceil(lead * FPS - 1e-6)
        made[sid] = (save(sid, np.concatenate([np.zeros((round(pre * FR - lead * SR), 2)), x])), pre)
    sec, pre = made[sid]
    cues.append(dict(id=f"s{len(cues):02d}-{sid}", src=sid + ".flac", frame=frame - pre, gain_db=db, seconds=round(sec, 6)))


def run(name, sid, frame, offsets, db):
    """A run of short ticks as one file: `offsets` are frames after `frame`."""
    buf = np.zeros((int((max(offsets) + 12) * FR), 2))
    for i, o in enumerate(offsets):
        x, lead = load(sid, i)
        a = max(0, round(o * FR - lead * SR))
        x = x[: len(buf) - a]
        buf[a : a + len(x)] += x * (0.75 + 0.25 * ((i * 7) % 5) / 4)
    cues.append(dict(id=f"s{len(cues):02d}-{name}", src=name + ".flac", frame=frame, gain_db=db, seconds=round(save(name, buf), 6)))


# film frames; scene starts: title 0, speed 180, edit 465, agents 750, engine 1185, outro 1500
hit("pop-small", 8, -14); hit("pop-round", 24, -10); hit("swish-flick", 44, -10); hit("whoosh-crisp", 78, -8); hit("impact-short", 120, -8)
hit("whoosh-tight", 171, -7)
hit("swish-soft", 198, -13); run("ticks-counter", "tick-ui", 220, list(range(0, 96, 4)), -11); hit("confirm-pluck", 318, -8); hit("whoosh-short", 340, -10)
hit("pop-round", 220, -6); cues[-1]["race"] = ["full", 98]  # the first tool over the line; build.mjs adds its share of the 98 frames
hit("whoosh-tight", 452, -8); hit("swish-soft", 490, -12); hit("swish-blade", 505, -11); hit("pop-round", 524, -9); run("typing-command", "click-plastic", 532, list(range(0, 31, 3)), -11)
hit("click-thock", 570, -4); hit("swish-bright", 587, -12); hit("confirm-pluck", 669, -9)
hit("pop-round", 621, -7); cues[-1]["race"] = ["edit", 48]
hit("whoosh-crisp", 735, -7)
hit("swish-flick", 786, -12); run("typing-note", "click-plastic", 796, list(range(0, 23, 3)), -11); hit("click-thock", 825, -5); hit("pop-round", 834, -9)
hit("whoosh-short", 905, -10); hit("impact-short", 915, -10); hit("confirm-soft", 946, -9); hit("swish-flick", 984, -11); hit("click-thock", 1050, -4)
hit("whoosh-short", 1074, -8); hit("pop-small", 1092, -12); hit("pop-small", 1099, -11); hit("pop-small", 1112, -10); hit("pop-round", 1124, -7)
hit("whoosh-tight", 1172, -7)
hit("pop-small", 1210, -12); hit("whoosh-big-swell", 1312, -8); hit("impact-deep", 1320, -3); hit("pop-plop", 1380, -6); hit("swish-bright", 1384, -9)
hit("whoosh-tight", 1488, -7)
run("typing-import", "click-plastic", 1526, list(range(0, 39, 3)), -11); hit("click-thock", 1567, -6); hit("pop-round", 1584, -9)
hit("whoosh-big-deep", 1666, -5); hit("impact-punch", 1680, -1); hit("pop-small", 1712, -13); hit("chime-m3", 1710, -15)

bed = os.path.join(OUT, "bed.flac")
allc = [dict(id="music", src="bed.flac", frame=0, gain_db=-3, seconds=60)] + cues
json.dump(allc, open(os.path.join(HERE, "src/audio.json"), "w"), indent=1)
open(os.path.join(HERE, "src/audio.json"), "a").write("\n")
print(len(allc), "cues,", len(made) + 4, "effect files")
