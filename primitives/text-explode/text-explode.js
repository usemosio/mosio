(function (P) {
  "use strict";
  // Converted from a permissively licensed catalogue item (see primitive.json "source"). The item runs unchanged in a stage
  // whose short side is 1080 px, scaled to the target; its own timeline is nested into yours and time-scaled when the slot is
  // shorter than the item (a longer slot holds the last frame). Colours are theme tokens, fonts are the theme font.
  const ROOT = "mp-c-text-explode";
  const NATURAL = 3;
  const MARKUP = "<div id=\"tbe-clip\" class=\"tbe-stage clip\" data-start=\"0\" data-duration=\"3\" data-track-index=\"0\"> <div id=\"tbe-g\" class=\"tbe-g\"><div id=\"tbe-ring\" class=\"tbe-ring\"></div></div> </div>";
  const ATTRS = {"data-composition-id":"text-explode","data-duration":"3","data-fps":"30"};
  const ROOT_ID = "root";
  function item(document, window, CustomEase) {
    
              (function () {
                "use strict";
    
                var root = document.getElementById("root");
                var vars =
                  window.__mpHost && window.__mpHost.getVariables
                    ? window.__mpHost.getVariables()
                    : {};
                function el(id) { return document.getElementById(id); }
                function num(value, fallback, min, max) {
                  var n = Number(value);
                  return value !== "" && value !== null && value !== undefined && Number.isFinite(n) ? Math.min(max, Math.max(min, n)) : fallback;
                }
                function str(value, fallback) {
                  return typeof value === "string" && value.trim() ? value : fallback;
                }
                function txt(value, fallback) {
                  return typeof value === "string" ? value : fallback;
                }
                function bool(value, fallback) {
                  return typeof value === "boolean" ? value : value === "true" ? true : value === "false" ? false : fallback;
                }
                function list(value, fallback, max) {
                  var a = (typeof value === "string" ? value : "").split(",").map(function (s) { return s.trim(); }).filter(Boolean);
                  if (!a.length) a = fallback.slice();
                  return a.slice(0, max || 12);
                }
                function bezier(x1, y1, x2, y2) {
                  return function (x) {
                    if (x <= 0) return 0;
                    if (x >= 1) return 1;
                    var lo = 0, hi = 1, t = x;
                    for (var i = 0; i < 32; i++) {
                      var u = 1 - t;
                      var cx = 3 * u * u * t * x1 + 3 * u * t * t * x2 + t * t * t;
                      if (cx < x) lo = t; else hi = t;
                      t = (lo + hi) / 2;
                    }
                    var v = 1 - t;
                    return 3 * v * v * t * y1 + 3 * v * t * t * y2 + t * t * t;
                  };
                }
                var E = {
                  out: bezier(0.16, 1, 0.3, 1), "in": bezier(0.7, 0, 0.84, 0), inOut: bezier(0.87, 0, 0.13, 1),
                  overshoot: bezier(0.34, 1.56, 0.64, 1), smooth: bezier(0.4, 0, 0.2, 1),
                  quadIn: function (x) { return x * x; },
                  quadOut: function (x) { return 1 - (1 - x) * (1 - x); },
                  cubicOut: function (x) { return 1 - Math.pow(1 - x, 3); },
                  cubicInOut: function (x) { return x < 0.5 ? 4 * x * x * x : 1 - Math.pow(-2 * x + 2, 3) / 2; }
                };
                function clamp01(p) { return Math.min(1, Math.max(0, p)); }
                // source interpolate with clamped ends, one input range and one output range.
                function ip(x, a, b, from, to, ease) {
                  var p = b === a ? (x >= b ? 1 : 0) : clamp01((x - a) / (b - a));
                  return from + (to - from) * (ease ? ease(p) : p);
                }
                // Damped spring from 0 towards 1 (mass, stiffness, damping), frame at 30 fps, in closed form.
                function spring(frame, cfg) {
                  if (frame <= 0) return 0;
                  var t = frame / 30, m = cfg.mass || 1, k = cfg.stiffness === undefined ? 100 : cfg.stiffness, c = cfg.damping === undefined ? 10 : cfg.damping;
                  var w0 = Math.sqrt(k / m), z = c / (2 * Math.sqrt(k * m));
                  if (Math.abs(z - 1) < 1e-6) return 1 - Math.exp(-w0 * t) * (1 + w0 * t);
                  if (z < 1) {
                    var wd = w0 * Math.sqrt(1 - z * z);
                    return 1 - Math.exp(-z * w0 * t) * (Math.cos(wd * t) + (z * w0 / wd) * Math.sin(wd * t));
                  }
                  var q = w0 * Math.sqrt(z * z - 1), r1 = -z * w0 + q, r2 = -z * w0 - q;
                  return 1 - (r2 * Math.exp(r1 * t) - r1 * Math.exp(r2 * t)) / (r2 - r1);
                }
                // Seeded generator (mulberry32).
                function rng(seed) {
                  var a = seed >>> 0;
                  return function () {
                    a = (a + 0x6d2b79f5) >>> 0;
                    var t = a;
                    t = Math.imul(t ^ (t >>> 15), t | 1);
                    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
                    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
                  };
                }
                function onFonts(fn) {
                  if (document.fonts && document.fonts.ready) document.fonts.ready.then(fn, function () {});
                }
                // Sets the group's font size, then shrinks it so the group (or its probe) fits the frame.
                function fitG(g, size, probe, wf, hf, wmul) {
                  g.style.fontSize = size + "px";
                  var p = probe || g;
                  var w = Math.max(1, p.offsetWidth * (wmul || 1)), h = Math.max(1, p.offsetHeight);
                  var k = Math.min(1, root.clientWidth * (wf || 0.9) / w, root.clientHeight * (hf || 0.9) / h);
                  if (k < 1) { size = Math.max(6, size * k); g.style.fontSize = size + "px"; }
                  return size;
                }
                function fillSizer(sizer, words) {
                  sizer.textContent = "";
                  words.forEach(function (w) {
                    var s = document.createElement("span");
                    s.textContent = w;
                    sizer.appendChild(s);
                  });
                }
                function setText(node, value) {
                  if (node.__t !== value) { node.__t = value; node.textContent = value; }
                }
                var speed = num(vars.speed, 1, 0.25, 4);
                var TOTAL = parseFloat(root.dataset.duration || "3");
                var clock = { frame: 0 };
                function start(draw) {
                  var tl = gsap.timeline({ paused: true });
                  tl.to(clock, { frame: Math.round(TOTAL * 30), duration: TOTAL, ease: "none", onUpdate: function () { draw(Math.round(clock.frame * speed * 1000) / 1000); } }, 0);
                  draw(0);
                  tl.seek(0);
                  window.__timelines = window.__timelines || {};
                  window.__timelines["text-explode"] = tl;
                }
    
                root.style.background = str(vars.background, "var(--text)");
                
                var text = str(vars.text, "BOOM");
                var g = el("tbe-g"), ring = el("tbe-ring");
                root.style.setProperty("--c", str(vars.color, "var(--bg)"));
                root.style.setProperty("--ac", str(vars.accent, "var(--main)"));
                var chars = Array.from(text).map(function (c) {
                  var s = document.createElement("span");
                  s.className = "tbe-ch";
                  s.textContent = c;
                  g.insertBefore(s, ring);
                  return s;
                });
                var base = num(vars.font_size, 120, 30, 400);
                function fit() { fitG(g, base, null, 0.7, 0.6); }
                fit();
                onFonts(fit);
    
                // source-scenes: gather for 25 frames, explode at frame 30 (letters travel up to 300 px on
                // a damped spring at their own angle, spin 5 degrees a frame, scale 1.5 to 0.8, fade from 50 to 80),
                // ring up to 800 px. Here each letter starts from its own place in the word.
                function draw(f) {
                  var U = 120, X = 30;
                  var gather = ip(f, 0, 25, 0, 1, E.out);
                  var exploding = f >= X;
                  var dist = exploding ? spring(f - X, { damping: 20, stiffness: 100 }) * 300 : 0;
                  chars.forEach(function (s, i) {
                    var a = (i / chars.length) * Math.PI * 2;
                    var x = exploding ? Math.cos(a) * dist : 0, y = exploding ? Math.sin(a) * dist : 0;
                    var rot = exploding ? (f - X) * (i % 2 === 0 ? 5 : -5) : 0;
                    var sc = exploding ? ip(f, X, X + 40, 1.5, 0.8) : gather;
                    s.style.transform = "translate(" + (x / U) + "em, " + (y / U) + "em) rotate(" + rot + "deg) scale(" + sc + ")";
                    s.style.opacity = exploding ? ip(f, X + 20, X + 50, 1, 0) : gather;
                  });
                  if (exploding) {
                    var rs = spring(f - X, { damping: 30, stiffness: 80 }) * 800 / U;
                    ring.style.width = ring.style.height = rs + "em";
                    ring.style.opacity = ip(f, X, X + 30, 0.6, 0);
                  } else {
                    ring.style.opacity = 0;
                  }
                }
                start(draw);
    
              })();
            
  }

  // GSAP's CustomEase is not shipped with the engine: a small equivalent for cubic-bezier path data ("x1,y1,x2,y2" or "M0,0 C ... 1,1")
  const CustomEase = {
    create(name, data) {
      const src = String(data);
      if (/[A-BD-LN-Za-bd-ln-z]/.test(src.replace(/e[-+]?\d/gi, ""))) throw new Error("E_PRIM_ITEM text-explode: custom ease path uses commands other than M and C");
      const n = (src.match(/-?\d*\.?\d+/g) || []).map(Number);
      const pts = n.length === 4 && !/[MC]/i.test(src) ? [0, 0, n[0], n[1], n[2], n[3], 1, 1] : n;
      const segs = [];
      for (let i = 2; i + 5 < pts.length; i += 6) segs.push([pts[i - 2], pts[i - 1], pts[i], pts[i + 1], pts[i + 2], pts[i + 3], pts[i + 4], pts[i + 5]]);
      if (!segs.length) throw new Error("E_PRIM_ITEM text-explode: custom ease has no curve");
      const bz = (a, b, c, d, t) => { const u = 1 - t; return u * u * u * a + 3 * u * u * t * b + 3 * u * t * t * c + t * t * t * d; };
      const fn = (p) => {
        if (p <= 0) return 0;
        if (p >= 1) return 1;
        let s = segs[segs.length - 1];
        for (const g of segs) if (p <= g[6]) { s = g; break; }
        let lo = 0, hi = 1;
        for (let k = 0; k < 32; k++) { const mid = (lo + hi) / 2; if (bz(s[0], s[2], s[4], s[6], mid) < p) lo = mid; else hi = mid; }
        return bz(s[1], s[3], s[5], s[7], (lo + hi) / 2);
      };
      if (name) gsap.registerEase(name, fn);
      return fn;
    },
  };
  function scoped(stage, real) {
    const find = (sel) => stage.querySelector(sel);
    return {
      getElementById: (x) => (x === ROOT_ID ? stage : stage.querySelector("#" + x.replace(/([^\w-])/g, "\\$1"))),
      querySelector: (s) => (stage.matches(s) ? stage : find(s)),
      querySelectorAll: (s) => (stage.matches(s) ? [stage].concat(Array.from(stage.querySelectorAll(s))) : stage.querySelectorAll(s)),
      createElement: (t) => real.createElement(t), createElementNS: (n, t) => real.createElementNS(n, t), createTextNode: (t) => real.createTextNode(t),
      createDocumentFragment: () => real.createDocumentFragment(), createTreeWalker: (...a) => real.createTreeWalker(...a), createRange: () => real.createRange(), createComment: (t) => real.createComment(t),
      body: stage, documentElement: stage, fonts: real.fonts, head: stage,
    };
  }
  P.define("text-explode", {"at":0,"duration":null,"motion":null,"exit":false,"font_size":120,"color":"var(--bg)","accent":"var(--main)","background":"var(--text)","speed":1,"text":"BOOM"}, (tl, target, v) => {
    const root = P.one(target, "text-explode");
    if (v.font_size != null) P.num("text-explode", "font_size", v.font_size, 30, 400);
    if (v.speed != null) P.num("text-explode", "speed", v.speed, 0.25, 4);
    const p = P.plan(v, NATURAL, { hold: 0 });
    if (root.dataset.mpCat) throw new Error("E_PRIM_TARGET text-explode: the target is already mounted");
    root.dataset.mpCat = "text-explode";
    root.classList.add(ROOT);
    const W = root.offsetWidth || P.tokenPx(root, "w") || 1920, H = root.offsetHeight || P.tokenPx(root, "h") || 1080;
    const s = Math.min(W, H) / 1080, doc = root.ownerDocument;
    const wrap = P.el("div", "mp-cw", root);
    wrap.style.width = W / s + "px"; wrap.style.height = H / s + "px"; wrap.style.transform = "scale(" + s + ")";
    const stage = P.el("div", "mp-cr", wrap);
    stage.id = ROOT_ID;
    for (const k of Object.keys(ATTRS)) stage.setAttribute(k, ATTRS[k]);
    stage.innerHTML = MARKUP;
    const vars = { "font_size": v.font_size, "color": v.color, "accent": v.accent, "background": v.background, "speed": v.speed, "text": v.text };
    const timelines = {};
    const own = { __timelines: timelines, __mpHost: { getVariables: () => vars } };
    const fake = new Proxy(window, {
      get: (t, k) => { if (k in own) return own[k]; const x = window[k]; return typeof x === "function" && !/^[A-Z]/.test(String(k)) ? x.bind(window) : x; },
      set: (t, k, x) => { own[k] = x; if (k === "__timelines") Object.assign(timelines, x); return true; },
      has: (t, k) => k in own || k in window,
    });
    P.afterFonts(() => {
      try { item(scoped(stage, doc), fake, CustomEase); } catch (e) { throw new Error("E_PRIM_ITEM text-explode: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
      try {
      const kids = Object.keys(timelines).map((n) => timelines[n]);
      if (!kids.length) throw new Error("E_PRIM_PART text-explode: the item registered no timeline");
      for (const kid of kids) {
        kid.paused(false);
        const dur = kid.duration();
        if (p.k < 1 && dur > 0) kid.timeScale(dur / Math.max(P.frames(1), P.q(dur * p.k)));
        tl.add(kid, p.at);
      }
      } catch (e) { throw new Error("E_PRIM_MOUNT text-explode: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
    });
    P.exitFade(tl, p, [root]);
    return p.result;
  });
})(window.MosioPrims);
