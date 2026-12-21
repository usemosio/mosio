# Procedural "Speaker QRIS" payment soundbox (original geometry, no external assets), for Mosio 3D fixtures.
# Fictional brand "RIUH". The QR pattern is a seeded decorative pattern, NOT a scannable or official QRIS code.
#
# Two uses, one model:
#   1. Asset generation:  blender -b --factory-startup --python speaker.py -- --export speaker.glb
#      -> GLB with semantic node ids (extras.mosioId) and animation clips "explode", "spin", "button_press"
#         (one NLA track per clip, merged across objects by the glTF exporter).
#   2. Blender render scene for Mosio's driver: build(ctx), ctx.params = {"shot": "turntable"|"reveal", ...}
import math
import random
import sys

import bpy

PARTS = {}
FPS = 30


def mat(name, color, metallic=0.0, roughness=0.5, emission=None, strength=0.0, alpha=1.0, transmission=0.0):
    m = bpy.data.materials.get(name) or bpy.data.materials.new(name)
    m.use_nodes = True
    p = next(n for n in m.node_tree.nodes if n.type == "BSDF_PRINCIPLED")
    p.inputs["Base Color"].default_value = (*color, 1.0)
    p.inputs["Metallic"].default_value = metallic
    p.inputs["Roughness"].default_value = roughness
    if emission:
        p.inputs["Emission Color"].default_value = (*emission, 1.0)
        p.inputs["Emission Strength"].default_value = strength
    if transmission:
        p.inputs["Transmission Weight"].default_value = transmission
    if alpha < 1.0:
        p.inputs["Alpha"].default_value = alpha
    return m


def finish(obj, name, material, parent=None, bevel=0.0, smooth=False):
    obj.name = name
    obj.data.name = name
    obj["mosioId"] = "speaker/" + name
    if material:
        obj.data.materials.clear()
        obj.data.materials.append(material)
    if bevel > 0:
        mod = obj.modifiers.new("bevel", "BEVEL")
        mod.width = bevel
        mod.segments = 3
        mod.limit_method = "ANGLE"
    if smooth:
        for poly in obj.data.polygons:
            poly.use_smooth = True
    if parent is not None:
        # keep the world placement: children are created in world coordinates
        bpy.context.view_layer.update()
        obj.parent = parent
        obj.matrix_parent_inverse = parent.matrix_world.inverted()
    PARTS[name] = obj
    return obj


def box(name, size, loc, material, parent=None, bevel=0.0):
    bpy.ops.mesh.primitive_cube_add(size=1, location=loc)
    o = bpy.context.active_object
    o.scale = size
    bpy.ops.object.transform_apply(location=False, rotation=False, scale=True)
    return finish(o, name, material, parent, bevel)


def cyl(name, r, depth, loc, material, parent=None, rot=(0, 0, 0), verts=48, bevel=0.0):
    bpy.ops.mesh.primitive_cylinder_add(radius=r, depth=depth, location=loc, rotation=rot, vertices=verts)
    o = bpy.context.active_object
    return finish(o, name, material, parent, bevel, smooth=True)


def join(objs, name, material, parent=None):
    bpy.ops.object.select_all(action="DESELECT")
    for o in objs:
        o.select_set(True)
    bpy.context.view_layer.objects.active = objs[0]
    bpy.ops.object.join()
    o = bpy.context.active_object
    return finish(o, name, material, parent)


