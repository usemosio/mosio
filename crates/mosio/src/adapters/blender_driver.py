# Mosio Blender driver (docs/3d/BLENDER.md). Runs inside `blender -b --factory-startup --disable-autoexec`.
# Reads one job JSON (path after "--"), loads the scene (.blend opened by Blender, or a Python scene script that
# defines build(ctx)), applies Mosio's render settings, renders exactly the requested frames to NNNNNN.png/.exr
# and reports progress as one JSON object per line on stdout, prefixed with "MOSIO_EVENT ".
# The Rust side (blender.rs) owns timeouts, cancellation, retries, hashing and the artifact manifest.
import json
import math
import os
import random
import sys
import time
import traceback

import bpy


def emit(event, **kw):
    sys.stdout.write("MOSIO_EVENT " + json.dumps({"event": event, **kw}, default=str) + "\n")
    sys.stdout.flush()


class Fail(Exception):
    def __init__(self, code, message):
        super().__init__(message)
        self.code = code


class Ctx:
    """What a scene script's build(ctx) receives."""

    def __init__(self, job):
        self.fps = job["fps"]
        self.frames = job["frame_count"]
        self.width = job["width"]
        self.height = job["height"]
        self.seed = job["seed"]
        self.params = job.get("params") or {}
        self.quality = job.get("quality", "final")
        self.engine = job["engine"]
        self.transparent = job["transparent"]
        self.rng = random.Random(job["seed"])
        self.scene_dir = os.path.dirname(job["scene_path"])

    def asset(self, rel):
        """Path of a project file next to the scene script (inputs are hashed into the job key)."""
        return os.path.join(self.scene_dir, rel)


def load_scene(job):
    if job["scene_kind"] == "spec":
        # a declarative scene: the host validated the spec and sent only the expanded plan (docs/3d/BLENDER-SCENES.md)
        bpy.ops.wm.read_factory_settings(use_empty=True)
        try:
            build_spec(job)
        except Fail:
            raise
        except Exception as e:
            raise Fail("E_BSCENE_BUILD", "building the scene failed: %s" % traceback.format_exc(limit=6)) from e
    elif job["scene_kind"] == "py":
        bpy.ops.wm.read_factory_settings(use_empty=True)
        ctx = Ctx(job)
        with open(job["scene_path"], "r", encoding="utf-8") as f:
            src = f.read()
        g = {"__name__": "__mosio_scene__", "__file__": job["scene_path"]}
        try:
            exec(compile(src, job["scene_path"], "exec"), g)
        except Exception as e:
            raise Fail("E_BLENDER_SCENE_SCRIPT", "scene script failed to load: %s" % traceback.format_exc(limit=4)) from e
        if "build" not in g:
            raise Fail("E_BLENDER_SCENE_SCRIPT", "scene script defines no build(ctx)")
        try:
            g["build"](ctx)
        except Exception as e:
            raise Fail("E_BLENDER_SCENE_SCRIPT", "build(ctx) failed: %s" % traceback.format_exc(limit=6)) from e
    # a .blend was opened by Blender before this script ran
    sc = bpy.context.scene
    if sc is None:
        raise Fail("E_BLENDER_SCENE_LOAD", "no scene after loading")
    return sc


VIEW = {"standard": "Standard", "agx": "AgX", "filmic": "Filmic"}


