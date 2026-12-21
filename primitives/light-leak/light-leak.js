(function (P) {
  "use strict";
  // Converted from a permissively licensed catalogue item (see primitive.json "source"). The item runs unchanged in a stage
  // whose short side is 1080 px, scaled to the target; its own timeline is nested into yours and time-scaled when the slot is
  // shorter than the item (a longer slot holds the last frame). Colours are theme tokens, fonts are the theme font.
  const ROOT = "mp-c-light-leak";
  const NATURAL = 0.6667;
  const MARKUP = "<div id=\"ll-clip\" class=\"ll-stage clip\" data-start=\"0\" data-duration=\"0.6667\" data-track-index=\"0\"> <div id=\"ll-scene\" class=\"ll-scene\"> <div id=\"ll-a\" class=\"ll-panel ll-pa\"><div class=\"ll-in\"><span>Scene A</span><i class=\"ll-bar\"></i></div></div> <div id=\"ll-b\" class=\"ll-panel ll-pb\"><div class=\"ll-in\"><span>Scene B</span><i class=\"ll-bar\"></i></div></div> </div> <div id=\"ll-flares\"></div> <div id=\"ll-flash\" class=\"ll-flash\"></div> </div>";
  const ATTRS = {"data-composition-id":"light-leak","data-duration":"0.6667","data-fps":"30"};
  const ROOT_ID = "root";
  function item(document, window, CustomEase) {
    
              (function () {
                "use strict";
                var root = document.getElementById("root");
                var vars =
                  window.__mpHost && window.__mpHost.getVariables
                    ? window.__mpHost.getVariables()
                    : {};
    
                function num(value, fallback, min, max) {
                  var n = Number(value);
                  return value !== "" && value !== null && Number.isFinite(n) ? Math.min(max, Math.max(min, n)) : fallback;
                }
                function str(value, fallback) {
                  return typeof value === "string" && value.trim() ? value : fallback;
                }
                function pick(value, list, fallback) {
                  return list.indexOf(String(value)) >= 0 ? String(value) : fallback;
                }
                function bool(value, fallback) {
                  return typeof value === "boolean" ? value : value === "true" ? true : value === "false" ? false : fallback;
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
                function clamp01(p) { return Math.min(1, Math.max(0, p)); }
                function ip(x, a, b, from, to, ease) {
                  var p = b === a ? (x >= b ? 1 : 0) : clamp01((x - a) / (b - a));
                  return from + (to - from) * (ease ? ease(p) : p);
                }
                // Damped spring from 0 to 1, rest at 0 velocity (mass, stiffness, damping), at `frame` of 30 fps.
                function spring(frame, cfg) {
                  if (frame <= 0) return 0;
                  var t = frame / 30, m = cfg.mass, k = cfg.stiffness, c = cfg.damping;
                  var w0 = Math.sqrt(k / m), z = c / (2 * Math.sqrt(k * m));
                  if (z < 1) {
                    var wd = w0 * Math.sqrt(1 - z * z);
                    return 1 - Math.exp(-z * w0 * t) * (Math.cos(wd * t) + (z * w0 / wd) * Math.sin(wd * t));
                  }
                  return 1 - Math.exp(-w0 * t) * (1 + w0 * t);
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
                var TOTAL = 0.6667;
                var FRAMES = Math.round(TOTAL * 30);
                var clock = { frame: 0 };
                function frameNow() { return Math.round(clock.frame * 1000) / 1000; }
                function start(draw) {
                  var tl = gsap.timeline({ paused: true });
                  tl.to(clock, { frame: FRAMES, duration: TOTAL, ease: "none", onUpdate: function () { draw(frameNow()); } }, 0);
                  draw(0);
                  tl.seek(0);
                  window.__timelines = window.__timelines || {};
                  window.__timelines["light-leak"] = tl;
                }
                function onFonts(fn) {
                  if (document.fonts && document.fonts.ready) document.fonts.ready.then(fn, function () {});
                }
                function fit(el, size, frac, hfrac) {
                  el.style.fontSize = size + "px";
                  var maxW = Math.max(1, root.clientWidth * frac);
                  var maxH = Math.max(1, root.clientHeight * (hfrac || 0.9));
                  var k = Math.min(1, maxW / Math.max(1, el.scrollWidth), maxH / Math.max(1, el.scrollHeight));
                  if (k < 1) { size = Math.max(8, size * k); el.style.fontSize = size + "px"; }
                  return size;
                }
    
    
                var origin = pick(vars.origin, ["left", "right", "top", "bottom"], "left");
                var intensity = num(vars.intensity, 1, 0, 1);
                var palette = [str(vars.leak_color, "var(--accent)"), "var(--accent)", "var(--accent)", str(vars.blowout_color, "var(--text)")];
                var blowout = palette[palette.length - 1];
                var FLARES = [
                  { along: 0, across: 0.3, size: 0.85, alpha: 1 },
                  { along: -0.18, across: 0.78, size: 0.7, alpha: 0.85 },
                  { along: 0.12, across: 0.55, size: 0.55, alpha: 0.9 },
                  { along: -0.32, across: 0.12, size: 0.6, alpha: 0.7 },
                  { along: 0.05, across: 0.95, size: 0.5, alpha: 0.6 }
                ];
                var host = document.getElementById("ll-flares");
                var flareEls = FLARES.map(function (f, i) {
                  var d = document.createElement("div");
                  d.id = "ll-flare-" + i; d.className = "ll-flare";
                  host.appendChild(d); return d;
                });
                var sceneEl = document.getElementById("ll-scene"), flash = document.getElementById("ll-flash");
                var a = document.getElementById("ll-a"), b = document.getElementById("ll-b");
                flash.style.background = blowout;
                var driftE = bezier(0.3, 0.1, 0.5, 0.9);
                function heat(p) {
                  if (p <= 0.5) { var q = p / 0.5; return q * q; }
                  var r = (p - 0.5) / 0.5; return 1 - (1 - (1 - r) * (1 - r));
                }
                var W = root.clientWidth, H = root.clientHeight, span = Math.max(W, H);
                start(function (frame) {
                  var p = clamp01(frame / FRAMES);
                  var k = heat(p) * intensity;
                  // Hard cut under the blow-out: the incoming scene owns the frame from the midpoint.
                  a.style.visibility = p < 0.5 ? "visible" : "hidden";
                  b.style.visibility = p >= 0.5 ? "visible" : "hidden";
                  sceneEl.style.filter = "brightness(" + (1 + k * k * 1.6) + ") saturate(" + (1 + k * 0.4) + ")";
                  var drift = -0.25 + (1.05 + 0.25) * driftE(p);
                  var show = k > 0.001;
                  flareEls.forEach(function (el, i) {
                    var f = FLARES[i];
                    if (!show) { el.style.opacity = 0; return; }
                    var along = drift + f.along;
                    if (origin === "right" || origin === "bottom") along = 1 - along;
                    var horizontal = origin === "left" || origin === "right";
                    var x = (horizontal ? along : f.across) * W, y = (horizontal ? f.across : along) * H;
                    var color = palette[i % Math.max(1, palette.length - 1)];
                    el.style.opacity = Math.min(1, Math.sqrt(k) * f.alpha * 1.1);
                    el.style.background = "radial-gradient(circle " + (span * f.size) + "px at " + x + "px " + y + "px, color-mix(in srgb, " + color + " 55%, " + blowout + ") 0%, " + color + " 22%, color-mix(in srgb, " + color + " 55%, transparent) 45%, transparent 72%)";
                  });
                  var fl = Math.exp(-Math.pow((p - 0.5) / 0.1, 2)) * intensity;
                  flash.style.opacity = show ? Math.min(0.96, fl) : 0;
                });
    
              })();
            
  }

  // GSAP's CustomEase is not shipped with the engine: a small equivalent for cubic-bezier path data ("x1,y1,x2,y2" or "M0,0 C ... 1,1")
  const CustomEase = {
    create(name, data) {
      const src = String(data);
      if (/[A-BD-LN-Za-bd-ln-z]/.test(src.replace(/e[-+]?\d/gi, ""))) throw new Error("E_PRIM_ITEM light-leak: custom ease path uses commands other than M and C");
      const n = (src.match(/-?\d*\.?\d+/g) || []).map(Number);
      const pts = n.length === 4 && !/[MC]/i.test(src) ? [0, 0, n[0], n[1], n[2], n[3], 1, 1] : n;
      const segs = [];
      for (let i = 2; i + 5 < pts.length; i += 6) segs.push([pts[i - 2], pts[i - 1], pts[i], pts[i + 1], pts[i + 2], pts[i + 3], pts[i + 4], pts[i + 5]]);
      if (!segs.length) throw new Error("E_PRIM_ITEM light-leak: custom ease has no curve");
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
  P.define("light-leak", {"at":0,"duration":null,"motion":null,"exit":false,"origin":"left","intensity":1,"leak_color":"var(--accent)","blowout_color":"var(--text)"}, (tl, target, v) => {
    const root = P.one(target, "light-leak");
    P.oneOf("light-leak", "origin", v.origin, ["left","right","top","bottom"]);
    if (v.intensity != null) P.num("light-leak", "intensity", v.intensity, 0, 1);
    const p = P.plan(v, NATURAL, { hold: 0 });
    if (root.dataset.mpCat) throw new Error("E_PRIM_TARGET light-leak: the target is already mounted");
    root.dataset.mpCat = "light-leak";
    root.classList.add(ROOT);
    const W = root.offsetWidth || P.tokenPx(root, "w") || 1920, H = root.offsetHeight || P.tokenPx(root, "h") || 1080;
    const s = Math.min(W, H) / 1080, doc = root.ownerDocument;
    const wrap = P.el("div", "mp-cw", root);
    wrap.style.width = W / s + "px"; wrap.style.height = H / s + "px"; wrap.style.transform = "scale(" + s + ")";
    const stage = P.el("div", "mp-cr", wrap);
    stage.id = ROOT_ID;
    for (const k of Object.keys(ATTRS)) stage.setAttribute(k, ATTRS[k]);
    stage.innerHTML = MARKUP;
    const vars = { "origin": v.origin, "intensity": v.intensity, "leak_color": v.leak_color, "blowout_color": v.blowout_color };
    const timelines = {};
    const own = { __timelines: timelines, __mpHost: { getVariables: () => vars } };
    const fake = new Proxy(window, {
      get: (t, k) => { if (k in own) return own[k]; const x = window[k]; return typeof x === "function" && !/^[A-Z]/.test(String(k)) ? x.bind(window) : x; },
      set: (t, k, x) => { own[k] = x; if (k === "__timelines") Object.assign(timelines, x); return true; },
      has: (t, k) => k in own || k in window,
    });
    P.afterFonts(() => {
      try { item(scoped(stage, doc), fake, CustomEase); } catch (e) { throw new Error("E_PRIM_ITEM light-leak: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
      try {
      const kids = Object.keys(timelines).map((n) => timelines[n]);
      if (!kids.length) throw new Error("E_PRIM_PART light-leak: the item registered no timeline");
      for (const kid of kids) {
        kid.paused(false);
        const dur = kid.duration();
        if (p.k < 1 && dur > 0) kid.timeScale(dur / Math.max(P.frames(1), P.q(dur * p.k)));
        tl.add(kid, p.at);
      }
      } catch (e) { throw new Error("E_PRIM_MOUNT light-leak: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
    });
    P.exitFade(tl, p, [root]);
    return p.result;
  });
})(window.MosioPrims);
