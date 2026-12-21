(function (P) {
  "use strict";
  // Converted from a permissively licensed catalogue item (see primitive.json "source"). The item runs unchanged in a stage
  // whose short side is 1080 px, scaled to the target; its own timeline is nested into yours and time-scaled when the slot is
  // shorter than the item (a longer slot holds the last frame). Colours are theme tokens, fonts are the theme font.
  const ROOT = "mp-c-text-shimmer-wave";
  const NATURAL = 4;
  const MARKUP = "<div id=\"tsw-clip\" class=\"tsw-stage clip\" data-start=\"0\" data-duration=\"4\" data-track-index=\"0\"> <div id=\"tsw-line\" class=\"tsw-line\" role=\"img\"></div> </div>";
  const ATTRS = {"data-composition-id":"text-shimmer-wave","data-duration":"4","data-fps":"30"};
  const ROOT_ID = "root";
  function item(document, window, CustomEase) {
    
              (function () {
                "use strict";
                var root = document.getElementById("root");
                var vars = window.__mpHost && window.__mpHost.getVariables ? window.__mpHost.getVariables() : {};
                function num(v, f, mn, mx) { var n = Number(v); return Number.isFinite(n) ? Math.min(mx, Math.max(mn, n)) : f; }
                function str(v, f) { return typeof v === "string" && v.trim() ? v : f; }
                function pick(v, l, f) { return l.indexOf(String(v)) >= 0 ? String(v) : f; }
                function bool(v, f) { if (typeof v === "boolean") return v; if (v === "true") return true; if (v === "false") return false; return f; }
                if (typeof vars.color === "string" && vars.color) root.style.setProperty("--color", vars.color);
                
                var total = parseFloat(root.dataset.duration || "4");
                // Motion tweens with no easing named run easeInOut.
                var EIO = CustomEase.create("tsw-eio", "M0,0 C0.42,0 0.58,1 1,1");
                // Unit step response of a damped spring (semi-implicit Euler at 480 Hz), sampled once.
                function springTable(k, c, m, dur) {
                  var dt = 1 / 480, x = 0, v = 0, out = [0];
                  for (var t = 0; t < dur; t += dt) { v += ((-k * (x - 1) - c * v) / m) * dt; x += v * dt; out.push(x); }
                  return out;
                }
                function springAt(tab, tau) {
                  if (tau <= 0) return 0;
                  var i = tau * 480; if (i >= tab.length - 1) return tab[tab.length - 1];
                  var j = Math.floor(i); return tab[j] + (tab[j + 1] - tab[j]) * (i - j);
                }
                var clock = { t: 0 };
                function finish(tl, draw) {
                  if (draw) { tl.to(clock, { t: total, duration: total, ease: "none", onUpdate: function () { draw(clock.t); } }, 0); draw(0); }
                  if (tl.duration() < total) tl.to({}, { duration: total - tl.duration() });
                  tl.seek(0);
                  window.__timelines = window.__timelines || {};
                  window.__timelines["text-shimmer-wave"] = tl;
                }
    
    
                var line = document.getElementById("tsw-line");
                var text = str(vars.text, "Generating your story");
                var dur = num(vars.duration, 1, 0.3, 3), spread = num(vars.spread, 1, 0.3, 3);
                var zd = num(vars.z_distance, 10, 0, 60), xd = num(vars.x_distance, 2, -30, 30), yd = num(vars.y_distance, -2, -30, 30);
                var sc = num(vars.scale_distance, 1.1, 1, 1.6), ry = num(vars.rotate_y_distance, 10, 0, 60);
                var base = str(vars.color, "var(--text-dim)"), hi = str(vars.highlight_color, "var(--bg)");
                var size = num(vars.font_size, 80, 12, 240);
                line.style.fontSize = size + "px"; line.style.color = base;
                line.style.fontWeight = pick(vars.font_weight, ["400", "500", "600", "700", "800"], "600");
                line.setAttribute("aria-label", text);
                var chars = Array.from(text).map(function (ch) { var s = document.createElement("span"); s.className = "tsw-ch"; s.textContent = ch; s.style.color = base; line.appendChild(s); return s; });
                var maxW = root.clientWidth * 0.9;
                if (line.scrollWidth > maxW) { size = size * maxW / line.scrollWidth; line.style.fontSize = size + "px"; }
                var n = chars.length, repeatDelay = (n * 0.05) / spread, period = dur + repeatDelay;
                var half = dur / 2, tl = gsap.timeline({ paused: true });
                chars.forEach(function (el, i) {
                  var delay = (i * dur * (1 / spread)) / n;
                  for (var t0 = delay; t0 < total; t0 += period) {
                    tl.to(el, { z: zd, x: xd, y: yd, scale: sc, rotationY: ry, color: hi, duration: half, ease: EIO }, t0);
                    tl.to(el, { z: 0, x: 0, y: 0, scale: 1, rotationY: 0, color: base, duration: half, ease: EIO }, t0 + half);
                  }
                });
                finish(tl, null);
    
              })();
            
  }

  // GSAP's CustomEase is not shipped with the engine: a small equivalent for cubic-bezier path data ("x1,y1,x2,y2" or "M0,0 C ... 1,1")
  const CustomEase = {
    create(name, data) {
      const src = String(data);
      if (/[A-BD-LN-Za-bd-ln-z]/.test(src.replace(/e[-+]?\d/gi, ""))) throw new Error("E_PRIM_ITEM text-shimmer-wave: custom ease path uses commands other than M and C");
      const n = (src.match(/-?\d*\.?\d+/g) || []).map(Number);
      const pts = n.length === 4 && !/[MC]/i.test(src) ? [0, 0, n[0], n[1], n[2], n[3], 1, 1] : n;
      const segs = [];
      for (let i = 2; i + 5 < pts.length; i += 6) segs.push([pts[i - 2], pts[i - 1], pts[i], pts[i + 1], pts[i + 2], pts[i + 3], pts[i + 4], pts[i + 5]]);
      if (!segs.length) throw new Error("E_PRIM_ITEM text-shimmer-wave: custom ease has no curve");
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
  P.define("text-shimmer-wave", {"at":0,"duration":null,"motion":null,"exit":false,"item_duration":1,"spread":1,"z_distance":10,"x_distance":2,"y_distance":-2,"scale_distance":1.1,"rotate_y_distance":10,"font_size":80,"color":"var(--text-dim)","highlight_color":"var(--bg)","font_weight":"600","text":"Generating your story"}, (tl, target, v) => {
    const root = P.one(target, "text-shimmer-wave");
    P.oneOf("text-shimmer-wave", "font_weight", v.font_weight, ["400","500","600","700","800"]);
    if (v.item_duration != null) P.num("text-shimmer-wave", "item_duration", v.item_duration, 0.3, 3);
    if (v.spread != null) P.num("text-shimmer-wave", "spread", v.spread, 0.3, 3);
    if (v.z_distance != null) P.num("text-shimmer-wave", "z_distance", v.z_distance, 0, 60);
    if (v.x_distance != null) P.num("text-shimmer-wave", "x_distance", v.x_distance, -30, 30);
    if (v.y_distance != null) P.num("text-shimmer-wave", "y_distance", v.y_distance, -30, 30);
    if (v.scale_distance != null) P.num("text-shimmer-wave", "scale_distance", v.scale_distance, 1, 1.6);
    if (v.rotate_y_distance != null) P.num("text-shimmer-wave", "rotate_y_distance", v.rotate_y_distance, 0, 60);
    if (v.font_size != null) P.num("text-shimmer-wave", "font_size", v.font_size, 12, 240);
    const p = P.plan(v, NATURAL, { hold: 0 });
    if (root.dataset.mpCat) throw new Error("E_PRIM_TARGET text-shimmer-wave: the target is already mounted");
    root.dataset.mpCat = "text-shimmer-wave";
    root.classList.add(ROOT);
    const W = root.offsetWidth || P.tokenPx(root, "w") || 1920, H = root.offsetHeight || P.tokenPx(root, "h") || 1080;
    const s = Math.min(W, H) / 1080, doc = root.ownerDocument;
    const wrap = P.el("div", "mp-cw", root);
    wrap.style.width = W / s + "px"; wrap.style.height = H / s + "px"; wrap.style.transform = "scale(" + s + ")";
    const stage = P.el("div", "mp-cr", wrap);
    stage.id = ROOT_ID;
    for (const k of Object.keys(ATTRS)) stage.setAttribute(k, ATTRS[k]);
    stage.innerHTML = MARKUP;
    const vars = { "duration": v.item_duration, "spread": v.spread, "z_distance": v.z_distance, "x_distance": v.x_distance, "y_distance": v.y_distance, "scale_distance": v.scale_distance, "rotate_y_distance": v.rotate_y_distance, "font_size": v.font_size, "color": v.color, "highlight_color": v.highlight_color, "font_weight": v.font_weight, "text": v.text };
    const timelines = {};
    const own = { __timelines: timelines, __mpHost: { getVariables: () => vars } };
    const fake = new Proxy(window, {
      get: (t, k) => { if (k in own) return own[k]; const x = window[k]; return typeof x === "function" && !/^[A-Z]/.test(String(k)) ? x.bind(window) : x; },
      set: (t, k, x) => { own[k] = x; if (k === "__timelines") Object.assign(timelines, x); return true; },
      has: (t, k) => k in own || k in window,
    });
    P.afterFonts(() => {
      try { item(scoped(stage, doc), fake, CustomEase); } catch (e) { throw new Error("E_PRIM_ITEM text-shimmer-wave: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
      try {
      const kids = Object.keys(timelines).map((n) => timelines[n]);
      if (!kids.length) throw new Error("E_PRIM_PART text-shimmer-wave: the item registered no timeline");
      for (const kid of kids) {
        kid.paused(false);
        const dur = kid.duration();
        if (p.k < 1 && dur > 0) kid.timeScale(dur / Math.max(P.frames(1), P.q(dur * p.k)));
        tl.add(kid, p.at);
      }
      } catch (e) { throw new Error("E_PRIM_MOUNT text-shimmer-wave: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
    });
    P.exitFade(tl, p, [root]);
    return p.result;
  });
})(window.MosioPrims);
