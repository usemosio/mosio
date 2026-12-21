/* mosio-prims bundle: arrow-draw, bar-chart-reveal, before-after-wipe, blur-in, blur-swap, bundle-builder, chat-review-typed, clip-reveal, confetti-burst, confetti-rain, count-up, cta-lockup, cursor-click, device-frame, dip-to-color, dust-drift, fade, flash-sale-burst, focus-box, glass-price-card, glitch-cut, highlight-sweep, hud-viewfinder, impact-burst, indonesia-map, iris, ken-burns, letter-cascade, line-draw, lower-third, loyalty-stamp-card, mask-reveal, menu-price-board, nested-zoom-words, notification-stack, open-sign-flip, order-tracker, payment-methods-row, per-word-rise, pop, price-drop, product-callouts, product-grid-reveal, qr-pay-scan, rating-summary, receipt-print, review-card-stack, ring-progress, rise, scroll-menu-phone, shape-wipe, slide, slot-machine-roll, smoke-puff, snow, sparks, split-reveal, split-screen, split-screen-compare, stat-counter, step-explainer, stick-figure, store-location-pin, title-card, typewriter, underline-draw, variant-picker, voucher-ticket, whip-pan, word-swap, zoom-through, zoom-to */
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
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  const TONE = { accent: "var(--accent)", main: "var(--main)", text: "var(--text)" };
  // root = a full-frame layer holding [data-mp=label] (the words, placed by you). The primitive adds an SVG with a curved
  // leader line from the label to the `to` element and an arrowhead. Aiming follows cursor-click `press`: the target's box
  // is measured once the fonts have loaded (P.afterFonts), at the moment the line starts to draw. By default the line leaves the label's edge
  // that faces the target and stops `gap` short of the target's edge that faces the label; `from_at` / `to_at`
  // ([fx, fy] fractions of each box) pin the ends instead. Lengths scale with --fs-body.
  P.define("arrow-draw", Object.assign({}, C, { to: null, to_at: null, from_at: null, gap: 0.3, curve: 0.18, head: true, tone: "accent", draw_s: 0.7 }), (tl, target, v) => {
    const id = "arrow-draw";
    if (!v.to) throw new Error("E_PRIM_VAR arrow-draw: give 'to' (a selector for the element the arrow points at)");
    P.oneOf(id, "tone", v.tone, Object.keys(TONE));
    P.num(id, "curve", v.curve, -0.6, 0.6); P.num(id, "gap", v.gap, 0, 3); P.num(id, "draw_s", v.draw_s, 0.2, 3);
    if (v.to_at != null) P.pair(id, "to_at", v.to_at);
    if (v.from_at != null) P.pair(id, "from_at", v.from_at);
    const root = P.one(target, id), label = P.part(root, "label", true), dest = P.one(v.to, "arrow-draw to");
    const p = P.plan(v, 0.3 + v.draw_s + 0.15, { hold: P.readTime(P.countWords([label])) });
    const k = p.k, f = (x) => Math.max(P.frames(1), P.q(x * k));
    const t0 = P.q(p.at + 0.3 * k), td = f(v.draw_s);
    const res = Object.assign({}, p.result, { from_px: null, to_px: null });   // filled in once the ends are measured
    P.afterFonts(() => {
      const W = root.offsetWidth, H = root.offsetHeight, fs = P.tokenPx(root, "fs-body") || 48;
      const L = P.boxAt(tl, label, root, t0), T = P.boxAt(tl, dest, root, t0);
      const ctr = (b) => [b.x + b.w / 2, b.y + b.h / 2];
      // where the ray from the centre of box b towards point q leaves b
      const edge = (b, q) => {
        const c = ctr(b), dx = q[0] - c[0], dy = q[1] - c[1];
        const s = Math.min(dx ? b.w / 2 / Math.abs(dx) : Infinity, dy ? b.h / 2 / Math.abs(dy) : Infinity);
        return isFinite(s) ? [c[0] + dx * s, c[1] + dy * s] : c;
      };
      const at = (b, fr) => [b.x + b.w * fr[0], b.y + b.h * fr[1]];
      let a = v.from_at ? at(L, v.from_at) : edge(L, ctr(T));
      let z = v.to_at ? at(T, v.to_at) : edge(T, a);
      if (!v.from_at) a = edge(L, z);
      const g = v.gap * fs, d0 = [z[0] - a[0], z[1] - a[1]], len = Math.hypot(d0[0], d0[1]) || 1, u = [d0[0] / len, d0[1] / len];
      if (len < Math.max(3 * g, fs)) throw new Error("E_PRIM_VAR arrow-draw: the label and the target are too close for an arrow (" + Math.round(len) + "px apart)");
      a = [a[0] + u[0] * g, a[1] + u[1] * g]; z = [z[0] - u[0] * g, z[1] - u[1] * g];
      const L2 = len - 2 * g, c = [(a[0] + z[0]) / 2 - u[1] * v.curve * L2, (a[1] + z[1]) / 2 + u[0] * v.curve * L2];
      const hs = 0.42 * fs, tan = [z[0] - c[0], z[1] - c[1]], tn = Math.hypot(tan[0], tan[1]) || 1;
      const end = v.head ? [z[0] - (tan[0] / tn) * hs * 0.6, z[1] - (tan[1] / tn) * hs * 0.6] : z;
      const r1 = (x) => Math.round(x * 10) / 10, pt = (q) => r1(q[0]) + " " + r1(q[1]);
      const svg = P.tagId(P.svg("svg", { class: "mp-arrow-svg", "data-mp": "line", viewBox: "0 0 " + W + " " + H }, root), root, "line");
      svg.style.setProperty("--mp-tone", TONE[v.tone]);
      const shaft = P.svg("path", { class: "mp-arrow-shaft", pathLength: "1", "stroke-dasharray": "1 2", d: "M" + pt(a) + " Q" + pt(c) + " " + pt(end) }, svg);
      tl.fromTo(label, { opacity: 0, yPercent: 25 }, { opacity: 1, yPercent: 0, duration: f(0.3), ease: E.land }, p.at);
      gsap.set(svg, { opacity: 0 });
      P.setAt(tl, svg, { opacity: 1 }, t0);
      tl.fromTo(shaft, { attr: { "stroke-dashoffset": 1 } }, { attr: { "stroke-dashoffset": 0 }, duration: td, ease: E.move }, t0);
      if (v.head) {
        const deg = (Math.atan2(tan[1], tan[0]) * 180) / Math.PI;
        const hg = P.svg("g", { transform: "translate(" + r1(z[0]) + " " + r1(z[1]) + ") rotate(" + r1(deg) + ")" }, svg);
        const head = P.tagId(P.svg("path", { class: "mp-arrow-head", d: "M0 0 L" + r1(-hs) + " " + r1(-hs * 0.55) + " L" + r1(-hs) + " " + r1(hs * 0.55) + " Z" }, hg), root, "head");
        gsap.set(head, { transformOrigin: "100% 50%" });
        tl.fromTo(head, { opacity: 0, scale: 0.3 }, { opacity: 1, scale: 1, duration: f(0.15), ease: E.overshoot }, P.q(t0 + td * 0.9));
      }
      if (p.exitOn) tl.fromTo([label, svg], { opacity: 1 }, { opacity: 0, duration: p.exitDur, ease: E.launch, immediateRender: false }, p.exitAt);
      res.from_px = a.map(r1); res.to_px = z.map(r1);
    });
    return res;
  });
})(window.MosioPrims);
(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  // root holds .mp-bar elements with style="--v:NN" (0-100, share of the tallest bar), each with
  // [data-mp=fill], optional [data-mp=value] and [data-mp=label]. Bars grow from the baseline in sequence, then
  // their values and labels fade in. The value text is written in the HTML (the final number).
  P.define("bar-chart-reveal", Object.assign({}, C, { stagger: 0.1 }), (tl, target, v) => {
    const root = P.one(target, "bar-chart-reveal");
    const bars = Array.from(root.querySelectorAll(".mp-bar"));
    if (!bars.length) throw new Error("E_PRIM_PART bar-chart-reveal: no .mp-bar elements inside the root");
    const fills = bars.map((b) => P.part(b, "fill", true)), vals = bars.map((b) => P.part(b, "value")).filter(Boolean), labs = bars.map((b) => P.part(b, "label")).filter(Boolean);
    const p = P.plan(v, 0.8, { n: bars.length, stagger: v.stagger, hold: 1.5 });
    tl.fromTo(labs, { opacity: 0 }, { opacity: 1, duration: Math.max(P.frames(1), P.q(0.4 * p.k)), ease: E.land, stagger: p.stag }, p.at);
    tl.fromTo(fills, { scaleY: 0.05 }, { scaleY: 1, duration: p.dur, ease: E.land, stagger: p.stag }, p.at);
    tl.fromTo(vals, { opacity: 0, yPercent: 30 }, { opacity: 1, yPercent: 0, duration: Math.max(P.frames(1), P.q(0.4 * p.k)), ease: E.land, stagger: p.stag }, P.q(p.at + p.dur * 0.6));
    if (p.exitOn) tl.fromTo(root, { opacity: 1 }, { opacity: 0, duration: p.exitDur, ease: E.launch, immediateRender: false }, p.exitAt);
    return p.result;
  });
})(window.MosioPrims);
(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  // root = an empty box (.mp-com). Two drawn panels (a plain jar, dull before and bright after) labelled `before_label` and
  // `after_label`. A divider handle sweeps from the before side across to the after side and settles at `settle` percent
  // from the left, while the two labels trade emphasis as it passes. The wipe is a clip-path set from one number, so any frame is exact.
  const JAR = '<rect x="35" y="14" width="30" height="9" rx="3" class="mp-baw-lid"/><rect x="28" y="22" width="44" height="58" rx="12" class="mp-baw-body"/><rect x="36" y="42" width="28" height="16" rx="4" class="mp-baw-tag"/>';
  P.define("before-after-wipe", Object.assign({}, C, { before_label: "Sebelum", after_label: "Sesudah", settle: 52 }), (tl, target, v) => {
    const id = "before-after-wipe";
    P.str(id, "before_label", v.before_label, 16); P.str(id, "after_label", v.after_label, 16); P.int(id, "settle", v.settle, 20, 80);
    const root = P.one(target, id), wrap = P.tagId(P.el("div", "mp-baw", root), root, "compare");
    const B = P.el("div", "mp-baw-b", wrap), A = P.el("div", "mp-baw-a", wrap);
    for (const e of [B, A]) P.svg("svg", { viewBox: "0 0 100 100", class: "mp-baw-art" }, e).innerHTML = JAR;
    const h = P.el("div", "mp-baw-h", wrap); P.el("i", "", h);
    const pb = P.el("div", "mp-baw-pb", wrap, v.before_label), pa = P.el("div", "mp-baw-pa", wrap, v.after_label);
    const p = P.plan(v, 3.6, { hold: 1.2 }), s = P.sched(p), st = { x: 97 };
    const draw = () => {
      A.style.clipPath = "inset(0 0 0 " + st.x + "%)"; h.style.left = st.x + "%";
      const k = Math.min(1, Math.max(0, st.x / 100));
      pb.style.opacity = (0.35 + 0.65 * k).toFixed(3); pb.style.transform = "scale(" + (0.92 + 0.08 * k).toFixed(3) + ")";
      pa.style.opacity = (0.35 + 0.65 * (1 - k)).toFixed(3); pa.style.transform = "scale(" + (0.92 + 0.08 * (1 - k)).toFixed(3) + ")";
    };
    draw();
    tl.fromTo(h, { opacity: 0 }, { opacity: 1, duration: s.d(0.4), ease: E.land }, s.t(0.1));
    tl.fromTo(st, { x: 97 }, { x: 4, duration: s.d(1.5), ease: E.move, immediateRender: false, onUpdate: draw }, s.t(0.7));
    tl.to(st, { x: v.settle, duration: s.d(1.1), ease: E.land, immediateRender: false, onUpdate: draw }, s.t(2.5));
    P.exitFade(tl, p, wrap);
    return p.result;
  });
})(window.MosioPrims);
(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  P.define("blur-in", Object.assign({}, C, { blur_px: 16, stagger: 0.09 }), (tl, target, v) => {
    const els = P.all(target);
    const p = P.plan(v, 0.7, { n: els.length, stagger: v.stagger });
    const b = (x) => "blur(" + x + "px)";
    tl.fromTo(els, { opacity: 0, filter: b(v.blur_px) }, { opacity: 1, filter: b(0), duration: p.dur, ease: E.land, stagger: p.stag }, p.at);
    if (p.exitOn) tl.fromTo(els, { opacity: 1, filter: b(0) }, { opacity: 0, filter: b(v.blur_px), duration: p.exitDur, ease: E.launch, immediateRender: false }, p.exitAt);
    return p.result;
  });
})(window.MosioPrims);
(function (P) {
  "use strict";
  const T = { at: 0, duration: null, motion: null };
  const E = P.EASE;
  // `from` blurs out, `to` focuses in, overlapping slightly in the middle.
  P.define("blur-swap", Object.assign({}, T, { from: null, to: null, mode: "between", blur_px: 24 }), (tl, target, v) => {
    const p = P.plan(v, 0.8, { noExit: true, hold: 0 });
    const A = v.from ? P.one(v.from, "blur-swap from") : null, B = v.to ? P.one(v.to, "blur-swap to") : null;
    if (v.mode !== "in" && !A) throw new Error("E_PRIM_VAR blur-swap: mode " + v.mode + " needs 'from'");
    if (v.mode !== "out" && !B) throw new Error("E_PRIM_VAR blur-swap: mode " + v.mode + " needs 'to'");
    const b = (x) => "blur(" + x + "px)";
    const half = P.q(p.dur * 0.55);
    if (A && v.mode !== "in") { A.style.zIndex = 2; tl.fromTo(A, { opacity: 1, filter: b(0) }, { opacity: 0, filter: b(v.blur_px), duration: half, ease: E.launch }, p.at); }
    if (B && v.mode !== "out") { B.style.zIndex = 1; tl.fromTo(B, { opacity: 0, filter: b(v.blur_px) }, { opacity: 1, filter: b(0), duration: half, ease: E.land }, v.mode === "in" ? p.at : P.q(p.at + p.dur - half)); }
    return p.result;
  });
})(window.MosioPrims);
(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  // Generic product glyphs (cup, bun, cookie, jar): drawn with currentColor, no brand marks.
  const GLYPH = [
    '<path d="M22 34h50l-5 44a8 8 0 0 1-8 7H35a8 8 0 0 1-8-7z"/><path d="M72 42h6a10 10 0 0 1 0 20h-9" fill="none" stroke="currentColor" stroke-width="6" stroke-linecap="round"/>',
    '<rect x="14" y="36" width="72" height="46" rx="20"/>',
    '<circle cx="50" cy="58" r="38"/>',
    '<rect x="24" y="30" width="52" height="12" rx="5"/><rect x="20" y="42" width="60" height="46" rx="12"/>',
  ];
  const PRODUCTS = [{ name: "Kopi susu", price: 18000 }, { name: "Roti bakar", price: 15000 }, { name: "Cookies", price: 12000 }];
  // root = an empty box (.mp-com). 2 to 4 product tiles drop one by one into a box, `drop_gap` apart; the total counts up with each
  // landing (whole rupiah) and a saving badge stamps on at the end, after which the total falls by the saving.
  P.define("bundle-builder", Object.assign({}, C, { title: "Paket Hemat", products: PRODUCTS, total_label: "Total", saving: 15000, saving_label: "Hemat", drop_gap: 0.7 }), (tl, target, v) => {
    const id = "bundle-builder";
    P.str(id, "title", v.title, 28); P.str(id, "total_label", v.total_label, 20); P.str(id, "saving_label", v.saving_label, 16);
    P.int(id, "saving", v.saving, 0, 1e9); P.num(id, "drop_gap", v.drop_gap, 0.4, 1.4);
    const list = P.objs(id, "products", v.products, 2, 4), n = list.length;
    list.forEach((r, i) => { P.str(id, "products[" + i + "].name", r.name, 22); P.int(id, "products[" + i + "].price", r.price, 0, 1e9); });
    const sum = list.reduce((a, r) => a + r.price, 0);
    if (v.saving > sum) throw new Error("E_PRIM_VAR " + id + ": saving (" + v.saving + ") must not exceed the sum of the prices (" + sum + ")");
    const rnd = P.rng(9), root = P.one(target, id), wrap = P.tagId(P.el("div", "mp-bnd", root), root, "bundle");
    const top = P.el("div", "mp-bnd-top", wrap); P.el("div", "mp-bnd-tl", top, v.total_label);
    const total = P.tagId(P.el("div", "mp-bnd-total", top, P.rp(0)), root, "total");
    const stage = P.el("div", "mp-bnd-stage", wrap); P.el("div", "mp-bnd-back", stage);
    const tiles = list.map((r, i) => {
      const t = P.el("div", "mp-bnd-tile" + (n > 3 ? " is-4" : ""), stage); t.style.width = 100 / n - 3 + "%"; t.style.left = (i * 100) / n + 1.5 + "%";
      P.el("div", "mp-bnd-tn", t, r.name); P.el("div", "mp-bnd-tp", t, P.rp(r.price));
      P.svg("svg", { viewBox: "0 0 100 100" }, t).innerHTML = GLYPH[i % 4];
      return { el: t, rot: Math.round((rnd() - 0.5) * 50) / 10 };
    });
    const front = P.el("div", "mp-bnd-front", stage); P.el("span", "", front, v.title);
    const badge = v.saving ? P.tagId(P.el("div", "mp-bnd-badge", stage, v.saving_label + " " + P.rp(v.saving)), root, "badge") : null;
    const g = v.drop_gap, t0 = 0.9, last = t0 + (n - 1) * g + 0.72, tb = last + 0.15;
    const p = P.plan(v, v.saving ? tb + 1.2 : tb + 0.4, { hold: 1.2 }), s = P.sched(p);
    const show = (x) => { total.textContent = P.rp(x); };
    tl.fromTo(top, { opacity: 0, yPercent: -20 }, { opacity: 1, yPercent: 0, duration: s.d(0.5), ease: E.land }, s.t(0.1));
    tl.fromTo(stage.querySelectorAll(".mp-bnd-back,.mp-bnd-front"), { opacity: 0, yPercent: 30 }, { opacity: 1, yPercent: 0, duration: s.d(0.55), ease: E.land }, s.t(0.2));
    let cum = 0;
    tiles.forEach((o, i) => {
      const t = t0 + i * g, d = 0.42, from = cum, st = { v: from }; cum += list[i].price;
      tl.fromTo(o.el, { yPercent: -420, rotation: o.rot * 4 }, { yPercent: 0, rotation: o.rot, duration: s.d(d), ease: E.launch }, s.t(t));
      tl.fromTo(o.el, { opacity: 0 }, { opacity: 1, duration: s.d(0.06) }, s.t(t));
      tl.to(o.el, { yPercent: -5, duration: s.d(0.11), ease: E.land, immediateRender: false }, s.t(t + d));
      tl.to(o.el, { yPercent: 0, duration: s.d(0.11), ease: E.launch, immediateRender: false }, s.t(t + d + 0.11));
      tl.fromTo(st, { v: from }, { v: cum, duration: s.d(0.35), ease: E.land, immediateRender: false, onUpdate: () => show(st.v) }, s.t(t + d - 0.05));
    });
    if (badge) {
      const c2 = { v: sum };
      tl.fromTo(badge, { scale: 2.2, opacity: 0, rotation: -14 }, { scale: 1, opacity: 1, rotation: -6, duration: s.d(0.22), ease: E.launch }, s.t(tb));
      tl.fromTo(c2, { v: sum }, { v: sum - v.saving, duration: s.d(0.8), ease: E.move, immediateRender: false, onUpdate: () => show(c2.v) }, s.t(tb + 0.3));
    }
    P.exitFade(tl, p, wrap);
    return p.result;
  });
})(window.MosioPrims);
(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  const STAR = "M12 2l2.9 6.6 7.1.6-5.4 4.7 1.6 7L12 17.3 5.8 20.9l1.6-7L2 9.2l7.1-.6z";
  // root = an empty box (.mp-com). A heading, a customer (avatar, name, note), and a chat bubble that shows three bouncing dots and then
  // types the `review` one letter per step (words stay whole at line breaks). An optional reply bubble, a star row with a score line and
  // a call-to-action pill follow. The typing speed is capped so the review always takes at most 3.2 s.
  P.define("chat-review-typed", Object.assign({}, C, {
    headline_lead: "Kata mereka tentang", subject: "Kue Rumahan Bunda", customer_name: "Bu Sari", customer_note: "pelanggan sejak 2023",
    review: "Kue lapisnya lembut banget, anak-anak sampai rebutan. Minggu depan pesan lagi ya!", reply: "Terima kasih, Bu Sari! Ditunggu pesanannya", score_text: "4,9 dari 1.200+ ulasan", cta: "Pesan: 0812-3456-7890",
  }), (tl, target, v) => {
    const id = "chat-review-typed";
    P.str(id, "headline_lead", v.headline_lead, 32); P.str(id, "subject", v.subject, 32); P.str(id, "customer_name", v.customer_name, 24); P.str(id, "customer_note", v.customer_note, 32);
    P.str(id, "review", v.review, 140); P.str(id, "reply", v.reply, 60); P.str(id, "score_text", v.score_text, 32); P.str(id, "cta", v.cta, 32);
    if (!v.review.trim()) throw new Error("E_PRIM_VAR " + id + ": review must not be empty");
    const root = P.one(target, id), wrap = P.tagId(P.el("div", "mp-crt", root), root, "chat");
    const head = P.el("div", "mp-crt-head", wrap); P.el("span", "", head, v.headline_lead); P.el("b", "", head, v.subject);
    const who = P.el("div", "mp-crt-who", wrap); P.el("i", "", who, Array.from(v.customer_name || "?")[0].toUpperCase());
    const wt = P.el("div", "", who); P.el("span", "mp-crt-name", wt, v.customer_name); if (v.customer_note) P.el("span", "mp-crt-note", wt, v.customer_note);
    const b1 = P.tagId(P.el("div", "mp-crt-b1", wrap), root, "review"), typing = P.el("div", "mp-crt-typing", b1), dots = [0, 1, 2].map(() => P.el("i", "", typing)), text = P.el("div", "mp-crt-text", b1);
    v.review.split(" ").forEach((w, wi) => { if (wi) text.appendChild(g_text(" ")); const nw = P.el("span", "mp-crt-nw", text); for (const ch of Array.from(w)) P.el("span", "mp-crt-ch", nw, ch); });
    function g_text(t) { return window.document.createTextNode(t); }
    const chars = Array.from(text.querySelectorAll(".mp-crt-ch")), b2 = v.reply ? P.el("div", "mp-crt-b2", wrap, v.reply) : null;
    const rating = v.score_text ? P.el("div", "mp-crt-rating", wrap) : null; let stars = [], score = null;
    if (rating) { const sr = P.el("div", "mp-crt-stars", rating); stars = [0, 1, 2, 3, 4].map(() => { const sv = P.svg("svg", { viewBox: "0 0 24 24" }, sr); P.svg("path", { d: STAR }, sv); return sv; }); score = P.el("span", "mp-crt-score", rating, v.score_text); }
    const cta = v.cta ? P.el("div", "mp-crt-cta", wrap, v.cta) : null;
    const per = Math.max(P.frames(1), Math.min(0.035, 3.2 / chars.length)), T0 = 2.55, T1 = T0 + chars.length * per, TS = T1 + (v.reply ? 1.5 : 0.7), TC = TS + (v.score_text ? 1.4 : 0);
    const p = P.plan(v, TC + (v.cta ? 1.2 : 0.4), { hold: 1.2 }), s = P.sched(p);
    gsap.set(chars, { opacity: 0 });
    tl.fromTo(head, { yPercent: 60, opacity: 0 }, { yPercent: 0, opacity: 1, duration: s.d(0.7), ease: E.land }, s.t(0.2));
    tl.fromTo(who, { xPercent: -30, opacity: 0 }, { xPercent: 0, opacity: 1, duration: s.d(0.5), ease: E.land }, s.t(0.8));
    tl.fromTo(b1, { scale: 0.6, opacity: 0, transformOrigin: "0% 0%" }, { scale: 1, opacity: 1, duration: s.d(0.45), ease: E.land }, s.t(1.1));
    tl.fromTo(dots, { yPercent: 0 }, { yPercent: -90, duration: s.d(0.2), yoyo: true, repeat: 5, ease: "sine.inOut", stagger: s.d(0.1), immediateRender: false }, s.t(1.3));
    tl.fromTo(typing, { opacity: 1 }, { opacity: 0, duration: s.d(0.15), immediateRender: false }, s.t(2.5));
    tl.fromTo(chars, { opacity: 0 }, { opacity: 1, duration: P.frames(1), ease: E.land, stagger: per * p.k, immediateRender: false }, s.t(T0));
    if (b2) tl.fromTo(b2, { xPercent: 30, opacity: 0 }, { xPercent: 0, opacity: 1, duration: s.d(0.5), ease: E.land }, s.t(T1 + 0.5));
    if (rating) {
      tl.fromTo(stars, { scale: 0.6, opacity: 0 }, { scale: 1, opacity: 1, duration: s.d(0.45), ease: E.land, stagger: s.d(0.14) }, s.t(TS));
      tl.fromTo(score, { yPercent: 40, opacity: 0 }, { yPercent: 0, opacity: 1, duration: s.d(0.5), ease: E.land }, s.t(TS + 0.9));
    }
    if (cta) {
      tl.fromTo(cta, { yPercent: 200, opacity: 0 }, { yPercent: 0, opacity: 1, duration: s.d(0.7), ease: E.land }, s.t(TC));
      tl.to(cta, { scale: 1.04, duration: s.d(0.5), yoyo: true, repeat: 1, ease: "sine.inOut", immediateRender: false }, s.t(TC + 0.9));
    }
    P.exitFade(tl, p, wrap);
    return p.result;
  });
})(window.MosioPrims);
(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  // inset(top right bottom left): the clipped side is the one the reveal starts from
  const INSET = { left: "inset(0% 100% 0% 0%)", right: "inset(0% 0% 0% 100%)", top: "inset(0% 0% 100% 0%)", bottom: "inset(100% 0% 0% 0%)" };
  const OPEN = "inset(0% 0% 0% 0%)";
  P.define("clip-reveal", Object.assign({}, C, { from: "left", stagger: 0.09 }), (tl, target, v) => {
    if (!INSET[v.from]) throw new Error("E_PRIM_VAR clip-reveal: from must be left, right, top or bottom");
    const els = P.all(target);
    const p = P.plan(v, 0.8, { n: els.length, stagger: v.stagger });
    tl.fromTo(els, { clipPath: INSET[v.from] }, { clipPath: OPEN, duration: p.dur, ease: E.land, stagger: p.stag }, p.at);
    if (p.exitOn) tl.fromTo(els, { clipPath: OPEN }, { clipPath: INSET[v.from], duration: p.exitDur, ease: E.launch, immediateRender: false }, p.exitAt);
    return p.result;
  });
})(window.MosioPrims);
(function (P) {
  "use strict";
  P.particles.install("confetti-burst");
})(window.MosioPrims);
(function (P) {
  "use strict";
  P.particles.install("confetti-rain");
})(window.MosioPrims);
(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS;
  // The element's text is the FINAL value in the HTML; the primitive draws the count from `from` to it.
  P.define("count-up", Object.assign({}, C, { from: 0, to: null, decimals: null, separator: "" }), (tl, target, v) => {
    const el = P.one(target, "count-up");
    const txt = el.textContent.trim();
    const to = v.to != null ? v.to : parseFloat(txt.replace(/[^0-9.\-]/g, ""));
    if (!isFinite(to)) throw new Error("E_PRIM_VAR count-up: no number to count to (set 'to' or write the final number in the element)");
    const dec = v.decimals != null ? v.decimals : ((txt.split(".")[1] || "").replace(/\D/g, "").length);
    const p = P.plan(v, 1.4, { noExit: true });
    P.countTween(tl, el, Object.assign({}, v, { to, decimals: dec }), p, p.at);
    return p.result;
  });
})(window.MosioPrims);
(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  // root holds [data-mp=headline], [data-mp=button] (required) and an optional [data-mp=sub] (url, handle).
  // Headline words rise, the button pops, the sub line fades in. Default hold after landing is >= 1.5 s.
  P.define("cta-lockup", Object.assign({}, C, { hold_min_s: 1.5 }), (tl, target, v) => {
    const root = P.one(target, "cta-lockup");
    const head = P.part(root, "headline", true), btn = P.part(root, "button", true), sub = P.part(root, "sub");
    const words = P.split(head, "words");
    for (const m of head.querySelectorAll(".mp-m")) m.style.overflow = "visible";
    const st = P.RULES.wordStaggerS, headT = 0.5 + st * (words.length - 1);
    const natural = headT + 0.15 + 0.5 + (sub ? 0.3 : 0);
    const p = P.plan(v, natural, { hold: Math.max(v.hold_min_s, P.readTime(P.countWords([head]))) });
    const s = p.k, f = (x) => Math.max(P.frames(1), P.q(x * s));
    tl.fromTo(words, { opacity: 0, yPercent: 50 }, { opacity: 1, yPercent: 0, duration: f(0.5), ease: E.land, stagger: st * s }, p.at);
    const tb = P.q(p.at + (headT + 0.15) * s);
    tl.fromTo(btn, { opacity: 0, scale: 0.8 }, { opacity: 1, scale: 1, duration: f(0.5), ease: E.overshoot }, tb);
    if (sub) tl.fromTo(sub, { opacity: 0 }, { opacity: 1, duration: f(0.4), ease: E.land }, P.q(tb + 0.3 * s));
    if (p.exitOn) tl.fromTo(root, { opacity: 1 }, { opacity: 0, duration: p.exitDur, ease: E.launch, immediateRender: false }, p.exitAt);
    return p.result;
  });
})(window.MosioPrims);
(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  // root = a full-frame layer holding [data-mp=cursor] and optional [data-mp=ripple].
  // The click point is the centre of the `press` element (or press_at, a [fx, fy] fraction of its box), measured once the fonts have
  // loaded (P.afterFonts), at the moment of the click: transforms, percentages and grid on the button are all included. Without `press`, `to` ([x, y],
  // percent of the layer) is the click point. The cursor's tip (`hotspot`, a fraction of the cursor box) lands on that point, and the
  // ripple is centred on it.
  P.define("cursor-click", Object.assign({}, C, { from: [15, 85], to: null, press: null, press_at: [0.5, 0.5], hotspot: [0.125, 0.083], travel_s: 0.9 }), (tl, target, v) => {
    const root = P.one(target, "cursor-click");
    const cur = P.part(root, "cursor", true), rip = P.part(root, "ripple");
    const p = P.plan(v, v.travel_s + 0.45, { hold: 0.8 });
    const k = p.k, f = (x) => Math.max(P.frames(1), P.q(x * k));
    const tm = P.q(p.at + 0.15 * k), tc = P.q(tm + f(v.travel_s));
    if (!v.press && !v.to) throw new Error("E_PRIM_VAR cursor-click: give 'press' (a selector) or 'to' ([x, y] percent)");
    const press = v.press ? P.one(v.press, "cursor-click press") : null;
    const res = Object.assign({}, p.result, { point_px: null });   // point_px is filled in once the click point is measured
    P.afterFonts(() => {
      const W = root.offsetWidth, H = root.offsetHeight;
      let pt;
      if (press) {
        const b = P.boxAt(tl, press, root, tc);
        pt = [b.x + b.w * v.press_at[0], b.y + b.h * v.press_at[1]];
      } else pt = [(v.to[0] / 100) * W, (v.to[1] / 100) * H];
      const px = (xy) => ({ left: xy[0] + "px", top: xy[1] + "px" });
      const start = [(v.from[0] / 100) * W, (v.from[1] / 100) * H];
      gsap.set(cur, Object.assign({ transformOrigin: v.hotspot[0] * 100 + "% " + v.hotspot[1] * 100 + "%", xPercent: -v.hotspot[0] * 100, yPercent: -v.hotspot[1] * 100 }, px(start)));
      tl.fromTo(cur, { opacity: 0 }, { opacity: 1, duration: f(0.25), ease: E.land }, p.at);
      tl.fromTo(cur, px(start), Object.assign({ duration: f(v.travel_s), ease: E.move, immediateRender: false }, px(pt)), tm);
      tl.fromTo(cur, { scale: 1 }, { scale: 0.85, duration: P.frames(3), ease: E.launch, immediateRender: false, yoyo: true, repeat: 1 }, tc);
      if (rip) {
        rip.style.left = pt[0] + "px"; rip.style.top = pt[1] + "px";
        tl.fromTo(rip, { opacity: 0.8, scale: 0.2 }, { opacity: 0, scale: 1.8, duration: f(0.5), ease: E.land }, tc);
      }
      if (press) tl.fromTo(P.all(v.press), { scale: 1 }, { scale: 0.95, duration: P.frames(3), ease: E.launch, immediateRender: false, yoyo: true, repeat: 1 }, tc);
      if (p.exitOn) tl.fromTo(cur, { opacity: 1 }, { opacity: 0, duration: p.exitDur, ease: E.launch, immediateRender: false }, p.exitAt);
      res.point_px = pt.map((x) => Math.round(x * 10) / 10);
    });
    return res;
  });
})(window.MosioPrims);
(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  // Outer width / height of each device (the screen keeps a common ratio: phone 9:19.5, laptop and browser 16:10).
  const ASPECT = { phone: 0.48, laptop: 1.64, browser: 1.46 };
  // root = .mp-device holding [data-mp=screen] (put the screenshot or footage inside: an <img>/<video class="mp-media">,
  // or any markup). The primitive sizes the device to the frame: the largest box of the device's shape that fits `fill`
  // of the safe area (the frame inside --margin), centred on `place` ([x, y] percent of the frame) and pushed back inside
  // the safe area if needed. The chrome (bezel, notch, title bar, hinge) is CSS (prim.css), scaled by the device width.
  // Then the device rises into place.
  P.define("device-frame", Object.assign({}, C, { device: "browser", fill: 0.9, place: [50, 50] }), (tl, target, v) => {
    const id = "device-frame";
    P.oneOf(id, "device", v.device, Object.keys(ASPECT));
    P.num(id, "fill", v.fill, 0.2, 1); P.pair(id, "place", v.place);
    const root = P.one(target, id);
    P.part(root, "screen", true);
    const frame = root.offsetParent || root.parentElement;
    if (!frame) throw new Error("E_PRIM_TARGET device-frame: the device needs a positioned parent (the frame)");
    const FW = frame.offsetWidth, FH = frame.offsetHeight, m = P.tokenPx(root, "margin");
    const aw = Math.max(1, FW - 2 * m) * v.fill, ah = Math.max(1, FH - 2 * m) * v.fill, ar = ASPECT[v.device];
    const w = Math.round(Math.min(aw, ah * ar)), h = Math.round(w / ar);
    const cx = Math.min(FW - m - w / 2, Math.max(m + w / 2, (v.place[0] / 100) * FW)), cy = Math.min(FH - m - h / 2, Math.max(m + h / 2, (v.place[1] / 100) * FH));
    for (const d of Object.keys(ASPECT)) root.classList.toggle("mp-device--" + d, d === v.device);
    root.style.setProperty("--mp-dw", w + "px");
    gsap.set(root, { position: "absolute", width: w, height: h, left: Math.round(cx - w / 2), top: Math.round(cy - h / 2) });
    const p = P.plan(v, 0.7, { hold: 1.6 });
    tl.fromTo(root, { opacity: 0, yPercent: 8, scale: 0.96 }, { opacity: 1, yPercent: 0, scale: 1, duration: p.dur, ease: E.land }, p.at);
    if (p.exitOn) tl.fromTo(root, { opacity: 1, yPercent: 0 }, { opacity: 0, yPercent: 6, duration: p.exitDur, ease: E.launch, immediateRender: false }, p.exitAt);
    return Object.assign({}, p.result, { box_px: [Math.round(cx - w / 2), Math.round(cy - h / 2), w, h] });
  });
})(window.MosioPrims);
(function (P) {
  "use strict";
  const T = { at: 0, duration: null, motion: null };
  const E = P.EASE;
  const TOKENS = ["bg", "main", "accent", "text"];
  // A full-frame overlay in a theme colour fades in over `from`, the layers swap behind it, then it fades out.
  // mode "out": ends fully covered; mode "in": starts covered. Out + in span a hard scene cut.
  P.define("dip-to-color", Object.assign({}, T, { from: null, to: null, mode: "between", color: "bg", id: "dip" }), (tl, target, v) => {
    if (TOKENS.indexOf(v.color) < 0) throw new Error("E_PRIM_VAR dip-to-color: color must be one of " + TOKENS.join(", "));
    const p = P.plan(v, 0.7, { noExit: true, hold: 0 });
    const A = v.from ? P.one(v.from, "dip-to-color from") : null, B = v.to ? P.one(v.to, "dip-to-color to") : null;
    const ov = document.createElement("div");
    ov.className = "mp-dip"; ov.style.background = "var(--" + v.color + ")"; ov.setAttribute("data-mosio-id", v.id);
    document.body.appendChild(ov);
    const h = P.q(p.dur / 2);
    if (v.mode === "in") {
      tl.fromTo(ov, { opacity: 1 }, { opacity: 0, duration: p.dur, ease: E.land }, p.at);
    } else if (v.mode === "out") {
      tl.fromTo(ov, { opacity: 0 }, { opacity: 1, duration: p.dur, ease: E.launch }, p.at);
    } else {
      if (!A || !B) throw new Error("E_PRIM_VAR dip-to-color: mode between needs 'from' and 'to'");
      const mid = P.q(p.at + h);
      tl.fromTo(ov, { opacity: 0 }, { opacity: 1, duration: h, ease: E.launch }, p.at);
      tl.fromTo(A, { autoAlpha: 1 }, { autoAlpha: 0, duration: 0.001, immediateRender: false }, mid);
      tl.fromTo(B, { autoAlpha: 0 }, { autoAlpha: 1, duration: 0.001, immediateRender: false }, mid);
      tl.fromTo(ov, { opacity: 1 }, { opacity: 0, duration: P.q(p.dur - h), ease: E.land, immediateRender: false }, mid);
    }
    return p.result;
  });
})(window.MosioPrims);
(function (P) {
  "use strict";
  P.particles.install("dust-drift");
})(window.MosioPrims);
(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  P.define("fade", Object.assign({}, C, { stagger: 0.09 }), (tl, target, v) => {
    const els = P.all(target);
    const p = P.plan(v, 0.5, { n: els.length, stagger: v.stagger });
    tl.fromTo(els, { opacity: 0 }, { opacity: 1, duration: p.dur, ease: E.land, stagger: p.stag }, p.at);
    if (p.exitOn) tl.fromTo(els, { opacity: 1 }, { opacity: 0, duration: p.exitDur, ease: E.launch, immediateRender: false }, p.exitAt);
    return p.result;
  });
})(window.MosioPrims);
(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  // root = an empty box (.mp-com). Two headline words stamp in, a big percent (1 to 99) pops with a short shake and a suffix slides in, and two
  // crossed ribbons run their repeated text in opposite directions (the run moves by exactly two repeats, a whole number of units, so the
  // loop has no jump). The headline and ribbons then leave and a deadline label and stamp land.
  P.define("flash-sale-burst", Object.assign({}, C, { word_1: "Flash", word_2: "Sale!", percent: 50, percent_suffix: "OFF", ribbon_1: "SEMUA MENU DISKON", ribbon_2: "SAMPAI MINGGU", deadline_label: "Berakhir", deadline: "Minggu, 23.59 WIB" }), (tl, target, v) => {
    const id = "flash-sale-burst";
    P.str(id, "word_1", v.word_1, 12); P.str(id, "word_2", v.word_2, 12); P.int(id, "percent", v.percent, 1, 99); P.str(id, "percent_suffix", v.percent_suffix, 8);
    P.str(id, "ribbon_1", v.ribbon_1, 28); P.str(id, "ribbon_2", v.ribbon_2, 28); P.str(id, "deadline_label", v.deadline_label, 16); P.str(id, "deadline", v.deadline, 28);
    const root = P.one(target, id), wrap = P.tagId(P.el("div", "mp-fsb", root), root, "burst");
    const bands = [v.ribbon_1, v.ribbon_2].map((t, k) => {
      const b = P.el("div", "mp-fsb-band is-" + (k + 1), wrap), run = P.el("div", "mp-fsb-run", b);
      for (let i = 0; i < 16; i++) P.el("span", "", run, t + "  •  ");
      return { b, run };
    });
    const head = P.el("div", "mp-fsb-head", wrap), words = [v.word_1, v.word_2].map((w) => P.el("span", "", head, w));
    const pw = P.el("div", "mp-fsb-pw", wrap), pct = P.tagId(P.el("span", "mp-fsb-pct", pw, v.percent + "%"), root, "percent"), off = v.percent_suffix ? P.el("span", "mp-fsb-off", pw, v.percent_suffix) : null;
    const label = v.deadline_label ? P.el("div", "mp-fsb-label", wrap, v.deadline_label) : null, stamp = P.el("div", "mp-fsb-stamp", wrap, v.deadline);
    const p = P.plan(v, 5.6, { hold: 1.2 }), s = P.sched(p);
    tl.fromTo(words, { scale: 2.6, opacity: 0 }, { scale: 1, opacity: 1, duration: s.d(0.45), ease: E.land, stagger: s.d(0.22) }, s.t(0.15));
    tl.fromTo(pct, { scale: 0.2, opacity: 0 }, { scale: 1, opacity: 1, duration: s.d(0.7), ease: E.overshoot }, s.t(0.6));
    tl.fromTo(pct, { xPercent: 0 }, { xPercent: 2, duration: s.d(0.05), yoyo: true, repeat: 9, ease: "sine.inOut", immediateRender: false }, s.t(1.3));
    if (off) tl.fromTo(off, { xPercent: 300, opacity: 0 }, { xPercent: 0, opacity: 1, duration: s.d(0.5), ease: E.land }, s.t(1.4));
    tl.fromTo(bands[0].b, { xPercent: -100 }, { xPercent: 0, duration: s.d(0.6), ease: E.land }, s.t(1.8));
    tl.fromTo(bands[1].b, { xPercent: 100 }, { xPercent: 0, duration: s.d(0.6), ease: E.land }, s.t(2.0));
    tl.fromTo(bands[0].run, { xPercent: 0 }, { xPercent: -12.5, duration: s.d(2.6), ease: E.move, immediateRender: false }, s.t(1.8));
    tl.fromTo(bands[1].run, { xPercent: -12.5 }, { xPercent: 0, duration: s.d(2.6), ease: E.move, immediateRender: false }, s.t(2.0));
    tl.to([bands[0].b, bands[1].b, head], { yPercent: -200, opacity: 0, duration: s.d(0.4), ease: E.launch, immediateRender: false }, s.t(4.2));
    if (label) tl.fromTo(label, { yPercent: 80, opacity: 0 }, { yPercent: 0, opacity: 1, duration: s.d(0.5), ease: E.land }, s.t(4.5));
    tl.fromTo(stamp, { scale: 1.4, opacity: 0 }, { scale: 1, opacity: 1, duration: s.d(0.45), ease: E.land }, s.t(4.7));
    P.exitFade(tl, p, wrap);
    return p.result;
  });
})(window.MosioPrims);
(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  const MAX_FOLLOW_FRAMES = 3600;
  const TONE = { accent: "var(--accent)", main: "var(--main)", text: "var(--text)" };
  // root = a full-frame layer holding [data-mp=box]. The box wraps the `on` element (plus `pad` x --fs-body), its outline
  // grows into place and everything outside it dims (a box-shadow in --bg at `dim`). Aiming follows cursor-click `press`:
  // the element's box is measured once the fonts have loaded (P.afterFonts). With `follow` the box is re-measured on every frame of
  // the slot (at most 3600 frames) and moves with the element (only the frames where it moved get a step); without it, it is
  // measured once.
  P.define("focus-box", Object.assign({}, C, { on: null, pad: 0.35, dim: 0.6, tone: "accent", follow: true }), (tl, target, v) => {
    const id = "focus-box";
    if (!v.on) throw new Error("E_PRIM_VAR focus-box: give 'on' (a selector for the element to frame)");
    P.oneOf(id, "tone", v.tone, Object.keys(TONE));
    P.num(id, "pad", v.pad, 0, 3); P.num(id, "dim", v.dim, 0, 0.9);
    if (typeof v.follow !== "boolean") throw new Error("E_PRIM_VAR focus-box: follow must be true or false");
    const root = P.one(target, id), box = P.part(root, "box", true), el = P.one(v.on, "focus-box on");
    const p = P.plan(v, 0.5, { hold: 1.6 });
    const k = p.k, f = (x) => Math.max(P.frames(1), P.q(x * k));
    // follow measures every frame of the slot (two timeline seeks each): bound it so a huge slot cannot stall the build
    const span = Math.round((p.end - p.at) * P.fps());
    if (v.follow && !(span <= MAX_FOLLOW_FRAMES)) throw new Error("E_PRIM_VAR focus-box: follow covers at most " + MAX_FOLLOW_FRAMES + " frames, this slot has " + span + " (shorten duration or set follow: false)");
    const pad = v.pad * (P.tokenPx(root, "fs-body") || 48);
    const r1 = (x) => Math.round(x * 10) / 10;
    const rect = (t) => { const b = P.boxAt(tl, el, root, t); return { left: r1(b.x - pad), top: r1(b.y - pad), width: r1(b.w + 2 * pad), height: r1(b.h + 2 * pad) }; };
    const res = Object.assign({}, p.result, { box_px: null });   // filled in once the element is measured
    P.afterFonts(() => {
      const first = rect(p.at);
      gsap.set(box, Object.assign({ opacity: 0, scale: 0.85, transformOrigin: "50% 50%", "--mp-dim": 0, "--mp-tone": TONE[v.tone] }, first));
      if (v.follow) {
        let last = first;
        const step = P.frames(1);
        for (let i = 1; i <= span; i++) {
          const t = P.q(p.at + i * step);
          const r = rect(t);
          if (["left", "top", "width", "height"].some((key) => Math.abs(r[key] - last[key]) > 0.2)) { P.setAt(tl, box, r, t); last = r; }
        }
      }
      tl.fromTo(box, { opacity: 0, scale: 0.85, "--mp-dim": 0 }, { opacity: 1, scale: 1, "--mp-dim": v.dim, duration: f(0.5), ease: E.land, immediateRender: false }, p.at);
      if (p.exitOn) tl.fromTo(box, { opacity: 1, "--mp-dim": v.dim }, { opacity: 0, "--mp-dim": 0, duration: p.exitDur, ease: E.launch, immediateRender: false }, p.exitAt);
      res.box_px = [first.left, first.top, first.width, first.height];
    });
    return res;
  });
})(window.MosioPrims);
(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  // root = an empty box (.mp-com). Two blurred shapes (a disc and bars) drift behind a frosted card; the card rises, a rule
  // draws, the price counts up in whole rupiah from Rp0 and a badge pops. `glass` is how opaque the frosting is.
  P.define("glass-price-card", Object.assign({}, C, { eyebrow: "Paket hemat", product: "Nasi Box Ayam Bakar", detail: "Min. 10 box · gratis antar", price: 28000, unit: "/ box", badge: "Hemat 20%", glass: 0.42 }), (tl, target, v) => {
    const id = "glass-price-card";
    P.str(id, "eyebrow", v.eyebrow, 28); P.str(id, "product", v.product, 32); P.str(id, "detail", v.detail, 44); P.str(id, "unit", v.unit, 12); P.str(id, "badge", v.badge, 20);
    P.int(id, "price", v.price, 0, 1e12); P.num(id, "glass", v.glass, 0.15, 0.9);
    const root = P.one(target, id), wrap = P.tagId(P.el("div", "mp-gpc", root), root, "card-wrap");
    P.el("div", "mp-gpc-disc", wrap); P.el("div", "mp-gpc-bars", wrap);
    const card = P.tagId(P.el("div", "mp-gpc-card", wrap), root, "card");
    card.style.background = "color-mix(in srgb, var(--text) " + Math.round(v.glass * 35) + "%, transparent)";
    if (v.eyebrow) P.el("div", "mp-gpc-eyebrow", card, v.eyebrow);
    P.el("div", "mp-gpc-name", card, v.product); if (v.detail) P.el("div", "mp-gpc-detail", card, v.detail);
    const rule = P.el("div", "mp-gpc-rule", card), pr = P.el("div", "mp-gpc-pr", card), price = P.tagId(P.el("span", "mp-gpc-price", pr, P.rp(0)), root, "price");
    if (v.unit) P.el("span", "mp-gpc-unit", pr, v.unit);
    const badge = v.badge ? P.el("div", "mp-gpc-badge", card, v.badge) : null;
    const p = P.plan(v, 3.3, { hold: 1.2 }), s = P.sched(p), st = { x: 0 };
    tl.fromTo(wrap.querySelector(".mp-gpc-disc"), { opacity: 0, scale: 0.85 }, { opacity: 0.9, scale: 1, duration: s.d(0.8), ease: E.land }, s.t(0));
    tl.fromTo(wrap.querySelector(".mp-gpc-bars"), { opacity: 0, xPercent: 8 }, { opacity: 0.6, xPercent: 0, duration: s.d(0.8), ease: E.land }, s.t(0.1));
    tl.fromTo(wrap.querySelector(".mp-gpc-disc"), { yPercent: 0 }, { yPercent: 6, duration: s.d(3.3), ease: E.move, immediateRender: false }, s.t(0));
    tl.fromTo(card, { yPercent: 30, opacity: 0, scale: 0.95 }, { yPercent: 0, opacity: 1, scale: 1, duration: s.d(0.9), ease: E.land }, s.t(0.3));
    tl.fromTo(rule, { scaleX: 0 }, { scaleX: 1, duration: s.d(0.6), ease: E.move }, s.t(1.0));
    tl.fromTo(price, { opacity: 0.3 }, { opacity: 1, duration: s.d(0.3), ease: E.land }, s.t(1.2));
    tl.fromTo(st, { x: 0 }, { x: v.price, duration: s.d(1.1), ease: E.land, immediateRender: false, onUpdate: () => { price.textContent = P.rp(st.x); } }, s.t(1.2));
    if (badge) tl.fromTo(badge, { scale: 0.3, opacity: 0, rotation: -8 }, { scale: 1, opacity: 1, rotation: 0, duration: s.d(0.5), ease: E.overshoot }, s.t(2.6));
    P.exitFade(tl, p, wrap);
    return p.result;
  });
})(window.MosioPrims);
(function (P) {
  "use strict";
  const T = { at: 0, duration: null, motion: null };
  // The burst is a fixed table, not noise: one row per step = [dominant layer (0 outgoing, 1 incoming), band top %, band bottom %,
  // shift of the dominant layer %, shift of the band %, hue turn of the band, degrees]. In each step a horizontal band of the
  // other layer shows through the dominant one. The cut happens in the middle of the table; the last step settles on the incoming layer.
  const ROWS = [
    [0, 52, 56, 0.3, -0.9, 0],
    [0, 38, 46, 0.5, -1.6, 18],
    [0, 20, 27, -0.7, 1.9, -20],
    [0, 62, 76, 0.9, -2.4, 22],
    [1, 44, 53, -1.1, 2.0, -16],
    [1, 12, 19, 0.8, -1.5, 14],
    [1, 70, 78, -0.5, 1.1, -10],
    [1, 30, 33, 0.3, -0.6, 0],
  ];
  const without = (a, b) => "polygon(0% 0%, 100% 0%, 100% " + a + "%, 0% " + a + "%, 0% " + b + "%, 100% " + b + "%, 100% 100%, 0% 100%)";
  const only = (a, b) => "inset(" + a + "% 0% " + (100 - b) + "% 0%)";
  // A short, subtle glitch across a cut: bands of the two layers trade places for a few frames, with small sideways shifts and a faint hue turn.
  // No randomness: the same call always draws the same frames. `intensity` scales the shifts and the hue turn.
  P.define("glitch-cut", Object.assign({}, T, { from: null, to: null, mode: "between", intensity: 1 }), (tl, target, v) => {
    const [A, B] = P.layers(v, "glitch-cut");
    const p = P.plan(v, P.frames(ROWS.length), { noExit: true, hold: 0 });
    const step = Math.max(P.frames(1), P.q(p.dur / ROWS.length)), I = v.intensity;
    const at = p.at, end = P.q(at + step * ROWS.length);
    if (B) window.gsap.set(B, { opacity: 0 });
    ROWS.forEach(([dom, y0, y1, dx, bx, hue], i) => {
      const t = P.q(at + i * step);
      const d = dom ? B : A, band = dom ? A : B;
      if (d) P.setAt(tl, d, { opacity: 1, clipPath: without(y0, y1), xPercent: dx * I, filter: "none" }, t);
      if (band) P.setAt(tl, band, { opacity: 1, clipPath: only(y0, y1), xPercent: bx * I, filter: "hue-rotate(" + hue * I + "deg)" }, t);
    });
    if (B) P.setAt(tl, B, { opacity: 1, clipPath: "none", xPercent: 0, filter: "none" }, end);
    if (A) P.setAt(tl, A, { opacity: 0, clipPath: "none", xPercent: 0, filter: "none" }, end);
    return Object.assign({}, p.result, { end, entrance_end: end });
  });
})(window.MosioPrims);
(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  const TONE = { accent: "var(--accent)", main: "var(--main)" };
  // A marker stripe grows behind the words of each target (use an inline element: <span>, <mark>), one after another.
  P.define("highlight-sweep", Object.assign({}, C, { tone: "accent", from: "left", height_pct: 58, stagger: 0.25 }), (tl, target, v) => {
    P.oneOf("highlight-sweep", "tone", v.tone, Object.keys(TONE));
    P.oneOf("highlight-sweep", "from", v.from, ["left", "right"]);
    const els = P.all(target);
    const p = P.plan(v, 0.6, { n: els.length, stagger: v.stagger, hold: P.readTime(P.countWords(els)) });
    const here = v.from === "left" ? 0 : 100, away = 100 - here, h = v.height_pct + "%";
    els.forEach((el) => { el.classList.add("mp-hl"); el.style.setProperty("--mp-tone", TONE[v.tone]); el.style.backgroundPosition = here + "% 88%"; });
    tl.fromTo(els, { backgroundSize: "0% " + h }, { backgroundSize: "100% " + h, duration: p.dur, ease: E.move, stagger: p.stag }, p.at);
    if (p.exitOn) {
      // the stripe leaves the way it came: it keeps travelling and shrinks to the far side
      P.setAt(tl, els, { backgroundPosition: away + "% 88%" }, p.exitAt);
      tl.fromTo(els, { backgroundSize: "100% " + h }, { backgroundSize: "0% " + h, duration: p.exitDur, ease: E.launch, immediateRender: false }, p.exitAt);
    }
    return p.result;
  });
})(window.MosioPrims);
(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  const pad = (n) => (n < 10 ? "0" : "") + n;
  // root = an empty box (.mp-com). A camera viewfinder overlay: four corner brackets draw in, a REC dot blinks every half second
  // (whole steps on the timeline), a timecode runs on the frame clock from `timecode` (HH:MM:SS:FF), a mode label and a readout sit
  // in the corners, and an autofocus box hunts across the frame and locks on (focus_x, focus_y) as percentages of the box.
  P.define("hud-viewfinder", Object.assign({}, C, { timecode: "00:00:00:00", mode_label: "4K 30", readout: "ISO 400   1/60   f/2.8", af_label: "AF", focus_x: 62, focus_y: 44 }), (tl, target, v) => {
    const id = "hud-viewfinder";
    P.str(id, "mode_label", v.mode_label, 12); P.str(id, "readout", v.readout, 32); P.str(id, "af_label", v.af_label, 6);
    P.int(id, "focus_x", v.focus_x, 5, 95); P.int(id, "focus_y", v.focus_y, 5, 95);
    const m = /^(\d{1,2}):([0-5]\d):([0-5]\d):(\d{2})$/.exec(v.timecode);
    if (!m) throw new Error("E_PRIM_VAR " + id + ": timecode must be HH:MM:SS:FF, got " + JSON.stringify(v.timecode));
    const fps = P.fps(), start = ((+m[1] * 60 + +m[2]) * 60 + +m[3]) * fps + Math.min(+m[4], fps - 1);
    const tcs = (f) => { const s = Math.floor(f / fps); return pad(Math.floor(s / 3600) % 100) + ":" + pad(Math.floor(s / 60) % 60) + ":" + pad(s % 60) + ":" + pad(f % fps); };
    const root = P.one(target, id), wrap = P.tagId(P.el("div", "mp-hud", root), root, "hud");
    const corners = ["tl", "tr", "bl", "br"].map((c) => P.el("i", "mp-hud-c is-" + c, wrap));
    const rec = P.el("div", "mp-hud-rec", wrap), dot = P.el("i", "", rec); P.el("span", "", rec, "REC");
    const tc = P.tagId(P.el("div", "mp-hud-tc", wrap, tcs(start)), root, "timecode"), tr = P.el("div", "mp-hud-tr", wrap, v.mode_label);
    const bl = v.readout ? P.el("div", "mp-hud-bl", wrap, v.readout) : null, scale = P.el("div", "mp-hud-exp", wrap);
    for (let k = 0; k <= 6; k++) P.el("i", k % 3 === 0 ? "is-long" : "", scale);
    const mark = P.el("b", "mp-hud-mark", scale);
    const focus = P.tagId(P.el("div", "mp-hud-focus", wrap), root, "focus"), lock = P.el("div", "mp-hud-lock", focus);
    for (const c of ["tl", "tr", "bl", "br"]) { P.el("i", "mp-hud-fc is-" + c, focus); P.el("i", "mp-hud-fc is-" + c, lock); }
    const tag = v.af_label ? P.el("span", "mp-hud-tag", focus, v.af_label) : null;
    const p = P.plan(v, 3.2, { hold: 1.5 }), s = P.sched(p), dur = p.end - p.at, clock = { t: 0 };
    tl.fromTo(corners, { scale: 0 }, { scale: 1, duration: s.d(0.55), ease: E.land, stagger: s.d(0.06) }, s.t(0.1));
    tl.fromTo([rec, tc, tr, bl, scale].filter(Boolean), { opacity: 0 }, { opacity: 1, duration: s.d(0.4), ease: E.land }, s.t(0.35));
    for (let b = 0; b < Math.floor(dur / 0.5); b++) tl.set(dot, { opacity: b % 2 ? 0.12 : 1 }, q(p.at + 0.4 + b * 0.5));
    tl.fromTo(clock, { t: 0 }, { t: dur, duration: dur, ease: (x) => x, immediateRender: false, onUpdate: () => { tc.textContent = tcs(start + Math.floor(clock.t * fps)); } }, p.at);
    tl.fromTo(mark, { xPercent: -300 }, { xPercent: 300, duration: s.d(1.2), ease: E.move }, s.t(1.0));
    tl.to(mark, { xPercent: 0, duration: s.d(0.6), ease: E.land, immediateRender: false }, s.t(2.4));
    gsap.set(focus, { left: "50%", top: "50%", scale: 1.9, opacity: 0 }); gsap.set(lock, { opacity: 0 });
    tl.to(focus, { opacity: 0.85, duration: s.d(0.25), immediateRender: false }, s.t(0.9));
    tl.to(focus, { left: "38%", top: "56%", duration: s.d(0.5), ease: E.move, immediateRender: false }, s.t(1.0));
    tl.to(focus, { left: "70%", top: "36%", scale: 2.2, duration: s.d(0.5), ease: E.move, immediateRender: false }, s.t(1.6));
    tl.to(focus, { left: v.focus_x + "%", top: v.focus_y + "%", scale: 1, duration: s.d(0.45), ease: E.overshoot, immediateRender: false }, s.t(2.25));
    tl.to(focus, { opacity: 1, duration: s.d(0.12), immediateRender: false }, s.t(2.7)); tl.to(lock, { opacity: 1, duration: s.d(0.12), immediateRender: false }, s.t(2.7));
    if (tag) tl.fromTo(tag, { opacity: 0, yPercent: -30 }, { opacity: 1, yPercent: 0, duration: s.d(0.25), ease: E.land }, s.t(2.75));
    P.exitFade(tl, p, wrap);
    return p.result;
  });
  function q(t) { return P.q(t); }
})(window.MosioPrims);
(function (P) {
  "use strict";
  // The contact frame of a hit, a landing or a stamp: a one-frame flash, a ring that bursts out, radial speed lines and a
  // jagged star that pops and fades. Everything is placed from `at` in whole frames, so it lands exactly on the frame the
  // sound and the camera shake use. Angles and lengths come from a seeded generator: same seed, same burst.
  P.define("impact-burst", Object.assign({}, P.COMMON_DEFAULTS, {
    point: [50, 50], on: null, size: 1, lines: 10, color: "--text", accent: "--accent", flash: true, star: true, seed: 1,
  }), (tl, target, v) => {
    const id = "impact-burst", root = P.one(target, id), F = P.frames;
    P.num(id, "size", v.size, 0.2, 5); P.int(id, "lines", v.lines, 0, 32); P.int(id, "seed", v.seed, 0, 1e9);
    const col = (c) => (c && c.startsWith("--") ? "var(" + c + ")" : c);
    if (getComputedStyle(root).position === "static") root.style.position = "absolute";
    // lengths are 1080p design px: the shorter side of the box is 1080, so the same numbers fit any output size
    const BW = root.offsetWidth || 1080, BH = root.offsetHeight || 1920, K = 1080 / Math.min(BW, BH), W = BW * K, H = BH * K;
    const svg = P.svg("svg", { viewBox: "0 0 " + W.toFixed(2) + " " + H.toFixed(2), width: BW, height: BH, style: "position:absolute;left:0;top:0;overflow:visible;pointer-events:none" }, root);
    P.tagId(svg, root, "burst");
    const g = P.svg("g", { opacity: 0 }, svg);
    const p = P.plan(v, 0.4, { noExit: true, hold: 0 });
    const t = p.at, s = v.size, rnd = P.rng(v.seed);
    const place = () => {
      let x = (P.pair(id, "point", v.point)[0] / 100) * W, y = (v.point[1] / 100) * H;
      if (v.on) { const b = P.boxAt(tl, P.one(v.on, id + " on"), root, t); x = (b.x + b.w / 2) * K; y = (b.y + b.h / 2) * K; }
      g.setAttribute("transform", "translate(" + x.toFixed(1) + " " + y.toFixed(1) + ")");
    };
    if (v.on) P.afterFonts(place); else place();
    const flash = v.flash ? P.svg("circle", { r: 95 * s, fill: col(v.color) }, g) : null;
    const ring = P.svg("circle", { r: 60 * s, fill: "none", stroke: col(v.color), "stroke-width": 10 * s }, g);
    let star = null;
    if (v.star) {
      const pts = []; const n = 9;
      for (let i = 0; i < n * 2; i++) { const a = (i / (n * 2)) * Math.PI * 2 + rnd() * 0.2, r = (i % 2 ? 48 : 120 + rnd() * 50) * s; pts.push((Math.cos(a) * r).toFixed(1) + "," + (Math.sin(a) * r).toFixed(1)); }
      star = P.svg("polygon", { points: pts.join(" "), fill: col(v.accent), stroke: col(v.color), "stroke-width": 6 * s, "stroke-linejoin": "round" }, g);
    }
    const lines = [];
    for (let i = 0; i < v.lines; i++) {
      const a = (i / v.lines) * Math.PI * 2 + (rnd() - 0.5) * 0.5, r0 = (130 + rnd() * 40) * s, len = (90 + rnd() * 110) * s;
      const ln = P.svg("line", { x1: (Math.cos(a) * r0).toFixed(1), y1: (Math.sin(a) * r0).toFixed(1), x2: (Math.cos(a) * (r0 + len)).toFixed(1), y2: (Math.sin(a) * (r0 + len)).toFixed(1), stroke: col(v.color), "stroke-width": (7 + rnd() * 5) * s, "stroke-linecap": "round", "stroke-dasharray": len.toFixed(1), "stroke-dashoffset": len.toFixed(1) }, g);
      lines.push([ln, len]);
    }
    P.setAt(tl, g, { opacity: 1 }, t);
    if (flash) { P.setAt(tl, flash, { opacity: 1 }, t); P.setAt(tl, flash, { opacity: 0 }, t + F(2)); }
    tl.fromTo(ring, { attr: { r: 60 * s }, opacity: 1 }, { attr: { r: 250 * s }, opacity: 0, duration: F(8), ease: "power3.out", immediateRender: false }, t);
    if (star) {
      tl.fromTo(star, { scale: 1.35, rotation: -8, transformOrigin: "0 0" }, { scale: 1, rotation: 0, duration: F(4), ease: "power3.out", immediateRender: false }, t);
      tl.to(star, { scale: 0.6, opacity: 0, duration: F(5), ease: "power2.in" }, t + F(7));
    }
    for (const [ln, len] of lines) tl.fromTo(ln, { attr: { "stroke-dashoffset": len }, opacity: 1 }, { attr: { "stroke-dashoffset": -len }, opacity: 0.2, duration: F(7), ease: "power3.out", immediateRender: false }, t);
    P.setAt(tl, g, { opacity: 0 }, t + F(12));
    return Object.assign({}, p.result, { contact: t, end: P.q(t + F(12)) });
  });
})(window.MosioPrims);
(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  const TONE = { accent: "var(--accent)", main: "var(--main)" };
  // Province shapes: Natural Earth admin-1 (public domain), simplified by scripts/gen-indonesia-map.mjs (see README.md).
  // w, h = the svg viewBox; p = provinces west to east: id (ISO 3166-2:ID), n name, c label point, d one path per island.
  const MAP = /*DATA*/{"w":1000,"h":375,"p":[{"id":"ID-AC","n":"Aceh","c":[45.8,40.7],"d":["M71.1 86.5L68 84.7L63.5 84.5L61.6 81.6L60.4 71.8L56.1 70.2L53.2 64.3L51.1 63.5L44.9 54.3L36.2 52.2L30.1 44.8L16.5 33.7L8.6 19.6L9.8 17L8.9 13.5L13.6 11.8L17.5 12.4L23.4 14.8L27.8 19.5L34.6 21.2L46.8 20L52.3 22.7L58.1 20.4L67 28.2L68.9 35.6L73.4 36.7L75.1 39.5L74.7 41.2L70.4 42L69 47.8L64.2 53.1L68.7 61.8L66 63.4L67.7 66.2L67 70.6L70.2 73L69.5 78.1L71.7 83.5L71.1 86.5Z","M36.2 81.6L36.2 82.7L33.1 82.9L27.3 78L21.3 76.4L19.4 72.6L21.1 72.3L21.4 70.2L24 71L23.3 72.3L28.6 74.7L28.1 76.4L29.3 75.9L36.2 81.6Z","M54.5 87.3L54.3 89.8L49.6 85.9L53.5 85.6L54.5 87.3Z"]},{"id":"ID-SU","n":"Sumatera Utara","c":[93.4,83.7],"d":["M93.8 128.2L91.4 116.9L84.3 99.9L85.5 100.2L86.6 97.4L84.6 95L84.3 96.4L83.2 95.6L80.5 91.9L74.8 89.7L71.1 86.5L71.7 83.5L69.5 78.1L70.2 73L67 70.6L67.7 66.2L66 63.4L68.7 61.8L64.2 53.1L69 47.8L70.4 42L72.8 41.1L74.7 41.2L72.8 45.1L74.6 43.6L75.6 45.7L83.5 49.3L86.1 53.3L106.7 65.1L109 68.7L111.6 70.1L111.1 75.5L112.2 77.5L111.5 75.4L113.3 74.8L114.8 79.1L114.7 76.2L116.5 75.2L118.8 78.4L118.4 92.2L121.6 98.8L113.5 103.9L116.9 108.6L115.8 117.3L105.7 114.5L110.1 122.8L108.1 123.5L102.7 121.5L98.1 123.2L93.8 128.2Z","M67.4 112.2L66.3 120.2L65.1 121.6L62.6 121.3L60.6 115.9L55.9 113.3L52.7 106.3L48.8 103.1L52.5 103.1L54.6 100.5L56.4 100.9L67.4 112.2Z","M79.8 143.5L79.8 145.8L74.9 144.9L76.2 144.8L78.2 138.9L79.8 143.5Z","M79.3 137L81 139.6L80.8 141.8L75.3 133.8L77.7 133.8L79.3 137Z","M80.8 130.2L86.3 130.2L87.3 131.3L80.6 131.7L80.8 130.2Z"]},{"id":"ID-SB","n":"Sumatera Barat","c":[125.4,147.6],"d":["M134.2 187.1L130 180.2L131.2 177.5L130.6 174.4L126.2 168.5L124.3 162.3L120.8 160.9L121.4 159.6L120 158.4L121 156.2L118.6 151.2L108.3 140.4L106.9 134.7L104.2 131.9L97.9 128.5L93.8 128.2L98.1 123.2L102.7 121.5L108.1 123.5L110.1 122.8L105.7 114.5L115.8 117.3L115.6 119.6L117.8 123.9L123.1 124.1L129.1 128.1L130.4 129.9L130.3 134.3L128.1 135.4L130.5 140.6L133.6 142.3L140.8 150.6L144.9 153.7L149.6 155.1L150.5 158L151.7 158.4L148.2 161.4L148.2 165.9L143.9 170.3L136.1 170.4L136.7 175L140.9 183.1L134.2 187.1Z","M96.4 168.9L96.4 171.1L94.8 168.7L96 171.8L93.1 172.5L88 169.8L81.8 159.4L83.2 154.4L88.3 153.4L94.1 164.1L93.3 164.8L96.4 168.9Z","M120.7 202.2L122 205.5L116.2 197.6L115.9 194L117 193.4L122.1 198.6L122.3 200.7L120.7 202.2Z","M116.5 191.7L115.1 194.4L112.4 194.7L111.5 187.4L116.5 191.7Z","M108.3 183L108.8 184.9L103.5 182.4L101.9 179.9L102.7 177.4L105.5 178.2L108.3 183Z"]},{"id":"ID-RI","n":"Riau","c":[149.5,123.6],"d":["M118.8 78.6L121.4 84.6L129.6 89.7L132.5 94.3L129.3 86L131.2 84.1L134.7 84.2L140.5 90L142.8 96.8L149.8 97.8L157.7 103.7L159.7 111.6L164.3 116.3L167.1 117.7L174.1 118L178.5 122.5L178.3 124.1L167.7 129.7L164.6 128.5L167.6 130.2L174.6 127.8L184.5 122.1L188.4 124.3L189.8 126.9L192.5 127.3L194 133.8L189.2 133.9L189.1 135.9L182.6 139.2L187.3 138.2L186.1 140.9L184.2 141.5L189.6 143L185.7 144.8L184.8 143.3L185.7 146L184.2 148.6L186.2 149.7L172.5 150.7L166.8 157L159.2 152.1L154.8 152.7L150.2 156L140.8 150.6L133.6 142.3L130.5 140.6L128.1 135.4L130.3 134.4L130.1 129.3L123.1 124.1L117.8 123.9L115.6 119.6L116.9 108.9L113.5 103.9L121.6 98.8L118.4 92.2L118.8 78.6Z","M177.8 116.4L176.9 118.7L174.5 116.6L166.3 116.6L163.9 114.8L166 113.1L165.3 109.8L167.2 109.4L168.2 111.8L171.6 111.8L177.8 116.4Z","M149.2 89.3L150.3 91.6L149 95.3L147.1 96.7L144.2 96.2L142.2 92.5L142.6 89.6L147.6 87.7L149.2 89.3Z","M165.4 106.9L165.3 112.7L163.1 113.5L160.2 109.9L159.7 103.5L161.4 103.4L165.4 106.9Z","M165.9 104.2L165.5 106.2L162.3 103.2L157.2 101.8L155.3 98.8L165.1 101L165.9 104.2Z","M179.4 113.6L180.5 114.6L179.5 115.6L172.2 111.4L168.6 111.6L170.6 108.7L172.5 108.6L177.5 111.1L179.4 113.6Z","M192.1 139.4L193 141.1L186.7 141.5L188.7 138.4L192.1 139.4Z","M183.1 120.1L182.8 122L179.8 122L180.6 118.6L183.1 120.1Z"]},{"id":"ID-BE","n":"Bengkulu","c":[163.8,210.4],"d":["M189.8 239.6L185.7 238.6L180.4 233.1L175 230.4L161.9 219.6L160 212.1L147.4 203.7L140.7 192.7L134.2 187.1L143 181.8L149.5 190.4L156.6 193.6L160.6 199.7L165.3 200.9L165.1 203.5L167.1 205.5L168.8 206.3L171.7 204.3L176.7 207.1L176.6 210.9L174.2 210.6L174.5 211.9L168.7 215.8L172.4 219.4L179.5 220.5L181 225.5L189.7 228.2L193.2 237.2L189.8 239.6Z","M163.9 250.1L163.6 251.7L161.3 252.1L157.3 248.6L158.9 247.4L163.9 250.1Z"]},{"id":"ID-JA","n":"Jambi","c":[171.3,170.1],"d":["M186.2 149.7L186.2 151.1L188.1 151.2L194.6 156.8L197.3 154.7L202.9 156.8L206.4 155.9L209.7 171L206.9 170L205.2 172.5L202 173.2L195.8 172.3L188.3 176L188.6 181.1L186.5 182L186.6 185.4L181.7 180.6L180.4 182.6L181 184.7L173.8 184.4L172.2 189L167.6 192.2L164.8 192.4L160.8 190.5L156.6 193.6L153.2 192.8L146 186.7L143.2 181.9L140.9 183.1L136.7 175L136.1 170.4L143.3 170.6L147.4 166.9L148.2 161.4L151.7 158.8L150.2 156L154.8 152.7L159.2 152.1L166.8 157L172.5 150.7L186.2 149.7Z"]},{"id":"ID-SS","n":"Sumatera Selatan","c":[202.3,203.2],"d":["M209.7 171L209 175.3L210.4 173.7L212 175L211 177.1L212.4 176.1L213.1 177.7L215.8 176.9L217.3 179.4L214.6 183.8L211.3 185.4L213.6 184.7L213.6 188.7L210.5 190.9L209.7 193.4L214 189.5L216.9 182.9L218.3 184.8L219.4 183.8L233.3 185.4L233.2 189.5L236.6 191.6L237.3 196.1L241.7 197.6L242.5 199.3L243 203.8L239.2 207.1L237.5 212.8L240.4 217L237.7 223.2L235.1 223.1L230.9 217L226.6 214.5L220 223.5L204.9 229.3L204 234.9L205.6 237.5L204.8 239L195.9 239.9L192.3 236.2L189.7 228.2L181 225.5L179.5 220.5L172.4 219.4L168.9 216.1L174.5 211.9L174.2 210.6L176.6 210.9L176.7 207.1L171.7 204.3L168.8 206.3L167.3 205.7L165.1 203.5L165.5 201.1L160.4 199.5L160.1 197.5L156.6 193.6L160.8 190.5L164.8 192.4L168 192L172.2 189L173.8 184.4L181 184.7L180.4 182.6L181.7 180.6L186.6 185.4L186.5 182L188.6 181.1L187.9 176.3L195.8 172.3L202 173.2L205.2 172.5L206.9 170L209.7 171Z"]},{"id":"ID-LA","n":"Lampung","c":[220.6,239.6],"d":["M237.7 223.2L237.5 226.3L239.4 229.9L238.5 237.6L239.4 240.2L237.7 255.5L235.6 260.7L225.9 251L225 253.6L223.7 253.9L224.5 256.4L223.2 257L224.5 257.7L223.3 258.3L213 252.3L210.2 252.3L213.7 261.2L210.4 261.4L210 259.5L198.1 248.1L198.1 246.7L196.2 246.1L195.9 243.6L189.8 239.6L193.2 237.2L195.9 239.9L204.7 239.1L204.9 229.3L220 223.5L226.6 214.5L230.9 217L235.1 223.1L237.7 223.2Z"]},{"id":"ID-BB","n":"Bangka-Belitung","c":[241.3,182.1],"d":["M258 188.8L259.3 189.2L256.9 190.3L254.4 196.3L257.6 199.9L252.8 200.6L250.8 197.6L241.1 194.4L239.4 191.3L240.2 187.5L237.7 185.2L236.6 180L232 178.2L226.4 179.6L223 178.4L222.8 176L228.5 172.1L227.4 169.2L232 166.6L235 169.3L234.1 171.1L237.3 172.3L234.8 166.6L239.5 165.8L242.3 167.7L242.1 169.8L245.2 174.3L245.7 180.6L248.3 186L258 188.8Z","M290.8 195L288.9 198.4L289 201.2L286.4 201.8L286.1 203.1L284.1 203.4L281.7 199.4L280.5 201.9L275.9 203.2L276.1 196.5L274.7 196.5L277.4 188.8L280.9 188L285.2 190.6L286.6 189.8L290.8 195Z","M261 196.8L259.9 198.9L257 197.5L258.9 196L261 196.8Z"]},{"id":"ID-BT","n":"Banten","c":[243.9,272.8],"d":["M250.1 284.3L247.6 284.2L241.6 280.6L231.4 281.7L227.5 280.4L225.7 281.2L224.5 279.6L227.7 277.3L230.4 280.4L233.2 276.5L233.7 273.3L236.7 274L238.5 265.3L241.8 260.6L243.2 260.5L245.2 263.2L246.9 261.7L251.5 263.7L257.1 264L256.1 265.1L257.9 270.9L250.4 270.9L250.6 277.9L252.3 279.5L250.1 284.3Z"]},{"id":"ID-JK","n":"Jakarta Raya","c":[259.6,267.3],"d":["M257.1 264.2L258.5 265.2L262.7 264.6L261.7 271L257.4 269.1L256.1 265.1L257.1 264.2Z"]},{"id":"ID-JB","n":"Jawa Barat","c":[276.2,282.8],"d":["M262.7 264.6L263.9 261.1L270.6 262.4L273.1 266.1L277.5 268.1L282 267L286.5 270L288.7 269.1L288.5 267.9L292.2 268.2L292.5 270.3L296.1 273.4L297.5 279.3L303.8 280.5L301.3 286L297.1 287.7L296.3 290.5L299.8 293.1L300.3 297.5L301.7 298.8L299 300L296.1 299.4L294.3 302.1L291.5 302.1L281.6 300.5L271.8 295.2L250 292.6L249.7 289.5L253.1 284.8L249.9 283.8L252.3 279.5L250.6 277.9L250.4 270.9L257.3 271.3L257.8 269.4L261.7 271L262.7 264.6Z"]},{"id":"ID-KR","n":"Kepulauan Riau","c":[289.1,48.7],"d":["M293 50.1L291.3 54.2L288.4 55L286.5 54L288.5 51.9L290.5 53.2L290.1 51.9L285.8 50.5L284.2 47.2L289.3 42.1L293 47.6L293 50.1Z","M212.4 110L212.5 113.6L210.5 115.7L207.4 113L208.7 111.3L204.1 112L203.3 110.1L206.9 107.7L210.7 107.2L212.4 110Z","M218.3 138.7L220.1 139.7L218 139.8L218.4 140.8L214.1 138.2L209.9 139.5L207.7 137.8L210.4 133L214.8 137.7L216.6 136.6L218.3 138.7Z","M210.1 142.2L211.2 143.6L209.3 146.9L207.3 146L206 147.9L203.8 143.9L204.4 142.3L205.6 141.1L205.7 142.9L208.4 140.8L210.1 142.2Z","M201.4 108.6L200.3 112.3L196.3 110.5L198.9 108L200.1 109.2L200.2 108L201.4 108.6Z","M187.3 116.9L186.1 119.7L184.2 117.2L184.4 114.8L187.3 116.9Z","M237.1 69L238.2 69.3L237.3 71L235.2 72.3L234.7 67.7L237.1 69Z"]},{"id":"ID-JT","n":"Jawa Tengah","c":[332.3,290.3],"d":["M303.8 280.5L305.4 281.2L306.5 279.9L313.6 281.8L316.7 280.2L326.3 282.8L331.4 281.4L335.8 284L339.9 281L342 273.7L347.5 271.6L350.3 272.8L352.2 277.8L357 278.3L359.8 276.4L363.6 278.7L362.2 287.8L358.7 291.2L353.5 290.2L353.2 299.7L355.8 302.5L355 304.9L348.7 308.2L347.9 310.9L344.9 308.9L344.4 302.9L339.2 301.9L337 296.6L333.2 299.9L330.5 299.1L328.5 303.6L315.2 301.2L314 299.9L308.1 299.3L306.3 300.3L303.9 299.3L303.3 297.6L301.7 298.8L300.3 297.5L299.8 293.1L296.3 290.5L297.1 287.7L301.3 286L303.8 280.5Z"]},{"id":"ID-YO","n":"Yogyakarta","c":[337.5,304],"d":["M345.8 310.4L337.9 308.4L328.5 303.6L330.5 299.1L333.2 299.9L337 296.6L339.2 301.9L344.4 302.9L345.8 310.4Z"]},{"id":"ID-KB","n":"Kalimantan Barat","c":[352.8,135.5],"d":["M319.9 88.7L317.4 92.9L318 94.8L319.9 95.2L320.2 99.2L328.7 107.4L331.3 108.3L333.3 112.2L338.5 115.1L353.4 110.4L359.3 111.6L360 113L362.6 111.4L366.9 111.9L368.8 109.6L372.7 109L374.2 102.7L380.8 99.8L391.7 99.8L392.8 101L391.3 103.1L394.2 102.8L400.8 105.7L403.5 105.3L405.7 107.2L411.8 102.5L418.3 102.6L418.1 107.2L411 112.3L410.8 114.2L412.7 114.7L412 117.7L405.8 126.7L399.2 128.3L402.6 135.2L397.7 140.9L398.8 143L397.8 145.5L395.5 143.7L383.1 148.8L373 149.5L363.2 155.5L361.9 158.9L352 166.6L349.4 166.5L347.6 168.2L349.6 169.7L349.1 178.3L352.1 185.4L352.6 191.8L341.9 200L340.3 195.6L334.1 198.2L332.8 197.7L332.9 193.7L331 190.1L333.6 187.9L332.3 188.2L331 186.1L329.6 175.6L325.5 173L328.3 169.1L328.9 162.6L326.1 160L326.2 157.6L322 154.5L322.5 152.4L320.6 154.8L317.4 152.2L315.3 151.9L314.5 153.3L311.9 152L311.7 148L317 149.1L313.7 147.6L314.7 146.5L309 145L309 141.4L307 138.9L310.9 138.7L309.4 133.2L312.5 133.4L308.2 128.4L304.3 126.3L304.6 120.3L302.9 115.7L305.6 113L304.4 108.5L309.1 106.7L311.8 103.6L309 106.4L305.7 107.4L307.6 100.6L311.9 97.1L313.5 94.6L312.2 95.3L313.4 91.9L318.5 90.6L319.9 88.7Z","M322.4 157.4L316.9 161.5L315 160.7L316.3 154.7L321.6 154.9L322.4 157.4Z","M305.3 167.5L303 169.5L301.6 167.7L303.9 166.7L305.3 167.5Z"]},{"id":"ID-JI","n":"Jawa Timur","c":[384.4,302.2],"d":["M363.6 278.7L366.5 280.2L370.2 279.8L373 282.6L380.1 281.7L382.4 282.7L383.2 281.7L385.4 288.3L383.7 288.6L385.8 290L387.2 288.8L388.4 290.1L387.1 295.9L395.1 300.2L399.2 301.4L403.6 299.6L409.2 300.1L414.8 297.7L416.8 299.6L423.4 301.6L421.9 317.2L422.5 315.7L423.4 319L427.3 322L421.7 322L422.1 320.4L420.3 319.2L413.4 319.4L413 318.2L407.8 317.4L397.4 312.1L385.2 315.7L370.1 312L366.2 311.6L364.1 314L358.3 311.8L347.9 310.9L348.7 308.2L355 304.9L355.8 302.5L353.2 299.7L353.5 290.2L358.7 291.2L362.2 287.8L363.6 278.7Z","M414.8 282.6L416.5 284.1L411.9 285.5L411.1 287.3L405.4 287.3L403.3 289.8L395.8 289.2L394.9 287.5L395 289.5L386.3 287.9L385.6 285.7L390.4 282.1L412.1 281.6L414.8 282.6Z","M447.6 282.4L443.6 282.6L442.8 283.2L444 283.9L442.2 283.5L441.7 284.6L440 282.9L441.3 280.9L447.6 282.4Z","M385.8 257L386.5 259.2L383.7 259.6L383.2 258.5L385.8 257Z"]},{"id":"ID-KT","n":"Kalimantan Tengah","c":[401.5,168],"d":["M420.5 207.6L419.5 206.4L421.7 202.8L417.8 206.5L416.1 205.8L416.3 202.4L414.7 205.9L409.8 208.1L405.9 208.1L405.4 202L400.1 203.7L398.8 201.8L399.8 204.1L393 196.6L391 200.6L392.7 201.8L384.4 207.3L382.4 207.9L378.2 205.2L375.1 205.4L368.3 210.6L366.6 209.8L367.1 199.6L365.4 192.6L363.6 196L364.3 197.1L361.4 198.6L357 196.6L348.8 200.2L343.8 198.8L352.6 191.8L352.1 185.4L349.1 178.3L349.6 169.7L347.4 168.5L349.4 166.5L352 166.6L361.9 158.9L363.2 155.5L373 149.5L383.1 148.8L395.5 143.7L397.8 145.5L398.8 143L397.7 140.9L402.6 135.2L399.2 128.3L405.7 126.9L409 121.6L414.9 119.6L421.9 120.9L428.1 120.2L434.6 117.7L437 121.8L434.3 126.9L435.8 132.1L434.9 137.2L439.9 133.1L442.8 133.4L441.3 140.3L444.3 150.3L446.5 153.8L451.3 157.4L452.7 157L452.8 161L450.9 164.4L449.7 162.9L444.3 164.7L442.5 177.5L438.7 180.9L432.8 182.6L433.3 186L430.7 191.6L424.7 195.7L420.5 207.6Z"]},{"id":"ID-BA","n":"Bali","c":[438.1,313.7],"d":["M448.7 312.3L450.5 315.1L442.3 319.5L439.7 322.1L440.3 323.9L438.2 324.4L437.4 323.7L439.3 322.1L438.7 320.3L433.8 316.1L426.8 314.4L423.4 308.7L424.7 308L432.3 310.2L435.8 309.8L439.5 307.2L446.2 309.8L448.7 312.3Z","M447.2 320.4L448.8 322.6L448 323.4L445.4 321.8L447.2 320.4Z"]},{"id":"ID-KS","n":"Kalimantan Selatan","c":[443.6,196.9],"d":["M469.2 184.5L468.1 188.7L466.5 187.5L463.5 188.1L463.3 189.8L465.4 189.1L464.8 195.3L463.1 198L461.8 198.3L459.9 194.5L459.2 198.2L462.6 201.2L460.5 201.6L460.5 204L459.3 203.6L456.2 211.4L427.3 223.5L427 213L425 209.5L425.7 205.8L424.1 209.1L420.5 207.6L424.7 195.7L430.7 191.6L433.3 186L432.8 182.6L438.7 180.9L442.5 177.5L444.3 164.7L450.1 163.1L447.6 166.3L449.2 166.7L450.2 168.9L454 184.2L456.8 182.6L469.2 184.5Z","M463.4 213.8L463.5 217.8L458.9 221.3L457.2 211.8L459.5 205.3L462.7 203L463.4 213.8Z","M465.5 206.7L465.2 212.1L463.9 209.8L465.5 206.7Z"]},{"id":"ID-KI","n":"Kalimantan Timur","c":[464.9,104.7],"d":["M468.2 38.9L469.6 40.3L483.1 39.8L487.9 43.4L490.7 44L486.5 43.8L487 45.3L493.3 49.4L489.7 48.9L493.9 50.4L495.3 52.2L493.6 52.2L496.3 53.8L492 55.3L488.6 51.9L489.4 55.9L480.4 55L479.1 56.2L482.7 55.7L483.7 58.4L488.1 59.6L486.2 63.7L484.3 63.9L491.7 67.1L490.6 69.3L493.2 69.8L490.2 70.6L494.3 71.1L491.8 72.7L495.3 74.2L496.3 77.4L501.8 83.2L501.2 85.8L498.2 88.5L496.3 88.2L497.9 89.4L494.6 89.8L497.3 90.7L496.9 92.7L498.4 94.4L509.2 101.6L509.8 103.6L513.2 104.5L518.5 110.8L521.2 110.8L521.8 112.6L517.2 116.3L514.3 115.4L508.3 116.3L502.1 114L499.8 110.4L497.7 109.6L500.7 116.4L497.9 115.6L494.5 117.7L488.6 131.3L489.9 134.3L487.8 138.8L489.2 141.2L488 144.9L492 142.6L490.4 144.5L491.4 144.9L489.9 146.7L490.3 148.5L488.9 148.7L491.9 150.5L489 150.8L488.1 152.5L486.6 151.7L485.8 153L484.5 151.1L477.5 160.3L474.6 160.8L472.9 155.7L473.3 163L469.1 164.8L468.5 168.6L461.7 172.2L466.4 171.9L466.8 177.6L463 180.4L469.8 180.7L469.2 184.5L456.8 182.6L454.2 184.3L450.2 168.9L449.2 166.7L447.6 166.3L452.6 161.5L452.7 157L451.3 157.4L445.3 152.7L441.3 140.3L442.8 133.4L439.9 133.1L434.9 137.2L435.8 132.1L434.3 126.9L437 121.8L435.9 118.8L433 117.7L428.1 120.2L421.9 120.9L414.9 119.6L409 121.6L412.7 115L410.8 114.2L410.9 112.6L418.1 107.2L418.3 102.6L421.9 101.1L425.6 102.7L428.4 93.9L431.7 92.6L431.9 89.7L430.6 89.7L430 87.6L430.6 85.2L439.8 79.5L438.6 77.6L436.6 77.4L437.6 74.1L436.8 72.7L440.6 68.1L442 69.3L445.3 68.3L446.5 61.3L448.3 59.7L447.1 55.4L448 50.5L447 49.1L449.3 43.8L452 42.6L453.5 39L457.3 41.6L459.6 39.2L463.6 39.2L465.8 41.2L468.2 38.9Z","M489.6 58.7L484.3 58.2L483.1 56.9L486.9 56.8L489.6 58.7Z","M491.9 59.5L493.2 60.4L492.4 63.7L489.9 60.3L491.9 59.5Z","M493.6 43.9L498 44L498.6 46.1L496.5 46.5L493.6 43.9Z","M493.5 45L494.7 46.3L492.8 47.8L491.3 46L492.7 44.2L493.5 45Z"]},{"id":"ID-NB","n":"Nusa Tenggara Barat","c":[497,319.5],"d":["M525.9 319.2L524.8 322L520.9 322.2L519.4 320.9L515.1 322.2L520 323.2L519.6 324.4L515.4 323.3L508.9 324.4L508.9 318.6L508.5 320.6L503.4 324.7L500.5 324.4L497.6 326.2L494.1 325.7L486.8 328.7L482.6 328.1L478.7 329.9L472.6 326.8L474.7 323.3L473 320.4L475 317L478.1 316.7L482.7 313.7L487.8 316.4L488 314.9L490.5 314.8L491.2 317.1L491.9 315.5L492.2 317.7L494.5 318.3L495.8 321.6L499.3 322.2L501.5 320.2L506.1 319.9L505 317.9L499.4 316L493.8 311.2L494.4 309.2L498.2 307.9L503.2 308.9L506.7 314L510 311.4L514 312.3L515 314L514.4 317.8L516.2 313.1L521 312.5L522.7 320L525.2 318.1L525.9 319.2Z","M470.5 312L472.9 314.5L467.7 323.3L469.1 325.3L466.5 325.9L467.1 324.1L466 324.1L465.6 326.6L458.4 324.5L457.3 325.6L453.4 323.6L453.6 321.7L458.8 321.9L457.5 315.6L463.1 311.1L465.4 310.4L470.5 312Z","M492.8 309.2L493.4 310L490.7 313.9L489.1 313.8L488.9 310L492.8 309.2Z"]},{"id":"ID-SR","n":"Sulawesi Barat","c":[528.9,186.7],"d":["M532.1 208.8L528 207.5L520 210.5L516.5 200.2L518.3 199.7L519.1 195.5L516.6 195.3L516.3 193.4L517.4 190.3L519.7 190.7L524.5 186.5L524.4 181.1L526.2 176.9L529 175.8L528.3 160.5L531.1 157.6L533.8 151.6L534.5 158.4L532.1 161.9L536.2 164.5L540.4 175.8L535.2 180.9L535 183.1L537.3 185L538.5 191.5L532.7 193.1L535.4 200.7L530.5 202.7L532.1 208.8Z"]},{"id":"ID-SN","n":"Sulawesi Selatan","c":[546.7,211.1],"d":["M566.5 196.3L564.3 194.5L566.4 193.1L565.3 191.3L559.8 190L555.7 191.4L547.5 197.4L548.8 201.3L552.3 203.8L552.7 214L550.9 217.5L550.7 222L551 229L552.8 233.8L551.4 237.7L549.8 238.6L548.8 244.6L553.1 254.7L550.1 252.4L545.3 254.2L541.3 253.6L537.1 256.5L534.7 254.5L533.8 255.5L532.7 253.4L530.9 254L529.2 249L532.8 239.6L532.1 236.1L534.3 232L535.5 219.4L534.3 220.4L531.4 213.7L532.6 210.4L530.4 202.9L535.3 200.9L532.7 193.1L538.5 191.5L537.3 185L535 183.1L535.2 180.9L544.1 173.7L550.1 174.6L551.8 173.2L559.6 181.4L573.2 184.6L581.6 191.2L581.3 194L575.8 198.7L570.3 195.5L566.5 196.3Z","M554.9 261.6L553.5 273.2L552.4 266.9L553.2 257.9L554.9 261.6Z","M559.4 286.1L559.7 287.3L557.6 287.7L555.1 286.1L556.3 286L556.5 284.4L559.4 286.1Z"]},{"id":"ID-ST","n":"Sulawesi Tengah","c":[566.9,154.5],"d":["M571.8 123.7L566.8 124.8L562 124.5L557.7 122.2L553.6 122.3L549 125.5L543.6 135.2L543 138.7L545 147.8L548.6 153L552 153.1L553.9 154.6L557.7 163.7L561 162.5L561.3 163.6L566.9 163.9L569.1 159.3L578 150.9L580 153.8L588.5 153.6L590.7 150.1L606.2 150L606.9 149.4L602 147.6L609.4 145.6L613.7 146.2L617.3 148.9L615.4 156L612.9 155.7L609.8 151.6L604.3 153L594.2 165.8L590.2 168.4L583.2 169.6L579.6 174.7L576.6 175.2L574.2 172.7L571 172.8L572 176.5L573.3 174.8L577 180.2L579.8 180.6L582.4 182.9L586.5 191.7L592.4 195.9L592.2 199.1L596.4 201.5L595.5 203.6L589.9 200.3L577.5 197.7L581.6 193.5L581.1 190.3L573.2 184.6L559.6 181.4L552.3 173.4L550.1 174.6L544.6 173.6L539.8 175.6L539.8 171.9L536.2 164.5L532.1 161.9L534.5 158.8L533.8 151.6L536.3 149.5L535.8 148.6L537.4 147.3L539.8 152.5L540.2 151.2L537.9 143.7L538.8 136.3L536.1 135.8L535.2 133.4L539.5 135.4L540.7 132.1L538.5 128.5L540.3 127.4L541.2 123.4L543.8 122.5L543.8 118.2L548 116.1L549.1 112.2L550.5 112.4L550.6 115.2L555.3 116.8L557.4 112.7L560.4 110.9L560.8 105.4L562.7 104.4L562.7 105.4L566.4 104.9L570.4 107.1L574.4 105.7L574.4 108.5L577.3 110.7L584.6 109.9L586 111.6L587.6 110.7L590.5 111.5L587.2 113.3L583.1 112.6L571.2 115.8L568.1 118.8L571.8 121.2L571.8 123.7Z","M618.6 160.9L619.6 161.3L619.2 164.5L616.6 166.3L614 164.3L613 168.8L610.1 167.6L611.7 165.6L611 161.6L605.5 167.9L603.7 164.7L605.9 159L611.8 158.3L613.1 160L612 161L612.8 163.7L615.3 160.1L618.6 160.9Z","M620.7 168.2L620.7 170.3L618.4 170.5L619 165.6L620.7 168.2Z","M583.1 142.3L583.9 144.6L580.5 144L578.5 145.4L580.9 142.3L583.1 142.3Z","M586.8 140.8L586.8 142.4L583.2 141.8L584.6 140.4L586.8 140.8Z"]},{"id":"ID-NT","n":"Nusa Tenggara Timur","c":[568.2,318.9],"d":["M608.3 312.3L605.7 313.9L605.5 316L603.5 315.5L604.5 317.9L603.6 319.2L595.9 321.9L588.7 321.8L581.5 325.2L579.5 324.4L578.6 325.6L577.2 323.7L573.2 323.1L572 325.8L564.5 326.3L561.1 323.6L559.2 324.8L555.6 323.1L549.1 323.9L546.7 322.6L541.1 324.8L538.9 322L540.2 314.9L542.9 315.7L552.2 310.9L564.1 313.3L575.5 319L578.1 316.1L583.9 316.7L586.6 315.2L587.1 317.1L592.4 319.7L596.5 318.9L596.7 316.5L599.1 314.6L605.2 312.2L606.5 310.2L602.2 310.8L604.8 307.5L607.3 309.2L608.3 312.3Z","M634.9 338.4L636.5 337.6L639 331.5L642.3 331L649.1 326.8L649.4 329.2L652.7 327.3L654.2 328.5L654.1 331.6L650 332.2L652.2 338.1L650.4 341.6L640.1 351.6L631.9 352.9L630 355.1L625 357.2L617.9 357L618.9 353.7L624.2 350.8L620.2 349.9L622.6 340.8L629.5 335L631.9 336.8L633.9 335.8L634.9 338.4Z","M560.2 348.3L561.2 350.2L558.7 353.4L552.8 355.8L546.5 353.9L542.4 348.8L535.2 344.2L530.3 344.6L523.6 343.1L520.2 339.5L522.1 337L525.2 335.9L535.1 335L538.8 335.9L542.2 333.8L545.1 337.5L548 338.2L548.9 341.4L553.4 341.4L560.2 348.3Z","M653.8 310.7L653.5 313.6L638.5 316.1L636.5 314.9L641.1 311L637.8 311.8L639.6 308.9L641.6 308.9L642.3 310.5L649.8 309.3L653.8 310.7Z","M627.8 310.9L620.1 316.2L620.3 318.2L618.5 317.3L616.5 318.7L612.7 317.4L618.2 313.6L615.7 312.9L616.7 311.8L620 311.4L618.9 313.6L620.5 314.1L621.6 310.8L622.9 311.4L625.1 309.9L627.8 310.9Z","M616.2 361.9L616.6 363.8L613 365L612.3 366.7L607.1 368.7L603.9 368.4L603.7 365.9L608.8 364.5L616.1 358.5L616.2 361.9Z","M636 310.8L632.5 317.7L630.6 317.9L629.7 315.3L627.3 315.8L629.8 312.8L631.7 314.3L634.9 310L636 310.8Z","M615.3 311.8L614 314.8L608.2 314.5L611.1 311.3L615.3 311.8Z","M584.9 358.4L586.2 360.1L583.7 362L579.5 361.3L584.9 358.4Z","M533.6 317.2L533.8 318.8L531.4 318.9L531.7 322L529.8 322L530.5 315.6L533.6 317.2Z","M610.9 315.2L611.3 316.2L605.2 318.6L607.8 315.7L610.9 315.2Z","M617.8 352.4L618.7 353.2L616.3 354L616.7 356.3L614.7 356.4L616.2 352.9L617.8 352.4Z","M537.1 319.4L538.6 319.5L536.8 321L536.6 323.3L534.8 322.8L535.2 318.9L536.5 320.4L537.1 319.4Z"]},{"id":"ID-SG","n":"Sulawesi Tenggara","c":[582.6,215.9],"d":["M593.5 203.4L592.6 205L594.4 207.7L591.6 206.4L592.5 208.4L590.6 211.1L593.4 213.8L595.7 214L598 217.2L600.4 217.4L598.1 219.2L600.4 220L601 222.8L604.4 222.6L602.9 220.9L604.4 221.1L605.6 228.2L604.4 229.3L600.7 226.6L602.8 228.8L602.5 230.3L599.1 228.4L591.2 229.9L588.5 231L587.2 233.3L589 237.1L588.2 237.9L579.8 237.8L575 233.3L576.1 225L577.3 224.9L578.2 221.7L570 217.5L570.2 215.9L568.1 215.4L562.4 209.9L562.3 206.7L566.1 202.5L566.5 196.3L569.1 195.4L574.9 198.7L581.5 198L589.9 200.3L593.5 203.4Z","M611 246.2L612.4 247.9L610.9 249.7L605.1 251.3L606 252.7L604 256L602.3 256L602.1 254.9L600 255.7L598.4 252.3L603.8 245.9L602.5 245.8L603.5 242.3L602.4 242.1L604.2 239.9L604.6 233L605.8 230.1L608.6 228.1L612.1 232.5L612.5 237.4L611 235.3L608.9 235.8L606.7 245.5L608.8 244.3L611 246.2Z","M603 239.6L599.2 244.8L600.4 247.8L599.1 250.4L597.9 250.6L597.2 247.6L596.3 249.9L595 249L595.9 248.2L594.1 249.8L592.2 249.3L593.4 244L594.9 242.7L593.3 238L594.5 235.9L601.5 233.1L603 239.6Z","M587.7 246L587.2 251.1L585.5 251.5L582 247L583.1 243.6L585.7 242.9L587.7 246Z","M612.2 219.7L613.2 221.8L612 223.9L610.7 225L608.7 224.3L606.7 220.8L608.4 219.3L612.2 219.7Z"]},{"id":"ID-GO","n":"Gorontalo","c":[594,118.8],"d":["M590.5 111.5L599.7 112.8L604.5 116L607.1 112.9L609.9 113.6L618.1 121.6L617.6 126.9L612.9 126.6L609.4 122.5L581.9 124.4L577.6 121.7L571.8 123.7L571.8 121.2L568.1 118.8L572.4 115.2L575.6 115.4L583.1 112.6L587.2 113.3L590.5 111.5Z"]},{"id":"ID-SA","n":"Sulawesi Utara","c":[634.7,114.9],"d":["M609.9 113.6L611.9 113.6L611.8 112.6L628 115.7L635.6 111.7L637.7 108.1L642.1 107.8L641.1 104.3L647.3 102L647.1 99.7L650.5 96.3L654.6 97.5L654.5 99.5L656 100.8L648.7 112.6L643.6 116.3L639.3 124L636.2 125L621.4 127.9L617.6 126.9L618.1 121.6L609.9 113.6Z","M691.2 40.3L692.3 41.3L689.9 44L689.6 47L687 47.3L689.7 42.6L687.7 41.7L688.5 35.7L691.3 36.8L691.2 40.3Z","M664.9 58.8L664.2 60.5L661.8 59L660.4 53.1L664.9 58.8Z"]},{"id":"ID-MU","n":"Maluku Utara","c":[715.8,115],"d":["M708.3 138.1L709.4 126.9L706.4 124.7L705.3 121.5L707.4 115.7L704.6 114.1L704.6 110.9L702.7 111.1L702.6 107.6L705.6 101.8L707.5 94.1L714.1 86.5L716.5 86.1L712.2 93.7L715.8 96.6L715.8 105.5L707.5 113.4L710 116L712.3 116.1L715.4 110.3L719.4 108.7L719.3 107L717.5 106.5L719.9 103.7L724.9 100.4L731 99.8L730.6 110.5L722 114.4L720.1 116.9L723.4 119.7L730.2 121.7L730.4 126.1L733.3 126.9L734.9 129.1L725.5 125.1L714.7 123.2L713.6 124.2L713.1 133.1L715.1 139.3L720.4 148.9L725 153.2L720.9 152.3L720.9 150.8L716.2 148.7L713.1 142.4L708.3 138.1Z","M657.6 172L657.7 174.2L651.9 174.3L651.2 175.5L647.2 174.5L641 176.9L638.1 176.8L636.4 173.9L637.6 169.6L640.5 168.7L649.9 170.2L651.9 171.7L653.2 171.5L653.5 169.9L654.9 170.3L655.1 172.2L656.7 170.9L657.6 172Z","M718.6 168L718.8 169.6L716.6 170.6L705.4 170.9L702.1 168.8L703.2 164.1L704.5 164.9L707.6 162.3L718.6 168Z","M730.3 80.1L727.7 88.1L721.3 90.6L719.8 84.8L722.4 80.6L727.7 76.9L730.3 80.1Z","M713.1 150.1L710.2 152.8L707.5 149.8L703.8 151.2L704.1 147.4L700.3 144.3L700.8 140.9L703.6 142.6L705.1 140.1L706.4 140.6L708.8 144L707 146.9L708 148.9L711 148.5L713.1 150.1Z","M679.5 172.8L670.9 175.2L660.2 175.6L660.2 174.2L658.1 173.5L659.5 171.9L679.5 172.8Z","M673.9 185L674 186.7L672.7 186.6L670.4 181.7L669.5 177.9L671 176L672.4 177.1L671.9 180.6L673.9 185Z","M699 144.2L696.3 144.4L696.3 139.8L697.7 139.1L700.4 139.7L699 144.2Z","M700.3 149.6L700 151L697.3 150.3L698.3 147L699.6 147L700.3 149.6Z","M748.6 136.5L748.7 138.3L743.4 132.6L748.6 136.5Z","M708.8 159.8L708.3 161L703.9 160.3L705.8 158.9L708.8 159.8Z"]},{"id":"ID-MA","n":"Maluku","c":[747.2,202.7],"d":["M777.4 210.6L776.2 217L758.7 208.5L756.3 205.5L748.1 204.8L749.2 207.8L747.5 208.3L736.2 205.9L736.7 203.7L734.4 202.6L730.4 205.8L730.1 207.6L726 208.2L721.4 202.8L719.4 202.5L719.1 199.7L713.9 210.2L714 205.2L712.1 202L717.8 199.7L718.1 197.9L717 197.6L719.3 195.2L734.2 195.3L738.2 194.1L739.3 197.2L740.9 197.4L745.7 193.8L748.7 193.5L757.9 197.7L767 198.1L771.3 201.1L773 207L776.2 207.6L777.4 210.6Z","M699.2 208.4L698.4 212.5L687.4 216.9L676.8 211.9L673.5 207.9L672.2 203.6L674.4 200.7L676.8 202.2L681.5 199.8L690.5 199.9L696 202.6L695.1 205.2L699.6 206.3L699.2 208.4Z","M861.2 266.3L860 269.9L857.9 270.9L852 267.7L850.8 265.5L852.8 263.7L851.3 263.3L851 261.3L853 258.5L849.2 256.7L852.4 256.8L854.7 252.9L855.7 253.2L855.8 250.6L858.4 251L859.8 252.9L858.5 254.1L861.2 255.8L860 259.4L861.3 260.6L859.8 261.2L860.7 262.3L857.8 261.9L861.5 264.9L859.7 267L861.2 266.3Z","M795.2 289.4L794 290L795.5 293.5L793.8 297.8L788.6 302.7L787 306.4L786.3 304.7L785.1 306.1L782.7 306.1L782.1 302.8L783.6 301.7L782.6 299.7L785.6 299.7L784.1 298.5L785.4 295L789.9 291.7L792.4 287.3L794.3 286.9L794.3 288.2L795.3 287.3L796.2 288.7L795.2 289.4Z","M690.4 300.1L684.5 302.2L682.5 305.3L673.6 303.5L667.5 306.2L668.4 302.8L671.7 298.7L679.5 299.5L685.9 296.6L690.4 300.1Z","M855.3 275.3L855.6 276.7L853.5 277.1L854.2 277.6L851.5 281.5L848.8 282.7L846.4 280.7L847.2 272.8L849.4 273.9L847.4 272L847 266.8L854.7 272.5L855.3 275.3Z","M722.6 209.3L722.7 211.8L720.9 211.5L720.6 213.8L717.6 214.9L719.9 212.1L714.1 214.7L713.6 213.4L715.2 211.6L722.6 209.3Z","M755.2 303.4L753.8 307.2L749.7 303.9L750.7 301.6L754.7 302.1L755.2 303.4Z","M827.2 248.1L825.7 254.2L819.9 262.9L825.6 248.1L827.2 248.1Z","M819 258.3L818.4 261.3L816.6 261.4L815.1 254.4L816.8 254.3L819 258.3Z","M853 268.4L853.9 269L852.1 270.1L848.3 267.2L847.5 263.7L850.7 264.3L849.9 265.7L853 268.4Z","M717.5 308.9L718.3 309.5L716.1 311.7L710.4 308.6L717.5 308.9Z","M857.9 272L856.5 274.3L852.3 270.7L854.4 269.1L857.9 272Z","M782.5 308.9L784.1 308.7L775.1 313.6L778.6 308.9L781 307.8L782.5 308.9Z","M801.3 288.6L801 290L799.1 288L796 287.5L800 286.7L801.3 288.6Z","M730 287.4L729.3 289.2L726.9 287.3L728.9 285.8L730.6 286.8L730 287.4Z","M726.9 209.8L727.7 211L724 212.1L724.7 209.5L726.9 209.8Z","M704.1 295.9L704.3 297.2L701.7 298.6L702 295.4L704.1 295.9Z","M731 209.6L731.2 211.5L729.9 210.5L729.2 211.7L727.6 208.9L731 209.6Z"]},{"id":"ID-PB","n":"Papua Barat","c":[826.5,178.9],"d":["M863.7 225.3L858.8 222.4L859.5 219L865.7 218.5L859.4 217.9L856.1 220.4L852 217L851.6 220.3L847.9 217.7L849 216.3L847.6 214.3L847.2 215.9L845.7 215.4L844.6 216.7L841.3 211L841.1 213.8L838.4 212.8L837.1 208.7L838.4 207L838 203.3L841.5 200.2L843.3 200.7L841.8 196.6L837.7 200.9L836.8 207.2L834.4 206.4L833.8 207.9L836 210L832.1 213.8L833 216.9L828.7 221.3L821.3 221.7L818.9 218.5L817.5 213L818 211.8L820.7 212.1L821.8 210.2L819.4 207.7L819.2 204.3L816.2 205.4L813.6 200.6L808.7 197.1L801.2 196.8L802.7 194L800.8 193.7L808.4 191.3L811 191.7L810.8 192.8L814.3 192.2L817.4 194.2L824 187.1L828.4 185.7L831.7 188.1L831.5 191.3L832.9 187.4L833 190.6L833.5 188L834.5 189.4L836.9 188.3L838 192.2L838.6 187.8L840.9 190.7L840.9 187L839.4 186.2L842.9 187L841.9 185.6L844.9 185.1L842.6 184.9L844 183.8L842 184.1L843.7 183L843.7 181.1L843.3 182.6L840.3 182.3L843.7 180.4L842.6 180.2L843.5 179L837.2 181.8L836.1 180.7L835.1 182L829.7 181.1L822.1 182.8L819.3 182L816.6 183.3L813.8 180.7L808.3 182.4L802.8 178.5L804.5 176.7L802.3 177.1L800.5 174.5L800.2 172.5L802.2 169.7L799.9 170.4L799.3 169.2L801.3 166.8L797.5 168.3L797.2 165.9L795.8 167.5L795.3 166.2L789.4 165.9L788.4 163.8L786.1 163.2L787.4 164.9L784.6 166.5L779.1 164.5L780.8 161.1L784.1 159.9L785.7 156.9L786.5 153.3L785.4 151.3L799.1 148.5L805 143L811.1 141.1L822.7 143.2L831.7 149.2L844.3 149.2L848.5 152.2L845.6 154.3L850.9 162.7L849.5 167.2L846.7 169.9L848.3 183.4L851.9 188L854.8 195.3L856.3 194.7L855.3 188.3L856.6 186.7L858.6 187.7L859.3 194.8L854.5 198.6L849.9 206.5L872.1 214.7L863.7 225.3Z","M786.6 138.7L787.6 139.8L785.6 141.9L782.3 140.6L779.7 141.4L775.8 138.8L774 135.6L772.1 135.5L774.8 139.8L777.7 140L779.1 141.5L774.9 143.2L773.5 139.9L771.1 140.8L770.4 143L769.9 139.2L766.7 139.5L763.3 137.9L767.8 137.9L767.4 136.4L765 137.2L764.7 135.9L765.9 135.3L766.4 136.4L766.4 135.3L776.4 133.7L783.5 135.5L786.6 137.1L786.6 138.7Z","M767 174.3L766 175.2L768 176.2L766.7 177L765.9 175.6L764.1 177.7L761.3 178.2L752.5 174.2L766 169.8L768.1 173.2L767 174.3Z","M781.4 155.2L779.4 162.8L775 160.3L772.6 154.6L777.8 152.8L780.9 153.3L781.4 155.2Z","M778.4 150.4L776.3 152.4L767.2 153.6L768.9 150.9L769.8 151.7L778.4 150.4Z","M773.2 143L772.4 145L770.9 145.1L771.5 143.6L768.6 144.9L769.5 143.1L773.2 143Z"]},{"id":"ID-PA","n":"Papua","c":[946.4,231.9],"d":["M995.1 189.7L995.2 270.2L992.4 278.1L995.2 282.3L995.2 329.9L973.9 310.2L975.4 304.9L977.4 303.5L975.5 304.4L973.6 308.1L961.1 310.4L958.1 309.2L957.3 305.6L958.8 305.5L957.3 305L957.4 307.6L950.7 312.3L949.2 308.6L951 307.6L950.8 303.9L952.5 303.1L954.6 296.6L951.4 295.2L949.7 291.7L945.4 288.7L956 289.7L957.8 287.7L953.9 289.1L949.2 287.6L943.1 282.7L951.1 281.1L956.7 283.9L945.8 278.3L945.7 276.8L948.9 278.1L941.1 271.6L936.7 261.1L939.7 259.4L934.4 258.1L938.9 256L932.6 257.1L932.6 250.2L931 251.7L929.4 248.5L927 249.1L926.9 246.8L925.3 247.3L921.8 244L917.6 243.2L917.4 241.9L915.3 241.7L915.5 240L914.2 241.7L911.4 240.5L911.7 239L910.4 240.2L908.3 239.6L908.8 238.6L905.6 239.8L886.9 230.7L870.4 229.5L863.7 225.3L872.1 214.7L849.9 206.5L854.5 198.6L859.3 194.8L860.5 198L863.2 196.1L862.5 201.2L864.2 203.9L865.6 203.4L866 205.4L873.7 206.7L877.3 205.8L879.3 202.7L882.6 201L882.7 199.5L886.3 197.5L888.4 192L893.7 188.8L896.1 181.8L899.4 180.8L904.1 182.2L909.1 179.5L913.3 179L914.5 178L913.9 175.6L911.7 174.3L912.1 172.4L927.6 165.3L932.6 168.3L945.4 172.2L949.2 175.6L954.9 177L969.4 184.4L977.5 183.6L981.3 186.5L982.3 185.2L990.2 187.5L989.7 190.4L995.1 189.7Z","M951.3 296.2L954.2 296.9L952.1 302.6L950.2 303.8L950.5 307.7L945.3 309.7L939.1 314.9L927.8 314.2L923.2 315.2L925.8 307.6L932.9 296.5L939.5 293.2L946.5 292.2L948.4 292.5L951.3 296.2Z","M896 157.2L891.4 159.9L885.5 159.1L882.9 151.7L880.6 152.7L876.8 149.9L876.3 150.7L874.4 147.3L883.1 149.8L885.1 148.8L892.2 156.6L896 157.2Z","M906.2 171.7L907.3 172.4L893.7 174.8L881.9 170.3L877.1 169.9L875.5 168.3L906.2 171.7Z","M950.4 313.3L950.3 314.8L942.8 313.5L945.6 310.1L948 309.5L950.4 313.3Z","M866.3 155.6L864.8 158.1L862.1 155.8L863.7 153.8L865.4 155L864.8 156.7L866.3 155.6Z","M947.3 279.7L948 280.8L946.5 281.6L944.4 278.6L947.3 279.7Z"]}]}/*END*/;
  const IDS = MAP.p.map((p) => p.id);
  // provinces created after this data set: their land is inside an older province's shape
  const NEWER_IN = { "ID-KU": "ID-KI", "ID-PE": "ID-PA", "ID-PS": "ID-PA", "ID-PT": "ID-PA", "ID-PD": "ID-PA" };
  // root = .mp-idmap, an empty box. The primitive adds an SVG with every province. With `draw` the outlines draw in west
  // to east and the shapes fill; then the provinces of `highlight` light up one after another, `interval` apart. With
  // `pins` each lit province gets a dot at its label point and, when `values` has an entry for it, that text above the dot.
  // `accumulate` keeps earlier provinces lit; otherwise only the current one stays (the last one stays at the end).
  P.define("indonesia-map", Object.assign({}, C, { highlight: [], values: null, pins: true, draw: true, interval: 0.7, accumulate: false, tone: "accent" }), (tl, target, v) => {
    const id = "indonesia-map";
    P.oneOf(id, "tone", v.tone, Object.keys(TONE));
    P.num(id, "interval", v.interval, 0.1, 5);
    for (const k of ["pins", "draw", "accumulate"]) if (typeof v[k] !== "boolean") throw new Error("E_PRIM_VAR indonesia-map: " + k + " must be true or false");
    if (!Array.isArray(v.highlight) || v.highlight.length > IDS.length) throw new Error("E_PRIM_VAR indonesia-map: highlight must be a list of up to " + IDS.length + " province ids");
    v.highlight.forEach((h, i) => {
      if (NEWER_IN[h]) throw new Error("E_PRIM_VAR indonesia-map: highlight[" + i + "] " + h + " is not in the map data: the shapes have the 33 provinces of Natural Earth 5.2.0, and this one is part of " + NEWER_IN[h]);
      if (IDS.indexOf(h) < 0) throw new Error("E_PRIM_VAR indonesia-map: highlight[" + i + "] " + JSON.stringify(h) + " is not a province id (ISO 3166-2:ID such as ID-JK; known: " + IDS.join(", ") + ")");
      if (v.highlight.indexOf(h) !== i) throw new Error("E_PRIM_VAR indonesia-map: highlight lists " + h + " twice");
    });
    const values = v.values == null ? {} : v.values;
    if (typeof values !== "object" || Array.isArray(values)) throw new Error("E_PRIM_VAR indonesia-map: values must be an object of province id to text or number, or null");
    for (const k of Object.keys(values)) {
      if (v.highlight.indexOf(k) < 0) throw new Error("E_PRIM_VAR indonesia-map: values has " + JSON.stringify(k) + ", which is not in highlight");
      const x = values[k];
      if (!(typeof x === "string" && x.trim()) && !(typeof x === "number" && isFinite(x))) throw new Error("E_PRIM_VAR indonesia-map: values[" + JSON.stringify(k) + "] must be non-empty text or a finite number");
      if (String(x).length > 14) throw new Error("E_PRIM_VAR indonesia-map: values[" + JSON.stringify(k) + "] is longer than 14 characters (a pin label is short, e.g. \"1.280\" or \"Rp 2 M\")");
    }
    const root = P.one(target, id);
    const n = v.highlight.length, drawS = v.draw ? 1.2 : 0;
    const p = P.plan(v, drawS + (n ? 0.1 + (n - 1) * v.interval + 0.5 : 0.4), { hold: 1.2 });
    const k = p.k, f = (x) => Math.max(P.frames(1), P.q(x * k)), tm = (x) => P.q(p.at + x * k);
    root.style.aspectRatio = MAP.w + " / " + MAP.h;
    const svg = P.tagId(P.svg("svg", { class: "mp-idmap-svg", "data-mp": "map", viewBox: "0 0 " + MAP.w + " " + MAP.h }), root, "map");
    svg.style.setProperty("--mp-tone", TONE[v.tone]);
    root.insertBefore(svg, root.firstChild);
    const pathsOf = (parent, d, extra) => d.map((s) => P.svg("path", Object.assign({ d: s }, extra || {}), parent));
    MAP.p.forEach((pr, i) => {
      const g = P.tagId(P.svg("g", { class: "mp-idmap-prov", "data-id": pr.id }, svg), root, pr.id.toLowerCase());
      const ps = pathsOf(g, pr.d, v.draw ? { pathLength: "1", "stroke-dasharray": "1 2" } : null);
      if (!v.draw) return;
      const off = (i / (MAP.p.length - 1)) * 0.6;
      tl.fromTo(ps, { strokeDashoffset: 1 }, { strokeDashoffset: 0, duration: f(0.6), ease: E.move }, tm(off));
      tl.fromTo(g, { fillOpacity: 0 }, { fillOpacity: 1, duration: f(0.4), ease: E.land }, tm(off + 0.35));
    });
    const lit = v.highlight.map((h) => {
      const pr = MAP.p[IDS.indexOf(h)];
      const g = P.tagId(P.svg("g", { class: "mp-idmap-lit", "data-id": h }, svg), root, "lit-" + h.toLowerCase());
      pathsOf(g, pr.d);
      let pin = null, val = null;
      if (v.pins) {
        pin = P.tagId(document.createElement("div"), root, "pin-" + h.toLowerCase());
        pin.className = "mp-idmap-pin";
        pin.style.left = (pr.c[0] / MAP.w * 100).toFixed(2) + "%"; pin.style.top = (pr.c[1] / MAP.h * 100).toFixed(2) + "%";
        const dot = document.createElement("span"); dot.className = "mp-idmap-dot"; pin.appendChild(dot);
        if (h in values) { val = document.createElement("span"); val.className = "mp-idmap-val"; val.textContent = String(values[h]); pin.appendChild(val); }
        root.appendChild(pin); pin.__dot = dot;
      }
      return { g, pin, dot: pin && pin.__dot, val };
    });
    lit.forEach((o, i) => {
      const t0 = drawS + 0.1 + i * v.interval;
      tl.fromTo(o.g, { opacity: 0 }, { opacity: 1, duration: f(0.35), ease: E.land }, tm(t0));
      if (o.dot) tl.fromTo(o.dot, { scale: 0 }, { scale: 1, duration: f(0.35), ease: E.overshoot }, tm(t0 + 0.1));
      if (o.val) tl.fromTo(o.val, { opacity: 0, y: 8 }, { opacity: 1, y: 0, duration: f(0.35), ease: E.land }, tm(t0 + 0.2));
      if (!v.accumulate && i > 0) {
        const q = lit[i - 1], gone = [q.g, q.dot, q.val].filter(Boolean);
        tl.fromTo(gone, { opacity: 1 }, { opacity: 0, duration: f(0.3), ease: E.launch, immediateRender: false }, tm(t0));
      }
    });
    if (p.exitOn) tl.fromTo(root, { opacity: 1 }, { opacity: 0, duration: p.exitDur, ease: E.launch, immediateRender: false }, p.exitAt);
    return p.result;
  });
})(window.MosioPrims);
(function (P) {
  "use strict";
  const T = { at: 0, duration: null, motion: null };
  const E = P.EASE;
  const circ = (r, cx, cy) => "circle(" + r + "% at " + cx + "% " + cy + "%)";
  // mode "between": `from` shrinks to a point and uncovers `to` (stack: from above to).
  // mode "out": `from` shrinks away; mode "in": `to` opens from a point. Out + in make a transition across a hard scene cut.
  P.define("iris", Object.assign({}, T, { from: null, to: null, mode: "between", cx: 50, cy: 50 }), (tl, target, v) => {
    const p = P.plan(v, 0.7, { noExit: true, hold: 0 });
    const R = 150;
    const A = v.from ? P.one(v.from, "iris from") : null, B = v.to ? P.one(v.to, "iris to") : null;
    if (v.mode !== "in" && !A) throw new Error("E_PRIM_VAR iris: mode " + v.mode + " needs 'from'");
    if (v.mode !== "out" && !B) throw new Error("E_PRIM_VAR iris: mode " + v.mode + " needs 'to'");
    if (A) A.style.zIndex = 2;
    if (B) B.style.zIndex = v.mode === "in" ? 2 : 1;
    if (v.mode !== "in") tl.fromTo(A, { clipPath: circ(R, v.cx, v.cy) }, { clipPath: circ(0, v.cx, v.cy), duration: p.dur, ease: E.move }, p.at);
    else tl.fromTo(B, { clipPath: circ(0, v.cx, v.cy) }, { clipPath: circ(R, v.cx, v.cy), duration: p.dur, ease: E.move }, p.at);
    return p.result;
  });
})(window.MosioPrims);
(function (P) {
  "use strict";
  const E = P.EASE;
  const PAN = { left: [1, 0], right: [-1, 0], up: [0, 1], down: [0, -1], none: [0, 0] };
  // Fixed speed (scale_per_s) up to max_scale; a longer slot holds at the end instead of crawling.
  P.define("ken-burns", { at: 0, duration: 4, scale_per_s: 0.03, max_scale: 1.2, pan: "right", pan_pct: 4 }, (tl, target, v) => {
    const pan = PAN[v.pan];
    if (!pan) throw new Error("E_PRIM_VAR ken-burns: pan must be left, right, up, down or none");
    const els = P.all(target);
    const at = P.q(v.at), slot = v.duration;
    const move = Math.min(slot, (v.max_scale - 1) / v.scale_per_s);
    const frac = move / ((v.max_scale - 1) / v.scale_per_s);   // share of the full zoom reached
    for (const el of els) if (el.parentElement) el.parentElement.style.overflow = "hidden";
    tl.fromTo(els, { scale: 1, xPercent: 0, yPercent: 0 },
      { scale: 1 + (v.max_scale - 1) * frac, xPercent: pan[0] * v.pan_pct * frac, yPercent: pan[1] * v.pan_pct * frac, duration: P.q(move), ease: E.drift }, at);
    const end = P.q(at + slot);
    return { at, end, entrance_end: P.q(at + move), exit_at: null, hold_s: P.q(Math.max(0, end - at - move)) };
  });
})(window.MosioPrims);
(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  // Letters drop (or rise) into place one frame apart, each with a small tilt that straightens. `order` picks where the cascade starts.
  P.define("letter-cascade", Object.assign({}, C, { from: "bottom", distance_pct: 70, tilt_deg: 10, order: "start", stagger: null }), (tl, target, v) => {
    P.oneOf("letter-cascade", "from", v.from, ["bottom", "top"]);
    P.oneOf("letter-cascade", "order", v.order, ["start", "end", "center", "edges"]);
    const els = P.all(target);
    const chars = els.flatMap((el) => P.split(el, "chars"));
    const st = v.stagger != null ? v.stagger : P.frames(P.RULES.letterStaggerFrames);
    const p = P.plan(v, 0.55, { n: chars.length, stagger: st, hold: P.readTime(P.countWords(els)) });
    P.openMasks(els);
    const sign = v.from === "top" ? -1 : 1;
    tl.fromTo(chars, { opacity: 0, yPercent: sign * v.distance_pct, rotation: sign * v.tilt_deg }, { opacity: 1, yPercent: 0, rotation: 0, duration: p.dur, ease: E.land, stagger: { each: p.stag, from: v.order } }, p.at);
    if (p.exitOn) tl.fromTo(els, { opacity: 1 }, { opacity: 0, duration: p.exitDur, ease: E.launch, immediateRender: false }, p.exitAt);
    return p.result;
  });
})(window.MosioPrims);
(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  const TONE = { accent: "var(--accent)", main: "var(--main)" };
  // root = a sized box (.mp-line-chart) with optional [data-mp=dot] and [data-mp=label] (the end value, written in the
  // HTML). The primitive adds an SVG with a baseline and the line of `data` (evenly spaced, first value at the left
  // edge), which draws left to right; then the dot lands on the last point and the label rises above it. The vertical
  // range is `min`..`max` (null = the data's own); `smooth` bends the line through the points.
  P.define("line-draw", Object.assign({}, C, { data: null, min: null, max: null, smooth: false, tone: "main" }), (tl, target, v) => {
    const id = "line-draw";
    P.numbers(id, "data", v.data, 2, 400);
    P.oneOf(id, "tone", v.tone, Object.keys(TONE));
    for (const key of ["min", "max"]) if (v[key] != null && (typeof v[key] !== "number" || !isFinite(v[key]))) throw new Error("E_PRIM_VAR line-draw: " + key + " must be a number or null");
    if (typeof v.smooth !== "boolean") throw new Error("E_PRIM_VAR line-draw: smooth must be true or false");
    const lo = v.min != null ? v.min : Math.min.apply(null, v.data), hi0 = v.max != null ? v.max : Math.max.apply(null, v.data);
    if (hi0 < lo) throw new Error("E_PRIM_VAR line-draw: max is below min");
    // flat data gets a range around its value; a range that is not a finite positive number (overflow, or a step lost to
    // float precision on huge values) would draw NaN, so it is refused
    const hi = hi0 > lo ? hi0 : lo + Math.max(1, Math.abs(lo) * 1e-6);
    if (!(isFinite(hi - lo) && hi - lo > 0)) throw new Error("E_PRIM_VAR line-draw: the data range " + lo + ".." + hi0 + " is too large to draw (scale the values or set min/max)");
    const root = P.one(target, id), dot = P.part(root, "dot"), label = P.part(root, "label");
    const p = P.plan(v, 1.2, { hold: P.readTime(P.countWords([label].filter(Boolean))) });
    const k = p.k, f = (x) => Math.max(P.frames(1), P.q(x * k));
    const W = root.offsetWidth, H = root.offsetHeight, fs = P.tokenPx(root, "fs-body") || 48, inset = 0.3 * fs;
    const r1 = (x) => Math.round(x * 10) / 10, n = v.data.length;
    const pts = v.data.map((d, i) => [inset + (i / (n - 1)) * (W - 2 * inset), inset + (1 - (Math.min(hi, Math.max(lo, d)) - lo) / (hi - lo)) * (H - 2 * inset)]);
    let d = "M" + r1(pts[0][0]) + " " + r1(pts[0][1]);
    for (let i = 1; i < n; i++) {
      const q = pts[i];
      if (!v.smooth) { d += " L" + r1(q[0]) + " " + r1(q[1]); continue; }
      // Catmull-Rom through the points, as cubic Beziers (closed form, no state)
      const a = pts[Math.max(0, i - 2)], b = pts[i - 1], c = pts[Math.min(n - 1, i + 1)];
      const c1 = [b[0] + (q[0] - a[0]) / 6, b[1] + (q[1] - a[1]) / 6], c2 = [q[0] - (c[0] - b[0]) / 6, q[1] - (c[1] - b[1]) / 6];
      d += " C" + [c1, c2, q].map((z) => r1(z[0]) + " " + r1(z[1])).join(" ");
    }
    const svg = P.tagId(P.svg("svg", { class: "mp-line-svg", "data-mp": "line", viewBox: "0 0 " + W + " " + H }, root), root, "line");
    svg.style.setProperty("--mp-tone", TONE[v.tone]);
    const base = P.svg("path", { class: "mp-line-base", d: "M" + r1(inset) + " " + r1(H - inset * 0.5) + " H" + r1(W - inset) }, svg);
    const line = P.svg("path", { class: "mp-line-path", pathLength: "1", "stroke-dasharray": "1 2", d }, svg);
    if (dot || label) root.insertBefore(svg, root.firstChild);   // the dot and the label paint above the line
    const tEnd = P.q(p.at + p.dur);
    tl.fromTo(base, { opacity: 0 }, { opacity: 1, duration: f(0.3), ease: E.land }, p.at);
    gsap.set(line, { opacity: 0 });   // until it starts: a zero-length dash would still paint its round cap
    P.setAt(tl, line, { opacity: 1 }, p.at);
    tl.fromTo(line, { attr: { "stroke-dashoffset": 1 } }, { attr: { "stroke-dashoffset": 0 }, duration: p.dur, ease: E.move }, p.at);
    const last = pts[n - 1];
    if (dot) {
      gsap.set(dot, { left: r1(last[0]), top: r1(last[1]), xPercent: -50, yPercent: -50 });
      tl.fromTo(dot, { opacity: 0, scale: 0.2 }, { opacity: 1, scale: 1, duration: f(0.25), ease: E.overshoot }, P.q(tEnd - f(0.05)));
    }
    if (label) {
      gsap.set(label, { left: r1(last[0]), top: r1(last[1] - 0.45 * fs), xPercent: -100 });
      tl.fromTo(label, { opacity: 0, yPercent: -60 }, { opacity: 1, yPercent: -100, duration: f(0.35), ease: E.land }, tEnd);
    }
    if (p.exitOn) tl.fromTo(root, { opacity: 1 }, { opacity: 0, duration: p.exitDur, ease: E.launch, immediateRender: false }, p.exitAt);
    return Object.assign({}, p.result, { end_px: last.map(r1) });
  });
})(window.MosioPrims);
(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  // root holds [data-mp=bar], [data-mp=name], optional [data-mp=role]. The bar grows, then name and role slide in.
  P.define("lower-third", Object.assign({}, C, { stagger: 0.1 }), (tl, target, v) => {
    const root = P.one(target, "lower-third");
    const bar = P.part(root, "bar"), name = P.part(root, "name", true), role = P.part(root, "role");
    const texts = [name, role].filter(Boolean);
    const p = P.plan(v, 0.6, { n: texts.length, stagger: v.stagger, hold: P.readTime(P.countWords(texts)) + 1 });
    const d = Math.max(P.frames(1), P.q(0.4 * p.k));
    if (bar) tl.fromTo(bar, { scaleY: 0.05 }, { scaleY: 1, duration: d, ease: E.land }, p.at);
    tl.fromTo(texts, { opacity: 0, xPercent: -12 }, { opacity: 1, xPercent: 0, duration: p.dur, ease: E.land, stagger: p.stag }, P.q(p.at + P.frames(3)));
    if (p.exitOn) tl.fromTo(root, { opacity: 1, xPercent: 0 }, { opacity: 0, xPercent: -6, duration: p.exitDur, ease: E.launch, immediateRender: false }, p.exitAt);
    return p.result;
  });
})(window.MosioPrims);
(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  // root = an empty box (.mp-com). A card with `slots` dashed circles (6 to 10): `filled` stamps press in one after another,
  // each tilted by a seeded angle; the counter steps up with them. When filled reaches slots - 1 the last slot opens as the
  // reward. Stamps land on whole steps of `stamp_gap`; the counter changes on the stamp, never between.
  P.define("loyalty-stamp-card", Object.assign({}, C, { shop: "Kopi Senja", card_title: "Kartu stempel", slots: 10, filled: 9, reward: "GRATIS 1", note: "Beli 9 kopi, yang ke-10 gratis", stamp_gap: 0.26, seed: 11 }), (tl, target, v) => {
    const id = "loyalty-stamp-card";
    P.str(id, "shop", v.shop, 28); P.str(id, "card_title", v.card_title, 28); P.str(id, "reward", v.reward, 10); P.str(id, "note", v.note, 48);
    P.int(id, "slots", v.slots, 6, 10); P.int(id, "filled", v.filled, 0, 10); P.num(id, "stamp_gap", v.stamp_gap, 0.12, 0.6); P.int(id, "seed", v.seed, 1, 999);
    const slots = v.slots, stamps = Math.min(v.filled, slots - 1), reward = v.filled >= slots - 1, rnd = P.rng(v.seed);
    const root = P.one(target, id), card = P.tagId(P.el("div", "mp-lsc", root), root, "card");
    const head = P.el("div", "mp-lsc-head", card), left = P.el("div", "", head);
    P.el("div", "mp-lsc-shop", left, v.shop); if (v.card_title) P.el("div", "mp-lsc-sub", left, v.card_title);
    const count = P.el("div", "mp-lsc-count", head), setCount = (k) => { count.textContent = String(Math.round(k)); P.el("span", "", count, "/" + slots); };
    setCount(0);
    const grid = P.el("div", "mp-lsc-grid", card); grid.style.gridTemplateColumns = "repeat(" + Math.ceil(slots / 2) + ", 1fr)";
    const cells = [], inks = [];
    for (let i = 0; i < slots; i++) {
      const cell = P.el("div", "mp-lsc-slot", grid), ring = P.el("i", "mp-lsc-ring", cell), num = P.el("span", "", cell, String(i + 1));
      cells.push({ cell, ring, num });
      if (i < stamps) {
        const sv = P.svg("svg", { viewBox: "0 0 100 100" }, cell), g = P.svg("g", { class: "mp-lsc-ink" }, sv);
        P.svg("circle", { cx: 50, cy: 50, r: 42, "stroke-width": 4.5 }, g); P.svg("circle", { cx: 50, cy: 50, r: 34, "stroke-width": 1.6 }, g);
        const pts = [];
        for (let k = 0; k < 10; k++) { const r = k % 2 ? 11 : 24, a = -Math.PI / 2 + (k * Math.PI) / 5; pts.push((50 + r * Math.cos(a)).toFixed(2) + "," + (50 + r * Math.sin(a)).toFixed(2)); }
        P.svg("polygon", { points: pts.join(" "), class: "mp-lsc-fill" }, g);
        inks.push({ sv, c: cells[i], rot: Math.round((rnd() - 0.5) * 24) });
      }
    }
    const gift = reward ? P.el("div", "mp-lsc-gift", cells[slots - 1].cell, v.reward) : null;
    const note = v.note ? P.el("div", "mp-lsc-note", card, v.note) : null;
    const g = v.stamp_gap, t0 = 0.95, tg = t0 + stamps * g + 0.45;
    const p = P.plan(v, (reward ? tg + 0.9 : t0 + stamps * g + 0.6), { hold: 1.2 }), s = P.sched(p);
    tl.fromTo(card, { opacity: 0, yPercent: 8 }, { opacity: 1, yPercent: 0, duration: s.d(0.6), ease: E.land }, s.t(0.1));
    inks.forEach((o, i) => {
      const t = t0 + i * g;
      tl.fromTo(o.sv, { scale: 1.9, opacity: 0, rotation: o.rot }, { scale: 1, opacity: 1, rotation: o.rot, duration: s.d(0.14), ease: E.launch, immediateRender: false }, s.t(t));
      tl.fromTo([o.c.num, o.c.ring], { opacity: 1 }, { opacity: 0, duration: s.d(0.06), immediateRender: false }, s.t(t + 0.1));
      tl.fromTo(o.c.cell, { scale: 1 }, { scale: 0.94, duration: s.d(0.06), ease: E.land, immediateRender: false }, s.t(t + 0.13));
      tl.to(o.c.cell, { scale: 1, duration: s.d(0.22), ease: E.overshoot, immediateRender: false }, s.t(t + 0.19));
    });
    if (stamps > 0) {
      const st = { v: 0 };
      tl.fromTo(st, { v: 0 }, { v: stamps, duration: s.d(stamps * g), ease: "steps(" + stamps + ")", immediateRender: false, onUpdate: () => { count.textContent = String(Math.round(st.v)); P.el("span", "", count, "/" + slots); } }, s.t(t0 + 0.14 - g));
    }
    if (gift) {
      const last = cells[slots - 1];
      tl.fromTo(gift, { scale: 0, opacity: 0 }, { scale: 1, opacity: 1, duration: s.d(0.5), ease: E.overshoot, immediateRender: false }, s.t(tg));
      tl.fromTo([last.num, last.ring], { opacity: 1 }, { opacity: 0, duration: s.d(0.06), immediateRender: false }, s.t(tg));
      count.style.transformOrigin = "100% 60%";
      tl.fromTo(count, { scale: 1 }, { scale: 1.12, duration: s.d(0.15), ease: E.land, immediateRender: false }, s.t(tg + 0.25));
      tl.to(count, { scale: 1, duration: s.d(0.3), ease: E.land, immediateRender: false }, s.t(tg + 0.4));
    }
    void note; P.exitFade(tl, p, card);
    return p.result;
  });
})(window.MosioPrims);
(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  // direction of travel -> [gradient angle, axis, hidden position, shown position]
  const DIR = { left: [90, "x", "100% 0%", "0% 0%"], right: [270, "x", "0% 0%", "100% 0%"], down: [180, "y", "0% 100%", "0% 0%"], up: [0, "y", "0% 0%", "0% 100%"] };
  // The text is seen through a soft-edged mask that travels across it. `from` is where the edge starts, `feather_pct` how soft it is.
  P.define("mask-reveal", Object.assign({}, C, { from: "left", feather_pct: 35 }), (tl, target, v) => {
    P.oneOf("mask-reveal", "from", v.from, Object.keys(DIR));
    const [angle, axis, hidden, shown] = DIR[v.from];
    const els = P.all(target);
    const p = P.plan(v, 0.9, { n: els.length, stagger: 0.12, hold: P.readTime(P.countWords(els)) });
    const f = Math.max(0.05, Math.min(1, v.feather_pct / 100));
    const size = (2 + f) * 100, solid = 100 / (2 + f), clear = 100 * (1 + f) / (2 + f);
    const img = "linear-gradient(" + angle + "deg, black 0%, black " + solid.toFixed(3) + "%, transparent " + clear.toFixed(3) + "%, transparent 100%)";
    const sz = axis === "x" ? size.toFixed(3) + "% 100%" : "100% " + size.toFixed(3) + "%";
    for (const el of els) {
      for (const k of ["maskImage", "webkitMaskImage"]) el.style[k] = img;
      for (const k of ["maskSize", "webkitMaskSize"]) el.style[k] = sz;
      for (const k of ["maskRepeat", "webkitMaskRepeat"]) el.style[k] = "no-repeat";
    }
    tl.fromTo(els, { maskPosition: hidden }, { maskPosition: shown, duration: p.dur, ease: E.move, stagger: p.stag }, p.at);
    if (p.exitOn) tl.fromTo(els, { opacity: 1 }, { opacity: 0, duration: p.exitDur, ease: E.launch, immediateRender: false }, p.exitAt);
    return p.result;
  });
})(window.MosioPrims);
(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  const ITEMS = [["Nasi Ayam Bakar", 25000, "sambal matah, lalapan"], ["Soto Betawi", 28000, "kuah santan gurih"], ["Mie Goreng Jawa", 22000, "pakai telur bebek"], ["Es Teh Serai", 8000, "segar, tidak terlalu manis"]].map((a) => ({ name: a[0], price: a[1], note: a[2] }));
  // root = an empty box (.mp-com). A kicker and title, then 2 to 8 menu rows (name, dotted leader, price in whole rupiah) slide in one by
  // one; the type size follows the number of rows, and row notes show only up to 5 rows. A note, a footer (name, line, button) and a light
  // sweep along the prices follow.
  P.define("menu-price-board", Object.assign({}, C, { kicker: "Dari dapur kami,", title: "Menu Hari Ini", items: ITEMS, note: "favorit!", footer_name: "Dapur Mama Ika", footer_line: "Buka setiap hari 10.00–21.00", footer_button: "Pesan: 0812-3456-7890" }), (tl, target, v) => {
    const id = "menu-price-board";
    P.str(id, "kicker", v.kicker, 24); P.str(id, "title", v.title, 28); P.str(id, "note", v.note, 16); P.str(id, "footer_name", v.footer_name, 28); P.str(id, "footer_line", v.footer_line, 40); P.str(id, "footer_button", v.footer_button, 28);
    const rows = P.objs(id, "items", v.items, 2, 8), N = rows.length;
    rows.forEach((r, i) => { P.str(id, "items[" + i + "].name", r.name, 24); P.int(id, "items[" + i + "].price", r.price, 0, 1e9); P.str(id, "items[" + i + "].note", r.note, 32); });
    const root = P.one(target, id), wrap = P.tagId(P.el("div", "mp-mpb is-n" + (N <= 4 ? "4" : N <= 6 ? "6" : "8"), root), root, "board");
    const kicker = v.kicker ? P.el("div", "mp-mpb-kicker", wrap, v.kicker) : null, title = P.el("span", "", P.el("div", "mp-mpb-mask", wrap), v.title); title.className = "mp-mpb-title";
    const list = P.el("div", "mp-mpb-list", wrap), showNote = N <= 5;
    const items = rows.map((r, i) => {
      const it = P.tagId(P.el("div", "mp-mpb-item", list), root, "item-" + (i + 1)), left = P.el("div", "mp-mpb-left", it);
      P.el("div", "mp-mpb-name", left, r.name); if (showNote && r.note) P.el("span", "mp-mpb-sub", left, r.note);
      const dots = P.el("i", "mp-mpb-dots", it), price = P.el("div", "mp-mpb-price", it, P.rp(r.price));
      return { it, dots, price };
    });
    const hand = v.note ? P.el("div", "mp-mpb-hand", wrap, v.note) : null;
    const foot = P.el("div", "mp-mpb-foot", wrap), fparts = [];
    if (v.footer_name) fparts.push(P.el("div", "mp-mpb-fname", foot, v.footer_name)); if (v.footer_line) fparts.push(P.el("div", "mp-mpb-fline", foot, v.footer_line)); if (v.footer_button) fparts.push(P.el("div", "mp-mpb-fbtn", foot, v.footer_button));
    const t0 = 1.6, step = Math.min(0.55, 3.2 / N), done = t0 + (N - 1) * step + 0.9, sw = done + 1.6, sstep = Math.min(0.3, 1.5 / N);
    const p = P.plan(v, sw + N * sstep + 0.5, { hold: 1.2 }), s = P.sched(p);
    if (kicker) tl.fromTo(kicker, { yPercent: -60, opacity: 0 }, { yPercent: 0, opacity: 1, duration: s.d(0.6), ease: E.land }, s.t(0.3));
    tl.fromTo(title, { yPercent: 115 }, { yPercent: 0, duration: s.d(0.8), ease: E.land }, s.t(0.5));
    items.forEach((o, i) => {
      const at = t0 + i * step;
      tl.fromTo(o.it, { xPercent: -15, opacity: 0 }, { xPercent: 0, opacity: 1, duration: s.d(0.55), ease: E.land }, s.t(at));
      tl.fromTo(o.dots, { scaleX: 0 }, { scaleX: 1, duration: s.d(0.5), ease: E.land }, s.t(at + 0.2));
      tl.fromTo(o.price, { scale: 0.4, opacity: 0 }, { scale: 1, opacity: 1, duration: s.d(0.45), ease: E.land }, s.t(at + 0.45));
      tl.fromTo(o.price, { scale: 1 }, { scale: 1.08, duration: s.d(0.25), yoyo: true, repeat: 1, ease: "sine.inOut", immediateRender: false }, s.t(sw + i * sstep));
    });
    if (hand) tl.fromTo(hand, { yPercent: 60, opacity: 0 }, { yPercent: 0, opacity: 1, duration: s.d(0.5), ease: E.land }, s.t(done));
    if (fparts.length) tl.fromTo(fparts, { yPercent: 60, opacity: 0 }, { yPercent: 0, opacity: 1, duration: s.d(0.6), ease: E.land, stagger: s.d(0.18) }, s.t(done + 0.3));
    P.exitFade(tl, p, wrap);
    return p.result;
  });
})(window.MosioPrims);
(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  // root = an empty box (.mp-com). 2 to 6 nested frames, one word each; the camera zooms through them: each step shrinks the next frame to
  // full size (every frame is `ratio` times the size of the one before it). The last word is the accent one and carries `lockup`.
  // Position of every frame is a closed form of one progress number, so any frame renders on its own.
  P.define("nested-zoom-words", Object.assign({}, C, { words: ["Dari", "biji", "ke", "gelasmu"], lockup: "Kopi Senja · Jl. Melati 12", ratio: 0.36 }), (tl, target, v) => {
    const id = "nested-zoom-words";
    const words = P.strings(id, "words", v.words, 2, 6, 14); P.str(id, "lockup", v.lockup, 40); P.num(id, "ratio", v.ratio, 0.25, 0.6);
    const N = words.length, r = v.ratio, root = P.one(target, id), world = P.tagId(P.el("div", "mp-nzw", root), root, "zoom"), frames = [];
    const cy = [0]; for (let k = 0; k < N - 1; k++) cy.push(cy[k] + Math.pow(r, k) * 0.14);
    words.forEach((w, i) => {
      const f = P.el("div", "mp-nzw-frame" + (i % 2 ? " is-tint" : ""), world), last = i === N - 1, wd = P.el("div", "mp-nzw-word" + (last ? " is-last" : ""), f, w);
      const fs = Math.min(last ? 5.2 : 3.4, (52 * 0.84) / Math.max(2, w.length * 0.56)); wd.style.fontSize = fs + "em";
      wd.style.top = (last ? 13 - fs * 0.62 : 26 * 0.17 - fs * 0.5) + "em";
      if (last && v.lockup) { const lk = P.el("div", "mp-nzw-lock", f, v.lockup); lk.style.top = 13 + fs * 0.62 + 0.8 + "em"; }
      frames.push(f);
    });
    const st = { p: 0 };
    const draw = () => {
      const i0 = Math.min(N - 2, Math.floor(st.p)), fr = st.p - i0, c = cy[i0] + (cy[i0 + 1] - cy[i0]) * fr, S = Math.pow(r, -st.p);
      frames.forEach((f, i) => {
        const sc = Math.pow(r, i - st.p);
        if (sc > 3.6) { f.style.display = "none"; return; }
        f.style.display = ""; f.style.transform = "translate(0%," + ((cy[i] - c) * S * 100).toFixed(3) + "%) scale(" + sc.toFixed(5) + ")";
      });
    };
    draw();
    const t0 = 0.9, stepT = 1.1, zt = 0.8, p = P.plan(v, t0 + (N - 1) * stepT + 0.4, { hold: 1.2 }), s = P.sched(p);
    tl.fromTo(world, { opacity: 0, scale: 0.9 }, { opacity: 1, scale: 1, duration: s.d(0.7), ease: E.land }, s.t(0.05));
    for (let k = 0; k < N - 1; k++) tl.fromTo(st, { p: k }, { p: k + 1, duration: s.d(zt), ease: E.move, immediateRender: false, onUpdate: draw }, s.t(t0 + k * stepT + (stepT - zt)));
    P.exitFade(tl, p, world);
    return p.result;
  });
})(window.MosioPrims);
(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  // root = .mp-notifs. Either write the cards in the HTML (.mp-notif elements with [data-mp=title], optional body, app, time
  // and icon) or pass `items` ({ title, body, app, time, icon }) and the primitive builds them. Card i slides in from above at
  // `interval` x i; the cards before it drop back behind it: each one step further back is smaller, 14% of a card lower and
  // dimmer, and past `maxVisible` a card is gone. With `clear` the stack slides back out upward at the end, newest first.
  const ITEM_KEYS = ["title", "body", "app", "time", "icon"];
  const text = (cls, mp, s) => { const e = document.createElement("div"); e.className = cls; e.setAttribute("data-mp", mp); e.textContent = s; return e; };
  const DEPTH = { scale: 0.06, drop: 14, dim: 0.22 };
  P.define("notification-stack", Object.assign({}, C, { items: null, interval: 0.9, maxVisible: 3, clear: false }), (tl, target, v) => {
    const id = "notification-stack";
    P.num(id, "interval", v.interval, 0.5, 6); P.num(id, "maxVisible", v.maxVisible, 1, 6);
    if (!Number.isInteger(v.maxVisible)) throw new Error("E_PRIM_VAR notification-stack: maxVisible must be a whole number from 1 to 6");
    if (typeof v.clear !== "boolean") throw new Error("E_PRIM_VAR notification-stack: clear must be true or false");
    const root = P.one(target, id);
    if (v.items != null) {
      if (!Array.isArray(v.items) || v.items.length < 1 || v.items.length > 12) throw new Error("E_PRIM_VAR notification-stack: items must be a list of 1 to 12 notifications");
      v.items.forEach((it, i) => {
        if (!it || typeof it !== "object" || Array.isArray(it)) throw new Error("E_PRIM_VAR notification-stack: items[" + i + "] must be an object { title, body?, app?, time?, icon? }");
        for (const k of Object.keys(it)) if (ITEM_KEYS.indexOf(k) < 0) throw new Error("E_PRIM_VAR notification-stack: items[" + i + "] has unknown key '" + k + "' (known: " + ITEM_KEYS.join(", ") + ")");
        if (typeof it.title !== "string" || !it.title.trim()) throw new Error("E_PRIM_VAR notification-stack: items[" + i + "].title must be non-empty text");
        for (const k of ITEM_KEYS.slice(1)) if (it[k] != null && typeof it[k] !== "string") throw new Error("E_PRIM_VAR notification-stack: items[" + i + "]." + k + " must be text");
        if (it.icon != null && Array.from(it.icon).length > 2) throw new Error("E_PRIM_VAR notification-stack: items[" + i + "].icon is one or two characters (a letter or a symbol)");
      });
      v.items.forEach((it, i) => {
        const card = P.tagId(document.createElement("div"), root, "n" + (i + 1));
        card.className = "mp-notif";
        const ic = it.icon || (it.app ? Array.from(it.app)[0].toUpperCase() : "");
        if (ic) card.appendChild(text("mp-notif-icon", "icon", ic));
        const col = document.createElement("div"); col.className = "mp-notif-col";
        const head = document.createElement("div"); head.className = "mp-notif-head";
        if (it.app) head.appendChild(text("mp-notif-app", "app", it.app));
        if (it.time) head.appendChild(text("mp-notif-time", "time", it.time));
        if (head.children.length) col.appendChild(head);
        col.appendChild(text("mp-notif-title", "title", it.title));
        if (it.body) col.appendChild(text("mp-notif-body", "body", it.body));
        card.appendChild(col); root.appendChild(card);
      });
    }
    const cards = Array.from(root.querySelectorAll(".mp-notif"));
    if (!cards.length) throw new Error("E_PRIM_PART notification-stack: no .mp-notif elements in the root and no items");
    cards.forEach((c) => P.part(c, "title", true));
    const n = cards.length, mv = v.maxVisible;
    const clearOn = v.clear;
    const p = P.plan(Object.assign({}, v, { exit: v.exit || clearOn }), 0.5, { n, stagger: v.interval, hold: P.readTime(P.countWords(cards.map((c) => P.part(c, "title")))) });
    const k = p.k, f = (x) => Math.max(P.frames(1), P.q(x * k));
    // state of a card `d` steps behind the newest
    const at = (d) => ({ scale: 1 - DEPTH.scale * d, yPercent: DEPTH.drop * d, opacity: d >= mv ? 0 : 1 - DEPTH.dim * d });
    const OUT = { scale: 1, yPercent: -170, opacity: 0 };
    const arrive = (i) => P.q(p.at + i * p.stag);
    cards.forEach((c, i) => {
      c.style.zIndex = String(i + 1);
      // the card is solid within a few frames of appearing, so the ones behind it never show through
      tl.fromTo(c, { transformOrigin: "50% 0%", scale: 1, yPercent: OUT.yPercent }, { scale: 1, yPercent: 0, duration: f(0.5), ease: E.land }, arrive(i));
      tl.fromTo(c, { opacity: 0 }, { opacity: 1, duration: f(0.12), ease: E.land }, arrive(i));
      for (let j = i + 1; j < n; j++) tl.fromTo(c, at(j - i - 1), Object.assign({}, at(j - i), { duration: f(0.45), ease: E.land, immediateRender: false }), arrive(j));
    });
    if (clearOn) {
      const dur = Math.max(P.frames(2), P.q(p.exitDur * 0.6)), gap = n > 1 ? Math.max(0, P.q((p.exitDur - dur) / (n - 1))) : 0;
      for (let i = n - 1; i >= 0; i--) {
        const d = n - 1 - i;
        tl.fromTo(cards[i], at(d), Object.assign({}, OUT, { duration: dur, ease: E.launch, immediateRender: false }), P.q(p.exitAt + d * gap));
      }
    } else if (p.exitOn) tl.fromTo(root, { opacity: 1 }, { opacity: 0, duration: p.exitDur, ease: E.launch, immediateRender: false }, p.exitAt);
    return p.result;
  });
})(window.MosioPrims);
(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  // root = an empty box (.mp-com). A hanging shop sign swings in on two cords (a damped swing built from six half-swings of
  // shrinking angle), flips from `closed` to `open` at `flip_at`, then the opening days and hours rise through masks under it.
  const SWING = [16, -10, 6, -3.5, 2, 0];
  P.define("open-sign-flip", Object.assign({}, C, { shop: "Kopi Senja", closed: "TUTUP", open: "BUKA", days: "Setiap hari", hours: "08.00 – 21.00", flip_at: 1.9 }), (tl, target, v) => {
    const id = "open-sign-flip";
    P.str(id, "shop", v.shop, 28); P.str(id, "closed", v.closed, 12); P.str(id, "open", v.open, 12); P.str(id, "days", v.days, 24); P.str(id, "hours", v.hours, 24);
    P.num(id, "flip_at", v.flip_at, 1, 3.5);
    const root = P.one(target, id), wrap = P.tagId(P.el("div", "mp-osf", root), root, "sign");
    P.el("div", "mp-osf-rail", wrap);
    const swing = P.el("div", "mp-osf-swing", wrap), cords = P.svg("svg", { viewBox: "0 0 100 30", preserveAspectRatio: "none", class: "mp-osf-cords" }, swing);
    P.svg("line", { x1: 50, y1: 0, x2: 12, y2: 30, "vector-effect": "non-scaling-stroke" }, cords); P.svg("line", { x1: 50, y1: 0, x2: 88, y2: 30, "vector-effect": "non-scaling-stroke" }, cords);
    const flip = P.tagId(P.el("div", "mp-osf-flip", P.el("div", "mp-osf-persp", swing)), root, "flip");
    const face = (cls, word) => { const f = P.el("div", "mp-osf-face " + cls, flip); P.el("div", "mp-osf-shop", f, v.shop); P.el("div", "mp-osf-word", f, word).style.fontSize = Math.min(3.4, 18 / Math.max(1, word.length)) + "em"; };
    face("is-front", v.closed); face("is-back", v.open);
    const hb = P.el("div", "mp-osf-hours", wrap), parts = [];
    for (const t of [v.days, v.hours]) if (t) parts.push(P.el("span", "mp-osf-text", P.el("span", "mp-osf-mask", hb), t));
    const p = P.plan(v, Math.max(v.flip_at + 1.6, 0.1 + SWING.length * 0.55), { hold: 1.2 }), s = P.sched(p);
    swing.style.transformOrigin = "50% 0%";
    tl.fromTo(wrap.querySelector(".mp-osf-rail"), { scaleX: 0 }, { scaleX: 1, duration: s.d(0.5), ease: E.land }, s.t(0.05));
    tl.fromTo(swing, { opacity: 0 }, { opacity: 1, duration: s.d(0.25), ease: E.land }, s.t(0.1));
    SWING.forEach((a, i) => tl.fromTo(swing, { rotation: i ? SWING[i - 1] : 22 }, { rotation: a, duration: s.d(0.55), ease: "sine.inOut", immediateRender: !i }, s.t(0.1 + i * 0.55)));
    tl.fromTo(flip, { rotationY: 0 }, { rotationY: 180, duration: s.d(0.8), ease: E.move, immediateRender: false }, s.t(v.flip_at));
    tl.fromTo(flip, { yPercent: 0 }, { yPercent: -4, duration: s.d(0.4), ease: E.land, immediateRender: false }, s.t(v.flip_at));
    tl.to(flip, { yPercent: 0, duration: s.d(0.4), ease: E.launch, immediateRender: false }, s.t(v.flip_at + 0.4));
    tl.fromTo(parts, { yPercent: 115 }, { yPercent: 0, duration: s.d(0.6), ease: E.land, stagger: s.d(0.12) }, s.t(v.flip_at + 0.75));
    P.exitFade(tl, p, wrap);
    return p.result;
  });
})(window.MosioPrims);
(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  // root = an empty box (.mp-com). The primitive builds a title, an optional subtitle and 2 to 5 steps on a line (a row in a
  // wide box, a column in a tall one). A dot travels from the first step to step `current`, the line fills behind it and each
  // step it reaches is checked off; the last label then swells and a ring pulses. Positions are percentages of the box.
  P.define("order-tracker", Object.assign({}, C, {
    title: "Pesanan #A-1048", subtitle: "Kopi Senja · 2 item", steps: ["Diterima", "Dikemas", "Dikirim", "Sampai"], current: 3, step_s: 0.7,
  }), (tl, target, v) => {
    const id = "order-tracker";
    P.str(id, "title", v.title, 40); P.str(id, "subtitle", v.subtitle, 60); P.strings(id, "steps", v.steps, 2, 5, 24);
    const n = v.steps.length;
    P.int(id, "current", v.current, 1, n); P.num(id, "step_s", v.step_s, 0.3, 1.5);
    const root = P.one(target, id), col = root.offsetHeight > root.offsetWidth;
    const wrap = P.tagId(P.el("div", "mp-ot" + (col ? " is-col" : ""), root), root, "tracker");
    const head = P.el("div", "mp-ot-head", wrap), title = P.el("div", "mp-ot-title", head, v.title), sub = v.subtitle ? P.el("div", "mp-ot-sub", head, v.subtitle) : null;
    const line = P.el("div", "mp-ot-line", wrap), base = P.el("div", "mp-ot-base", line), fill = P.el("div", "mp-ot-fill", line);
    const stops = P.el("div", "mp-ot-steps", line), nodes = [], labs = [], ticks = [], discs = [];
    v.steps.forEach((text, i) => {
      const st = P.tagId(P.el("div", "mp-ot-step", stops), root, "step-" + (i + 1)), nd = P.el("div", "mp-ot-node", st);
      discs.push(P.el("i", "", nd));
      const sv = P.svg("svg", { viewBox: "0 0 64 64" }, nd), tk = P.svg("path", { d: "M19 33 L28 42 L45 23", pathLength: "1", class: "mp-ot-tick" }, sv);
      tk.style.strokeDasharray = "1"; tk.style.strokeDashoffset = "1";
      nodes.push(nd); ticks.push(tk); labs.push(P.el("div", "mp-ot-lab", st, text));
    });
    const dot = P.el("div", "mp-ot-dot", line), ring = P.el("div", "mp-ot-ring", line);
    const pos = (i) => ((i + 0.5) / n) * 100 + "%", prop = col ? "top" : "left", scaleProp = col ? "scaleY" : "scaleX", span = (n - 1) / n;
    const travel = (v.current - 1) * (v.step_s + 0.12);
    const p = P.plan(v, 1.0 + 0.35 + travel + 0.9, { hold: 1.0 }), s = P.sched(p);
    base.style[col ? "height" : "width"] = span * 100 + "%"; fill.style[col ? "height" : "width"] = span * 100 + "%";
    base.style[prop] = fill.style[prop] = 50 / n + "%";
    dot.style[prop] = ring.style[prop] = pos(0);
    fill.style.transformOrigin = col ? "50% 0%" : "0% 50%"; base.style.transformOrigin = fill.style.transformOrigin;
    gsap.set(fill, { [scaleProp]: 0 }); gsap.set(discs, { opacity: 0 }); gsap.set(ring, { opacity: 0 }); gsap.set(dot, { opacity: 0 });
    tl.fromTo([title, sub].filter(Boolean), { opacity: 0, yPercent: 40 }, { opacity: 1, yPercent: 0, duration: s.d(0.55), ease: E.land, stagger: s.d(0.08) }, s.t(0.1));
    tl.fromTo(base, { [scaleProp]: 0 }, { [scaleProp]: 1, duration: s.d(0.7), ease: E.land }, s.t(0.35));
    nodes.forEach((nd, i) => tl.fromTo([nd, labs[i]], { opacity: 0 }, { opacity: 1, duration: s.d(0.4), ease: E.land }, s.t(0.45 + i * 0.08)));
    const arrive = (i, t) => {
      tl.fromTo(discs[i], { opacity: 0, scale: 0.4 }, { opacity: 1, scale: 1, duration: s.d(0.3), ease: E.overshoot, immediateRender: false }, s.t(t));
      tl.fromTo(ticks[i], { strokeDashoffset: 1 }, { strokeDashoffset: 0, duration: s.d(0.28), ease: E.land, immediateRender: false }, s.t(t + 0.08));
      tl.fromTo(labs[i], { color: "var(--text-dim)" }, { color: "var(--text)", duration: s.d(0.3), ease: E.land, immediateRender: false }, s.t(t));
    };
    tl.fromTo(dot, { scale: 0, opacity: 0 }, { scale: 1, opacity: 1, duration: s.d(0.35), ease: E.overshoot, immediateRender: false }, s.t(0.8));
    arrive(0, 1.0);
    let tt = 1.35;
    for (let m = 1; m < v.current; m++) {
      tl.fromTo(dot, { [prop]: pos(m - 1) }, { [prop]: pos(m), duration: s.d(v.step_s), ease: E.move, immediateRender: false }, s.t(tt));
      tl.fromTo(fill, { [scaleProp]: (m - 1) / (n - 1) }, { [scaleProp]: m / (n - 1), duration: s.d(v.step_s), ease: E.move, immediateRender: false }, s.t(tt));
      arrive(m, tt + v.step_s - 0.05);
      tt += v.step_s + 0.12;
    }
    labs[v.current - 1].style.transformOrigin = col ? "0% 50%" : "50% 0%";
    tl.fromTo(labs[v.current - 1], { scale: 1 }, { scale: 1.2, duration: s.d(0.5), ease: E.overshoot, immediateRender: false }, s.t(tt - 0.1));
    tl.fromTo(ring, { scale: 0.5, opacity: 0.6 }, { scale: 1.6, opacity: 0, duration: s.d(0.7), ease: E.land, immediateRender: false }, s.t(tt - 0.05));
    P.exitFade(tl, p, wrap);
    return p.result;
  });
})(window.MosioPrims);
(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  // Generic line glyphs (bank, QR, wallet, parcel, card, ...): drawn shapes, no brand marks. A method uses glyph (index mod 5).
  const GL = [
    ["M3 10 L12 4 L21 10 Z", "M6 10v8", "M10 10v8", "M14 10v8", "M18 10v8", "M3 20h18"],
    ["M3 3h7v7H3z", "M14 3h7v7h-7z", "M3 14h7v7H3z", "M14 14h3v3h-3z", "M20 14v1", "M14 20h1", "M19 19h2v2"],
    ["M3 9V6.5A2.5 2.5 0 0 1 5.5 4H17", "M3 8h18v12H3z", "M16.5 14h4.5"],
    ["M4 7.5 L12 3.5 L20 7.5 V16.5 L12 20.5 L4 16.5 Z", "M4 7.5 L12 11.5 L20 7.5", "M12 11.5V20.5"],
    ["M2.5 5h19v14h-19z", "M2.5 10h19", "M6 15h4"],
  ];
  // root = an empty box (.mp-com). A heading rises through a mask, then 2 to 6 generic payment chips (text + a line glyph that
  // draws itself) pop in a row, `stagger` seconds apart.
  P.define("payment-methods-row", Object.assign({}, C, { heading: "Bayar pakai apa saja", methods: ["Transfer bank", "Kode QR", "E-wallet", "COD", "Kartu"], stagger: 0.14 }), (tl, target, v) => {
    const id = "payment-methods-row";
    P.str(id, "heading", v.heading, 40); P.strings(id, "methods", v.methods, 2, 6, 16); P.num(id, "stagger", v.stagger, 0.06, 0.4);
    const root = P.one(target, id), wrap = P.tagId(P.el("div", "mp-pmr", root), root, "row");
    const hm = v.heading ? P.el("span", "", P.el("span", "mp-pmr-mask", P.el("div", "mp-pmr-head", wrap)), v.heading) : null, row = P.el("div", "mp-pmr-row", wrap), n = v.methods.length;
    const chips = v.methods.map((name, i) => {
      const c = P.tagId(P.el("div", "mp-pmr-chip", row), root, "chip-" + (i + 1)), sv = P.svg("svg", { viewBox: "0 0 24 24" }, c);
      const ps = GL[i % GL.length].map((d) => { const e = P.svg("path", { d, pathLength: "1" }, sv); e.style.strokeDasharray = "1"; e.style.strokeDashoffset = "1"; return e; });
      P.el("span", "", c, name);
      return { c, ps };
    });
    const p = P.plan(v, 0.8 + (n - 1) * v.stagger + 0.8, { hold: 1.2 }), s = P.sched(p);
    if (hm) tl.fromTo(hm, { yPercent: 115 }, { yPercent: 0, duration: s.d(0.7), ease: E.land }, s.t(0.15));
    chips.forEach((o, i) => {
      const t = 0.8 + i * v.stagger;
      tl.fromTo(o.c, { scale: 0.55, opacity: 0, yPercent: 30 }, { scale: 1, opacity: 1, yPercent: 0, duration: s.d(0.5), ease: E.overshoot }, s.t(t));
      tl.fromTo(o.ps, { strokeDashoffset: 1 }, { strokeDashoffset: 0, duration: s.d(0.5), ease: E.land, stagger: s.d(0.06) }, s.t(t + 0.2));
    });
    P.exitFade(tl, p, wrap);
    return p.result;
  });
})(window.MosioPrims);
(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  // Each word fades up while it is spoken or read: good for sentences, where a mask reveal would look heavy.
  P.define("per-word-rise", Object.assign({}, C, { distance_pct: 50, stagger: null }), (tl, target, v) => {
    const els = P.all(target);
    const words = els.flatMap((el) => P.split(el, "words"));
    const st = v.stagger != null ? v.stagger : P.RULES.wordStaggerS;
    const p = P.plan(v, 0.5, { n: words.length, stagger: st, hold: P.readTime(words.length) });
    // the mask is only needed by split-reveal: let the words rise visibly outside it
    for (const m of els.flatMap((e) => Array.from(e.querySelectorAll(".mp-m")))) m.style.overflow = "visible";
    tl.fromTo(words, { opacity: 0, yPercent: v.distance_pct }, { opacity: 1, yPercent: 0, duration: p.dur, ease: E.land, stagger: p.stag }, p.at);
    if (p.exitOn) tl.fromTo(els, { opacity: 1 }, { opacity: 0, duration: p.exitDur, ease: E.launch, immediateRender: false }, p.exitAt);
    return p.result;
  });
})(window.MosioPrims);
(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  P.define("pop", Object.assign({}, C, { from_scale: 0.7, stagger: 0.09 }), (tl, target, v) => {
    const els = P.all(target);
    const p = P.plan(v, 0.5, { n: els.length, stagger: v.stagger });
    // the one entrance with overshoot: it settles, so it never moves after it lands
    tl.fromTo(els, { opacity: 0, scale: v.from_scale }, { opacity: 1, scale: 1, duration: p.dur, ease: E.overshoot, stagger: p.stag }, p.at);
    if (p.exitOn) tl.fromTo(els, { opacity: 1, scale: 1 }, { opacity: 0, scale: 0.9, duration: p.exitDur, ease: E.launch, immediateRender: false }, p.exitAt);
    return p.result;
  });
})(window.MosioPrims);
(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  // root = an empty box (.mp-com). The primitive builds an eyebrow, a product name, the old price, the new price and a saving
  // label. The name rises through a mask, a strike line crosses the old price, the new price counts up from Rp0 to its value
  // and the label rises. Prices are whole rupiah (Rp28.000). label: null writes "Hemat N%" (N = the saving, rounded to a whole
  // percent); "" hides it.
  P.define("price-drop", Object.assign({}, C, { eyebrow: "Promo hari ini", name: "Kopi Susu Gula Aren", old: 28000, now: 20000, label: null }), (tl, target, v) => {
    const id = "price-drop";
    P.str(id, "eyebrow", v.eyebrow, 40); P.str(id, "name", v.name, 48);
    P.int(id, "old", v.old, 1, 1e12); P.int(id, "now", v.now, 0, 1e12);
    if (v.now >= v.old) throw new Error("E_PRIM_VAR price-drop: now (" + v.now + ") must be lower than old (" + v.old + ")");
    if (v.label !== null) P.str(id, "label", v.label, 32);
    const label = v.label === null ? "Hemat " + Math.round(((v.old - v.now) / v.old) * 100) + "%" : v.label;
    const root = P.one(target, id), wrap = P.tagId(P.el("div", "mp-pd", root), root, "price");
    const eye = v.eyebrow ? P.el("div", "mp-pd-eyebrow", wrap, v.eyebrow) : null, mask = P.el("div", "mp-pd-mask", wrap), name = P.el("div", "mp-pd-name", mask, v.name);
    const old = P.tagId(P.el("div", "mp-pd-old", wrap), root, "old"), oldTxt = P.el("span", "", old, P.rp(v.old)), strike = P.el("i", "mp-pd-strike", old);
    const now = P.tagId(P.el("div", "mp-pd-new", wrap, P.rp(0)), root, "new"), tag = label ? P.el("div", "mp-pd-label", wrap, label) : null;
    const p = P.plan(v, 3.8, { hold: 1.2 }), s = P.sched(p);
    if (eye) tl.fromTo(eye, { opacity: 0, yPercent: -60 }, { opacity: 1, yPercent: 0, duration: s.d(0.6), ease: E.land }, s.t(0.15));
    tl.fromTo(name, { yPercent: 115 }, { yPercent: 0, duration: s.d(0.7), ease: E.land }, s.t(0.3));
    tl.fromTo(old, { opacity: 0, yPercent: 40 }, { opacity: 1, yPercent: 0, duration: s.d(0.5), ease: E.land }, s.t(0.9));
    tl.fromTo(strike, { scaleX: 0 }, { scaleX: 1, duration: s.d(0.45), ease: E.move }, s.t(1.5));
    tl.fromTo(now, { opacity: 0, scale: 0.5 }, { opacity: 1, scale: 1, duration: s.d(0.5), ease: E.land }, s.t(1.9));
    const st = { x: 0 };
    tl.fromTo(st, { x: 0 }, { x: v.now, duration: s.d(1.0), ease: E.land, immediateRender: false, onUpdate: () => { now.textContent = P.rp(st.x); } }, s.t(1.9));
    if (tag) tl.fromTo(tag, { opacity: 0, yPercent: 60 }, { opacity: 1, yPercent: 0, duration: s.d(0.5), ease: E.land }, s.t(3.3));
    P.exitFade(tl, p, wrap);
    return p.result;
  });
})(window.MosioPrims);
(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  // root = a box (.mp-com.mp-pco) that holds [data-mp=product] (the thing you show: an image or a drawn shape, placed by you).
  // `callouts` is a list of 2 to 4 { label, text, at: [fx, fy], side } where `at` is a point on the product as fractions of
  // its box (like cursor-click `press_at`) and `side` is left or right. Labels stack in a column on each side; a leader line
  // draws from the point to its label, one callout after another. The product box is measured after the fonts have loaded
  // (P.afterFonts), at the time the first leader starts, so the points follow any transform or layout on the product.
  P.define("product-callouts", Object.assign({}, C, {
    title: "", callouts: [
      { label: "Baterai", text: "tahan 48 jam", at: [0.3, 0.3], side: "left" }, { label: "Layar", text: "AMOLED 6,7 inci", at: [0.7, 0.35], side: "right" },
      { label: "Kamera", text: "50 MP", at: [0.3, 0.7], side: "left" }, { label: "Bobot", text: "168 gram", at: [0.7, 0.7], side: "right" }],
  }), (tl, target, v) => {
    const id = "product-callouts";
    P.str(id, "title", v.title, 48);
    if (!Array.isArray(v.callouts) || v.callouts.length < 2 || v.callouts.length > 4) throw new Error("E_PRIM_VAR product-callouts: callouts must be a list of 2 to 4 { label, text, at, side }");
    v.callouts.forEach((c, i) => {
      if (!c) throw new Error("E_PRIM_VAR product-callouts: callouts[" + i + "] must be an object");
      P.str(id, "callouts[" + i + "].label", c.label, 24); P.str(id, "callouts[" + i + "].text", c.text, 32);
      P.pair(id, "callouts[" + i + "].at", c.at); P.num(id, "callouts[" + i + "].at[0]", c.at[0], 0, 1); P.num(id, "callouts[" + i + "].at[1]", c.at[1], 0, 1);
      P.oneOf(id, "callouts[" + i + "].side", c.side, ["left", "right"]);
    });
    const root = P.one(target, id), prod = P.part(root, "product", true), n = v.callouts.length;
    const p = P.plan(v, 0.7 + n * 0.55 + 0.5, { hold: 1.2 }), s = P.sched(p);
    const res = Object.assign({}, p.result, { points_px: null });
    const title = v.title ? P.tagId(P.el("div", "mp-pco-title", root, v.title), root, "title") : null;
    const cnt = { left: 0, right: 0 }, idx = [];
    v.callouts.forEach((c) => idx.push(cnt[c.side]++));
    const labs = v.callouts.map((c, i) => {
      const lab = P.tagId(P.el("div", "mp-pco-label is-" + c.side, root), root, "label-" + (i + 1));
      lab.style.top = ((idx[i] + 1) / (cnt[c.side] + 1)) * 100 + "%";
      P.el("b", "", lab, c.label); P.el("span", "", lab, c.text);
      return lab;
    });
    tl.fromTo(prod, { opacity: 0, yPercent: 6 }, { opacity: 1, yPercent: 0, duration: s.d(0.7), ease: E.land }, s.t(0.1));
    if (title) tl.fromTo(title, { opacity: 0, yPercent: -40 }, { opacity: 1, yPercent: 0, duration: s.d(0.5), ease: E.land }, s.t(0.2));
    const t1 = s.t(0.7);
    P.afterFonts(() => {
      const W = root.offsetWidth, H = root.offsetHeight, B = P.boxAt(tl, prod, root, t1), r1 = (x) => Math.round(x * 10) / 10;
      const svg = P.tagId(P.svg("svg", { class: "mp-pco-svg", viewBox: "0 0 " + W + " " + H }, root), root, "leaders");
      const pts = [];
      v.callouts.forEach((c, i) => {
        const px = B.x + B.w * c.at[0], py = B.y + B.h * c.at[1], left = c.side === "left";
        const ex = W * (left ? 0.27 : 0.73), ly = H * ((idx[i] + 1) / (cnt[c.side] + 1)), kx = ex + (left ? 1 : -1) * 0.06 * W;
        pts.push([r1(px), r1(py)]);
        const t0 = s.t(0.7 + i * 0.55);
        const ring = P.svg("circle", { cx: r1(px), cy: r1(py), r: r1(0.3 * (P.tokenPx(root, "fs-body") || 48)), class: "mp-pco-ring" }, svg);
        const dot = P.svg("circle", { cx: r1(px), cy: r1(py), r: r1(0.11 * (P.tokenPx(root, "fs-body") || 48)), class: "mp-pco-dot" }, svg);
        const path = P.svg("path", { d: "M" + r1(px) + " " + r1(py) + " L" + r1(kx) + " " + r1(ly) + " L" + r1(ex) + " " + r1(ly), pathLength: "1", class: "mp-pco-line" }, svg);
        path.style.strokeDasharray = "1 2";
        tl.fromTo(dot, { scale: 0, opacity: 0 }, { scale: 1, opacity: 1, duration: s.d(0.3), ease: E.overshoot }, t0);
        tl.fromTo(ring, { scale: 0, opacity: 0 }, { scale: 1, opacity: 1, duration: s.d(0.4), ease: E.land }, P.q(t0 + 0.05 * p.k));
        tl.fromTo(path, { attr: { "stroke-dashoffset": 1 } }, { attr: { "stroke-dashoffset": 0 }, duration: s.d(0.55), ease: E.move }, P.q(t0 + 0.2 * p.k));
        gsap.set(labs[i], { opacity: 0 });
        tl.fromTo(labs[i], { opacity: 0, xPercent: left ? -12 : 12 }, { opacity: 1, xPercent: 0, duration: s.d(0.45), ease: E.land, immediateRender: false }, P.q(t0 + 0.5 * p.k));
      });
      P.exitFade(tl, p, [prod, svg, ...labs, ...(title ? [title] : [])]);
      res.points_px = pts;
    });
    return res;
  });
})(window.MosioPrims);
(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  const PRODUCTS = [["Kue lapis", 3000], ["Klepon", 2500], ["Dadar gulung", 3500], ["Lemper ayam", 4000], ["Bika ambon", 6000], ["Onde-onde", 2500]].map((a) => ({ name: a[0], price: a[1] }));
  const SHAPES = ['<circle cx="50" cy="50" r="40" opacity=".6"/><circle cx="50" cy="50" r="18"/>', '<rect x="14" y="14" width="72" height="72" rx="22" opacity=".6"/><rect x="34" y="34" width="32" height="32" rx="10"/>', '<path d="M50 8 L92 50 L50 92 L8 50 Z" opacity=".6"/><circle cx="50" cy="50" r="14"/>'];
  // root = an empty box (.mp-com). A title and a grid of 4 to 9 product tiles (name, price in whole rupiah, a drawn placeholder shape)
  // flip in one after another; `highlight` (1-based, 0 = none) is then promoted: the others dim, it grows and a badge lands on it.
  P.define("product-grid-reveal", Object.assign({}, C, { title: "Kue basah favorit", products: PRODUCTS, highlight: 5, badge: "Terlaris" }), (tl, target, v) => {
    const id = "product-grid-reveal";
    P.str(id, "title", v.title, 40); P.str(id, "badge", v.badge, 16);
    const list = P.objs(id, "products", v.products, 4, 9), n = list.length;
    P.int(id, "highlight", v.highlight, 0, n);
    list.forEach((r, i) => { P.str(id, "products[" + i + "].name", r.name, 20); P.int(id, "products[" + i + "].price", r.price, 0, 1e9); });
    const root = P.one(target, id), wrap = P.tagId(P.el("div", "mp-pgr", root), root, "grid");
    const title = v.title ? P.el("div", "mp-pgr-title", wrap, v.title) : null, grid = P.el("div", "mp-pgr-grid", wrap), cols = n <= 4 ? 2 : 3;
    grid.style.gridTemplateColumns = "repeat(" + cols + ", 1fr)";
    const tiles = list.map((r, i) => {
      const t = P.el("div", "mp-pgr-tile", grid), art = P.el("div", "mp-pgr-art", t);
      P.svg("svg", { viewBox: "0 0 100 100" }, art).innerHTML = SHAPES[i % 3];
      const m = P.el("div", "mp-pgr-meta", t); P.el("span", "mp-pgr-name", m, r.name); P.el("span", "mp-pgr-price", m, P.rp(r.price));
      return t;
    });
    const hi = v.highlight - 1, badge = hi >= 0 && v.badge ? P.el("span", "mp-pgr-badge", tiles[hi], v.badge) : null;
    const hiT = 0.3 + (n - 1) * 0.09 + 0.6 + 0.5;
    const p = P.plan(v, hi >= 0 ? hiT + 1.0 : hiT, { hold: 1.2 }), s = P.sched(p);
    if (title) tl.fromTo(title, { opacity: 0, yPercent: -40 }, { opacity: 1, yPercent: 0, duration: s.d(0.5), ease: E.land }, s.t(0.1));
    tiles.forEach((t, i) => tl.fromTo(t, { rotationY: -90, opacity: 0, transformPerspective: 600 }, { rotationY: 0, opacity: 1, transformPerspective: 600, duration: s.d(0.6), ease: E.land }, s.t(0.3 + i * 0.09)));
    if (hi >= 0) {
      tiles.forEach((t, i) => { if (i !== hi) tl.fromTo(t, { opacity: 1 }, { opacity: 0.45, duration: s.d(0.4), ease: E.land, immediateRender: false }, s.t(hiT)); });
      tl.set(tiles[hi], { zIndex: 5 }, s.t(hiT));
      tl.fromTo(tiles[hi], { scale: 1 }, { scale: 1.12, duration: s.d(0.5), ease: E.land, immediateRender: false }, s.t(hiT));
      if (badge) tl.fromTo(badge, { scale: 0.4, opacity: 0 }, { scale: 1, opacity: 1, duration: s.d(0.4), ease: E.overshoot }, s.t(hiT + 0.3));
    }
    P.exitFade(tl, p, wrap);
    return p.result;
  });
})(window.MosioPrims);
(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  const N = 25;
  // A QR-like pattern (not a real code): finder squares in three corners, an alignment square, timing lines and seeded noise.
  function pattern(seed) {
    const r = P.rng(seed * 7919 + 13), grid = [];
    for (let y = 0; y < N; y++) { grid.push([]); for (let x = 0; x < N; x++) grid[y].push(r() < 0.5 ? 1 : 0); }
    const finder = (ox, oy) => {
      for (let y = -1; y <= 7; y++) for (let x = -1; x <= 7; x++) {
        const gx = ox + x, gy = oy + y;
        if (gx < 0 || gy < 0 || gx >= N || gy >= N) continue;
        const edge = x === -1 || y === -1 || x === 7 || y === 7, ring = x === 0 || y === 0 || x === 6 || y === 6, core = x >= 2 && x <= 4 && y >= 2 && y <= 4;
        grid[gy][gx] = edge ? 0 : ring || core ? 1 : 0;
      }
    };
    finder(0, 0); finder(N - 7, 0); finder(0, N - 7);
    for (let a = -2; a <= 2; a++) for (let b = -2; b <= 2; b++) grid[N - 7 + b][N - 7 + a] = Math.max(Math.abs(a), Math.abs(b)) !== 1 ? 1 : 0;
    for (let t = 8; t < N - 8; t++) { grid[6][t] = t % 2 === 0 ? 1 : 0; grid[t][6] = t % 2 === 0 ? 1 : 0; }
    let d = "";
    for (let y = 0; y < N; y++) for (let x = 0; x < N; x++) if (grid[y][x]) d += "M" + x + " " + y + "h1v1h-1z";
    return d;
  }
  // root = an empty box (.mp-com). The primitive builds a card with a drawn QR pattern and a text block beside it (column in a
  // tall box). A scan line sweeps down and back, the pattern dims, a check badge draws, and the amount (whole rupiah, Rp45.000)
  // counts up in place of the hint, with the success line below it.
  P.define("qr-pay-scan", Object.assign({}, C, { shop: "Kopi Senja", hint: "Pembayaran QR", amount: 45000, success: "Pembayaran berhasil", seed: 7 }), (tl, target, v) => {
    const id = "qr-pay-scan";
    P.str(id, "shop", v.shop, 40); P.str(id, "hint", v.hint, 40); P.str(id, "success", v.success, 40);
    P.int(id, "amount", v.amount, 1, 1e12); P.int(id, "seed", v.seed, 1, 999);
    const root = P.one(target, id), col = root.offsetHeight > root.offsetWidth;
    const wrap = P.tagId(P.el("div", "mp-qp" + (col ? " is-col" : ""), root), root, "pay");
    const card = P.tagId(P.el("div", "mp-qp-card", wrap), root, "card"), qr = P.el("div", "mp-qp-qr", card);
    const sv = P.svg("svg", { viewBox: "0 0 " + N + " " + N, "shape-rendering": "crispEdges" }, qr), g = P.svg("g", {}, sv);
    P.svg("path", { d: pattern(v.seed), class: "mp-qp-cells" }, g);
    const scan = P.el("div", "mp-qp-scan", qr), ok = P.tagId(P.el("div", "mp-qp-ok", card), root, "check");
    const osv = P.svg("svg", { viewBox: "0 0 100 100" }, ok), chk = P.svg("path", { d: "M29 52 L44 67 L72 35", pathLength: "1", class: "mp-qp-tick" }, osv);
    chk.style.strokeDasharray = "1"; chk.style.strokeDashoffset = "1";
    const info = P.el("div", "mp-qp-info", wrap), shop = P.el("div", "mp-qp-shop", info, v.shop);
    const swap = P.el("div", "mp-qp-swap", info), hint = P.el("div", "mp-qp-hint", swap, v.hint);
    const res = P.el("div", "mp-qp-res", swap), amt = P.tagId(P.el("div", "mp-qp-amt", res, P.rp(v.amount)), root, "amount"), done = P.el("div", "mp-qp-done", res, v.success);
    const p = P.plan(v, 4.3, { hold: 1.2 }), s = P.sched(p), sa = 1.0, ts = sa + 1.75;
    tl.fromTo(card, { yPercent: 8, opacity: 0 }, { yPercent: 0, opacity: 1, duration: s.d(0.6), ease: E.land }, s.t(0.1));
    tl.fromTo([shop, hint], { yPercent: 40, opacity: 0 }, { yPercent: 0, opacity: 1, duration: s.d(0.5), ease: E.land, stagger: s.d(0.1) }, s.t(0.3));
    gsap.set(scan, { opacity: 0 }); gsap.set(res, { opacity: 0 });
    tl.fromTo(scan, { top: "0%", opacity: 0 }, { opacity: 1, duration: s.d(0.15), ease: E.land, immediateRender: false }, s.t(sa - 0.1));
    tl.fromTo(scan, { top: "0%" }, { top: "100%", duration: s.d(0.9), ease: E.move, immediateRender: false }, s.t(sa));
    tl.to(scan, { top: "0%", duration: s.d(0.7), ease: E.move }, s.t(sa + 0.9));
    tl.to(scan, { opacity: 0, duration: s.d(0.15), ease: E.launch }, s.t(sa + 1.6));
    tl.to(g, { opacity: 0.12, duration: s.d(0.35), ease: E.land }, s.t(ts));
    tl.fromTo(ok, { scale: 0.3, opacity: 0 }, { scale: 1, opacity: 1, duration: s.d(0.45), ease: E.overshoot, immediateRender: false }, s.t(ts + 0.05));
    tl.fromTo(chk, { strokeDashoffset: 1 }, { strokeDashoffset: 0, duration: s.d(0.35), ease: E.land, immediateRender: false }, s.t(ts + 0.3));
    tl.to(hint, { opacity: 0, yPercent: -30, duration: s.d(0.25), ease: E.launch }, s.t(ts));
    tl.fromTo(res, { opacity: 0, yPercent: 30 }, { opacity: 1, yPercent: 0, duration: s.d(0.5), ease: E.land, immediateRender: false }, s.t(ts + 0.25));
    tl.fromTo(done, { opacity: 0 }, { opacity: 1, duration: s.d(0.4), ease: E.land, immediateRender: false }, s.t(ts + 0.7));
    const st = { x: 0 };
    amt.textContent = P.rp(0);
    tl.fromTo(st, { x: 0 }, { x: v.amount, duration: s.d(0.8), ease: E.land, immediateRender: false, onUpdate: () => { amt.textContent = P.rp(st.x); } }, s.t(ts + 0.3));
    ok.style.opacity = "0";
    P.exitFade(tl, p, wrap);
    return p.result;
  });
})(window.MosioPrims);
(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  const STAR = "M12 2.5 L14.9 8.9 L21.8 9.6 L16.6 14.2 L18.1 21 L12 17.5 L5.9 21 L7.4 14.2 L2.2 9.6 L9.1 8.9 Z";
  // root = an empty box (.mp-com). The primitive builds an average score, five stars, a review count and five share bars
  // (5 stars down to 1). The score counts up with one decimal and a comma (4,8), the stars fill to score / 5 and the bars grow
  // to their share of the total, one after another. `dist` is the number of reviews per star, 5 stars first.
  P.define("rating-summary", Object.assign({}, C, { title: "Rating pelanggan", score: 4.8, count: 1248, reviews_label: "ulasan", dist: [1000, 160, 50, 22, 16] }), (tl, target, v) => {
    const id = "rating-summary";
    P.str(id, "title", v.title, 40); P.str(id, "reviews_label", v.reviews_label, 16);
    P.num(id, "score", v.score, 0, 5); P.int(id, "count", v.count, 0, 1e9);
    P.numbers(id, "dist", v.dist, 5, 5);
    if (v.dist.some((x) => x < 0)) throw new Error("E_PRIM_VAR rating-summary: dist must be five counts that are not negative");
    const total = v.dist.reduce((a, b) => a + b, 0);
    if (!(total > 0)) throw new Error("E_PRIM_VAR rating-summary: dist must add up to more than zero");
    const root = P.one(target, id), wrap = P.tagId(P.el("div", "mp-rs", root), root, "rating");
    const title = P.el("div", "mp-rs-title", wrap, v.title), top = P.el("div", "mp-rs-top", wrap);
    const score = P.tagId(P.el("div", "mp-rs-score", top, P.idNumber(0, 1)), root, "score"), side = P.el("div", "mp-rs-side", top);
    const sbox = P.el("div", "mp-rs-stars", side), base = P.el("div", "mp-rs-layer", sbox), fillBox = P.el("div", "mp-rs-layer is-fill", sbox);
    for (const layer of [base, fillBox]) {
      const row = P.el("div", "mp-rs-row", layer);
      for (let i = 0; i < 5; i++) { const sv = P.svg("svg", { viewBox: "0 0 24 24", class: "mp-rs-star" }, row); P.svg("path", { d: STAR }, sv); }
    }
    const cnt = P.el("div", "mp-rs-count", side, P.idNumber(v.count, 0) + " " + v.reviews_label);
    const bars = P.el("div", "mp-rs-bars", wrap), rows = [];
    for (let i = 0; i < 5; i++) {
      const share = v.dist[i] / total, r = P.tagId(P.el("div", "mp-rs-bar", bars), root, "bar-" + (5 - i));
      P.el("span", "", r, String(5 - i)); const tr = P.el("div", "mp-rs-track", r), f = P.el("div", "mp-rs-fillbar", tr); const pc = P.el("span", "mp-rs-pct", r, Math.round(share * 100) + "%");
      rows.push({ r, f, pc, share });
    }
    const p = P.plan(v, 2.9, { hold: 1.2 }), s = P.sched(p);
    tl.fromTo(title, { opacity: 0, yPercent: 40 }, { opacity: 1, yPercent: 0, duration: s.d(0.5), ease: E.land }, s.t(0.1));
    const st = { x: 0 };
    tl.fromTo(st, { x: 0 }, { x: v.score, duration: s.d(1.2), ease: E.land, immediateRender: false, onUpdate: () => { score.textContent = P.idNumber(st.x, 1); } }, s.t(0.3));
    tl.fromTo(score, { opacity: 0, scale: 0.92 }, { opacity: 1, scale: 1, duration: s.d(0.5), ease: E.land }, s.t(0.3));
    tl.fromTo(fillBox, { width: "0%" }, { width: (v.score / 5) * 100 + "%", duration: s.d(1.2), ease: E.land }, s.t(0.45));
    tl.fromTo(cnt, { opacity: 0 }, { opacity: 1, duration: s.d(0.5), ease: E.land }, s.t(0.6));
    rows.forEach((o, i) => {
      const t = s.t(1.0 + i * 0.12);
      tl.fromTo(o.f, { scaleX: 0 }, { scaleX: Math.max(0.0001, o.share), duration: s.d(0.8), ease: E.land }, t);
      tl.fromTo([o.r.firstChild, o.pc], { opacity: 0 }, { opacity: 1, duration: s.d(0.4), ease: E.land }, t);
    });
    P.exitFade(tl, p, wrap);
    return p.result;
  });
})(window.MosioPrims);
(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  // root = an empty box (.mp-com). The primitive builds a printer slot and a paper receipt in it: shop, address, an optional
  // line, the items (name, qty, unit price in whole rupiah), a total and a footer. The paper prints out line by line from the
  // slot (a stepped reveal, one step per line), then the stamp lands with a small thunk. Prices are written as Rp45.000.
  P.define("receipt-print", Object.assign({}, C, {
    shop: "Kopi Senja", address: "Jl. Melati No. 12, Bandung", meta: "Struk no. 0412",
    items: [{ name: "Kopi susu", qty: 2, price: 14000 }, { name: "Roti bakar", qty: 1, price: 12000 }, { name: "Es teh", qty: 1, price: 5000 }],
    total: null, total_label: "TOTAL", footer: "Terima kasih", stamp: "LUNAS",
  }), (tl, target, v) => {
    const id = "receipt-print";
    P.str(id, "shop", v.shop, 40); P.str(id, "address", v.address, 60); P.str(id, "meta", v.meta, 60);
    P.str(id, "total_label", v.total_label, 16); P.str(id, "footer", v.footer, 60); P.str(id, "stamp", v.stamp, 12);
    if (!Array.isArray(v.items) || v.items.length < 1 || v.items.length > 7) throw new Error("E_PRIM_VAR receipt-print: items must be a list of 1 to 7 { name, qty, price }");
    v.items.forEach((it, i) => {
      if (!it || typeof it.name !== "string" || !it.name || it.name.length > 22) throw new Error("E_PRIM_VAR receipt-print: items[" + i + "].name must be text of 1 to 22 characters");
      P.int(id, "items[" + i + "].qty", it.qty, 1, 99); P.int(id, "items[" + i + "].price", it.price, 0, 1e9);
    });
    const sum = v.items.reduce((t, it) => t + it.qty * it.price, 0);
    const total = v.total == null ? sum : P.int(id, "total", v.total, 0, 1e12);
    const root = P.one(target, id), S = P.sched(P.plan(v, 1, {}));
    const box = P.tagId(P.el("div", "mp-rcp", root), root, "receipt");
    P.el("div", "mp-rcp-slot", box);
    const paper = P.tagId(P.el("div", "mp-rcp-paper", box), root, "paper");
    let rows = 0;
    const row = (cls, a, b) => { const r = P.el("div", "mp-rcp-row " + cls, paper); P.el("span", "", r, a); if (b != null) P.el("span", "", r, b); rows++; return r; };
    row("is-shop", v.shop);
    if (v.address) row("is-dim", v.address);
    if (v.meta) row("is-dim", v.meta);
    P.el("div", "mp-rcp-rule", paper);
    for (const it of v.items) row("", it.qty + "× " + it.name, P.rp(it.qty * it.price));
    P.el("div", "mp-rcp-rule", paper);
    row("is-total", v.total_label, P.rp(total));
    if (v.footer) row("is-dim", v.footer);
    const stamp = P.tagId(P.el("div", "mp-rcp-stamp", box, v.stamp), root, "stamp");
    const printS = Math.min(4, 0.35 + rows * 0.2), natural = 0.35 + printS + 0.55 + 0.5;
    const p = P.plan(v, natural, { hold: 1.0 }), s = P.sched(p);
    tl.fromTo(box, { opacity: 0, yPercent: -4 }, { opacity: 1, yPercent: 0, duration: s.d(0.3), ease: E.land }, p.at);
    tl.fromTo(paper, { clipPath: "inset(0% 0% 100% 0%)" }, { clipPath: "inset(0% 0% 0% 0%)", duration: s.d(printS), ease: "steps(" + rows + ")" }, s.t(0.35));
    const ts = s.t(0.35 + printS + 0.55);
    tl.fromTo(stamp, { scale: 2.6, opacity: 0, rotation: -12 }, { scale: 1, opacity: 1, rotation: -12, duration: s.d(0.2), ease: E.launch }, ts);
    tl.fromTo(box, { y: 0 }, { y: 6, duration: s.d(0.07), ease: E.land, immediateRender: false }, s.t(0.35 + printS + 0.75));
    tl.to(box, { y: 0, duration: s.d(0.3), ease: E.overshoot }, s.t(0.35 + printS + 0.82));
    P.exitFade(tl, p, box);
    return p.result;
  });
})(window.MosioPrims);
(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  const STAR = "M50 6 L62.3 36.5 L95 39 L70 60.5 L77.8 92 L50 74.6 L22.2 92 L30 60.5 L5 39 L37.7 36.5 Z";
  const REVIEWS = [
    { name: "Sari", stars: 5, quote: "Kopinya enak, harganya masuk akal. Langganan tiap minggu." },
    { name: "Budi", stars: 5, quote: "Pesan lewat chat, 15 menit sudah sampai." },
    { name: "Maya", stars: 4, quote: "Roti bakarnya renyah, porsinya pas." },
  ];
  // root = an empty box (.mp-com). 2 to 4 review cards arrive as a stack (front card lowest), then the front card swings out
  // and goes to the back, one card per shuffle, `hold` seconds apart, until every review has been in front. Positions are
  // percentages of the card, so the stack scales with the font size.
  P.define("review-card-stack", Object.assign({}, C, { heading: "Kata pelanggan kami", reviews: REVIEWS, hold: 1.5 }), (tl, target, v) => {
    const id = "review-card-stack";
    P.str(id, "heading", v.heading, 40); P.num(id, "hold", v.hold, 0.8, 2.5);
    const list = P.objs(id, "reviews", v.reviews, 2, 4), n = list.length;
    list.forEach((r, i) => { P.str(id, "reviews[" + i + "].name", r.name, 24); P.int(id, "reviews[" + i + "].stars", r.stars, 1, 5); P.str(id, "reviews[" + i + "].quote", r.quote, 90); });
    const root = P.one(target, id), wrap = P.tagId(P.el("div", "mp-rvs", root), root, "stack");
    const head = v.heading ? P.el("div", "mp-rvs-head", wrap, v.heading) : null, box = P.el("div", "mp-rvs-box", wrap);
    box.style.height = 9 + (n - 1) * 1.1 + "em";
    const cards = list.map((r, i) => {
      const c = P.tagId(P.el("div", "mp-rvs-card", box), root, "card-" + (i + 1)), st = P.el("div", "mp-rvs-stars", c);
      for (let s = 0; s < 5; s++) { const sv = P.svg("svg", { viewBox: "0 0 100 100" }, st); P.svg("path", { d: STAR, class: s < r.stars ? "is-on" : "" }, sv); }
      P.el("div", "mp-rvs-quote", c, "“" + r.quote + "”");
      const who = P.el("div", "mp-rvs-who", c); P.el("i", "", who, (r.name.charAt(0) || "?").toUpperCase()); P.el("span", "", who, r.name);
      c.style.top = (n - 1) * 1.1 + "em";
      return c;
    });
    const sy = (k) => -k * 12.2, ss = (k) => 1 - k * 0.055, gap = v.hold + 0.8;
    const t0 = 0.3 + (n - 1) * 0.17 + 0.75 + 0.5;
    const p = P.plan(v, t0 + (n - 1) * gap, { hold: 0.8 }), s = P.sched(p);
    cards.forEach((c, i) => gsap.set(c, { yPercent: sy(i), scale: ss(i), zIndex: n - i }));
    if (head) tl.fromTo(head, { opacity: 0, yPercent: -40 }, { opacity: 1, yPercent: 0, duration: s.d(0.5), ease: E.land }, s.t(0.1));
    for (let k = n - 1; k >= 0; k--) tl.fromTo(cards[k], { yPercent: sy(k) + 320, opacity: 0 }, { yPercent: sy(k), opacity: 1, duration: s.d(0.75), ease: E.land }, s.t(0.3 + (n - 1 - k) * 0.17));
    let order = cards.slice(), t = t0;
    for (let r = 1; r < n; r++) {
      const front = order[0], rest = order.slice(1);
      tl.to(front, { xPercent: 110, rotation: 6, duration: s.d(0.32), ease: E.launch, immediateRender: false }, s.t(t));
      tl.set(front, { zIndex: 0 }, s.t(t + 0.32));
      tl.to(front, { xPercent: 0, rotation: 0, yPercent: sy(n - 1), scale: ss(n - 1), duration: s.d(0.5), ease: E.land, immediateRender: false }, s.t(t + 0.32));
      rest.forEach((o, j) => { tl.to(o, { yPercent: sy(j), scale: ss(j), duration: s.d(0.55), ease: E.move, immediateRender: false }, s.t(t + 0.18)); tl.set(o, { zIndex: n - j }, s.t(t + 0.3)); });
      order = rest.concat([front]); t += gap;
    }
    P.exitFade(tl, p, wrap);
    return p.result;
  });
})(window.MosioPrims);
(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  const TONE = { accent: "var(--accent)", main: "var(--main)" };
  // root = .mp-ring holding [data-mp=value] (the final number, written in the HTML; static text such as "%" goes in a
  // sibling span) and optional [data-mp=label]. The primitive adds an SVG ring: a track and an arc that fills to
  // value / max while the number counts up with it. `sweep` < 360 makes an open gauge with its gap at the bottom;
  // a full ring starts at 12 o'clock. Same number formatting as count-up (decimals from the text, locale-free separator).
  P.define("ring-progress", Object.assign({}, C, { value: null, max: 100, from: 0, decimals: null, separator: "", sweep: 360, thickness: 0.09, tone: "accent" }), (tl, target, v) => {
    const id = "ring-progress";
    P.oneOf(id, "tone", v.tone, Object.keys(TONE));
    if (typeof v.max !== "number" || !isFinite(v.max) || v.max <= 0) throw new Error("E_PRIM_VAR ring-progress: max must be a positive number");
    P.num(id, "sweep", v.sweep, 90, 360); P.num(id, "thickness", v.thickness, 0.02, 0.3);
    const root = P.one(target, id), val = P.part(root, "value", true), label = P.part(root, "label");
    const txt = val.textContent.trim();
    const value = v.value != null ? v.value : parseFloat(txt.replace(/[^0-9.\-]/g, ""));
    if (!isFinite(value)) throw new Error("E_PRIM_VAR ring-progress: no value (set 'value' or write the final number in [data-mp=value])");
    P.num(id, "value", value, 0, v.max); P.num(id, "from", v.from, 0, value);
    const dec = v.decimals != null ? P.num(id, "decimals", v.decimals, 0, 6) : (txt.split(".")[1] || "").replace(/\D/g, "").length;
    const p = P.plan(v, 1.6, { hold: P.readTime(P.countWords([label].filter(Boolean))) });
    const k = p.k, f = (x) => Math.max(P.frames(1), P.q(x * k));
    const sw = v.thickness * 100, r = 50 - sw / 2, turn = v.sweep / 360, start = v.sweep >= 360 ? -90 : 90 + (360 - v.sweep) / 2;
    const svg = P.tagId(P.svg("svg", { class: "mp-ring-svg", "data-mp": "ring", viewBox: "0 0 100 100" }), root, "ring");
    root.insertBefore(svg, root.firstChild);
    svg.style.setProperty("--mp-tone", TONE[v.tone]);
    const circle = (cls) => P.svg("circle", { class: cls, cx: "50", cy: "50", r: String(r), pathLength: "1", "stroke-width": String(sw), transform: "rotate(" + start + " 50 50)" }, svg);
    const track = circle("mp-ring-track"), arc = circle("mp-ring-arc");
    track.setAttribute("stroke-dasharray", turn + " 2");
    const state = { x: v.from };
    const draw = () => {
      const len = (state.x / v.max) * turn;
      arc.setAttribute("stroke-dasharray", len + " 2");
      arc.style.opacity = len > 1e-4 ? 1 : 0;   // a zero-length dash would still paint its round cap
      val.textContent = P.fmtNumber(state.x, dec, v.separator);
    };
    draw();
    tl.fromTo(root, { opacity: 0, scale: 0.92 }, { opacity: 1, scale: 1, duration: f(0.4), ease: E.land }, p.at);
    tl.fromTo(state, { x: v.from }, { x: value, duration: f(1.3), ease: E.land, immediateRender: false, onUpdate: draw }, P.q(p.at + 0.15 * k));
    if (label) tl.fromTo(label, { opacity: 0, yPercent: 40 }, { opacity: 1, yPercent: 0, duration: f(0.4), ease: E.land }, P.q(p.at + 1.0 * k));
    if (p.exitOn) tl.fromTo(root, { opacity: 1 }, { opacity: 0, duration: p.exitDur, ease: E.launch, immediateRender: false }, p.exitAt);
    return p.result;
  });
})(window.MosioPrims);
(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  P.define("rise", Object.assign({}, C, { distance_pct: 40, stagger: 0.09 }), (tl, target, v) => {
    const els = P.all(target);
    const p = P.plan(v, 0.6, { n: els.length, stagger: v.stagger });
    tl.fromTo(els, { opacity: 0, yPercent: v.distance_pct }, { opacity: 1, yPercent: 0, duration: p.dur, ease: E.land, stagger: p.stag }, p.at);
    if (p.exitOn) tl.fromTo(els, { opacity: 1, yPercent: 0 }, { opacity: 0, yPercent: -v.distance_pct / 2, duration: p.exitDur, ease: E.launch, immediateRender: false }, p.exitAt);
    return p.result;
  });
})(window.MosioPrims);
(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  const ITEMS = [["Nasi ayam geprek", "Sambal bawang, lalapan", 22000], ["Nasi ayam bakar", "Bumbu kecap, sambal terasi", 25000], ["Mie goreng jawa", "Telur, sayur, kerupuk", 18000], ["Soto ayam", "Kuah bening, soun", 20000],
    ["Gado-gado", "Bumbu kacang, lontong", 17000], ["Tempe mendoan", "5 potong, sambal kecap", 10000], ["Es teh manis", "Gelas besar", 5000]].map((a) => ({ name: a[0], desc: a[1], price: a[2] }));
  const SHAPES = ['<circle cx="50" cy="50" r="38"/>', '<rect x="14" y="14" width="72" height="72" rx="20"/>', '<path d="M50 10 L90 50 L50 90 L10 50 Z"/>'];
  const RH = 3.6, EXP = 2.6, HEAD = 4, SH = 25.4, SW = 12.1, LH = SH - HEAD;
  // root = an empty box (.mp-com). A drawn phone (all sizes fixed in em) shows a menu list. The list scrolls with a decaying ease so
  // item `tap_item` sits near the top, a touch dot taps it (the row expands to show the price and a button), taps the button, and
  // a cart badge shows 1. Menu rows are typed objects; prices are whole rupiah.
  P.define("scroll-menu-phone", Object.assign({}, C, { title: "Warung Sambal Rina", caption: "Pesan dari meja, tanpa antre", items: ITEMS, tap_item: 6, button: "Tambah" }), (tl, target, v) => {
    const id = "scroll-menu-phone";
    P.str(id, "title", v.title, 28); P.str(id, "caption", v.caption, 40); P.str(id, "button", v.button, 12);
    const list = P.objs(id, "items", v.items, 3, 12), n = list.length;
    list.forEach((r, i) => { P.str(id, "items[" + i + "].name", r.name, 24); P.str(id, "items[" + i + "].desc", r.desc, 32); P.int(id, "items[" + i + "].price", r.price, 0, 1e9); });
    const tapI = P.int(id, "tap_item", v.tap_item, 1, n) - 1;
    const root = P.one(target, id), wrap = P.tagId(P.el("div", "mp-smp", root), root, "menu");
    const cap = v.caption ? P.el("div", "mp-smp-cap", wrap, v.caption) : null, phone = P.tagId(P.el("div", "mp-smp-phone", wrap), root, "phone"), scr = P.el("div", "mp-smp-screen", phone);
    P.el("div", "mp-smp-notch", scr);
    const head = P.el("div", "mp-smp-head", scr), cart = P.el("i", "mp-smp-cart", head, "1"); P.el("span", "", head, v.title); head.appendChild(cart);
    const view = P.el("div", "mp-smp-view", scr), ul = P.el("div", "mp-smp-list", view), exps = [], marks = [], btns = [];
    list.forEach((r, i) => {
      const row = P.el("div", "mp-smp-row", ul), hi = P.el("b", "mp-smp-hi", row), main = P.el("div", "mp-smp-main", row);
      P.svg("svg", { viewBox: "0 0 100 100" }, P.el("div", "mp-smp-thumb", main)).innerHTML = SHAPES[i % 3];
      const tx = P.el("div", "mp-smp-txt", main); P.el("span", "mp-smp-name", tx, r.name); P.el("span", "mp-smp-desc", tx, r.desc);
      const ex = P.el("div", "mp-smp-exp", row); P.el("span", "mp-smp-price", ex, P.rp(r.price)); btns.push(P.el("span", "mp-smp-btn", ex, v.button));
      exps.push(ex); marks.push(hi);
    });
    const rowTop = tapI * RH, maxScroll = Math.max(0, n * RH + EXP - LH), tgt = Math.min(maxScroll, Math.max(0, rowTop - LH * 0.22));
    const touch = P.el("div", "mp-smp-touch", scr), rip = P.el("div", "mp-smp-rip", scr);
    const rowY = HEAD + rowTop - tgt, tapX = SW * 0.62, tapY = rowY + RH / 2, btnX = SW - 1 - 2.2, btnY = rowY + RH + EXP / 2, em = (x) => x + "em";
    const p = P.plan(v, 5.6, { hold: 1.2 }), s = P.sched(p);
    gsap.set(touch, { left: em(SW * 0.86), top: em(SH + 2), opacity: 0 }); gsap.set(rip, { left: em(tapX), top: em(tapY), opacity: 0 }); gsap.set(cart, { opacity: 0 });
    tl.fromTo(phone, { yPercent: 8, opacity: 0 }, { yPercent: 0, opacity: 1, duration: s.d(0.8), ease: E.land }, s.t(0.05));
    if (cap) tl.fromTo(cap, { opacity: 0, yPercent: 20 }, { opacity: 1, yPercent: 0, duration: s.d(0.6), ease: E.land }, s.t(0.3));
    tl.fromTo(ul, { top: "0em" }, { top: em(-tgt * 0.7), duration: s.d(1.3), ease: E.land, immediateRender: false }, s.t(0.9));
    tl.to(ul, { top: em(-tgt), duration: s.d(0.9), ease: E.land, immediateRender: false }, s.t(2.1));
    tl.to(touch, { opacity: 1, duration: s.d(0.2), immediateRender: false }, s.t(2.7));
    tl.to(touch, { left: em(tapX), top: em(tapY), duration: s.d(0.6), ease: E.land, immediateRender: false }, s.t(2.7));
    const tap = (t, x, y) => {
      tl.fromTo(touch, { scale: 1 }, { scale: 0.78, duration: s.d(0.1), ease: E.launch, immediateRender: false }, s.t(t));
      tl.to(touch, { scale: 1, duration: s.d(0.2), ease: E.land, immediateRender: false }, s.t(t + 0.1));
      tl.fromTo(rip, { left: em(x), top: em(y), scale: 0.6, opacity: 0.8 }, { left: em(x), top: em(y), scale: 2, opacity: 0, duration: s.d(0.5), ease: E.land, immediateRender: false }, s.t(t));
    };
    tap(3.4, tapX, tapY);
    tl.fromTo(marks[tapI], { opacity: 0 }, { opacity: 1, duration: s.d(0.2), immediateRender: false }, s.t(3.45));
    tl.fromTo(exps[tapI], { height: "0em", opacity: 0 }, { height: em(EXP), duration: s.d(0.5), ease: E.land, immediateRender: false }, s.t(3.6));
    tl.to(exps[tapI], { opacity: 1, duration: s.d(0.35), ease: E.land, immediateRender: false }, s.t(3.75));
    tl.to(touch, { left: em(btnX), top: em(btnY), duration: s.d(0.55), ease: E.move, immediateRender: false }, s.t(4.2));
    tap(4.85, btnX, btnY);
    tl.fromTo(btns[tapI], { scale: 1 }, { scale: 0.94, duration: s.d(0.1), ease: E.launch, immediateRender: false }, s.t(4.85));
    tl.to(btns[tapI], { scale: 1, duration: s.d(0.25), ease: E.overshoot, immediateRender: false }, s.t(4.95));
    tl.fromTo(cart, { opacity: 0, scale: 0.4 }, { opacity: 1, scale: 1, duration: s.d(0.4), ease: E.overshoot, immediateRender: false }, s.t(5.0));
    tl.to(touch, { opacity: 0, duration: s.d(0.3), immediateRender: false }, s.t(5.3));
    P.exitFade(tl, p, wrap);
    return p.result;
  });
})(window.MosioPrims);
(function (P) {
  "use strict";
  const T = { at: 0, duration: null, motion: null };
  const E = P.EASE;
  // clip shapes at the two ends of the wipe: empty and full
  function shapes(v) {
    if (v.shape === "circle") {
      const c = (r) => "circle(" + r + "% at " + v.cx + "% " + v.cy + "%)";
      return [c(0), c(150)];
    }
    const s = v.slant, p = (a, b, c, d, e, f, g, h) => "polygon(" + a + "% " + b + "%, " + c + "% " + d + "%, " + e + "% " + f + "%, " + g + "% " + h + "%)";
    // the edge leans by `slant` percent of the width and travels across; right = left to right
    return v.dir === "right"
      ? [p(0, 0, 0, 0, -s, 100, 0, 100), p(0, 0, 100 + s, 0, 100, 100, 0, 100)]
      : [p(100, 0, 100, 0, 100 + s, 100, 100, 100), p(100, 0, -s, 0, 0, 100, 100, 100)];
  }
  // The incoming layer is revealed through a growing circle or a travelling diagonal edge (mode between: it sits on top of the outgoing one).
  // out: the outgoing layer is cut away by the same shape run backwards; in: the incoming layer is revealed.
  P.define("shape-wipe", Object.assign({}, T, { from: null, to: null, mode: "between", shape: "circle", cx: 50, cy: 50, slant: 25, dir: "right" }), (tl, target, v) => {
    P.oneOf("shape-wipe", "shape", v.shape, ["circle", "diagonal"]);
    P.oneOf("shape-wipe", "dir", v.dir, ["left", "right"]);
    const [A, B] = P.layers(v, "shape-wipe");
    const p = P.plan(v, 0.75, { noExit: true, hold: 0 });
    const [empty, full] = shapes(v);
    if (A) A.style.zIndex = 1;
    if (B) B.style.zIndex = 2;
    if (v.mode === "out") tl.fromTo(A, { clipPath: full }, { clipPath: empty, duration: p.dur, ease: E.move }, p.at);
    else tl.fromTo(B, { clipPath: empty }, { clipPath: full, duration: p.dur, ease: E.move }, p.at);
    return p.result;
  });
})(window.MosioPrims);
(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  const AXIS = { left: ["xPercent", -1], right: ["xPercent", 1], top: ["yPercent", -1], bottom: ["yPercent", 1] };
  P.define("slide", Object.assign({}, C, { from: "left", distance_pct: 60, stagger: 0.09 }), (tl, target, v) => {
    const a = AXIS[v.from];
    if (!a) throw new Error("E_PRIM_VAR slide: from must be left, right, top or bottom");
    const els = P.all(target);
    const p = P.plan(v, 0.6, { n: els.length, stagger: v.stagger });
    const off = a[1] * v.distance_pct;
    tl.fromTo(els, { opacity: 0, [a[0]]: off }, { opacity: 1, [a[0]]: 0, duration: p.dur, ease: E.land, stagger: p.stag }, p.at);
    if (p.exitOn) tl.fromTo(els, { opacity: 1, [a[0]]: 0 }, { opacity: 0, [a[0]]: off, duration: p.exitDur, ease: E.launch, immediateRender: false }, p.exitAt);
    return p.result;
  });
})(window.MosioPrims);
(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  const SETS = { digits: "0123456789", letters: "ABCDEFGHIJKLMNOPQRSTUVWXYZ", alnum: "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ" };
  // root = .mp-reel holding [data-mp=value]: the final number or word, written in the HTML (or set `value`). Every character
  // that belongs to the `charset` becomes a reel: a vertical strip of the charset that scrolls past one line and lands on its
  // character. All reels start together and stop one after the other, `stagger` apart (the later the reel, the more turns it
  // makes, so they all spin at about the same speed). Each reel overshoots its stop by `settle` of a line and rocks back.
  // Characters outside the charset (a comma, a space, a %) stay still. No randomness: a reel starts at a fixed offset from
  // its landing position, so the same call always draws the same frames.
  P.define("slot-machine-roll", Object.assign({}, C, { value: null, charset: "digits", spins: 2, stagger: 0.15, settle: 0.15 }), (tl, target, v) => {
    const id = "slot-machine-roll";
    P.num(id, "spins", v.spins, 1, 6); P.num(id, "stagger", v.stagger, 0, 0.5); P.num(id, "settle", v.settle, 0, 0.5);
    if (!Number.isInteger(v.spins)) throw new Error("E_PRIM_VAR slot-machine-roll: spins must be a whole number from 1 to 6");
    const set = typeof v.charset === "string" ? (SETS[v.charset] || v.charset) : "";
    const chars = Array.from(set);
    if (chars.length < 2 || chars.length > 62 || new Set(chars.map((c) => c.toUpperCase())).size !== chars.length || chars.some((c) => /\s/.test(c))) throw new Error("E_PRIM_VAR slot-machine-roll: charset must be digits, letters, alnum or 2 to 62 different characters without spaces, got " + JSON.stringify(v.charset));
    const root = P.one(target, id), val = P.part(root, "value", true);
    const text = v.value != null ? v.value : val.textContent.trim();
    if (typeof text !== "string" || !text.length || Array.from(text).length > 16) throw new Error("E_PRIM_VAR slot-machine-roll: value must be 1 to 16 characters (set 'value' or write it in [data-mp=value])");
    const up = chars.map((c) => c.toUpperCase()), glyphs = Array.from(text);
    const reels = glyphs.map((g, i) => ({ g, i, at: up.indexOf(g.toUpperCase()) })).filter((r) => r.at >= 0);
    if (!reels.length) throw new Error("E_PRIM_VAR slot-machine-roll: nothing in " + JSON.stringify(text) + " belongs to the charset, so there is nothing to spin");
    const p = P.plan(v, 1.5, { n: reels.length, stagger: v.stagger, hold: 1.2 });
    const k = p.k, N = chars.length;
    // the first reel makes `spins` turns of the charset in `base`; reel r stops r x stagger later with proportionally more turns
    const base = Math.max(P.frames(2), p.dur);
    val.setAttribute("aria-label", text); val.textContent = "";
    val.classList.add("mp-reel-value");
    let r = 0;
    glyphs.forEach((g, i) => {
      const reel = reels.find((x) => x.i === i);
      if (!reel) { const s = document.createElement("span"); s.className = "mp-reel-still"; s.textContent = g; val.appendChild(s); return; }
      const lower = g !== g.toUpperCase();
      const cell = P.tagId(document.createElement("span"), root, "reel-" + r);
      cell.className = "mp-reel-cell";
      const size = document.createElement("span"); size.className = "mp-reel-size"; size.textContent = g; cell.appendChild(size);
      const dur = P.q(base + r * p.stag), turns = Math.max(1, Math.round(v.spins * dur / base)), copies = turns + 1;
      const start = (reel.at + 3 + 4 * r) % N, endIdx = turns * N + reel.at;
      const lines = [];
      for (let c = 0; c < copies; c++) for (let j = 0; j < N; j++) lines.push(lower ? chars[j].toLowerCase() : chars[j]);
      const strip = document.createElement("span"); strip.className = "mp-reel-strip"; strip.textContent = lines.join("\n");
      cell.appendChild(strip); val.appendChild(cell);
      const total = copies * N, pos = (idx) => -100 * idx / total;
      const over = v.settle > 0 ? v.settle : 0;
      const main = over ? Math.max(P.frames(1), P.q(dur * 0.8)) : dur, back = P.q(dur - main);
      tl.fromTo(strip, { yPercent: pos(start) }, { yPercent: pos(endIdx + over), duration: main, ease: E.land, immediateRender: true }, p.at);
      if (over && back > 0) tl.fromTo(strip, { yPercent: pos(endIdx + over) }, { yPercent: pos(endIdx), duration: back, ease: E.move, immediateRender: false }, P.q(p.at + main));
      else if (over) tl.set(strip, { yPercent: pos(endIdx), immediateRender: false }, P.q(p.at + main));
      r++;
    });
    tl.fromTo(root, { opacity: 0 }, { opacity: 1, duration: Math.max(P.frames(1), P.q(0.2 * k)), ease: E.land }, p.at);
    if (p.exitOn) tl.fromTo(root, { opacity: 1 }, { opacity: 0, duration: p.exitDur, ease: E.launch, immediateRender: false }, p.exitAt);
    return p.result;
  });
})(window.MosioPrims);
(function (P) {
  "use strict";
  P.particles.install("smoke-puff");
})(window.MosioPrims);
(function (P) {
  "use strict";
  P.particles.install("snow");
})(window.MosioPrims);
(function (P) {
  "use strict";
  P.particles.install("sparks");
})(window.MosioPrims);
(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  // Words (or letters) slide up out of a mask. Letters stagger by one frame, words by `stagger` seconds.
  P.define("split-reveal", Object.assign({}, C, { by: "words", stagger: null }), (tl, target, v) => {
    if (v.by !== "words" && v.by !== "chars") throw new Error("E_PRIM_VAR split-reveal: by must be words or chars");
    const els = P.all(target);
    const pieces = els.flatMap((el) => P.split(el, v.by));
    const st = v.stagger != null ? v.stagger : (v.by === "chars" ? P.frames(P.RULES.letterStaggerFrames) : P.RULES.wordStaggerS);
    const p = P.plan(v, 0.7, { n: pieces.length, stagger: st, hold: P.readTime(P.countWords(els)) });
    tl.fromTo(pieces, { yPercent: 115 }, { yPercent: 0, duration: p.dur, ease: E.land, stagger: p.stag }, p.at);
    if (p.exitOn) tl.fromTo(els, { opacity: 1, yPercent: 0 }, { opacity: 0, yPercent: -20, duration: p.exitDur, ease: E.launch, immediateRender: false }, p.exitAt);
    return p.result;
  });
})(window.MosioPrims);
(function (P) {
  "use strict";
  const T = { at: 0, duration: null, motion: null };
  const E = P.EASE;
  // style doors: the outgoing layer is cut in two and the halves retract to the frame edges (a = share of the width each half keeps, 50 -> 0).
  // The two halves are one polygon joined by a zero-area strip along one edge.
  function doors(a, vertical) {
    const pts = [[0, 0], [a, 0], [a, 100], [100 - a, 100], [100 - a, 0], [100, 0], [100, 100], [0, 100]];
    return "polygon(" + pts.map(([x, y]) => (vertical ? x + "% " + y : y + "% " + x) + "%").join(", ") + ")";
  }
  // style slit: the incoming layer opens from a line through the middle and widens to the edges.
  const slit = (a, vertical) => (vertical ? "inset(0% " + a + "% 0% " + a + "%)" : "inset(" + a + "% 0% " + a + "% 0%)");
  // Transition that splits the frame along the middle. mode out always uses doors on the outgoing layer, mode in always uses slit on the incoming one.
  P.define("split-screen", Object.assign({}, T, { from: null, to: null, mode: "between", axis: "vertical", style: "doors" }), (tl, target, v) => {
    P.oneOf("split-screen", "axis", v.axis, ["vertical", "horizontal"]);
    P.oneOf("split-screen", "style", v.style, ["doors", "slit"]);
    const [A, B] = P.layers(v, "split-screen");
    const p = P.plan(v, 0.8, { noExit: true, hold: 0 });
    const vert = v.axis === "vertical";
    const useDoors = v.mode === "out" || (v.mode === "between" && v.style === "doors");
    if (useDoors) {
      A.style.zIndex = 2; if (B) B.style.zIndex = 1;
      tl.fromTo(A, { clipPath: doors(50, vert) }, { clipPath: doors(0, vert), duration: p.dur, ease: E.move }, p.at);
    } else {
      B.style.zIndex = 2; if (A) A.style.zIndex = 1;
      tl.fromTo(B, { clipPath: slit(50, vert) }, { clipPath: slit(0, vert), duration: p.dur, ease: E.move }, p.at);
    }
    return p.result;
  });
})(window.MosioPrims);
(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  const ROWS = [["Bahan segar tiap hari", "Stok seminggu sekali"], ["Tanpa pengawet buatan", "Memakai pengawet"], ["Dikemas saat dipesan", "Dikemas sehari sebelumnya"], ["Garansi uang kembali", "Tanpa garansi"]].map((a) => ({ ours: a[0], theirs: a[1] }));
  // root = an empty box (.mp-com). A title and two columns, ours (ticks) against theirs (crosses). The columns slide in, then each
  // row lands in turn: the tick pops and draws, the text slides in, then the cross, and their text. 2 to 6 rows.
  P.define("split-screen-compare", Object.assign({}, C, { title: "Kenapa pilih kami?", ours_label: "Kami", theirs_label: "Biasanya", rows: ROWS }), (tl, target, v) => {
    const id = "split-screen-compare";
    P.str(id, "title", v.title, 40); P.str(id, "ours_label", v.ours_label, 16); P.str(id, "theirs_label", v.theirs_label, 16);
    const rows = P.objs(id, "rows", v.rows, 2, 6), n = rows.length;
    rows.forEach((r, i) => { P.str(id, "rows[" + i + "].ours", r.ours, 36); P.str(id, "rows[" + i + "].theirs", r.theirs, 36); });
    const root = P.one(target, id), wrap = P.tagId(P.el("div", "mp-ssc", root), root, "compare");
    const title = v.title ? P.el("div", "mp-ssc-title", wrap, v.title) : null, cols = P.el("div", "mp-ssc-cols", wrap);
    const mk = (cls, label) => { const c = P.el("div", "mp-ssc-col " + cls, cols); P.el("div", "mp-ssc-h", c, label); return c; };
    const oc = mk("is-ours", v.ours_label), tc = mk("is-theirs", v.theirs_label);
    const ICON = { ours: '<circle cx="20" cy="20" r="19" class="mp-ssc-bg"/><path d="M11 21 L18 28 L30 13" class="mp-ssc-d" pathLength="1"/>', theirs: '<circle cx="20" cy="20" r="18" class="mp-ssc-bg"/><path d="M13 13 L27 27" class="mp-ssc-d" pathLength="1"/><path d="M27 13 L13 27" class="mp-ssc-d" pathLength="1"/>' };
    const cells = rows.map((r) => {
      const mkc = (col, kind, text) => { const row = P.el("div", "mp-ssc-row", col), ic = P.el("span", "mp-ssc-ic", row); P.svg("svg", { viewBox: "0 0 40 40", class: "is-" + kind }, ic).innerHTML = ICON[kind]; ic.querySelectorAll(".mp-ssc-d").forEach((d) => { d.style.strokeDasharray = "1"; d.style.strokeDashoffset = "1"; }); return { ic, t: P.el("span", "mp-ssc-t", row, text) }; };
      return { a: mkc(oc, "ours", r.ours), b: mkc(tc, "theirs", r.theirs) };
    });
    const p = P.plan(v, 1.0 + (n - 1) * 0.6 + 1.0, { hold: 1.2 }), s = P.sched(p);
    tl.fromTo(oc, { opacity: 0, xPercent: -8 }, { opacity: 1, xPercent: 0, duration: s.d(0.7), ease: E.land }, s.t(0.1));
    tl.fromTo(tc, { opacity: 0, xPercent: 8 }, { opacity: 1, xPercent: 0, duration: s.d(0.7), ease: E.land }, s.t(0.1));
    if (title) tl.fromTo(title, { opacity: 0, yPercent: -40 }, { opacity: 1, yPercent: 0, duration: s.d(0.5), ease: E.land }, s.t(0.1));
    cells.forEach((c, i) => {
      const t0 = 1.0 + i * 0.6;
      tl.fromTo(c.a.ic, { scale: 0 }, { scale: 1, duration: s.d(0.35), ease: E.overshoot }, s.t(t0));
      tl.fromTo(c.a.ic.querySelectorAll(".mp-ssc-d"), { strokeDashoffset: 1 }, { strokeDashoffset: 0, duration: s.d(0.3), ease: E.land, immediateRender: false }, s.t(t0 + 0.12));
      tl.fromTo(c.a.t, { opacity: 0, xPercent: -6 }, { opacity: 1, xPercent: 0, duration: s.d(0.4), ease: E.land }, s.t(t0 + 0.05));
      tl.fromTo(c.b.ic, { scale: 0 }, { scale: 1, duration: s.d(0.3), ease: E.overshoot }, s.t(t0 + 0.22));
      tl.fromTo(c.b.ic.querySelectorAll(".mp-ssc-d"), { strokeDashoffset: 1 }, { strokeDashoffset: 0, duration: s.d(0.2), ease: E.land, stagger: s.d(0.12), immediateRender: false }, s.t(t0 + 0.36));
      tl.fromTo(c.b.t, { opacity: 0, xPercent: -6 }, { opacity: 0.7, xPercent: 0, duration: s.d(0.4), ease: E.land }, s.t(t0 + 0.25));
    });
    P.exitFade(tl, p, wrap);
    return p.result;
  });
})(window.MosioPrims);
(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  // root holds [data-mp=figure] (required; contains [data-mp=value] with the final number and optional static
  // prefix/[data-mp=unit]), optional [data-mp=label] and [data-mp=rule]. The number counts, then the label rises.
  P.define("stat-counter", Object.assign({}, C, { from: 0, to: null, decimals: null, separator: "" }), (tl, target, v) => {
    const root = P.one(target, "stat-counter");
    const fig = P.part(root, "figure", true), val = P.part(fig, "value", true), label = P.part(root, "label"), rule = P.part(root, "rule");
    const txt = val.textContent.trim();
    const to = v.to != null ? v.to : parseFloat(txt.replace(/[^0-9.\-]/g, ""));
    if (!isFinite(to)) throw new Error("E_PRIM_VAR stat-counter: no number to count to");
    const dec = v.decimals != null ? v.decimals : ((txt.split(".")[1] || "").replace(/\D/g, "").length);
    const p = P.plan(v, 1.6, { hold: P.readTime(P.countWords([label].filter(Boolean))) });
    const k = p.k, f = (x) => Math.max(P.frames(1), P.q(x * k));
    tl.fromTo(fig, { opacity: 0, yPercent: 20 }, { opacity: 1, yPercent: 0, duration: f(0.4), ease: E.land }, p.at);
    const cp = Object.assign({}, p, { dur: f(1.2) });
    P.countTween(tl, val, Object.assign({}, v, { to, decimals: dec }), cp, p.at);
    if (rule) tl.fromTo(rule, { scaleX: 0.05 }, { scaleX: 1, duration: f(0.6), ease: E.land }, P.q(p.at + 0.2 * k));
    if (label) tl.fromTo(label, { opacity: 0, yPercent: 40 }, { opacity: 1, yPercent: 0, duration: f(0.5), ease: E.land }, P.q(p.at + 1.1 * k));
    if (p.exitOn) tl.fromTo(root, { opacity: 1 }, { opacity: 0, duration: p.exitDur, ease: E.launch, immediateRender: false }, p.exitAt);
    return p.result;
  });
})(window.MosioPrims);
(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  const ICONS = {
    list: '<path d="M9 7h11M9 12h11M9 17h11"/><circle cx="4.5" cy="7" r="1"/><circle cx="4.5" cy="12" r="1"/><circle cx="4.5" cy="17" r="1"/>',
    chat: '<path d="M4 5h16v11H11l-5 4v-4H4z"/><path d="M8 9.5h8M8 12.5h5"/>',
    box: '<path d="M12 3l8 4v10l-8 4-8-4V7z"/><path d="M4 7l8 4 8-4M12 11v10"/>',
    card: '<rect x="3" y="6" width="18" height="12" rx="2"/><path d="M3 10h18M7 15h4"/>',
    clock: '<circle cx="12" cy="12" r="9"/><path d="M12 7v5l3.5 2"/>',
    pin: '<path d="M12 21s-6.5-6-6.5-11a6.5 6.5 0 0 1 13 0c0 5-6.5 11-6.5 11z"/><circle cx="12" cy="10" r="2.3"/>',
    check: '<circle cx="12" cy="12" r="9"/><path d="M8 12.5l3 3 5-6"/>',
  };
  const STEPS = [{ title: "Pilih menu", detail: "Lihat katalog dan tentukan pesananmu", icon: "list" }, { title: "Kirim pesanan", detail: "Lewat chat, tanpa antre", icon: "chat" }, { title: "Terima di rumah", detail: "Dikirim di hari yang sama", icon: "box" }];
  // root = an empty box (.mp-com). A title and 2 to 4 numbered steps (circle, line icon, title, detail) joined by lines that draw from step to step: a
  // row in a wide box, a column in a tall one. Each step lands 1.3 s after the previous one; the line to the next step draws as it lands.
  P.define("step-explainer", Object.assign({}, C, { title: "Cara pesan", steps: STEPS }), (tl, target, v) => {
    const id = "step-explainer";
    P.str(id, "title", v.title, 32);
    const steps = P.objs(id, "steps", v.steps, 2, 4), n = steps.length;
    steps.forEach((r, i) => { P.str(id, "steps[" + i + "].title", r.title, 24); P.str(id, "steps[" + i + "].detail", r.detail, 40); P.oneOf(id, "steps[" + i + "].icon", r.icon, Object.keys(ICONS)); });
    const root = P.one(target, id), col = root.offsetHeight > root.offsetWidth, wrap = P.tagId(P.el("div", "mp-stx" + (col ? " is-col" : ""), root), root, "steps");
    const title = v.title ? P.el("div", "mp-stx-title", wrap, v.title) : null, flow = P.el("div", "mp-stx-flow", wrap), items = [], lines = [];
    steps.forEach((r, i) => {
      if (i) lines.push(P.el("i", "mp-stx-line", flow));
      const st = P.tagId(P.el("div", "mp-stx-step", flow), root, "step-" + (i + 1)), c = P.el("div", "mp-stx-num", st, String(i + 1));
      const tile = P.el("div", "mp-stx-tile", st); P.svg("svg", { viewBox: "0 0 24 24" }, tile).innerHTML = ICONS[r.icon];
      const tx = P.el("div", "mp-stx-txt", st); P.el("span", "mp-stx-t", tx, r.title); P.el("span", "mp-stx-d", tx, r.detail);
      items.push({ c, tile, tx });
    });
    const gap = 1.3, p = P.plan(v, 0.7 + (n - 1) * gap + 1.2, { hold: 1.2 }), s = P.sched(p), prop = col ? "scaleY" : "scaleX";
    if (title) tl.fromTo(title, { opacity: 0, yPercent: -40 }, { opacity: 1, yPercent: 0, duration: s.d(0.6), ease: E.land }, s.t(0.1));
    items.forEach((o, i) => {
      const t0 = 0.7 + i * gap;
      tl.fromTo(o.c, { scale: 0 }, { scale: 1, duration: s.d(0.45), ease: E.overshoot }, s.t(t0));
      tl.fromTo([o.tile, o.tx], { opacity: 0, yPercent: 15 }, { opacity: 1, yPercent: 0, duration: s.d(0.5), ease: E.land, stagger: s.d(0.1) }, s.t(t0 + 0.1));
      if (i < n - 1) tl.fromTo(lines[i], { [prop]: 0 }, { [prop]: 1, duration: s.d(0.6), ease: E.move }, s.t(t0 + 0.6));
    });
    P.exitFade(tl, p, wrap);
    return p.result;
  });
})(window.MosioPrims);
(function (P) {
  "use strict";
  // A rigged stickman. Joint angles are plain numbers on `rig.state`, so GSAP tweens them like any other value and the
  // figure is redrawn from that state on every seek: the same frame always gives the same pose. Acts (pose, run, jump,
  // strike, hit, roll, fall) are scheduled at build time and carry the animation craft a hand-written rig forgets:
  // anticipation before a strike or a jump, a fast contact on the given time, a hit-stop hold, overlap (arms and head
  // trail the body by a frame or two), squash on landing, stretch on take-off, feet kept on the ground, and a shadow.
  //
  // Angles are degrees from hanging straight down; positive turns toward the way the figure faces. `1` limbs are the
  // near ones (drawn in front, full colour), `2` the far ones (behind, dimmer): a stick figure reads in depth only so.
  const FACES = ["calm", "happy", "grin", "angry", "shock", "hurt", "sad", "determined", "smug", "panic", "dizzy", "blink"];
  const POSES = {
    idle:       { lean: 2,   head: 0,   a1s: 8,   a1e: 12,  a2s: -8,  a2e: 14,  l1h: 6,   l1k: 4,   l2h: -6,  l2k: 4 },
    stand:      { lean: 0,   head: 0,   a1s: 4,   a1e: 6,   a2s: -4,  a2e: 6,   l1h: 3,   l1k: 2,   l2h: -3,  l2k: 2 },
    guard:      { lean: 8,   head: 4,   a1s: 48,  a1e: 96,  a2s: 34,  a2e: 108, l1h: 24,  l1k: 22,  l2h: -20, l2k: 16 },
    punch_wind: { lean: -6,  head: 2,   a1s: 28,  a1e: 135, a2s: 72,  a2e: 100, l1h: 20,  l1k: 26,  l2h: -26, l2k: 20 },
    punch:      { lean: 20,  head: 6,   a1s: 90,  a1e: 0,   a2s: 18,  a2e: 125, l1h: 34,  l1k: 22,  l2h: -32, l2k: 4 },
    uppercut_wind: { lean: 26, head: 6, a1s: -10, a1e: 120, a2s: 60,  a2e: 110, l1h: 44,  l1k: 60,  l2h: -10, l2k: 50 },
    uppercut:   { lean: -8,  head: -10, a1s: 160, a1e: 25,  a2s: 30,  a2e: 110, l1h: 10,  l1k: 6,   l2h: -24, l2k: 8 },
    kick_wind:  { lean: -12, head: 0,   a1s: 40,  a1e: 80,  a2s: -30, a2e: 40,  l1h: 72,  l1k: 115, l2h: -4,  l2k: 12 },
    kick:       { lean: -26, head: -4,  a1s: 62,  a1e: 30,  a2s: -52, a2e: 20,  l1h: 96,  l1k: 0,   l2h: -8,  l2k: 6 },
    block:      { lean: -6,  head: -6,  a1s: 118, a1e: 128, a2s: 98,  a2e: 140, l1h: 18,  l1k: 22,  l2h: -24, l2k: 14 },
    dodge:      { lean: -30, head: -14, a1s: 50,  a1e: 90,  a2s: 20,  a2e: 100, l1h: 10,  l1k: 36,  l2h: -40, l2k: 24 },
    hurt:       { lean: -24, head: -26, a1s: -34, a1e: 34,  a2s: 44,  a2e: 22,  l1h: 16,  l1k: 12,  l2h: -22, l2k: 6 },
    crouch:     { lean: 28,  head: -6,  a1s: 26,  a1e: 40,  a2s: -14, a2e: 50,  l1h: 74,  l1k: 124, l2h: 44,  l2k: 112 },
    stretch:    { lean: 4,   head: -8,  a1s: 168, a1e: 8,   a2s: 158, a2e: 14,  l1h: -6,  l1k: 8,   l2h: -16, l2k: 18 },
    tuck:       { lean: 24,  head: 10,  a1s: 64,  a1e: 92,  a2s: 52,  a2e: 96,  l1h: 104, l1k: 132, l2h: 84,  l2k: 124 },
    land:       { lean: 22,  head: 4,   a1s: 54,  a1e: 18,  a2s: 76,  a2e: 22,  l1h: 58,  l1k: 104, l2h: 26,  l2k: 84 },
    cheer:      { lean: -4,  head: -12, a1s: 166, a1e: 14,  a2s: 156, a2e: 26,  l1h: 6,   l1k: 4,   l2h: -8,  l2k: 4 },
    point:      { lean: 4,   head: 2,   a1s: 86,  a1e: 2,   a2s: -6,  a2e: 14,  l1h: 8,   l1k: 4,   l2h: -8,  l2k: 4 },
    wave:       { lean: 0,   head: -4,  a1s: 150, a1e: 44,  a2s: -6,  a2e: 14,  l1h: 6,   l1k: 4,   l2h: -6,  l2k: 4 },
    think:      { lean: 4,   head: 12,  a1s: 32,  a1e: 150, a2s: 30,  a2e: 96,  l1h: 6,   l1k: 4,   l2h: -6,  l2k: 4 },
    shock:      { lean: -12, head: -8,  a1s: 122, a1e: 60,  a2s: 112, a2e: 70,  l1h: 10,  l1k: 8,   l2h: -12, l2k: 6 },
    sad:        { lean: 14,  head: 26,  a1s: 2,   a1e: 4,   a2s: -2,  a2e: 6,   l1h: 4,   l1k: 6,   l2h: -4,  l2k: 6 },
    stumble:    { lean: 46,  head: -18, a1s: 124, a1e: 20,  a2s: -62, a2e: 30,  l1h: 42,  l1k: 30,  l2h: -52, l2k: 62 },
    carry:      { lean: 6,   head: 0,   a1s: 70,  a1e: 64,  a2s: 64,  a2e: 70,  l1h: 6,   l1k: 4,   l2h: -6,  l2k: 4 },
    give:       { lean: 10,  head: 4,   a1s: 80,  a1e: 14,  a2s: 74,  a2e: 18,  l1h: 10,  l1k: 6,   l2h: -8,  l2k: 4 },
    sit:        { lean: 2,   head: 0,   a1s: 30,  a1e: 50,  a2s: 24,  a2e: 56,  l1h: 90,  l1k: 90,  l2h: 84,  l2k: 90 },
    lie:        { lean: 0,   head: -6,  a1s: 150, a1e: 10,  a2s: 30,  a2e: 20,  l1h: 8,   l1k: 4,   l2h: -14, l2k: 18 },
    bow:        { lean: 50,  head: 10,  a1s: 4,   a1e: 6,   a2s: -4,  a2e: 6,   l1h: 4,   l1k: 2,   l2h: -4,  l2k: 2 },
    sit_floor:  { lean: 8,   head: 6,   a1s: 26,  a1e: 30,  a2s: 14,  a2e: 40,  l1h: 88,  l1k: 6,   l2h: 80,  l2k: 30 },
    slump:      { lean: 38,  head: 34,  a1s: 6,   a1e: 10,  a2s: -4,  a2e: 14,  l1h: 86,  l1k: 10,  l2h: 76,  l2k: 40 },
  };
  const JOINTS = ["hand1", "hand2", "head", "hip", "chest"];
  const KEYS = ["lean", "head", "a1s", "a1e", "a2s", "a2e", "l1h", "l1k", "l2h", "l2k"];
  const BODY = ["lean", "l1h", "l1k", "l2h", "l2k"], LIMBS = ["head", "a1s", "a1e", "a2s", "a2e"];
  const STRIKES = { punch: "punch_wind", kick: "kick_wind", uppercut: "uppercut_wind" };
  const rad = (d) => (d * Math.PI) / 180;

  function poseOf(id, p) {
    if (typeof p === "string") { if (!POSES[p]) throw new Error("E_PRIM_VAR " + id + ": unknown pose '" + p + "' (known: " + Object.keys(POSES).join(", ") + ")"); return POSES[p]; }
    if (p && typeof p === "object") { for (const k of Object.keys(p)) if (KEYS.indexOf(k) < 0) throw new Error("E_PRIM_VAR " + id + ": pose key '" + k + "' (known: " + KEYS.join(", ") + ")"); return p; }
    throw new Error("E_PRIM_VAR " + id + ": a pose is a name or an object of joint angles");
  }
  const pick = (o, ks) => { const r = {}; for (const k of ks) if (k in o) r[k] = o[k]; return r; };

  P.define("stick-figure", Object.assign({}, P.COMMON_DEFAULTS, {
    x: 540, ground: 1500, facing: 1, scale: 1, pose: "idle", face: "calm", color: "--text", far: 0.55, width: 14,
    head_fill: null, shadow: true, shadow_color: null, overlap: 2, acts: [], props: [],
  }), (tl, target, v) => {
    const id = "stick-figure", root = P.one(target, id), F = P.frames;
    P.num(id, "scale", v.scale, 0.2, 4); P.num(id, "width", v.width, 2, 40); P.num(id, "far", v.far, 0, 1);
    P.int(id, "overlap", v.overlap, 0, 6); P.oneOf(id, "facing", v.facing, [1, -1]); P.oneOf(id, "face", v.face, FACES);
    if (!Array.isArray(v.acts)) throw new Error("E_PRIM_VAR " + id + ": acts must be a list");
    const col = (c) => (c && c.startsWith("--") ? "var(" + c + ")" : c);
    const S = v.scale, L = { r: 34 * S, neck: 8 * S, torso: 112 * S, ua: 70 * S, fa: 66 * S, th: 88 * S, sh: 86 * S, foot: 22 * S };

    // ---- drawing ----
    if (getComputedStyle(root).position === "static") root.style.position = "absolute";
    // lengths are 1080p design px: the shorter side of the box is 1080, so the same numbers fit any output size
    const BW = root.offsetWidth || 1080, BH = root.offsetHeight || 1920, K = 1080 / Math.min(BW, BH), W = BW * K, H = BH * K;
    const svg = P.svg("svg", { viewBox: "0 0 " + W.toFixed(2) + " " + H.toFixed(2), width: BW, height: BH, style: "position:absolute;left:0;top:0;overflow:visible" }, root);
    const stroke = { fill: "none", stroke: col(v.color), "stroke-width": v.width * S, "stroke-linecap": "round", "stroke-linejoin": "round" };
    const shadow = v.shadow ? P.svg("ellipse", { rx: 70 * S, ry: 12 * S, fill: v.shadow_color ? col(v.shadow_color) : "color-mix(in srgb, var(--bg), black 75%)", opacity: 0.22 }, svg) : null;
    const body = P.svg("g", {}, svg);
    const farG = P.svg("g", { opacity: v.far }, body);
    const arm2 = P.svg("path", stroke, farG), leg2 = P.svg("path", stroke, farG);
    const leg1 = P.svg("path", stroke, body), torso = P.svg("path", stroke, body);
    const headG = P.svg("g", {}, body);
    P.svg("circle", Object.assign({}, stroke, { r: L.r, fill: v.head_fill ? col(v.head_fill) : "none" }), headG);
    const faceG = P.svg("g", { fill: "none", stroke: col(v.color), "stroke-width": 5 * S, "stroke-linecap": "round" }, headG);
    const brow = P.svg("path", {}, faceG), eyes = P.svg("path", { "stroke-width": 9 * S }, faceG), mouth = P.svg("path", {}, faceG);
    const arm1 = P.svg("path", stroke, body);
    P.tagId(svg, root, "rig");
    const props = (v.props || []).map((p) => {
      const el = P.one(p.el, id + " props");
      // a prop that turns or flips does so about the joint (its top-left corner sits on the joint)
      if (p.rotate || p.mirror) el.style.transformOrigin = "0 0";
      return { el, joint: P.oneOf(id, "props.joint", p.joint || "hand1", JOINTS), dx: p.dx || 0, dy: p.dy || 0, rotate: !!p.rotate, mirror: !!p.mirror };
    });

    // face shapes in head space (r = 34, facing right; mirrored for facing -1)
    const FACE = {
      calm: ["M2 -16 l12 0 M20 -16 l12 0", "M8 -4 l0 1 M26 -4 l0 1", "M10 14 q8 5 16 0"],
      happy: ["M2 -18 q6 -4 12 0 M20 -18 q6 -4 12 0", "M8 -4 l0 1 M26 -4 l0 1", "M6 10 q11 14 24 0"],
      grin: ["M2 -18 q6 -4 12 0 M20 -18 q6 -4 12 0", "M5 -4 q3 -4 6 0 M23 -4 q3 -4 6 0", "M4 9 q13 18 26 0 z"],
      angry: ["M2 -20 l12 6 M32 -20 l-12 6", "M8 -4 l0 1 M26 -4 l0 1", "M8 16 q9 -6 18 0"],
      shock: ["M2 -22 q6 -5 12 0 M20 -22 q6 -5 12 0", "M8 -6 l0 4 M26 -6 l0 4", "M12 12 q5 -6 10 0 q-5 8 -10 0"],
      hurt: ["M2 -14 l12 -5 M32 -14 l-12 -5", "M4 -6 l8 6 M12 -6 l-8 6 M22 -6 l8 6 M30 -6 l-8 6", "M8 16 q4 -4 8 0 q4 4 8 0 q4 -4 8 0"],
      sad: ["M2 -14 l12 -5 M32 -14 l-12 -5", "M8 -3 l0 1 M26 -3 l0 1", "M9 18 q9 -8 18 0"],
      determined: ["M2 -18 l12 4 M32 -18 l-12 4", "M8 -4 l0 1 M26 -4 l0 1", "M9 14 l18 0"],
      smug: ["M2 -16 l12 -2 M20 -20 l12 4", "M6 -4 l6 0 M24 -4 l6 0", "M8 12 q10 6 20 -4"],
      panic: ["M2 -22 l12 -4 M32 -22 l-12 -4", "M8 -7 l0 5 M26 -7 l0 5", "M8 10 q10 12 20 0 q-10 -4 -20 0"],
      dizzy: ["", "M4 -8 l8 8 M12 -8 l-8 8 M22 -8 l8 8 M30 -8 l-8 8", "M8 14 q5 4 10 0 q5 -4 10 0"],
      blink: ["M2 -16 l12 0 M20 -16 l12 0", "M4 -3 l8 0 M22 -3 l8 0", "M10 14 q8 5 16 0"],
    };

    const st = Object.assign({ x: v.x, air: 0, rot: 0, pv: 1, sq: 1, facing: v.facing, loco: 0, phase: 0, gait: 0, face: v.face }, POSES.idle, poseOf(id, v.pose));
    const fmt = (n) => n.toFixed(1);
    const seg = (a, b, c) => "M" + fmt(a[0]) + " " + fmt(a[1]) + " L" + fmt(b[0]) + " " + fmt(b[1]) + " L" + fmt(c[0]) + " " + fmt(c[1]);
    const at = (o, ang, len, f) => [o[0] + f * Math.sin(rad(ang)) * len, o[1] + Math.cos(rad(ang)) * len];
    // locomotion cycle (run when gait = 1, walk when 0) at phase p, blended over the pose by `loco`
    function cycle(p, gait) {
      const th = 2 * Math.PI * p, A = 22 + 18 * gait, K = 10 + 70 * gait, s = Math.sin(th), c = Math.cos(th);
      const kn = (cc) => 6 + K * Math.max(0, cc);
      return { lean: 3 + 13 * gait, head: -2 * gait, l1h: A * s, l1k: kn(c), l2h: -A * s, l2k: kn(-c),
        a1s: -(16 + 30 * gait) * s, a1e: 14 + 76 * gait, a2s: (16 + 30 * gait) * s, a2e: 14 + 76 * gait, bob: (4 + 10 * gait) * Math.abs(Math.cos(th)) };
    }
    let joints = null;
    function draw() {
      const f = st.facing, q = {};
      const cy = st.loco > 0 ? cycle(st.phase, st.gait) : null;
      for (const k of KEYS) q[k] = cy ? st[k] + (cy[k] - st[k]) * st.loco : st[k];
      // the lower foot stands on the ground: hip height comes from the legs, so a crouch lowers the body by itself
      const drop = Math.max(L.th * Math.cos(rad(q.l1h)) + L.sh * Math.cos(rad(q.l1h - q.l1k)), L.th * Math.cos(rad(q.l2h)) + L.sh * Math.cos(rad(q.l2h - q.l2k)));
      const bob = cy ? cy.bob * st.loco : 0;
      const hip = [st.x, v.ground - st.air - drop - bob];
      const up = [f * Math.sin(rad(q.lean)), -Math.cos(rad(q.lean))];
      const chest = [hip[0] + up[0] * L.torso, hip[1] + up[1] * L.torso];
      const sho = [hip[0] + up[0] * (L.torso - 10 * S), hip[1] + up[1] * (L.torso - 10 * S)];
      const hang = 180 + q.lean + q.head * 0.4;
      const headC = [chest[0] + f * Math.sin(rad(q.lean + q.head * 0.4)) * (L.neck + L.r), chest[1] - Math.cos(rad(q.lean + q.head * 0.4)) * (L.neck + L.r)];
      const limb = (o, a1, a2, l1, l2) => { const m = at(o, a1, l1, f), e = at(m, a2, l2, f); return [o, m, e]; };
      const A1 = limb(sho, q.a1s + q.lean, q.a1s + q.lean + q.a1e, L.ua, L.fa), A2 = limb(sho, q.a2s + q.lean, q.a2s + q.lean + q.a2e, L.ua, L.fa);
      const G1 = limb(hip, q.l1h, q.l1h - q.l1k, L.th, L.sh), G2 = limb(hip, q.l2h, q.l2h - q.l2k, L.th, L.sh);
      const foot = (g) => " L" + fmt(g[2][0] + f * L.foot) + " " + fmt(g[2][1] + 2 * S);
      arm1.setAttribute("d", seg(A1[0], A1[1], A1[2])); arm2.setAttribute("d", seg(A2[0], A2[1], A2[2]));
      leg1.setAttribute("d", seg(G1[0], G1[1], G1[2]) + foot(G1)); leg2.setAttribute("d", seg(G2[0], G2[1], G2[2]) + foot(G2));
      torso.setAttribute("d", "M" + fmt(hip[0]) + " " + fmt(hip[1]) + " L" + fmt(chest[0]) + " " + fmt(chest[1]));
      headG.setAttribute("transform", "translate(" + fmt(headC[0]) + " " + fmt(headC[1]) + ") rotate(" + fmt(f * (q.lean * 0.5 + q.head)) + ")");
      const fc = FACE[st.face] || FACE.calm;
      faceG.setAttribute("transform", "scale(" + f * S + " " + S + ") translate(-12 0)");
      brow.setAttribute("d", fc[0] || "M0 0"); eyes.setAttribute("d", fc[1]); mouth.setAttribute("d", fc[2]);
      // squash and stretch about the feet, spin about the belly; volume is kept (x scales by 1 / sqrt(y))
      const sy = st.sq, sx = 1 / Math.sqrt(sy), pivot = [hip[0], v.ground - st.air - (drop * 0.9 + bob) * st.pv];
      body.setAttribute("transform", "rotate(" + fmt(f * st.rot) + " " + fmt(pivot[0]) + " " + fmt(pivot[1]) + ") translate(" + fmt(st.x) + " " + fmt(v.ground) + ") scale(" + sx.toFixed(4) + " " + sy.toFixed(4) + ") translate(" + fmt(-st.x) + " " + fmt(-v.ground) + ")");
      if (shadow) { const k = Math.max(0.35, 1 - st.air / (400 * S)); shadow.setAttribute("cx", fmt(st.x)); shadow.setAttribute("cy", fmt(v.ground + 4 * S)); shadow.setAttribute("rx", fmt(70 * S * k * sx)); shadow.setAttribute("opacity", (0.22 * k).toFixed(3)); }
      // joints where they are drawn: through the body's squash and spin, so a held prop stays in the hand in a roll
      const ca = Math.cos(rad(f * st.rot)), sa = Math.sin(rad(f * st.rot));
      const world = (p) => {
        const x = st.x + (p[0] - st.x) * sx - pivot[0], y = v.ground + (p[1] - v.ground) * sy - pivot[1];
        return [pivot[0] + x * ca - y * sa, pivot[1] + x * sa + y * ca];
      };
      const dir = (a, b) => (Math.atan2(b[1] - a[1], b[0] - a[0]) * 180) / Math.PI;
      // the angle a prop turns by with its joint: the head's tilt, the torso's lean, a hand along its forearm
      const turn = { head: f * (q.lean * 0.5 + q.head), hip: f * q.lean, chest: f * q.lean, hand1: dir(A1[1], A1[2]) - (f > 0 ? 0 : 180), hand2: dir(A2[1], A2[2]) - (f > 0 ? 0 : 180) };
      joints = { hand1: world(A1[2]), hand2: world(A2[2]), head: world(headC), hip: world(hip), chest: world(chest) };
      for (const p of props) {
        const j = joints[p.joint];
        if (!p.rotate && !p.mirror) { p.el.style.transform = "translate(" + fmt((j[0] + f * p.dx) / K) + "px," + fmt((j[1] + p.dy) / K) + "px)"; continue; }
        const a = p.rotate ? turn[p.joint] + f * st.rot : 0, m = p.mirror ? f : 1, ox = p.mirror ? p.dx : f * p.dx;
        p.el.style.transform = "translate(" + fmt(j[0] / K) + "px," + fmt(j[1] / K) + "px) rotate(" + fmt(a) + "deg) scale(" + m + ",1) translate(" + fmt(ox / K) + "px," + fmt(p.dy / K) + "px)";
      }
    }

    // ---- acts ----
    const cur = { x: v.x, facing: v.facing, pose: Object.assign({}, pick(st, KEYS)) };
    const lag = F(v.overlap);
    const set = (t, props) => { if (P.q(t) <= 0) Object.assign(st, props); else tl.set(st, props, P.tick(t)); };
    // pose change with overlap: body first, head and arms trail by `overlap` frames and settle with a little follow-through
    function poseTo(t, pose, dur, ease, follow) {
      const target = Object.assign({}, cur.pose, pose);
      const b = pick(target, BODY), l = pick(target, LIMBS);
      tl.to(st, Object.assign(b, { duration: dur, ease: ease || P.EASE.move }), P.q(t));
      tl.to(st, Object.assign(l, { duration: dur + lag, ease: follow ? "back.out(1.6)" : ease || P.EASE.move }), P.q(t + (follow ? lag : 0)));
      cur.pose = target;
    }
    let end = P.q(v.at), times = [];
    for (const a of v.acts) {
      let t = P.q(a.at != null ? a.at : end);
      // an act that starts within one frame of the previous end (times rounded to frames) starts on that end
      if (t < end && t >= end - F(1) - 1e-6 && !a.face && !a.with) t = end;
      if (t < end - 1e-6 && !a.face && !a.with) throw new Error("E_PRIM_VAR " + id + ": acts must be in time order (act at " + t + " starts before the previous ends at " + end + ")");
      if (a.face) { P.oneOf(id, "face", a.face, FACES); set(t, { face: a.face }); if (Object.keys(a).length === 2) { times.push({ face: a.face, at: t }); continue; } }
      if (a.facing) { P.oneOf(id, "facing", a.facing, [1, -1]); set(t, { facing: a.facing }); cur.facing = a.facing; }
      if (a.pose) {
        const d = a.dur != null ? a.dur : 0.3;
        poseTo(t, poseOf(id, a.pose), d, a.ease, a.follow !== false);
        if (a.x != null) { tl.fromTo(st, { x: cur.x }, { x: a.x, duration: d, ease: a.ease || P.EASE.move, immediateRender: false }, t); cur.x = a.x; }
        end = P.q(t + d); times.push({ pose: a.pose, at: t, end }); continue;
      }
      if (a.run || a.walk) {
        const o = a.run || a.walk, gait = a.run ? 1 : 0, until = P.q(P.num(id, "until", o.until, t + 0.1, 1e4));
        const dx = o.to - cur.x, dir = dx < 0 ? -1 : 1, cyc = (gait ? 430 : 290) * S;
        set(t, { facing: dir, gait }); cur.facing = dir;
        const ph = { d: 0 }, x0 = cur.x;
        tl.to(st, { loco: 1, duration: F(4), ease: "power1.out" }, t);
        tl.fromTo(ph, { d: 0 }, { d: Math.abs(dx), duration: until - t, ease: o.ease || "power1.inOut", immediateRender: false, onUpdate: () => { st.x = x0 + dir * ph.d; st.phase = ph.d / cyc; } }, t);
        tl.to(st, { loco: 0, duration: F(5), ease: "power2.out" }, until - F(3));
        if (o.face) set(t, { face: o.face });
        cur.x = o.to; end = until; times.push({ [gait ? "run" : "walk"]: o.to, at: t, arrive: until }); continue;
      }
      if (a.jump) {
        // anticipation crouch before `at` (take-off), stretch on the way up, tuck at the top, land with a squash at `until`
        const o = a.jump, until = P.q(P.num(id, "until", o.until, t + 0.2, 1e4)), h = (o.height != null ? o.height : 220) * S, to = o.to != null ? o.to : cur.x;
        const pre = F(5), air = until - t, prev = Object.assign({}, cur.pose);
        poseTo(t - pre, POSES.crouch, pre, "power2.out", false); tl.to(st, { sq: 0.86, duration: pre, ease: "power2.out" }, t - pre);
        poseTo(t, POSES.stretch, F(4), "power3.out", false); tl.to(st, { sq: 1.12, duration: F(3), ease: "power2.out" }, t);
        tl.to(st, { sq: 1, duration: F(5), ease: "power2.inOut" }, t + F(3));
        poseTo(t + air * 0.3, a.jump.pose ? poseOf(id, a.jump.pose) : POSES.tuck, air * 0.4, "power2.inOut", true);
        const ar = { u: 0 };
        const jx = cur.x;
        tl.fromTo(ar, { u: 0 }, { u: 1, duration: air, ease: "none", immediateRender: false, onUpdate: () => { st.air = 4 * h * ar.u * (1 - ar.u); st.x = jx + (to - jx) * ar.u; } }, t);
        poseTo(until - F(3), POSES.land, F(3), "power2.in", false);
        tl.to(st, { sq: 0.8, duration: F(2), ease: "power2.out" }, until); tl.to(st, { sq: 1, duration: F(8), ease: "back.out(2)" }, until + F(2));
        poseTo(until + F(4), o.end ? poseOf(id, o.end) : prev, 0.3, "power2.out", true);
        cur.x = to; end = P.q(until + F(4) + 0.3); times.push({ jump: to, takeoff: t, land: until }); continue;
      }
      if (a.strike) {
        // `at` is the contact frame (put the hit sound there): wind-up before it, a 2-frame snap, a hold, recover to guard
        const k = P.oneOf(id, "strike", a.strike, ["punch", "kick", "uppercut"]), wind = F(a.wind != null ? Math.round(a.wind * P.fps()) : 6), hold = F(a.hold != null ? a.hold : 3);
        poseTo(t - wind - F(2), POSES[STRIKES[k]], wind, "power2.out", false);
        poseTo(t - F(2), POSES[k], F(2), "power4.in", false);
        if (a.lunge) { tl.fromTo(st, { x: cur.x }, { x: cur.x + cur.facing * a.lunge, duration: F(4), ease: "power3.out", immediateRender: false }, t - F(2)); cur.x += cur.facing * a.lunge; }
        poseTo(t + hold, POSES.guard, 0.3, "power2.out", true);
        end = P.q(t + hold + 0.3); times.push({ strike: k, contact: t }); continue;
      }
      if (a.hit || a.block) {
        const o = a.hit || a.block, power = o.power != null ? o.power : 1;
        const back = -cur.facing * (a.hit ? 70 : 24) * power * S, rec = a.hit ? 0.45 : 0.25;
        poseTo(t, a.hit ? POSES.hurt : POSES.block, F(2), "power4.out", false);
        tl.fromTo(st, { x: cur.x }, { x: cur.x + back, duration: 0.3, ease: "power3.out", immediateRender: false }, t); cur.x += back;
        if (a.hit) set(t, { face: o.face || "hurt" });
        if (!o.stay) poseTo(t + F(4), POSES.guard, rec, "power2.inOut", true);
        end = P.q(t + (o.stay ? F(2) : F(4) + rec)); times.push({ [a.hit ? "hit" : "block"]: t }); continue;
      }
      if (a.roll) {
        const o = a.roll, until = P.q(P.num(id, "until", o.until, t + 0.2, 1e4)), prev = Object.assign({}, cur.pose);
        poseTo(t, POSES.tuck, F(4), "power2.out", false);
        tl.to(st, { rot: "+=360", duration: until - t, ease: "power1.inOut" }, t);
        tl.fromTo(st, { x: cur.x }, { x: o.to, duration: until - t, ease: "power1.inOut", immediateRender: false }, t);
        poseTo(until - F(2), o.pose ? poseOf(id, o.pose) : POSES.land, F(3), "power2.out", false);
        poseTo(until + F(3), o.end ? poseOf(id, o.end) : prev, 0.3, "power2.out", true);
        cur.x = o.to; end = P.q(until + F(3) + 0.3); times.push({ roll: o.to, at: t, until }); continue;
      }
      if (a.fall) {
        // fall flat: tip over the feet, hit the ground on `until` with a small bounce
        const o = a.fall, until = P.q(P.num(id, "until", o.until, t + 0.15, 1e4));
        P.oneOf(id, "fall.dir", o.dir || "back", ["back", "forward", "down"]);
        if (o.dir === "down") {
          // collapse in place (vertical frames): knees give, the hips reach the floor on `until`, a small settle
          poseTo(t, POSES.crouch, (until - t) * 0.5, "power2.in", false);
          poseTo(t + (until - t) * 0.5, POSES.slump, (until - t) * 0.5, "power2.in", true);
          tl.to(st, { sq: 0.9, duration: F(2), ease: "power2.out" }, until); tl.to(st, { sq: 1, duration: F(6), ease: "power2.out" }, until + F(2));
          if (o.face) set(t, { face: o.face });
          end = P.q(until + F(8)); times.push({ fall: "down", land: until }); continue;
        }
        const dir = o.dir === "forward" ? 1 : -1;
        set(t, { pv: 0 });
        poseTo(t, dir > 0 ? POSES.stumble : POSES.hurt, (until - t) * 0.6, "power2.in", false);
        poseTo(until - F(2), POSES.lie, F(6), "power2.out", true);
        tl.to(st, { rot: dir * 84, duration: until - t, ease: "power2.in" }, t);
        tl.to(st, { rot: dir * 78, duration: F(3), ease: "power2.out" }, until); tl.to(st, { rot: dir * 84, duration: F(4), ease: "power2.in" }, until + F(3));
        if (o.face) set(t, { face: o.face });
        end = P.q(until + F(7)); times.push({ fall: o.dir || "back", land: until }); continue;
      }
      if (a.get_up) {
        const d = a.get_up.dur || 0.6;
        tl.to(st, { rot: 0, duration: d, ease: "power2.inOut" }, t); set(t + d, { pv: 1 });
        poseTo(t, POSES.crouch, d * 0.6, "power2.out", false); poseTo(t + d * 0.6, POSES.guard, d * 0.4, "power2.out", true);
        end = P.q(t + d); times.push({ get_up: t }); continue;
      }
      if (a.blink) { set(t, { face: "blink" }); set(t + F(3), { face: a.blink === true ? st.face : a.blink }); continue; }
      throw new Error("E_PRIM_VAR " + id + ": unknown act " + JSON.stringify(Object.keys(a)) + " (pose, run, walk, jump, strike, hit, block, roll, fall, get_up, face, blink)");
    }

    // redraw from state on every seek (and on GSAP updates outside Mosio, for the gallery)
    if (P.q(end) > tl.duration()) tl.to({}, { duration: 0 }, P.q(end));
    tl.eventCallback("onUpdate", ((prev) => function () { draw(); if (prev) prev.apply(this, arguments); })(tl.eventCallback("onUpdate")));
    if (window.__mosio && typeof window.__mosio.onSeek === "function") window.__mosio.onSeek(() => draw()); else draw();
    draw();
    // where a joint is at time t, in 1080p design px (to throw a prop from the hand, aim a burst at a foot of a kick):
    // seeks the timeline there and back, so call it after every act is scheduled and before playback
    const jointAt = (name, t) => {
      P.oneOf(id, "jointAt", name, JOINTS);
      const was = tl.time();
      // events on: a run moves x in its onUpdate, which a default (silent) seek skips
      tl.seek(t, false); draw();
      const j = joints[name].slice();
      tl.seek(was, false); draw();
      return j;
    };
    const rig = { state: st, poses: POSES, faces: FACES, draw, joints: () => joints, jointAt, poseTo };
    return { at: P.q(v.at), end, entrance_end: P.q(v.at), exit_at: null, hold_s: 0, times, rig };
  });
  P.STICK_POSES = POSES;
})(window.MosioPrims);
(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  // root = an empty box (.mp-com). An abstract street grid (seeded, slightly rotated, one diagonal avenue and a park block) draws
  // line by line on a map panel, a pin drops at `drop_at` with a squash and two small bounces, a ripple spreads, and a card with
  // the shop name, street and opening hours rises. The map is drawn shapes only: it is not a real place or a real map.
  P.define("store-location-pin", Object.assign({}, C, { shop: "Kopi Senja", street: "Jl. Melati No. 12, Bandung", hours: "Buka 08.00–21.00", seed: 5, drop_at: 1.5 }), (tl, target, v) => {
    const id = "store-location-pin";
    P.str(id, "shop", v.shop, 28); P.str(id, "street", v.street, 48); P.str(id, "hours", v.hours, 32);
    P.int(id, "seed", v.seed, 1, 999); P.num(id, "drop_at", v.drop_at, 0.8, 3);
    const rnd = P.rng(v.seed * 4099 + 3), root = P.one(target, id), wrap = P.tagId(P.el("div", "mp-slp", root), root, "map");
    const map = P.svg("svg", { viewBox: "0 0 160 90", preserveAspectRatio: "xMidYMid slice", class: "mp-slp-map" }, wrap);
    const g = P.svg("g", { transform: "rotate(-14 80 45)" }, map), lines = [];
    P.svg("rect", { x: 20, y: 46, width: 28, height: 20, rx: 3, class: "mp-slp-park" }, g);
    const road = (x1, y1, x2, y2, w) => { const l = P.svg("line", { x1, y1, x2, y2, "stroke-width": w, pathLength: "1", class: "mp-slp-road" }, g); l.style.strokeDasharray = "1"; l.style.strokeDashoffset = "1"; lines.push(l); };
    for (let y = -40 + rnd() * 10, i = 0; y < 130; i++) { road(-60, y, 220, y + (rnd() - 0.5) * 3, i % 4 === 1 ? 2.4 : 1); y += 14 + rnd() * 10; }
    for (let x = -40 + rnd() * 10, j = 0; x < 200; j++) { road(x, -60, x + (rnd() - 0.5) * 3, 150, j % 4 === 2 ? 2.4 : 1); x += 14 + rnd() * 10; }
    road(-60, 95, 220, 10, 2);
    const shadow = P.el("div", "mp-slp-shadow", wrap), ripple = P.el("div", "mp-slp-ripple", wrap), pin = P.tagId(P.el("div", "mp-slp-pin", wrap), root, "pin");
    const psv = P.svg("svg", { viewBox: "0 0 132 176" }, pin);
    P.svg("path", { d: "M66 172 C66 172 8 106 8 64 C8 30 33 6 66 6 C99 6 124 30 124 64 C124 106 66 172 66 172 Z", class: "mp-slp-pinbody" }, psv); P.svg("circle", { cx: 66, cy: 64, r: 22, class: "mp-slp-pinhole" }, psv);
    const card = P.tagId(P.el("div", "mp-slp-card", wrap), root, "card"), shop = P.el("div", "mp-slp-shop", card, v.shop), street = P.el("div", "mp-slp-street", card, v.street);
    const hrs = v.hours ? P.el("div", "mp-slp-hrs", card, v.hours) : null;
    const hit = v.drop_at + 0.42, p = P.plan(v, hit + 0.7 + 0.55 + 0.45, { hold: 1.2 }), s = P.sched(p);
    tl.fromTo(g, { scale: 1.1, transformOrigin: "50% 50%" }, { scale: 1, duration: s.d(3), ease: E.land }, s.t(0));
    tl.fromTo(lines, { strokeDashoffset: 1 }, { strokeDashoffset: 0, duration: s.d(0.9), ease: E.land, stagger: s.d(0.55 / lines.length) }, s.t(0.1));
    tl.fromTo(pin, { yPercent: -260, opacity: 0 }, { yPercent: 0, opacity: 1, duration: s.d(0.42), ease: E.launch }, s.t(v.drop_at));
    tl.fromTo(shadow, { scale: 0.2, opacity: 0 }, { scale: 1, opacity: 1, duration: s.d(0.42), ease: E.launch }, s.t(v.drop_at));
    tl.fromTo(pin, { scaleY: 1, scaleX: 1 }, { scaleY: 0.86, scaleX: 1.1, duration: s.d(0.07), ease: E.land, immediateRender: false }, s.t(hit));
    tl.to(pin, { scaleY: 1, scaleX: 1, yPercent: -22, duration: s.d(0.2), ease: E.land, immediateRender: false }, s.t(hit + 0.07));
    tl.to(pin, { yPercent: 0, duration: s.d(0.2), ease: E.launch, immediateRender: false }, s.t(hit + 0.27));
    tl.to(pin, { yPercent: -7, duration: s.d(0.1), ease: E.land, immediateRender: false }, s.t(hit + 0.47));
    tl.to(pin, { yPercent: 0, duration: s.d(0.1), ease: E.launch, immediateRender: false }, s.t(hit + 0.57));
    tl.fromTo(ripple, { scale: 0.2, opacity: 0.55 }, { scale: 1.8, opacity: 0, duration: s.d(0.8), ease: E.land, immediateRender: false }, s.t(hit));
    tl.fromTo(card, { yPercent: 160, opacity: 0 }, { yPercent: 0, opacity: 1, duration: s.d(0.75), ease: E.land }, s.t(hit + 0.55));
    tl.fromTo([shop, street, hrs].filter(Boolean), { opacity: 0, yPercent: 40 }, { opacity: 1, yPercent: 0, duration: s.d(0.45), ease: E.land, stagger: s.d(0.1) }, s.t(hit + 0.7));
    P.exitFade(tl, p, wrap);
    return p.result;
  });
})(window.MosioPrims);
(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  // root holds [data-mp=title] (required), optional [data-mp=eyebrow], [data-mp=subtitle], [data-mp=rule].
  // Order: rule draws, eyebrow rises, title words rise (stagger), subtitle follows once the title has landed.
  P.define("title-card", Object.assign({}, C, { gap_s: 0.25 }), (tl, target, v) => {
    const root = P.one(target, "title-card");
    const title = P.part(root, "title", true), eyebrow = P.part(root, "eyebrow"), sub = P.part(root, "subtitle"), rule = P.part(root, "rule");
    const words = P.split(title, "words");
    const st = P.RULES.wordStaggerS, d = 0.6;
    const lead = (eyebrow || rule ? 0.15 : 0), tail = sub ? v.gap_s + 0.2 : 0;
    const natural = lead + d + st * (words.length - 1) + tail;
    const p = P.plan(v, natural, { hold: P.readTime(P.countWords([title, sub].filter(Boolean))) });
    const s = p.k * 1;   // shrink factor when the slot is short
    for (const m of title.querySelectorAll(".mp-m")) m.style.overflow = "visible";
    if (rule) tl.fromTo(rule, { scaleX: 0.05 }, { scaleX: 1, duration: Math.max(P.frames(1), P.q(0.5 * s)), ease: E.land }, p.at);
    if (eyebrow) tl.fromTo(eyebrow, { opacity: 0, yPercent: 60 }, { opacity: 1, yPercent: 0, duration: Math.max(P.frames(1), P.q(0.5 * s)), ease: E.land }, p.at);
    const t0 = P.q(p.at + lead * s);
    tl.fromTo(words, { opacity: 0, yPercent: 50 }, { opacity: 1, yPercent: 0, duration: Math.max(P.frames(1), P.q(d * s)), ease: E.land, stagger: st * s }, t0);
    if (sub) tl.fromTo(sub, { opacity: 0, yPercent: 40 }, { opacity: 1, yPercent: 0, duration: Math.max(P.frames(1), P.q(0.5 * s)), ease: E.land }, P.q(t0 + (d + st * (words.length - 1) + v.gap_s) * s));
    if (p.exitOn) tl.fromTo(root, { opacity: 1 }, { opacity: 0, duration: p.exitDur, ease: E.launch, immediateRender: false }, p.exitAt);
    return p.result;
  });
})(window.MosioPrims);
(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS;
  const TONE = { accent: "var(--accent)", main: "var(--main)", text: "var(--text)" };
  const BLINK_FRAMES = 8;   // half a blink period: on 8 frames, off 8 frames
  // Letters appear one by one at a fixed rate, with a caret that follows the last letter. Every step lands on a whole
  // frame, so the result is the same on every render. After the last letter the caret blinks a finite number of times.
  P.define("typewriter", Object.assign({}, C, { cps: 22, lead: 0.3, caret: "blink", tone: "accent" }), (tl, target, v) => {
    P.oneOf("typewriter", "caret", v.caret, ["blink", "solid", "none"]);
    P.oneOf("typewriter", "tone", v.tone, Object.keys(TONE));
    const el = P.one(target, "typewriter");
    const chars = P.split(el, "chars");
    const n = chars.length;
    if (!n) throw new Error("E_PRIM_TARGET typewriter: the target has no text");
    P.openMasks([el]);
    el.style.setProperty("--mp-tone", TONE[v.tone]);
    const natural = v.lead + n / v.cps;
    const p = P.plan(v, natural, { hold: P.readTime(P.countWords([el])) });
    const lead = v.lead * p.k, span = Math.max(P.frames(n), p.dur - lead), f1 = P.frames(1);
    // one letter per frame at the fastest: letter i appears at times[i]
    const times = [];
    for (let i = 0; i < n; i++) times.push(Math.max(i ? times[i - 1] + f1 : 0, P.q(p.at + lead + (i * span) / n)));
    const typedEnd = times[n - 1];
    // carets[j] sits after j letters
    const carets = [];
    if (v.caret !== "none") {
      for (let j = 0; j <= n; j++) {
        const c = document.createElement("span"); c.className = "mp-caret"; c.setAttribute("aria-hidden", "true");
        if (j === 0) chars[0].before(c); else chars[j - 1].after(c);
        carets.push(c);
      }
    }
    window.gsap.set(chars, { opacity: 0 });
    window.gsap.set(carets, { opacity: 0 });
    chars.forEach((c, i) => P.setAt(tl, c, { opacity: 1 }, times[i]));
    if (carets.length) {
      if (times[0] > p.at) { P.setAt(tl, carets[0], { opacity: 1 }, p.at); P.setAt(tl, carets[0], { opacity: 0 }, times[0]); }
      for (let j = 1; j < n; j++) { P.setAt(tl, carets[j], { opacity: 1 }, times[j - 1]); P.setAt(tl, carets[j], { opacity: 0 }, times[j]); }
      P.setAt(tl, carets[n], { opacity: 1 }, typedEnd);
      if (v.caret === "blink") {
        // finite blink after the last letter, ending visible; stops before the exit starts
        const stop = p.exitOn ? p.exitAt : p.end;
        let k = 1;
        for (; typedEnd + (k + 1) * P.frames(BLINK_FRAMES) < stop && k < 12; k++) {}
        if (k % 2) k -= 1;
        for (let j = 1; j <= k; j++) P.setAt(tl, carets[n], { opacity: j % 2 ? 0 : 1 }, typedEnd + j * P.frames(BLINK_FRAMES));
      }
    }
    if (p.exitOn) tl.fromTo(el, { opacity: 1 }, { opacity: 0, duration: p.exitDur, ease: P.EASE.launch, immediateRender: false }, p.exitAt);
    return Object.assign({}, p.result, { entrance_end: typedEnd });
  });
})(window.MosioPrims);
(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  const TONE = { accent: "var(--accent)", main: "var(--main)" };
  // A line draws itself under the words of each target (use an inline element). Wraps across lines with the text.
  P.define("underline-draw", Object.assign({}, C, { tone: "main", from: "left", thickness_em: 0.09, stagger: 0.2 }), (tl, target, v) => {
    P.oneOf("underline-draw", "tone", v.tone, Object.keys(TONE));
    P.oneOf("underline-draw", "from", v.from, ["left", "right"]);
    const els = P.all(target);
    const p = P.plan(v, 0.55, { n: els.length, stagger: v.stagger, hold: P.readTime(P.countWords(els)) });
    const here = v.from === "left" ? 0 : 100, away = 100 - here, th = v.thickness_em + "em";
    els.forEach((el) => { el.classList.add("mp-ul"); el.style.setProperty("--mp-tone", TONE[v.tone]); el.style.backgroundPosition = here + "% 100%"; });
    tl.fromTo(els, { backgroundSize: "0% " + th }, { backgroundSize: "100% " + th, duration: p.dur, ease: E.land, stagger: p.stag }, p.at);
    if (p.exitOn) {
      // the stripe leaves the way it came: it keeps travelling and shrinks to the far side
      P.setAt(tl, els, { backgroundPosition: away + "% 100%" }, p.exitAt);
      tl.fromTo(els, { backgroundSize: "100% " + th }, { backgroundSize: "0% " + th, duration: p.exitDur, ease: E.launch, immediateRender: false }, p.exitAt);
    }
    return p.result;
  });
})(window.MosioPrims);
(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  const TONES = ["--main", "--accent", "--text", "--text-dim", "--surface"];
  const TEE = "M70 22 L38 36 L8 74 L38 96 L52 82 L52 178 L148 178 L148 82 L162 96 L192 74 L162 36 L130 22 C124 38 112 46 100 46 C88 46 76 38 70 22 Z";
  const CURSOR = "M3 2 L3 18.5 L7.6 14.4 L10.6 21 L13.4 19.8 L10.5 13.3 L16.6 13 Z";
  // Centre of `e` in the pixel space of `wrap`, from layout offsets (transforms and fonts do not move it: the rows have fixed sizes).
  function centre(e, wrap) { let x = e.offsetWidth / 2, y = e.offsetHeight / 2; for (let n = e; n && n !== wrap; n = n.offsetParent) { x += n.offsetLeft; y += n.offsetTop; } return { x, y }; }
  // root = an empty box (.mp-com). A product card (a drawn tee that is tinted per colour) with a colour row and a size row. A cursor
  // moves to the swatch number `color_pick` and presses (the ring moves, the tee changes tone, the colour name swaps), then to the
  // size chip `size_pick` and presses (the chip fills, the size swaps). Colours are theme token names, never hex values.
  P.define("variant-picker", Object.assign({}, C, {
    product: "Kaos Polos", price: 89000, colors: [{ name: "Biru", tone: "--main" }, { name: "Oranye", tone: "--accent" }, { name: "Putih", tone: "--text" }],
    color_pick: 3, sizes: ["S", "M", "L", "XL"], size_pick: 3, color_label: "Warna", size_label: "Ukuran",
  }), (tl, target, v) => {
    const id = "variant-picker";
    P.str(id, "product", v.product, 28); P.int(id, "price", v.price, 0, 1e9); P.str(id, "color_label", v.color_label, 16); P.str(id, "size_label", v.size_label, 16);
    const cols = P.objs(id, "colors", v.colors, 2, 5), sizes = P.strings(id, "sizes", v.sizes, 2, 5, 6);
    cols.forEach((c, i) => { P.str(id, "colors[" + i + "].name", c.name, 16); P.oneOf(id, "colors[" + i + "].tone", c.tone, TONES); });
    const cp = P.int(id, "color_pick", v.color_pick, 1, cols.length) - 1, sp = P.int(id, "size_pick", v.size_pick, 1, sizes.length) - 1;
    const root = P.one(target, id), wrap = P.tagId(P.el("div", "mp-vpk", root), root, "picker"), card = P.el("div", "mp-vpk-card", wrap);
    const panel = P.el("div", "mp-vpk-panel", card), tsv = P.svg("svg", { viewBox: "0 0 200 200" }, panel), tees = cols.map((c, i) => {
      const e = P.svg("path", { d: TEE, class: "mp-vpk-tee" }, tsv); e.style.fill = "var(" + c.tone + ")"; if (i) e.style.opacity = "0"; return e;
    });
    P.svg("path", { d: "M70 22 C76 38 88 46 100 46 C112 46 124 38 130 22 C124 50 76 50 70 22 Z", class: "mp-vpk-shade" }, tsv);
    const det = P.el("div", "mp-vpk-det", card), nr = P.el("div", "mp-vpk-nr", det);
    P.el("span", "mp-vpk-name", nr, v.product); P.el("span", "mp-vpk-price", nr, P.rp(v.price));
    const row = (label, a, b) => {
      const blk = P.el("div", "mp-vpk-blk", det), lr = P.el("div", "mp-vpk-lr", blk); P.el("span", "", lr, label);
      const val = P.el("span", "mp-vpk-v", lr); return { blk, a: P.el("span", "mp-vpk-a", val, a), b: P.el("span", "mp-vpk-b", val, b) };
    };
    const rc = row(v.color_label, cols[0].name, cols[cp].name), sw = P.el("div", "mp-vpk-sw", rc.blk);
    const dots = cols.map((c) => { const d = P.el("i", "", sw); d.style.background = "var(" + c.tone + ")"; return d; }), ring = P.el("b", "mp-vpk-ring", sw);
    const rs = row(v.size_label, "Pilih", sizes[sp]), sz = P.el("div", "mp-vpk-sz", rs.blk);
    const chips = sizes.map((t) => { const c = P.el("div", "mp-vpk-chip", sz); P.el("b", "", c); P.el("span", "", c, t); return c; });
    const cur = P.el("div", "mp-vpk-cur", wrap), csv = P.svg("svg", { viewBox: "0 0 24 24" }, cur); P.svg("path", { d: CURSOR }, csv);
    const tap = P.el("div", "mp-vpk-tap", wrap);
    const W = wrap.offsetWidth, H = wrap.offsetHeight, pSw = centre(dots[cp], wrap), pChip = centre(chips[sp], wrap);
    ring.style.left = dots[0].offsetLeft + "px"; const ringDx = dots[cp].offsetLeft - dots[0].offsetLeft;
    const p = P.plan(v, 5.0, { hold: 1.2 }), s = P.sched(p), sx = W - 20, sy = H - 10;
    gsap.set(cur, { x: sx, y: sy, opacity: 0 }); gsap.set(rc.b, { opacity: 0 }); gsap.set(rs.b, { opacity: 0 });
    const press = (t, pt) => {
      tl.fromTo(cur, { scale: 1 }, { scale: 0.82, duration: s.d(0.09), ease: E.land, immediateRender: false }, s.t(t));
      tl.to(cur, { scale: 1, duration: s.d(0.18), ease: E.overshoot, immediateRender: false }, s.t(t + 0.09));
      tl.fromTo(tap, { x: pt.x, y: pt.y, scale: 0.4, opacity: 0.45 }, { x: pt.x, y: pt.y, scale: 1.3, opacity: 0, duration: s.d(0.5), ease: E.land, immediateRender: false }, s.t(t + 0.04));
    };
    tl.fromTo(card, { opacity: 0, yPercent: 8 }, { opacity: 1, yPercent: 0, duration: s.d(0.6), ease: E.land }, s.t(0.1));
    tl.fromTo(tsv, { scale: 0.85, opacity: 0 }, { scale: 1, opacity: 1, duration: s.d(0.6), ease: E.land }, s.t(0.35));
    tl.fromTo(det.children, { opacity: 0, yPercent: 20 }, { opacity: 1, yPercent: 0, duration: s.d(0.45), ease: E.land, stagger: s.d(0.1) }, s.t(0.5));
    tl.fromTo(ring, { scale: 0.6, opacity: 0 }, { scale: 1, opacity: 1, duration: s.d(0.4), ease: E.overshoot }, s.t(1.0));
    tl.to(cur, { opacity: 1, duration: s.d(0.2), immediateRender: false }, s.t(1.3));
    tl.to(cur, { x: pSw.x - 2, y: pSw.y - 2, duration: s.d(0.8), ease: E.move, immediateRender: false }, s.t(1.4));
    press(2.2, pSw);
    if (cp !== 0) {
      tl.to(ring, { x: ringDx, duration: s.d(0.3), ease: E.land, immediateRender: false }, s.t(2.26));
      tl.to(tees[cp], { opacity: 1, duration: s.d(0.5), ease: E.land, immediateRender: false }, s.t(2.26));
      tl.fromTo(tsv, { scale: 1 }, { scale: 1.05, duration: s.d(0.18), ease: E.land, immediateRender: false }, s.t(2.28));
      tl.to(tsv, { scale: 1, duration: s.d(0.3), ease: E.land, immediateRender: false }, s.t(2.46));
      tl.to(rc.a, { opacity: 0, duration: s.d(0.2), immediateRender: false }, s.t(2.26)); tl.to(rc.b, { opacity: 1, duration: s.d(0.2), immediateRender: false }, s.t(2.3));
    } else { tl.to(rc.a, { opacity: 0, duration: s.d(0.1), immediateRender: false }, s.t(2.26)); tl.to(rc.b, { opacity: 1, duration: s.d(0.1), immediateRender: false }, s.t(2.26)); }
    tl.to(cur, { x: pChip.x - 2, y: pChip.y - 2, duration: s.d(0.75), ease: E.move, immediateRender: false }, s.t(2.75));
    press(3.5, pChip);
    tl.to(chips[sp].firstChild, { opacity: 1, duration: s.d(0.2), ease: E.land, immediateRender: false }, s.t(3.56));
    tl.fromTo(chips[sp], { scale: 1 }, { scale: 1.08, duration: s.d(0.12), ease: E.land, immediateRender: false }, s.t(3.58));
    tl.to(chips[sp], { scale: 1, duration: s.d(0.3), ease: E.overshoot, immediateRender: false }, s.t(3.7));
    tl.to(rs.a, { opacity: 0, duration: s.d(0.2), immediateRender: false }, s.t(3.56)); tl.to(rs.b, { opacity: 1, duration: s.d(0.2), immediateRender: false }, s.t(3.6));
    tl.to(cur, { x: pChip.x + 40, y: pChip.y + 30, opacity: 0, duration: s.d(0.6), ease: E.launch, immediateRender: false }, s.t(4.4));
    P.exitFade(tl, p, wrap);
    return p.result;
  });
})(window.MosioPrims);
(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  const POOL = "ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
  // root = an empty box (.mp-com). The primitive builds a ticket from a main part (shop, headline, note) and a stub that
  // holds the code. The ticket slides in, the stub tears off (a small pull back, then it drops and tilts) and the code
  // scrambles through seeded characters and settles on `code`. The scramble is a function of the tween progress and `seed`:
  // the same frame is always the same text. layout: auto picks a row for a wide box and a column for a tall one.
  P.define("voucher-ticket", Object.assign({}, C, {
    shop: "Kopi Senja", headline: "DISKON 20%", note: "Min. belanja Rp50.000", code_label: "Kode voucher", code: "SENJA20", seed: 7, layout: "auto",
  }), (tl, target, v) => {
    const id = "voucher-ticket";
    P.str(id, "shop", v.shop, 40); P.str(id, "headline", v.headline, 24); P.str(id, "note", v.note, 60); P.str(id, "code_label", v.code_label, 24);
    if (typeof v.code !== "string" || !/^[A-Z0-9]{3,12}$/.test(v.code)) throw new Error("E_PRIM_VAR voucher-ticket: code must be 3 to 12 capital letters or digits");
    P.int(id, "seed", v.seed, 0, 99999); P.oneOf(id, "layout", v.layout, ["auto", "row", "column"]);
    const root = P.one(target, id);
    const col = v.layout === "column" || (v.layout === "auto" && root.offsetHeight > root.offsetWidth);
    const tk = P.tagId(P.el("div", "mp-vt" + (col ? " is-col" : ""), root), root, "ticket");
    const main = P.tagId(P.el("div", "mp-vt-main", tk), root, "main"), stub = P.tagId(P.el("div", "mp-vt-stub", tk), root, "stub");
    const shop = P.el("div", "mp-vt-shop", main, v.shop), head = P.el("div", "mp-vt-head", main, v.headline), note = P.el("div", "mp-vt-note", main, v.note);
    const lab = P.el("div", "mp-vt-label", stub, v.code_label), code = P.tagId(P.el("div", "mp-vt-code", stub, v.code), root, "code");
    const scramble = (pr) => {
      const step = Math.floor(pr * 26);
      let out = "";
      for (let i = 0; i < v.code.length; i++) out += pr >= 1 || pr > 0.18 + (0.82 * (i + 1)) / v.code.length ? v.code[i] : POOL[Math.floor(P.rng(v.seed * 7919 + i * 977 + step * 131)() * POOL.length)];
      return out;
    };
    code.textContent = scramble(0);
    const p = P.plan(v, 3.6, { hold: 1.0 }), s = P.sched(p);
    tl.fromTo(tk, col ? { yPercent: 60, opacity: 0, rotation: 3 } : { xPercent: 60, opacity: 0, rotation: 3 }, { xPercent: 0, yPercent: 0, opacity: 1, rotation: 0, duration: s.d(0.85), ease: E.land }, s.t(0.1));
    tl.fromTo(head, { scale: 1.3, opacity: 0, yPercent: 10 }, { scale: 1, opacity: 1, yPercent: 0, duration: s.d(0.55), ease: E.overshoot }, s.t(0.75));
    tl.fromTo([shop, note], { opacity: 0, yPercent: 40 }, { opacity: 1, yPercent: 0, duration: s.d(0.45), ease: E.land, stagger: s.d(0.12) }, s.t(0.85));
    const tt = 1.9, nx = col ? 0 : -6, ny = col ? -6 : 0, dx = col ? 0 : 14, dy = col ? 16 : 18;
    stub.style.transformOrigin = "0% 0%";
    tl.fromTo(stub, { x: 0, y: 0, rotation: 0 }, { x: nx, y: ny, duration: s.d(0.14), ease: E.land, immediateRender: false }, s.t(tt - 0.14));
    tl.to(stub, { x: dx, y: dy, rotation: col ? -3 : 6, duration: s.d(0.5), ease: E.overshoot }, s.t(tt));
    gsap.set([lab, code], { opacity: 0 });
    P.setAt(tl, [lab, code], { opacity: 1 }, s.t(tt + 0.15));
    const st = { p: 0 };
    tl.fromTo(st, { p: 0 }, { p: 1, duration: s.d(0.85), ease: E.move, immediateRender: false, onUpdate: () => { code.textContent = scramble(st.p); } }, s.t(tt + 0.15));
    tl.fromTo(code, { scale: 1 }, { scale: 1.06, duration: s.d(0.12), ease: E.land, immediateRender: false }, s.t(tt + 1.0));
    tl.to(code, { scale: 1, duration: s.d(0.25), ease: E.land }, s.t(tt + 1.12));
    P.exitFade(tl, p, tk);
    return p.result;
  });
})(window.MosioPrims);
(function (P) {
  "use strict";
  const T = { at: 0, duration: null, motion: null };
  const E = P.EASE;
  let count = 0;
  const NS = "http://www.w3.org/2000/svg";
  // `dir` is where the content travels: left = the outgoing layer leaves to the left and the next one arrives from the right.
  const DIR = { left: ["xPercent", -1], right: ["xPercent", 1], up: ["yPercent", -1], down: ["yPercent", 1] };
  // Both layers slide together (one ease, joined edges) while a blur along the direction of travel builds to a peak in the
  // middle and clears as the next layer lands. The blur is an SVG filter, so it smears along one axis only.
  P.define("whip-pan", Object.assign({}, T, { from: null, to: null, mode: "between", dir: "left", blur_px: 40 }), (tl, target, v) => {
    P.oneOf("whip-pan", "dir", v.dir, Object.keys(DIR));
    const [A, B] = P.layers(v, "whip-pan");
    const p = P.plan(v, 0.6, { noExit: true, hold: 0 });
    const [prop, sg] = DIR[v.dir], horiz = prop === "xPercent";
    const live = [A, B].filter(Boolean);
    const id = "mp-whip-" + (++count);
    const svg = document.createElementNS(NS, "svg");
    svg.setAttribute("width", "0"); svg.setAttribute("height", "0"); svg.setAttribute("aria-hidden", "true");
    svg.style.position = "absolute";
    const flt = document.createElementNS(NS, "filter");
    flt.setAttribute("id", id); flt.setAttribute("x", "-25%"); flt.setAttribute("y", "-25%"); flt.setAttribute("width", "150%"); flt.setAttribute("height", "150%");
    flt.setAttribute("color-interpolation-filters", "sRGB");
    const blur = document.createElementNS(NS, "feGaussianBlur");
    const dev = (x) => (horiz ? x + " 0" : "0 " + x);
    blur.setAttribute("stdDeviation", dev(0.01));
    flt.appendChild(blur); svg.appendChild(flt); document.body.appendChild(svg);
    if (A) A.style.zIndex = 2;
    if (B) B.style.zIndex = 1;
    if (A) tl.fromTo(A, { [prop]: 0 }, { [prop]: sg * 100, duration: p.dur, ease: E.move }, p.at);
    if (B) tl.fromTo(B, { [prop]: -sg * 100 }, { [prop]: 0, duration: p.dur, ease: E.move }, p.at);
    const half = Math.max(P.frames(1), P.q(p.dur / 2)), rest = Math.max(P.frames(1), P.q(p.dur - half));
    P.setAt(tl, live, { filter: "url(#" + id + ")" }, p.at);
    tl.fromTo(blur, { attr: { stdDeviation: dev(0.01) } }, { attr: { stdDeviation: dev(v.blur_px) }, duration: half, ease: E.launch }, p.at);
    tl.fromTo(blur, { attr: { stdDeviation: dev(v.blur_px) } }, { attr: { stdDeviation: dev(0.01) }, duration: rest, ease: E.land, immediateRender: false }, P.q(p.at + half));
    P.setAt(tl, live, { filter: "none" }, P.q(p.at + half + rest));
    return Object.assign({}, p.result, { end: P.q(p.at + half + rest), entrance_end: P.q(p.at + half + rest) });
  });
})(window.MosioPrims);
(function (P) {
  "use strict";
  const E = P.EASE;
  // A keyword in a sentence is replaced by the next one, in turn. Markup: <span data-mp="word"> children (two or more)
  // inside the target; they share one cell, so the slot is as wide as the widest word. The first word is visible at `at`.
  // `duration` is split evenly over the words; `hold_each` is the time a word stays when no duration is given.
  P.define("word-swap", { at: 0, duration: null, motion: null, hold_each: 1.2, direction: "up", distance_pct: 30 }, (tl, target, v) => {
    P.oneOf("word-swap", "direction", v.direction, ["up", "down"]);
    const slot = P.one(target, "word-swap");
    const words = Array.from(slot.querySelectorAll('[data-mp="word"]'));
    if (words.length < 2) throw new Error('E_PRIM_PART word-swap needs two or more [data-mp="word"] elements inside the target');
    slot.classList.add("mp-slot");
    const n = words.length, at = P.q(v.at || 0);
    const nat = v.motion != null ? v.motion : 0.45;
    const interval = v.duration != null ? v.duration / n : v.hold_each + nat;
    const m = Math.max(P.frames(1), P.q(Math.min(nat, interval * 0.5)));
    const sign = v.direction === "up" ? 1 : -1, d = v.distance_pct;
    for (let i = 1; i < n; i++) {
      const done = P.q(at + i * interval), start = P.q(done - m);
      const a = words[i - 1], b = words[i];
      tl.fromTo(b, { opacity: 0, yPercent: sign * d }, { opacity: 1, yPercent: 0, duration: done - start, ease: E.land }, start);
      tl.fromTo(a, { opacity: 1, yPercent: 0 }, { opacity: 0, yPercent: -sign * d, duration: done - start, ease: E.launch, immediateRender: false }, start);
    }
    const end = P.q(at + n * interval);
    return { at, end, entrance_end: at, exit_at: null, hold_s: P.q(Math.max(0, end - at - (n - 1) * m)) };
  });
})(window.MosioPrims);
(function (P) {
  "use strict";
  const T = { at: 0, duration: null, motion: null };
  const E = P.EASE;
  // `from` zooms toward the viewer and fades (launch), `to` arrives from slightly small (land).
  P.define("zoom-through", Object.assign({}, T, { from: null, to: null, mode: "between", zoom: 2.2 }), (tl, target, v) => {
    const p = P.plan(v, 0.8, { noExit: true, hold: 0 });
    const A = v.from ? P.one(v.from, "zoom-through from") : null, B = v.to ? P.one(v.to, "zoom-through to") : null;
    if (v.mode !== "in" && !A) throw new Error("E_PRIM_VAR zoom-through: mode " + v.mode + " needs 'from'");
    if (v.mode !== "out" && !B) throw new Error("E_PRIM_VAR zoom-through: mode " + v.mode + " needs 'to'");
    const half = P.q(p.dur * 0.6), late = P.q(p.dur * 0.4);
    if (A && v.mode !== "in") { A.style.zIndex = 2; tl.fromTo(A, { scale: 1, opacity: 1 }, { scale: v.zoom, opacity: 0, duration: half, ease: E.launch }, p.at); }
    if (B && v.mode !== "out") { B.style.zIndex = 1; tl.fromTo(B, { scale: 0.6, opacity: 0 }, { scale: 1, opacity: 1, duration: P.q(p.dur - late), ease: E.land }, v.mode === "in" ? p.at : P.q(p.at + late)); }
    return p.result;
  });
})(window.MosioPrims);
(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  // target = the layer to move (usually the scene's content layer, full frame). The layer scales and pans so the `on`
  // element fills `fill` of the frame (its larger side, measured against the frame's matching side) with its centre at the
  // frame centre, holds, then returns to the full view (`exit`, on by default). With `clamp` the layer never pulls away
  // from a frame edge, so no empty background shows; the element is then as close to centre as the edges allow. Aiming
  // follows cursor-click `press`: the element's box is measured at `at`, once the fonts have loaded (P.afterFonts).
  // The zoom starts from the layer's identity transform (x 0, y 0, scale 1), so it replaces an earlier transform on the
  // layer (put a ken-burns on an inner element instead); a `fill` small enough to need a scale below 1 zooms out, and
  // clamp then does not apply.
  P.define("zoom-to", Object.assign({}, C, { exit: true, on: null, fill: 0.6, max_scale: 4, clamp: true }), (tl, target, v) => {
    const id = "zoom-to";
    if (!v.on) throw new Error("E_PRIM_VAR zoom-to: give 'on' (a selector for the element to zoom to)");
    P.num(id, "fill", v.fill, 0.1, 1); P.num(id, "max_scale", v.max_scale, 1, 8);
    if (typeof v.clamp !== "boolean") throw new Error("E_PRIM_VAR zoom-to: clamp must be true or false");
    const root = P.one(target, id), el = P.one(v.on, "zoom-to on");
    if (!root.contains(el)) throw new Error("E_PRIM_VAR zoom-to: 'on' must be inside the zoomed layer");
    const p = P.plan(v, 0.9, { hold: 1.2 });
    const res = Object.assign({}, p.result, { scale: null, offset_px: null });   // filled in once the element is measured
    P.afterFonts(() => {
      const W = root.offsetWidth, H = root.offsetHeight, b = P.boxAt(tl, el, root, p.at);
      if (!(b.w > 0 && b.h > 0)) throw new Error("E_PRIM_TARGET zoom-to: the 'on' element has no size at " + p.at + " s");
      const s = Math.min(v.max_scale, v.fill * Math.min(W / b.w, H / b.h));
      let x = W / 2 - s * (b.x + b.w / 2), y = H / 2 - s * (b.y + b.h / 2);
      if (v.clamp && s >= 1) { x = Math.min(0, Math.max(W - s * W, x)); y = Math.min(0, Math.max(H - s * H, y)); }
      const r3 = (n) => Math.round(n * 1000) / 1000;
      gsap.set(root, { transformOrigin: "0 0" });
      tl.fromTo(root, { x: 0, y: 0, scale: 1 }, { x: r3(x), y: r3(y), scale: r3(s), duration: p.entrance, ease: E.move }, p.at);
      if (p.exitOn) tl.fromTo(root, { x: r3(x), y: r3(y), scale: r3(s) }, { x: 0, y: 0, scale: 1, duration: p.exitDur, ease: E.move, immediateRender: false }, p.exitAt);
      res.scale = r3(s); res.offset_px = [r3(x), r3(y)];
    });
    return res;
  });
})(window.MosioPrims);
