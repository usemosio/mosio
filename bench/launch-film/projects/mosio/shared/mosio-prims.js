/* mosio-prims bundle: confetti-burst, sparks */
/* Mosio motion primitives: core. Loaded before any primitive. Needs GSAP (/_lib/gsap@3.15.1/gsap.min.js) in the page.
   Every primitive is MosioPrims.<name>(tl, target, vars) and adds tweens to YOUR paused timeline; you register it with
   __mosio.timeline(tl). All times are seconds on that timeline, snapped to whole frames. No randomness, no repeat, no
   wall clock: the same call always builds the same timeline. */
(function (g) {
  "use strict";

  // Numeric motion rules (see skills/mosio-engine/references/timing.md)
  const EASE = { land: "power3.out", launch: "power2.in", move: "power2.inOut", overshoot: "back.out(1.5)", drift: "sine.inOut" };
  const RULES = {
    exitRatio: 0.6,          // exit duration = 0.6 x entrance duration
    wordStaggerS: 0.09,      // 60-120 ms per word
    letterStaggerFrames: 1,  // about one frame per letter
    readBaseS: 0.4, readPerWordS: 0.32, readMinS: 1.2,   // hold = max(1.2, 0.4 + 0.32 x words)
    holdAfterLandS: 1.2,     // default hold for a single element that carries no words
  };

  const fps = () => (g.__mosio && g.__mosio.fps) || 30;
  const q = (t) => Math.round(t * fps()) / fps();
  const frames = (n) => n / fps();
  const readTime = (words) => Math.max(RULES.readMinS, RULES.readBaseS + RULES.readPerWordS * Math.max(0, words));

  function all(t, root) {
    if (!t) return [];
    if (typeof t === "string") {
      try { return Array.from((root || document).querySelectorAll(t)); } catch (e) { throw new Error("E_PRIM_TARGET invalid selector " + JSON.stringify(t) + ": " + e.message); }
    }
    if (t.nodeType === 1) return [t];
    return Array.from(t).filter((x) => x && x.nodeType === 1);
  }
  function one(t, name, root) {
    const e = all(t, root)[0];
    if (!e) throw new Error("E_PRIM_TARGET " + name + ": nothing matches " + String(t));
    return e;
  }
  function part(root, name, required) {
    const e = root.querySelector('[data-mp="' + name + '"]');
    if (!e && required) throw new Error('E_PRIM_PART missing [data-mp="' + name + '"] inside the root element');
    return e;
  }
  function countWords(els) { return els.reduce((n, e) => n + (e.textContent.trim().split(/\s+/).filter(Boolean).length), 0); }

  // Timing plan. natural = entrance length at default speed (stagger included); extra slot time becomes hold,
  // never slower motion. A slot too short for the natural motion shrinks it (and the stagger) by the same factor.
  function plan(v, natural, o) {
    o = o || {};
    const exitOn = !!v.exit && !o.noExit;
    const stag = o.stagger || 0, n = Math.max(1, o.n || 1);
    const motion = v.motion != null ? v.motion : natural;
    const entNat = motion + stag * (n - 1);
    const need = entNat * (1 + (exitOn ? RULES.exitRatio : 0));
    const slot = v.duration != null ? v.duration : need + (o.hold != null ? o.hold : RULES.holdAfterLandS);
    const k = Math.min(1, slot / need);
    const at = q(v.at || 0);
    const ent = Math.max(frames(1), q(entNat * k));
    const exitDur = exitOn ? Math.max(frames(1), q(ent * RULES.exitRatio)) : 0;
    const end = q(at + Math.max(slot, ent + exitDur));
    return {
      at, end, k, dur: Math.max(frames(1), q(motion * k)), stag: stag * k, entrance: ent, exitDur, exitOn,
      exitAt: q(end - exitDur), result: { at, end, entrance_end: q(at + ent), exit_at: exitOn ? q(end - exitDur) : null, hold_s: q(Math.max(0, end - at - ent - exitDur)) },
    };
  }

  // word/char splitting: wraps text nodes only, so inline markup (<em class="acc">) survives. Idempotent per element.
  function split(el, by) {
    const key = "mpSplit" + (by === "chars" ? "C" : "W");
    if (el.dataset.mpSplit && el.dataset.mpSplit !== key) throw new Error("E_PRIM_SPLIT element already split differently: " + el.dataset.mpSplit);
    if (!el.dataset.mpSplit) {
      el.dataset.mpSplit = key;
      const walk = (node) => {
        for (const c of Array.from(node.childNodes)) {
          if (c.nodeType === 1) { walk(c); continue; }
          if (c.nodeType !== 3 || !c.nodeValue.trim()) continue;
          const frag = document.createDocumentFragment();
          c.nodeValue.split(/(\s+)/).forEach((tok) => {
            if (!tok) return;
            if (/^\s+$/.test(tok)) { frag.appendChild(document.createTextNode(" ")); return; }
            const mask = document.createElement("span"); mask.className = "mp-m";
            const w = document.createElement("span"); w.className = "mp-w";
            if (by === "chars") {
              Array.from(tok).forEach((ch) => { const s = document.createElement("span"); s.className = "mp-c"; s.textContent = ch; w.appendChild(s); });
            } else w.textContent = tok;
            mask.appendChild(w); frag.appendChild(mask);
          });
          node.replaceChild(frag, c);
        }
      };
      walk(el);
    }
    return Array.from(el.querySelectorAll(by === "chars" ? ".mp-c" : ".mp-w"));
  }

  // Frame-safe event time: a hair before the frame boundary, so a frame sampled at exactly t sees the change.
  const tick = (t) => q(t) - 0.25 / fps();
  // Step change at time t (a zero-length tween). At or before time 0 the values are applied at build time instead.
  function setAt(tl, els, props, t) {
    if (q(t) <= 0) g.gsap.set(els, props);
    else tl.set(els, Object.assign({ immediateRender: false }, props), tick(t));
  }
  function oneOf(id, name, val, list) {
    if (list.indexOf(val) < 0) throw new Error("E_PRIM_VAR " + id + ": " + name + " must be one of " + list.join(", "));
    return val;
  }
  // Transition layers: [outgoing, incoming] for the mode (between | out | in).
  function layers(v, id) {
    oneOf(id, "mode", v.mode, ["between", "out", "in"]);
    const A = v.from ? one(v.from, id + " from") : null, B = v.to ? one(v.to, id + " to") : null;
    if (v.mode !== "in" && !A) throw new Error("E_PRIM_VAR " + id + ": mode " + v.mode + " needs 'from'");
    if (v.mode !== "out" && !B) throw new Error("E_PRIM_VAR " + id + ": mode " + v.mode + " needs 'to'");
    return [v.mode === "in" ? null : A, v.mode === "out" ? null : B];
  }
  // Targeting rule (cursor-click `press`, arrow-draw `to`, focus-box `on`, zoom-to `on`): the box of `el` in `root`'s own
  // px (its layout size, before root's transforms), as the page is at time t on the timeline. Plays the timeline to t,
  // measures and goes back, so transforms, percentages and grid on the element are all included. The aiming primitives
  // call it from afterFonts, so text is measured in its real face, never in a fallback.
  function boxAt(tl, el, root, t) {
    const t0 = tl.time();
    tl.seek(t, true);
    const r = el.getBoundingClientRect(), lr = root.getBoundingClientRect();
    tl.seek(t0, true);
    const W = root.offsetWidth, H = root.offsetHeight, sx = lr.width / (W || lr.width) || 1, sy = lr.height / (H || lr.height) || 1;
    return { x: (r.left - lr.left) / sx, y: (r.top - lr.top) / sy, w: r.width / sx, h: r.height / sy };
  }
  // Run fn once every declared font face has loaded, so text boxes have their final size. All the waiting calls of a page
  // run together, in call order, after the scene script has finished (the timeline is then complete), and the frame is
  // held with a delayFrame handle until they have run. Without a font API (no DOM) fn runs at once.
  let fontQueue = null;
  function afterFonts(fn) {
    const d = g.document, fonts = d && d.fonts;
    if (!fonts || typeof fonts.load !== "function") { fn(); return; }
    if (!fontQueue) {
      const q = (fontQueue = []);
      const h = g.__mosio && typeof g.__mosio.delayFrame === "function" ? g.__mosio.delayFrame("mosio-prims:fonts") : null;
      Promise.all(Array.from(fonts).map((f) => f.load().catch(() => null))).then(() => fonts.ready).then(() => {
        fontQueue = null;
        let err = null;
        for (const run of q) { try { run(); } catch (e) { if (!err) err = e; } }
        if (h) h.done();
        if (err) throw err;
      });
    }
    fontQueue.push(fn);
  }
  // Typed var checks: a finite number in [lo, hi]; a pair of finite numbers; a list of finite numbers.
  function num(id, name, val, lo, hi) {
    if (typeof val !== "number" || !isFinite(val) || val < lo || val > hi) throw new Error("E_PRIM_VAR " + id + ": " + name + " must be a number from " + lo + " to " + hi + ", got " + JSON.stringify(val));
    return val;
  }
  function pair(id, name, val) {
    if (!Array.isArray(val) || val.length !== 2 || !val.every((x) => typeof x === "number" && isFinite(x))) throw new Error("E_PRIM_VAR " + id + ": " + name + " must be [x, y] (two numbers), got " + JSON.stringify(val));
    return val;
  }
  function numbers(id, name, val, minLen, maxLen) {
    if (!Array.isArray(val) || val.length < minLen || val.length > maxLen || !val.every((x) => typeof x === "number" && isFinite(x))) throw new Error("E_PRIM_VAR " + id + ": " + name + " must be a list of " + minLen + " to " + maxLen + " numbers");
    return val;
  }
  // A theme length token (--fs-body, --margin, ...) in px, read where `el` sits.
  function tokenPx(el, name) { return parseFloat(g.getComputedStyle(el).getPropertyValue("--" + name)) || 0; }
  // An SVG element with attributes (the primitives that draw lines create their own SVG).
  function svg(tag, attrs, parent) {
    const e = g.document.createElementNS("http://www.w3.org/2000/svg", tag);
    for (const k of Object.keys(attrs || {})) e.setAttribute(k, attrs[k]);
    if (parent) parent.appendChild(e);
    return e;
  }
  // Give a created element an id under its root's data-mosio-id, so inspect sees it (root "a/b" + "line" -> "a/b/line").
  function tagId(el, root, suffix) { const r = root.getAttribute("data-mosio-id"); if (r) el.setAttribute("data-mosio-id", r + "/" + suffix); return el; }

  // Words that stay inside their mask while moving (text prims that move letters or words past the mask edge).
  function openMasks(els) { for (const e of els) for (const m of e.querySelectorAll(".mp-m")) m.style.overflow = "visible"; }

  function fmtNumber(x, decimals, sep) {
    const neg = x < 0, s = Math.abs(x).toFixed(decimals), [i, f] = s.split(".");
    const grouped = sep ? i.replace(/\B(?=(\d{3})+(?!\d))/g, sep) : i;
    return (neg ? "-" : "") + grouped + (f ? (sep === "." ? "," : ".") + f : "");
  }
  function countTween(tl, el, v, p, pos) {
    const from = Number(v.from), to = Number(v.to);
    const set = (x) => { el.textContent = fmtNumber(x, v.decimals, v.separator); };
    const state = { x: from };
    set(from);
    tl.fromTo(state, { x: from }, { x: to, duration: p.dur, ease: EASE.land, immediateRender: false, onUpdate: () => set(state.x) }, pos);
    return state;
  }

  // Commerce helpers. Currency is formatted by hand (never Intl or toLocaleString), so the text is the same on every machine:
  // rp(45000) -> "Rp45.000" (dot thousands, no decimals, no space); a negative amount is "-Rp1.000".
  function rp(n) { const r = Math.round(n); return (r < 0 ? "-" : "") + "Rp" + fmtNumber(Math.abs(r), 0, "."); }
  // Indonesian number: dot thousands, comma decimals (4.8 with 1 decimal -> "4,8"; 1248 -> "1.248").
  function idNumber(x, decimals) { return fmtNumber(x, decimals || 0, "."); }
  function int(id, name, val, lo, hi) {
    num(id, name, val, lo, hi);
    if (!Number.isInteger(val)) throw new Error("E_PRIM_VAR " + id + ": " + name + " must be a whole number, got " + JSON.stringify(val));
    return val;
  }
  function str(id, name, val, max) {
    if (typeof val !== "string" || val.length > (max || 120)) throw new Error("E_PRIM_VAR " + id + ": " + name + " must be text of at most " + (max || 120) + " characters");
    return val;
  }
  function strings(id, name, val, minLen, maxLen, max) {
    if (!Array.isArray(val) || val.length < minLen || val.length > maxLen) throw new Error("E_PRIM_VAR " + id + ": " + name + " must be a list of " + minLen + " to " + maxLen + " texts");
    val.forEach((x, i) => str(id, name + "[" + i + "]", x, max));
    return val;
  }
  // A list of 1+ plain objects (the typed-list vars of the commerce blocks); each item is then checked field by field with str/int/num.
  function objs(id, name, val, minLen, maxLen) {
    if (!Array.isArray(val) || val.length < minLen || val.length > maxLen || !val.every((x) => x && typeof x === "object" && !Array.isArray(x))) throw new Error("E_PRIM_VAR " + id + ": " + name + " must be a list of " + minLen + " to " + maxLen + " objects");
    return val;
  }
  // Seeded generator (mulberry32): the same seed always gives the same sequence. The only source of "random" in the kit.
  function rng(seed) {
    let a = seed >>> 0;
    return () => { a = (a + 0x6D2B79F5) >>> 0; let t = a; t = Math.imul(t ^ (t >>> 15), t | 1); t ^= t + Math.imul(t ^ (t >>> 7), t | 61); return ((t ^ (t >>> 14)) >>> 0) / 4294967296; };
  }
  // A created HTML element with literal text (textContent, never HTML), as a child of `parent`.
  function el(tag, cls, parent, text) {
    const e = g.document.createElement(tag);
    if (cls) e.className = cls;
    if (text != null) e.textContent = text;
    if (parent) parent.appendChild(e);
    return e;
  }
  // Time helpers for a plan p: t(x) = timeline time of natural offset x, d(x) = duration of natural length x, both scaled by p.k and frame-snapped.
  function sched(p) { return { t: (x) => q(p.at + x * p.k), d: (x) => Math.max(frames(1), q(x * p.k)) }; }
  // Fade the whole root out over the exit slot.
  function exitFade(tl, p, els) { if (p.exitOn) tl.fromTo(els, { opacity: 1 }, { opacity: 0, duration: p.exitDur, ease: EASE.launch, immediateRender: false }, p.exitAt); }

  const registry = {}, meta = {};
  const COMMON_DEFAULTS = { at: 0, duration: null, motion: null, exit: false };

  function define(id, defaults, fn) {
    meta[id] = { id, defaults: Object.assign({}, defaults) };
    const run = function (tl, target, vars) {
      const v = Object.assign({}, defaults, vars || {});
      for (const k of Object.keys(v)) if (!(k in defaults)) throw new Error("E_PRIM_VAR " + id + ": unknown var '" + k + "' (known: " + Object.keys(defaults).join(", ") + ")");
      if (!tl || typeof tl.fromTo !== "function") throw new Error("E_PRIM_TIMELINE " + id + ": first argument must be a gsap timeline");
      return fn(tl, target, v);
    };
    registry[id] = run;
    const camel = id.replace(/-([a-z])/g, (_, c) => c.toUpperCase());
    api[id] = run; api[camel] = run;
  }

  const api = { define, meta, EASE, RULES, readTime, fps, q, all, one, part, split, plan, countWords, countTween, tick, setAt, oneOf, layers, openMasks, boxAt, afterFonts, num, pair, numbers, tokenPx, svg, tagId, fmtNumber, rp, idNumber, int, str, strings, objs, rng, el, sched, exitFade, COMMON_DEFAULTS, frames, registry };
  g.MosioPrims = api;
})(typeof window !== "undefined" ? window : globalThis);
/* Mosio particle engine: loaded after the core, only when a particle primitive is bundled.
   Closed form, no simulation state: the state of particle i at scene time t is a pure function of
   (seed, emitter vars, canvas size, t). A counter-based hash gives every particle its random numbers from (seed, i, cycle, slot),
   and the motion is the exact solution of  dv/dt = acc - k (v - wind)  (gravity, drag, ambient wind), so any frame can be
   drawn first, last or twice, forwards or backwards, at O(particles) cost and with no replay.
   Lengths are in 1080p pixels and scale with the canvas height. Colours are theme token names (--accent), never literals. */