def configure(sc, job):
    r = sc.render
    warnings = []
    if job["scene_kind"] == "blend" and (r.fps != job["fps"] or r.fps_base != 1.0):
        warnings.append("scene fps %s/%s overridden to %s (keyframes are not retimed)" % (r.fps, r.fps_base, job["fps"]))
    r.fps = job["fps"]
    r.fps_base = 1.0
    r.resolution_x = job["width"]
    r.resolution_y = job["height"]
    r.resolution_percentage = 100
    r.pixel_aspect_x = r.pixel_aspect_y = 1.0
    r.use_border = False
    r.film_transparent = bool(job["transparent"])
    r.use_persistent_data = True
    if job.get("threads"):
        r.threads_mode = "FIXED"
        r.threads = int(job["threads"])
    if job["engine"] == "eevee":
        r.engine = "BLENDER_EEVEE"
        if job.get("samples"):
            sc.eevee.taa_render_samples = int(job["samples"])
    else:
        r.engine = "CYCLES"
        cy = sc.cycles
        cy.samples = int(job.get("samples") or 64)
        cy.seed = int(job["seed"]) % 2147483647
        cy.use_animated_seed = False
        cy.use_denoising = bool(job.get("denoise", True))
        if job["device"] == "gpu":
            prefs = bpy.context.preferences.addons["cycles"].preferences
            chosen = None
            for t in ("OPTIX", "CUDA", "HIP", "ONEAPI"):
                try:
                    prefs.compute_device_type = t
                    prefs.refresh_devices()
                except Exception:
                    continue
                devs = [d for d in prefs.devices if d.type == t]
                if devs:
                    for d in prefs.devices:
                        d.use = d.type == t
                    chosen = t
                    break
            if not chosen:
                raise Fail("E_BLENDER_GPU_UNAVAILABLE", "device \"gpu\" requested but Cycles found no CUDA/OptiX/HIP/oneAPI device; not falling back to CPU")
            cy.device = "GPU"
            job["_gpu_backend"] = chosen
        else:
            cy.device = "CPU"
    mb = job.get("motion_blur")
    if mb is not None:
        on = bool(mb.get("enabled"))
        r.use_motion_blur = on
        if hasattr(sc.eevee, "use_motion_blur"):
            sc.eevee.use_motion_blur = on
        if on:
            r.motion_blur_shutter = float(mb.get("shutter", 0.5))
            if hasattr(sc.eevee, "motion_blur_shutter"):
                sc.eevee.motion_blur_shutter = float(mb.get("shutter", 0.5))
    vs = sc.view_settings
    want = VIEW[job["view"]]
    try:
        vs.view_transform = want
    except TypeError:
        raise Fail("E_BLENDER_VIEW", "view transform %s not available in this Blender" % want)
    vs.look = "None"
    vs.exposure = 0.0
    vs.gamma = 1.0
    sc.display_settings.display_device = "sRGB"
    sc.sequencer_colorspace_settings.name = "sRGB"
    im = r.image_settings
    if hasattr(im, "media_type"):
        im.media_type = "IMAGE"
    if job["output"] == "exr":
        im.file_format = "OPEN_EXR"
        im.color_mode = "RGBA"
        im.color_depth = "16"
        im.exr_codec = "ZIP"
    else:
        im.file_format = "PNG"
        im.color_mode = "RGBA" if job["transparent"] else "RGB"
        im.color_depth = "16" if job["output"] == "png16" else "8"
        im.compression = 15
    r.use_file_extension = True
    # no metadata in the files (date, time, render time, hostname...): it made byte-identical renders hash differently
    for prop in r.bl_rna.properties:
        if prop.identifier.startswith("use_stamp") and prop.type == "BOOLEAN" and not prop.is_readonly:
            setattr(r, prop.identifier, False)
    if job.get("camera"):
        cam = bpy.data.objects.get(job["camera"])
        if cam is None or cam.type != "CAMERA":
            raise Fail("E_BLENDER_CAMERA", "camera object %r not found" % job["camera"])
        sc.camera = cam
    if sc.camera is None:
        raise Fail("E_BLENDER_CAMERA", "scene has no active camera")
    return warnings


def r6(v):
    return round(float(v), 6)


