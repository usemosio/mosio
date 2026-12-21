// mosio-three: frame-driven Three.js adapter for Mosio (served at /_lib/mosio-three@0.1.0/mosio-three.js).
//
// Contract (docs/3d/THREE-ADAPTER.md):
// - Time comes only from Mosio: update(t, frame) is called synchronously from __mosio.onSeek with t = frame / fps.
//   No requestAnimationFrame, no Clock, no wall clock. The scene is rendered once per seek, then Mosio captures it.
// - Everything the first frame needs (models, textures, environment maps, shader programs) is loaded inside
//   setup(), which runs under a frame-ready handle, so the barrier waits for it or fails with a typed error.
// - Animation clips are evaluated absolutely (weight + time set per frame), so random seeks give the same state
//   as sequential playback. THREE.AnimationMixer fades are NOT used because they are history dependent.
// - Simulations run with a fixed step from t = 0 with periodic snapshots (ctx.simulation), seeded RNG inside.
// - Backend is explicit: "webgl" (WebGLRenderer, baseline) or "webgpu" (WebGPURenderer, WebGPU backend only).
//   A missing WebGPU adapter is a typed failure (E_BACKEND_UNAVAILABLE), never a silent switch to WebGL2.
//   "webgl2-node" = WebGPURenderer with forceWebGL (TSL/node materials on WebGL2), chosen explicitly.
// - Without the Mosio runtime (plain browser) the same scene runs in live mode: a small host drives time from
//   requestAnimationFrame or from postMessage({type:"mosio:seek", frame}) for interactive preview.
import * as THREE_BASE from "three";

export const VERSION = "0.1.0";
const BACKENDS = ["webgl", "webgpu", "webgl2-node"];

// ---------------------------------------------------------------- host (Mosio runtime or live preview shim)
function liveHost() {
  const params = new URLSearchParams(location.search);
  const fps = +(params.get("fps") || 30);
  const seekFns = [];
  const handles = new Map();
  let frame = 0, playing = params.get("autoplay") !== "0", t0 = null, f0 = 0, raf = 0;
  const realRAF = window.requestAnimationFrame.bind(window);
  const seek = (f) => { frame = Math.max(0, Math.floor(f)); for (const fn of seekFns) fn(frame / fps, frame); post({ type: "mosio:frame", frame }); };
  const post = (m) => { try { if (window.parent !== window) window.parent.postMessage(m, "*"); } catch (_) { /* cross-origin parent */ } };
  const tick = (now) => {
    if (!playing) return;
    if (t0 === null) { t0 = now; f0 = frame; }
    const f = f0 + Math.floor(((now - t0) / 1000) * fps);
    if (f !== frame && !handles.size) seek(f);
    raf = realRAF(tick);
  };
  window.addEventListener("message", (e) => {
    if (e.source !== window.parent || window.parent === window) return; // only the embedding page drives time
    const m = e.data || {};
    if (m.type === "mosio:seek") { playing = false; seek(m.frame); }
    else if (m.type === "mosio:play") { playing = true; t0 = null; raf = realRAF(tick); }
    else if (m.type === "mosio:pause") { playing = false; }
  });
  return {
    live: true, fps, seed: +(params.get("seed") || 1),
    get frame() { return frame; }, get time() { return frame / fps; },
    onSeek(fn) { seekFns.push(fn); fn(frame / fps, frame); },
    delayFrame(label) { const l = String(label); handles.set(l, true); return { done: () => { handles.delete(l); if (!handles.size) { post({ type: "mosio:ready", fps }); if (playing) raf = realRAF(tick); } } }; },
    fail(code, detail) { console.error(code, detail); post({ type: "mosio:error", code, detail }); },
    random: Math.random,
  };
}
// timing marks (performance.mark only: no effect on pixels or state); the first-attach bench reads the mosio3d:* ones
const mk = (n) => { try { performance.mark("mosio3d:" + n); } catch (_) { /* no performance timeline */ } };
mk("module");
const host = () => window.__mosio || (window.__mosioLive ||= liveHost());

/**
 * Opt-in preview speed-up (`__MOSIO_CFG.texMax`, set by a preview origin that was asked for it; never by a render):
 * an image larger than `max` on its long side is resampled (high quality, off the main thread) before it is uploaded.
 * This changes pixels, so renders never set it.
 */
async function capTexture(tex, max) {
  const img = tex.image, w = img && img.width, h = img && img.height;
  if (!w || !h || typeof ImageBitmap === "undefined" || !(img instanceof ImageBitmap) || Math.max(w, h) <= max) return;
  const k = max / Math.max(w, h);
  try {
    const bm = await createImageBitmap(img, { resizeWidth: Math.max(1, Math.round(w * k)), resizeHeight: Math.max(1, Math.round(h * k)), resizeQuality: "high", premultiplyAlpha: "none", colorSpaceConversion: "none" });
    tex.source.data = bm;
    img.close();
  } catch (_) { /* keep the full-size image */ }
}

