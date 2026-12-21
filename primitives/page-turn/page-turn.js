(function (P) {
  "use strict";
  // Converted from a permissively licensed catalogue item (see primitive.json "source"). The item runs unchanged in a stage
  // whose short side is 1080 px, scaled to the target; its own timeline is nested into yours and time-scaled when the slot is
  // shorter than the item (a longer slot holds the last frame). Colours are theme tokens, fonts are the theme font.
  const ROOT = "mp-c-page-turn";
  const NATURAL = 4.2667;
  const MARKUP = "<div id=\"pgt-clip\" class=\"pgt-stage clip\" data-start=\"0\" data-duration=\"4.2667\" data-track-index=\"0\"> <div id=\"pgt-a\" class=\"pgt-panel pgt-pa\"><div class=\"pgt-in\"><span>Scene A</span><i class=\"pgt-bar\"></i></div></div> <div id=\"pgt-b\" class=\"pgt-panel pgt-pb\"><div class=\"pgt-in\"><span>Scene B</span><i class=\"pgt-bar\"></i></div></div> </div>";
  const ATTRS = {"data-composition-id":"page-turn","data-duration":"4.2667","data-fps":"30"};
  const ROOT_ID = "root";
  function item(document, window, CustomEase) {
    
              (function () {
                "use strict";
    
    var root = document.getElementById("root");
    var vars = window.__mpHost && window.__mpHost.getVariables ? window.__mpHost.getVariables() : {};
    function num(v, f, min, max) { var n = Number(v); return Number.isFinite(n) ? Math.min(max, Math.max(min, n)) : f; }
    function str(v, f) { return typeof v === "string" && v.trim() ? v.trim() : f; }
    function pick(v, list, f) { return list.indexOf(String(v)) >= 0 ? String(v) : f; }
    function clamp01(x) { return x < 0 ? 0 : x > 1 ? 1 : x; }
    function lerp(a, b, t) { return a + (b - a) * t; }
    function smooth(a, b, x) { var t = clamp01((x - a) / (b - a)); return t * t * (3 - 2 * t); }
    // cubic-bezier easing, solved by bisection (pure function of x)
    function bez(x1, y1, x2, y2) {
      return function (x) {
        if (x <= 0) return 0;
        if (x >= 1) return 1;
        var lo = 0, hi = 1, t = x;
        for (var i = 0; i < 28; i++) {
          var cx = 3 * (1 - t) * (1 - t) * t * x1 + 3 * (1 - t) * t * t * x2 + t * t * t;
          if (cx < x) lo = t; else hi = t;
          t = (lo + hi) / 2;
        }
        return 3 * (1 - t) * (1 - t) * t * y1 + 3 * (1 - t) * t * t * y2 + t * t * t;
      };
    }
    var inOutEase = bez(0.42, 0, 0.58, 1);
    function inCubic(x) { return x * x * x; }
    function outCubic(x) { return 1 - Math.pow(1 - x, 3); }
    function inQuad(x) { return x * x; }
    function outQuad(x) { return 1 - (1 - x) * (1 - x); }
    function outBack(s) { return function (x) { return 1 + (s + 1) * Math.pow(x - 1, 3) + s * Math.pow(x - 1, 2); }; }
    // interpolate(p, inputs, outputs, ease): clamped, eased per segment (like source's interpolate)
    function interp(p, xs, ys, ease) {
      var n = xs.length;
      if (p <= xs[0]) return ys[0];
      if (p >= xs[n - 1]) return ys[n - 1];
      for (var i = 1; i < n; i++) {
        if (p <= xs[i]) {
          var t = (p - xs[i - 1]) / (xs[i] - xs[i - 1]);
          if (ease) t = ease(t);
          return lerp(ys[i - 1], ys[i], t);
        }
      }
      return ys[n - 1];
    }
    function mulberry32(a) {
      return function () {
        a |= 0; a = (a + 0x6d2b79f5) | 0;
        var t = Math.imul(a ^ (a >>> 15), 1 | a);
        t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
        return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
      };
    }
    // damped spring from 0 to 1 (zero initial velocity), t in seconds
    function spring(t, damping, stiffness, mass) {
      if (t <= 0) return 0;
      var w0 = Math.sqrt(stiffness / mass), z = damping / (2 * Math.sqrt(stiffness * mass));
      if (Math.abs(z - 1) < 1e-4) return 1 - Math.exp(-w0 * t) * (1 + w0 * t);
      if (z < 1) {
        var wd = w0 * Math.sqrt(1 - z * z);
        return 1 - Math.exp(-z * w0 * t) * (Math.cos(wd * t) + (z * w0 / wd) * Math.sin(wd * t));
      }
      var s = Math.sqrt(z * z - 1), r1 = -w0 * (z - s), r2 = -w0 * (z + s);
      return 1 - (r2 * Math.exp(r1 * t) - r1 * Math.exp(r2 * t)) / (r2 - r1);
    }
    function stripIds(node) {
      var all = node.querySelectorAll("[id]");
      for (var i = 0; i < all.length; i++) all[i].removeAttribute("id");
      node.removeAttribute("id");
      return node;
    }
    function drive(name, duration, frame) {
      var st = { p: 0 };
      frame(0);
      var tl = gsap.timeline({ paused: true });
      tl.to(st, { p: 1, duration: duration, ease: "none", onUpdate: function () { frame(st.p); } }, 0);
      tl.seek(0);
      window.__timelines = window.__timelines || {};
      window.__timelines[name] = tl;
    }
    
                var D = 4.2667;
    
    var angle = num(vars.angle, -7, -30, 30), poses = Math.round(num(vars.poses, 8, 1, 30));
    var origin = str(vars.origin, "18% 100%");
    if (!/^[0-9a-z% .\-]+$/i.test(origin)) origin = "18% 100%";
    var A = document.getElementById("pgt-a");
    A.style.transformOrigin = origin;
    function pose(progress) {
      var eased = Math.pow(clamp01(progress), 3);
      if (poses <= 1) return eased >= 1 ? 1 : 0;
      return Math.min(poses - 1, Math.floor(eased * poses)) / (poses - 1);
    }
    function frame(p) {
      var s = pose(p), h = root.clientHeight;
      A.style.translate = "0 " + (-s * h * 1.28) + "px";
      A.style.rotate = angle * s + "deg";
    }
    
                drive("page-turn", D, frame);
              })();
            
  }

  // GSAP's CustomEase is not shipped with the engine: a small equivalent for cubic-bezier path data ("x1,y1,x2,y2" or "M0,0 C ... 1,1")
  const CustomEase = {
    create(name, data) {
      const src = String(data);
      if (/[A-BD-LN-Za-bd-ln-z]/.test(src.replace(/e[-+]?\d/gi, ""))) throw new Error("E_PRIM_ITEM page-turn: custom ease path uses commands other than M and C");
      const n = (src.match(/-?\d*\.?\d+/g) || []).map(Number);
      const pts = n.length === 4 && !/[MC]/i.test(src) ? [0, 0, n[0], n[1], n[2], n[3], 1, 1] : n;
      const segs = [];
      for (let i = 2; i + 5 < pts.length; i += 6) segs.push([pts[i - 2], pts[i - 1], pts[i], pts[i + 1], pts[i + 2], pts[i + 3], pts[i + 4], pts[i + 5]]);
      if (!segs.length) throw new Error("E_PRIM_ITEM page-turn: custom ease has no curve");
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
  P.define("page-turn", {"at":0,"duration":null,"motion":null,"exit":false,"angle":-7,"poses":8,"origin":"18% 100%"}, (tl, target, v) => {
    const root = P.one(target, "page-turn");
    if (v.angle != null) P.num("page-turn", "angle", v.angle, -30, 30);
    if (v.poses != null) P.num("page-turn", "poses", v.poses, 1, 30);
    const p = P.plan(v, NATURAL, { hold: 0 });
    if (root.dataset.mpCat) throw new Error("E_PRIM_TARGET page-turn: the target is already mounted");
    root.dataset.mpCat = "page-turn";
    root.classList.add(ROOT);
    const W = root.offsetWidth || P.tokenPx(root, "w") || 1920, H = root.offsetHeight || P.tokenPx(root, "h") || 1080;
    const s = Math.min(W, H) / 1080, doc = root.ownerDocument;
    const wrap = P.el("div", "mp-cw", root);
    wrap.style.width = W / s + "px"; wrap.style.height = H / s + "px"; wrap.style.transform = "scale(" + s + ")";
    const stage = P.el("div", "mp-cr", wrap);
    stage.id = ROOT_ID;
    for (const k of Object.keys(ATTRS)) stage.setAttribute(k, ATTRS[k]);
    stage.innerHTML = MARKUP;
    const vars = { "angle": v.angle, "poses": v.poses, "origin": v.origin };
    const timelines = {};
    const own = { __timelines: timelines, __mpHost: { getVariables: () => vars } };
    const fake = new Proxy(window, {
      get: (t, k) => { if (k in own) return own[k]; const x = window[k]; return typeof x === "function" && !/^[A-Z]/.test(String(k)) ? x.bind(window) : x; },
      set: (t, k, x) => { own[k] = x; if (k === "__timelines") Object.assign(timelines, x); return true; },
      has: (t, k) => k in own || k in window,
    });
    P.afterFonts(() => {
      try { item(scoped(stage, doc), fake, CustomEase); } catch (e) { throw new Error("E_PRIM_ITEM page-turn: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
      try {
      const kids = Object.keys(timelines).map((n) => timelines[n]);
      if (!kids.length) throw new Error("E_PRIM_PART page-turn: the item registered no timeline");
      for (const kid of kids) {
        kid.paused(false);
        const dur = kid.duration();
        if (p.k < 1 && dur > 0) kid.timeScale(dur / Math.max(P.frames(1), P.q(dur * p.k)));
        tl.add(kid, p.at);
      }
      } catch (e) { throw new Error("E_PRIM_MOUNT page-turn: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
    });
    P.exitFade(tl, p, [root]);
    return p.result;
  });
})(window.MosioPrims);