(function (P) {
  "use strict";
  const TAU = Math.PI * 2;
  const MAX_PARTICLES = 4000;     // hard cap per effect (a preset can set a lower one): more throws E_PRIM_VAR
  const BUDGET_PARTICLES = 2000;  // `mosio check` warns when the effects of one scene add up to more (W_PARTICLES_BUDGET)

  // ---- counter-based hash: no state, no global generator ----
  function mix(x) {
    x = Math.imul(x ^ (x >>> 16), 0x7feb352d);
    x = Math.imul(x ^ (x >>> 15), 0x846ca68b);
    return (x ^ (x >>> 16)) >>> 0;
  }
  function rand(seed, i, k) {
    return mix(mix(((seed >>> 0) + 0x9e3779b9 + Math.imul(i, 0x85ebca6b)) >>> 0) ^ Math.imul(k + 1, 0xc2b2ae35)) / 4294967296;
  }

  // ---- closed-form motion along one axis: dv/dt = acc - k (v - u); p(a) with k > 0 ----
  function axis(p0, v0, acc, u, k, a) {
    const vt = u + acc / k;
    return p0 + vt * a + (v0 - vt) * (1 - Math.exp(-k * a)) / k;
  }

  // ---- emitter timing: sets o.age, o.life, o.n (cycle); false when the particle is not alive at t ----
  function timing(v, i, t, o) {
    const L = v.life * (1 + v.life_var * (rand(v.seed, i, 0) * 2 - 1));
    const u = t - v.at;
    if (u < 0) return false;
    o.life = L;
    if (v.mode === "burst") {
      const age = u - rand(v.seed, i, 1) * v.emit_s;
      if (age < 0 || age >= L) return false;
      o.age = age; o.n = 0;
      return true;
    }
    const ph = rand(v.seed, i, 1) * L;
    const s = v.prewarm ? u + ph : u - ph;
    if (s < 0) return false;
    const n = Math.floor(s / L), age = s - n * L;
    if (v.duration != null && u - age > v.duration) return false;
    o.age = age; o.n = n;
    return true;
  }

  const rk = (v, i, o, j) => rand(v.seed, i, 8 + o.n * 16 + j);          // per-particle, per-cycle random slot j (0..15)
  const lerp = (a, b, x) => a + (b - a) * x;
  const fade = (u, fin, fout) => Math.min(1, u / Math.max(1e-6, fin), (1 - u) / Math.max(1e-6, fout));
  const drag = (v) => Math.min(20, Math.max(0.02, v.drag));
  const pick = (v, r) => Math.min(v.colors.length - 1, Math.floor(r * v.colors.length));

  // ---- presets: make() fills o with the state at t (false = not alive); draw() paints it ----
  const PRESETS = {};

  // Confetti flies out of a point: a cone of rectangles, discs and streamers that flutter and settle.
  PRESETS["confetti-burst"] = {
    defaults: { seed: 1, at: 0, count: 220, colors: ["--accent", "--main", "--text"], origin: [50, 72], angle: -90, spread: 80, speed: 1500, gravity: 1500, drag: 1.7, wind: 0, life: 3.4, life_var: 0.25, size: 18, emit_s: 0.08 },
    internal: { mode: "burst", prewarm: false, duration: null },
    make(v, i, t, W, H, U, o) {
      if (!timing(v, i, t, o)) return false;
      const a = (v.angle + (rk(v, i, o, 0) - 0.5) * v.spread) * Math.PI / 180;
      const sp = v.speed * U * (0.4 + 0.6 * rk(v, i, o, 1)), k = drag(v), g = v.gravity * U, w = v.wind * U;
      o.x = axis(v.origin[0] / 100 * W, Math.cos(a) * sp, 0, w, k, o.age);
      o.y = axis(v.origin[1] / 100 * H, Math.sin(a) * sp, g, 0, k, o.age);
      const u = o.age / o.life, kind = rk(v, i, o, 2);
      o.shape = kind < 0.68 ? 0 : kind < 0.88 ? 1 : 2;
      o.w = v.size * U * lerp(0.6, 1.2, rk(v, i, o, 3)) * (o.shape === 2 ? 0.4 : 1);
      o.h = v.size * U * (o.shape === 0 ? 0.55 : o.shape === 1 ? 1 : 2.2) * lerp(0.7, 1.1, rk(v, i, o, 4));
      o.rot = rk(v, i, o, 5) * TAU + (rk(v, i, o, 6) - 0.5) * 14 * o.age;
      o.flip = Math.cos(TAU * (lerp(0.8, 2.4, rk(v, i, o, 7)) * o.age + rk(v, i, o, 8)));
      o.alpha = Math.min(1, (1 - u) / 0.3);
      o.col = pick(v, rk(v, i, o, 9));
      return true;
    },
    draw: drawConfetti,
  };

  // Confetti falls from above the frame for the whole slot.
  PRESETS["confetti-rain"] = {
    defaults: { seed: 1, at: 0, duration: null, count: 160, colors: ["--accent", "--main", "--text"], gravity: 520, drag: 1.4, wind: 40, sway: 40, life: 5, life_var: 0.2, size: 18 },
    internal: { mode: "stream", prewarm: true, emit_s: 0 },
    make(v, i, t, W, H, U, o) {
      if (!timing(v, i, t, o)) return false;
      const k = drag(v), w = v.wind * U, drift = Math.max(0, w) * o.life, back = Math.max(0, -w) * o.life;
      const x0 = lerp(-drift, W + back, rk(v, i, o, 0));
      o.x = axis(x0, 0, 0, w, k, o.age) + Math.sin(TAU * (0.5 * o.age * lerp(0.6, 1.4, rk(v, i, o, 1)) + rk(v, i, o, 2))) * v.sway * U;
      o.y = axis(-v.size * U * 2, lerp(60, 260, rk(v, i, o, 3)) * U, v.gravity * U, 0, k, o.age);
      const kind = rk(v, i, o, 4);
      o.shape = kind < 0.7 ? 0 : kind < 0.9 ? 1 : 2;
      o.w = v.size * U * lerp(0.6, 1.2, rk(v, i, o, 5)) * (o.shape === 2 ? 0.4 : 1);
      o.h = v.size * U * (o.shape === 0 ? 0.55 : o.shape === 1 ? 1 : 2.2) * lerp(0.7, 1.1, rk(v, i, o, 6));
      o.rot = rk(v, i, o, 7) * TAU + (rk(v, i, o, 8) - 0.5) * 10 * o.age;
      o.flip = Math.cos(TAU * (lerp(0.8, 2.2, rk(v, i, o, 9)) * o.age + rk(v, i, o, 10)));
      o.alpha = 1;
      o.col = pick(v, rk(v, i, o, 11));
      return true;
    },
    draw: drawConfetti,
  };

  // Sparks: bright streaks with a motion trail, as a one-shot burst or a steady fountain.
  PRESETS.sparks = {
    defaults: { seed: 1, at: 0, duration: null, count: 140, colors: ["--accent", "--text"], origin: [50, 70], angle: -90, spread: 70, speed: 1500, gravity: 1900, drag: 0.9, wind: 0, life: 1.0, life_var: 0.35, size: 4, trail: 0.05, mode: "burst", emit_s: 0.05 },
    internal: { prewarm: false },
    make(v, i, t, W, H, U, o) {
      if (!timing(v, i, t, o)) return false;
      const a = (v.angle + (rk(v, i, o, 0) - 0.5) * v.spread) * Math.PI / 180;
      const sp = v.speed * U * (0.3 + 0.7 * rk(v, i, o, 1)), k = drag(v), g = v.gravity * U, w = v.wind * U;
      const ox = v.origin[0] / 100 * W, oy = v.origin[1] / 100 * H, vx = Math.cos(a) * sp, vy = Math.sin(a) * sp;
      const back = Math.min(o.age, Math.max(0, v.trail));
      o.x = axis(ox, vx, 0, w, k, o.age); o.y = axis(oy, vy, g, 0, k, o.age);
      o.x0 = axis(ox, vx, 0, w, k, o.age - back); o.y0 = axis(oy, vy, g, 0, k, o.age - back);
      const u = o.age / o.life;
      o.w = v.size * U * lerp(0.6, 1.2, rk(v, i, o, 2));
      o.alpha = Math.min(1, (1 - u) / 0.5) * lerp(0.7, 1, rk(v, i, o, 3));
      o.col = pick(v, rk(v, i, o, 4));
      return true;
    },
    draw(ctx, o, v, res) {
      ctx.globalAlpha = Math.max(0, o.alpha);
      ctx.strokeStyle = res.colors[o.col];
      ctx.lineWidth = Math.max(0.5, o.w);
      ctx.beginPath(); ctx.moveTo(o.x0, o.y0); ctx.lineTo(o.x, o.y); ctx.stroke();
    },
    before(ctx) { ctx.globalCompositeOperation = "lighter"; ctx.lineCap = "round"; },
  };

  // Snow: soft flakes at three depths drift down and sway; they are there from the first frame.
  PRESETS.snow = {
    defaults: { seed: 1, at: 0, duration: null, count: 320, colors: ["--text"], gravity: 95, drag: 1.5, wind: 30, sway: 26, life: 14, life_var: 0.15, size: 11 },
    internal: { mode: "stream", prewarm: true, emit_s: 0 },
    make(v, i, t, W, H, U, o) {
      if (!timing(v, i, t, o)) return false;
      const depth = rk(v, i, o, 0), k = drag(v), w = v.wind * U * lerp(0.5, 1, depth);
      const drift = Math.max(0, w) * o.life, back = Math.max(0, -w) * o.life;
      const x0 = lerp(-drift, W + back, rk(v, i, o, 1));
      o.x = axis(x0, 0, 0, w, k, o.age) + Math.sin(TAU * (o.age * lerp(0.12, 0.3, rk(v, i, o, 2)) + rk(v, i, o, 3))) * v.sway * U * depth;
      o.y = axis(-v.size * U * 2, 0, v.gravity * U * lerp(0.45, 1.1, depth), 0, k, o.age);
      o.r = v.size * U * lerp(0.25, 1, depth);
      o.alpha = lerp(0.35, 0.95, depth) * fade(o.age / o.life, 0.04, 0.04);
      o.col = pick(v, rk(v, i, o, 4));
      return true;
    },
    draw: drawDot,
  };

  // Dust and bokeh: tiny motes plus large soft discs that drift slowly and breathe.
  PRESETS["dust-drift"] = {
    defaults: { seed: 1, at: 0, duration: null, count: 110, colors: ["--text", "--main", "--accent"], bokeh: 0.25, gravity: -6, drag: 0.35, wind: 8, sway: 14, speed: 22, life: 10, life_var: 0.3, size: 5 },
    internal: { mode: "stream", prewarm: true, emit_s: 0 },
    make(v, i, t, W, H, U, o) {
      if (!timing(v, i, t, o)) return false;
      const a = rk(v, i, o, 0) * TAU, sp = v.speed * U * rk(v, i, o, 1), k = drag(v);
      const big = rk(v, i, o, 2) < v.bokeh, x0 = rk(v, i, o, 3) * W, y0 = rk(v, i, o, 4) * H;
      o.x = axis(x0, Math.cos(a) * sp, 0, v.wind * U, k, o.age) + Math.sin(TAU * (o.age * lerp(0.05, 0.15, rk(v, i, o, 5)) + rk(v, i, o, 6))) * v.sway * U;
      o.y = axis(y0, Math.sin(a) * sp, v.gravity * U, 0, k, o.age);
      o.big = big;
      o.r = v.size * U * (big ? lerp(5, 11, rk(v, i, o, 7)) : lerp(0.4, 1, rk(v, i, o, 7)));
      const twinkle = 0.65 + 0.35 * Math.sin(TAU * (o.age * lerp(0.15, 0.5, rk(v, i, o, 8)) + rk(v, i, o, 9)));
      o.alpha = (big ? lerp(0.07, 0.2, rk(v, i, o, 10)) : lerp(0.3, 0.8, rk(v, i, o, 10))) * twinkle * fade(o.age / o.life, 0.2, 0.2);
      o.col = pick(v, rk(v, i, o, 11));
      return true;
    },
    draw: drawDot,
    before(ctx) { ctx.globalCompositeOperation = "lighter"; },
  };

  // Smoke puff: soft blobs rise from a point, swell, thin out and fade.
  PRESETS["smoke-puff"] = {
    defaults: { seed: 1, at: 0, count: 80, colors: ["--text-dim", "--surface"], origin: [50, 82], angle: -90, spread: 70, speed: 260, gravity: -150, drag: 1.0, wind: 25, life: 3.2, life_var: 0.25, size: 60, grow: 3, opacity: 0.4, emit_s: 0.7 },
    cap: 150,   // large soft blobs are fill-rate bound: 150 of them draw as fast as 2000 small particles
    internal: { mode: "burst", prewarm: false, duration: null },
    make(v, i, t, W, H, U, o) {
      if (!timing(v, i, t, o)) return false;
      const a = (v.angle + (rk(v, i, o, 0) - 0.5) * v.spread) * Math.PI / 180;
      const sp = v.speed * U * (0.3 + 0.7 * rk(v, i, o, 1)), k = drag(v);
      o.x = axis(v.origin[0] / 100 * W + (rk(v, i, o, 2) - 0.5) * v.size * U * 2.4, Math.cos(a) * sp, 0, v.wind * U, k, o.age)
        + Math.sin(TAU * (o.age * lerp(0.15, 0.4, rk(v, i, o, 6)) + rk(v, i, o, 7))) * 26 * U * Math.min(1, o.age);
      o.y = axis(v.origin[1] / 100 * H, Math.sin(a) * sp, v.gravity * U, 0, k, o.age);
      const u = o.age / o.life;
      o.r = v.size * U * lerp(0.4, 1.1, rk(v, i, o, 3)) * (1 + (v.grow - 1) * (1 - Math.pow(1 - u, 2)));
      o.alpha = v.opacity * Math.min(1, u / 0.12) * Math.pow(1 - u, 1.4) * lerp(0.6, 1, rk(v, i, o, 4));
      o.col = pick(v, rk(v, i, o, 5));
      return true;
    },
    draw: drawDot,
  };

  function drawConfetti(ctx, o, v, res) {
    ctx.globalAlpha = Math.max(0, o.alpha);
    ctx.fillStyle = res.colors[o.col];
    ctx.save();
    ctx.translate(o.x, o.y); ctx.rotate(o.rot);
    if (o.shape === 1) {
      ctx.scale(1, Math.max(0.12, Math.abs(o.flip)));
      ctx.beginPath(); ctx.arc(0, 0, o.w * 0.5, 0, TAU); ctx.fill();
    } else {
      ctx.fillRect(-o.w * 0.5, -o.h * 0.5 * Math.max(0.12, Math.abs(o.flip)), o.w, o.h * Math.max(0.12, Math.abs(o.flip)));
    }
    ctx.restore();
  }
  function drawDot(ctx, o, v, res) {
    if (o.alpha <= 0.003) return;
    ctx.globalAlpha = Math.min(1, o.alpha);
    const sp = res.sprites[o.col][o.big ? 1 : 0], d = o.r * 2;
    ctx.drawImage(sp, o.x - o.r, o.y - o.r, d, d);
  }

  const capOf = (id) => PRESETS[id].cap || MAX_PARTICLES;

  // ---- validation: typed vars, caps, token colours ----
  function resolveVars(id, vars) {
    const pr = PRESETS[id], v = Object.assign({}, pr.internal, pr.defaults, vars || {});
    for (const k of Object.keys(vars || {})) if (!(k in pr.defaults)) throw new Error("E_PRIM_VAR " + id + ": unknown var '" + k + "' (known: " + Object.keys(pr.defaults).join(", ") + ")");
    const num = (k, lo, hi) => { if (typeof v[k] !== "number" || !isFinite(v[k]) || v[k] < lo || v[k] > hi) throw new Error("E_PRIM_VAR " + id + ": " + k + " must be a number from " + lo + " to " + hi + ", got " + String(v[k])); };
    const cap = capOf(id);
    if (!Number.isInteger(v.count) || v.count < 1 || v.count > cap) throw new Error("E_PRIM_VAR " + id + ": count must be an integer from 1 to " + cap + " (a scene should stay under " + BUDGET_PARTICLES + " in total), got " + String(v.count));
    if (!Number.isInteger(v.seed)) throw new Error("E_PRIM_VAR " + id + ": seed must be an integer");
    num("at", 0, 3600); num("life", 0.1, 120); num("life_var", 0, 0.9); num("size", 0.5, 400); num("drag", 0, 20);
    num("gravity", -5000, 5000); num("wind", -3000, 3000);
    for (const k of ["speed", "spread", "angle", "sway", "emit_s", "trail", "grow", "opacity", "bokeh"]) if (k in v) {
      const r = { spread: [0, 360], angle: [-360, 360], speed: [0, 5000], sway: [0, 500], emit_s: [0, 60], trail: [0, 0.5], grow: [0.2, 10], opacity: [0, 1], bokeh: [0, 1] }[k];
      num(k, r[0], r[1]);
    }
    if (v.duration != null) num("duration", 0.1, 3600);
    if (v.mode !== "burst" && v.mode !== "stream") throw new Error("E_PRIM_VAR " + id + ": mode must be 'burst' or 'stream'");
    if ("origin" in v && !(Array.isArray(v.origin) && v.origin.length === 2 && v.origin.every((x) => typeof x === "number" && isFinite(x)))) throw new Error("E_PRIM_VAR " + id + ": origin must be [x, y] in percent of the canvas");
    if (!Array.isArray(v.colors) || !v.colors.length || v.colors.length > 8 || !v.colors.every((c) => typeof c === "string" && /^--[a-z0-9-]+$/.test(c))) throw new Error("E_PRIM_VAR " + id + ": colors must list 1 to 8 theme token names such as '--accent'");
    return v;
  }

  // ---- canvas, colours, sprites (browser only) ----
  function tokenColour(name) {
    const probe = document.createElement("span");
    probe.style.color = "var(" + name + ")";
    document.body.appendChild(probe);
    const c = getComputedStyle(probe).color;
    probe.remove();
    return c;
  }
  function sprite(colour, ring) {
    const s = 64, cv = document.createElement("canvas");
    cv.width = cv.height = s;
    const c = cv.getContext("2d");
    c.fillStyle = colour; c.fillRect(0, 0, s, s);
    c.globalCompositeOperation = "destination-in";
    const gr = c.createRadialGradient(s / 2, s / 2, 0, s / 2, s / 2, s / 2);
    if (ring) { gr.addColorStop(0, "rgba(0,0,0,0.55)"); gr.addColorStop(0.72, "rgba(0,0,0,0.7)"); gr.addColorStop(0.9, "rgba(0,0,0,0.9)"); gr.addColorStop(1, "rgba(0,0,0,0)"); }
    else { gr.addColorStop(0, "rgba(0,0,0,1)"); gr.addColorStop(0.45, "rgba(0,0,0,0.55)"); gr.addColorStop(1, "rgba(0,0,0,0)"); }
    c.fillStyle = gr; c.fillRect(0, 0, s, s);
    return cv;
  }
  function mount(target, id) {
    const el = P.one(target, id);
    let cv = el;
    if (el.tagName !== "CANVAS") {
      cv = document.createElement("canvas"); cv.className = "mp-fx"; cv.setAttribute("data-mosio-id", (el.getAttribute("data-mosio-id") || id) + "/fx");
      el.appendChild(cv);
    }
    const r = cv.getBoundingClientRect();
    const W = Math.round(r.width) || cv.width, H = Math.round(r.height) || cv.height;
    if (cv.width !== W) cv.width = W;
    if (cv.height !== H) cv.height = H;
    return { cv, W, H };
  }

  /** Draw the particles of one effect at scene time t onto ctx. Pure in (seed, vars, size, t): nothing carries over between calls. */
  function paint(id, v, ctx, W, H, t, res) {
    const pr = PRESETS[id], o = {}, U = H / 1080;
    ctx.save();
    if (pr.before) pr.before(ctx, v);
    for (let i = 0; i < v.count; i++) if (pr.make(v, i, t, W, H, U, o)) pr.draw(ctx, o, v, res);
    ctx.restore();
  }

  // Plain-array state for tests and tools (no canvas): one row per live particle.
  function sample(id, vars, W, H, t) {
    const pr = PRESETS[id], v = resolveVars(id, vars), o = {}, U = H / 1080, rows = [];
    for (let i = 0; i < v.count; i++) if (pr.make(v, i, t, W, H, U, o)) rows.push(Object.assign({ i }, o));
    return rows;
  }

  function install(id) {
    const pr = PRESETS[id];
    P.define(id, Object.assign({}, pr.defaults), (tl, target, vv) => {
      const v = resolveVars(id, vv);
      const { cv, W, H } = mount(target, id);
      const ctx = cv.getContext("2d");
      const colours = v.colors.map(tokenColour);
      const res = { colors: colours, sprites: colours.map((c) => [sprite(c, false), sprite(c, true)]) };
      const q = P.q;
      const end = q(v.at + (v.mode === "burst" ? v.emit_s + v.life * (1 + v.life_var) : (v.duration != null ? v.duration + v.life * (1 + v.life_var) : v.life)));
      // keep the timeline at least as long as the effect, so the slot is visible to the caller
      tl.to({}, { duration: Math.max(1 / P.fps(), end - q(v.at)) }, q(v.at));
      const draw = (t) => { ctx.setTransform(1, 0, 0, 1, 0, 0); ctx.clearRect(0, 0, W, H); paint(id, v, ctx, W, H, t, res); };
      if (typeof __mosio !== "undefined" && __mosio.onSeek) __mosio.onSeek(draw);
      else draw(0);
      return { at: q(v.at), end, entrance_end: q(v.at), exit_at: null, hold_s: Math.max(0, end - q(v.at)) };
    });
  }
  // each primitive file registers its own preset: `MosioPrims.particles.install("snow")`
  P.particles = { MAX_PARTICLES, BUDGET_PARTICLES, cap: capOf, rand, axis, sample, resolveVars, install, presets: () => Object.keys(PRESETS) };
})(window.MosioPrims);
(function (P) {
  "use strict";
  P.particles.install("confetti-burst");
})(window.MosioPrims);
(function (P) {
  "use strict";
  P.particles.install("sparks");
})(window.MosioPrims);