def snapshot(sc, frames):
    """Scene state at a few frames: a cached description for inspection, NOT a live scene."""
    out = {"live": False, "blender": bpy.app.version_string, "frame_start": sc.frame_start, "frames": {}}
    out["objects"] = []
    for o in sc.objects:
        mats = []
        for slot in getattr(o, "material_slots", []):
            m = slot.material
            if not m:
                continue
            info = {"name": m.name}
            if m.use_nodes and m.node_tree:
                p = next((n for n in m.node_tree.nodes if n.type == "BSDF_PRINCIPLED"), None)
                if p:
                    info["base_color"] = [r6(x) for x in p.inputs["Base Color"].default_value]
                    info["metallic"] = r6(p.inputs["Metallic"].default_value)
                    info["roughness"] = r6(p.inputs["Roughness"].default_value)
            mats.append(info)
        rec = {
            "name": o.name, "id": o.get("mosio_id") or None, "type": o.type, "parent": o.parent.name if o.parent else None,
            "visible_render": not o.hide_render, "materials": mats,
            "animated": bool(o.animation_data and o.animation_data.action),
        }
        if o.type == "LIGHT":
            rec["light"] = {"type": o.data.type, "color": [r6(c) for c in o.data.color], "energy": r6(o.data.energy)}
        if o.type == "CAMERA":
            rec["camera"] = {"type": o.data.type, "lens_mm": r6(o.data.lens), "sensor_mm": r6(o.data.sensor_width), "clip": [r6(o.data.clip_start), r6(o.data.clip_end)]}
        out["objects"].append(rec)
    for k in frames:
        sc.frame_set(sc.frame_start + k)
        st = {}
        for o in sc.objects:
            loc, rot, scl = o.matrix_world.decompose()
            st[o.name] = {"position": [r6(x) for x in loc], "quaternion": [r6(rot.x), r6(rot.y), r6(rot.z), r6(rot.w)], "scale": [r6(x) for x in scl],
                          "visible": not o.hide_render}
        out["frames"][str(k)] = {"camera": sc.camera.name if sc.camera else None, "objects": st}
    out["actions"] = [{"name": a.name, "frame_range": [r6(a.frame_range[0]), r6(a.frame_range[1])]} for a in bpy.data.actions]
    return out


def export_glb(path):
    kw = dict(filepath=path, export_format="GLB", export_animations=True, export_extras=True, export_cameras=True, export_lights=True, export_apply=True, export_yup=True)
    try:
        bpy.ops.export_scene.gltf(**kw)
    except TypeError:
        bpy.ops.export_scene.gltf(filepath=path, export_format="GLB")


# ---------------------------------------------------------------------------------------------------------------
# Declarative scenes (mosio.blender-scene/1, docs/3d/BLENDER-SCENES.md). The Rust host validated and expanded the spec;
# this only applies the plan with a fixed set of operations. No project text is evaluated, there is no random input.
# ---------------------------------------------------------------------------------------------------------------
from mathutils import Euler, Quaternion, Vector  # noqa: E402


def _lin(c):
    return c / 12.92 if c <= 0.04045 else ((c + 0.055) / 1.055) ** 2.4


def rgb(h):
    return tuple(_lin(int(h[i:i + 2], 16) / 255.0) for i in (1, 3, 5))


def rgba(h):
    return rgb(h) + (1.0,)


def pair(v, default):
    """A spec Num2 (number, [a, b] or absent) as (a, b)."""
    if v is None:
        return default
    if isinstance(v, (int, float)):
        return (float(v), float(v))
    return (float(v[0]), float(v[1]))


def lerp(a, b, u):
    return a + (b - a) * u


def new_empty(sc, name, parent=None):
    o = bpy.data.objects.new(name, None)
    sc.collection.objects.link(o)
    if parent is not None:
        o.parent = parent
    return o


def mesh_bbox(objs):
    pts = [o.matrix_world @ Vector(c) for o in objs if o.type == "MESH" for c in o.bound_box]
    if not pts:
        return None
    lo = Vector((min(p.x for p in pts), min(p.y for p in pts), min(p.z for p in pts)))
    hi = Vector((max(p.x for p in pts), max(p.y for p in pts), max(p.z for p in pts)))
    return lo, hi


