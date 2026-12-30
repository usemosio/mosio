// Mosio page runtime (`window.__mosio`). Injected before any scene script via
// Page.addScriptToEvaluateOnNewDocument, preceded by `window.__MOSIO_CFG = {fps, seed, timeoutMs, ...}`.
// Time comes only from the frame number: t = frame / fps.
(() => {
  if (window.__mosio) return;
  const cfg = window.__MOSIO_CFG || { fps: 30, seed: 1, timeoutMs: 15000 };
  const fps = cfg.fps;
  const params = Object.freeze(Object.assign(Object.create(null), cfg.params || {}));
  const realRAF = window.requestAnimationFrame.bind(window);
  const realSetTimeout = window.setTimeout.bind(window);
  const realClearTimeout = window.clearTimeout.bind(window);
  const RealDate = window.Date;
  const EPOCH = 1767225600000; // 2026-01-01T00:00:00Z: Date.now() at scene time 0
  let vt = 0;                  // virtual time in ms
  let ready = false;
  let stateful = false;        // user code depends on clock/rAF/timers/RNG after load
  const why = new Set();
  const errors = [];
  const failures = [];         // typed failures reported by adapters (__mosio.fail), e.g. E_ASSET_MISSING from a 3D loader

  // ---- scripts and stylesheets that do not load ----
  // A <script> or stylesheet that fails (HTTP 404, a MIME type the browser refuses, a content-policy block, a module
  // whose import fails) leaves the scene without its code, and nothing throws: the browser fires `error` on the element
  // only, and that event does not bubble. No timeline runs, so every frame shows the elements in their starting state
  // (headlines that should take turns all on top of each other). Caught here in the capture phase, before any scene
  // script, as a typed failure that names the URL: render, inspect and the Studio fail on it instead of showing a
  // silently wrong frame.
  const blockedByPolicy = new Set();
  const reportedLoads = new Set();
  const shortUrl = (u) => { try { const x = new URL(u, location.href); return x.origin === location.origin ? x.pathname + x.search : x.href; } catch (_) { return String(u); } };
  const resourceEntry = (u) => { try { return performance.getEntriesByName(u, "resource").pop() || null; } catch (_) { return null; } };
  const loadWhy = (u) => {
    if (blockedByPolicy.has(u)) return "blocked by the content security policy";
    const e = resourceEntry(u);
    if (e && e.responseStatus >= 400) return "HTTP " + e.responseStatus;
    if (e && e.contentType && !/javascript|ecmascript|css|json|wasm/i.test(e.contentType)) return "served as " + e.contentType;
    return "did not load";
  };
  const failedUrls = () => {
    let out = [];
    try { out = performance.getEntriesByType("resource").filter((r) => r.responseStatus >= 400).map((r) => r.name); } catch (_) {}
    for (const u of blockedByPolicy) if (!out.includes(u)) out.push(u);
    return out;
  };
  // a bare window without events (the node:vm tests of the pure parts) loads the rest of the runtime unchanged
  const listen = typeof window.addEventListener === "function" ? window.addEventListener.bind(window) : () => {};
  // blockedURI is a URL, or a keyword ("inline", "eval") for code that is not a file
  listen("securitypolicyviolation", (e) => { try { blockedByPolicy.add(new URL(e.blockedURI).href); } catch (_) {} }, true);
  listen("error", (e) => {
    const el = e.target;
    if (!el || el === window || el.nodeType !== 1) return;
    const rel = String(el.getAttribute("rel") || "").toLowerCase().split(/\s+/);
    const script = el.tagName === "SCRIPT" || (el.tagName === "LINK" && rel.includes("modulepreload"));
    if (!script && !(el.tagName === "LINK" && rel.includes("stylesheet"))) return;
    const own = el.src || el.href || "";
    let urls = own ? [own] : [];
    // a module graph fails as a whole on its top <script>: name the imports that failed, not a file that loaded
    if (el.tagName === "SCRIPT" && el.type === "module") {
      const deps = failedUrls().filter((u) => u !== own);
      if (deps.length && (!own || loadWhy(own) === "did not load")) urls = deps;
    }
    const fresh = urls.filter((u) => !reportedLoads.has(u));
    if (urls.length && !fresh.length) return;
    fresh.forEach((u) => reportedLoads.add(u));
    // the reason is read when a result reports it: a content-policy violation event can arrive after the element's error
    const what = () => (fresh.length ? fresh.map((u) => `${shortUrl(u)} (${loadWhy(u)})`).join(", ") : "an inline module script (one of its imports)");
    failures.push({
      code: script ? "E_SCRIPT_LOAD" : "E_STYLESHEET_LOAD",
      id: null,
      get detail() {
        return script
          ? `${what()}: the scene's script did not run, so its timeline never moves and every frame shows its starting state. Fix the path, or list the library in mosio.json "libraries" and load it from /_lib/<name>@<version>/`
          : `${what()}: the scene's styles are missing`;
      },
    });
  }, true);
  // GSAP's own ticker (rAF/setTimeout) is not user clock use, whether the pinned /_lib/ copy or one vendored with the project
  const fromLib = () => /\/_lib\/|\/gsap(?:@[\w.+-]+)?(?:\.min)?\.js\b/.test(new Error().stack || "");
  const markClock = (kind) => { if (!fromLib()) { stateful = true; why.add(kind); } };

  // ---- WebGL present by readback (docs/3d/RENDERERS.md) ----
  // On a hardware GPU profile a WebGL canvas drawn from onSeek (outside requestAnimationFrame) is not always
  // composited into the captured frame: on Windows it was captured empty, and drawImage of it kept showing frame 0,
  // while gl.readPixels returned the right image. So there, after every seek, each WebGL canvas is read back with
  // readPixels and shown through a 2D canvas laid exactly over it; the WebGL canvas keeps its place in the layout,
  // invisible, so scripts keep their reference and nothing moves. A canvas opts in on any profile with
  // data-mosio-present="readback" and out with data-mosio-present="compositor".
  const glCanvases = new Map(); // canvas -> its WebGL context
  const isGL = (t) => t === "webgl" || t === "webgl2" || t === "experimental-webgl";
  // a page always has canvases; the SDK tests run this file in a bare context without them
  const CanvasProto = typeof HTMLCanvasElement === "function" ? HTMLCanvasElement.prototype : null;
  const realGetContext = CanvasProto ? CanvasProto.getContext : null;
  const presentMode = (c) => { const a = c.getAttribute("data-mosio-present"); return a === "readback" || a === "compositor" ? a : (cfg.gpu ? "readback" : "compositor"); };
  if (CanvasProto) CanvasProto.getContext = function getContext(type, attrs) {
    // readback after the seek reads the drawing buffer that onSeek left: it must not be cleared by a composite first
    if (isGL(type) && presentMode(this) === "readback") attrs = Object.assign({}, attrs, { preserveDrawingBuffer: true });
    const ctx = realGetContext.call(this, type, attrs);
    if (ctx && isGL(type)) glCanvases.set(this, ctx);
    return ctx;
  };
  const mirrors = new WeakMap();
  const MIRROR_STYLE = ["opacity", "filter", "mixBlendMode", "zIndex", "transform", "transformOrigin", "clipPath", "imageRendering",
    "backgroundColor", "backgroundImage", "backgroundSize", "backgroundPosition", "backgroundRepeat", "backgroundClip", "backgroundOrigin",
    "paddingTop", "paddingRight", "paddingBottom", "paddingLeft", "borderTopLeftRadius", "borderTopRightRadius", "borderBottomRightRadius", "borderBottomLeftRadius",
    ...["Top", "Right", "Bottom", "Left"].flatMap((k) => ["border" + k + "Width", "border" + k + "Style", "border" + k + "Color"])];
  function presentGL() {
    for (const [c, gl] of glCanvases) {
      let m = mirrors.get(c);
      if (presentMode(c) !== "readback" || !c.isConnected) { if (m) m.style.display = "none"; continue; }
      if (gl.isContextLost()) continue;
      if (!m) {
        m = document.createElement("canvas");
        m.setAttribute("data-mosio-mirror", "");
        m.setAttribute("aria-hidden", "true");
        mirrors.set(c, m);
      }
      if (m.previousSibling !== c || m.parentNode !== c.parentNode) c.after(m);
      const cs = getComputedStyle(c);
      // the 2D canvas takes the WebGL canvas's border box in its containing block, with its border, padding,
      // background and visual effects; its content box gets the pixels
      const px = (k) => parseFloat(cs[k]) || 0;
      const w = c.clientWidth - px("paddingLeft") - px("paddingRight"), h = c.clientHeight - px("paddingTop") - px("paddingBottom");
      const st = m.style, fixed = cs.position === "fixed", r = fixed ? c.getBoundingClientRect() : null;
      st.position = fixed ? "fixed" : "absolute";
      st.left = (fixed ? r.left : c.offsetLeft) + "px";
      st.top = (fixed ? r.top : c.offsetTop) + "px";
      st.boxSizing = "content-box";
      st.width = Math.max(0, w) + "px"; st.height = Math.max(0, h) + "px";
      st.margin = "0"; st.pointerEvents = "none";
      st.display = cs.display === "none" ? "none" : "block";
      st.visibility = "visible";
      for (const k of MIRROR_STYLE) st[k] = cs[k];
      if (cs.position === "static") st.zIndex = "auto";
      c.style.setProperty("visibility", "hidden", "important");
      const dw = gl.drawingBufferWidth, dh = gl.drawingBufferHeight;
      if (!dw || !dh) continue;
      if (m.width !== dw) m.width = dw;
      if (m.height !== dh) m.height = dh;
      const buf = new Uint8Array(dw * dh * 4);
      // read the default framebuffer whatever the scene left bound (a render target, a WebGL 2 pack buffer)
      const fb = gl.getParameter(gl.FRAMEBUFFER_BINDING), gl2 = typeof WebGL2RenderingContext !== "undefined" && gl instanceof WebGL2RenderingContext;
      const pack = gl2 ? gl.getParameter(gl.PIXEL_PACK_BUFFER_BINDING) : null;
      if (fb) gl.bindFramebuffer(gl.FRAMEBUFFER, null);
      if (pack) gl.bindBuffer(gl.PIXEL_PACK_BUFFER, null);
      gl.readPixels(0, 0, dw, dh, gl.RGBA, gl.UNSIGNED_BYTE, buf);
      if (fb) gl.bindFramebuffer(gl.FRAMEBUFFER, fb);
      if (pack) gl.bindBuffer(gl.PIXEL_PACK_BUFFER, pack);
      const img = new ImageData(dw, dh), out = img.data, row = dw * 4;
      for (let y = 0; y < dh; y++) out.set(buf.subarray((dh - 1 - y) * row, (dh - y) * row), y * row);
      const at = gl.getContextAttributes() || {};
      if (at.alpha && at.premultipliedAlpha !== false) {
        // the drawing buffer is premultiplied, ImageData is not
        for (let i = 0; i < out.length; i += 4) { const a = out[i + 3]; if (a && a < 255) { out[i] = Math.min(255, Math.round(out[i] * 255 / a)); out[i + 1] = Math.min(255, Math.round(out[i + 1] * 255 / a)); out[i + 2] = Math.min(255, Math.round(out[i + 2] * 255 / a)); } }
      }
      realGetContext.call(m, "2d").putImageData(img, 0, 0);
    }
  }

  // ---- seeded PRNG (mulberry32) replaces Math.random ----
  let s = cfg.seed >>> 0;
  const random = () => { s = (s + 0x6D2B79F5) >>> 0; let x = s; x = Math.imul(x ^ (x >>> 15), x | 1);
    x ^= x + Math.imul(x ^ (x >>> 7), x | 61); return ((x ^ (x >>> 14)) >>> 0) / 4294967296; };
  Math.random = () => { if (ready) markClock("random-after-load"); return random(); };

  // ---- seeded crypto.getRandomValues / crypto.randomUUID: a second mulberry32 stream from the same seed, so a scene
  // that adds crypto calls does not shift its Math.random values. Invalid arguments still reach the real method,
  // which throws the standard errors (TypeMismatchError, QuotaExceededError).
  let cs = (cfg.seed ^ 0x9E3779B9) >>> 0;
  const random32 = () => { cs = (cs + 0x6D2B79F5) >>> 0; let x = cs; x = Math.imul(x ^ (x >>> 15), x | 1);
    x ^= x + Math.imul(x ^ (x >>> 7), x | 61); return (x ^ (x >>> 14)) >>> 0; };
  // Patched on the prototype (Crypto.prototype / Performance.prototype) when there is one, so
  // `Crypto.prototype.getRandomValues.call(crypto, a)` and similar cannot reach the real methods.
  const protoOf = (o, Ctor) => (typeof Ctor === "function" && Ctor.prototype && o instanceof Ctor ? Ctor.prototype : o);
  const define = (o, k, desc) => { try { Object.defineProperty(o, k, Object.assign({ configurable: true }, desc)); } catch (e) { /* non-configurable: leave it */ } };
  const C = window.crypto;
  if (C && typeof C.getRandomValues === "function") {
    const CP = protoOf(C, window.Crypto);
    const origGRV = CP.getRandomValues || C.getRandomValues;
    const realGRV = (a) => origGRV.call(C, a);
    // integer typed arrays only, by tag so an array from another realm (an iframe) is recognised too
    const intView = (a) => ArrayBuffer.isView(a) && /^\[object (?:Big)?(?:Int|Uint)(?:8|16|32|64)(?:Clamped)?Array\]$/.test(Object.prototype.toString.call(a));
    const fill = (a) => {
      const u8 = new Uint8Array(a.buffer, a.byteOffset, a.byteLength);
      for (let i = 0; i < u8.length; i += 4) { const w = random32(); for (let k = 0; k < 4 && i + k < u8.length; k++) u8[i + k] = (w >>> (8 * k)) & 255; }
      return a;
    };
    const getRandomValues = function getRandomValues(a) { if (!intView(a) || a.byteLength > 65536) return realGRV(a); if (ready) markClock("crypto-after-load"); return fill(a); };
    const randomUUID = function randomUUID() {
      if (ready) markClock("crypto-after-load");
      const b = fill(new Uint8Array(16)); b[6] = (b[6] & 0x0f) | 0x40; b[8] = (b[8] & 0x3f) | 0x80;
      const h = Array.from(b, (x) => x.toString(16).padStart(2, "0")).join("");
      return h.slice(0, 8) + "-" + h.slice(8, 12) + "-" + h.slice(12, 16) + "-" + h.slice(16, 20) + "-" + h.slice(20);
    };
    define(CP, "getRandomValues", { writable: true, value: getRandomValues });
    define(CP, "randomUUID", { writable: true, value: randomUUID });
    // fall back to the instance when the prototype refused, or when the page object carries its own copies
    if (C.getRandomValues !== getRandomValues) define(C, "getRandomValues", { writable: true, value: getRandomValues });
    if (C.randomUUID !== randomUUID) define(C, "randomUUID", { writable: true, value: randomUUID });
  }

  // ---- virtual clock ----
  // timeOrigin + now() equals Date.now(), as in a real page; the wall-clock origin is never visible
  const PP = protoOf(performance, window.Performance);
  const now = function now() { return vt; }, timeOrigin = function timeOrigin() { return EPOCH; };
  define(PP, "now", { writable: true, value: now });
  define(PP, "timeOrigin", { get: timeOrigin });
  if (performance.now !== now) define(performance, "now", { writable: true, value: now });
  if (performance.timeOrigin !== EPOCH) define(performance, "timeOrigin", { get: timeOrigin });
  function MDate(...a) {
    if (!new.target) return new RealDate(EPOCH + vt).toString();
    return a.length ? new RealDate(...a) : new RealDate(EPOCH + vt);
  }
  MDate.prototype = RealDate.prototype;
  MDate.now = () => EPOCH + vt;
  MDate.UTC = RealDate.UTC;
  MDate.parse = RealDate.parse;
  window.Date = MDate;

  // ---- virtual timers ----
  let tid = 1;
  const timers = new Map();
  const addTimer = (fn, d, args, interval) => {
    const id = tid++;
    if (typeof fn === "function") timers.set(id, { due: vt + Math.max(0, +d || 0), fn, args, interval, seq: id });
    return id;
  };
  window.setTimeout = (fn, d, ...args) => { markClock("setTimeout"); return addTimer(fn, d, args, null); };
  window.setInterval = (fn, d, ...args) => { markClock("setInterval"); return addTimer(fn, d, args, Math.max(1, +d || 0)); };
  window.clearTimeout = window.clearInterval = (id) => { timers.delete(id); };
  function runTimersUntil(t) {
    for (let guard = 0; guard < 100000; guard++) {
      let next = null;
      for (const [id, tm] of timers) if (tm.due <= t && (!next || tm.due < next[1].due || (tm.due === next[1].due && tm.seq < next[1].seq))) next = [id, tm];
      if (!next) break;
      const [id, tm] = next;
      vt = Math.max(vt, tm.due);
      if (tm.interval) { tm.due += tm.interval; tm.seq = tid++; } else timers.delete(id);
      try { tm.fn(...tm.args); } catch (e) { errors.push(String(e && e.stack || e)); }
    }
    vt = t;
  }

  // ---- virtual requestAnimationFrame: one callback round per seek ----
  let rid = 1;
  let rafQ = new Map();
  window.requestAnimationFrame = (fn) => { markClock("requestAnimationFrame"); const id = rid++; rafQ.set(id, fn); return id; };
  window.cancelAnimationFrame = (id) => { rafQ.delete(id); };
  function flushRAF() {
    const q = rafQ; rafQ = new Map();
    for (const fn of q.values()) { try { fn(vt); } catch (e) { errors.push(String(e && e.stack || e)); } }
  }

  // ---- adapters ----
  const timelines = [];        // GSAP (optional library)
  let blurCfg = null;         // __mosio.motionBlur: read by the driver after load
  const seekFns = [];          // explicit __mosio.onSeek
  const births = new WeakMap(); // WAAPI/CSS animation -> virtual ms when first seen
  const handles = new Map();   // delayFrame label -> pending
  let frame = 0;

  function applyAnimations(t) {
    for (const a of document.getAnimations()) {
      let b = births.get(a);
      if (b === undefined) { b = ready ? lastVt : 0; births.set(a, b); }
      try { a.pause(); a.currentTime = Math.max(0, t - b); } catch (e) { errors.push("animation seek: " + e); }
    }
  }
  let lastVt = 0;

  // Live mode (Studio preview playback) never waits for `seeked` and never promises an exact frame. On consecutive live
  // frames a <video> is hard-seeked once and then PLAYS natively (muted, rate 1): media playback runs on the real
  // clock, which the runtime's timer/Date shims do not touch, so playback itself costs no decode-per-frame. After that it
  // is only corrected when the drift against the virtual clock exceeds LIVE_DRIFT_S. A hard seek is also used for a jump
  // (a frame that is not last+1 or last+2, e.g. a scrub or a loop), after the video ended, or while paused and off by
  // more than LIVE_SLACK frames. A seek in flight on that element is never stacked on. Every non-live `_seek` pauses the
  // videos and takes the exact path (renders, stills, preview.frame and preview.board never use live mode).
  const LIVE_SLACK = 1.5;      // frames: a paused element this close to its target is left alone
  const LIVE_DRIFT_S = 0.25;   // seconds: a playing element is hard-seeked only beyond this drift
  let lastLive = null;         // frame of the previous live _seek; null after any non-live one
  function pauseVideos() { for (const v of document.querySelectorAll("video")) { try { v.pause(); } catch (e) { /* element gone */ } v.muted = true; } }
  function seekVideosLive(t) {
    const consecutive = lastLive !== null && (frame - lastLive === 1 || frame - lastLive === 2);
    lastLive = frame;
    for (const v of document.querySelectorAll("video")) {
      v.muted = true;
      if (v.readyState < 1) continue;
      const target = Math.min(t / 1000 + 0.5 / fps, Math.max(0, v.duration - 0.5 / fps));
      const atEnd = target >= v.duration - 1.5 / fps;
      const hard = () => { try { v.currentTime = target; } catch (e) { errors.push("video seek: " + e); } };
      if (!consecutive) {                                   // jump, first live frame, or backwards: hold still and seek
        if (!v.paused) v.pause();
        if (!v.seeking && Math.abs(v.currentTime - target) > LIVE_SLACK / fps) hard();
        continue;
      }
      if (v.seeking) continue;
      const drift = Math.abs(v.currentTime - target);
      if (v.ended || (!v.paused && drift > LIVE_DRIFT_S) || (v.paused && drift > LIVE_SLACK / fps)) hard();
      if (v.paused && !atEnd) { v.playbackRate = 1; const p = v.play(); if (p && p.catch) p.catch(() => {}); }
    }
  }

  // A clip (`data-start`) shows media time `data-media-start + (t - data-start) * data-playback-rate`, and only inside its
  // window: outside it the element is hidden (applyClips) and is neither seeked nor waited for, so a scene with many
  // clips decodes the one or two on screen, not all of them every frame.
  function clipOf(v, s) {
    if (!v.hasAttribute("data-start")) return { on: true, at: s };
    const st = +v.getAttribute("data-start") || 0, du = v.hasAttribute("data-duration") ? +v.getAttribute("data-duration") : Infinity;
    const rate = +v.getAttribute("data-playback-rate") > 0 ? +v.getAttribute("data-playback-rate") : 1;
    return { on: s >= st && s < st + du, at: (+v.getAttribute("data-media-start") || 0) + (s - st) * rate };
  }
  async function seekVideos(t) {
    moved.clear();
    const vids = Array.from(document.querySelectorAll("video"));
    await Promise.all(vids.map(async (v) => {
      v.pause(); v.muted = true;
      const clip = clipOf(v, t / 1000);
      if (!clip.on) return;
      if (v.readyState < 1) await new Promise((res, rej) => { v.addEventListener("loadedmetadata", res, { once: true }); v.addEventListener("error", () => rej(new Error("E_ASSET_DECODE video " + (v.currentSrc || v.src))), { once: true }); });
      const target = Math.min(clip.at + 0.5 / fps, Math.max(0, v.duration - 0.5 / fps));
      if (Math.abs(v.currentTime - target) > 1e-6 || v.readyState < 2) {
        await seekTo(v, target);
      }
      sought.set(v, target);
      if (v.readyState < 2) await new Promise((res) => v.addEventListener("canplay", res, { once: true }));
    }));
  }

  // Chromium hands a <video>'s pictures to the display compositor on a thread and a path of their own, and `seeked` says
  // only that the picture is decoded. A picture is refused, and not offered again, while the one before it is not
  // acknowledged or while the element is not drawn yet. So before a frame with a video is captured the driver composites
  // the page (render/settle.rs) and calls `_handover` before each pass: requestVideoFrameCallback makes Chromium offer
  // the current picture again (one that was accepted is not sent twice) and makes the video's surface take part in every
  // BeginFrame, so that the pass ends only after the offer was dealt with. `awaited` holds the videos whose sought
  // picture has not reached that thread: the callback registered before the seek has not run.
  const rVFC = window.HTMLVideoElement && HTMLVideoElement.prototype.requestVideoFrameCallback;
  const awaited = new WeakSet();
  let fresh = true; // no frame was captured since the page load (or a replayed frame)
  const moved = new Set(); // the videos that got a new picture on this frame
  function awaitPicture(v) {
    awaited.add(v); moved.add(v);
    rVFC.call(v, () => { awaited.delete(v); });
  }
  const videosOn = () => Array.from(document.querySelectorAll("video")).filter((v) => clipOf(v, vt / 1000).on);

  // A video's surface on the compositor is made in the background once its metadata is known, through two other
  // processes, and until it exists every offer is dropped. Nothing in the page tells when it does. What tells is a
  // BeginFrame that reports damage while nothing but the video's picture changed: the first time a video is drawn the
  // driver gets the page quiet, has `_repaint` seek it to a neighbouring time (which always makes a new picture) and
  // looks for that damage. `known` maps the videos that passed to the source they passed with, `unknown` lists this
  // frame's others. A video that surely is not drawn waits for its turn; a covered or clipped one counts as drawn.
  const known = new WeakMap(), sought = new WeakMap();
  let unknown = [];
  function maybeDrawn(v) {
    const r = v.getBoundingClientRect();
    return v.videoWidth > 0 && r.right > 0 && r.bottom > 0 && r.left < innerWidth && r.top < innerHeight && r.width > 0 && r.height > 0 &&
      v.checkVisibility({ opacityProperty: true, visibilityProperty: true, contentVisibilityAuto: true });
  }
  async function seekTo(v, target) {
    const p = new Promise((res) => v.addEventListener("seeked", res, { once: true }));
    // a seek to where the video is makes no new picture, and a file without a video track never makes one
    if (v.videoWidth > 0 && Math.abs(v.currentTime - target) > 1e-6) awaitPicture(v);
    v.currentTime = target; await p;
  }

  // Every image the page shows is verified once by a FULL decode of its bytes. Chromium renders a truncated
  // PNG partially and still reports it complete (fault fixture f3), so <img>.complete/decode() is not enough.
  // CSS images (background/mask) are decoded too so raster never sees a placeholder.
  const verified = new Map(); // absolute url -> Promise<true | error string>
  const realFetch = window.fetch.bind(window);
  function verifyImage(url) {
    const abs = new URL(url, location.href).href;
    if (!verified.has(abs)) {
      verified.set(abs, realFetch(abs)
        .then((r) => (r.ok ? r.blob() : Promise.reject(new Error("HTTP " + r.status))))
        .then((b) => (/svg/.test(b.type) ? true : createImageBitmap(b).then((bm) => { bm.close(); return true; })))
        .catch((e) => (/HTTP 404/.test(String(e && e.message)) ? "E_ASSET_MISSING" : "E_ASSET_DECODE")));
    }
    return verified.get(abs);
  }
  function cssImageUrls() {
    const urls = new Set();
    for (const el of document.querySelectorAll("*")) {
      const cs = getComputedStyle(el);
      for (const v of [cs.backgroundImage, cs.maskImage, cs.webkitMaskImage]) {
        if (!v || v === "none") continue;
        for (const m of v.matchAll(/url\(["']?([^"')]+)["']?\)/g)) if (!m[1].startsWith("#")) urls.add(m[1]);
      }
    }
    return urls;
  }
  let pendingImages = new Set();

  const idOf = (el) => (el && el.closest && el.closest("[data-mosio-id]") || {}).getAttribute?.("data-mosio-id") || null;

  const pendingList = () => {
    const p = [];
    if (document.readyState !== "complete") p.push("document:load");
    for (const l of handles.keys()) p.push("handle:" + l);
    for (const f of document.fonts) if (f.status === "loading") p.push("font:" + f.family.replace(/"/g, "") + " " + f.weight);
    for (const img of document.images) if (!img.complete) p.push("image:" + img.getAttribute("src"));
    for (const u of pendingImages) p.push("image-decode:" + u);
    for (const v of document.querySelectorAll("video")) if ((v.readyState < 2 || v.seeking) && clipOf(v, vt / 1000).on) p.push("video:" + v.getAttribute("src"));
    return p;
  };

  // Frame-ready barrier: everything the frame depends on is loaded and fully decoded, or a typed error.
  // `before` runs inside the timed window (used by _ready to wait for the load event).
  // `reseek` replaces the frame's own seek with the seeks of a `_repaint`: same time limit, same waiting after it.
  // Budget: `cfg.timeoutMs` for the page load (`before`), then a fresh `cfg.timeoutMs` for the frame's own
  // dependencies, so a slow load never eats into the image decode. A timer that fires while the only pending work is
  // image decodes (fetch + full decode: finite work that ends in a result or a typed error) waits once more for
  // `cfg.timeoutMs`: under GPU/CPU contention a photo's first decode at load has run past 15 s on an M4 GPU profile
  // (E_BARRIER_TIMEOUT image-decode, 1 run of 2) while the load stage alone took 1.4-6.5 s. Nothing is drawn before
  // the barrier resolves, so the longer wait never changes a frame. The driver's eval budgets allow for both
  // (render.rs: 3x for `_ready`, 2x for `_seek`).
  async function barrier(t, before, replay, live, reseek) {
    let timer, fire;
    const timeout = new Promise((r) => { fire = r; });
    const arm = (grace) => {
      realClearTimeout(timer);
      timer = realSetTimeout(() => {
        const pending = pendingList();
        if (grace && pending.length && pending.every((p) => p.startsWith("image-decode:"))) return arm(false);
        fire({ ok: false, code: "E_BARRIER_TIMEOUT", pending });
      }, cfg.timeoutMs);
    };
    arm(true);
    const work = (async () => {
      if (before) { await before(); arm(true); }
      if (reseek) await reseek();
      else if (live) seekVideosLive(t); // non-blocking: no exact frame is promised
      else if (!replay) await seekVideos(t); // a replayed frame is never captured: its video position is set by the next real frame
      const video = !replay && document.querySelector("video") !== null;
      while (handles.size) await new Promise((r) => realSetTimeout(r, 5));
      await document.fonts.ready;
      for (const f of document.fonts) if (f.status === "error") return { ok: false, code: "E_FONT_LOAD", detail: f.family + " " + f.weight };
      for (const img of document.images) {
        if (!img.complete) await new Promise((r) => { img.addEventListener("load", r, { once: true }); img.addEventListener("error", r, { once: true }); });
      }
      const urls = new Map();
      for (const img of document.images) { const src = img.currentSrc || img.getAttribute("src"); if (src) urls.set(src, idOf(img)); }
      for (const u of cssImageUrls()) if (!urls.has(u)) urls.set(u, null);
      pendingImages = new Set(urls.keys());
      // all verifications run at once; the first failure in document order is the one reported
      const checks = Array.from(urls.keys(), (u) => verifyImage(u).then((r) => { pendingImages.delete(u); return r; }));
      let k = 0;
      for (const [u, id] of urls) {
        const r = await checks[k++];
        if (r !== true) return { ok: false, code: r, detail: u.replace(location.origin, ""), id };
      }
      for (const img of document.images) { try { await img.decode(); } catch (e) { /* verified above; decode() rejects for display:none */ } }
      // one style/layout, then drain queued tasks (animation events etc.) so the next BeginFrame sees settled state.
      // Frames are produced by HeadlessExperimental.beginFrame from the driver, never by the wall clock.
      document.documentElement.getBoundingClientRect();
      presentGL();
      for (let i = 0; i < 3; i++) await new Promise((r) => realSetTimeout(r, 0));
      if (reseek) return { ok: true };
      // a <video> frame reaches the compositor on its own schedule after `seeked`: the driver never trusts a
      // no-damage probe for such a frame (it could keep the previous picture), it always captures
      // the first captured frame settles even when no clip is on: the load frame may have drawn a video it hides
      const on = video && !live && !before ? videosOn() : [];
      unknown = on.filter((v) => sought.has(v) && known.get(v) !== v.currentSrc && maybeDrawn(v));
      // `damage`: a video that got a new picture on this frame may be drawn, so its arrival should show
      const settle = on.length || (fresh && video && !live && !before)
        ? { unknown: unknown.length, damage: on.some((v) => moved.has(v) && maybeDrawn(v)) } : null;
      fresh = !!(before || replay);
      return { ok: true, video, settle };
    })();
    let res;
    try { res = await Promise.race([work, timeout]); }
    catch (e) { const m = String(e && e.message || e); res = { ok: false, code: m.startsWith("E_") ? m.split(" ")[0] : "E_SCENE_SCRIPT_ERROR", detail: m }; }
    realClearTimeout(timer);
    return res;
  }

  function result(r) {
    r.frame = frame; r.stateful = stateful; r.why = Array.from(why);
    if (failures.length && r.ok) { const f = failures[0]; r.ok = false; r.code = f.code; r.detail = f.detail; r.id = f.id || null; }
    if (errors.length) { r.ok = false; r.code = r.code || "E_SCENE_SCRIPT_ERROR"; r.errors = errors.splice(0); }
    return r;
  }

  // ---- external render artifacts (docs/3d/RENDER-ARTIFACTS.md): <img data-mosio-render="id"> shows frame
  // clamp(frame + data-mosio-render-offset) of render `id`; data-mosio-render-hold="hide" hides it outside the range.
  // The barrier then loads and fully decodes that PNG like any other image.
  const renderFrames = cfg.renders || {};
  function applyRenders(f) {
    for (const el of document.querySelectorAll("img[data-mosio-render]")) {
      const id = el.getAttribute("data-mosio-render");
      const n = renderFrames[id];
      if (!n) { failures.push({ code: "E_UNKNOWN_RENDER", detail: "render '" + id + "' is not available to this scene", id: idOf(el) }); continue; }
      const k = f + (+el.getAttribute("data-mosio-render-offset") || 0);
      const inside = k >= 0 && k < n;
      el.style.visibility = !inside && el.getAttribute("data-mosio-render-hold") === "hide" ? "hidden" : "";
      const src = "/_render/" + id + "/" + String(Math.min(n - 1, Math.max(0, k))).padStart(6, "0") + ".png";
      if (el.getAttribute("src") !== src) el.setAttribute("src", src);
    }
  }

  // ---- GSAP timeline seek ----
  // GSAP treats a zero-duration tween (`tl.set(el, {autoAlpha: 1}, 0)`) at time 0 as "not started yet" whenever the
  // playhead arrives at 0 by rewinding (it reverts it), and totalTime(0) is a no-op on a timeline whose playhead already
  // sits at 0 (a fresh paused timeline, or one filled after it was registered). So the state at 0 depended on how 0 was
  // reached: frame 0 on a fresh page differed from frame 0 after seeking back. Time 0 is the first instant of the
  // timeline, so everything starting at 0 must be applied there: seek to TL_EPS instead of exactly 0. That puts the
  // playhead just past 0 whichever way it arrives (forward from a fresh page or backward from any later frame), so the
  // zero-duration tweens at 0 are rendered at their end state and running tweens are 1 microsecond in (invisible).
  const TL_EPS = 1e-6;
  // A timeline whose whole duration is 0 (nothing but sets) has no room past 0 to seek into: totalTime clamps back to
  // 0 and is a no-op at the playhead, so force one render at 0 instead (render(time, suppressEvents, force)).
  const seekTl = (tl, s) => {
    const r = tl.totalTime(s > 0 ? s : TL_EPS);
    if (!(s > 0) && !(tl.totalDuration() > 0) && typeof tl.render === "function") tl.render(0, true, true);
    return r;
  };

  // ---- HyperFrames compatibility adapter: window.__timelines + data-start/data-duration clips ----
  const hfStore = {};
  const registerTl = (tl) => { if (tl && typeof tl.totalTime === "function" && !timelines.includes(tl)) { tl.pause(); timelines.push(tl); seekTl(tl, vt / 1000); } };
  Object.defineProperty(window, "__timelines", {
    configurable: true,
    get() { return new Proxy(hfStore, { set(o, k, v) { o[k] = v; registerTl(v); return true; } }); },
    set(v) { if (v && typeof v === "object") for (const k of Object.keys(v)) { hfStore[k] = v[k]; registerTl(v[k]); } },
  });
  function applyClips(t) {
    for (const el of document.querySelectorAll("[data-start][data-duration]")) {
      if (el.hasAttribute("data-composition-id")) continue;
      const st = +el.getAttribute("data-start"), du = +el.getAttribute("data-duration"), s = t / 1000;
      el.style.visibility = s >= st && s < st + du ? "" : "hidden";
    }
  }

  // ---- GSAP role-based default ease (opt-in) ----
  // OFF by default: a project that does not opt in renders exactly as before. A scene opts in with
  // `__mosio.roleEase = true` before it registers its timeline. Then a tween that names no ease (or the built-in
  // "power1.out") gets one by role: an entrance lands on power3.out, an exit launches on power2.in, a plain move uses
  // power2.inOut. Any other explicit ease (also "none"), a timeline `defaults.ease` and a user `gsap.defaults({ease})`
  // are left alone. GSAP stores its built-in default as the resolved function, so an explicit "power1.out" cannot be
  // told from "no ease" and is replaced too. Applies to tweens that exist when the timeline is registered.
  const ROLE_EASE = { land: "power3.out", launch: "power2.in", move: "power2.inOut" };
  function tweenRole(tw) {
    const v = tw.vars || {}, from = v.startAt || null;
    const op = (o) => (o && (o.opacity !== undefined ? o.opacity : o.autoAlpha));
    const end = op(v);
    if (v.runBackwards) return "land";                       // gsap.from(): ends at the element's natural (visible) state
    if (end !== undefined && +end === 0 && !(from && +op(from) === 0)) return "launch";
    if (from && op(from) !== undefined && +op(from) === 0) return "land";
    if (end !== undefined && +end > 0) return "land";
    return "move";
  }
  function roleEase(tl) {
    const g = window.gsap;
    if (!g || typeof tl.getChildren !== "function" || typeof g.parseEase !== "function" || window.__mosio.roleEase !== true) return;
    const builtin = g.parseEase("power1.out");
    const userDefault = g.defaults && g.defaults().ease;   // GSAP keeps the resolved function here
    if (userDefault && userDefault !== "power1.out" && userDefault !== builtin) return;
    // GSAP stores its built-in default (power1.out) as the resolved ease function in `vars.ease`, so "no ease written"
    // and an explicit "power1.out" look the same here: both get the role ease. Write another ease to keep your own.
    for (const tw of tl.getChildren(true, true, false)) {
      if (!tw.vars || (tw.vars.ease != null && tw.vars.ease !== builtin) || !(tw.duration() > 0) || tw.__mosioRole) continue;
      const name = ROLE_EASE[tweenRole(tw)];
      tw.__mosioRole = name; tw.vars.ease = name; tw._ease = g.parseEase(name);
    }
  }

  // ---- deterministic spring: closed-form damped harmonic oscillator, a pure function of time ----
  // m·x'' + c·x' + k·(x - to) = 0, x(0) = from, x'(0) = velocity. No integration state, so a frame's value does not
  // depend on the frame rate or on which frames were rendered before.
  const SPRING_MAX_S = 60, SPRING_STEP_S = 0.001;
  function springCurve(k, c, m, from, to, v0) {
    const w0 = Math.sqrt(k / m), z = c / (2 * Math.sqrt(k * m)), y0 = from - to;
    if (Math.abs(z - 1) < 1e-9) {
      const b = v0 + w0 * y0;
      return { x: (t) => to + Math.exp(-w0 * t) * (y0 + b * t), v: (t) => Math.exp(-w0 * t) * (b - w0 * (y0 + b * t)) };
    }
    if (z < 1) {
      const wd = w0 * Math.sqrt(1 - z * z), a = z * w0, b = (v0 + a * y0) / wd;
      return {
        x: (t) => to + Math.exp(-a * t) * (y0 * Math.cos(wd * t) + b * Math.sin(wd * t)),
        v: (t) => Math.exp(-a * t) * ((b * wd - a * y0) * Math.cos(wd * t) - (y0 * wd + a * b) * Math.sin(wd * t)),
      };
    }
    // r1 = w0²/r2 (r1·r2 = w0²) instead of -z·w0 + q, which cancels to 0 for a strongly over-damped spring
    const q = w0 * Math.sqrt(z * z - 1), r2 = -z * w0 - q, r1 = (w0 * w0) / r2, c2 = (v0 - r1 * y0) / (r2 - r1), c1 = y0 - c2;
    return { x: (t) => to + c1 * Math.exp(r1 * t) + c2 * Math.exp(r2 * t), v: (t) => c1 * r1 * Math.exp(r1 * t) + c2 * r2 * Math.exp(r2 * t) };
  }
  function spring(o) {
    o = o || {};
    const num = (k, d, min) => {
      const v = o[k] === undefined ? d : o[k];
      if (typeof v !== "number" || !Number.isFinite(v) || (min !== null && !(v > min))) throw new TypeError("__mosio.spring: " + k + " must be a finite number" + (min !== null ? " > " + min : ""));
      return v;
    };
    const k = num("stiffness", 100, 0), c = num("damping", 10, null), m = num("mass", 1, 0);
    if (c < 0) throw new TypeError("__mosio.spring: damping must be a finite number >= 0");
    const from = num("from", 0, null), to = num("to", 1, null), v0 = num("velocity", 0, null);
    const span = Math.abs(to - from);
    const restDelta = o.restDelta === undefined ? Math.max(span, 1) * 1e-3 : num("restDelta", 0, 0);
    const restSpeed = o.restSpeed === undefined ? restDelta * 10 : num("restSpeed", 0, 0);
    if (c === 0 && (from !== to || v0 !== 0)) throw new TypeError("__mosio.spring: damping must be > 0 (an undamped spring never settles)");
    const curve = springCurve(k, c, m, from, to, v0);
    // settling time: the last millisecond step where the spring is still outside the rest band (fixed grid, so the
    // same options always give the same duration)
    let last = 0;
    const n = Math.round(SPRING_MAX_S / SPRING_STEP_S);
    for (let i = 1; i <= n; i++) {
      const t = i * SPRING_STEP_S;
      if (Math.abs(curve.x(t) - to) > restDelta || Math.abs(curve.v(t)) > restSpeed) last = i;
    }
    // a spring still moving at the cap would jump to `to` there: refuse it instead of snapping
    if (last === n) throw new RangeError("__mosio.spring: the spring does not settle within " + SPRING_MAX_S + " s; raise damping (or lower it if the spring is heavily over-damped) or stiffness");
    const duration = (last + 1) / 1000; // whole milliseconds (SPRING_STEP_S)
    const at = (t) => (!(t > 0) ? from : t >= duration ? to : curve.x(t));
    // GSAP-style ease: progress 0..1 over `duration` -> normalised position (ends exactly at 1)
    const unit = from === to ? null : springCurve(k, c, m, 0, 1, v0 / (to - from));
    const ease = (p) => (!(p > 0) ? 0 : p >= 1 ? 1 : unit ? unit.x(p * duration) : 1);
    return Object.assign(at, { duration, ease, velocity: (t) => (!(t > 0) ? v0 : t >= duration ? 0 : curve.v(t)), from, to });
  }

  // ---- named time points (docs/design/TIME-EVENTS.md): __mosio.at(label, seconds) -> the stored override or seconds.
  // Overrides come only from __MOSIO_CFG.timing (this scene's entry of timing.json), in render and preview alike.
  const timing = Object.assign(Object.create(null), cfg.timing || {});
  const points = new Map();    // label -> default seconds, in declaration order
  const late = [];             // labels first declared after load (seek code): a timeline cannot discover them
  const LABEL = /^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$/;
  function at(label, seconds) {
    const l = String(label), d = +seconds;
    if (!LABEL.test(l)) { failures.push({ code: "E_TIME_LABEL", detail: "time point label " + JSON.stringify(l) + " must be 1-64 letters, digits, . _ - (starting with a letter or digit)", id: null }); return Number.isFinite(d) ? d : 0; }
    if (!Number.isFinite(d) || d < 0) { failures.push({ code: "E_TIME_DEFAULT", detail: "time point " + l + ": default " + String(seconds) + " must be a finite number of seconds >= 0", id: null }); return 0; }
    if (!points.has(l)) { points.set(l, d); if (ready) late.push(l); }
    else if (points.get(l) !== d) failures.push({ code: "E_TIME_LABEL_DUPLICATE", detail: "time point " + l + " is declared with " + points.get(l) + "s and " + d + "s; labels are unique per scene", id: null });
    const o = timing[l];
    return typeof o === "number" && Number.isFinite(o) ? o : d;
  }

  // ---- camera: shots aimed at elements, solved as a pure function of time (docs/PROJECT-FORMAT.md "Camera") ----
  // A scene declares `<script type="application/mosio-camera">{...}</script>`. The runtime transforms <body> (the
  // stage root), so the scene's own animations are untouched. Every state below is computed from the frame's time,
  // the shots and the measured target boxes only: no wall clock, no state carried between frames, seeded noise.
  const CAM = (() => {
    class CamErr extends Error { constructor(code, detail, id) { super(detail); this.code = code; this.id = id || null; } }
    const bad = (m) => new CamErr("E_CAMERA_BAD_SHOT", m);
    const clamp = (x, a, b) => (x < a ? a : x > b ? b : x);
    const lerp = (a, b, t) => a + (b - a) * t;
    const isNum = (v) => typeof v === "number" && Number.isFinite(v);
    const smooth = (x) => { x = clamp(x, 0, 1); return x * x * (3 - 2 * x); };

    // ---- eases: our own formulas (the same as GSAP's power/sine/expo/back), so a camera never depends on whether
    // GSAP is loaded; any other name goes to gsap.parseEase when the library is there (CustomEase strings, elastic...)
    const pw = (n) => ({ in: (p) => Math.pow(p, n), out: (p) => 1 - Math.pow(1 - p, n), inOut: (p) => (p < 0.5 ? 0.5 * Math.pow(2 * p, n) : 1 - 0.5 * Math.pow(2 * (1 - p), n)) });
    const FAM = {
      power1: pw(2), power2: pw(3), power3: pw(4), power4: pw(5),
      sine: { in: (p) => 1 - Math.cos((p * Math.PI) / 2), out: (p) => Math.sin((p * Math.PI) / 2), inOut: (p) => -(Math.cos(Math.PI * p) - 1) / 2 },
      expo: {
        in: (p) => (p <= 0 ? 0 : Math.pow(2, 10 * (p - 1))), out: (p) => (p >= 1 ? 1 : 1 - Math.pow(2, -10 * p)),
        inOut: (p) => (p <= 0 ? 0 : p >= 1 ? 1 : p < 0.5 ? 0.5 * Math.pow(2, 20 * p - 10) : 1 - 0.5 * Math.pow(2, -20 * p + 10)),
      },
    };
    const backFn = (kind, s) => kind === "out" ? (p) => { const q = p - 1; return 1 + q * q * ((s + 1) * q + s); }
      : kind === "in" ? (p) => p * p * ((s + 1) * p - s)
      : (p) => { const c = s * 1.525; return p < 0.5 ? (Math.pow(2 * p, 2) * ((c + 1) * 2 * p - c)) / 2 : (Math.pow(2 * p - 2, 2) * ((c + 1) * (2 * p - 2) + c) + 2) / 2; };
    const ALIAS = { none: "linear", linear: "linear", cut: "cut", "ease-in": "power2.in", "ease-out": "power2.out", "ease-in-out": "power2.inOut", "hard-in": "power4.in", "hard-out": "power4.out" };
    function bezier(x1, y1, x2, y2) {
      const cx = 3 * x1, bx = 3 * (x2 - x1) - cx, ax = 1 - cx - bx, cy = 3 * y1, by = 3 * (y2 - y1) - cy, ay = 1 - cy - by;
      const X = (t) => ((ax * t + bx) * t + cx) * t, Y = (t) => ((ay * t + by) * t + cy) * t;
      return (p) => {
        if (p <= 0) return 0;
        if (p >= 1) return 1;
        let lo = 0, hi = 1, t = p;
        for (let i = 0; i < 40; i++) { const x = X(t); if (x < p) lo = t; else hi = t; t = (lo + hi) / 2; }
        return Y(t);
      };
    }
    function ease(spec) {
      if (Array.isArray(spec)) {
        if (spec.length === 4 && spec.every(isNum) && spec[0] >= 0 && spec[0] <= 1 && spec[2] >= 0 && spec[2] <= 1) return bezier(...spec);
        throw bad("ease " + JSON.stringify(spec) + " must be a name or a cubic-bezier [x1, y1, x2, y2] with x in 0..1");
      }
      if (typeof spec !== "string") throw bad("ease must be a name or [x1, y1, x2, y2]");
      const name = ALIAS[spec] || spec;
      if (name === "linear") return (p) => p;
      if (name === "cut") return (p) => (p >= 1 ? 1 : 0);
      const m = /^(power[1-4]|sine|expo|back)\.(in|out|inOut)(?:\(\s*([-+]?[0-9]*\.?[0-9]+)\s*\))?$/.exec(name);
      if (m) {
        if (m[1] === "back") return backFn(m[2], m[3] === undefined ? 1.70158 : +m[3]);
        if (m[3] === undefined) return FAM[m[1]][m[2]];
      }
      const g = window.gsap;
      const f = g && typeof g.parseEase === "function" ? g.parseEase(spec, null) : null;
      if (typeof f === "function") return (p) => (p <= 0 ? 0 : p >= 1 ? 1 : f(p));
      throw bad("unknown ease " + JSON.stringify(spec) + " (power1-4.in/out/inOut, sine, expo, back, linear, ease-in, ease-out, ease-in-out, hard-in, hard-out, [x1,y1,x2,y2]" + (g ? ", or a GSAP ease" : "") + ")");
    }
    // overshoot > 0 runs the eased progress through back.out(s): the move ends at 1 exactly, after passing it
    const withOvershoot = (f, s) => (s > 0 ? ((b) => (p) => (p >= 1 ? 1 : b(f(p))))(backFn("out", s)) : f);

    // ---- seeded 1-D value noise (a lattice hash, quintic fade) and fractal sum ----
    const h32 = (a, b) => {
      let x = (Math.imul(a ^ 0x9E3779B9, 0x85EBCA6B) ^ Math.imul((b + 0x7F4A7C15) | 0, 0xC2B2AE35)) >>> 0;
      x ^= x >>> 15; x = Math.imul(x, 0x2C1B3C6D) >>> 0; x ^= x >>> 12; x = Math.imul(x, 0x297A2D39) >>> 0; x ^= x >>> 15;
      return x >>> 0;
    };
    const lattice = (seed, i) => h32(seed | 0, i | 0) / 2147483648 - 1;      // [-1, 1)
    const fade = (t) => t * t * t * (t * (t * 6 - 15) + 10);
    const vnoise = (seed, x) => { const i = Math.floor(x); return lerp(lattice(seed, i), lattice(seed, i + 1), fade(x - i)); };
    const fbm = (seed, x, oct, mult) => {
      let a = 1, sum = 0, norm = 0, f = 1;
      for (let k = 0; k < oct; k++) { sum += a * vnoise((seed + k * 101) | 0, x * f + k * 17.3); norm += a; a *= mult; f *= 2; }
      return sum / norm;
    };

    // ---- van Wijk & Nuij 2003, "Smooth and efficient zooming and panning": the optimal path between two views
    // (centres a distance d apart, visible widths w0 and w1) in (u, w) space, for the zoom-pan trade-off rho.
    // u is the distance along the line between the centres, w the visible width, s the path length parameter.
    function vanWijk(w0, w1, d, rho) {
      if (!(d > 1e-9)) {                     // no pan: the optimal path is a pure exponential zoom
        const dir = Math.sign(Math.log(w1 / w0)) || 1;
        return { S: Math.abs(Math.log(w1 / w0)) / rho, at: (s) => ({ u: 0, w: w0 * Math.exp(dir * rho * s) }) };
      }
      const r2 = rho * rho, r4 = r2 * r2;
      const b0 = (w1 * w1 - w0 * w0 + r4 * d * d) / (2 * w0 * r2 * d);
      const b1 = (w1 * w1 - w0 * w0 - r4 * d * d) / (2 * w1 * r2 * d);
      const q0 = -Math.asinh(b0), q1 = -Math.asinh(b1);   // ln(-b + sqrt(b^2 + 1)), stable for large b
      const ch = Math.cosh(q0), sh = Math.sinh(q0);
      return {
        S: (q1 - q0) / rho,
        at: (s) => ({ u: (w0 / r2) * (ch * Math.tanh(rho * s + q0) - sh), w: (w0 * ch) / Math.cosh(rho * s + q0) }),
      };
    }

    // ---- 4x4 matrices, column-major, applied to column vectors ----
    const I4 = () => [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1];
    const mul = (a, b) => { const o = new Array(16).fill(0); for (let c = 0; c < 4; c++) for (let r = 0; r < 4; r++) { let s = 0; for (let k = 0; k < 4; k++) s += a[k * 4 + r] * b[c * 4 + k]; o[c * 4 + r] = s; } return o; };
    const T4 = (x, y) => { const m = I4(); m[12] = x; m[13] = y; return m; };
    const S4 = (s) => { const m = I4(); m[0] = s; m[5] = s; return m; };
    const RZ = (deg) => { const a = (deg * Math.PI) / 180, m = I4(); m[0] = Math.cos(a); m[1] = Math.sin(a); m[4] = -Math.sin(a); m[5] = Math.cos(a); return m; };
    const RY = (deg) => { const a = (deg * Math.PI) / 180, m = I4(); m[0] = Math.cos(a); m[2] = -Math.sin(a); m[8] = Math.sin(a); m[10] = Math.cos(a); return m; };
    const RX = (deg) => { const a = (deg * Math.PI) / 180, m = I4(); m[5] = Math.cos(a); m[6] = Math.sin(a); m[9] = -Math.sin(a); m[10] = Math.cos(a); return m; };
    const PERSP = (d) => { const m = I4(); m[11] = -1 / d; return m; };

    // ---- vocabulary ----
    const FEEL = {                      // default ease, overshoot (back.out strength) and noise (multiplier of the handheld noise)
      calm: { ease: "sine.inOut", overshoot: 0, noise: 0 },
      firm: { ease: "power3.inOut", overshoot: 0.6, noise: 0 },
      dramatic: { ease: "expo.inOut", overshoot: 0, noise: 0 },
      handheld: { ease: "sine.inOut", overshoot: 0, noise: 1 },
    };
    const DUR = { "zoom-in": 1.2, "zoom-out": 1.2, reveal: 1.6, "earth-zoom": 2.4, "zoom-through": 1.6, tour: 0, pan: 2, trace: 3, orbit: 3, "ken-burns": 6, whip: 0.35 };
    const FIXED_EASE = { "zoom-through": "power3.in", whip: "power4.inOut" };   // the shot's character; only `ease` overrides it
    const OWN_BLEND = { reveal: "cut", "ken-burns": "cut", orbit: "ease-in-out", trace: "ease-in-out" };
    const COMMON = ["shot", "at", "dur", "feel", "ease", "overshoot", "noise", "confine", "blend", "blendDur"];
    const FRAMING = ["to", "from", "fit", "pad", "anchor", "offset", "maxZoom"];
    const KEYS = {
      "zoom-in": [...COMMON, ...FRAMING], "zoom-out": [...COMMON, ...FRAMING], reveal: [...COMMON, ...FRAMING], "zoom-through": [...COMMON, ...FRAMING],
      "earth-zoom": [...COMMON, ...FRAMING, "via", "rho", "path"],
      tour: [...COMMON, ...FRAMING, "targets", "hold", "move", "rho", "path"],
      pan: [...COMMON, ...FRAMING, "by", "zoom"],
      trace: [...COMMON, "along", "zoom", "range", "anchor", "offset"],
      orbit: [...COMMON, ...FRAMING, "yaw", "pitch", "perspective"],
      "ken-burns": [...COMMON, ...FRAMING, "zoom", "drift"],
      whip: [...COMMON, ...FRAMING, "by", "blur"],
      shake: ["shot", "at", "dur", "preset", "freq", "amp", "rot", "octaves", "ampMult", "blendIn", "blendOut", "seed", "dir"],
      handheld: ["shot", "at", "dur", "freq", "amp", "rot", "octaves", "ampMult", "blendIn", "blendOut", "seed"],
      parallax: ["shot", "at", "dur", "strength"],
    };
    const OVERLAY = new Set(["shake", "handheld", "parallax"]);
    const SHAKE = {                     // one-shot impulse shapes; amp in px and rot in degrees at a 1920 px wide stage
      bump: { dur: 0.5, freq: 22, amp: 14, rot: 0.5, octaves: 1, shape: "decay", blendIn: 0, blendOut: 0 },
      recoil: { dur: 0.7, freq: 9, amp: 24, rot: 0.3, octaves: 1, shape: "kick", blendIn: 0, blendOut: 0, dir: [0, 1] },
      rumble: { dur: 1.2, freq: 16, amp: 5, rot: 0.25, octaves: 2, shape: "sustain", blendIn: 0.15, blendOut: 0.45 },
    };
    const WIGGLE = { dur: 0.6, freq: 8, amp: 8, rot: 0.2, octaves: 1, shape: "sustain", blendIn: 0.1, blendOut: 0.25 };
    const HANDHELD = { freq: 0.7, amp: 2.5, rot: 0.12, octaves: 2, blendIn: 0.5, blendOut: 0.5 };
    const ANCHOR = { center: [0.5, 0.5], "left-third": [1 / 3, 0.5], "right-third": [2 / 3, 0.5], "top-third": [0.5, 1 / 3], "bottom-third": [0.5, 2 / 3],
      "thirds-tl": [1 / 3, 1 / 3], "thirds-tr": [2 / 3, 1 / 3], "thirds-bl": [1 / 3, 2 / 3], "thirds-br": [2 / 3, 2 / 3] };
    const holdFor = (chars) => Math.max(0.8, chars / 15);           // seconds a stop holds so its text can be read
    const MAX_SHOTS = 256;

    // ---- parse and validate: text of the block -> plan ----
    function build(text, o) {
      const W = o.W, H = o.H, env = o.env || {};
      let raw;
      try { raw = JSON.parse(text); } catch (e) { throw bad("the camera block is not valid JSON: " + e.message); }
      const head = Array.isArray(raw) ? { shots: raw } : raw;
      if (!head || typeof head !== "object") throw bad("the camera block must be an array of shots or { shots: [...] }");
      for (const k of Object.keys(head)) if (!["shots", "feel", "stage", "confine", "damping", "seed"].includes(k)) throw bad("unknown camera key " + JSON.stringify(k) + " (shots, feel, stage, confine, damping, seed)");
      if (!Array.isArray(head.shots) || head.shots.length > MAX_SHOTS) throw bad("shots must be an array of at most " + MAX_SHOTS);
      if (head.feel !== undefined && !FEEL[head.feel]) throw bad("unknown feel " + JSON.stringify(head.feel) + " (calm, firm, dramatic, handheld)");
      const stage = head.stage === undefined ? [W, H] : head.stage;
      if (!Array.isArray(stage) || stage.length !== 2 || !stage.every((v) => isNum(v) && v >= 1 && v <= 1e5) || stage[0] < W - 1e-6 || stage[1] < H - 1e-6) throw bad("stage must be [width, height] in px, at least the frame size");
      const damping = head.damping === undefined ? 0 : head.damping;
      if (!isNum(damping) || damping < 0 || damping > 5) throw bad("damping must be seconds between 0 and 5");
      const headConfine = head.confine === undefined ? true : head.confine;
      if (typeof headConfine !== "boolean") throw bad("confine must be true or false");
      const seed0 = (isNum(head.seed) ? head.seed : 0) ^ (o.seed | 0);
      const sc = W / 1920;
      const plan = { W, H, SW: stage[0], SH: stage[1], damping, confine: headConfine, mains: [], overlays: [], parallax: [], shots: [],
        initial: { cx: W / 2, cy: H / 2, z: 1, yaw: 0, pitch: 0, blur: 0, pivot: null, persp: 0 } };

      const targetList = (sh, k, v, i) => {
        const arr = typeof v === "string" ? [v] : v;
        if (!Array.isArray(arr) || !arr.length || arr.length > 64 || !arr.every((x) => typeof x === "string" && x.replace(/^#/, "").length > 0 && x.length <= 200)) throw bad("shot #" + i + " " + sh.shot + ": " + k + " must be a target id or a non-empty array of ids (data-mosio-id, with or without #)");
        const ids = arr.map((x) => x.replace(/^#/, ""));
        for (const id of ids) if (id !== "stage" && env.has && !env.has(id)) throw new CamErr("E_CAMERA_UNKNOWN_TARGET", "shot #" + i + " " + sh.shot + ": unknown target " + JSON.stringify(id) + " in " + k + " (no element has data-mosio-id=\"" + id + "\")", id);
        return ids;
      };
      const bnum = (sh, k, def, lo, hi, i) => {
        const v = sh[k] === undefined ? def : sh[k];
        if (!isNum(v) || v < lo || v > hi) throw bad("shot #" + i + " " + sh.shot + ": " + k + " must be a number between " + lo + " and " + hi);
        return v;
      };
      const pair = (sh, k, def, i, lo, hi) => {
        const v = sh[k] === undefined ? def : sh[k];
        if (!Array.isArray(v) || v.length !== 2 || !v.every((x) => isNum(x) && x >= lo && x <= hi)) throw bad("shot #" + i + " " + sh.shot + ": " + k + " must be [a, b] with numbers between " + lo + " and " + hi);
        return v;
      };
      const framing = (sh, i, fitDef) => {
        const f = { fit: fitDef, pad: null, anchor: [0.5, 0.5], offset: [0, 0], maxZoom: 24 };
        if (sh.fit !== undefined) {
          if (sh.fit === "cover") f.fit = "cover";
          else if (isNum(sh.fit) && sh.fit > 0 && sh.fit <= 4) f.fit = sh.fit;
          else throw bad("shot #" + i + " " + sh.shot + ": fit must be a fraction of the frame (0 to 4) or \"cover\"");
        }
        if (sh.pad !== undefined) { f.pad = bnum(sh, "pad", 0, 0, 1e5, i); }
        if (sh.anchor !== undefined) {
          const a = typeof sh.anchor === "string" ? ANCHOR[sh.anchor] : sh.anchor;
          if (!Array.isArray(a) || a.length !== 2 || !a.every((x) => isNum(x) && x >= 0 && x <= 1)) throw bad("shot #" + i + " " + sh.shot + ": anchor must be one of " + Object.keys(ANCHOR).join(", ") + " or [x, y] fractions of the frame");
          f.anchor = a;
        }
        f.offset = pair(sh, "offset", [0, 0], i, -1e5, 1e5);
        f.maxZoom = bnum(sh, "maxZoom", 24, 1, 1000, i);
        return f;
      };
      const wave = (sh, base, i, dur) => {
        const w = Object.assign({}, base);
        for (const [k, lo, hi] of [["freq", 0.01, 120], ["amp", 0, 2000], ["rot", 0, 90], ["octaves", 1, 4], ["ampMult", 0, 1], ["blendIn", 0, 60], ["blendOut", 0, 60]]) w[k] = bnum(sh, k, w[k] === undefined ? (k === "ampMult" ? 0.5 : 0) : w[k], lo, hi, i);
        w.octaves = Math.round(w.octaves);
        w.seed = h32(seed0, i * 7919 + (isNum(sh.seed) ? sh.seed | 0 : 0));
        w.dir = sh.dir === undefined ? w.dir || [0, 1] : pair(sh, "dir", [0, 1], i, -1, 1);
        w.dur = dur;
        return w;
      };

      head.shots.forEach((sh, i) => {
        if (!sh || typeof sh !== "object" || Array.isArray(sh)) throw bad("shot #" + i + " must be an object");
        const kind = sh.shot;
        if (typeof kind !== "string" || !KEYS[kind]) throw bad("shot #" + i + ": unknown shot " + JSON.stringify(kind) + " (" + Object.keys(KEYS).join(", ") + ")");
        for (const k of Object.keys(sh)) if (!KEYS[kind].includes(k)) throw bad("shot #" + i + " " + kind + ": unknown key " + JSON.stringify(k) + " (allowed: " + KEYS[kind].join(", ") + ")");
        const at = sh.at === undefined ? null : bnum(sh, "at", 0, 0, 36000, i);
        const entry = { index: i, kind, at: 0, dur: 0 };
        if (kind === "parallax") {
          entry.at = at === null ? 0 : at;
          entry.dur = sh.dur === undefined ? Infinity : bnum(sh, "dur", 0, 0, 36000, i);
          entry.strength = bnum(sh, "strength", 0.25, -2, 2, i);
          plan.parallax.push(entry); plan.shots.push(entry); return;
        }
        if (kind === "shake" || kind === "handheld") {
          let base;
          if (kind === "handheld") base = Object.assign({}, HANDHELD, { amp: HANDHELD.amp * sc });
          else if (sh.preset !== undefined) {
            if (!SHAKE[sh.preset]) throw bad("shot #" + i + " shake: unknown preset " + JSON.stringify(sh.preset) + " (bump, recoil, rumble)");
            base = Object.assign({}, SHAKE[sh.preset], { amp: SHAKE[sh.preset].amp * sc });
          } else base = Object.assign({}, WIGGLE, { amp: WIGGLE.amp * sc });
          const dur = sh.dur === undefined ? (kind === "handheld" ? Infinity : base.dur) : bnum(sh, "dur", 0, 0.02, 36000, i);
          Object.assign(entry, wave(sh, base, i, dur), { kind, index: i, at: at === null ? 0 : at, dur, preset: sh.preset || null, shape: kind === "handheld" ? "sustain" : base.shape });
          plan.overlays.push(entry); plan.shots.push(entry); return;
        }
        const feelName = sh.feel === undefined ? head.feel : sh.feel;
        if (feelName !== undefined && !FEEL[feelName]) throw bad("shot #" + i + " " + kind + ": unknown feel " + JSON.stringify(feelName) + " (calm, firm, dramatic, handheld)");
        const feel = FEEL[feelName || "calm"];
        const easeName = sh.ease !== undefined ? sh.ease : FIXED_EASE[kind] && sh.feel === undefined ? FIXED_EASE[kind] : feel.ease;
        entry.feel = feelName || "calm";
        entry.easeFn = withOvershoot(ease(easeName), bnum(sh, "overshoot", FIXED_EASE[kind] && sh.feel === undefined ? 0 : feel.overshoot, 0, 5, i));
        entry.confine = sh.confine === undefined ? (kind === "orbit" ? false : headConfine) : sh.confine;
        if (typeof entry.confine !== "boolean") throw bad("shot #" + i + " " + kind + ": confine must be true or false");
        // noise: a number multiplies the handheld noise of the feel; an object overrides its numbers
        let noise = feel.noise;
        if (sh.noise !== undefined) {
          if (isNum(sh.noise) && sh.noise >= 0 && sh.noise <= 10) noise = sh.noise;
          else if (sh.noise && typeof sh.noise === "object" && !Array.isArray(sh.noise)) noise = 1;
          else throw bad("shot #" + i + " " + kind + ": noise must be a number (multiplier) or { amp, rot, freq, octaves }");
        }
        entry.own = ["reveal", "ken-burns", "orbit", "trace"].includes(kind) || sh.from !== undefined;
        const blend = sh.blend === undefined ? OWN_BLEND[kind] || "cut" : sh.blend;
        entry.blend = blend;
        entry.blendFn = ease(blend);
        const fitDef = kind === "zoom-in" || kind === "reveal" ? 0.7 : kind === "zoom-through" ? "cover" : kind === "orbit" ? 0.6 : 0.8;
        if (kind !== "trace") { entry.framing = framing(sh, i, fitDef); entry.to = sh.to === undefined ? ["stage"] : targetList(sh, "to", sh.to, i); }
        if (sh.from !== undefined) entry.from = targetList(sh, "from", sh.from, i);
        if (kind === "reveal" && !entry.from) throw bad("shot #" + i + " reveal needs `from`, the tight starting target (it pulls back to `to`, default the whole frame)");
        entry.rho = bnum(sh, "rho", kind === "tour" ? 0.9 : Math.SQRT2, 0.05, 10, i);
        entry.pathMode = sh.path === undefined ? "smooth" : sh.path;
        if (entry.pathMode !== "smooth" && entry.pathMode !== "linear") throw bad("shot #" + i + " " + kind + ": path must be \"smooth\" (van Wijk) or \"linear\"");
        entry.noise = noise > 0 ? Object.assign({}, HANDHELD, { amp: HANDHELD.amp * sc }, sh.noise && typeof sh.noise === "object" ? sh.noise : {}) : null;
        if (entry.noise) { entry.noise.mult = noise; }
        if (sh.noise && typeof sh.noise === "object") for (const [k, v] of Object.entries(sh.noise)) if (!["amp", "rot", "freq", "octaves"].includes(k) || !isNum(v) || v < 0) throw bad("shot #" + i + " " + kind + ": noise." + k + " is not a known non-negative number (amp, rot, freq, octaves)");
        let dur = sh.dur === undefined ? DUR[kind] : bnum(sh, "dur", 0, 0, 36000, i);
        if (kind === "tour") {
          if (sh.targets === undefined) throw bad("shot #" + i + " tour needs `targets`: the stops, in order");
          if (!Array.isArray(sh.targets) || !sh.targets.length || sh.targets.length > 64) throw bad("shot #" + i + " tour: targets must be a non-empty array of at most 64 stops");
          entry.stops = sh.targets.map((t) => targetList(sh, "targets", t, i));
          const n = entry.stops.length;
          const per = (k, def) => {
            const v = sh[k] === undefined ? def : sh[k];
            const arr = Array.isArray(v) ? v : new Array(n).fill(v);
            if (arr.length !== n) throw bad("shot #" + i + " tour: " + k + " has " + arr.length + " values for " + n + " stops");
            return arr;
          };
          const move = per("move", 0.9).map((m) => { if (!isNum(m) || m < 0 || m > 600) throw bad("shot #" + i + " tour: move must be seconds between 0 and 600"); return m; });
          const holdSpec = sh.hold === undefined && sh.dur !== undefined ? null : per("hold", "auto");
          let hold;
          if (holdSpec === null) {
            const each = (dur - move.reduce((a, b) => a + b, 0)) / n;
            if (!(each >= 0)) throw bad("shot #" + i + " tour: dur " + dur + " s leaves no time to hold: the moves alone take " + move.reduce((a, b) => a + b, 0).toFixed(2) + " s");
            hold = new Array(n).fill(each);
          } else hold = holdSpec.map((h, k) => {
            if (h === "auto") return holdFor(env.textLen ? env.textLen(entry.stops[k]) : 0);
            if (!isNum(h) || h < 0 || h > 600) throw bad("shot #" + i + " tour: hold must be \"auto\" or seconds between 0 and 600");
            return h;
          });
          entry.holdAuto = holdSpec ? holdSpec.map((h) => h === "auto") : hold.map(() => false);
          entry.move = move; entry.hold = hold;
          const total = move.reduce((a, b) => a + b, 0) + hold.reduce((a, b) => a + b, 0);
          if (sh.dur !== undefined && dur > total) entry.hold[n - 1] += dur - total;
          dur = Math.max(total, sh.dur === undefined ? 0 : dur);
          entry.starts = []; let acc = 0;
          for (let k = 0; k < n; k++) { entry.starts.push(acc); acc += move[k] + entry.hold[k]; }
        }
        if (kind === "earth-zoom" && sh.via !== undefined) entry.via = (Array.isArray(sh.via) ? sh.via : [sh.via]).map((v) => targetList(sh, "via", v, i));
        if (kind === "pan") {
          if (sh.by !== undefined) entry.by = pair(sh, "by", [0, 0], i, -1e6, 1e6);
          else if (sh.to === undefined) throw bad("shot #" + i + " pan needs `to` (a target) or `by` ([dx, dy] in stage px)");
          if (sh.zoom !== undefined) entry.zoom = bnum(sh, "zoom", 1, 0.01, 1000, i);
        }
        if (kind === "whip") {
          if (sh.by !== undefined) entry.by = pair(sh, "by", [0, 0], i, -1e6, 1e6);
          entry.blur = bnum(sh, "blur", 0.0148 * W, 0, 200, i);
        }
        if (kind === "trace") {
          if (sh.along === undefined) throw bad("shot #" + i + " trace needs `along`, the id of an SVG path or line element");
          entry.along = targetList(sh, "along", sh.along, i)[0];
          entry.zoom = bnum(sh, "zoom", 2, 0.01, 1000, i);
          entry.range = pair(sh, "range", [0, 1], i, 0, 1);
          entry.framing = framing(sh, i, 0.8);
        }
        if (kind === "orbit") {
          entry.yaw = pair(sh, "yaw", [-15, 15], i, -85, 85);
          entry.pitch = pair(sh, "pitch", [0, 0], i, -85, 85);
          entry.persp = bnum(sh, "perspective", 1.2 * Math.max(W, H), 100, 1e6, i);
        }
        if (kind === "ken-burns") {
          entry.kbZoom = pair(sh, "zoom", [1.1, 1.25], i, 0.2, 20);
          entry.drift = pair(sh, "drift", [0.03, 0.02], i, -1, 1);
        }
        entry.blendDur = Math.min(dur, bnum(sh, "blendDur", kind === "orbit" ? 0.8 : kind === "trace" ? 0.6 : 0.5, 0, 600, i));
        entry.at = at;                       // null: right after the previous main shot
        entry.dur = dur;
        plan.mains.push(entry); plan.shots.push(entry);
      });

      // timeline: main shots one after another; an explicit `at` before the previous end is an overlap
      let end = 0;
      for (const m of plan.mains) {
        if (m.at === null) m.at = end;
        if (m.at < end - 1e-6) {
          const prev = plan.mains.find((x) => Math.abs(x.at + x.dur - end) < 1e-9);
          throw new CamErr("E_CAMERA_OVERLAP", "shot #" + m.index + " (" + m.kind + ") starts at " + m.at + " s but shot #" + (prev ? prev.index : "?") + " (" + (prev ? prev.kind : "?") + ") runs until " + end.toFixed(3) + " s; shots on the camera must not overlap (shake, handheld and parallax may)");
        }
        end = m.at + m.dur;
      }
      plan.mains.sort((a, b) => a.at - b.at);
      // a feel with noise adds a handheld overlay while its shot runs
      for (const m of plan.mains) {
        if (m.noise) plan.overlays.push(Object.assign({}, m.noise, { kind: "handheld", index: m.index, at: m.at, dur: m.dur, shape: "sustain", ampMult: 0.5, seed: h32(seed0, m.index * 104729 + 3), dir: [0, 1],
          amp: m.noise.amp * m.noise.mult, rot: m.noise.rot * m.noise.mult, blendIn: Math.min(0.3, m.dur / 2), blendOut: Math.min(0.3, m.dur / 2) }));
      }
      plan.shots.sort((a, b) => a.at - b.at || a.index - b.index);
      plan.end = plan.mains.length ? end : 0;
      return plan;
    }

    // ---- framing: boxes (stage px) -> camera state ----
    function boxOf(ids, env, plan) {
      let x0 = Infinity, y0 = Infinity, x1 = -Infinity, y1 = -Infinity;
      for (const id of ids) {
        const r = id === "stage" ? { x: 0, y: 0, w: plan.SW, h: plan.SH } : env.rect(id);
        x0 = Math.min(x0, r.x); y0 = Math.min(y0, r.y); x1 = Math.max(x1, r.x + r.w); y1 = Math.max(y1, r.y + r.h);
      }
      return { x: x0, y: y0, w: x1 - x0, h: y1 - y0, cx: (x0 + x1) / 2, cy: (y0 + y1) / 2 };
    }
    function frameOf(plan, env, ids, f, forceZ) {
      const W = plan.W, H = plan.H;
      if (ids.length === 1 && ids[0] === "stage") {                  // the whole stage: the widest view that stays inside it
        const z = forceZ || Math.max(W / plan.SW, H / plan.SH);
        return { cx: plan.SW / 2, cy: plan.SH / 2, z, yaw: 0, pitch: 0, blur: 0, pivot: null, persp: 0, box: { x: 0, y: 0, w: plan.SW, h: plan.SH, cx: plan.SW / 2, cy: plan.SH / 2 } };
      }
      const b = boxOf(ids, env, plan);
      let z;
      if (forceZ) z = forceZ;
      else if (f.fit === "cover") z = Math.max(W / b.w, H / b.h);
      else if (f.pad !== null) z = Math.min(W / (b.w + 2 * f.pad), H / (b.h + 2 * f.pad));
      else z = Math.min((W * f.fit) / b.w, (H * f.fit) / b.h);
      z = clamp(z, 1e-3, f.maxZoom);
      if (!(z > 0)) throw new CamErr("E_CAMERA_UNKNOWN_TARGET", "target " + JSON.stringify(ids.join(",")) + " has no box to frame", ids[0]);
      return { cx: b.cx - ((f.anchor[0] - 0.5) * W + f.offset[0]) / z, cy: b.cy - ((f.anchor[1] - 0.5) * H + f.offset[1]) / z, z, yaw: 0, pitch: 0, blur: 0, pivot: null, persp: 0, box: b };
    }

    // log-space zoom: z is interpolated as exp(lerp(ln z)), and the centre by the fraction of the visible-width change,
    // which keeps a target's screen position fixed while zooming about it
    function mix(a, b, e) {
      if (e === 0) return Object.assign({}, a);
      if (e === 1) return Object.assign({}, b);
      const z = Math.exp(lerp(Math.log(a.z), Math.log(b.z), e));
      const ia = 1 / a.z, ib = 1 / b.z, u = Math.abs(ib - ia) > 1e-12 ? (1 / z - ia) / (ib - ia) : e;
      return { cx: lerp(a.cx, b.cx, u), cy: lerp(a.cy, b.cy, u), z, yaw: lerp(a.yaw, b.yaw, e), pitch: lerp(a.pitch, b.pitch, e), blur: lerp(a.blur, b.blur, e),
        pivot: b.pivot || a.pivot, persp: b.persp || a.persp };
    }
    function vwMix(plan, A, B, e, rho) {            // van Wijk path between two views, progress e over the path length
      const W = plan.W, d = Math.hypot(B.cx - A.cx, B.cy - A.cy), p = vanWijk(W / A.z, W / B.z, d, rho);
      if (e <= 0) return mix(A, B, 0);
      if (e === 1) return mix(A, B, 1);
      const { u, w } = p.at(e * p.S);
      const t = d > 1e-9 ? u / d : 0;
      return Object.assign(mix(A, B, e), { cx: A.cx + (B.cx - A.cx) * t, cy: A.cy + (B.cy - A.cy) * t, z: W / w });
    }

    function shotState(plan, sh, env, A, p, x) {
      const e = sh.easeFn(p);
      switch (sh.kind) {
        case "zoom-in": case "zoom-out": case "reveal": case "zoom-through": {
          const B = frameOf(plan, env, sh.to, sh.framing);
          return mix(A, B, e);
        }
        case "pan": {
          const B = sh.by ? Object.assign({}, A, { cx: A.cx + sh.by[0], cy: A.cy + sh.by[1], z: sh.zoom || A.z }) : frameOf(plan, env, sh.to, sh.framing, sh.zoom || A.z);
          return mix(A, B, e);
        }
        case "whip": {
          const B = sh.by ? Object.assign({}, A, { cx: A.cx + sh.by[0], cy: A.cy + sh.by[1] }) : frameOf(plan, env, sh.to, sh.framing);
          const st = mix(A, B, e);
          st.blur = sh.blur * Math.sin(Math.PI * clamp(p, 0, 1));
          return st;
        }
        case "earth-zoom": {
          const states = [A, ...(sh.via || []).map((v) => frameOf(plan, env, v, sh.framing)), frameOf(plan, env, sh.to, sh.framing)];
          if (sh.pathMode === "linear") { const q = e * (states.length - 1), i = clamp(Math.floor(q), 0, states.length - 2); return mix(states[i], states[i + 1], q - i); }
          const legs = [];
          for (let i = 0; i < states.length - 1; i++) legs.push(vanWijk(plan.W / states[i].z, plan.W / states[i + 1].z, Math.hypot(states[i + 1].cx - states[i].cx, states[i + 1].cy - states[i].cy), sh.rho));
          let total = 0; for (const l of legs) total += l.S;
          let D = e * total;
          for (let i = 0; i < legs.length; i++) {
            if (D <= legs[i].S || i === legs.length - 1) {
              const a = states[i], b = states[i + 1], d = Math.hypot(b.cx - a.cx, b.cy - a.cy);
              if (p >= 1 && i === legs.length - 1) return mix(b, b, 0);
              const { u, w } = legs[i].at(D), t = d > 1e-9 ? u / d : 0;
              return Object.assign(mix(a, b, 0), { cx: a.cx + (b.cx - a.cx) * t, cy: a.cy + (b.cy - a.cy) * t, z: plan.W / w });
            }
            D -= legs[i].S;
          }
          return A;
        }
        case "tour": {
          const n = sh.stops.length;
          let i = n - 1;
          for (let k = 0; k < n; k++) if (x < sh.starts[k] + sh.move[k] + sh.hold[k]) { i = k; break; }
          const stop = (k) => frameOf(plan, env, sh.stops[k], sh.framing);
          const local = x - sh.starts[i], B = stop(i);
          if (local >= sh.move[i]) return mix(B, B, 0);
          const from = i === 0 ? A : stop(i - 1), q = sh.move[i] > 0 ? sh.easeFn(clamp(local / sh.move[i], 0, 1)) : 1;
          return sh.pathMode === "linear" ? mix(from, B, q) : vwMix(plan, from, B, q, sh.rho);
        }
        case "trace": {
          const f = lerp(sh.range[0], sh.range[1], e), pt = env.pathPoint(sh.along, f);
          const z = sh.zoom;
          return { cx: pt.x - ((sh.framing.anchor[0] - 0.5) * plan.W + sh.framing.offset[0]) / z, cy: pt.y - ((sh.framing.anchor[1] - 0.5) * plan.H + sh.framing.offset[1]) / z, z, yaw: 0, pitch: 0, blur: 0, pivot: null, persp: 0 };
        }
        case "orbit": {
          const B = frameOf(plan, env, sh.to, sh.framing);
          return Object.assign(B, { yaw: lerp(sh.yaw[0], sh.yaw[1], e), pitch: lerp(sh.pitch[0], sh.pitch[1], e), pivot: { x: B.box.cx, y: B.box.cy }, persp: sh.persp });
        }
        case "ken-burns": {
          const base = frameOf(plan, env, sh.to, sh.framing), vw = plan.W / base.z, vh = plan.H / base.z;
          const zA = base.z * sh.kbZoom[0], zB = base.z * sh.kbZoom[1];
          const a = Object.assign({}, base, { z: zA, cx: base.cx - (sh.drift[0] * vw) / 2, cy: base.cy - (sh.drift[1] * vh) / 2 });
          const b = Object.assign({}, base, { z: zB, cx: base.cx + (sh.drift[0] * vw) / 2, cy: base.cy + (sh.drift[1] * vh) / 2 });
          return mix(a, b, e);
        }
        default: throw bad("unhandled shot " + sh.kind);
      }
    }
    function evalMain(plan, sh, env, prev, x) {
      const p = sh.dur > 0 ? clamp(x / sh.dur, 0, 1) : 1;
      let A = prev;
      if (sh.from) A = frameOf(plan, env, sh.from, sh.framing);
      const st = shotState(plan, sh, env, A, p, x);
      if (sh.own && sh.blend !== "cut" && x < sh.blendDur) return mix(prev, st, sh.blendFn(x / sh.blendDur));
      return st;
    }
    function mainState(plan, env, t) {
      let cur = plan.initial;
      for (const sh of plan.mains) {
        if (t < sh.at) break;
        cur = evalMain(plan, sh, env, cur, Math.min(t - sh.at, sh.dur));
        if (t < sh.at + sh.dur) break;
      }
      return cur;
    }
    // damping in frame time: a causal exponential average of the undamped states over the last 4 time constants, so a
    // frame still depends only on its own time (and the shots), never on the frames rendered before it
    function dampedState(plan, env, t) {
      const T = plan.damping;
      if (!(T > 0)) return mainState(plan, env, t);
      const N = 12, span = 4 * T;
      let wsum = 0, cx = 0, cy = 0, lz = 0, yaw = 0, pitch = 0, blur = 0, last = null;
      for (let i = 0; i < N; i++) {
        const tau = ((i + 0.5) / N) * span, w = Math.exp(-tau / T), s = mainState(plan, env, Math.max(0, t - tau));
        wsum += w; cx += w * s.cx; cy += w * s.cy; lz += w * Math.log(s.z); yaw += w * s.yaw; pitch += w * s.pitch; blur += w * s.blur; last = s;
      }
      const now = mainState(plan, env, t);
      return Object.assign({}, now, { cx: cx / wsum, cy: cy / wsum, z: Math.exp(lz / wsum), yaw: yaw / wsum, pitch: pitch / wsum, blur: blur / wsum, pivot: now.pivot || last.pivot });
    }
    function confineState(plan, t, st) {
      let on = plan.confine;
      for (const m of plan.mains) if (m.at <= t) on = m.confine;
      if (!on || st.yaw || st.pitch) return st;
      const W = plan.W, H = plan.H, z = Math.max(st.z, W / plan.SW, H / plan.SH);
      const hw = W / (2 * z), hh = H / (2 * z);
      return Object.assign({}, st, { z, cx: clamp(st.cx, hw, plan.SW - hw), cy: clamp(st.cy, hh, plan.SH - hh) });
    }
    function overlayAt(o, t) {
      const x = t - o.at;
      if (x < 0 || x > o.dur) return null;
      let g;
      if (o.shape === "decay") g = Math.pow(1 - x / o.dur, 2) * (o.blendIn > 0 ? smooth(x / o.blendIn) : 1);
      else if (o.shape === "kick") g = 1;
      else g = Math.min(o.blendIn > 0 ? smooth(x / o.blendIn) : 1, o.blendOut > 0 ? smooth((o.dur - x) / o.blendOut) : 1);
      const a = o.amp * g, nx = fbm(o.seed, x * o.freq, o.octaves, o.ampMult), ny = fbm(o.seed + 1, x * o.freq, o.octaves, o.ampMult), nr = fbm(o.seed + 2, x * o.freq, o.octaves, o.ampMult);
      let dx = a * nx, dy = a * ny;
      if (o.shape === "kick") {      // one hard push along dir (out in 12% of the time), then a slow return; a little noise on top
        const k = x / o.dur, kick = k < 0.12 ? smooth(k / 0.12) : 1 - smooth((k - 0.12) / 0.88);
        dx = o.dir[0] * o.amp * kick + 0.12 * a * nx; dy = o.dir[1] * o.amp * kick + 0.12 * a * ny;
        g = kick;
      }
      return { dx, dy, rot: o.rot * g * nr };
    }

    // ---- solve: the whole camera at time t (seconds) -> matrix + extras ----
    function solve(plan, env, t) {
      const W = plan.W, H = plan.H;
      let st = confineState(plan, t, dampedState(plan, env, t));
      for (const k of ["cx", "cy", "z"]) if (!isNum(st[k])) throw bad("the camera solved to a non-finite " + k + " at " + t + " s");
      let sx = 0, sy = 0, sr = 0;
      for (const o of plan.overlays) { const v = overlayAt(o, t); if (v) { sx += v.dx; sy += v.dy; sr += v.rot; } }
      let m = mul(T4(W / 2, H / 2), mul(S4(st.z), T4(-st.cx, -st.cy)));
      if (st.yaw || st.pitch) {
        const piv = st.pivot || { x: st.cx, y: st.cy }, px = st.z * (piv.x - st.cx) + W / 2, py = st.z * (piv.y - st.cy) + H / 2;
        m = mul(T4(px, py), mul(PERSP(st.persp || 1.2 * Math.max(W, H)), mul(RX(st.pitch), mul(RY(st.yaw), mul(T4(-px, -py), m)))));
      }
      if (sx || sy || sr) m = mul(T4(W / 2 + sx, H / 2 + sy), mul(RZ(sr), mul(T4(-W / 2, -H / 2), m)));
      let par = null;
      for (const p of plan.parallax) if (t >= p.at && t <= p.at + p.dur) par = { k: (par ? par.k : 0) + p.strength, dx: st.cx - W / 2, dy: st.cy - H / 2 };
      return { state: st, matrix: m, flat: !st.yaw && !st.pitch, blur: st.blur, shake: { dx: sx, dy: sy, rot: sr }, parallax: par };
    }
    // CSS transform for an element whose top-left sits at (bx, by) in the frame (transform-origin 0 0)
    function css(res, bx, by) {
      const m = mul(T4(-bx, -by), mul(res.matrix, T4(bx, by)));
      const f = (v) => String(+v.toPrecision(12));
      if (res.flat) return "matrix(" + [m[0], m[1], m[4], m[5], m[12], m[13]].map(f).join(",") + ")";
      return "matrix3d(" + m.map(f).join(",") + ")";
    }
    // ---- describe: the plan as plain data for `mosio inspect` (docs/CLI.md "Camera checks"): the main shots, the holds
    // (a tour stop, or the time a single-target shot rests on its target until the next shot) and the overlays. The
    // numbers are the ones the solver runs on, so the checks never re-derive a timeline of their own.
    function describe(plan, env) {
      const real = (a) => a.filter((x) => x !== "stage");
      const chars = (ids) => (env && env.textLen ? env.textLen(ids) : 0);
      const mains = plan.mains.map((m) => ({
        index: m.index, kind: m.kind, at: m.at, dur: m.dur, confine: m.confine !== false,
        fit: m.framing && isNum(m.framing.fit) ? m.framing.fit : null, offset: m.framing ? m.framing.offset.slice() : [0, 0],
        stops: m.stops ? m.stops.map((s, k) => ({ start: m.at + m.starts[k], move: m.move[k], hold: m.hold[k], ids: real(s) })) : null,
      }));
      const holds = [];
      plan.mains.forEach((m, i) => {
        const next = plan.mains[i + 1];
        if (m.kind === "tour") {
          m.stops.forEach((s, k) => { const ids = real(s), from = m.at + m.starts[k] + m.move[k]; if (ids.length) holds.push({ shot: m.index, kind: m.kind, stop: k, from, to: from + m.hold[k], ids, chars: chars(ids) }); });
        } else if (["zoom-in", "zoom-out", "reveal", "earth-zoom", "pan"].includes(m.kind)) {
          const ids = real(m.to || []);
          if (ids.length) holds.push({ shot: m.index, kind: m.kind, stop: null, from: m.at + m.dur, to: next ? next.at : null, ids, chars: chars(ids) });
        }
      });
      const fin = (d) => (Number.isFinite(d) ? d : null);
      return {
        w: plan.W, h: plan.H, sw: plan.SW, sh: plan.SH, end: plan.end, mains, holds,
        shakes: plan.overlays.filter((o) => o.kind === "shake").map((o) => ({ index: o.index, at: o.at, dur: o.dur })),
        parallax: plan.parallax.map((p) => ({ index: p.index, at: p.at, dur: fin(p.dur), strength: p.strength })),
        handheld: plan.overlays.filter((o) => o.kind === "handheld").map((o) => ({ index: o.index, at: o.at, dur: fin(o.dur) })),
      };
    }
    return { CamErr, build, solve, css, ease, vanWijk, holdFor, fbm, vnoise, overlayAt, mainState, dampedState, confineState, frameOf, mix, h32, describe };
  })();

  // ---- camera: page glue. One `application/mosio-camera` block per scene; <body> is the stage root. ----
  let camera = null;
  const camErrs = new Set();
  const camFail = (e) => {
    const code = e instanceof CAM.CamErr ? e.code : "E_CAMERA_BAD_SHOT", detail = e instanceof CAM.CamErr ? e.message : "camera: " + String(e && e.message || e);
    if (!camErrs.has(code + detail)) { camErrs.add(code + detail); failures.push({ code, detail, id: e && e.id || null }); }
  };
  const camEl = (id) => document.querySelector('[data-mosio-id="' + String(id).replace(/["\\]/g, "\\$&") + '"]');
  let camRects = new Map();
  const camEnv = {
    has: (id) => !!camEl(id),
    textLen(ids) {
      let n = 0;
      for (const id of ids) {
        const el = camEl(id);
        if (!el) continue;
        const w = document.createTreeWalker(el, NodeFilter.SHOW_TEXT);
        let s = "", node;
        while ((node = w.nextNode())) { if (node.parentElement && node.parentElement.closest("script,style,template,noscript")) continue; s += node.nodeValue; }
        n += Array.from(s.replace(/\s+/g, " ").trim()).length;
      }
      return n;
    },
    rect(id) {
      let r = camRects.get(id);
      if (!r) {
        const el = camEl(id), b = el && el.getBoundingClientRect();
        if (!b || !(b.width > 0 && b.height > 0)) throw new CAM.CamErr("E_CAMERA_UNKNOWN_TARGET", "camera target " + JSON.stringify(id) + (el ? " has no box (display: none or zero size)" : " is not in the scene"), id);
        r = { x: b.left, y: b.top, w: b.width, h: b.height }; camRects.set(id, r);
      }
      return r;
    },
    pathPoint(id, f) {
      const el = camEl(id);
      if (!el || typeof el.getTotalLength !== "function") throw new CAM.CamErr("E_CAMERA_BAD_SHOT", "trace: " + JSON.stringify(id) + " is not an SVG path or line element", id);
      const pt = el.getPointAtLength(f * el.getTotalLength()), m = el.getScreenCTM();
      return m ? { x: m.a * pt.x + m.c * pt.y + m.e, y: m.b * pt.x + m.d * pt.y + m.f } : { x: pt.x, y: pt.y };
    },
  };
  let camDepth = [];
  function cameraInit() {
    const nodes = document.querySelectorAll('script[type="application/mosio-camera"]');
    if (!nodes.length) return;
    try {
      if (nodes.length > 1) throw new CAM.CamErr("E_CAMERA_BAD_SHOT", "a scene has one camera block, found " + nodes.length);
      camera = CAM.build(nodes[0].textContent, { W: window.innerWidth, H: window.innerHeight, seed: cfg.seed, env: camEnv });
      camDepth = Array.from(document.querySelectorAll("[data-mosio-depth]")).map((el) => ({ el, d: +el.getAttribute("data-mosio-depth") || 0, on: false }));
      document.documentElement.style.overflow = "hidden";
      document.body.style.transformOrigin = "0 0";
    } catch (e) { camera = null; camFail(e); }
  }
  let camOff = false;           // the Studio's camera view films the stage without the camera (preview only)
  function cameraApply(sec) {
    if (!camera) return;
    const body = document.body;
    try {
      camRects = new Map();
      body.style.transform = "none"; body.style.filter = "";
      if (camOff) { for (const o of camDepth) if (o.on) { o.el.style.translate = ""; o.on = false; } return; }
      const b = body.getBoundingClientRect();
      const res = CAM.solve(camera, camEnv, sec);
      body.style.transform = CAM.css(res, b.left, b.top);
      body.style.filter = res.blur > 0.3 ? "blur(" + res.blur.toFixed(3) + "px)" : "";
      for (const o of camDepth) {
        if (res.parallax && o.d) { o.el.style.translate = (res.parallax.dx * o.d * res.parallax.k).toFixed(3) + "px " + (res.parallax.dy * o.d * res.parallax.k).toFixed(3) + "px"; o.on = true; }
        else if (o.on) { o.el.style.translate = ""; o.on = false; }
      }
    } catch (e) { body.style.transform = ""; camFail(e); }
  }

  // The camera and the text in the stage's own coordinates at frame time `sec`, for the inspect checks. Measures with the
  // camera transform off (as cameraApply does) and puts it back, so the frame is untouched.
  function cameraSample(sec) {
    const body = document.body, keep = body.style.transform;
    try {
      body.style.transform = "none";
      const res = CAM.solve(camera, camEnv, sec), st = res.state, texts = [];
      const rg = document.createRange();
      for (const el of document.querySelectorAll("[data-mosio-id]")) {
        if (el.closest("script,style,template,noscript")) continue;
        let x0 = Infinity, y0 = Infinity, x1 = -Infinity, y1 = -Infinity, n = 0;
        for (const c of el.childNodes) {
          if (c.nodeType !== 3 || !c.nodeValue.trim()) continue;
          rg.selectNodeContents(c);
          const b = rg.getBoundingClientRect();
          if (!(b.width > 0 && b.height > 0)) continue;
          x0 = Math.min(x0, b.left); y0 = Math.min(y0, b.top); x1 = Math.max(x1, b.right); y1 = Math.max(y1, b.bottom);
          n += Array.from(c.nodeValue.replace(/\s+/g, " ").trim()).length;
        }
        if (!n) continue;
        let op = 1;
        for (let e = el; e && e.nodeType === 1; e = e.parentElement) { const cs = getComputedStyle(e); if (cs.display === "none" || cs.visibility === "hidden") { op = 0; break; } op *= +cs.opacity; }
        const dep = el.closest("[data-mosio-depth]"), inside = [];
        for (let e = el; e; e = e.parentElement) { const id = e.getAttribute && e.getAttribute("data-mosio-id"); if (id) inside.push(id); }
        texts.push({ id: el.getAttribute("data-mosio-id"), inside, r: [x0, y0, x1 - x0, y1 - y0], chars: n, fs: parseFloat(getComputedStyle(el).fontSize) || 0, op, depth: dep ? +dep.getAttribute("data-mosio-depth") || 0 : 0 });
      }
      const layers = [];
      if (res.parallax) for (const o of camDepth) { const b = o.el.getBoundingClientRect(); if (o.d && b.width > 0 && b.height > 0) layers.push({ r: [b.left, b.top, b.width, b.height], depth: o.d }); }
      return { t: sec, z: st.z, cx: st.cx, cy: st.cy, yaw: st.yaw || 0, pitch: st.pitch || 0, sx: res.shake.dx, sy: res.shake.dy, rot: res.shake.rot,
        par: res.parallax ? { k: res.parallax.k, dx: res.parallax.dx, dy: res.parallax.dy } : null, texts, layers };
    } finally { body.style.transform = keep; }
  }

  window.__mosio = {
    get fps() { return fps; }, get frame() { return frame; }, get time() { return vt / 1000; }, get seed() { return cfg.seed >>> 0; },
    // the project's params this scene reads (mosio.json `params`, limited by `scenes[].reads.params`); read-only
    get params() { return params; },
    // typed failure from an adapter: the current frame fails with `code` (stable E_* code) instead of rendering
    fail(code, detail, id) { failures.push({ code: /^E_[A-Z0-9_]+$/.test(String(code)) ? String(code) : "E_ADAPTER", detail: String(detail || ""), id: id || null }); },
    random,
    spring,
    timeline(tl) { if (tl && typeof tl.totalTime === "function") { tl.pause(); roleEase(tl); timelines.push(tl); seekTl(tl, vt / 1000); } return tl; },
    onSeek(fn) { if (typeof fn === "function") { seekFns.push(fn); try { fn(vt / 1000, frame); } catch (e) { errors.push(String(e && e.stack || e)); } } },
    at,
    _camera: CAM,
    // for `mosio inspect`: the camera plan as data, and the camera and the measured text at one frame time (null without a camera)
    _cameraPlan() { return camera ? CAM.describe(camera, camEnv) : null; },
    _cameraSample(sec) { return camera ? cameraSample(sec) : null; },
    // preview only (the Studio's camera view): the scene's plan and how it measures targets, and filming without it
    get _cameraRig() { return camera ? { plan: camera, env: camEnv } : null; },
    _cameraBypass(on) { camOff = !!on; cameraApply(vt / 1000); },
    // Motion blur: every captured frame becomes the average of `samples` instants spread over the `shutter` share of
    // the frame before it (0.5 = a 180-degree film shutter), so fast moves smear like a camera sees them. `ranges`
    // (scene seconds, [[from, to], ...]) limits it to the fast parts; a still frame costs the same with or without.
    // Called once by the scene script; the driver reads it after load.
    motionBlur(o) {
      const v = Object.assign({ samples: 8, shutter: 0.5, ranges: null }, o || {});
      if (!Number.isInteger(v.samples) || v.samples < 2 || v.samples > 32) throw new TypeError("E_MOTION_BLUR: samples must be a whole number from 2 to 32");
      if (!(typeof v.shutter === "number" && v.shutter > 0 && v.shutter <= 1)) throw new TypeError("E_MOTION_BLUR: shutter must be a number in (0, 1]");
      if (v.ranges != null && !(Array.isArray(v.ranges) && v.ranges.every((r) => Array.isArray(r) && r.length === 2 && r.every(Number.isFinite) && r[0] <= r[1])))
        throw new TypeError("E_MOTION_BLUR: ranges must be [[from, to], ...] in seconds");
      blurCfg = { samples: v.samples, shutter: v.shutter, ranges: v.ranges };
      return blurCfg;
    },
    _blur() { return blurCfg; },
    // The shutter of frame f (screenshots in the driver):
    // null when f is not blurred, else the sub-frame positions before f, earliest first (f itself is the last sample).
    // A path takes subs[0] and f first and keeps f alone when both images are identical; otherwise the frame is the
    // mean of all samples (integer sum, rounded half up).
    _blurPlan(f) {
      if (!blurCfg) return null;
      const t = f / fps, n = blurCfg.samples, sh = blurCfg.shutter;
      if (blurCfg.ranges && !blurCfg.ranges.some((r) => t >= r[0] && t <= r[1])) return null;
      const subs = [];
      for (let k = n - 1; k >= 1; k--) subs.push(Math.max(0, f - (sh * k) / n));
      return { samples: n, shutter: sh, subs };
    },
    delayFrame(label) { const l = String(label || "handle-" + handles.size); handles.set(l, true); return { done() { handles.delete(l); } }; },

    // ---- called by the Rust driver ----
    _timePoints() {
      const out = [];
      for (const [label, d] of points) { const o = timing[label]; const ov = typeof o === "number" && Number.isFinite(o); out.push({ label, default: d, value: ov ? o : d, overridden: ov }); }
      return { points: out, unknown: Object.keys(timing).filter((l) => !points.has(l)).sort(), late: late.slice() };
    },
    async _ready() {
      const r = await barrier(0, async () => {
        if (document.readyState !== "complete") await new Promise((res) => window.addEventListener("load", res, { once: true }));
        applyRenders(0);
        // load every declared @font-face now: faces used only by canvas text are otherwise fetched lazily on the
        // first draw, which then uses a fallback font (observed on the W3 chart scene, frame 0)
        await Promise.all(Array.from(document.fonts).map((f) => f.load().catch(() => null)));
        while (handles.size) await new Promise((res) => realSetTimeout(res, 5));
        runTimersUntil(0); flushRAF(); runTimersUntil(0);   // let load-time code settle at t = 0
        for (const a of document.getAnimations()) births.set(a, 0);
        ready = true;
        cameraInit(); cameraApply(0);
      });
      return result(r);
    },
    // opts: `true` (legacy) = replay, or { replay?: boolean, live?: boolean }. `live` = non-blocking video follow for
    // interactive playback (see seekVideosLive); it is ignored when `replay` is set. Any other value is the exact path.
    async _seek(f, opts) {
      const o = opts && typeof opts === "object" ? opts : { replay: opts === true };
      const replay = o.replay === true, live = o.live === true && !replay;
      // async work started earlier (delayFrame) must finish before time is applied, or a draw can run without it
      for (let waited = 0; handles.size && waited < cfg.timeoutMs; waited += 5) await new Promise((res) => realSetTimeout(res, 5));
      // a motion-blur sub-frame has a fractional f: time follows it exactly, frame-indexed content (renders, onSeek's
      // frame argument) stays on the whole frame it belongs to
      frame = Math.floor(f);
      if (!live) { lastLive = null; pauseVideos(); } // exact and replay frames never leave a video playing
      const t = (f * 1000) / fps;
      lastVt = vt;
      runTimersUntil(t);
      flushRAF();
      for (const tl of timelines) seekTl(tl, t / 1000);
      applyClips(t);
      applyRenders(frame);
      applyAnimations(t);
      for (const fn of seekFns) { try { fn(t / 1000, frame); } catch (e) { errors.push(String(e && e.stack || e)); } }
      cameraApply(t / 1000);
      const r = await barrier(t, undefined, replay, live);
      return result(r);
    },
    // Make the next BeginFrame run a full frame of the page (style to compositor) even when nothing changed.
    _pump() { realRAF(() => {}); },
    // Offer the current picture of every video on this frame to the compositor (see `awaited`) and make the next
    // BeginFrame a full one. Returns the videos whose sought picture is not there to be offered yet.
    _handover() {
      const on = videosOn();
      for (const v of on) rVFC.call(v, () => {});
      realRAF(() => {});
      return on.filter((v) => awaited.has(v)).map((v) => v.getAttribute("src") || v.currentSrc);
    },
    // Give the `i`th of this frame's `unknown` videos a new picture, by a seek next to the sought time; `null` seeks
    // them all back to it and counts them as known. The page sees these seeks (`seeked` handlers run), so whatever it
    // starts in reply is waited for like the frame's own work.
    async _repaint(i) {
      const away = (v) => Math.abs(v.currentTime - sought.get(v)) > 5e-4;
      return result(await barrier(vt, undefined, false, false, async () => {
        if (i !== null) {
          const v = unknown[i], t = sought.get(v);
          return seekTo(v, away(v) ? t : t > 2e-3 ? t - 1e-3 : t + 1e-3);
        }
        for (const v of unknown) known.set(v, v.currentSrc);
        await Promise.all(unknown.filter(away).map((v) => seekTo(v, sought.get(v))));
      }));
    },
    // Frames before `start` at which a GSAP tween starts (each start's floor and ceil frame). A page that skips the
    // replay seeks these in order before `start`: GSAP records per-tween state when a tween first renders (SVG
    // transform-origin offsets, from-values), and that state depends on the frame it first rendered at. Every frame
    // here is one a sequential render also visits, so the tweens initialise at the same frames as a render from 0.
    // Frame 0 counts too: a timeline of nothing but sets at 0 has a duration of 0, so a seek past it is a GSAP no-op
    // and the sets show only once frame 0 was rendered (fixtures/gsap-frame0 `sets`).
    _warmFrames(start) {
      const out = new Set();
      const walk = (tl, off, scale) => {
        if (typeof tl.getChildren !== "function") return;
        for (const c of tl.getChildren(false, true, true)) {
          const s = off + c.startTime() / (scale || 1);
          if (typeof c.getChildren === "function") walk(c, s, c.timeScale());
          else for (const f of [Math.floor(s * fps), Math.ceil(s * fps)]) if (f >= 0 && f < start) out.add(f);
        }
      };
      for (const tl of timelines) walk(tl, 0, 1);
      return Array.from(out).sort((a, b) => a - b);
    },
  };
})();