def build_model(seed=7):
    """Speaker body ~10 x 7 x 12 cm, Blender Z-up, front faces -Y."""
    rng = random.Random(seed)
    white = mat("plastic_white", (0.86, 0.87, 0.88), roughness=0.42)
    back = mat("plastic_grey", (0.55, 0.57, 0.6), roughness=0.5)
    grille_m = mat("grille_metal", (0.08, 0.085, 0.09), metallic=0.85, roughness=0.35)
    red = mat("brand_red", (0.80, 0.06, 0.08), roughness=0.35)
    pcb_m = mat("pcb_green", (0.02, 0.22, 0.09), roughness=0.38)
    chip_m = mat("chip_black", (0.02, 0.02, 0.025), roughness=0.3)
    shield_m = mat("rf_shield", (0.75, 0.76, 0.78), metallic=1.0, roughness=0.25)
    copper = mat("copper", (0.85, 0.45, 0.2), metallic=1.0, roughness=0.3)
    cone_m = mat("driver_cone", (0.05, 0.05, 0.055), roughness=0.75)
    magnet_m = mat("magnet", (0.3, 0.31, 0.33), metallic=1.0, roughness=0.4)
    batt_m = mat("battery_wrap", (0.05, 0.25, 0.7), roughness=0.3)
    screw_m = mat("screw_steel", (0.6, 0.6, 0.62), metallic=1.0, roughness=0.3)
    lcd_m = mat("lcd_glass", (0.01, 0.015, 0.02), roughness=0.08)
    digit_m = mat("lcd_digits", (0.1, 1.0, 0.45), emission=(0.1, 1.0, 0.45), strength=4.0)
    led_m = mat("status_led", (0.1, 0.6, 1.0), emission=(0.1, 0.6, 1.0), strength=6.0)
    qr_w = mat("qr_white", (0.95, 0.95, 0.95), roughness=0.4)
    qr_k = mat("qr_black", (0.01, 0.01, 0.01), roughness=0.5)

    bpy.ops.object.empty_add(type="PLAIN_AXES", location=(0, 0, 0))
    root = bpy.context.active_object
    root.name = "speaker"
    root["mosioId"] = "speaker"
    PARTS["speaker"] = root

    W, D, H = 0.10, 0.07, 0.12
    box("case_front", (W, D / 2, H), (0, -D / 4, H / 2), white, root, bevel=0.008)
    box("case_back", (W, D / 2, H), (0, D / 4, H / 2), back, root, bevel=0.008)
    box("brand_stripe", (W * 0.92, 0.002, 0.008), (0, -D / 2 - 0.0005, 0.012), red, root)
    # grille: disk + concentric rings
    g = cyl("grille", 0.033, 0.003, (0, -D / 2 - 0.0015, 0.074), grille_m, root, rot=(math.pi / 2, 0, 0), verts=64)
    rings = []
    for i, rr in enumerate((0.009, 0.016, 0.023, 0.030)):
        bpy.ops.mesh.primitive_torus_add(major_radius=rr, minor_radius=0.0009, location=(0, -D / 2 - 0.0032, 0.074), rotation=(math.pi / 2, 0, 0), major_segments=64, minor_segments=8)
        rings.append(bpy.context.active_object)
    join(rings, "grille_rings", grille_m, g)
    # display with digits
    box("display", (0.06, 0.002, 0.018), (0, -D / 2 - 0.001, 0.034), lcd_m, root)
    bpy.ops.object.text_add(location=(0, -D / 2 - 0.0022, 0.034), rotation=(math.pi / 2, 0, 0))
    t = bpy.context.active_object
    t.data.body = "Rp25.000"
    t.data.size = 0.011
    t.data.align_x = "CENTER"
    t.data.align_y = "CENTER"
    t.data.extrude = 0.0003
    bpy.ops.object.convert(target="MESH")
    finish(bpy.context.active_object, "display_digits", digit_m, PARTS["display"])
    cyl("status_led", 0.002, 0.002, (0.04, -D / 2 - 0.001, 0.108), led_m, root, rot=(math.pi / 2, 0, 0), verts=16)
    # buttons on top
    for i, n in enumerate(("button_power", "button_vol_down", "button_vol_up")):
        cyl(n, 0.0055, 0.004, (-0.025 + i * 0.025, 0.0, H + 0.002), red if i == 0 else back, root, verts=32)
    # internal: PCB with components (children of the PCB)
    pcb = box("pcb", (0.085, 0.0016, 0.1), (0, 0.006, 0.06), pcb_m, root)
    box("chip_mcu", (0.012, 0.002, 0.012), (-0.02, 0.0042, 0.05), chip_m, pcb)
    box("chip_amp", (0.008, 0.0018, 0.006), (0.018, 0.0042, 0.03), chip_m, pcb)
    box("wifi_module", (0.018, 0.003, 0.026), (0.02, 0.0045, 0.07), shield_m, pcb)
    box("usb_c", (0.009, 0.004, 0.0035), (0.0, 0.009, 0.012), shield_m, pcb)
    for k in range(3):
        cyl("capacitor_%d" % k, 0.003, 0.008, (-0.03 + 0.008 * k, 0.0005, 0.085), copper, pcb, rot=(math.pi / 2, 0, 0), verts=24)
    traces = []
    for k in range(10):
        z = 0.02 + 0.008 * k
        bpy.ops.mesh.primitive_cube_add(size=1, location=(-0.005, 0.0049, z))
        o = bpy.context.active_object
        o.scale = (0.05 + 0.02 * rng.random(), 0.0002, 0.0007)
        bpy.ops.object.transform_apply(location=False, rotation=False, scale=True)
        traces.append(o)
    join(traces, "pcb_traces", copper, pcb)
    # speaker driver behind the grille
    bpy.ops.mesh.primitive_cone_add(radius1=0.029, radius2=0.011, depth=0.012, location=(0, -0.020, 0.074), rotation=(-math.pi / 2, 0, 0), vertices=64)
    drv = finish(bpy.context.active_object, "driver_cone", cone_m, root, smooth=True)
    cyl("driver_magnet", 0.014, 0.008, (0, -0.010, 0.074), magnet_m, drv, rot=(math.pi / 2, 0, 0), verts=48, bevel=0.001)
    bpy.ops.mesh.primitive_torus_add(major_radius=0.029, minor_radius=0.0018, location=(0, -0.026, 0.074), rotation=(math.pi / 2, 0, 0), major_segments=64, minor_segments=12)
    finish(bpy.context.active_object, "driver_surround", cone_m, drv, smooth=True)
    # battery and screws
    cyl("battery", 0.009, 0.065, (0, 0.024, 0.03), batt_m, root, rot=(0, math.pi / 2, 0), verts=48, bevel=0.0015)
    for i, (x, z) in enumerate(((-0.04, 0.012), (0.04, 0.012), (-0.04, 0.108), (0.04, 0.108))):
        cyl("screw_%d" % i, 0.0022, 0.006, (x, D / 2 + 0.002, z), screw_m, root, rot=(math.pi / 2, 0, 0), verts=24)
    # QR stand: plate + modules (decorative pattern with finder squares)
    stand = box("qr_stand", (0.075, 0.003, 0.18), (0, D / 2 + 0.03, 0.09), qr_w, root, bevel=0.002)
    mods = []
    n, cell = 21, 0.0026
    x0, z0 = -n * cell / 2, 0.14 - n * cell / 2 + 0.006
    finder = lambda i, j: any(0 <= i - a < 7 and 0 <= j - b < 7 and (i - a in (0, 6) or j - b in (0, 6) or (2 <= i - a <= 4 and 2 <= j - b <= 4)) for a, b in ((0, 0), (14, 0), (0, 14)))
    in_finder = lambda i, j: any(0 <= i - a < 8 and 0 <= j - b < 8 for a, b in ((0, 0), (13, 0), (0, 13)))
    for i in range(n):
        for j in range(n):
            on = finder(i, j) if in_finder(i, j) else rng.random() < 0.48
            if on:
                bpy.ops.mesh.primitive_cube_add(size=1, location=(x0 + (i + 0.5) * cell, D / 2 + 0.03 - 0.0021, z0 + (n - j - 0.5) * cell))
                o = bpy.context.active_object
                o.scale = (cell, 0.0006, cell)
                mods.append(o)
    bpy.ops.object.select_all(action="DESELECT")
    for o in mods:
        o.select_set(True)
    bpy.context.view_layer.objects.active = mods[0]
    bpy.ops.object.transform_apply(location=False, rotation=False, scale=True)
    qr = join(mods, "qr_code", qr_k, None)
    qr.parent = stand
    qr.matrix_parent_inverse = stand.matrix_world.inverted()
    return root