def principled(mat):
    mat.use_nodes = True
    nt = mat.node_tree
    p = next((n for n in nt.nodes if n.type == "BSDF_PRINCIPLED"), None)
    if p is None:
        p = nt.nodes.new("ShaderNodeBsdfPrincipled")
        out = next((n for n in nt.nodes if n.type == "OUTPUT_MATERIAL"), None) or nt.nodes.new("ShaderNodeOutputMaterial")
        nt.links.new(p.outputs["BSDF"], out.inputs["Surface"])
    return p


def set_input(mat, p, name, value):
    inp = p.inputs[name]
    for link in list(inp.links):
        mat.node_tree.links.remove(link)
    inp.default_value = value


PRINCIPLED = {
    "metallic": "Metallic", "roughness": "Roughness", "transmission": "Transmission Weight", "ior": "IOR",
    "emission_strength": "Emission Strength",
}


def apply_values(mat, vals):
    p = principled(mat)
    for k, v in vals.items():
        if k == "base_color":
            set_input(mat, p, "Base Color", rgba(v))
        elif k == "emission_color":
            set_input(mat, p, "Emission Color", rgba(v))
        else:
            set_input(mat, p, PRINCIPLED[k], float(v))


def base_name(n):
    # the same rule as bscene::base_name (a test keeps them equal)
    return n[:-4] if len(n) > 4 and n[-4] == "." and n[-3:].isascii() and n[-3:].isdigit() else n


def build_model(sc, m, plan, files, info):
    mid = m["id"]
    before = set(bpy.data.objects.keys())
    bpy.ops.import_scene.gltf(filepath=files[mid])
    new = [bpy.data.objects[n] for n in sorted(set(bpy.data.objects.keys()) - before)]
    if not new:
        raise Fail("E_BSCENE_BUILD", "model %r imported no objects" % mid)
    # the file's own animation clips are not part of a declarative scene: motion comes from the spec only
    # lights and cameras inside the file are not part of a declarative scene either
    for o in [o for o in new if o.type in ("LIGHT", "CAMERA")]:
        bpy.data.objects.remove(o, do_unlink=True)
    new = [o for o in new if o.name in bpy.data.objects]
    for o in new:
        o.animation_data_clear()
    for a in list(bpy.data.actions):
        if a.users == 0:
            bpy.data.actions.remove(a)
    root = new_empty(sc, mid + ".root")
    spin = new_empty(sc, mid + ".spin", root)
    fit = new_empty(sc, mid + ".fit", spin)
    for o in new:
        if o.parent is None or o.parent not in new:
            o.parent = fit
    bpy.context.view_layer.update()
    bb = mesh_bbox(new)
    if bb is None:
        raise Fail("E_BSCENE_BUILD", "model %r has no mesh geometry" % mid)
    lo, hi = bb
    ft = m.get("fit")
    s = 1.0
    if ft:
        dims = hi - lo
        if ft.get("size"):
            s = float(ft["size"]) / max(dims.x, dims.y, dims.z, 1e-9)
        c = (lo + hi) / 2.0
        if ft["align"] == "center":
            fit.location = -s * c
        elif ft["align"] == "floor":
            fit.location = Vector((-s * c.x, -s * c.y, -s * lo.z))
        fit.scale = (s, s, s)
    root.location = Vector(m["position"])
    root.rotation_euler = Euler([math.radians(x) for x in m["rotation_deg"]], "XYZ")
    sc_ = float(m["scale"])
    root.scale = (sc_, sc_, sc_)
    # materials: "*" first, then the named ones; a name that matches nothing is an error, not a silent no-op
    over = plan["expanded"]["materials"].get(mid, {})
    mats = []
    for o in new:
        if o.type == "MESH":
            for slot in o.material_slots:
                if slot.material and slot.material not in mats:
                    mats.append(slot.material)
    for key in sorted(over, key=lambda k: (k != "*", k)):
        hit = [mt for mt in mats if key == "*" or mt.name == key or base_name(mt.name) == key]
        if not hit:
            raise Fail("E_BSCENE_BUILD", "model %r: material override %r matches no material (has: %s)" % (mid, key, ", ".join(sorted(base_name(x.name) for x in mats))))
        for mt in hit:
            apply_values(mt, over[key])
    if not m.get("visible", True):
        for o in new:
            o.hide_render = True
            o.hide_viewport = True
    bpy.context.view_layer.update()
    wb = mesh_bbox(new)
    c = (wb[0] + wb[1]) / 2.0
    diag = (wb[1] - wb[0]).length
    info[mid] = {"center": c, "radius": max(0.45 * diag, 1e-6), "min": wb[0], "max": wb[1]}
    return {"root": root, "spin": spin, "fit": fit, "objs": new}


