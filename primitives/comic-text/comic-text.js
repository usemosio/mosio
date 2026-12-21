(function (P) {
  "use strict";
  // Converted from a permissively licensed catalogue item (see primitive.json "source"). The item runs unchanged in a stage
  // whose short side is 1080 px, scaled to the target; its own timeline is nested into yours and time-scaled when the slot is
  // shorter than the item (a longer slot holds the last frame). Colours are theme tokens, fonts are the theme font.
  const ROOT = "mp-c-comic-text";
  const NATURAL = 3;
  const MARKUP = "<div id=\"cmt-clip\" class=\"cmt-stage clip\" data-start=\"0\" data-duration=\"3\" data-track-index=\"0\"> <div id=\"cmt-pop\" class=\"cmt-pop\"><span id=\"cmt-text\" class=\"cmt-text\"></span></div> </div>";
  const ATTRS = {"data-composition-id":"comic-text","data-duration":"3","data-fps":"30"};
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
                function col(value, fallback) {
                  return typeof value === "string" && value ? value : fallback;
                }
                function pick(value, options, fallback) {
                  return options.indexOf(String(value)) >= 0 ? String(value) : fallback;
                }
                // Shrink an element's font until it fits a share of the frame width.
                function fit(el, size, share) {
                  el.style.fontSize = size + "px";
                  var max = Math.max(1, root.clientWidth * share);
                  if (el.scrollWidth > max) {
                    size = Math.max(12, size * (max / el.scrollWidth));
                    el.style.fontSize = size + "px";
                  }
                  return size;
                }
                // A seeded random generator, so every seek draws the same thing.
                function mulberry32(a) {
                  return function () {
                    a |= 0; a = (a + 0x6d2b79f5) | 0;
                    var t = Math.imul(a ^ (a >>> 15), 1 | a);
                    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
                    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
                  };
                }
                function clamp01(x) { return x < 0 ? 0 : x > 1 ? 1 : x; }
                
                var TAG = "cmt";
                var bezN = 0;
                function bez(x1, y1, x2, y2) {
                  return CustomEase.create(TAG + "-" + bezN++, "M0,0 C" + x1 + "," + y1 + " " + x2 + "," + y2 + " 1,1");
                }
                var tl = gsap.timeline({ paused: true });
                function finish() {
                  var total = parseFloat(root.dataset.duration || "3");
                  if (tl.duration() < total) tl.to({}, { duration: total - tl.duration() });
                  tl.seek(0);
                  window.__timelines = window.__timelines || {};
                  window.__timelines["comic-text"] = tl;
                }
    
                var pop = document.getElementById("cmt-pop");
                var el = document.getElementById("cmt-text");
                var fill = col(vars.fill_color, "var(--accent)");
                var dots = col(vars.dot_color, "var(--accent)");
                var ink = col(vars.outline_color, "var(--bg)");
                el.textContent = str(vars.text, "BOOM!");
                var size = fit(el, num(vars.font_size, 160, 24, 400), 0.8);
                // The source sets these in px at its 5rem (80 px) size; they scale with the text here.
                var k = size / 80;
                el.style.webkitTextStroke = (1.75 * k).toFixed(2) + "px " + ink;
                el.style.backgroundColor = fill;
                el.style.backgroundImage = "radial-gradient(circle at " + (1 * k) + "px " + (1 * k) + "px, " + dots + " " + (1 * k) + "px, transparent 0)";
                el.style.backgroundSize = 8 * k + "px " + 8 * k + "px";
                el.style.filter = "drop-shadow(" + 5 * k + "px " + 5 * k + "px 0 " + ink + ") drop-shadow(" + 3 * k + "px " + 3 * k + "px 0 " + dots + ")";
                // source-style cubic-bezier overshoot from the source transition.
                var pe = bez(0.175, 0.885, 0.32, 1.275);
                var d = num(vars.pop_seconds, 0.6, 0.2, 2);
                tl.fromTo(pop, { opacity: 0, scale: 0.8, rotation: -2 }, { opacity: 1, scale: 1, rotation: 0, duration: d, ease: pe, immediateRender: true }, 0);
    
                finish();
              })();
            
  }

  // GSAP's CustomEase is not shipped with the engine: a small equivalent for cubic-bezier path data ("x1,y1,x2,y2" or "M0,0 C ... 1,1")
  const CustomEase = {
    create(name, data) {
      const src = String(data);
      if (/[A-BD-LN-Za-bd-ln-z]/.test(src.replace(/e[-+]?\d/gi, ""))) throw new Error("E_PRIM_ITEM comic-text: custom ease path uses commands other than M and C");
      const n = (src.match(/-?\d*\.?\d+/g) || []).map(Number);
      const pts = n.length === 4 && !/[MC]/i.test(src) ? [0, 0, n[0], n[1], n[2], n[3], 1, 1] : n;
      const segs = [];
      for (let i = 2; i + 5 < pts.length; i += 6) segs.push([pts[i - 2], pts[i - 1], pts[i], pts[i + 1], pts[i + 2], pts[i + 3], pts[i + 4], pts[i + 5]]);
      if (!segs.length) throw new Error("E_PRIM_ITEM comic-text: custom ease has no curve");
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
  P.define("comic-text", {"at":0,"duration":null,"motion":null,"exit":false,"font_size":160,"fill_color":"var(--accent)","dot_color":"var(--accent)","outline_color":"var(--bg)","pop_seconds":0.6,"text":"BOOM!"}, (tl, target, v) => {
    const root = P.one(target, "comic-text");
    if (v.font_size != null) P.num("comic-text", "font_size", v.font_size, 24, 400);
    if (v.pop_seconds != null) P.num("comic-text", "pop_seconds", v.pop_seconds, 0.2, 2);
    const p = P.plan(v, NATURAL, { hold: 0 });
    if (root.dataset.mpCat) throw new Error("E_PRIM_TARGET comic-text: the target is already mounted");
    root.dataset.mpCat = "comic-text";
    root.classList.add(ROOT);
    const W = root.offsetWidth || P.tokenPx(root, "w") || 1920, H = root.offsetHeight || P.tokenPx(root, "h") || 1080;
    const s = Math.min(W, H) / 1080, doc = root.ownerDocument;
    const wrap = P.el("div", "mp-cw", root);
    wrap.style.width = W / s + "px"; wrap.style.height = H / s + "px"; wrap.style.transform = "scale(" + s + ")";
    const stage = P.el("div", "mp-cr", wrap);
    stage.id = ROOT_ID;
    for (const k of Object.keys(ATTRS)) stage.setAttribute(k, ATTRS[k]);
    stage.innerHTML = MARKUP;
    const vars = { "font_size": v.font_size, "fill_color": v.fill_color, "dot_color": v.dot_color, "outline_color": v.outline_color, "pop_seconds": v.pop_seconds, "text": v.text };
    const timelines = {};
    const own = { __timelines: timelines, __mpHost: { getVariables: () => vars } };
    const fake = new Proxy(window, {
      get: (t, k) => { if (k in own) return own[k]; const x = window[k]; return typeof x === "function" && !/^[A-Z]/.test(String(k)) ? x.bind(window) : x; },
      set: (t, k, x) => { own[k] = x; if (k === "__timelines") Object.assign(timelines, x); return true; },
      has: (t, k) => k in own || k in window,
    });
    P.afterFonts(() => {
      try { item(scoped(stage, doc), fake, CustomEase); } catch (e) { throw new Error("E_PRIM_ITEM comic-text: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
      try {
      const kids = Object.keys(timelines).map((n) => timelines[n]);
      if (!kids.length) throw new Error("E_PRIM_PART comic-text: the item registered no timeline");
      for (const kid of kids) {
        kid.paused(false);
        const dur = kid.duration();
        if (p.k < 1 && dur > 0) kid.timeScale(dur / Math.max(P.frames(1), P.q(dur * p.k)));
        tl.add(kid, p.at);
      }
      } catch (e) { throw new Error("E_PRIM_MOUNT comic-text: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
    });
    P.exitFade(tl, p, [root]);
    return p.result;
  });
})(window.MosioPrims);