// ---------------------------------------------------------------- baked RoomEnvironment PMREM (software GPU only)
// RoomEnvironment through PMREMGenerator costs ~0.9 s on the software GPU (SwiftShader) at every page load, for the same
// result each time. For that exact setup (three revision, Chromium major, 256 px, sigma 0.04, SwiftShader) the filtered
// cube is shipped as room-env-pmrem.json (scripts/3d-bake-room-env.mjs writes it, and --verify proves it still equals what
// the live path computes) and uploaded instead. Anything else (a real GPU, another three or Chromium, a missing file, any
// failure before the first GL call) takes the live path, so pixels are the same either way.
const ROOM_ENV_URL = new URL("./room-env-pmrem.json", import.meta.url);
async function bakedRoomEnv(THREE, renderer) {
  if (window.__mosio3dNoBake) return null;
  const gl = renderer.getContext();
  const dbg = gl.getExtension("WEBGL_debug_renderer_info");
  if (!/swiftshader/i.test(String(dbg ? gl.getParameter(dbg.UNMASKED_RENDERER_WEBGL) : ""))) return null;
  let meta, bytes;
  try {
    const r = await fetch(ROOM_ENV_URL);
    if (!r.ok) return null;
    const j = await r.json();
    meta = j.meta;
    const raw = Uint8Array.from(atob(j.data), (c) => c.charCodeAt(0));
    bytes = new Uint8Array(await new Response(new Blob([raw]).stream().pipeThrough(new DecompressionStream("deflate-raw"))).arrayBuffer());
  } catch (_) { return null; }
  const chrome = (/Chrome\/(\d+)/.exec(navigator.userAgent) || [])[1];
  if (!meta || meta.three !== THREE.REVISION || meta.chrome !== chrome || meta.size !== 256 || meta.sigma !== 0.04 || !renderer.initRenderTarget || !renderer.state || !renderer.properties) return null;
  const gen = new THREE.PMREMGenerator(renderer);
  let rt;
  try { gen._setSize(meta.size); rt = gen._allocateTarget(); } catch (_) { gen.dispose(); return null; }
  gen.dispose();
  const lods = rt.texture.mipmaps.length;
  let need = 0;
  for (let l = 0; l < lods; l++) need += 6 * (meta.size >> l) * (meta.size >> l) * 8;
  if (lods !== meta.lods || bytes.length !== need) { rt.dispose(); return null; }
  renderer.initRenderTarget(rt);
  const tex = renderer.properties.get(rt.texture).__webglTexture;
  if (!tex) { rt.dispose(); return null; }
  const st = renderer.state;
  st.activeTexture(gl.TEXTURE0);
  st.bindTexture(gl.TEXTURE_CUBE_MAP, tex);
  st.pixelStorei(gl.UNPACK_FLIP_Y_WEBGL, false);
  st.pixelStorei(gl.UNPACK_PREMULTIPLY_ALPHA_WEBGL, false);
  st.pixelStorei(gl.UNPACK_ALIGNMENT, 4);
  let off = 0;
  for (let l = 0; l < lods; l++) {
    const w = meta.size >> l, n = w * w * 4;
    for (let f = 0; f < 6; f++) {
      gl.texSubImage2D(gl.TEXTURE_CUBE_MAP_POSITIVE_X + f, l, 0, 0, w, w, gl.RGBA, gl.HALF_FLOAT, new Uint16Array(bytes.buffer, bytes.byteOffset + off, n));
      off += n * 2;
    }
  }
  st.unbindTexture();
  return rt;
}

// ---------------------------------------------------------------- deterministic RNG (mulberry32, state is a number)
export function rng(seed) {
  let s = seed >>> 0;
  const next = () => { s = (s + 0x6D2B79F5) >>> 0; let x = s; x = Math.imul(x ^ (x >>> 15), x | 1); x ^= x + Math.imul(x ^ (x >>> 7), x | 61); return ((x ^ (x >>> 14)) >>> 0) / 4294967296; };
  return { next, get state() { return s; }, set state(v) { s = v >>> 0; }, range: (a, b) => a + (b - a) * next() };
}
function hashString(str, seed) {
  let h = (seed ^ 0x811c9dc5) >>> 0;
  for (let i = 0; i < str.length; i++) { h ^= str.charCodeAt(i); h = Math.imul(h, 0x01000193) >>> 0; }
  return h >>> 0;
}

// ---------------------------------------------------------------- small helpers
const r6 = (v) => Math.round(v * 1e6) / 1e6;
const vec = (v) => [r6(v.x), r6(v.y), r6(v.z)];
const quat = (q) => [r6(q.x), r6(q.y), r6(q.z), r6(q.w)];
const smooth = (x) => (x <= 0 ? 0 : x >= 1 ? 1 : x * x * (3 - 2 * x));
export const ease = {
  linear: (x) => Math.min(1, Math.max(0, x)),
  smooth,
  inOutCubic: (x) => { x = Math.min(1, Math.max(0, x)); return x < 0.5 ? 4 * x * x * x : 1 - Math.pow(-2 * x + 2, 3) / 2; },
  outCubic: (x) => { x = Math.min(1, Math.max(0, x)); return 1 - Math.pow(1 - x, 3); },
  outBack: (x) => { x = Math.min(1, Math.max(0, x)); const c1 = 1.70158, c3 = c1 + 1; return 1 + c3 * Math.pow(x - 1, 3) + c1 * Math.pow(x - 1, 2); },
};
/** progress of t inside [a, b], eased */
export const span = (t, a, b, e = smooth) => e((t - a) / Math.max(1e-9, b - a));