def explode_parts(parts, center, mode, axis):
    """World displacement direction per mesh part (its centre relative to the model centre), then the local delta each part needs."""
    meshes = [o for o in parts["objs"] if o.type == "MESH"]
    disp = {}
    for o in meshes:
        b = mesh_bbox([o])
        v = (b[0] + b[1]) / 2.0 - center
        if mode == "axis":
            k = "xyz".index(axis)
            w = Vector((0.0, 0.0, 0.0))
            w[k] = v[k]
            v = w
        disp[o.name] = v
    out = []
    for o in meshes:
        v = disp[o.name]
        p = o.parent
        while p is not None and p.name not in disp:
            p = p.parent
        if p is not None:
            v = v - disp[p.name]
        base = o.parent.matrix_world.to_3x3().inverted() if o.parent else None
        out.append((o, (base @ v) if base is not None else v))
    return out


def key_frame(obj, path, f, index=-1):
    obj.keyframe_insert(path, index=index, frame=f)


def build_spec(job):
    plan = job["plan"]
    spec = plan["spec"]
    ex = plan["expanded"]
    cv = plan["curves"]
    frames = plan["frames"]
    files = job["model_files"]
    sc = bpy.context.scene
    sc.frame_start = 1
    sc.frame_end = frames
    sc.frame_set(1)
    bpy.context.preferences.edit.keyframe_new_interpolation_type = "LINEAR"
    info = {}
    models = {}
    for m in spec["models"]:
        models[m["id"]] = build_model(sc, m, plan, files, info)

    def point(ref, fallback=None):
        """(centre, framing radius) of a Ref: a model id or a world point."""
        if isinstance(ref, str):
            i = info[ref]
            return i["center"], i["radius"]
        if ref is not None:
            return Vector(ref), (fallback[1] if fallback else 1.0)
        return fallback

    first = next(iter(info.values()), None)
    default_target = (first["center"], first["radius"]) if first else (Vector((0.0, 0.0, 0.0)), 1.0)
    light_c, light_r = point(spec["lighting"].get("target"), default_target)
    cam_spec = spec["camera"]
    look_c, look_r = point(cam_spec.get("look_at"), (light_c, light_r) if spec["lighting"].get("target") is not None else default_target)

    def direction(az, el):
        a, e = math.radians(az), math.radians(el)
        return Vector((math.sin(a) * math.cos(e), -math.cos(a) * math.cos(e), math.sin(e)))

    def aim(obj, frm, to):
        obj.rotation_euler = (to - frm).to_track_quat("-Z", "Y").to_euler()

    # ground
    g = ex.get("ground")
    if g:
        h = g["size"] / 2.0
        me = bpy.data.meshes.new("ground")
        me.from_pydata([(-h, -h, 0.0), (h, -h, 0.0), (h, h, 0.0), (-h, h, 0.0)], [], [(0, 1, 2, 3)])
        me.update()
        go = bpy.data.objects.new("ground", me)
        go.location = (0.0, 0.0, g["z"])
        sc.collection.objects.link(go)
        mt = bpy.data.materials.new("ground")
        apply_values(mt, g["material"])
        me.materials.append(mt)

    # world
    wd = ex["world"]
    w = bpy.data.worlds.new("MosioWorld")
    sc.world = w
    w.use_nodes = True
    nt = w.node_tree
    nt.nodes.clear()
    out = nt.nodes.new("ShaderNodeOutputWorld")

    def background(color, strength):
        bg = nt.nodes.new("ShaderNodeBackground")
        bg.inputs["Color"].default_value = rgba(color)
        bg.inputs["Strength"].default_value = float(strength)
        return bg

    if wd["kind"] == "color":
        nt.links.new(background(wd["color"], wd["strength"]).outputs["Background"], out.inputs["Surface"])
    else:
        tc = nt.nodes.new("ShaderNodeTexCoord")
        sep = nt.nodes.new("ShaderNodeSeparateXYZ")
        mr = nt.nodes.new("ShaderNodeMapRange")
        mr.inputs["From Min"].default_value = -1.0
        mr.inputs["From Max"].default_value = 1.0
        mr.inputs["To Min"].default_value = 0.0
        mr.inputs["To Max"].default_value = 1.0
        ramp = nt.nodes.new("ShaderNodeValToRGB")
        els = ramp.color_ramp.elements
        if wd["kind"] == "gradient":
            els[0].position, els[0].color = 0.5, rgba(wd["horizon"])
            els[1].position, els[1].color = 1.0, rgba(wd["zenith"])
        else:
            els[0].position, els[0].color = 0.0, rgba(wd["ground"])
            els[1].position, els[1].color = 1.0, rgba(wd["zenith"])
            e1 = els.new(0.47)
            e1.color = rgba(wd["ground"])
            e2 = els.new(0.5)
            e2.color = rgba(wd["horizon"])
        nt.links.new(tc.outputs["Generated"], sep.inputs["Vector"])
        nt.links.new(sep.outputs["Z"], mr.inputs["Value"])
        nt.links.new(mr.outputs["Result"], ramp.inputs["Fac"])
        sky = nt.nodes.new("ShaderNodeBackground")
        sky.inputs["Strength"].default_value = float(wd["strength"])
        nt.links.new(ramp.outputs["Color"], sky.inputs["Color"])
        if wd["visible_to_camera"]:
            nt.links.new(sky.outputs["Background"], out.inputs["Surface"])
        else:
            lp = nt.nodes.new("ShaderNodeLightPath")
            mix = nt.nodes.new("ShaderNodeMixShader")
            nt.links.new(lp.outputs["Is Camera Ray"], mix.inputs["Fac"])
            nt.links.new(sky.outputs["Background"], mix.inputs[1])
            nt.links.new(background(wd["color"], 1.0).outputs["Background"], mix.inputs[2])
            nt.links.new(mix.outputs["Shader"], out.inputs["Surface"])
    if wd.get("sun"):
        sn = wd["sun"]
        ld = bpy.data.lights.new("sun", "SUN")
        ld.energy = float(sn["energy"])
        ld.color = rgb(sn["color"])[:3]
        ld.angle = math.radians(2.0)
        so = bpy.data.objects.new("sun", ld)
        sc.collection.objects.link(so)
        d = direction(sn["azimuth_deg"], sn["elevation_deg"])
        so.location = light_c + d * 10.0 * light_r
        aim(so, so.location, light_c)

    # lights: the rig is laid out in framing radii around the lighting target
    def add_light(name, kind, pos, target, energy, color, size, spot=None):
        ld = bpy.data.lights.new(name, kind)
        ld.energy = float(energy)
        ld.color = rgb(color)[:3]
        if kind == "AREA":
            ld.shape = "SQUARE"
            ld.size = float(size)
        elif kind == "POINT" or kind == "SPOT":
            ld.shadow_soft_size = float(size) / 2.0
        if kind == "SPOT" and spot:
            ld.spot_size = math.radians(spot)
            ld.spot_blend = 0.2
        o = bpy.data.objects.new(name, ld)
        sc.collection.objects.link(o)
        o.location = pos
        aim(o, pos, target)
        return o

    for i, rl in enumerate(ex["rig_lights"]):
        pos = light_c + direction(rl["azimuth_deg"], rl["elevation_deg"]) * (rl["distance_r"] * light_r)
        add_light("rig%d" % i, "AREA", pos, light_c, rl["energy"] * light_r * light_r, rl["color"], rl["size_r"] * light_r)
    for i, cl in enumerate(spec["lighting"]["lights"]):
        tgt, _ = point(cl.get("look_at"), (light_c, light_r))
        add_light("light%d" % i, cl["kind"].upper(), Vector(cl["position"]), tgt, cl["energy"], cl["color"], cl["size_m"], cl.get("spot_deg"))

    # camera
    cd = bpy.data.cameras.new("Camera")
    cd.lens = float(cam_spec["lens_mm"])
    cd.sensor_width = float(cam_spec["sensor_mm"])
    cd.clip_start, cd.clip_end = float(cam_spec["clip"][0]), float(cam_spec["clip"][1])
    cam = bpy.data.objects.new("Camera", cd)
    sc.collection.objects.link(cam)
    sc.camera = cam
    aspect = job["width"] / float(job["height"])
    sensor = float(cam_spec["sensor_mm"])
    sh, sv = (sensor, sensor / aspect) if aspect >= 1 else (sensor * aspect, sensor)
    half = min(math.atan(sh / (2 * cd.lens)), math.atan(sv / (2 * cd.lens)))
    auto = look_r / math.sin(half) * 1.15
    path = cam_spec.get("path")
    cc = cv["camera"]

    def cam_pos(f):
        if path is None:
            if cam_spec.get("position"):
                return Vector(cam_spec["position"])
            return look_c + direction(25.0, 15.0) * auto
        if path["kind"] == "points":
            return Vector(cc["positions"][f])
        u = cc["u"][f]
        kind = path["kind"]
        if kind == "orbit":
            az, el, dist = pair(path.get("azimuth_deg"), (0.0, 360.0)), pair(path.get("elevation_deg"), (15.0, 15.0)), pair(path.get("distance"), (auto, auto))
        elif kind == "dolly":
            az, el = pair(path.get("azimuth_deg"), (0.0, 0.0)), pair(path.get("elevation_deg"), (15.0, 15.0))
            dist = pair(path.get("distance"), (auto * 1.15, auto * 0.85))
        else:
            az, el, dist = pair(path.get("azimuth_deg"), (0.0, 0.0)), (15.0, 15.0), pair(path.get("distance"), (auto, auto))
        a, d = lerp(az[0], az[1], u), lerp(dist[0], dist[1], u)
        if kind == "crane":
            hh = lerp(*pair(path.get("height"), (0.2 * look_r, 1.5 * look_r)), u)
            ar = math.radians(a)
            return look_c + Vector((math.sin(ar) * d, -math.cos(ar) * d, hh))
        return look_c + direction(a, lerp(el[0], el[1], u)) * d

    dof = cam_spec.get("dof")
    focus_pt = None
    if dof:
        cd.dof.use_dof = True
        cd.dof.aperture_fstop = float(dof["f_stop"])
        if dof.get("distance"):
            cd.dof.focus_distance = float(dof["distance"])
        else:
            focus_pt = point(dof.get("focus"), (look_c, look_r))[0]
    moving = path is not None
    cam.rotation_mode = "QUATERNION"
    for f in range(frames if moving else 1):
        pos = cam_pos(f)
        cam.location = pos
        cam.rotation_quaternion = (look_c - pos).to_track_quat("-Z", "Y")
        if focus_pt is not None:
            cd.dof.focus_distance = max((focus_pt - pos).length, 1e-4)
        if moving:
            key_frame(cam, "location", 1 + f)
            key_frame(cam, "rotation_quaternion", 1 + f)
            if focus_pt is not None:
                cd.dof.keyframe_insert("focus_distance", frame=1 + f)

    # object animation (curves were evaluated by the host, per frame). Part displacements are measured at the rest pose,
    # before any other animation moves the model
    explode = {}
    for i, a in enumerate(cv["animations"]):
        if a["kind"] == "exploded":
            explode[i] = explode_parts(models[a["model"]], info[a["model"]]["center"], a["mode"], a.get("axis") or "z")
    for i, a in enumerate(cv["animations"]):
        parts = models[a["model"]]
        if a["kind"] == "turntable":
            k = "xyz".index(a["axis"])
            for f in range(frames):
                e = list(parts["spin"].rotation_euler)
                e[k] = math.radians(a["angle_deg"][f])
                parts["spin"].rotation_euler = Euler(e, "XYZ")
                key_frame(parts["spin"], "rotation_euler", 1 + f, k)
        elif a["kind"] == "keyframes":
            root = parts["root"]
            for f in range(frames):
                if a.get("position"):
                    root.location = Vector(a["position"][f])
                    key_frame(root, "location", 1 + f)
                if a.get("rotation_deg"):
                    root.rotation_euler = Euler([math.radians(x) for x in a["rotation_deg"][f]], "XYZ")
                    key_frame(root, "rotation_euler", 1 + f)
                if a.get("scale"):
                    s = a["scale"][f][0]
                    root.scale = (s, s, s)
                    key_frame(root, "scale", 1 + f)
        else:
            rest = [(o, o.location.copy(), delta) for o, delta in explode[i]]
            for f in range(frames):
                amt = a["factor"] * a["amount"][f]
                for o, loc0, delta in rest:
                    o.location = loc0 + delta * amt
                    key_frame(o, "location", 1 + f)
            for o, loc0, _ in rest:
                o.location = loc0
    # the glTF importer may have moved the frame range (files with animation): the keyframes above are at 1 + frame
    sc.frame_start = 1
    sc.frame_end = frames
    sc.frame_set(1)
    emit("scene", models=len(models), lights=len(ex["rig_lights"]) + len(spec["lighting"]["lights"]), frames=frames)


