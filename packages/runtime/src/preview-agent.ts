/**
 * Preview agent: a tiny script injected into every live composition document, after the Core page runtime
 * (crates/mosio/src/runtime.js, unchanged). It is the ONLY bridge between untrusted composition code and the
 * host Player. Handshake: the agent posts {mosio:"preview-hello", nonce} to its parent; the host checks
 * `event.source === iframe.contentWindow` and the nonce, then transfers a dedicated MessagePort. All later
 * traffic uses that port. The host treats every reply as untrusted data (validated, clamped).
 *
 * Ops: ready → __mosio._ready(); seek(frame[, live]) → __mosio._seek(frame[, {live:true}]) (identical seek semantics to the renderer);
 * pick(x, y) → element under a composition-pixel point; boxes → all [data-mosio-id] rects;
 * pick3d(x, y) / inspect3d → mosio-three's `window.__mosio3d.pick` / `.inspect` (null / [] without a 3D stage).
 * camera({until, step}) → the scene camera's shots, stops, the frame centre/zoom sampled over [0, until] s and the boxes of the
 * [data-mosio-id] elements it can aim at (null without a camera); cameraBypass({on}) → film the stage without the camera (the Studio's camera view; preview only).
 * inspect({unidentified?}) → the Core element measurer (crates/mosio/src/inspect/inspector.js, the same source `mosio inspect` runs) at the
 * current frame: `{width, height, elements[, unidentified]}` (seek first); declared → `__mosio._timePoints()` (the time points the scene
 * declared, for times.list); capture → the current frame as a PNG data URL by drawing the DOM through an SVG foreignObject
 * (`{unsupported}` when the scene has canvas/video/WebGL, which this cannot draw);
 * elementAt({x, y} | {x, y, width, height}) → the `data-mosio-id` under a composition-pixel point (a box: its centre) at the current frame
 * `{element_id, label, rect}`; thumbnail({width?, shape?}) → the current frame as a small PNG data URL (default 480 px wide, at most 1280) with
 * the note region drawn on it (approximate: cross-origin images and WebGL may be missing; `{unsupported}` as for capture).
 * The 3D replies come from composition-realm code like everything else: the host validates and clamps them.
 */
export const PREVIEW_AGENT_VERSION = 1;

