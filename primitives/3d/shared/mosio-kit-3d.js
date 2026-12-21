// mosio-kit-3d: high-level, deterministic building blocks for mosio-three scenes.
//
// Every helper is a pure function of the time `t` (seconds, from Mosio's virtual clock): camera moves, light rigs,
// product presentation, material presets and 3D text. No Math.random, no Date/performance, no requestAnimationFrame, no
// THREE.Clock, no AnimationMixer fades. A helper that animates returns a track `{ start, end, at(t) }`; `at(t)` writes the
// complete state for that instant (never "add to the previous frame"), so seeking to any frame in any order gives the same
// pixels. Docs: docs/3d/KIT.md.
//
//   import * as THREE from "three";
//   import { createStage } from "/_lib/mosio-three@0.1.0/mosio-three.js";
//   import { createKit } from "/shared/mosio-kit-3d.js";
//   const K = createKit(THREE);
//   ... inside createStage({ setup(ctx) { ... }, update(t, f, ctx) { ctx.tracks.at(t); } })

// ------------------------------------------------------------------------------------------------ errors and eases
export class KitError extends Error {
  constructor(code, message) { super(`${code}: ${message}`); this.code = code; }
}
const fail = (code, msg) => { throw new KitError(code, msg); };
const clamp01 = (x) => (x <= 0 ? 0 : x >= 1 ? 1 : x);
const lerp = (a, b, k) => a + (b - a) * k;
const TAU = Math.PI * 2;
const DEG = Math.PI / 180;

// GSAP's eases as pure functions of progress 0..1. In = f, out = 1 - f(1 - x), inOut = symmetric. Names and parameters
// follow GSAP 3: "power2.inOut", "back.out(1.7)", "elastic.out(1, 0.3)", "expo.out", "sine.inOut", "none".
const IN = {
  power1: (x) => x * x, power2: (x) => x * x * x, power3: (x) => x ** 4, power4: (x) => x ** 5,
  sine: (x) => 1 - Math.cos(x * Math.PI / 2),
  expo: (x) => (x <= 0 ? 0 : 2 ** (10 * (x - 1)) - 0.001 * (1 - x)),
  circ: (x) => 1 - Math.sqrt(1 - x * x),
};
const ALIAS = { quad: "power1", cubic: "power2", quart: "power3", quint: "power4", strong: "power4", linear: "none" };
function parametric(name, args) {
  if (name === "back") {
    const s = args[0] ?? 1.70158;
    return { in: (x) => x * x * ((s + 1) * x - s), out: (x) => { const y = x - 1; return y * y * ((s + 1) * y + s) + 1; } };
  }
  if (name === "elastic") {
    const a = Math.max(1, args[0] ?? 1), p = args[1] ?? 0.3, s = (p / TAU) * Math.asin(1 / a);
    const out = (x) => (x <= 0 ? 0 : x >= 1 ? 1 : a * 2 ** (-10 * x) * Math.sin(((x - s) * TAU) / p) + 1);
    return { in: (x) => 1 - out(1 - x), out };
  }
  if (name === "bounce") {
    const out = (x) => {
      if (x < 1 / 2.75) return 7.5625 * x * x;
      if (x < 2 / 2.75) { x -= 1.5 / 2.75; return 7.5625 * x * x + 0.75; }
      if (x < 2.5 / 2.75) { x -= 2.25 / 2.75; return 7.5625 * x * x + 0.9375; }
      x -= 2.625 / 2.75; return 7.5625 * x * x + 0.984375;
    };
    return { in: (x) => 1 - out(1 - x), out };
  }
  return null;
}
/** easeFn("power2.inOut") -> (0..1) => 0..1. A function passes through. Unknown names throw E_KIT_EASE. */
export function easeFn(spec) {
  if (typeof spec === "function") return spec;
  const s = String(spec ?? "power2.inOut").trim();
  const m = /^([a-z0-9]+)(?:\.(in|out|inOut))?(?:\(([^)]*)\))?$/i.exec(s);
  if (!m) fail("E_KIT_EASE", `unknown ease "${s}"`);
  let name = m[1], mode = m[2] || "out";
  name = ALIAS[name] || name;
  if (name === "none") return clamp01;
  const args = (m[3] || "").split(",").map((v) => v.trim()).filter(Boolean).map(Number);
  const p = parametric(name, args);
  const f = p ? p.in : IN[name];
  if (!f) fail("E_KIT_EASE", `unknown ease "${s}"`);
  const out = p ? p.out : (x) => 1 - f(1 - x);
  if (mode === "in") return (x) => f(clamp01(x));
  if (mode === "out") return (x) => out(clamp01(x));
  const half = p && p.inOut ? p.inOut : null;
  if (half) return half;
  return (x) => { x = clamp01(x); return x < 0.5 ? 0.5 * f(2 * x) : 0.5 + 0.5 * out(2 * x - 1); };
}
/** Progress of t inside [a, b] through an ease. */
export const span = (t, a, b, e = "power2.inOut") => easeFn(e)(clamp01((t - a) / Math.max(1e-9, b - a)));

