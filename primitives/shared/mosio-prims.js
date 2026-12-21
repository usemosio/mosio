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