function agentMain(NONCE: string, INSPECTOR_JS: string, UNIDENTIFIED_JS: string) {
  const parentWin = window.parent;
  let port: MessagePort | null = null;
  const early: unknown[] = [];
  const send = (m: unknown) => (port ? port.postMessage(m) : early.push(m));
  addEventListener("error", (e) => send({ event: "error", message: String(e.message), source: String(e.filename || ""), line: e.lineno | 0 }));
  addEventListener("unhandledrejection", (e) => send({ event: "error", message: String((e.reason && e.reason.message) || e.reason) }));
  // a <script> or stylesheet that does not load (404, refused MIME type, content-policy block) fires `error` on the element
  // only, which does not bubble to the listener above: caught in the capture phase and forwarded with its URL (the page
  // runtime also fails the scene's ready and every seek with E_SCRIPT_LOAD / E_STYLESHEET_LOAD naming it)
  addEventListener(
    "error",
    (e) => {
      const el = e.target as (Element & { src?: string; href?: string }) | null;
      if (!el || (el as unknown) === window || el.nodeType !== 1 || (el.tagName !== "SCRIPT" && el.tagName !== "LINK")) return;
      const rel = String(el.getAttribute("rel") || "").toLowerCase().split(/\s+/);
      const kind = el.tagName === "SCRIPT" || rel.includes("modulepreload") ? "script" : rel.includes("stylesheet") ? "stylesheet" : "";
      if (!kind) return;
      const url = el.src || el.href || "";
      send({ event: "error", message: `failed to load ${kind} ${url || "(inline module: one of its imports)"}`, source: url, line: 0 });
    },
    true,
  );
  // ---- a browser without WebGL (GPU off or blocklisted; Chrome no longer falls back to software GL) ----
  // A scene that creates its renderer at the top of its script (`new THREE.WebGLRenderer()`) throws there, before it
  // builds its timeline: the whole scene stops and every title sits in its starting state on top of the others. Preview
  // only (the renderer always has WebGL, and a render without it must still fail): when no canvas can get a WebGL
  // context at all, a scene's request gets a context that accepts every call and draws nothing, so the rest of the
  // script (its timeline, its text) runs; the canvas says that the 3D is not shown, and the Studio is told once
  // (W_WEBGL_UNAVAILABLE). Real contexts are released when the document goes away, so a dropped scene never holds one
  // of the browser's few live WebGL contexts while the browser collects it.
  {
    const proto = HTMLCanvasElement.prototype;
    const realGetContext = proto.getContext;
    const live: WebGLRenderingContext[] = [];
    const stubs = new WeakMap<HTMLCanvasElement, object>();
    const other = new WeakSet<HTMLCanvasElement>(); // canvases that hold a 2D or bitmap context

    let works: boolean | null = null;
    const available = (kind: string) => {
      if (works !== null) return works;
      const probe = realGetContext.call(document.createElement("canvas"), kind) as WebGLRenderingContext | null;
      probe?.getExtension("WEBGL_lose_context")?.loseContext();
      return (works = !!probe);
    };
    const paint = (canvas: HTMLCanvasElement) => {
      const g = realGetContext.call(canvas, "2d") as CanvasRenderingContext2D | null;
      if (!g) return;
      const w = canvas.width, h = canvas.height, s = Math.max(10, Math.min(w / 16, h / 8));
      g.clearRect(0, 0, w, h);
      g.save();
      g.strokeStyle = g.fillStyle = "rgba(128,128,128,0.75)";
      g.lineWidth = Math.max(1, s / 14);
      g.setLineDash([s / 2, s / 3]);
      g.strokeRect(g.lineWidth, g.lineWidth, w - 2 * g.lineWidth, h - 2 * g.lineWidth);
      g.textAlign = "center";
      g.textBaseline = "middle";
      g.font = `600 ${s}px system-ui, sans-serif`;
      g.fillText("3D preview unavailable", w / 2, h / 2 - s * 0.7, w * 0.9);
      g.font = `400 ${s * 0.7}px system-ui, sans-serif`;
      g.fillText("WebGL is off in this browser. The render shows it.", w / 2, h / 2 + s * 0.6, w * 0.9);
      g.restore();
    };
    const stub = (canvas: HTMLCanvasElement, kind: string) => {
      const C = ((kind === "webgl2" ? (window as { WebGL2RenderingContext?: unknown }).WebGL2RenderingContext : (window as { WebGLRenderingContext?: unknown }).WebGLRenderingContext) ?? null) as
        | ({ prototype: object } & Record<string, unknown>)
        | null;
      const K = (name: string) => (C ? (C[name] as number) : NaN);
      const gl: Record<string, unknown> = Object.create(C ? C.prototype : Object.prototype);
      const box = () => new Int32Array([0, 0, canvas.width, canvas.height]);
      const param = (p: number): unknown => {
        if (p === K("VERSION")) return kind === "webgl2" ? "WebGL 2.0" : "WebGL 1.0";
        if (p === K("SHADING_LANGUAGE_VERSION")) return kind === "webgl2" ? "WebGL GLSL ES 3.00" : "WebGL GLSL ES 1.0";
        if (p === K("VENDOR") || p === K("RENDERER")) return "Mosio preview (WebGL unavailable)";
        if (p === K("VIEWPORT") || p === K("SCISSOR_BOX")) return box();
        if (p === K("MAX_VIEWPORT_DIMS")) return new Int32Array([4096, 4096]);
        if (p === K("ALIASED_LINE_WIDTH_RANGE") || p === K("ALIASED_POINT_SIZE_RANGE")) return new Float32Array([1, 1]);
        if (p === K("COLOR_CLEAR_VALUE") || p === K("BLEND_COLOR")) return new Float32Array(4);
        if (p === K("COLOR_WRITEMASK")) return [true, true, true, true];
        const name = C ? Object.keys(C).find((k) => C[k] === p && /^[A-Z]/.test(k)) : undefined;
        if (name && /^MAX_.*(TEXTURE_SIZE|RENDERBUFFER_SIZE)$/.test(name)) return 4096;
        if (name && /^MAX_.*(UNIFORM_VECTORS|UNIFORM_COMPONENTS)$/.test(name)) return 1024;
        if (name && /^MAX_/.test(name)) return 16;
        if (name && /_BINDING$/.test(name)) return null;
        return 0;
      };
      const fns: Record<string, (...a: unknown[]) => unknown> = {
        isContextLost: () => false,
        getError: () => 0,
        getContextAttributes: () => ({ alpha: true, antialias: false, depth: true, stencil: false, premultipliedAlpha: true, preserveDrawingBuffer: false, powerPreference: "default", failIfMajorPerformanceCaveat: false, desynchronized: false }),
        getSupportedExtensions: () => [],
        getExtension: () => null,
        getParameter: (p) => param(p as number),
        getShaderPrecisionFormat: () => ({ rangeMin: 127, rangeMax: 127, precision: 23 }),
        getShaderParameter: (_s, p) => (p === K("SHADER_TYPE") ? K("VERTEX_SHADER") : p !== K("DELETE_STATUS")),
        getProgramParameter: (_p, p) => (/ACTIVE|ATTACHED|TRANSFORM_FEEDBACK_VARYINGS/.test(C ? Object.keys(C).find((k) => C[k] === p) ?? "" : "") ? 0 : p !== K("DELETE_STATUS")),
        getShaderInfoLog: () => "",
        getProgramInfoLog: () => "",
        getShaderSource: () => "",
        getAttribLocation: () => -1,
        getUniformLocation: () => null,
        getUniformBlockIndex: () => 0xffffffff,
        getActiveUniform: () => null,
        getActiveAttrib: () => null,
        checkFramebufferStatus: () => K("FRAMEBUFFER_COMPLETE"),
        clientWaitSync: () => K("ALREADY_SIGNALED"),
        getSyncParameter: () => K("SIGNALED"),
        getInternalformatParameter: () => new Int32Array([4]),
        clear: () => paint(canvas),
      };
      const names = new Set<string>();
      for (let o: object | null = C ? C.prototype : null; o && o !== Object.prototype; o = Object.getPrototypeOf(o)) Object.getOwnPropertyNames(o).forEach((n) => names.add(n));
      for (const n of names) {
        if (n === "constructor" || /^[A-Z0-9_]+$/.test(n)) continue;
        const d = Object.getOwnPropertyDescriptor(C!.prototype, n) ?? Object.getOwnPropertyDescriptor(Object.getPrototypeOf(C!.prototype), n);
        if (d && d.get) continue;
        gl[n] = fns[n] ?? (/^create|^fenceSync$/.test(n) ? () => ({}) : /^is/.test(n) ? () => true : () => undefined);
      }
      for (const [n, f] of Object.entries(fns)) gl[n] = f;
      Object.defineProperties(gl, {
        canvas: { get: () => canvas },
        drawingBufferWidth: { get: () => canvas.width },
        drawingBufferHeight: { get: () => canvas.height },
        drawingBufferColorSpace: { value: "srgb", writable: true },
        unpackColorSpace: { value: "srgb", writable: true },
      });
      paint(canvas);
      // a new width or height clears the canvas (three.js setSize); a style change repaints too, harmlessly
      new MutationObserver(() => paint(canvas)).observe(canvas, { attributes: true });
      return gl;
    };
    let told = false;
    proto.getContext = function (this: HTMLCanvasElement, kind: string, ...rest: unknown[]) {
      const ctx = (realGetContext as (this: HTMLCanvasElement, k: string, ...a: unknown[]) => unknown).call(this, kind, ...rest);
      if (!/^(webgl2?|experimental-webgl)$/.test(String(kind))) return (ctx && !stubs.has(this) && other.add(this), ctx);
      if (ctx) return (live.push(ctx as WebGLRenderingContext), ctx);
      const had = stubs.get(this);
      if (had) return had;
      // null for another reason (this canvas already holds a 2D context): the scene gets what the browser said
      if (other.has(this) || available(String(kind))) return ctx;
      const gl = stub(this, String(kind));
      stubs.set(this, gl);
      if (!told) {
        told = true;
        send({ event: "notice", code: "W_WEBGL_UNAVAILABLE", message: "WebGL is off in this browser (no GPU, or the GPU is blocked): 3D is not drawn in the preview; the rest of the scene runs and the render draws the 3D" });
      }
      return gl;
    } as typeof proto.getContext;
    addEventListener("pagehide", () => live.splice(0).forEach((g) => g.getExtension("WEBGL_lose_context")?.loseContext()));
  }
  const rectOf = (el: Element) => {
    const r = el.getBoundingClientRect();
    return { x: r.left + scrollX, y: r.top + scrollY, width: r.width, height: r.height };
  };
  const cssPath = (el: Element) => {
    const parts: string[] = [];
    for (let e: Element | null = el; e && e.nodeType === 1 && parts.length < 6; e = e.parentElement) {
      if (e.id) {
        parts.unshift("#" + CSS.escape(e.id));
        break;
      }
      const tag = e.tagName.toLowerCase();
      const parent: Element | null = e.parentElement;
      const sib = parent ? Array.from(parent.children).filter((c) => c.tagName === e!.tagName) : [];
      parts.unshift(sib.length > 1 ? `${tag}:nth-of-type(${sib.indexOf(e) + 1})` : tag);
    }
    return parts.join(" > ");
  };
  const visible = (el: Element, r: { width: number; height: number }) => {
    const cs = getComputedStyle(el);
    return r.width > 0 && r.height > 0 && cs.visibility !== "hidden" && cs.display !== "none" && Number(cs.opacity) > 0;
  };
  const OPAQUE = new Set(["canvas", "video", "iframe", "object", "embed", "img"]);
  function pick(x: number, y: number) {
    const hit = document.elementFromPoint(x, y);
    if (!hit) return { element_id: null, tag: null, rect: null, opaque_media: false, text: "", selector: null };
    const idEl = hit.closest("[data-mosio-id]");
    const target = idEl || hit;
    const tag = hit.tagName.toLowerCase();
    return {
      element_id: idEl ? idEl.getAttribute("data-mosio-id") : null,
      tag,
      rect: rectOf(target),
      opaque_media: OPAQUE.has(tag) && !hit.hasAttribute("data-mosio-id"),
      text: (target.textContent || "").trim().replace(/\s+/g, " ").slice(0, 200),
      selector: cssPath(target),
    };
  }
  function boxes() {
    return Array.from(document.querySelectorAll("[data-mosio-id]")).map((el) => {
      const r = rectOf(el);
      return { id: el.getAttribute("data-mosio-id"), rect: r, visible: visible(el, r), text: (el.textContent || "").trim().slice(0, 120) };
    });
  }
  const M = () => (window as unknown as { __mosio?: { _ready(): Promise<unknown>; _seek(f: number, o?: { live?: boolean }): Promise<unknown> } }).__mosio;
  type Cam = { solve(p: unknown, e: unknown, t: number): { state: { cx: number; cy: number; z: number } } };
  type Rig = { plan: Record<string, unknown> & { W: number; H: number; SW: number; SH: number; end: number; shots: Record<string, unknown>[] }; env: { rect(id: string): { x: number; y: number; w: number; h: number } } };
  const C = () => window as unknown as { __mosio?: { _camera?: Cam; _cameraRig?: Rig | null; _cameraBypass?(on: boolean): void } };
  /** the camera rig, measured on the unfilmed stage (the transform is put back after) */
  function camera(until: number, step: number) {
    const m = C().__mosio, rig = m && m._cameraRig, CAM = m && m._camera;
    if (!rig || !CAM) return null;
    const { plan, env } = rig;
    const body = document.body, keep = body.style.transform;
    body.style.transform = "none";
    try {
      const boxOf = (ids: unknown) => {
        if (!Array.isArray(ids) || !ids.length) return null;
        let x0 = Infinity, y0 = Infinity, x1 = -Infinity, y1 = -Infinity;
        for (const id of ids) {
          const r = id === "stage" ? { x: 0, y: 0, w: plan.SW, h: plan.SH } : env.rect(String(id));
          x0 = Math.min(x0, r.x); y0 = Math.min(y0, r.y); x1 = Math.max(x1, r.x + r.w); y1 = Math.max(y1, r.y + r.h);
        }
        return { ids: ids.map(String), box: { x: x0, y: y0, w: x1 - x0, h: y1 - y0 } };
      };
      let error: { code: string; message: string } | null = null;
      const shots = plan.shots.map((sh) => {
        const stops: unknown[] = [];
        try {
          if (Array.isArray(sh.stops)) {
            const starts = sh.starts as number[], move = sh.move as number[], hold = sh.hold as number[], auto = sh.holdAuto as boolean[];
            sh.stops.forEach((ids, k) => { const b = boxOf(ids); if (b) stops.push(Object.assign(b, { start: starts[k], move: move[k], hold: hold[k], holdAuto: auto[k] })); });
          } else for (const k of ["from", "via", "to"]) {
            const v = sh[k];
            if (k === "via" && Array.isArray(v)) v.forEach((ids) => { const b = boxOf(ids); if (b) stops.push(b); });
            else { const b = boxOf(v); if (b) stops.push(b); }
          }
        } catch (e) { error = error || { code: String((e as { code?: string }).code || "E_CAMERA_BAD_SHOT"), message: String((e as Error).message || e) }; }
        return { index: sh.index, kind: sh.kind, at: sh.at, dur: Number.isFinite(sh.dur as number) ? sh.dur : 0, stops };
      });
      const path: { t: number; cx: number; cy: number; z: number }[] = [];
      const span = Math.max(plan.end, until > 0 ? until : 0);
      const dt = Math.max(step > 0 ? step : 1 / 30, span / 2000);
      try {
        for (let t = 0; t <= span + 1e-9; t += dt) { const st = CAM.solve(plan, env, t).state; path.push({ t, cx: st.cx, cy: st.cy, z: st.z }); }
      } catch (e) { error = error || { code: String((e as { code?: string }).code || "E_CAMERA_BAD_SHOT"), message: String((e as Error).message || e) }; }
      // what a stop can be aimed at: every element with a data-mosio-id, on the unfilmed stage
      const elements = Array.from(document.querySelectorAll("[data-mosio-id]")).slice(0, 500).map((el) => {
        const r = el.getBoundingClientRect();
        return { id: el.getAttribute("data-mosio-id"), box: { x: r.left, y: r.top, w: r.width, h: r.height } };
      });
      return { W: plan.W, H: plan.H, SW: plan.SW, SH: plan.SH, end: plan.end, shots, path, elements, error };
    } finally {
      body.style.transform = keep;
    }
  }
  const MAX_REPLY = 2_000_000;
  /** run a Core probe (a plain `(() => {...})()` expression) in this realm */
  const runProbe = (src: string) => {
    if (!src) throw new Error("E_PREVIEW_UNSUPPORTED: this preview was built without the inspector source");
    const r = (0, eval)(src);
    if (JSON.stringify(r ?? null).length > MAX_REPLY) throw new Error("E_PREVIEW_LIMIT: inspect reply exceeds 2 MB");
    return r;
  };
  /** the frame drawn through an SVG foreignObject into a canvas of `outW` pixels wide (the frame's own size by default) */
  async function drawFrame(outW?: number) {
    const w = innerWidth, h = innerHeight;
    if (document.querySelector("canvas,video,iframe,object,embed")) return { unsupported: "canvas, video or iframe in the scene" } as const;
    let css = "";
    const fonts = new Map<string, string>();
    for (const sheet of Array.from(document.styleSheets)) {
      let rules: CSSRuleList;
      try { rules = sheet.cssRules; } catch { continue; }
      for (const rule of Array.from(rules)) {
        let text = rule.cssText;
        if (rule.type === CSSRule.FONT_FACE_RULE) {
          for (const m of Array.from(text.matchAll(/url\(["']?([^"')]+)["']?\)/g))) {
            const u = m[1]!;
            if (u.startsWith("data:") || fonts.has(u)) continue;
            try {
              const b = await (await fetch(u)).blob();
              fonts.set(u, await new Promise<string>((ok, no) => { const fr = new FileReader(); fr.onload = () => ok(String(fr.result)); fr.onerror = () => no(fr.error); fr.readAsDataURL(b); }));
            } catch { fonts.set(u, u); }
          }
          for (const [u, d] of fonts) text = text.split(u).join(d);
        }
        css += text + "\n";
      }
    }
    const body = new XMLSerializer().serializeToString(document.body);
    const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="${h}"><foreignObject width="100%" height="100%"><div xmlns="http://www.w3.org/1999/xhtml" style="width:${w}px;height:${h}px;overflow:hidden"><style>${css}</style>${body}</div></foreignObject></svg>`;
    const img = new Image();
    await new Promise<void>((ok, no) => { img.onload = () => ok(); img.onerror = () => no(new Error("E_PREVIEW_CAPTURE: the frame could not be drawn")); img.src = "data:image/svg+xml;charset=utf-8," + encodeURIComponent(svg); });
    const k = outW ? outW / w : 1;
    const c = document.createElement("canvas");
    c.width = Math.max(1, Math.round(w * k)); c.height = Math.max(1, Math.round(h * k));
    const g = c.getContext("2d")!;
    g.drawImage(img, 0, 0, c.width, c.height);
    return { c, g, k, w, h };
  }
  async function capture() {
    const d = await drawFrame();
    if ("unsupported" in d) return d;
    const png = d.c.toDataURL("image/png");
    if (png.length > MAX_REPLY * 4) throw new Error("E_PREVIEW_LIMIT: capture reply too large");
    return { width: d.w, height: d.h, png };
  }
  /** a small PNG of the frame with the note's region (point, box, arrow or stroke, composition pixels) drawn on it */
  async function thumbnail(width: number, shape: unknown) {
    const d = await drawFrame(Math.min(1280, Math.max(64, Math.round(width) || 480)));
    if ("unsupported" in d) return d;
    const { c, g, k } = d;
    const n = (v: unknown) => (typeof v === "number" && Number.isFinite(v) ? v * k : 0);
    const sh = (shape && typeof shape === "object" ? shape : null) as Record<string, any> | null;
    if (sh) {
      g.lineWidth = Math.max(2, 3 * k * 2); g.strokeStyle = "#ff3b30"; g.fillStyle = "rgba(255,59,48,0.18)"; g.lineCap = "round";
      if (sh.kind === "point" && sh.at) { g.beginPath(); g.arc(n(sh.at.x), n(sh.at.y), 14 * k * 2, 0, Math.PI * 2); g.stroke(); }
      else if (sh.kind === "box" && sh.rect) { g.fillRect(n(sh.rect.x), n(sh.rect.y), n(sh.rect.width), n(sh.rect.height)); g.strokeRect(n(sh.rect.x), n(sh.rect.y), n(sh.rect.width), n(sh.rect.height)); }
      else if (sh.kind === "arrow" && sh.from && sh.to) { g.beginPath(); g.moveTo(n(sh.from.x), n(sh.from.y)); g.lineTo(n(sh.to.x), n(sh.to.y)); g.stroke(); g.beginPath(); g.arc(n(sh.to.x), n(sh.to.y), 5 * k * 2, 0, Math.PI * 2); g.fillStyle = "#ff3b30"; g.fill(); }
      else if (sh.kind === "stroke" && Array.isArray(sh.points) && sh.points.length > 1) { g.beginPath(); sh.points.slice(0, 2000).forEach((p: any, i: number) => (i ? g.lineTo(n(p.x), n(p.y)) : g.moveTo(n(p.x), n(p.y)))); g.stroke(); }
    }
    const png = c.toDataURL("image/png");
    if (png.length > 1_400_000) throw new Error("E_PREVIEW_LIMIT: thumbnail reply too large");
    return { width: c.width, height: c.height, png };
  }
  /** the data-mosio-id under a point (a box: its centre) and a short label for it */
  function elementAt(d: Record<string, unknown>) {
    const x = (Number(d.x) || 0) + (Number(d.width) || 0) / 2, y = (Number(d.y) || 0) + (Number(d.height) || 0) / 2;
    const p = pick(x, y);
    const label = (p.text || p.tag || "").slice(0, 60);
    return { element_id: p.element_id, label, rect: p.element_id ? p.rect : null };
  }
  async function onCmd(e: MessageEvent) {
    const d = e.data || {};
    const id = d.id;
    try {
      let result: unknown;
      switch (d.op) {
        case "ready":
          if (!M()) throw new Error("E_PREVIEW_RUNTIME: __mosio runtime missing");
          result = await M()!._ready();
          break;
        case "seek": {
          const f = Math.max(0, Math.floor(Number(d.frame) || 0));
          // `live: true` (only a real boolean) asks for the non-blocking video follow; anything else is the exact seek
          result = d.live === true ? await M()!._seek(f, { live: true }) : await M()!._seek(f);
          break;
        }
        case "pick":
          result = pick(Number(d.x) || 0, Number(d.y) || 0);
          break;
        case "boxes":
          result = boxes();
          break;
        case "pick3d": {
          const m3 = (window as unknown as { __mosio3d?: { pick?: (x: number, y: number) => unknown } }).__mosio3d;
          result = m3 && typeof m3.pick === "function" ? m3.pick(Number(d.x) || 0, Number(d.y) || 0) : null;
          break;
        }
        case "inspect3d": {
          const m3 = (window as unknown as { __mosio3d?: { inspect?: (o: unknown) => unknown } }).__mosio3d;
          result = m3 && typeof m3.inspect === "function" ? m3.inspect({}) : [];
          // bounded before posting (the host re-checks: this side is composition-realm code)
          if (JSON.stringify(result ?? null).length > 2_000_000) throw new Error("E_PREVIEW_LIMIT: inspect3d reply exceeds 2 MB");
          break;
        }
        case "inspect": {
          const r = runProbe(INSPECTOR_JS) as Record<string, unknown>;
          if (d.unidentified === true) r.unidentified = runProbe(UNIDENTIFIED_JS);
          result = r;
          break;
        }
        case "declared": {
          const m = M() as unknown as { _timePoints?: () => unknown } | undefined;
          result = m && typeof m._timePoints === "function" ? m._timePoints() : null;
          break;
        }
        case "capture":
          result = await capture();
          break;
        case "elementAt":
          result = elementAt(d);
          break;
        case "thumbnail":
          result = await thumbnail(Number(d.width) || 480, d.shape);
          break;
        case "camera":
          result = camera(Number(d.until) || 0, Number(d.step) || 0);
          break;
        case "cameraBypass": {
          const m = C().__mosio;
          if (m && typeof m._cameraBypass === "function") m._cameraBypass(d.on === true);
          result = null;
          break;
        }
        case "ping":
          result = { pong: true };
          break;
        default:
          throw new Error("E_BAD_REQUEST: unknown op " + d.op);
      }
      port!.postMessage({ id, ok: true, result });
    } catch (err) {
      const msg = String((err as Error)?.message || err);
      port!.postMessage({ id, ok: false, error: { code: /^E_[A-Z_]+/.exec(msg)?.[0] || "E_PREVIEW_AGENT", message: msg } });
    }
  }
  addEventListener("message", (e) => {
    if (e.source !== parentWin || port) return;
    const d = e.data;
    if (!d || d.mosio !== "preview-port" || d.nonce !== NONCE || !e.ports[0]) return;
    port = e.ports[0];
    port.onmessage = onCmd;
    port.postMessage({ event: "attached", v: 1 });
    early.splice(0).forEach((m) => port!.postMessage(m));
  });
  parentWin.postMessage({ mosio: "preview-hello", v: 1, nonce: NONCE }, "*");
}

/** Source of the agent with its nonce bound, for injection as an inline <script>. */
export function previewAgentSource(nonce: string, probes: { inspectorJs?: string; unidentifiedJs?: string } = {}): string {
  if (!/^[A-Za-z0-9_-]{8,64}$/.test(nonce)) throw new Error("E_BAD_REQUEST: invalid preview nonce");
  return `(${agentMain.toString()})(${JSON.stringify(nonce)},${JSON.stringify(probes.inspectorJs ?? "")},${JSON.stringify(probes.unidentifiedJs ?? "")});`;
}

export interface InjectOptions {
  runtimeJs: string;
  /** Core's element measurer and its text-without-id probe (crates/mosio/src/inspect/*.js, the same files `mosio inspect` embeds); without them the agent's `inspect` op fails with E_PREVIEW_UNSUPPORTED */
  inspectorJs?: string;
  unidentifiedJs?: string;
  fps: number;
  seed: number;
  /** composition size (CSS px): a preview document may lay out before its iframe has a size (innerWidth 0) */
  width?: number;
  height?: number;
  timeoutMs: number;
  nonce: string;
  /** optional <base href> so root-absolute asset URLs resolve against an asset origin (srcdoc mode) */
  baseHref?: string;
  /** Content-Security-Policy delivered as <meta> (srcdoc documents get no HTTP headers) */
  csp?: string;
  /** this scene's named time point overrides (timing.json), exactly what the Core gives the page as __MOSIO_CFG.timing */
  timing?: Record<string, number>;
  /**
   * Opt-in fast preview (`mosio_texmax` on the document URL): the long side, in pixels, that mosio-three downsizes glTF
   * images to before uploading them. Pixels differ from a render, so it is never on by default and a render never sets it.
   */
  texMax?: number;
}

/** CSP for self-contained srcdoc compositions (mock runtime): no network at all */
export const SRCDOC_CSP = "default-src 'none'; script-src 'unsafe-inline' 'unsafe-eval'; style-src 'unsafe-inline'; img-src data: blob:; font-src data:; media-src data: blob:; base-uri 'none'; form-action 'none'";

const scriptSafe = (js: string) => js.replace(/<\/script/gi, "<\\/script");

/**
 * Inject `__MOSIO_CFG`, the Core runtime and the preview agent before any scene script, exactly the order the
 * renderer uses (cdp.rs: addScriptToEvaluateOnNewDocument with __MOSIO_CFG then runtime.js).
 */
export function injectPreviewScripts(html: string, o: InjectOptions): string {
  // the manifest is parsed but not schema-validated here: only positive finite sizes pass, and the config goes through
  // scriptSafe like the other inlined scripts
  const dim = (v: unknown) => (typeof v === "number" && Number.isFinite(v) && v > 0 && v <= 16384 ? Math.round(v) : null);
  const w = dim(o.width), h = dim(o.height);
  const size = w && h ? { width: w, height: h } : {};
  const cfg = scriptSafe(`window.__MOSIO_CFG=${JSON.stringify({ fps: o.fps, seed: o.seed, timeoutMs: o.timeoutMs, ...size, timing: o.timing ?? {}, ...(o.texMax ? { texMax: o.texMax } : {}) })};`);
  const tags =
    (o.csp ? `<meta http-equiv="Content-Security-Policy" content="${o.csp.replace(/"/g, "&quot;")}">` : "") +
    (o.baseHref ? `<base href="${o.baseHref.replace(/"/g, "&quot;")}">` : "") +
    `<script>${cfg}</script><script>${scriptSafe(o.runtimeJs)}</script><script>${scriptSafe(previewAgentSource(o.nonce, { inspectorJs: o.inspectorJs, unidentifiedJs: o.unidentifiedJs }))}</script>`;
  const head = /<head(\s[^>]*)?>/i.exec(html);
  if (head) return html.slice(0, head.index + head[0].length) + tags + html.slice(head.index + head[0].length);
  const htmlTag = /<html(\s[^>]*)?>/i.exec(html);
  if (htmlTag) return html.slice(0, htmlTag.index + htmlTag[0].length) + `<head>${tags}</head>` + html.slice(htmlTag.index + htmlTag[0].length);
  return `<!doctype html><head>${tags}</head>` + html;
}

/**
 * CSP for live composition documents served by a preview origin (no network beyond 'self').
 * connect-src also allows data: and blob: so Three's GLTFLoader can decode embedded textures (ImageBitmapLoader uses
 * fetch() on a data: URI in a .gltf and a blob: URL for a bufferView image in a .glb); neither leaves the page.
 */
export const PREVIEW_CSP = [
  "default-src 'self'",
  "script-src 'self' 'unsafe-inline' 'unsafe-eval'",
  "style-src 'self' 'unsafe-inline'",
  "img-src 'self' data: blob:",
  "media-src 'self' data: blob:",
  "font-src 'self' data:",
  "connect-src 'self' data: blob:",
  "frame-src 'none'",
  "object-src 'none'",
  "worker-src 'self' blob:",
  "base-uri 'self'",
  "form-action 'none'",
].join("; ");