function need(o, key, where) { if (o[key] === undefined) fail("E_KIT_OPTION", `${where}: "${key}" is required`); return o[key]; }
function window_(o, where) {
  const start = o.start ?? 0, end = o.end ?? (o.duration !== undefined ? start + o.duration : undefined);
  if (end === undefined) fail("E_KIT_OPTION", `${where}: give "end" or "duration"`);
  if (!(end > start)) fail("E_KIT_OPTION", `${where}: end (${end}) must be after start (${start})`);
  return { start, end };
}

// ------------------------------------------------------------------------------------------------ the kit
export function createKit(THREE) {
  const V3 = (a) => (a && a.isVector3 ? a.clone() : new THREE.Vector3(...(a || [0, 0, 0])));
  const K = { THREE, easeFn, span, KitError, VERSION: "0.1.0" };

  // ---- tracks: anything with at(t); K.tracks(...) is one object to call from update()
  K.tracks = (...list) => {
    const all = list.flat().filter(Boolean);
    return { list: all, at(t) { for (const tr of all) tr.at(t); }, get end() { return Math.max(0, ...all.map((x) => x.end ?? 0)); } };
  };

  // ============================================================================================== theme colour tokens
  // CSS custom properties of the scene (the same tokens.css the 2D primitives use), resolved to #rrggbb. color-mix(),
  // var() and named colours resolve through the browser's computed style, so a 3D material follows the theme.
  const TOKEN_DEFAULTS = { bg: "#0b1020", main: "#38bdf8", accent: "#f59e0b", text: "#f8fafc", surface: "#1a2133", "text-dim": "#a9b4c6", "text-on-accent": "#0b1020" };
  const hex2 = (n) => Math.max(0, Math.min(255, Math.round(n))).toString(16).padStart(2, "0");
  function cssColorToHex(str) {
    const s = String(str).trim();
    let m = /^#([0-9a-f]{6})$/i.exec(s); if (m) return "#" + m[1].toLowerCase();
    m = /^#([0-9a-f])([0-9a-f])([0-9a-f])$/i.exec(s); if (m) return "#" + m[1] + m[1] + m[2] + m[2] + m[3] + m[3];
    m = /^rgba?\(\s*([\d.]+)[ ,]+([\d.]+)[ ,]+([\d.]+)/i.exec(s); if (m) return "#" + hex2(+m[1]) + hex2(+m[2]) + hex2(+m[3]);
    m = /^color\(\s*srgb\s+([\d.]+)\s+([\d.]+)\s+([\d.]+)/i.exec(s); if (m) return "#" + hex2(+m[1] * 255) + hex2(+m[2] * 255) + hex2(+m[3] * 255);
    return null;
  }
  /** K.tokens() -> { get(name), has(name), all } over the page's CSS tokens. Missing tokens fall back to TOKEN_DEFAULTS. */
  K.tokens = (root = (typeof document !== "undefined" ? document.documentElement : null)) => {
    const cache = new Map();
    const probe = root ? root.ownerDocument.createElement("span") : null;
    if (probe) { probe.style.display = "none"; root.appendChild(probe); }
    const resolve = (name) => {
      if (cache.has(name)) return cache.get(name);
      let hex = null;
      if (probe) {
        probe.style.color = "";
        probe.style.color = `var(--${name})`;
        hex = cssColorToHex(getComputedStyle(probe).color);
        // an unset token leaves the inherited colour; accept it only when the token exists
        if (!getComputedStyle(root).getPropertyValue(`--${name}`).trim()) hex = null;
      }
      hex = hex || TOKEN_DEFAULTS[name] || null;
      cache.set(name, hex);
      return hex;
    };
    const api = {
      has: (name) => !!resolve(name),
      get: (name) => resolve(name) || fail("E_KIT_TOKEN", `unknown colour token "${name}" (known: ${Object.keys(TOKEN_DEFAULTS).join(", ")})`),
      /** accepts a token name ("accent"), "--accent", a CSS colour ("#aabbcc") or a THREE.Color */
      color(spec) {
        if (spec && spec.isColor) return spec.clone();
        const s = String(spec);
        const direct = cssColorToHex(s);
        if (direct) return new THREE.Color(direct);
        return new THREE.Color(api.get(s.replace(/^--/, "")));
      },
      dispose() { if (probe && probe.parentNode) probe.parentNode.removeChild(probe); },
    };
    return api;
  };

  // ============================================================================================== camera moves
  // A camera rig is a list of segments. Each segment maps u (0..1, eased) to an absolute pose { pos, look, fov? }.
  // rig.at(t) finds the last segment that has started, clamps u, and writes position, target and fov. Before the first
  // segment the camera holds its first pose; between segments it holds the previous end pose. Nothing accumulates.
  K.camera = (camera, rigOpts = {}) => {
    const segs = [];
    const base = { up: V3(rigOpts.up || [0, 1, 0]) };
    const add = (seg, o, where) => {
      const w = window_(o, where);
      const s = { ...seg, ...w, ease: easeFn(o.ease ?? "power2.inOut"), kind: where };
      if (segs.length && w.start < segs[segs.length - 1].end - 1e-9) fail("E_KIT_OVERLAP", `${where}: starts at ${w.start}s, before the previous move ends (${segs[segs.length - 1].end}s)`);
      segs.push(s);
      return rig;
    };
    const lerpV = (a, b, k) => new THREE.Vector3(lerp(a.x, b.x, k), lerp(a.y, b.y, k), lerp(a.z, b.z, k));
    const pair = (v, where) => (Array.isArray(v) && Array.isArray(v[0]) ? [V3(v[0]), V3(v[1])] : (v === undefined ? fail("E_KIT_OPTION", `${where}: missing`) : [V3(v), V3(v)]));
    const num2 = (v, d) => (Array.isArray(v) ? v : [v ?? d, v ?? d]);
    const rig = {
      camera, segments: segs,
      /** orbit around target: azimuth/elevation in degrees (azimuth 0 = +z axis), radius metres. Each may be a number or [from, to]. */
      orbit(o) {
        const tgt = V3(o.target), az = num2(o.azimuth, 0), el = num2(o.elevation, 12), r = num2(need(o, "radius", "orbit"), 1), fov = o.fov === undefined ? null : num2(o.fov);
        return add({ pose(u) {
          const a = lerp(az[0], az[1], u) * DEG, e = lerp(el[0], el[1], u) * DEG, rr = lerp(r[0], r[1], u);
          return { pos: new THREE.Vector3(Math.sin(a) * Math.cos(e) * rr, Math.sin(e) * rr, Math.cos(a) * Math.cos(e) * rr).add(tgt), look: tgt, fov: fov ? lerp(fov[0], fov[1], u) : null };
        } }, o, "orbit");
      },
      /** slide the camera along a straight line, looking at a fixed point (or a look pair): from/to are positions */
      dolly(o) {
        const [p0, p1] = [V3(need(o, "from", "dolly")), V3(need(o, "to", "dolly"))], [l0, l1] = pair(o.look ?? [0, 0, 0], "dolly.look"), fov = o.fov === undefined ? null : num2(o.fov);
        return add({ pose: (u) => ({ pos: lerpV(p0, p1, u), look: lerpV(l0, l1, u), fov: fov ? lerp(fov[0], fov[1], u) : null }) }, o, "dolly");
      },
      /** push in toward target: closes `amount` (0..1) of the distance from `from`; optional fov = [a, b] */
      pushIn(o) {
        const tgt = V3(o.target), p0 = V3(need(o, "from", "pushIn")), amount = o.amount ?? 0.35, fov = o.fov === undefined ? null : num2(o.fov);
        return add({ pose: (u) => ({ pos: lerpV(p0, tgt, amount * u), look: tgt, fov: fov ? lerp(fov[0], fov[1], u) : null }) }, o, "pushIn");
      },
      /** crane: rise (or sink) on a vertical arc around target. height = [y0, y1] camera height, radius = horizontal distance, lookY = [y0, y1] */
      crane(o) {
        const tgt = V3(o.target), h = num2(need(o, "height", "crane")), r = num2(need(o, "radius", "crane")), az = num2(o.azimuth, 0), ly = num2(o.lookY, tgt.y);
        return add({ pose(u) {
          const a = lerp(az[0], az[1], u) * DEG, rr = lerp(r[0], r[1], u);
          return { pos: new THREE.Vector3(tgt.x + Math.sin(a) * rr, lerp(h[0], h[1], u), tgt.z + Math.cos(a) * rr), look: new THREE.Vector3(tgt.x, lerp(ly[0], ly[1], u), tgt.z), fov: null };
        } }, o, "crane");
      },
      /** follow a Catmull-Rom spline through `points` at constant speed. look: fixed point, or `lookPoints` (a second spline), or lookAhead (0..1 of the path) */
      followPath(o) {
        const pts = (need(o, "points", "followPath")).map(V3);
        if (pts.length < 2) fail("E_KIT_OPTION", "followPath: needs at least 2 points");
        const curve = new THREE.CatmullRomCurve3(pts, !!o.closed, o.curve || "centripetal", o.tension ?? 0.5);
        curve.arcLengthDivisions = 400;
        const lookCurve = o.lookPoints ? new THREE.CatmullRomCurve3(o.lookPoints.map(V3), false, "centripetal") : null;
        if (lookCurve) lookCurve.arcLengthDivisions = 400;
        const fixed = o.look ? V3(o.look) : null, ahead = o.lookAhead ?? 0.04, fov = o.fov === undefined ? null : num2(o.fov);
        return add({ curve, pose(u) {
          const pos = curve.getPointAt(clamp01(u));
          const look = lookCurve ? lookCurve.getPointAt(clamp01(u)) : fixed || curve.getPointAt(clamp01(u + ahead));
          return { pos, look, fov: fov ? lerp(fov[0], fov[1], u) : null };
        } }, o, "followPath");
      },
      get start() { return segs.length ? segs[0].start : 0; },
      get end() { return segs.length ? segs[segs.length - 1].end : 0; },
      poseAt(t) {
        if (!segs.length) fail("E_KIT_OPTION", "camera rig has no moves");
        let seg = segs[0];
        for (const s of segs) if (s.start <= t + 1e-9) seg = s;
        const u = seg.ease(clamp01((t - seg.start) / (seg.end - seg.start)));
        return seg.pose(u);
      },
      at(t) {
        const p = rig.poseAt(t);
        camera.up.copy(base.up);
        camera.position.copy(p.pos);
        camera.lookAt(p.look);
        if (p.fov !== null && p.fov !== undefined && Math.abs(camera.fov - p.fov) > 1e-9) { camera.fov = p.fov; camera.updateProjectionMatrix(); }
        camera.updateMatrixWorld(true);
      },
    };
    return rig;
  };

  // ============================================================================================== lighting rigs
  // Each rig is one call: K.lights.studio(ctx, opts) etc. `ctx` is the createStage setup context (scene, id, renderer).
  // opts: target [x,y,z], size (radius in metres of the thing being lit; distances scale with it), intensity (master
  // multiplier), shadows (default true), shadowMap (px, default 2048), colors (token names or CSS colours).
  // Shadow defaults: PCF-soft map from stage `shadows: true`, frustum fitted to `size`, bias -0.0005, normalBias 0.02 x size.
  const lights = {};
  K.lights = lights;
  function shadowSetup(light, size, o, far) {
    light.castShadow = o.shadows !== false;
    if (!light.castShadow) return;
    const m = o.shadowMap || 2048, c = light.shadow.camera, f = size * 1.8;
    light.shadow.mapSize.set(m, m);
    light.shadow.bias = o.shadowBias ?? -0.0005;
    light.shadow.normalBias = o.shadowNormalBias ?? 0.02 * size;
    light.shadow.radius = o.shadowRadius ?? 3;
    if (light.isDirectionalLight) Object.assign(c, { left: -f, right: f, top: f, bottom: -f, near: size * 0.1, far });
    if (light.isSpotLight) { c.near = size * 0.2; c.far = far; }
    c.updateProjectionMatrix();
  }
  function rigBase(ctx, name, o) {
    const size = o.size ?? 1, target = V3(o.target ?? [0, size * 0.5, 0]), tk = o.tokens || K.tokens();
    const group = new THREE.Group(); group.name = `rig-${name}`;
    const color = (spec, fallback) => tk.color(spec ?? fallback);
    const place = (light, id, dir, dist) => { light.position.copy(target).addScaledVector(V3(dir).normalize(), dist * size); light.target?.position.copy(target); group.add(light); if (light.target) group.add(light.target); light.name = id; ctx.id?.(light, `light/${id}`); return light; };
    const i = o.intensity ?? 1;
    return { size, target, group, color, place, i, add: () => { ctx.scene.add(group); return group; } };
  }
  /** studio 3-point: warm key (shadow), cool fill, rim from behind, soft hemisphere ambient */
  lights.studio = (ctx, o = {}) => {
    const b = rigBase(ctx, "studio", o), d = 6 * b.size;
    const key = b.place(new THREE.DirectionalLight(b.color(o.keyColor, "text"), 3.0 * b.i), "key", [-1, 1.35, 1.1], 6);
    const fill = b.place(new THREE.DirectionalLight(b.color(o.fillColor, "main"), 0.9 * b.i), "fill", [1.4, 0.45, 1], 6);
    const rim = b.place(new THREE.DirectionalLight(b.color(o.rimColor, "main"), 2.2 * b.i), "rim", [0.6, 0.9, -1.4], 6);
    const amb = new THREE.HemisphereLight(b.color(o.skyColor, "text"), b.color(o.groundColor, "bg"), 0.25 * b.i); amb.name = "ambient"; b.group.add(amb); ctx.id?.(amb, "light/ambient");
    shadowSetup(key, b.size, o, d * 2);
    return Object.assign(b.add(), { key, fill, rim, ambient: amb });
  };
  /** softbox product: large rect-area lights (overhead + two strips) and one soft overhead shadow caster. Async (loads the LTC tables). */
  lights.softbox = async (ctx, o = {}) => {
    const { RectAreaLightUniformsLib } = await ctx.addon("lights/RectAreaLightUniformsLib.js");
    RectAreaLightUniformsLib.init();
    const b = rigBase(ctx, "softbox", o), s = b.size;
    const mk = (id, col, int, w, h, dir, dist) => {
      const l = new THREE.RectAreaLight(b.color(col, "text"), int * b.i, w * s, h * s);
      b.place(l, id, dir, dist); l.lookAt(b.target); return l;
    };
    const top = mk("top", o.topColor, 5, 3.2, 2.0, [0, 1, 0.15], 3.2);
    const left = mk("left", o.leftColor, 4, 0.9, 2.6, [-1, 0.25, 0.6], 3);
    const right = mk("right", o.rightColor ?? "main", 3, 0.9, 2.6, [1, 0.25, 0.4], 3);
    const shadow = b.place(new THREE.DirectionalLight(b.color(o.topColor, "text"), 0.9 * b.i), "shadow", [-0.2, 1, 0.3], 6);
    shadowSetup(shadow, s, { shadowRadius: 8, ...o }, 12 * s);
    const amb = new THREE.HemisphereLight(b.color("text"), b.color("bg"), 0.18 * b.i); amb.name = "ambient"; b.group.add(amb); ctx.id?.(amb, "light/ambient");
    return Object.assign(b.add(), { top, left, right, shadow, ambient: amb });
  };
  /** dramatic rim: two strong coloured edge lights from behind, a dim key, a hard spot shadow */
  lights.rim = (ctx, o = {}) => {
    const b = rigBase(ctx, "rim", o), s = b.size, dist = 5;
    const cd = dist * dist * s * s; // spot candela with decay 2: lux at the target ~ intensity
    const spot = (id, col, lux, dir) => { const l = new THREE.SpotLight(b.color(col), lux * cd * b.i, dist * s * 3, 0.5, 0.85, 2); return b.place(l, id, dir, dist); };
    const rimL = spot("rim-left", o.rimColor ?? "main", 9, [-1.2, 0.7, -1.2]);
    const rimR = spot("rim-right", o.rimColor2 ?? "accent", 7, [1.2, 0.5, -1.2]);
    const key = b.place(new THREE.DirectionalLight(b.color(o.keyColor, "text"), 0.45 * b.i), "key", [0.4, 0.8, 1.2], 6);
    shadowSetup(rimL, s, o, dist * s * 3);
    const amb = new THREE.HemisphereLight(b.color("main"), b.color("bg"), 0.06 * b.i); amb.name = "ambient"; b.group.add(amb); ctx.id?.(amb, "light/ambient");
    return Object.assign(b.add(), { rimLeft: rimL, rimRight: rimR, key, ambient: amb });
  };
  /** daylight: warm sun (azimuth/elevation degrees) with a large shadow frustum, sky/ground hemisphere; background: true sets a sky colour */
  lights.daylight = (ctx, o = {}) => {
    const b = rigBase(ctx, "daylight", o), s = b.size, az = (o.azimuth ?? -35) * DEG, el = (o.elevation ?? 48) * DEG;
    const dir = [Math.sin(az) * Math.cos(el), Math.sin(el), Math.cos(az) * Math.cos(el)];
    const sun = b.place(new THREE.DirectionalLight(b.color(o.sunColor ?? "#fff3e0"), 3.4 * b.i), "sun", dir, 8);
    const sky = new THREE.HemisphereLight(b.color(o.skyColor ?? "#bcd8ff"), b.color(o.groundColor ?? "#8a8070"), 0.9 * b.i); sky.name = "sky"; b.group.add(sky); ctx.id?.(sky, "light/sky");
    shadowSetup(sun, s * 1.6, { shadowRadius: 2, ...o }, 20 * s);
    if (o.background) ctx.scene.background = b.color(o.skyColor ?? "#bcd8ff");
    return Object.assign(b.add(), { sun, sky });
  };
  /** ground disc under the product. shadowOnly: transparent catcher that only shows the shadow (for a backdrop colour). */
  K.floor = (ctx, o = {}) => {
    const tk = o.tokens || K.tokens(), r = o.radius ?? 3;
    const mat = o.shadowOnly ? new THREE.ShadowMaterial({ opacity: o.opacity ?? 0.35 }) : new THREE.MeshStandardMaterial({ color: tk.color(o.color ?? "surface"), roughness: o.roughness ?? 0.85, metalness: 0 });
    const m = new THREE.Mesh(new THREE.CircleGeometry(r, 96), mat);
    m.rotation.x = -Math.PI / 2; m.position.y = o.y ?? 0; m.receiveShadow = true; m.name = "floor";
    ctx.scene.add(ctx.id ? ctx.id(m, o.id || "stage/floor") : m);
    return m;
  };

  // ============================================================================================== material presets
  // K.materials(tokens) -> presets. `color` takes a token name ("accent"), a CSS colour or a THREE.Color. Presets return a
  // fresh material each call, so one preset can colour many parts without sharing mutable state.
  K.materials = (tokens) => {
    const tk = tokens || K.tokens();
    const P = THREE.MeshPhysicalMaterial;
    return {
      /** matte plastic: soft clearcoat, medium roughness */
      plastic: (color = "main", o = {}) => new P({ color: tk.color(color), roughness: o.roughness ?? 0.52, metalness: 0, clearcoat: o.clearcoat ?? 0.25, clearcoatRoughness: 0.4 }),
      /** brushed metal: anisotropic highlight (direction set by `angle`, degrees), medium-low roughness */
      metal: (color = "text-dim", o = {}) => new P({ color: tk.color(color), metalness: 1, roughness: o.roughness ?? 0.36, anisotropy: o.anisotropy ?? 0.85, anisotropyRotation: (o.angle ?? 0) * DEG }),
      /** glass: transmissive, slightly tinted, thin */
      glass: (color = "text", o = {}) => new P({ color: tk.color(color), metalness: 0, roughness: o.roughness ?? 0.04, transmission: 1, thickness: o.thickness ?? 0.02, ior: o.ior ?? 1.5, attenuationColor: tk.color(o.tint ?? color), attenuationDistance: o.attenuationDistance ?? 1.2, specularIntensity: 1 }),
      /** clay: very rough, a little sheen, no clearcoat */
      clay: (color = "accent", o = {}) => new P({ color: tk.color(color), roughness: o.roughness ?? 0.94, metalness: 0, sheen: o.sheen ?? 0.35, sheenRoughness: 0.8, sheenColor: tk.color(o.sheenColor ?? color) }),
      /** emissive accent: self-lit colour; intensity drives how bright it reads (no bloom pass: keep it 1.5..4) */
      emissive: (color = "accent", o = {}) => new P({ color: tk.color(o.base ?? "bg"), roughness: 0.4, metalness: 0, emissive: tk.color(color), emissiveIntensity: o.intensity ?? 2.2 }),
    };
  };

  // ============================================================================================== product presentation
  const pose = (obj) => ({ pos: obj.position.clone(), rot: obj.rotation.clone(), scale: obj.scale.clone() });

  /** turntable: yaw around `axis`. Either `turns` over [start, end] (eased), or `dps` degrees per second from `start` (linear, no end). */
  K.turntable = (obj, o = {}) => {
    const axis = o.axis || "y", phase = (o.phase ?? 0) * DEG, base = obj.rotation[axis], start = o.start ?? 0;
    if (o.dps !== undefined) return { start, end: Infinity, at(t) { obj.rotation[axis] = base + phase + o.dps * DEG * Math.max(0, t - start); } };
    const w = window_(o, "turntable"), e = easeFn(o.ease ?? "none"), turns = o.turns ?? 1;
    return { ...w, at(t) { obj.rotation[axis] = base + phase + turns * TAU * e(clamp01((t - w.start) / (w.end - w.start))); } };
  };

  /**
   * exploded view: parts move outward along the direction from the assembly's centre to each part's bounding-box centre.
   * parts: array of objects (default: root's children). Directions come from the rest pose, measured once at creation.
   * distance: metres of the biggest displacement (default 0.6 x assembly diagonal); axes weight x/y/z; stagger seconds between
   * parts (outermost first by default, order: "outward" | "inward" | "index"); collapse: { start, end } returns to rest.
   */
  K.exploded = (root, o = {}) => {
    root.updateWorldMatrix(true, true);
    const parts = (o.parts || root.children).map((p) => (typeof p === "string" ? root.getObjectByName(p) || fail("E_KIT_PART", `no part named "${p}"`) : p));
    if (!parts.length) fail("E_KIT_PART", "exploded: no parts");
    const box = parts.map((p) => new THREE.Box3().setFromObject(p));
    const whole = new THREE.Box3(); for (const b of box) whole.union(b);
    const centre = whole.getCenter(new THREE.Vector3()), diag = whole.getSize(new THREE.Vector3()).length();
    const dist = o.distance ?? 0.6 * diag, ax = V3(o.axes || [1, 1, 1]);
    const items = parts.map((p, i) => {
      const c = box[i].getCenter(new THREE.Vector3()), dir = c.sub(centre).multiply(ax);
      const reach = dir.length();
      if (reach < 1e-6 * Math.max(diag, 1e-6)) dir.set(0, 0, 1); // a part at the exact centre moves toward the viewer's +z
      dir.normalize();
      return { p, i, reach, dir, base: p.position.clone() };
    });
    const maxReach = Math.max(1e-9, ...items.map((m) => m.reach));
    for (const m of items) {
      const k = (o.scaleByReach ?? true) ? 0.5 + 0.5 * (m.reach / maxReach) : 1, off = m.dir.clone().multiplyScalar(dist * k);
      const par = m.p.parent || root, w0 = m.p.getWorldPosition(new THREE.Vector3()), w1 = w0.clone().add(off);
      m.offset = par.worldToLocal(w1).sub(par.worldToLocal(w0.clone()));
    }
    const order = o.order || "outward";
    const ranked = [...items].sort((a, b) => (order === "index" ? a.i - b.i : order === "inward" ? a.reach - b.reach || a.i - b.i : b.reach - a.reach || a.i - b.i));
    ranked.forEach((m, r) => { m.rank = r; });
    const stagger = o.stagger ?? 0.06, e = easeFn(o.ease ?? "power3.inOut");
    const out = window_(o, "exploded"), back = o.collapse ? window_(o.collapse, "exploded.collapse") : null;
    const lag = Math.max(0, items.length - 1) * stagger;
    const phase = (t, w, m) => { const dur = Math.max(1e-6, w.end - w.start - lag); return e(clamp01((t - w.start - m.rank * stagger) / dur)); };
    return {
      start: out.start, end: back ? back.end : out.end, items, distance: dist, centre,
      amountOf(t, m) { return phase(t, out, m) * (back ? 1 - phase(t, back, m) : 1); },
      /** set an explicit 0..1 amount for every part (no stagger): for hand-driven scenes */
      set(a) { for (const m of items) m.p.position.copy(m.base).addScaledVector(m.offset, a); },
      at(t) { for (const m of items) m.p.position.copy(m.base).addScaledVector(m.offset, this.amountOf(t, m)); },
    };
  };

  /**
   * float and settle: the object bobs gently (float) until settleAt, then a critically-damped-ish spring brings it to rest.
   * Closed form of t only. height: bob amplitude (m); hz: bob frequency; drop: starts this far above rest and falls in during [start, start+dropTime].
   */
  K.floatSettle = (obj, o = {}) => {
    const base = obj.position.clone(), start = o.start ?? 0, settleAt = need(o, "settleAt", "floatSettle"), h = o.height ?? 0.02, hz = o.hz ?? 0.6, damp = o.damping ?? 4.5;
    const drop = o.drop ?? 0, dropTime = o.dropTime ?? 0.9, de = easeFn(o.dropEase ?? "power3.out"), sway = (o.sway ?? 3) * DEG;
    return {
      start, end: settleAt + 3 / damp,
      at(t) {
        if (t < start) { obj.position.copy(base); obj.position.y += drop; return; }
        const w = TAU * hz, fall = drop * (1 - de(clamp01((t - start) / dropTime)));
        let y, rx;
        if (t <= settleAt) { y = h * Math.sin(w * (t - start)); rx = Math.sin(w * (t - start) * 0.7 + 1); }
        else {
          const s = t - settleAt, yS = h * Math.sin(w * (settleAt - start)), vS = h * w * Math.cos(w * (settleAt - start));
          y = Math.exp(-damp * s) * (yS + (vS + damp * yS) * s); // critically damped from (yS, vS) to rest: continuous in value and velocity
          rx = Math.exp(-damp * s) * Math.sin(w * (settleAt - start) * 0.7 + 1);
        }
        obj.position.set(base.x, base.y + y + fall, base.z);
        obj.rotation.x = (o.baseRotX ?? 0) + sway * rx * 0.5;
      },
    };
  };

  /** reveal from below: the object rises out of the floor plane (clipped at floorY) (clipped at floorY); `scaleFrom` also grows it */
  K.revealFromBelow = (ctx, obj, o = {}) => {
    const w = window_(o, "revealFromBelow"), e = easeFn(o.ease ?? "power3.out"), b = pose(obj);
    const bbox = new THREE.Box3().setFromObject(obj), h = bbox.max.y - bbox.min.y, rise = o.distance ?? h * 1.05;
    const floorY = o.floorY ?? bbox.min.y, clip = o.clip !== false;
    const plane = new THREE.Plane(new THREE.Vector3(0, 1, 0), -floorY);
    if (clip) {
      if (ctx.renderer) ctx.renderer.localClippingEnabled = true;
      obj.traverse((m) => { if (m.isMesh) for (const mat of [].concat(m.material)) { mat.clippingPlanes = [plane]; mat.clipShadows = true; } });
    }
    const from = o.scaleFrom ?? 1;
    return { ...w, at(t) {
      const k = e(clamp01((t - w.start) / (w.end - w.start)));
      obj.position.copy(b.pos); obj.position.y -= rise * (1 - k);
      obj.scale.copy(b.scale).multiplyScalar(lerp(from, 1, k));
      obj.visible = t >= w.start - 1e-9 || o.hideBefore === false;
    } };
  };

  /** appear: generic entrance for any object (text, logos): rise + scale from + optional tilt, eased by a GSAP name */
  K.appear = (obj, o = {}) => {
    const w = window_(o, "appear"), e = easeFn(o.ease ?? "back.out(1.4)"), b = pose(obj), rise = o.rise ?? 0.15, s0 = o.scaleFrom ?? 0.85, tilt = (o.tilt ?? 0) * DEG;
    const exit = o.exit ? window_(o.exit, "appear.exit") : null, ee = easeFn(o.exit?.ease ?? "power2.in");
    return { start: w.start, end: exit ? exit.end : w.end, at(t) {
      const k = e(clamp01((t - w.start) / (w.end - w.start))), x = exit ? ee(clamp01((t - exit.start) / (exit.end - exit.start))) : 0, v = k * (1 - x);
      obj.visible = v > 1e-4;
      obj.position.set(b.pos.x, b.pos.y - rise * (1 - k) + (o.exit ? (o.exit.rise ?? rise * 0.5) * x : 0), b.pos.z);
      obj.scale.copy(b.scale).multiplyScalar(lerp(s0, 1, k) * (1 - 0.1 * x));
      obj.rotation.x = b.rot.x + tilt * (1 - k);
    } };
  };

  // ============================================================================================== 3D text
  // Extruded text from a three.js typeface JSON that the project declares in "assets". The repo ships generated ASCII subsets of
  // Inter (primitives/3d/fonts/inter-{bold,extrabold}.typeface.json, SIL OFL; made by scripts/gen-typeface.py). three's TTFLoader
  // is not used: it imports opentype.js from a CDN, and pages have no network.
  const fontCache = new Map();
  async function loadFont(ctx, url) {
    if (!fontCache.has(url)) {
      fontCache.set(url, (async () => {
        const { Font } = await ctx.addon("loaders/FontLoader.js");
        const res = await fetch(url).catch(() => null);
        if (!res || !res.ok) { ctx.host?.fail?.("E_ASSET_MISSING", `3D text font ${url} could not be loaded`); fail("E_ASSET_MISSING", `3D text font ${url}`); }
        return new Font(await res.json());
      })());
    }
    return fontCache.get(url);
  }
  /**
   * K.text3d(ctx, { text, font: "/assets/fonts/inter-bold.typeface.json", size, depth, bevel, material, align, id })
   * size = em height in metres; depth = extrusion; bevel = fraction of size; align left|center|right. Returns a Mesh
   * (origin at the text's alignment point, centred vertically) with userData.bounds {width,height}. ASCII only.
   */
  K.text3d = async (ctx, o = {}) => {
    const text = need(o, "text", "text3d"), font = await loadFont(ctx, o.font || "/assets/fonts/inter-bold.typeface.json");
    const { TextGeometry } = await ctx.addon("geometries/TextGeometry.js");
    const size = o.size ?? 0.3, bev = (o.bevel ?? 0.04) * size;
    const geo = new TextGeometry(String(text), { font, size, depth: o.depth ?? size * 0.28, curveSegments: o.curveSegments ?? 6, bevelEnabled: bev > 0, bevelThickness: bev, bevelSize: bev * 0.8, bevelSegments: 2 });
    geo.computeBoundingBox();
    const bb = geo.boundingBox, w = bb.max.x - bb.min.x, h = bb.max.y - bb.min.y, align = o.align || "center";
    const dx = align === "left" ? -bb.min.x : align === "right" ? -bb.max.x : -(bb.min.x + w / 2);
    geo.translate(dx, -(bb.min.y + h / 2), -(bb.max.z + bb.min.z) / 2);
    const mat = o.material || K.materials(o.tokens).plastic(o.color || "text");
    const mesh = new THREE.Mesh(geo, mat);
    mesh.castShadow = o.castShadow ?? true; mesh.receiveShadow = false; mesh.name = o.name || "text3d";
    mesh.userData.bounds = { width: w, height: h };
    return o.id && ctx.id ? ctx.id(mesh, o.id) : mesh;
  };

  return K;
}
