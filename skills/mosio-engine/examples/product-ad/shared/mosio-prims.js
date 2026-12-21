/* mosio-prims bundle: count-up, cta-lockup, cursor-click, dip-to-color, per-word-rise, pop, rise, split-reveal */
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
    if (typeof t === "string") return Array.from((root || document).querySelectorAll(t));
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

  const api = { define, meta, EASE, RULES, readTime, fps, q, all, one, part, split, plan, countWords, countTween, tick, setAt, oneOf, layers, openMasks, fmtNumber, COMMON_DEFAULTS, frames, registry };
  g.MosioPrims = api;
})(typeof window !== "undefined" ? window : globalThis);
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
  // The click point is the centre of the `press` element (or press_at, a [fx, fy] fraction of its box), measured when the primitive is
  // called, at the moment of the click: transforms, percentages and grid on the button are all included. Without `press`, `to` ([x, y],
  // percent of the layer) is the click point. The cursor's tip (`hotspot`, a fraction of the cursor box) lands on that point, and the
  // ripple is centred on it.
  P.define("cursor-click", Object.assign({}, C, { from: [15, 85], to: null, press: null, press_at: [0.5, 0.5], hotspot: [0.125, 0.083], travel_s: 0.9 }), (tl, target, v) => {
    const root = P.one(target, "cursor-click");
    const cur = P.part(root, "cursor", true), rip = P.part(root, "ripple");
    const p = P.plan(v, v.travel_s + 0.45, { hold: 0.8 });
    const k = p.k, f = (x) => Math.max(P.frames(1), P.q(x * k));
    const tm = P.q(p.at + 0.15 * k), tc = P.q(tm + f(v.travel_s));
    const W = root.offsetWidth, H = root.offsetHeight;
    let pt;
    if (v.press) {
      const el = P.one(v.press, "cursor-click press");
      // look at the page as it is at the click: play the timeline built so far to that moment, measure, and go back
      const t0 = tl.time();
      tl.seek(tc, true);
      const r = el.getBoundingClientRect(), lr = root.getBoundingClientRect();
      tl.seek(t0, true);
      const sx = lr.width / (W || lr.width), sy = lr.height / (H || lr.height);
      pt = [(r.left - lr.left + r.width * v.press_at[0]) / sx, (r.top - lr.top + r.height * v.press_at[1]) / sy];
    } else if (v.to) pt = [(v.to[0] / 100) * W, (v.to[1] / 100) * H];
    else throw new Error("E_PRIM_VAR cursor-click: give 'press' (a selector) or 'to' ([x, y] percent)");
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
    if (v.press) tl.fromTo(P.all(v.press), { scale: 1 }, { scale: 0.95, duration: P.frames(3), ease: E.launch, immediateRender: false, yoyo: true, repeat: 1 }, tc);
    if (p.exitOn) tl.fromTo(cur, { opacity: 1 }, { opacity: 0, duration: p.exitDur, ease: E.launch, immediateRender: false }, p.exitAt);
    return Object.assign({}, p.result, { point_px: pt.map((x) => Math.round(x * 10) / 10) });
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