// ---------------------------------------------------------------- stage
export async function createStage(opts = {}) {
  mk("createStage");
  const H = host();
  const THREE = opts.THREE || THREE_BASE;
  const backend = opts.backend || "webgl";
  // a typed failure is reported to Mosio and marks the error, so createStage can stop the scene module quietly
  // (an uncaught exception would be reported first, as E_SCENE_SCRIPT_ERROR, and hide the typed code)
  const failCode = (code, detail, id) => { H.fail(code, detail, id); const e = new Error(`${code}: ${detail}`); e.mosioTyped = true; return e; };
  if (!BACKENDS.includes(backend)) { failCode("E_BACKEND_UNKNOWN", `backend "${backend}" (use ${BACKENDS.join(", ")})`); return new Promise(() => {}); }

  const setupHandle = H.delayFrame("three:setup");
  const canvas = opts.canvas || (() => {
    const c = document.createElement("canvas");
    (opts.container || document.body).appendChild(c);
    return c;
  })();
  // default = the viewport (the composition size); a canvas's intrinsic 300x150 is never a meaningful default
  // the Core's page has the composition viewport; a live preview iframe may lay out before it has a size (innerWidth
  // 0), so fall back to the composition size the preview passes in __MOSIO_CFG
  const cfg0 = window.__MOSIO_CFG || {};
  const width = opts.width || window.innerWidth || cfg0.width || 1280;
  const height = opts.height || window.innerHeight || cfg0.height || 720;
  canvas.style.width = width + "px";
  canvas.style.height = height + "px";

  const stage = { THREE, backend, canvas, width, height, fps: H.fps, live: !!H.live, objects: new Map(), mixers: [], tracks: [], labels: [], sims: [], textures: new Set(), disposed: false };
  const ctx = {
    THREE, stage, host: H, width, height, fps: H.fps, seed: H.seed >>> 0,
    get frame() { return H.frame; }, get time() { return H.time; },
    rng: (name = "default") => rng(hashString(String(name), H.seed >>> 0)),
    ease, span,
  };

  // ---- renderer (explicit backend, no silent fallback)
  let renderer;
  try {
    // A hardware GPU profile hardens the context for repeatable pixels: no MSAA unless the scene asks for it
    // (opts.antialias: true; the driver's multisample resolve is the usual source of cross-page differences) and
    // highp shaders. The software baseline keeps its defaults, so its pixels and keys do not change.
    const gpuProfile = !!(window.__MOSIO_CFG || {}).gpu;
    const common = { canvas, antialias: opts.antialias === undefined ? !gpuProfile : !!opts.antialias, alpha: !!opts.alpha, powerPreference: "high-performance" };
    if (backend === "webgl") {
      renderer = new THREE.WebGLRenderer({ ...common, preserveDrawingBuffer: true, ...(gpuProfile ? { precision: "highp" } : {}) });
    } else {
      if (!THREE.WebGPURenderer) throw failCode("E_BACKEND_UNAVAILABLE", `backend "${backend}" needs the three/webgpu build: import * as THREE from "three/webgpu"`);
      if (backend === "webgpu" && !navigator.gpu) {
        throw failCode("E_BACKEND_UNAVAILABLE", "WebGPU requested but navigator.gpu is missing; not falling back to WebGL2");
      }
      // A GPU renderer profile must not end up on a CPU fallback adapter. three.js does not keep the adapter it
      // requests (renderer.backend.adapter.info is empty), so ask for the same adapter ourselves and check it before
      // rendering anything: SwiftShader/llvmpipe, a fallback adapter or an adapter that cannot be identified fail typed.
      if (backend === "webgpu" && (window.__MOSIO_CFG || {}).gpu) {
        // same request options three.js passes (powerPreference); on a multi-GPU host the browser could still hand
        // three a different adapter, which is why inspect3d reports the adapter that was checked
        const ad = await navigator.gpu.requestAdapter({ powerPreference: common.powerPreference });
        if (!ad) throw failCode("E_BACKEND_UNAVAILABLE", "GPU profile with WebGPU, but no WebGPU adapter is available");
        const ai = ad.info || (typeof ad.requestAdapterInfo === "function" ? await ad.requestAdapterInfo().catch(() => ({})) : {});
        const who = `${ai.vendor || ""} ${ai.architecture || ""} ${ai.device || ""} ${ai.description || ""}`.trim();
        if (ad.isFallbackAdapter || ai.isFallbackAdapter || /swiftshader|llvmpipe|lavapipe|software|microsoft basic/i.test(who)) {
          throw failCode("E_GPU_FALLBACK", `GPU profile, but WebGPU's adapter is a software/fallback adapter (${who})`);
        }
        // fail closed, but say so: a real GPU whose browser exposes no adapter identity cannot be told from software
        if (!who) throw failCode("E_GPU_FALLBACK", "GPU profile, but WebGPU's adapter cannot be identified (no adapter info); refusing to assume hardware");
        stage.gpuAdapter = { vendor: ai.vendor || null, architecture: ai.architecture || null, device: ai.device || null, description: ai.description || null };
      }
      renderer = new THREE.WebGPURenderer({ ...common, forceWebGL: backend === "webgl2-node" });
      await renderer.init();
      const isGPU = !!(renderer.backend && renderer.backend.isWebGPUBackend);
      if (backend === "webgpu" && !isGPU) throw failCode("E_BACKEND_UNAVAILABLE", "WebGPU requested but no adapter is available (renderer profile without WebGPU, or no GPU); WebGPURenderer initialised its WebGL2 fallback, refusing a silent backend switch");
    }
  } catch (e) {
    setupHandle.done();
    if (e && e.mosioTyped) return new Promise(() => {});
    throw e;
  }
  // a GPU renderer profile must really render on the GPU: refuse a software rasteriser
  if ((window.__MOSIO_CFG || {}).gpu && backend === "webgl") {
    const gl = renderer.getContext(), dbg = gl.getExtension("WEBGL_debug_renderer_info");
    const name = String(dbg ? gl.getParameter(dbg.UNMASKED_RENDERER_WEBGL) : gl.getParameter(gl.RENDERER));
    if (/swiftshader|llvmpipe|lavapipe|software|microsoft basic/i.test(name)) { setupHandle.done(); failCode("E_GPU_FALLBACK", `GPU profile, but WebGL renders with "${name}"`); return new Promise(() => {}); }
  }
  // a lost context draws nothing: fail the frame instead of capturing a blank canvas
  canvas.addEventListener("webglcontextlost", () => H.fail("E_GPU_CONTEXT_LOST", "WebGL context lost"));
  if (renderer.backend?.device?.lost) renderer.backend.device.lost.then((i) => { if (!stage.disposed) H.fail("E_GPU_CONTEXT_LOST", `WebGPU device lost: ${i.message}`); });
  // GPU texture accounting for the leak check: every WebGL texture created and deleted, with the three.js
  // call site that created it, so a texture that survives disposal can be named instead of guessed
  if (backend === "webgl") {
    const gl = renderer.getContext(), live = new Map();
    const create = gl.createTexture.bind(gl), del = gl.deleteTexture.bind(gl);
    const site = () => (new Error().stack || "").split("\n").slice(2).map((l) => l.trim().replace(/^at /, "").replace(location.origin, "")).filter((l) => !/mosio-three/.test(l)).slice(0, 4).join(" < ");
    gl.createTexture = () => { const t = create(); live.set(t, site()); return t; };
    gl.deleteTexture = (t) => { live.delete(t); return del(t); };
    stage.glTextures = live;
  }
  mk("renderer");
  renderer.setPixelRatio(opts.pixelRatio || window.devicePixelRatio || 1);
  renderer.setSize(width, height, false);
  renderer.outputColorSpace = THREE.SRGBColorSpace;
  renderer.toneMapping = opts.toneMapping ?? THREE.ACESFilmicToneMapping;
  renderer.toneMappingExposure = opts.exposure ?? 1;
  if (opts.shadows) {
    renderer.shadowMap.enabled = true;
    renderer.shadowMap.type = opts.shadows === "vsm" ? THREE.VSMShadowMap : opts.shadows === "basic" ? THREE.BasicShadowMap : THREE.PCFSoftShadowMap;
    renderer.shadowMap.autoUpdate = true;
  }
  stage.renderer = renderer;
  ctx.renderer = renderer;

  const scene = opts.scene || new THREE.Scene();
  if (opts.background !== undefined && opts.background !== null) scene.background = new THREE.Color(opts.background);
  let camera = opts.camera || new THREE.PerspectiveCamera(opts.fov || 35, width / height, opts.near || 0.05, opts.far || 200);
  stage.scene = scene; ctx.scene = scene;
  ctx.setCamera = (c) => { camera = c; stage.camera = c; ctx.camera = c; };
  ctx.setCamera(camera);

  // ---- semantic ids
  ctx.id = (obj, id) => { obj.userData.mosioId = id; stage.objects.set(id, obj); if (!obj.name) obj.name = id.split("/").pop(); return obj; };
  ctx.get = (id) => stage.objects.get(id) || null;
  /** Bind ids to a loaded hierarchy: node extras.mosioId wins, else `${prefix}/${node.name}` for named nodes. */
  ctx.bindIds = (root, prefix) => {
    root.traverse((o) => {
      const id = o.userData && (o.userData.mosioId || o.userData.mosio_id);
      if (id) ctx.id(o, String(id));
      else if (prefix && o.name && o !== root) ctx.id(o, `${prefix}/${o.name}`);
    });
    return root;
  };

  // ---- asset loading (every loader failure becomes a typed frame failure)
  const loaderCache = {};
  const addon = async (path) => (loaderCache[path] ||= import(`three/addons/${path}`));
  const load = {};
  load.gltf = async (url, o = {}) => {
    mk("gltf:start");
    const { GLTFLoader } = await addon("loaders/GLTFLoader.js");
    // GLTFLoader only logs a failed texture and continues without it: report it as a typed failure instead
    const manager = new THREE.LoadingManager();
    manager.onError = (u) => H.fail("E_ASSET_MISSING", `${url} references ${String(u).replace(location.origin, "")}, which could not be loaded`);
    const loader = new GLTFLoader(manager);
    // Opt-in fast preview (see capTexture): each material's images are resized as soon as that material is complete,
    // so the resizes overlap the other images' decoding, and uploaded right away. Without texMax nothing is registered.
    const texMax = Math.floor(+(window.__MOSIO_CFG || {}).texMax) || 0;
    if (texMax && backend === "webgl") {
      loader.register((parser) => {
        const loadMaterial = parser.loadMaterial.bind(parser);
        parser.loadMaterial = (i) => loadMaterial(i).then(async (mat) => {
          const texs = [];
          for (const k of Object.keys(mat)) if (mat[k] && mat[k].isTexture) texs.push(mat[k]);
          await Promise.all(texs.map((t) => capTexture(t, texMax)));
          for (const t of texs) { try { renderer.initTexture(t); } catch (_) { /* the later pass retries */ } }
          return mat;
        });
        return { name: "MOSIO_texmax" };
      });
    }
    if (o.draco) {
      const { DRACOLoader } = await addon("loaders/DRACOLoader.js");
      const d = new DRACOLoader();
      d.setDecoderPath(o.dracoPath || new URL("../libs/draco/gltf/", import.meta.resolve("three/addons/loaders/DRACOLoader.js")).pathname);
      loader.setDRACOLoader(d);
      stage.draco = d;
    }
    if (o.meshopt !== false) {
      const { MeshoptDecoder } = await addon("libs/meshopt_decoder.module.js");
      loader.setMeshoptDecoder(MeshoptDecoder);
    }
    if (o.ktx2) {
      const { KTX2Loader } = await addon("loaders/KTX2Loader.js");
      const k = new KTX2Loader().setTranscoderPath(new URL("../libs/basis/", import.meta.resolve("three/addons/loaders/KTX2Loader.js")).pathname).detectSupport(renderer);
      loader.setKTX2Loader(k);
      stage.ktx2 = k;
    }
    mk("gltf:fetch:" + url.split("/").pop());
    const gltf = await new Promise((res, rej) => loader.load(url, res, undefined, rej)).catch((e) => {
      const msg = String((e && (e.message || e.target?.status)) || e);
      throw failCode(/404|Not Found|Failed to fetch|BlockedByClient/i.test(msg) ? "E_ASSET_MISSING" : "E_ASSET_DECODE", `${url}: ${msg}`);
    });
    mk("gltf:loaded:" + url.split("/").pop());
    if (o.ids !== false) ctx.bindIds(gltf.scene, o.prefix);
    gltf.scene.traverse((m) => {
      if (m.isMesh) { m.castShadow = o.castShadow ?? true; m.receiveShadow = o.receiveShadow ?? true; }
      for (const mat of [].concat(m.material || [])) for (const k of Object.keys(mat)) if (mat[k] && mat[k].isTexture) stage.textures.add(mat[k]);
    });
    gltf.url = url;
    (stage.gltfs ||= []).push(gltf);
    return gltf;
  };
  load.texture = async (url, o = {}) => {
    const tex = await new THREE.TextureLoader().loadAsync(url).catch((e) => { throw failCode("E_ASSET_MISSING", `${url}: ${e && e.message || e}`); });
    tex.colorSpace = o.colorSpace || THREE.SRGBColorSpace;
    tex.anisotropy = o.anisotropy || 4;
    stage.textures.add(tex);
    return tex;
  };
  load.hdr = async (url) => {
    const mod = await addon("loaders/HDRLoader.js").catch(() => addon("loaders/RGBELoader.js"));
    const L = mod.HDRLoader || mod.RGBELoader;
    const tex = await new L().loadAsync(url).catch((e) => { throw failCode("E_ASSET_MISSING", `${url}: ${e && e.message || e}`); });
    tex.mapping = THREE.EquirectangularReflectionMapping;
    stage.textures.add(tex);
    return tex;
  };
  ctx.load = load;
  /** Procedural studio environment (RoomEnvironment through PMREM): image-based lighting without an HDR file. */
  ctx.roomEnvironment = async (intensity = 1) => {
    mk("env:start");
    let rt = backend === "webgl" ? await bakedRoomEnv(THREE, renderer) : null;
    stage.roomEnvBaked = !!rt;
    if (!rt) {
      const { RoomEnvironment } = await addon("environments/RoomEnvironment.js");
      const pmrem = new THREE.PMREMGenerator(renderer);
      const room = new RoomEnvironment();
      rt = pmrem.fromScene(room, 0.04);
      pmrem.dispose();
      room.dispose?.();
      room.traverse?.((o) => { o.geometry?.dispose(); [].concat(o.material || []).forEach((m) => m.dispose()); });
    }
    const env = rt.texture;
    (stage.targets ||= []).push(rt);
    scene.environment = env;
    scene.environmentIntensity = intensity;
    mk("env:end");
    stage.textures.add(env);
    return env;
  };
  ctx.addon = addon;

  // ---- absolute clip evaluation
  /**
   * tracks: [{ clip, start, end?, fadeIn?, fadeOut?, loop: "once"|"repeat"|"pingpong", speed?, weight?, offset? }]
   * Returns a handle; each seek sets every action's time and weight from t only (seek-safe).
   */
  ctx.clips = (gltfOrRoot, tracks) => {
    const root = gltfOrRoot.scene || gltfOrRoot;
    const clips = gltfOrRoot.animations || root.animations || [];
    const mixer = new THREE.AnimationMixer(root);
    const entries = tracks.map((tr) => {
      const clip = typeof tr.clip === "string" ? THREE.AnimationClip.findByName(clips, tr.clip) : tr.clip;
      if (!clip) throw failCode("E_CLIP_MISSING", `animation clip "${tr.clip}" not found (have: ${clips.map((c) => c.name).join(", ") || "none"})`);
      const action = mixer.clipAction(clip);
      action.play(); action.paused = true; action.enabled = true; action.setEffectiveWeight(0);
      return { ...tr, clip, action, start: tr.start || 0, end: tr.end ?? Infinity, speed: tr.speed ?? 1, loop: tr.loop || "once", weight: tr.weight ?? 1, offset: tr.offset || 0 };
    });
    const handle = {
      mixer, entries,
      apply(t) {
        for (const e of entries) {
          const d = e.clip.duration;
          let w = 0, local = 0;
          if (t >= e.start && t <= e.end) {
            local = (t - e.start) * e.speed + e.offset;
            w = e.weight;
            if (e.fadeIn) w *= smooth((t - e.start) / e.fadeIn);
            if (e.fadeOut && Number.isFinite(e.end)) w *= smooth((e.end - t) / e.fadeOut);
          } else if (t > e.end && e.hold) { local = (e.end - e.start) * e.speed + e.offset; w = e.weight; }
          let ct = local;
          if (e.loop === "repeat") ct = ((local % d) + d) % d;
          else if (e.loop === "pingpong") { const k = ((local % (2 * d)) + 2 * d) % (2 * d); ct = k > d ? 2 * d - k : k; }
          else ct = Math.min(Math.max(local, 0), d);
          e.action.enabled = true;
          e.action.time = ct;
          e.action.weight = w;
          e.action.setEffectiveWeight(w);
          e.state = { clip: e.clip.name, time: r6(ct), weight: r6(w) };
        }
        mixer.update(0);
        // three's PropertyMixer writes a property only when the clip's value changed since the last update. Scene code
        // that also writes a clip-driven bone (a procedural tweak on top of a clip) would otherwise leave its last write
        // in place whenever the clip value holds, so a frame would depend on the frames before it. Write every bound
        // property from the mixer's result each time: the clip value, then the scene's tweak, is a function of t only.
        // (_bindings/_accuIndex are three internals; without them the dirty-check behaviour stays as it was.)
        const bs = mixer._bindings, acc = mixer._accuIndex;
        if (Array.isArray(bs) && (acc === 0 || acc === 1)) for (const pm of bs) { try { pm.binding.setValue(pm.buffer, acc * pm.valueSize + pm.valueSize); } catch (_) { /* unbound track */ } }
      },
    };
    stage.tracks.push(handle);
    stage.mixers.push(mixer);
    return handle;
  };

  // ---- deterministic fixed-step simulation with snapshots (seek-safe)
  /**
   * ctx.simulation({ hz: 120, init(rng) -> state, step(state, dt, rng), clone?, snapshotEvery? })
   * sim.at(t) returns the state after floor(t * hz) steps from t = 0, independent of the order of requests.
   */
  ctx.simulation = (spec) => {
    const hz = spec.hz || 120, every = spec.snapshotEvery || hz;
    const clone = spec.clone || ((s) => structuredClone(s));
    const R = ctx.rng(spec.name || "simulation");
    R.state = hashString(String(spec.name || "simulation"), ctx.seed);
    const s0 = spec.init(R);
    const snaps = new Map([[0, { state: clone(s0), rng: R.state }]]);
    let cur = { step: 0, state: clone(s0), rng: R.state };
    const sim = {
      hz,
      at(t) {
        const target = Math.max(0, Math.floor(t * hz + 1e-6));
        if (target < cur.step) {
          let best = 0;
          for (const k of snaps.keys()) if (k <= target && k > best) best = k;
          const sn = snaps.get(best);
          cur = { step: best, state: clone(sn.state), rng: sn.rng };
        }
        R.state = cur.rng;
        while (cur.step < target) {
          spec.step(cur.state, 1 / hz, R);
          cur.step++;
          if (cur.step % every === 0 && !snaps.has(cur.step)) snaps.set(cur.step, { state: clone(cur.state), rng: R.state });
        }
        cur.rng = R.state;
        return cur.state;
      },
      get steps() { return cur.step; },
      get snapshots() { return snaps.size; },
    };
    stage.sims.push(sim);
    return sim;
  };

  // ---- HTML labels tied to 3D objects
  const v3 = new THREE.Vector3();
  /** Position an HTML element on the projection of a 3D object (or point) every frame. */
  ctx.label = (el, target, o = {}) => {
    const lab = { el, target, offset: o.offset || [0, 0, 0], anchor: o.anchor || "center", hideBehind: o.hideBehind !== false, screen: null };
    el.style.position = el.style.position || "absolute";
    el.style.left = "0px"; el.style.top = "0px";
    el.style.willChange = "transform";
    stage.labels.push(lab);
    return lab;
  };
  const screenOf = (worldPos) => {
    v3.copy(worldPos).project(camera);
    return { x: (v3.x * 0.5 + 0.5) * width, y: (-v3.y * 0.5 + 0.5) * height, z: v3.z, behind: v3.z > 1 || v3.z < -1 };
  };
  function placeLabels() {
    const rect = canvas.getBoundingClientRect();
    for (const lab of stage.labels) {
      const obj = typeof lab.target === "string" ? ctx.get(lab.target) : lab.target;
      if (!obj) continue;
      const p = obj.isVector3 ? obj.clone() : obj.getWorldPosition(new THREE.Vector3());
      p.add(new THREE.Vector3(...lab.offset));
      const s = screenOf(p);
      lab.screen = { x: r6(s.x), y: r6(s.y), behind: s.behind };
      const x = rect.left + window.scrollX + s.x, y = rect.top + window.scrollY + s.y;
      const ax = lab.anchor.includes("right") ? "-100%" : lab.anchor.includes("left") ? "0%" : "-50%";
      const ay = lab.anchor.includes("bottom") ? "-100%" : lab.anchor.includes("top") ? "0%" : "-50%";
      lab.el.style.transform = `translate(${x.toFixed(2)}px, ${y.toFixed(2)}px) translate(${ax}, ${ay})`;
      lab.el.style.visibility = lab.hideBehind && s.behind ? "hidden" : "";
    }
  }

  // ---- render one frame
  let lastStats = null;
  const update = opts.update || (() => {});
  // ---- Studio transform overrides: the scene's <script type="application/json" data-mosio3d-overrides>
  // block pins local position (m) / rotation (XYZ Euler, degrees) / scale of objects by semantic id, applied after
  // update() on every frame. Written by `mosio edit … transform3d`, validated by `mosio check`; absent = no effect.
  stage.overrides = null;
  const ovEl = document.querySelector("script[data-mosio3d-overrides]");
  if (ovEl) {
    try {
      const o = JSON.parse(ovEl.textContent || "{}");
      if (!o || typeof o !== "object" || Array.isArray(o)) throw new Error("not an object");
      // own keys only, into a null-prototype map: an object id like "toString" must never resolve to a prototype member
      stage.overrides = Object.assign(Object.create(null), Object.fromEntries(Object.keys(o).map((k) => [k, o[k]])));
    } catch (e) { setupHandle.done(); failCode("E_OVERRIDES3D_JSON", `data-mosio3d-overrides: ${e.message}`); return new Promise(() => {}); }
  }
  // same bounds as the Core's check (overrides3d.rs): a hand-edited block previewed without `mosio check` must not
  // produce NaN/inf matrices
  const DEG = Math.PI / 180;
  const isVec3 = (a, ok) => Array.isArray(a) && a.length === 3 && a.every((x) => Number.isFinite(x) && ok(Math.abs(x)));
  const okPos = (x) => x <= 1e4, okRot = (x) => x <= 3600, okScale = (x) => x >= 1e-4 && x <= 1e4;
  function applyOverrides() {
    if (!stage.overrides) return;
    for (const id of Object.keys(stage.overrides)) {
      const obj = stage.objects.get(id), o = stage.overrides[id];
      if (!obj || !o || typeof o !== "object") continue;
      if (isVec3(o.position, okPos)) obj.position.fromArray(o.position);
      if (isVec3(o.rotation, okRot)) obj.rotation.set(o.rotation[0] * DEG, o.rotation[1] * DEG, o.rotation[2] * DEG, "XYZ");
      if (isVec3(o.scale, okScale)) obj.scale.fromArray(o.scale);
    }
  }
  // GPU profile only: make the frame a pure function of t. Nothing a previous frame left in a render target, the
  // shadow maps or the composer's ping-pong buffers may reach this one, and the GPU must be done before capture.
  const gpuHard = !!(window.__MOSIO_CFG || {}).gpu && backend === "webgl";
  let warmed = false;
  function resetGpuState() {
    renderer.shadowMap.needsUpdate = true;
    const targets = [null];
    const c = stage.composer;
    if (c) for (const rt of [c.renderTarget1, c.renderTarget2, ...(c.passes || []).flatMap((p) => [p.renderTarget, p.rtA, p.rtB, p.renderTargetA, p.renderTargetB])]) if (rt && rt.isWebGLRenderTarget) targets.push(rt);
    const prev = renderer.getRenderTarget();
    for (const rt of targets) { renderer.setRenderTarget(rt); renderer.clear(true, true, true); }
    renderer.setRenderTarget(prev);
  }
  function renderAt(t, frame) {
    if (stage.disposed) return;
    for (const tr of stage.tracks) tr.apply(t);
    update(t, frame, ctx);
    applyOverrides();
    scene.updateMatrixWorld(true);
    camera.updateMatrixWorld(true);
    placeLabels();
    if (renderer.info) renderer.info.reset?.();
    const draw = () => { if (gpuHard) resetGpuState(); if (stage.composer) stage.composer.render(); else renderer.render(scene, camera); };
    // first frame of a page: a throwaway draw so lazy program/texture/shadow-map initialisation is not part of frame N
    if (gpuHard && !warmed) { warmed = true; draw(); }
    draw();
    if (gpuHard) { const gl = renderer.getContext(); gl.finish(); gl.readPixels(0, 0, 1, 1, gl.RGBA, gl.UNSIGNED_BYTE, new Uint8Array(4)); }
    if (renderer.info) lastStats = { calls: renderer.info.render?.calls ?? null, triangles: renderer.info.render?.triangles ?? null, points: renderer.info.render?.points ?? null, lines: renderer.info.render?.lines ?? null, geometries: renderer.info.memory?.geometries ?? null, textures: renderer.info.memory?.textures ?? null, programs: renderer.info.programs?.length ?? null };
    if (backend === "webgpu" && renderer.backend?.device) {
      // GPU work must be finished before Mosio captures the frame
      const h = H.delayFrame("three:gpu");
      renderer.backend.device.queue.onSubmittedWorkDone().then(() => h.done(), () => h.done());
    }
    stage.frame = frame; stage.time = t;
  }
  ctx.useComposer = (composer) => { stage.composer = composer; };

  // ---- setup, then hand control to Mosio's clock
  try {
    mk("setup:start");
    if (opts.setup) await opts.setup(ctx);
    mk("setup:end");
    // Precompile programs now. Not compileAsync on WebGL: it polls with setTimeout, and Mosio's timers are virtual
    // (they advance only on seek), so it would wait forever inside the setup handle.
    // Not compileAsync on WebGPU either: its createRenderPipelineAsync path failed on Chromium 158's SwiftShader adapter
    // with "OperationError: Instance dropped in popErrorScope" (RUN VERIFIED); the synchronous pipeline path works.
    if (backend === "webgl") renderer.compile(scene, camera);
    mk("compile:end");
    mk("textures:begin");
    for (const tex of stage.textures) { try { renderer.initTexture?.(tex); } catch (_) { /* optional */ } }
  } catch (e) {
    if (!/^E_/.test(String(e && e.message))) H.fail("E_SCENE_SCRIPT_ERROR", String(e && e.stack || e));
    setupHandle.done();
    if (e && e.mosioTyped) return new Promise(() => {});
    throw e;
  }
  // an override for an id the scene never bound is a typed failure, not a silent no-op
  const unknown = Object.keys(stage.overrides || {}).filter((id) => !stage.objects.has(id));
  if (unknown.length) { setupHandle.done(); failCode("E_OVERRIDES3D_UNKNOWN_ID", `data-mosio3d-overrides names objects this scene does not bind: ${unknown.slice(0, 5).join(", ")}`); return new Promise(() => {}); }
  mk("textures:end");
  H.onSeek((t, frame) => renderAt(t, frame));
  setupHandle.done();
  mk("ready");

  // ---- inspection surface (mosio inspect3d)
  stage.inspect = (o = {}) => inspect(stage, ctx, camera, lastStats, o);
  stage.pick = (x, y) => pick(stage, camera, x, y);
  stage.dispose = () => dispose(stage);
  window.__mosio3d = window.__mosio3d || { stages: [] };
  window.__mosio3d.stages.push(stage);
  window.__mosio3d.version = VERSION;
  window.__mosio3d.inspect = (o) => window.__mosio3d.stages.map((s) => s.inspect(o));
  window.__mosio3d.pick = (x, y) => { for (const s of window.__mosio3d.stages) { const r = s.pick(x, y); if (r) return r; } return null; };
  window.__mosio3d.dispose = () => window.__mosio3d.stages.map((s) => s.dispose());
  window.addEventListener("pagehide", () => { if (!stage.disposed) dispose(stage); });
  if (H.live) {
    // live preview protocol for a host page (Player extension, playground): pick + inspect over postMessage
    window.addEventListener("message", (e) => {
      if (e.source !== window.parent || window.parent === window) return; // scene data only to the embedding page
      const m = e.data || {}, reply = (x) => { try { (e.source || window.parent).postMessage(x, "*"); } catch (_) { /* detached */ } };
      if (m.type === "mosio3d:pick") reply({ type: "mosio3d:picked", x: m.x, y: m.y, hit: window.__mosio3d.pick(m.x, m.y), frame: H.frame });
      else if (m.type === "mosio3d:inspect") reply({ type: "mosio3d:inspection", frame: H.frame, stages: window.__mosio3d.inspect(m.options || {}) });
    });
  }
  return Object.assign(ctx, { stage, render: () => renderAt(H.time, H.frame) });
}