def main():
    argv = sys.argv[sys.argv.index("--") + 1:]
    with open(argv[0], "r", encoding="utf-8") as f:
        job = json.load(f)
    t0 = time.time()
    try:
        sc = load_scene(job)
        warnings = configure(sc, job)
        ext = "exr" if job["output"] == "exr" else "png"
        emit("ready", blender=bpy.app.version_string, engine=sc.render.engine, frame_start=sc.frame_start, frame_end=sc.frame_end,
             camera=sc.camera.name, load_ms=round((time.time() - t0) * 1000, 1), warnings=warnings, gpu_backend=job.get("_gpu_backend"))
        for k in job["frames"]:
            t = time.time()
            sc.frame_set(sc.frame_start + k)
            sc.render.filepath = os.path.join(job["out_dir"], "%06d" % k)
            bpy.ops.render.render(write_still=True)
            emit("frame", frame=k, ms=round((time.time() - t) * 1000, 1), file="%06d.%s" % (k, ext))
        if job.get("snapshot"):
            n = job["frame_count"]
            snap = snapshot(sc, sorted({0, n // 2, n - 1}))
            with open(os.path.join(job["out_dir"], "scene.json"), "w", encoding="utf-8") as f:
                json.dump(snap, f, indent=1)
        if job.get("glb_proxy"):
            sc.frame_set(sc.frame_start)
            export_glb(os.path.join(job["out_dir"], "proxy.glb"))
            emit("proxy", file="proxy.glb")
        emit("done", ms=round((time.time() - t0) * 1000, 1))
    except Fail as e:
        emit("error", code=e.code, message=str(e))
        sys.exit(3)
    except Exception:
        emit("error", code="E_BLENDER_RENDER", message=traceback.format_exc(limit=6))
        sys.exit(3)


main()
