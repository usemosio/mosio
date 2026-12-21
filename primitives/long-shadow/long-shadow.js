(function (P) {
  "use strict";
  // Converted from a permissively licensed catalogue item (see primitive.json "source"). The item runs unchanged in a stage
  // whose short side is 1080 px, scaled to the target; its own timeline is nested into yours and time-scaled when the slot is
  // shorter than the item (a longer slot holds the last frame). Colours are theme tokens, fonts are the theme font.
  const ROOT = "mp-c-long-shadow";
  const NATURAL = 2.34;
  const MARKUP = "<div id=\"ls-clip\" class=\"ls-stage clip\" data-start=\"0\" data-duration=\"2.34\" data-track-index=\"0\"> <svg width=\"0\" height=\"0\" style=\"position:absolute\" aria-hidden=\"true\"><defs id=\"ls-defs\"></defs></svg> <div id=\"ls-pop\" class=\"ls-pop\"> <div id=\"ls-shadow\" class=\"ls-mark\"></div> <div id=\"ls-top\" class=\"ls-mark\"></div> </div> </div>";
  const ATTRS = {"data-composition-id":"long-shadow","data-duration":"2.34","data-fps":"30"};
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
                  return Number.isFinite(n) ? Math.min(max, Math.max(min, n)) : fallback;
                }
                function str(value, fallback) {
                  return typeof value === "string" && value.trim() ? value : fallback;
                }
                function bool(value, fallback) {
                  if (typeof value === "boolean") return value;
                  if (value === "true") return true;
                  if (value === "false") return false;
                  return fallback;
                }
                var FPS = 30;
                var W = root.clientWidth || 1080;
                var H = root.clientHeight || 1920;
    
                // Piecewise-linear map of x from inR to outR, optionally eased per segment and clamped.
                function interp(x, inR, outR, o) {
                  o = o || {};
                  var n = inR.length;
                  var i = 0;
                  if (x >= inR[n - 1]) i = n - 2;
                  else if (x > inR[0]) { while (x > inR[i + 1]) i++; }
                  var t = (x - inR[i]) / (inR[i + 1] - inR[i]);
                  if (o.clamp !== false) t = Math.min(1, Math.max(0, t));
                  if (o.easing) t = o.easing(t);
                  return outR[i] + (outR[i + 1] - outR[i]) * t;
                }
                function clamp01(t) { return Math.min(1, Math.max(0, t)); }
    
                // Easings with source's names; every one maps 0..1 to 0..1.
                var E = {
                  linear: function (t) { return t; },
                  quad: function (t) { return t * t; },
                  cubic: function (t) { return t * t * t; },
                  sin: function (t) { return 1 - Math.cos((t * Math.PI) / 2); },
                  back: function (s) { return function (t) { return t * t * ((s + 1) * t - s); }; },
                  out: function (f) { return function (t) { return 1 - f(1 - t); }; },
                  inOut: function (f) { return function (t) { return t < 0.5 ? f(t * 2) / 2 : 1 - f((1 - t) * 2) / 2; }; },
                  bezier: function (x1, y1, x2, y2) {
                    return function (x) {
                      if (x <= 0) return 0;
                      if (x >= 1) return 1;
                      var lo = 0, hi = 1, t = x;
                      for (var k = 0; k < 24; k++) {
                        var mt = 1 - t;
                        var bx = 3 * mt * mt * t * x1 + 3 * mt * t * t * x2 + t * t * t;
                        if (bx < x) lo = t; else hi = t;
                        t = (lo + hi) / 2;
                      }
                      var m = 1 - t;
                      return 3 * m * m * t * y1 + 3 * m * t * t * y2 + t * t * t;
                    };
                  }
                };
    
                // Closed-form damped spring from 0 to 1 (rest at 1), sampled at `frame` frames.
                function spring(frame, mass, stiffness, damping) {
                  if (frame <= 0) return 0;
                  var t = frame / FPS;
                  var w0 = Math.sqrt(stiffness / mass);
                  var z = damping / (2 * Math.sqrt(stiffness * mass));
                  if (z < 1) {
                    var wd = w0 * Math.sqrt(1 - z * z);
                    return 1 - Math.exp(-z * w0 * t) * (Math.cos(wd * t) + ((z * w0) / wd) * Math.sin(wd * t));
                  }
                  return 1 - Math.exp(-w0 * t) * (1 + w0 * t);
                }
    
                var SVGNS = "http://www.w3.org/2000/svg";
                function el(tag, attrs, parent) {
                  var e = document.createElementNS(SVGNS, tag);
                  for (var k in attrs) e.setAttribute(k, attrs[k]);
                  if (parent) parent.appendChild(e);
                  return e;
                }
    
                var tl = gsap.timeline({ paused: true });
                // Runs draw(frame) from the timeline so seeking to a time always draws the same picture.
                function drive(frames, draw) {
                  var clock = { frame: 0 };
                  tl.to(clock, { frame: frames, duration: frames / FPS, ease: "none", onUpdate: function () { draw(clock.frame); } }, 0);
                  draw(0);
                }
    
                var angleFrom = num(vars.angle_from, 45, 0, 360);
                var angleTo = num(vars.angle_to, 135, 0, 360);
                var fade = num(vars.fade, 0, 0, 1);
                var shadowColor = str(vars.shadow_color, "var(--text)");
                root.style.background = str(vars.background, "var(--text)");
                var iconColor = str(vars.icon_color, "var(--accent)");
                var checkColor = str(vars.check_color, "var(--text)");
                var speed = num(vars.speed, 1, 0.1, 4);
    
                var unit = Math.min(W, H) / 720;
                // Log-doubling extrusion: each pass unions the silhouette with itself shifted by twice the previous distance, so 10 passes stack 1024 copies.
                var PASSES = 10, COPIES = Math.pow(2, PASSES) - 1;
                var defs = document.getElementById("ls-defs");
                var f = el("filter", { id: "ls-extrude", x: 0, y: 0, width: 1, height: 1, "color-interpolation-filters": "sRGB" }, defs);
                el("feColorMatrix", { in: "SourceAlpha", type: "matrix", values: "0 0 0 0 0  0 0 0 0 0  0 0 0 0 0  0 0 0 3 0", result: "m0" }, f);
                var offsets = [];
                for (var i = 0; i < PASSES; i++) {
                  offsets.push(el("feOffset", { in: "m" + i, dx: 0, dy: 0, result: "o" + i }, f));
                  var mg = el("feMerge", { result: "m" + (i + 1) }, f);
                  el("feMergeNode", { in: "m" + i }, mg);
                  el("feMergeNode", { in: "o" + i }, mg);
                }
                // feOffset snaps to whole pixels; a hair of blur hides the steps.
                el("feGaussianBlur", { in: "m" + PASSES, stdDeviation: 0.8 * unit, result: "soft" }, f);
                el("feFlood", { "flood-color": shadowColor }, f);
                el("feComposite", { in2: "soft", operator: "in" }, f);
    
                function badge(parent) {
                  var size = Math.min(W, H) * 0.34;
                  var svg = el("svg", { width: size, height: size, viewBox: "0 0 100 100", "aria-hidden": "true" }, parent);
                  svg.style.width = size + "px"; svg.style.height = size + "px"; svg.style.flex = "none";
                  el("circle", { cx: 50, cy: 50, r: 49, fill: iconColor }, svg);
                  el("path", { d: "M 29 52 L 44 66 L 72 36", fill: "none", stroke: checkColor, "stroke-width": 11, "stroke-linecap": "round", "stroke-linejoin": "round" }, svg);
                }
                var shadowLayer = document.getElementById("ls-shadow"), topLayer = document.getElementById("ls-top");
                badge(shadowLayer); badge(topLayer);
                shadowLayer.style.filter = "url(#ls-extrude)";
                var pop = document.getElementById("ls-pop");
                var outCubic = E.out(E.cubic);
    
                function draw(frame) {
                  var t = frame * speed;
                  var p = spring(t, 0.8, 170, 13);
                  var grow = interp(t, [7, 22], [0, 1], { easing: outCubic });
                  var swing = spring(t - 24, 0.9, 70, 11);
                  var angle = angleFrom + (angleTo - angleFrom) * swing;
                  var rad = (angle * Math.PI) / 180;
                  var step = (Math.hypot(W, H) * grow) / COPIES;
                  var dx = Math.cos(rad) * step, dy = Math.sin(rad) * step;
                  offsets.forEach(function (o, i) { o.setAttribute("dx", dx * Math.pow(2, i)); o.setAttribute("dy", dy * Math.pow(2, i)); });
                  pop.style.transform = "scale(" + p + ")";
                  shadowLayer.style.opacity = grow > 0 ? 1 : 0;
                  var mask = fade > 0 ? "linear-gradient(" + (angle + 90) + "deg, var(--bg) 50%, rgba(0,0,0," + (1 - Math.min(1, fade)) + ") 100%)" : "none";
                  shadowLayer.style.maskImage = mask;
                  shadowLayer.style.webkitMaskImage = mask;
                }
                drive(Math.round(parseFloat(root.dataset.duration || "2.34") * FPS), draw);
    
                var total = parseFloat(root.dataset.duration || "2.34");
                if (tl.duration() < total) tl.to({}, { duration: total - tl.duration() });
                tl.seek(0);
                window.__timelines = window.__timelines || {};
                window.__timelines["long-shadow"] = tl;
              })();
            
  }

  // GSAP's CustomEase is not shipped with the engine: a small equivalent for cubic-bezier path data ("x1,y1,x2,y2" or "M0,0 C ... 1,1")
  const CustomEase = {
    create(name, data) {
      const src = String(data);
      if (/[A-BD-LN-Za-bd-ln-z]/.test(src.replace(/e[-+]?\d/gi, ""))) throw new Error("E_PRIM_ITEM long-shadow: custom ease path uses commands other than M and C");
      const n = (src.match(/-?\d*\.?\d+/g) || []).map(Number);
      const pts = n.length === 4 && !/[MC]/i.test(src) ? [0, 0, n[0], n[1], n[2], n[3], 1, 1] : n;
      const segs = [];
      for (let i = 2; i + 5 < pts.length; i += 6) segs.push([pts[i - 2], pts[i - 1], pts[i], pts[i + 1], pts[i + 2], pts[i + 3], pts[i + 4], pts[i + 5]]);
      if (!segs.length) throw new Error("E_PRIM_ITEM long-shadow: custom ease has no curve");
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
  P.define("long-shadow", {"at":0,"duration":null,"motion":null,"exit":false,"angle_from":45,"angle_to":135,"fade":0,"shadow_color":"var(--text)","background":"var(--text)","icon_color":"var(--accent)","check_color":"var(--text)","speed":1}, (tl, target, v) => {
    const root = P.one(target, "long-shadow");
    if (v.angle_from != null) P.num("long-shadow", "angle_from", v.angle_from, 0, 360);
    if (v.angle_to != null) P.num("long-shadow", "angle_to", v.angle_to, 0, 360);
    if (v.fade != null) P.num("long-shadow", "fade", v.fade, 0, 1);
    if (v.speed != null) P.num("long-shadow", "speed", v.speed, 0.1, 4);
    const p = P.plan(v, NATURAL, { hold: 0 });
    if (root.dataset.mpCat) throw new Error("E_PRIM_TARGET long-shadow: the target is already mounted");
    root.dataset.mpCat = "long-shadow";
    root.classList.add(ROOT);
    const W = root.offsetWidth || P.tokenPx(root, "w") || 1920, H = root.offsetHeight || P.tokenPx(root, "h") || 1080;
    const s = Math.min(W, H) / 1080, doc = root.ownerDocument;
    const wrap = P.el("div", "mp-cw", root);
    wrap.style.width = W / s + "px"; wrap.style.height = H / s + "px"; wrap.style.transform = "scale(" + s + ")";
    const stage = P.el("div", "mp-cr", wrap);
    stage.id = ROOT_ID;
    for (const k of Object.keys(ATTRS)) stage.setAttribute(k, ATTRS[k]);
    stage.innerHTML = MARKUP;
    const vars = { "angle_from": v.angle_from, "angle_to": v.angle_to, "fade": v.fade, "shadow_color": v.shadow_color, "background": v.background, "icon_color": v.icon_color, "check_color": v.check_color, "speed": v.speed };
    const timelines = {};
    const own = { __timelines: timelines, __mpHost: { getVariables: () => vars } };
    const fake = new Proxy(window, {
      get: (t, k) => { if (k in own) return own[k]; const x = window[k]; return typeof x === "function" && !/^[A-Z]/.test(String(k)) ? x.bind(window) : x; },
      set: (t, k, x) => { own[k] = x; if (k === "__timelines") Object.assign(timelines, x); return true; },
      has: (t, k) => k in own || k in window,
    });
    P.afterFonts(() => {
      try { item(scoped(stage, doc), fake, CustomEase); } catch (e) { throw new Error("E_PRIM_ITEM long-shadow: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
      try {
      const kids = Object.keys(timelines).map((n) => timelines[n]);
      if (!kids.length) throw new Error("E_PRIM_PART long-shadow: the item registered no timeline");
      for (const kid of kids) {
        kid.paused(false);
        const dur = kid.duration();
        if (p.k < 1 && dur > 0) kid.timeScale(dur / Math.max(P.frames(1), P.q(dur * p.k)));
        tl.add(kid, p.at);
      }
      } catch (e) { throw new Error("E_PRIM_MOUNT long-shadow: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
    });
    P.exitFade(tl, p, [root]);
    return p.result;
  });
})(window.MosioPrims);