// ---------------------------------------------------------------- inspection
function caps(stage) {
  const r = stage.renderer;
  const out = { backend: stage.backend, live: stage.live, three: stage.THREE.REVISION };
  try {
    if (stage.backend === "webgl") {
      const gl = r.getContext();
      const dbg = gl.getExtension("WEBGL_debug_renderer_info");
      out.api = gl instanceof WebGL2RenderingContext ? "webgl2" : "webgl1";
      out.renderer = dbg ? gl.getParameter(dbg.UNMASKED_RENDERER_WEBGL) : gl.getParameter(gl.RENDERER);
      out.vendor = dbg ? gl.getParameter(dbg.UNMASKED_VENDOR_WEBGL) : gl.getParameter(gl.VENDOR);
      out.maxTextureSize = gl.getParameter(gl.MAX_TEXTURE_SIZE);
      out.maxSamples = out.api === "webgl2" ? gl.getParameter(gl.MAX_SAMPLES) : null;
      out.antialias = gl.getContextAttributes().antialias;
      out.drawingBuffer = [gl.drawingBufferWidth, gl.drawingBufferHeight];
      out.extensions = (gl.getSupportedExtensions() || []).filter((e) => /float|compressed|anisotropic|astc|etc|s3tc|bptc/i.test(e));
    } else {
      out.api = r.backend?.isWebGPUBackend ? "webgpu" : "webgl2 (WebGPURenderer forceWebGL)";
      const ad = r.backend?.adapter;
      out.adapter = stage.gpuAdapter || (ad?.info ? { vendor: ad.info.vendor, architecture: ad.info.architecture, device: ad.info.device, description: ad.info.description } : null);
      out.drawingBuffer = [stage.canvas.width, stage.canvas.height];
    }
  } catch (e) { out.error = String(e); }
  out.shadows = !!r.shadowMap?.enabled;
  out.toneMapping = r.toneMapping;
  out.pixelRatio = r.getPixelRatio();
  return out;
}

