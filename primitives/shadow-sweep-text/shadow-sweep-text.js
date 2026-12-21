(function (P) {
  "use strict";
  // Converted from a permissively licensed catalogue item (see primitive.json "source"). The item runs unchanged in a stage
  // whose short side is 1080 px, scaled to the target; its own timeline is nested into yours and time-scaled when the slot is
  // shorter than the item (a longer slot holds the last frame). Colours are theme tokens, fonts are the theme font.
  const ROOT = "mp-c-shadow-sweep-text";
  const NATURAL = 1.234;
  const MARKUP = "<div id=\"sst-clip\" class=\"sst-stage clip\" data-start=\"0\" data-duration=\"1.234\" data-track-index=\"0\"> <div id=\"sst-box\" class=\"sst-box\"> <span id=\"sst-text\" class=\"sst-text\"></span> <div id=\"sst-field\" class=\"sst-field\"></div> </div> </div>";
  const ATTRS = {"data-composition-id":"shadow-sweep-text","data-duration":"1.234","data-fps":"30"};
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
                function pick(value, list, fallback) {
                  return list.indexOf(String(value)) >= 0 ? String(value) : fallback;
                }
                
                function bz(id, a, b, c, d) {
                  return CustomEase.create("sst-" + id, "M0,0 C" + a + "," + b + " " + c + "," + d + " 1,1");
                }
                // interpolate(frame, [a, b], [from, to], { easing }) as a tween (frames at 30 fps).
                function tw(tl, el, from, to, a, b, ease, keep) {
                  var t = Object.assign({}, to, { duration: (b - a) / 30, ease: ease || "none", immediateRender: !keep });
                  tl.fromTo(el, from, t, a / 30);
                }
                // Shrink an element's font size so it fits a fraction of the frame width.
                function fit(el, size, frac) {
                  el.style.fontSize = size + "px";
                  var maxWidth = Math.max(1, root.clientWidth * frac);
                  if (el.scrollWidth > maxWidth) {
                    size = Math.max(12, size * (maxWidth / el.scrollWidth));
                    el.style.fontSize = size + "px";
                  }
                  return size;
                }
                var TOTAL = parseFloat(root.dataset.duration || "1.234");
                function finish(tl) {
                  if (tl.duration() < TOTAL) tl.to({}, { duration: TOTAL - tl.duration() });
                  tl.seek(0);
                  window.__timelines = window.__timelines || {};
                  window.__timelines["shadow-sweep-text"] = tl;
                }
                var text = str(vars.text, "are abandoned");
                var weight = pick(vars.font_weight, ["400", "600", "700", "900"], "700");
                if (typeof vars.color === "string" && vars.color) root.style.setProperty("--color", vars.color);
                var bgColor = str(vars.background_color, "var(--bg)");
                root.style.setProperty("--bg", bgColor);
                // interpolate() with clamping, easing given as a function of progress.
                function ip(f, a, b, from, to, ease) {
                  var p = b === a ? 1 : Math.min(1, Math.max(0, (f - a) / (b - a)));
                  return from + (to - from) * (ease ? ease(p) : p);
                }
    
                var shadow = str(vars.shadow_color, "var(--bg)");
                var soft = Math.max(num(vars.shadow_softness, 130, 0, 280), 0);
                var rise = num(vars.rise, 96, 0, 300);
                var drift = num(vars.drift_left, 16, 0, 120);
                var box = document.getElementById("sst-box");
                var el = document.getElementById("sst-text");
                var field = document.getElementById("sst-field");
                el.textContent = text;
                el.style.fontWeight = weight;
                var size = fit(el, num(vars.font_size, 96, 12, 180), 0.8);
                var fieldW = Math.max(soft * 3, 1);
                var fieldH = Math.max(size * 2.6, soft * 1.8, 1);
                field.style.width = fieldW + "px";
                field.style.height = fieldH + "px";
                field.style.background = "radial-gradient(ellipse at center, " + shadow + " 0%, " + shadow + " 14%, transparent 72%)";
                field.style.filter = "blur(" + soft * 0.08 + "px)";
    
                var LEN = 37, ENTER_END = 23, EXIT_START = 26, EXIT_END = LEN - 1;
                var out = bz("travel", 0.215, 0.61, 0.355, 1);
                var P = { f: 0 };
                function apply() {
                  var f = P.f;
                  var travel = ip(f, 0, LEN - 1, 0, 1, out);
                  box.style.transform = "translate3d(" + (-20 + drift * (1 - travel)) + "px, " + (9 + rise * (1 - travel)) + "px, 0)";
                  var entering = f < ENTER_END, exiting = f >= EXIT_START;
                  var sp = entering ? ip(f, -3, ENTER_END, 0, 1) : exiting ? ip(f, EXIT_START, EXIT_END, 0, 1) : null;
                  if (sp === null) {
                    el.style.webkitMaskImage = el.style.maskImage = "none";
                    field.style.opacity = 0;
                    return;
                  }
                  var edge = (sp * 2 - 1) * (soft / 2);
                  var start = "calc(" + sp * 100 + "% + " + (edge - soft / 2) + "px)";
                  var end = "calc(" + sp * 100 + "% + " + (edge + soft / 2) + "px)";
                  var mask = entering
                    ? "linear-gradient(90deg, var(--bg) 0, var(--bg) " + start + ", transparent " + end + ", transparent 100%)"
                    : "linear-gradient(90deg, transparent 0, transparent " + start + ", var(--bg) " + end + ", var(--bg) 100%)";
                  el.style.webkitMaskImage = el.style.maskImage = mask;
                  field.style.left = "calc(" + sp * 100 + "% + " + edge + "px)";
                  var fo = sp < 0.08 ? sp / 0.08 : sp < 0.82 ? 1 : Math.max(0, (1 - sp) / 0.18);
                  field.style.opacity = fo;
                }
                apply();
                var tl = gsap.timeline({ paused: true });
                tl.to(P, { f: TOTAL * 30, duration: TOTAL, ease: "none", onUpdate: apply }, 0);
                finish(tl);
              })();
            
  }

  // GSAP's CustomEase is not shipped with the engine: a small equivalent for cubic-bezier path data ("x1,y1,x2,y2" or "M0,0 C ... 1,1")
  const CustomEase = {
    create(name, data) {
      const src = String(data);
      if (/[A-BD-LN-Za-bd-ln-z]/.test(src.replace(/e[-+]?\d/gi, ""))) throw new Error("E_PRIM_ITEM shadow-sweep-text: custom ease path uses commands other than M and C");
      const n = (src.match(/-?\d*\.?\d+/g) || []).map(Number);
      const pts = n.length === 4 && !/[MC]/i.test(src) ? [0, 0, n[0], n[1], n[2], n[3], 1, 1] : n;
      const segs = [];
      for (let i = 2; i + 5 < pts.length; i += 6) segs.push([pts[i - 2], pts[i - 1], pts[i], pts[i + 1], pts[i + 2], pts[i + 3], pts[i + 4], pts[i + 5]]);
      if (!segs.length) throw new Error("E_PRIM_ITEM shadow-sweep-text: custom ease has no curve");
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
  P.define("shadow-sweep-text", {"at":0,"duration":null,"motion":null,"exit":false,"font_size":96,"color":"var(--text-dim)","font_weight":"700","background_color":"var(--bg)","shadow_color":"var(--bg)","shadow_softness":130,"rise":96,"drift_left":16,"text":"are abandoned"}, (tl, target, v) => {
    const root = P.one(target, "shadow-sweep-text");
    P.oneOf("shadow-sweep-text", "font_weight", v.font_weight, ["400","600","700","900"]);
    if (v.font_size != null) P.num("shadow-sweep-text", "font_size", v.font_size, 12, 180);
    if (v.shadow_softness != null) P.num("shadow-sweep-text", "shadow_softness", v.shadow_softness, 0, 280);
    if (v.rise != null) P.num("shadow-sweep-text", "rise", v.rise, 0, 300);
    if (v.drift_left != null) P.num("shadow-sweep-text", "drift_left", v.drift_left, 0, 120);
    const p = P.plan(v, NATURAL, { hold: 0 });
    if (root.dataset.mpCat) throw new Error("E_PRIM_TARGET shadow-sweep-text: the target is already mounted");
    root.dataset.mpCat = "shadow-sweep-text";
    root.classList.add(ROOT);
    const W = root.offsetWidth || P.tokenPx(root, "w") || 1920, H = root.offsetHeight || P.tokenPx(root, "h") || 1080;
    const s = Math.min(W, H) / 1080, doc = root.ownerDocument;
    const wrap = P.el("div", "mp-cw", root);
    wrap.style.width = W / s + "px"; wrap.style.height = H / s + "px"; wrap.style.transform = "scale(" + s + ")";
    const stage = P.el("div", "mp-cr", wrap);
    stage.id = ROOT_ID;
    for (const k of Object.keys(ATTRS)) stage.setAttribute(k, ATTRS[k]);
    stage.innerHTML = MARKUP;
    const vars = { "font_size": v.font_size, "color": v.color, "font_weight": v.font_weight, "background_color": v.background_color, "shadow_color": v.shadow_color, "shadow_softness": v.shadow_softness, "rise": v.rise, "drift_left": v.drift_left, "text": v.text };
    const timelines = {};
    const own = { __timelines: timelines, __mpHost: { getVariables: () => vars } };
    const fake = new Proxy(window, {
      get: (t, k) => { if (k in own) return own[k]; const x = window[k]; return typeof x === "function" && !/^[A-Z]/.test(String(k)) ? x.bind(window) : x; },
      set: (t, k, x) => { own[k] = x; if (k === "__timelines") Object.assign(timelines, x); return true; },
      has: (t, k) => k in own || k in window,
    });
    P.afterFonts(() => {
      try { item(scoped(stage, doc), fake, CustomEase); } catch (e) { throw new Error("E_PRIM_ITEM shadow-sweep-text: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
      try {
      const kids = Object.keys(timelines).map((n) => timelines[n]);
      if (!kids.length) throw new Error("E_PRIM_PART shadow-sweep-text: the item registered no timeline");
      for (const kid of kids) {
        kid.paused(false);
        const dur = kid.duration();
        if (p.k < 1 && dur > 0) kid.timeScale(dur / Math.max(P.frames(1), P.q(dur * p.k)));
        tl.add(kid, p.at);
      }
      } catch (e) { throw new Error("E_PRIM_MOUNT shadow-sweep-text: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
    });
    P.exitFade(tl, p, [root]);
    return p.result;
  });
})(window.MosioPrims);
