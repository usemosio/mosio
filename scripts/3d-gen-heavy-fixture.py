#!/usr/bin/env python3
"""Synthetic heavy 3D project for first-attach profiling (not a committed fixture; written to the given directory).
A stand-in for a textured museum-style model: 8 PBR materials (4096x4096 JPEG base colour + normal, 2048x2048
metal/rough), 8 UV spheres, room environment and a shadow-casting key light. Needs ffmpeg.
  python3 scripts/3d-gen-heavy-fixture.py /tmp/var/heavy
"""
import json, math, os, shutil, struct, subprocess, sys
out = sys.argv[1]
REPO = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
shutil.rmtree(out, ignore_errors=True)
shutil.copytree(os.path.join(REPO, "fixtures/3d/t1-turntable"), out)
shutil.rmtree(os.path.join(out, "assets"), ignore_errors=True)
os.makedirs(os.path.join(out, "assets"))
N = 8

def jpeg(i, kind, size):
    p = f"/tmp/heavy-{kind}-{i}.jpg"
    src = {"c": f"testsrc2=size={size}x{size}:rate=1,hue=h={i * 40}", "n": f"gradients=size={size}x{size}:rate=1:seed={i + 1}", "o": f"gradients=size={size}x{size}:rate=1:seed={i + 50}"}[kind]
    subprocess.run(["ffmpeg", "-v", "error", "-y", "-f", "lavfi", "-i", src, "-vf", "noise=alls=12:allf=t", "-frames:v", "1", "-q:v", "3", p], check=True)
    return open(p, "rb").read()

def sphere(r, seg_u=96, seg_v=48):
    pos, nor, uv, idx = [], [], [], []
    for v in range(seg_v + 1):
        for u in range(seg_u + 1):
            th, ph = 2 * math.pi * u / seg_u, math.pi * v / seg_v
            x, y, z = math.cos(th) * math.sin(ph), math.cos(ph), math.sin(th) * math.sin(ph)
            pos += [r * x, r * y, r * z]; nor += [x, y, z]; uv += [u / seg_u, v / seg_v]
    for v in range(seg_v):
        for u in range(seg_u):
            a = v * (seg_u + 1) + u; b = a + seg_u + 1
            idx += [a, b, a + 1, b, b + 1, a + 1]
    return pos, nor, uv, idx

bin_, views, accs, imgs, texs, mats, meshes, nodes = bytearray(), [], [], [], [], [], [], []
def view(data, target=None):
    while len(bin_) % 4: bin_.append(0)
    views.append({"buffer": 0, "byteOffset": len(bin_), "byteLength": len(data), **({"target": target} if target else {})})
    bin_.extend(data); return len(views) - 1
def acc(arr, fmt, ctype, typ, target, minmax=False):
    data = struct.pack(f"<{len(arr)}{fmt}", *arr)
    a = {"bufferView": view(data, target), "componentType": ctype, "count": len(arr) // {"VEC3": 3, "VEC2": 2, "SCALAR": 1}[typ], "type": typ}
    if minmax: a["min"] = [min(arr[i::3]) for i in range(3)]; a["max"] = [max(arr[i::3]) for i in range(3)]
    accs.append(a); return len(accs) - 1
def image(data):
    imgs.append({"bufferView": view(data), "mimeType": "image/jpeg"}); texs.append({"source": len(imgs) - 1}); return len(texs) - 1
for i in range(N):
    bc, nm, mr = image(jpeg(i, "c", 4096)), image(jpeg(i, "n", 4096)), image(jpeg(i, "o", 2048))
    mats.append({"name": f"m{i}", "pbrMetallicRoughness": {"baseColorTexture": {"index": bc}, "metallicRoughnessTexture": {"index": mr}, "metallicFactor": 1, "roughnessFactor": 1}, "normalTexture": {"index": nm}})
    p, n, t, ix = sphere(0.045)
    meshes.append({"name": f"s{i}", "primitives": [{"attributes": {"POSITION": acc(p, "f", 5126, "VEC3", 34962, True), "NORMAL": acc(n, "f", 5126, "VEC3", 34962), "TEXCOORD_0": acc(t, "f", 5126, "VEC2", 34962)}, "indices": acc(ix, "I", 5125, "SCALAR", 34963), "material": i}]})
    nodes.append({"name": f"sphere{i}", "mesh": i, "translation": [(i % 4 - 1.5) * 0.11, 0.05 + (i // 4) * 0.11, 0]})
while len(bin_) % 4: bin_.append(0)
gltf = {"asset": {"version": "2.0"}, "scene": 0, "scenes": [{"nodes": list(range(N))}], "nodes": nodes, "meshes": meshes, "materials": mats, "textures": texs, "images": imgs,
        "accessors": accs, "bufferViews": views, "buffers": [{"byteLength": len(bin_)}]}
js = json.dumps(gltf, separators=(",", ":")).encode()
js += b" " * (-len(js) % 4)
glb = struct.pack("<4sII", b"glTF", 2, 12 + 8 + len(js) + 8 + len(bin_)) + struct.pack("<I4s", len(js), b"JSON") + js + struct.pack("<I4s", len(bin_), b"BIN\0") + bytes(bin_)
open(os.path.join(out, "assets/heavy.glb"), "wb").write(glb)
m = json.load(open(os.path.join(out, "mosio.json"))); m["name"] = "heavy"; m["assets"] = ["assets/heavy.glb"]; json.dump(m, open(os.path.join(out, "mosio.json"), "w"), indent=1)
h = os.path.join(out, "scenes/turntable.html")
s = open(h).read().replace("/assets/speaker.glb", "/assets/heavy.glb").replace('prefix: "speaker"', 'prefix: "heavy"')
s = s.replace("c.position.set(0, 0.12 + 0.015 * Math.sin(t * 1.3), 0.52);\n    c.lookAt(0, 0.075, 0);", "c.position.set(0, 0.11, 0.62);\n    c.lookAt(0, 0.11, 0);").replace("ctx.model.rotation.y = (t / 4) * Math.PI * 2;", "ctx.model.rotation.y = 0.0;")
open(h, "w").write(s)
print(f"heavy fixture: {out}, glb {len(glb) / 1e6:.1f} MB, {N} materials")