function materialInfo(m) {
  if (!m) return null;
  const tex = {};
  for (const k of ["map", "normalMap", "roughnessMap", "metalnessMap", "emissiveMap", "aoMap", "alphaMap", "envMap"]) if (m[k]) tex[k] = m[k].name || m[k].source?.data?.src?.split("/").pop() || m[k].uuid.slice(0, 8);
  return {
    name: m.name || null, type: m.type,
    color: m.color ? "#" + m.color.getHexString() : null,
    emissive: m.emissive ? "#" + m.emissive.getHexString() : null,
    metalness: m.metalness ?? null, roughness: m.roughness ?? null,
    opacity: r6(m.opacity), transparent: m.transparent, transmission: m.transmission ?? null,
    side: m.side, textures: tex,
  };
}

function inspect(stage, ctx, camera, stats, o) {
  const THREE = stage.THREE;
  const box = new THREE.Box3(), wp = new THREE.Vector3(), wq = new THREE.Quaternion(), ws = new THREE.Vector3();
  const corners = Array.from({ length: 8 }, () => new THREE.Vector3());
  const objects = [], lights = [], materials = new Map();
  const project = (b) => {
    if (b.isEmpty()) return null;
    let i = 0;
    for (const x of [b.min.x, b.max.x]) for (const y of [b.min.y, b.max.y]) for (const z of [b.min.z, b.max.z]) corners[i++].set(x, y, z);
    let x0 = Infinity, y0 = Infinity, x1 = -Infinity, y1 = -Infinity, behind = 0;
    for (const c of corners) {
      c.project(camera);
      if (c.z > 1 || c.z < -1) behind++;
      const sx = (c.x * 0.5 + 0.5) * stage.width, sy = (-c.y * 0.5 + 0.5) * stage.height;
      x0 = Math.min(x0, sx); y0 = Math.min(y0, sy); x1 = Math.max(x1, sx); y1 = Math.max(y1, sy);
    }
    if (behind === 8) return { offscreen: true, behind: true };
    const vis = !(x1 < 0 || y1 < 0 || x0 > stage.width || y0 > stage.height);
    return { x: r6(x0), y: r6(y0), w: r6(x1 - x0), h: r6(y1 - y0), onscreen: vis };
  };
  const visibleInTree = (obj) => { for (let p = obj; p; p = p.parent) if (!p.visible) return false; return true; };
  stage.scene.traverse((obj) => {
    const id = obj.userData.mosioId || null;
    if (obj.isLight) {
      lights.push({ id, name: obj.name || null, type: obj.type, color: "#" + obj.color.getHexString(), intensity: r6(obj.intensity), position: vec(obj.getWorldPosition(wp)), castShadow: !!obj.castShadow, visible: visibleInTree(obj) });
    }
    if (!id && !o.all) return;
    obj.getWorldPosition(wp); obj.getWorldQuaternion(wq); obj.getWorldScale(ws);
    box.setFromObject(obj);
    const mats = [].concat(obj.material || []).map((m) => { materials.set(m.uuid, m); return m.name || m.uuid.slice(0, 8); });
    objects.push({
      id, name: obj.name || null, type: obj.type, parent: obj.parent ? obj.parent.userData.mosioId || obj.parent.name || null : null,
      visible: visibleInTree(obj),
      local: { position: vec(obj.position), quaternion: quat(obj.quaternion), scale: vec(obj.scale) },
      world: { position: vec(wp), quaternion: quat(wq), scale: vec(ws) },
      bbox: box.isEmpty() ? null : { min: vec(box.min), max: vec(box.max) },
      screen: project(box), materials: mats,
      ...(id && stage.overrides && Object.hasOwn(stage.overrides, id) ? { pinned: stage.overrides[id] } : {}),
      triangles: obj.isMesh && obj.geometry ? Math.round((obj.geometry.index ? obj.geometry.index.count : obj.geometry.attributes.position.count) / 3) : undefined,
    });
  });
  const cam = {
    type: camera.type, fov: camera.fov ?? null, zoom: camera.zoom, near: camera.near, far: camera.far, aspect: r6(camera.aspect ?? 0),
    position: vec(camera.getWorldPosition(wp)), quaternion: quat(camera.getWorldQuaternion(wq)),
    direction: vec(camera.getWorldDirection(new THREE.Vector3())),
  };
  const clips = [];
  for (const tr of stage.tracks) for (const e of tr.entries) clips.push({ clip: e.clip.name, duration: r6(e.clip.duration), tracks: e.clip.tracks.length, start: e.start, end: Number.isFinite(e.end) ? e.end : null, loop: e.loop, state: e.state || null });
  for (const g of stage.gltfs || []) for (const a of g.animations || []) if (!clips.some((c) => c.clip === a.name)) clips.push({ clip: a.name, duration: r6(a.duration), tracks: a.tracks.length, scheduled: false });
  return {
    adapter: "mosio-three@" + VERSION, frame: stage.frame, time: stage.time, size: [stage.width, stage.height],
    capabilities: caps(stage), camera: cam, objects, lights,
    materials: [...materials.values()].map(materialInfo),
    clips, labels: stage.labels.map((l) => ({ id: l.el.getAttribute("data-mosio-id"), target: typeof l.target === "string" ? l.target : l.target.userData?.mosioId || null, screen: l.screen })),
    simulations: stage.sims.map((s) => ({ hz: s.hz, steps: s.steps, snapshots: s.snapshots })),
    environment: { background: stage.scene.background?.isColor ? "#" + stage.scene.background.getHexString() : stage.scene.background ? "texture" : null, environment: !!stage.scene.environment, fog: stage.scene.fog ? stage.scene.fog.type : null },
    diagnostics: stats,
    assets: (stage.gltfs || []).map((g) => ({ url: g.url, animations: (g.animations || []).map((a) => a.name), extensions: Object.keys(g.parser?.extensions || {}) })),
  };
}

