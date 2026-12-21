#!/usr/bin/env python3
"""Correctness checks on decoded Mosio outputs (W7), using FFmpeg as an independent decoder.

  check-media.py avsync <file> <fps>        flash frames (luma) vs beep onsets (PCM): max offset in frames
  check-media.py colorbars <file> <expect.json>
  check-media.py alpha <file> <expect.json>
Prints one JSON object; exit 1 if the check fails.
"""
import json, subprocess, sys, struct

def ff(args, **kw):
    return subprocess.run(["ffmpeg", "-hide_banner", "-loglevel", "error", "-nostdin", *args], capture_output=True, check=True, **kw).stdout

def avsync(path, fps):
    fps = int(fps)
    # 8x8 grey thumbnails -> mean luma per frame
    raw = ff(["-i", path, "-map", "0:v:0", "-vf", "scale=8:8,format=gray", "-f", "rawvideo", "-"])
    lum = [sum(raw[i:i + 64]) / 64 for i in range(0, len(raw), 64)]
    flashes = [i for i, l in enumerate(lum) if l > 128]
    pcm = ff(["-i", path, "-map", "0:a:0", "-ac", "1", "-ar", "48000", "-f", "s16le", "-"])
    samples = struct.unpack("<%dh" % (len(pcm) // 2), pcm)
    onsets, quiet = [], 48000  # an onset = first loud sample after >= 100 ms of quiet
    for i, s in enumerate(samples):
        if abs(s) > 3000:
            if quiet >= 4800:
                onsets.append(i)
            quiet = 0
        else:
            quiet += 1
    onset_frames = [o * fps / 48000 for o in onsets]
    pairs = list(zip(flashes, onset_frames))
    worst = max((abs(f - o) for f, o in pairs), default=99)
    ok = len(flashes) == len(onsets) and len(flashes) > 0 and worst <= 1.0
    return ok, {"flash_frames": flashes, "beep_onset_frames": [round(x, 3) for x in onset_frames], "max_offset_frames": round(worst, 3)}

def colorbars(path, expect):
    e = json.load(open(expect))["checks"]
    probe = json.loads(subprocess.run(["ffprobe", "-v", "error", "-select_streams", "v:0", "-show_entries",
        "stream=width,height,color_primaries,color_transfer,color_space,color_range", "-of", "json", path], capture_output=True, check=True).stdout)["streams"][0]
    w, h = probe["width"], probe["height"]
    rgb = ff(["-i", path, "-frames:v", "1", "-vf", "scale=in_color_matrix=bt709:in_range=tv:flags=accurate_rnd+full_chroma_int,format=rgb24", "-f", "rawvideo", "-"])
    row = e["sample_row"]
    got, worst = [], 0
    for k, hexc in enumerate(e["bars_srgb"]):
        x = int((k + 0.5) * w / len(e["bars_srgb"]))
        px = rgb[(row * w + x) * 3:(row * w + x) * 3 + 3]
        want = [int(hexc[i:i + 2], 16) for i in (1, 3, 5)]
        worst = max(worst, *(abs(a - b) for a, b in zip(px, want)))
        got.append("#%02x%02x%02x" % tuple(px))
    tags = {k: probe.get(k) for k in ("color_primaries", "color_transfer", "color_space", "color_range")}
    want_tags = {"color_primaries": e["output_tags"]["color_primaries"], "color_transfer": e["output_tags"]["color_trc"],
                 "color_space": e["output_tags"]["colorspace"], "color_range": e["output_tags"]["color_range"]}
    ok = worst <= e["max_channel_error_8bit"] and tags == want_tags
    return ok, {"bars": got, "max_channel_error": worst, "tags": tags, "expected_tags": want_tags}

def alpha(path, expect):
    e = json.load(open(expect))["checks"]
    probe = json.loads(subprocess.run(["ffprobe", "-v", "error", "-select_streams", "v:0", "-show_entries", "stream=width,height,pix_fmt,codec_name", "-of", "json", path], capture_output=True, check=True).stdout)["streams"][0]
    w, h = probe["width"], probe["height"]
    # frame 30: square centred at x = 245 + 75, y = 180
    rgba = ff(["-i", path, "-vf", "select=eq(n\\,30),format=rgba", "-frames:v", "1", "-f", "rawvideo", "-"])
    a = lambda x, y: rgba[(y * w + x) * 4 + 3]
    corner, square = a(2, 2), a(245 + 75, 180)
    lo, hi = e["square_alpha_8bit"]
    ok = corner == e["corner_alpha"] and lo <= square <= hi
    return ok, {"codec": probe["codec_name"], "pix_fmt": probe["pix_fmt"], "corner_alpha": corner, "square_alpha": square, "expected_square": [lo, hi]}

if __name__ == "__main__":
    kind = sys.argv[1]
    ok, res = {"avsync": avsync, "colorbars": colorbars, "alpha": alpha}[kind](*sys.argv[2:])
    print(json.dumps({"check": kind, "ok": ok, **res}))
    sys.exit(0 if ok else 1)
