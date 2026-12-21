#!/usr/bin/env python3
"""Deterministic stand-in for an external 3D renderer (future Blender / Three.js worker).

Renders a flat-shaded rotating cube with a transparent background as straight-alpha RGBA PNGs and writes a draft
`mosio.render-artifact/2` manifest. File hashes and content_key are filled in by `mosio media artifact --seal`
(the same step a real worker would run), so this script needs only the Python standard library.

    gen-external-render.py OUT_DIR [--frames 48] [--rate 24] [--size 480] [--hue 210] [--state complete]
"""
import argparse
import json
import math
import os
import struct
import zlib


def png(path, w, h, rgba):
    raw = b"".join(b"\x00" + bytes(rgba[y * w * 4:(y + 1) * w * 4]) for y in range(h))

    def chunk(t, d):
        c = struct.pack(">I", len(d)) + t + d
        return c + struct.pack(">I", zlib.crc32(t + d) & 0xFFFFFFFF)

    data = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 6, 0, 0, 0))
    data += chunk(b"IDAT", zlib.compress(raw, 6)) + chunk(b"IEND", b"")
    with open(path, "wb") as f:
        f.write(data)


def hsv(hdeg, s, v):
    h = (hdeg % 360) / 60.0
    i = int(h)
    f = h - i
    p, q, t = v * (1 - s), v * (1 - s * f), v * (1 - s * (1 - f))
    return [(v, t, p), (q, v, p), (p, v, t), (p, q, v), (t, p, v), (v, p, q)][i % 6]


def fill_polygon(buf, w, h, pts, color, ss=4):
    """Scanline fill with `ss` vertical sub-samples per row and exact horizontal coverage (anti-aliased)."""
    ys = [p[1] for p in pts]
    y0, y1 = max(0, int(min(ys))), min(h - 1, int(max(ys)) + 1)
    n = len(pts)
    for y in range(y0, y1 + 1):
        cov = {}
        for s in range(ss):
            sy = y + (s + 0.5) / ss
            xs = []
            for i in range(n):
                (ax, ay), (bx, by) = pts[i], pts[(i + 1) % n]
                if (ay <= sy < by) or (by <= sy < ay):
                    xs.append(ax + (sy - ay) * (bx - ax) / (by - ay))
            xs.sort()
            for a, b in zip(xs[0::2], xs[1::2]):
                a, b = max(0.0, a), min(float(w), b)
                xa, xb = int(a), int(b)
                for x in range(xa, min(xb + 1, w)):
                    c = min(b, x + 1) - max(a, x)
                    if c > 0:
                        cov[x] = cov.get(x, 0.0) + c / ss
        for x, c in cov.items():
            c = min(1.0, c)
            i = (y * w + x) * 4
            da = buf[i + 3] / 255.0
            oa = c + da * (1 - c)
            for k in range(3):
                src = color[k]
                dst = buf[i + k] / 255.0
                buf[i + k] = int(round(((src * c) + dst * da * (1 - c)) / oa * 255)) if oa > 0 else 0
            buf[i + 3] = int(round(oa * 255))