function pick(stage, camera, x, y) {
  const THREE = stage.THREE;
  const rc = new THREE.Raycaster();
  rc.setFromCamera(new THREE.Vector2((x / stage.width) * 2 - 1, -(y / stage.height) * 2 + 1), camera);
  const hits = rc.intersectObjects(stage.scene.children, true);
  for (const h of hits) {
    let o = h.object;
    while (o && !o.userData.mosioId) o = o.parent;
    if (!o) continue;
    let vis = true;
    for (let p = h.object; p; p = p.parent) if (!p.visible) vis = false;
    if (!vis) continue;
    return { id: o.userData.mosioId, object: h.object.name || null, distance: r6(h.distance), point: [r6(h.point.x), r6(h.point.y), r6(h.point.z)] };
  }
  return null;
}

// ---------------------------------------------------------------- disposal
function dispose(stage) {
  const before = stage.renderer.info?.memory ? { ...stage.renderer.info.memory } : null;
  const geos = new Set(), mats = new Set(), texs = new Set(stage.textures);
  stage.scene.traverse((o) => {
    if (o.geometry) geos.add(o.geometry);
    for (const m of [].concat(o.material || [])) { mats.add(m); for (const k of Object.keys(m)) if (m[k] && m[k].isTexture) texs.add(m[k]); }
  });
  // textures a material receives only through renderer-built uniforms: three r187 binds the module-level DFG_LUT
  // (physically based materials) via the dfgLUT uniform. Disposing it frees this renderer's GPU copy; the shared
  // CPU-side table stays valid and is uploaded again if another renderer uses it.
  for (const m of mats) {
    const u = stage.renderer.properties?.get?.(m)?.uniforms;
    if (u) for (const k of Object.keys(u)) { const v = u[k] && u[k].value; if (v && v.isTexture && v.name === "DFG_LUT") texs.add(v); }
  }
  if (stage.scene.environment) texs.add(stage.scene.environment);
  if (stage.scene.background?.isTexture) texs.add(stage.scene.background);
  for (const m of stage.mixers) m.stopAllAction();
  geos.forEach((g) => g.dispose()); mats.forEach((m) => m.dispose()); texs.forEach((t) => t.dispose());
  stage.draco?.dispose(); stage.ktx2?.dispose();
  // shadow maps hold a separate depth texture that LightShadow.dispose() does not free
  stage.scene.traverse((o) => { if (o.isLight && o.shadow && o.shadow.map) { o.shadow.map.depthTexture?.dispose(); o.shadow.dispose(); } });
  for (const rt of stage.targets || []) rt.dispose();
  stage.composer?.dispose?.();
  const after = stage.renderer.info?.memory ? { ...stage.renderer.info.memory } : null;
  const liveTextures = stage.glTextures ? [...stage.glTextures.values()] : null;
  stage.renderer.dispose();
  const afterRenderer = stage.renderer.info?.memory ? { ...stage.renderer.info.memory } : null;
  stage.disposed = true;
  return { disposed: { geometries: geos.size, materials: mats.size, textures: texs.size }, before, after, after_renderer: afterRenderer,
    gl_textures_alive_before_renderer_dispose: liveTextures, gl_textures_alive_after: stage.glTextures ? stage.glTextures.size : null };
}
