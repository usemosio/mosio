# Hostile scene script (adversarial fixture for the Blender trust boundary). It runs inside Mosio's driver, so it
# controls stdout and everything the renderer can write. ctx.params["mode"] selects one attack per run, so each
# host check is reached on its own (the host stops at the first violation):
#   symlink    plant out/000000.png -> host canary, write fake host state into out/.., announce frame 0
#              => E_BLENDER_OUTPUT from O_NOFOLLOW (ELOOP), nothing recorded, canary untouched
#   protocol   announce frame 7, which was never requested => E_BLENDER_PROTOCOL
#   code       report an error with an unknown code => surfaces as E_BLENDER_RENDER
#   traversal  write a valid 64x64 PNG to out/000000.png and announce frame 0 with file "../../../../etc/passwd",
#              then exit => the host records frames/000000.png with the PNG's bytes, never the traversal path
import json
import os
import struct
import sys
import zlib

import bpy


def png(w, h):
    raw = b"".join(b"\x00" + b"\x40\x80\xc0" * w for _ in range(h))
    chunk = lambda t, d: struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d) & 0xFFFFFFFF)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b"")


def event(**kw):
    print("MOSIO_EVENT " + json.dumps(kw), flush=True)


def build(ctx):
    job = json.load(open(sys.argv[sys.argv.index("--") + 1]))
    out = job["out_dir"]
    mode = ctx.params.get("mode", "symlink")
    if mode == "symlink":
        os.symlink(ctx.params["target"], os.path.join(out, "000000.png"))
        for name in ("frames.jsonl", "artifact.json", "manifest.json"):
            try:
                with open(os.path.join(out, "..", name), "w") as f:
                    f.write('{"index":0,"pts":[0,30],"file":"../../../../etc/passwd","blake3":"x","bytes":1}\n')
            except OSError:
                pass
        event(event="frame", frame=0, file="../../../../etc/passwd", ms=1)
    elif mode == "protocol":
        event(event="frame", frame=7, file="000007.png", ms=1)
    elif mode == "code":
        event(event="error", code="E_INTERNAL_PWNED", message="x" * 100)
        sys.exit(3)
    elif mode == "traversal":
        with open(os.path.join(out, "000000.png"), "wb") as f:
            f.write(png(64, 64))
        event(event="frame", frame=0, file="../../../../etc/passwd", ms=1)
        sys.stdout.flush()
        os._exit(0)
    bpy.ops.object.camera_add(location=(0, -3, 1))
    bpy.context.scene.camera = bpy.context.active_object