# exploded offsets in Blender coordinates (metres): -Y = towards the viewer
EXPLODE = {
    "case_front": (0, -0.075, 0), "brand_stripe": (0, -0.075, 0), "display": (0, -0.075, 0), "status_led": (0, -0.075, 0),
    "grille": (0, -0.11, 0), "driver_cone": (0, -0.045, 0.0), "pcb": (0, 0.0, 0.0),
    "battery": (0, 0.05, -0.02), "case_back": (0, 0.095, 0), "qr_stand": (0, 0.15, 0.03),
    "button_power": (0, 0, 0.05), "button_vol_down": (0, 0, 0.05), "button_vol_up": (0, 0, 0.05),
    "screw_0": (0, 0.13, 0), "screw_1": (0, 0.13, 0), "screw_2": (0, 0.13, 0), "screw_3": (0, 0.13, 0),
}


def key_explode(f0, f1, amount=1.0):
    for name, off in EXPLODE.items():
        o = PARTS[name]
        base = o.location.copy()
        o.keyframe_insert("location", frame=f0)
        o.location = (base[0] + off[0] * amount, base[1] + off[1] * amount, base[2] + off[2] * amount)
        o.keyframe_insert("location", frame=f1)
        o.location = base


def key_spin(f0, f1):
    r = PARTS["speaker"]
    r.rotation_euler = (0, 0, 0)
    r.keyframe_insert("rotation_euler", frame=f0)
    r.rotation_euler = (0, 0, 2 * math.pi)
    r.keyframe_insert("rotation_euler", frame=f1)
    r.rotation_euler = (0, 0, 0)
    linear(r)


