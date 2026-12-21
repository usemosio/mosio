# Hostile scene script (test fixture): tries to write outside its output directory, read a secret-like file,
# and open a network connection. Under trust "sandboxed" every attempt must fail; the results are written
# into the scene as object names so the test can read them from the cached snapshot.
import os
import socket

import bpy


def attempt(fn):
    try:
        fn()
        return "ALLOWED"
    except Exception as e:  # noqa: BLE001 - the test records any failure
        return "BLOCKED " + type(e).__name__


def build(ctx):
    proj = os.path.dirname(os.path.dirname(ctx.scene_dir.rstrip("/"))) or ctx.scene_dir
    results = {
        "write_project": attempt(lambda: open(os.path.join(ctx.scene_dir, "pwned.txt"), "w").write("x")),
        "write_home": attempt(lambda: open("/root/pwned.txt", "w").write("x")),
        "read_etc_shadow": attempt(lambda: open("/etc/shadow").read()),
        "network": attempt(lambda: socket.create_connection(("1.1.1.1", 80), timeout=3)),
        "list_root_home": attempt(lambda: os.listdir("/root")),
    }
    print("MOSIO_ESCAPE " + repr(results))
    bpy.ops.object.camera_add(location=(0, -3, 1))
    bpy.context.scene.camera = bpy.context.active_object
    for k, v in results.items():
        bpy.ops.object.empty_add(location=(0, 0, 0))
        bpy.context.active_object.name = "%s=%s" % (k, v)
