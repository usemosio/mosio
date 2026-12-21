/* mosio-prims bundle: bar-chart-reveal, blur-in, blur-swap, clip-reveal, count-up, cta-lockup, cursor-click, dip-to-color, fade, iris, ken-burns, lower-third, per-word-rise, pop, rise, slide, split-reveal, stat-counter, title-card, zoom-through */
/* Mosio motion primitives: core. Loaded before any primitive. Needs GSAP (/_lib/gsap@3.15.1/gsap.min.js) in the page.
   Every primitive is MosioPrims.<name>(tl, target, vars) and adds tweens to YOUR paused timeline; you register it with
   __mosio.timeline(tl). All times are seconds on that timeline, snapped to whole frames. No randomness, no repeat, no
   wall clock: the same call always builds the same timeline. */
(function (g) {
  "use strict";

  // Numeric motion rules (see skills/mosio-engine/references/motion-rules.md)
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

  const api = { define, meta, EASE, RULES, readTime, fps, q, all, one, part, split, plan, countWords, countTween, fmtNumber, COMMON_DEFAULTS, frames, registry };
  g.MosioPrims = api;
})(typeof window !== "undefined" ? window : globalThis);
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
    tl.fromTo(fills, { scaleY: 0.001 }, { scaleY: 1, duration: p.dur, ease: E.land, stagger: p.stag }, p.at);
    tl.fromTo(vals, { opacity: 0, yPercent: 30 }, { opacity: 1, yPercent: 0, duration: Math.max(P.frames(1), P.q(0.4 * p.k)), ease: E.land, stagger: p.stag }, P.q(p.at + p.dur * 0.6));
    if (p.exitOn) tl.fromTo(root, { opacity: 1 }, { opacity: 0, duration: p.exitDur, ease: E.launch, immediateRender: false }, p.exitAt);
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
  // root = a full-frame layer holding [data-mp=cursor] and optional [data-mp=ripple]. Positions are percent of the
  // layer (x, y), so nothing depends on layout timing. `press` = selector of the element that gets pressed at the click.
  P.define("cursor-click", Object.assign({}, C, { from: [15, 85], to: [60, 55], press: null, travel_s: 0.9 }), (tl, target, v) => {
    const root = P.one(target, "cursor-click");
    const cur = P.part(root, "cursor", true), rip = P.part(root, "ripple");
    const p = P.plan(v, v.travel_s + 0.45, { hold: 0.8 });
    const k = p.k, f = (x) => Math.max(P.frames(1), P.q(x * k));
    const pos = (xy) => ({ left: xy[0] + "%", top: xy[1] + "%" });
    gsap.set(cur, Object.assign({ transformOrigin: "0 0" }, pos(v.from)));
    tl.fromTo(cur, { opacity: 0 }, { opacity: 1, duration: f(0.25), ease: E.land }, p.at);
    const tm = P.q(p.at + 0.15 * k);
    tl.fromTo(cur, pos(v.from), Object.assign({ duration: f(v.travel_s), ease: E.move, immediateRender: false }, pos(v.to)), tm);
    const tc = P.q(tm + f(v.travel_s));
    tl.fromTo(cur, { scale: 1 }, { scale: 0.85, duration: P.frames(3), ease: E.launch, immediateRender: false, yoyo: true, repeat: 1 }, tc);
    if (rip) {
      rip.style.left = v.to[0] + "%"; rip.style.top = v.to[1] + "%";
      tl.fromTo(rip, { opacity: 0.8, scale: 0.2 }, { opacity: 0, scale: 1.8, duration: f(0.5), ease: E.land }, tc);
    }
    if (v.press) tl.fromTo(P.all(v.press), { scale: 1 }, { scale: 0.95, duration: P.frames(3), ease: E.launch, immediateRender: false, yoyo: true, repeat: 1 }, tc);
    if (p.exitOn) tl.fromTo(cur, { opacity: 1 }, { opacity: 0, duration: p.exitDur, ease: E.launch, immediateRender: false }, p.exitAt);
    return p.result;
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
  // root holds [data-mp=bar], [data-mp=name], optional [data-mp=role]. The bar grows, then name and role slide in.
  P.define("lower-third", Object.assign({}, C, { stagger: 0.1 }), (tl, target, v) => {
    const root = P.one(target, "lower-third");
    const bar = P.part(root, "bar"), name = P.part(root, "name", true), role = P.part(root, "role");
    const texts = [name, role].filter(Boolean);
    const p = P.plan(v, 0.6, { n: texts.length, stagger: v.stagger, hold: P.readTime(P.countWords(texts)) + 1 });
    const d = Math.max(P.frames(1), P.q(0.4 * p.k));
    if (bar) tl.fromTo(bar, { scaleY: 0.001 }, { scaleY: 1, duration: d, ease: E.land }, p.at);
    tl.fromTo(texts, { opacity: 0, xPercent: -12 }, { opacity: 1, xPercent: 0, duration: p.dur, ease: E.land, stagger: p.stag }, P.q(p.at + P.frames(3)));
    if (p.exitOn) tl.fromTo(root, { opacity: 1, xPercent: 0 }, { opacity: 0, xPercent: -6, duration: p.exitDur, ease: E.launch, immediateRender: false }, p.exitAt);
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
    if (rule) tl.fromTo(rule, { scaleX: 0.001 }, { scaleX: 1, duration: f(0.6), ease: E.land }, P.q(p.at + 0.2 * k));
    if (label) tl.fromTo(label, { opacity: 0, yPercent: 40 }, { opacity: 1, yPercent: 0, duration: f(0.5), ease: E.land }, P.q(p.at + 1.1 * k));
    if (p.exitOn) tl.fromTo(root, { opacity: 1 }, { opacity: 0, duration: p.exitDur, ease: E.launch, immediateRender: false }, p.exitAt);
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
    if (rule) tl.fromTo(rule, { scaleX: 0.001 }, { scaleX: 1, duration: Math.max(P.frames(1), P.q(0.5 * s)), ease: E.land }, p.at);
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