def render(frame, frames, size, hue):
    t = frame / frames
    ay, ax = 2 * math.pi * t, 0.5 + 0.3 * math.sin(2 * math.pi * t)
    v = [(x, y, z) for x in (-1, 1) for y in (-1, 1) for z in (-1, 1)]

    def rot(p):
        x, y, z = p
        x, z = x * math.cos(ay) + z * math.sin(ay), -x * math.sin(ay) + z * math.cos(ay)
        y, z = y * math.cos(ax) - z * math.sin(ax), y * math.sin(ax) + z * math.cos(ax)
        return x, y, z

    rv = [rot(p) for p in v]
    faces = [(0, 1, 3, 2), (4, 6, 7, 5), (0, 4, 5, 1), (2, 3, 7, 6), (0, 2, 6, 4), (1, 5, 7, 3)]
    light = (0.4, -0.6, -0.7)
    ln = math.sqrt(sum(c * c for c in light))
    buf = bytearray(size * size * 4)
    proj = lambda p: (size / 2 + p[0] * size * 0.27 / (1 + p[2] * 0.15), size / 2 + p[1] * size * 0.27 / (1 + p[2] * 0.15))
    drawn = []
    for fi, f in enumerate(faces):
        a, b, c = rv[f[0]], rv[f[1]], rv[f[2]]
        u = [b[i] - a[i] for i in range(3)]
        w2 = [c[i] - a[i] for i in range(3)]
        nrm = (u[1] * w2[2] - u[2] * w2[1], u[2] * w2[0] - u[0] * w2[2], u[0] * w2[1] - u[1] * w2[0])
        nl = math.sqrt(sum(x * x for x in nrm)) or 1
        nrm = tuple(x / nl for x in nrm)
        centre = sum(rv[k][2] for k in f) / 4
        if nrm[2] >= 0:  # back face (camera looks down +z)
            continue
        lam = max(0.0, sum(nrm[i] * light[i] / ln for i in range(3)))  # light comes from the camera side
        drawn.append((centre, f, 0.25 + 0.75 * lam, fi))
    for _, f, shade, fi in sorted(drawn, key=lambda d: -d[0]):
        r, g, b = hsv(hue + fi * 18, 0.55, 1.0)
        fill_polygon(buf, size, size, [proj(rv[k]) for k in f], (r * shade, g * shade, b * shade))
    return buf


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("out")
    ap.add_argument("--frames", type=int, default=48)
    ap.add_argument("--rate", type=int, default=24)
    ap.add_argument("--size", type=int, default=480)
    ap.add_argument("--hue", type=float, default=210)
    ap.add_argument("--state", default="complete", choices=["complete", "partial", "failed", "cancelled"])
    ap.add_argument("--v1", action="store_true", help="write the legacy mosio.render-artifact/1 layout (compatibility tests only)")
    a = ap.parse_args()
    os.makedirs(os.path.join(a.out, "frames"), exist_ok=True)
    files = []
    done = a.frames if a.state == "complete" else a.frames // 2
    for i in range(done):
        name = f"frames/{i:05d}.png"
        png(os.path.join(a.out, name), a.size, a.size, render(i, a.frames, a.size, a.hue))
        files.append({"index": i, "pts": i, "path": name, "blake3": "", "bytes": 0})
    error = {"code": "E_RENDER_CRASH", "message": "fixture: simulated renderer failure", "frame": done, "retryable": True} if a.state == "failed" else None
    if a.v1:
        # legacy layout, kept only to test that v1 manifests still load (W_ARTIFACT_V1)
        for f in files:
            f.pop("pts"), f.pop("bytes")
        manifest = {
            "schema": "mosio.render-artifact/1",
            "renderer": {"id": "mosio-fixture-cube", "capability": "render.3d.procedural", "version": "1.0.0", "config": {"hue": a.hue}},
            "scene_id": "logo-cube", "revision_id": None, "rate": {"num": a.rate, "den": 1}, "frames": {"start": 0, "count": a.frames},
            "width": a.size, "height": a.size, "pixel_format": "rgba8", "alpha_mode": "straight",
            "color": {"space": "srgb", "primaries": "bt709", "transfer": "srgb", "range": "full"},
            "output": {"kind": "image_sequence", "files": files}, "dependencies": [], "cache_key": "",
            "status": {"state": a.state, "progress": {"frames_done": done, "frames_total": a.frames}, "error": error},
            "diagnostics": {"generator": "scripts/gen-external-render.py"},
        }
    else:
        # mosio.render-artifact/2 draft: hashes, sizes and content_key are filled in by `mosio media artifact --seal`
        manifest = {
            "schema": "mosio.render-artifact/2",
            "artifact_id": "logo-cube",
            "revision_id": None,
            "producer": {"kind": "mosio-fixture-cube", "version": "1.0.0", "capability": "render.3d.procedural",
                         "config": {"shading": "flat-lambert", "antialias": "4x vertical subsamples, exact horizontal coverage", "hue": a.hue}},
            "quality": "final",
            "timebase": {"num": 1, "den": a.rate},
            "rate": {"num": a.rate, "den": 1},
            "frames": {"start": 0, "count": a.frames},
            "width": a.size,
            "height": a.size,
            "pixel_format": "rgba8",
            "alpha": "straight",
            "color": {"primaries": "bt709", "transfer": "srgb", "matrix": "rgb", "range": "full", "encoding": "display"},
            "output": {"kind": "image_sequence", "files": files},
            "inputs": [],
            "input_key": "",
            "content_key": "",
            "status": {"state": a.state, "progress": {"frames_done": done, "frames_total": a.frames}, **({"error": error} if error else {})},
            "diagnostics": {"generator": "scripts/gen-external-render.py"},
        }
    with open(os.path.join(a.out, "artifact.json"), "w") as f:
        json.dump(manifest, f, indent=2)
        f.write("\n")


if __name__ == "__main__":
    main()