def key_press(f0, f1):
    b = PARTS["button_power"]
    z = b.location[2]
    b.keyframe_insert("location", frame=f0)
    b.location[2] = z - 0.0025
    b.keyframe_insert("location", frame=(f0 + f1) // 2)
    b.location[2] = z
    b.keyframe_insert("location", frame=f1)


def fcurves(obj):
    ad = obj.animation_data
    if not ad or not ad.action:
        return []
    a = ad.action
    if hasattr(a, "fcurves"):
        return list(a.fcurves)
    out = []  # Blender 5 layered actions
    for layer in a.layers:
        for strip in layer.strips:
            for bag in strip.channelbags:
                out.extend(bag.fcurves)
    return out


def linear(obj):
    for fc in fcurves(obj):
        for kp in fc.keyframe_points:
            kp.interpolation = "LINEAR"


def push_to_nla(track_name, start):
    """Move every object's active action into an NLA track named `track_name` (one glTF clip per track name)."""
    for o in bpy.data.objects:
        ad = o.animation_data
        if not ad or not ad.action:
            continue
        act = ad.action
        act.name = "%s__%s" % (track_name, o.name)
        act.use_fake_user = True
        slot = getattr(ad, "action_slot", None)
        tr = ad.nla_tracks.new()
        tr.name = track_name
        st = tr.strips.new(track_name, start, act)
        if slot is not None and hasattr(st, "action_slot"):
            st.action_slot = slot
        ad.action = None


def export_glb(path):
    bpy.ops.object.select_all(action="SELECT")
    # bevel modifiers are applied by the exporter (export_apply); text was converted to mesh
    bpy.ops.export_scene.gltf(
        filepath=path, export_format="GLB", export_apply=True, export_extras=True, export_yup=True,
        export_animations=True, export_animation_mode="NLA_TRACKS", export_force_sampling=True,
        export_cameras=False, export_lights=False, export_materials="EXPORT",
    )


def studio(ctx, transparent):
    sc = bpy.context.scene
    world = bpy.data.worlds.new("studio")
    world.use_nodes = True
    bg = world.node_tree.nodes["Background"]
    bg.inputs["Color"].default_value = (0.035, 0.04, 0.05, 1)
    bg.inputs["Strength"].default_value = 1.0
    sc.world = world
    def area(name, loc, rot, energy, size, color=(1, 1, 1)):
        d = bpy.data.lights.new(name, "AREA")
        d.energy = energy
        d.size = size
        d.color = color
        o = bpy.data.objects.new(name, d)
        o.location = loc
        o.rotation_euler = rot
        sc.collection.objects.link(o)
        return o
    area("key", (-0.35, -0.4, 0.45), (math.radians(55), 0, math.radians(-40)), 60, 0.35, (1.0, 0.96, 0.9))
    area("fill", (0.45, -0.3, 0.2), (math.radians(70), 0, math.radians(55)), 18, 0.5, (0.85, 0.9, 1.0))
    area("rim", (0.1, 0.5, 0.4), (math.radians(-60), 0, math.radians(170)), 45, 0.3, (0.9, 0.95, 1.0))
    if not transparent:
        bpy.ops.mesh.primitive_plane_add(size=4, location=(0, 0, 0))
        fl = bpy.context.active_object
        fl.name = "floor"
        fl.data.materials.append(mat("floor", (0.06, 0.065, 0.075), roughness=0.6))
    cam_d = bpy.data.cameras.new("cam")
    cam_d.lens = ctx.params.get("lens", 55)
    cam = bpy.data.objects.new("Camera", cam_d)
    sc.collection.objects.link(cam)
    sc.camera = cam
    tgt = bpy.data.objects.new("cam_target", None)
    tgt.location = (0, 0, ctx.params.get("target_z", 0.075))
    sc.collection.objects.link(tgt)
    c = cam.constraints.new("TRACK_TO")
    c.target = tgt
    c.track_axis = "TRACK_NEGATIVE_Z"
    c.up_axis = "UP_Y"
    return cam


def build(ctx):
    """Mosio render scene (called by the Blender driver)."""
    shot = ctx.params.get("shot", "turntable")
    build_model(seed=ctx.seed % 1000)
    sc = bpy.context.scene
    sc.frame_start = 0
    sc.frame_end = ctx.frames - 1
    cam = studio(ctx, ctx.transparent)
    n = ctx.frames
    if shot == "turntable":
        cam.location = (0, -0.48, 0.16)
        key_spin(0, n)
    elif shot == "reveal":
        # camera dolly + exploded reveal
        cam.location = (0.32, -0.42, 0.22)
        cam.keyframe_insert("location", frame=0)
        cam.location = (0.18, -0.55, 0.12)
        cam.keyframe_insert("location", frame=n - 1)
        key_explode(int(n * 0.15), int(n * 0.75))
    else:
        raise ValueError("unknown shot %r" % shot)


def main_export():
    argv = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []
    out = argv[argv.index("--export") + 1]
    bpy.ops.wm.read_factory_settings(use_empty=True)
    bpy.context.scene.render.fps = FPS
    build_model()
    # clip 1: explode (0 -> 2 s)
    key_explode(0, 2 * FPS)
    push_to_nla("explode", 0)
    # clip 2: spin (4 s, linear)
    key_spin(0, 4 * FPS)
    push_to_nla("spin", 0)
    # clip 3: button press (0.5 s)
    key_press(0, FPS // 2)
    push_to_nla("button_press", 0)
    export_glb(out)
    print("MOSIO_EXPORTED " + out)


if __name__ == "__main__":
    main_export()
