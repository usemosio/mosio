(function (P) {
  "use strict";
  // Converted from a permissively licensed catalogue item (see primitive.json "source"). The item runs unchanged in a stage
  // whose short side is 1080 px, scaled to the target; its own timeline is nested into yours and time-scaled when the slot is
  // shorter than the item (a longer slot holds the last frame). Colours are theme tokens, fonts are the theme font.
  const ROOT = "mp-c-animated-gradient-text";
  const NATURAL = 6;
  const MARKUP = "<div id=\"agt-clip\" class=\"agt-stage clip\" data-start=\"0\" data-duration=\"6\" data-track-index=\"0\"> <span id=\"agt-text\" class=\"agt-text\"></span> </div>";
  const ATTRS = {"data-composition-id":"animated-gradient-text","data-duration":"6","data-fps":"30"};
  const ROOT_ID = "root";
  function item(document, window, CustomEase) {
    
              (function () {
                "use strict";
                var root = document.getElementById("root");
                var vars = window.__mpHost && window.__mpHost.getVariables ? window.__mpHost.getVariables() : {};
                function num(v, f, mn, mx) { var n = Number(v); return Number.isFinite(n) ? Math.min(mx, Math.max(mn, n)) : f; }
                function str(v, f) { return typeof v === "string" && v.trim() ? v : f; }
                function col(v, f) { return typeof v === "string" && v ? v : f; }
                function opt(v, list, f) { return list.indexOf(String(v)) >= 0 ? String(v) : f; }
                function bool(v, f) { return typeof v === "boolean" ? v : v === "true" ? true : v === "false" ? false : f; }
                function fit(el, size, frac) {
                  el.style.fontSize = size + "px";
                  var max = Math.max(1, root.clientWidth * frac);
                  if (el.scrollWidth > max) { size = Math.max(12, size * (max / el.scrollWidth)); el.style.fontSize = size + "px"; }
                  return size;
                }
                
                var el = document.getElementById("agt-text");
                el.textContent = str(vars.text, "Hello, world!");
                root.style.fontWeight = opt(vars.font_weight, ["300","400","500","600","700","900"], "700");
                el.style.backgroundImage = "linear-gradient(to right, " + col(vars.color_from, "var(--accent)") + " 30%, " + col(vars.color_via, "var(--accent)") + " 50%, " + col(vars.color_to, "var(--accent)") + " 80%)";
                fit(el, num(vars.font_size, 130, 12, 320), 0.9);
                var leg = num(vars.leg, 3, 0.5, 10);
                
                var ease = CustomEase.create("agt-ease", "M0,0 C0.25,0.1 0.25,1 1,1");
                var st = { p: 0 };
                function draw() { el.style.backgroundPosition = (st.p * 100).toFixed(2) + "% 50%"; }
                var tl = gsap.timeline({ paused: true });
                var total0 = parseFloat(root.dataset.duration || "6");
                for (var t = 0, up = true; t < total0 - 0.001; t += leg, up = !up) {
                  tl.fromTo(st, { p: up ? 0 : 1 }, { p: up ? 1 : 0, duration: leg, ease: ease, onUpdate: draw, immediateRender: false }, t);
                }
                draw();
                var total = parseFloat(root.dataset.duration || "6");
                if (tl.duration() < total) tl.to({}, { duration: total - tl.duration() });
                tl.seek(0);
                window.__timelines = window.__timelines || {};
                window.__timelines["animated-gradient-text"] = tl;
              })();
            
  }

  // GSAP's CustomEase is not shipped with the engine: a small equivalent for cubic-bezier path data ("x1,y1,x2,y2" or "M0,0 C ... 1,1")
  const CustomEase = {
    create(name, data) {
      const src = String(data);
      if (/[A-BD-LN-Za-bd-ln-z]/.test(src.replace(/e[-+]?\d/gi, ""))) throw new Error("E_PRIM_ITEM animated-gradient-text: custom ease path uses commands other than M and C");
      const n = (src.match(/-?\d*\.?\d+/g) || []).map(Number);
      const pts = n.length === 4 && !/[MC]/i.test(src) ? [0, 0, n[0], n[1], n[2], n[3], 1, 1] : n;
      const segs = [];
      for (let i = 2; i + 5 < pts.length; i += 6) segs.push([pts[i - 2], pts[i - 1], pts[i], pts[i + 1], pts[i + 2], pts[i + 3], pts[i + 4], pts[i + 5]]);
      if (!segs.length) throw new Error("E_PRIM_ITEM animated-gradient-text: custom ease has no curve");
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
  P.define("animated-gradient-text", {"at":0,"duration":null,"motion":null,"exit":false,"font_size":130,"color_from":"var(--accent)","color_via":"var(--accent)","color_to":"var(--accent)","leg":3,"font_weight":"700","text":"Hello, world!"}, (tl, target, v) => {
    const root = P.one(target, "animated-gradient-text");
    P.oneOf("animated-gradient-text", "font_weight", v.font_weight, ["300","400","500","600","700","900"]);
    if (v.font_size != null) P.num("animated-gradient-text", "font_size", v.font_size, 12, 320);
    if (v.leg != null) P.num("animated-gradient-text", "leg", v.leg, 0.5, 10);
    const p = P.plan(v, NATURAL, { hold: 0 });
    if (root.dataset.mpCat) throw new Error("E_PRIM_TARGET animated-gradient-text: the target is already mounted");
    root.dataset.mpCat = "animated-gradient-text";
    root.classList.add(ROOT);
    const W = root.offsetWidth || P.tokenPx(root, "w") || 1920, H = root.offsetHeight || P.tokenPx(root, "h") || 1080;
    const s = Math.min(W, H) / 1080, doc = root.ownerDocument;
    const wrap = P.el("div", "mp-cw", root);
    wrap.style.width = W / s + "px"; wrap.style.height = H / s + "px"; wrap.style.transform = "scale(" + s + ")";
    const stage = P.el("div", "mp-cr", wrap);
    stage.id = ROOT_ID;
    for (const k of Object.keys(ATTRS)) stage.setAttribute(k, ATTRS[k]);
    stage.innerHTML = MARKUP;
    const vars = { "font_size": v.font_size, "color_from": v.color_from, "color_via": v.color_via, "color_to": v.color_to, "leg": v.leg, "font_weight": v.font_weight, "text": v.text };
    const timelines = {};
    const own = { __timelines: timelines, __mpHost: { getVariables: () => vars } };
    const fake = new Proxy(window, {
      get: (t, k) => { if (k in own) return own[k]; const x = window[k]; return typeof x === "function" && !/^[A-Z]/.test(String(k)) ? x.bind(window) : x; },
      set: (t, k, x) => { own[k] = x; if (k === "__timelines") Object.assign(timelines, x); return true; },
      has: (t, k) => k in own || k in window,
    });
    P.afterFonts(() => {
      try { item(scoped(stage, doc), fake, CustomEase); } catch (e) { throw new Error("E_PRIM_ITEM animated-gradient-text: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
      try {
      const kids = Object.keys(timelines).map((n) => timelines[n]);
      if (!kids.length) throw new Error("E_PRIM_PART animated-gradient-text: the item registered no timeline");
      for (const kid of kids) {
        kid.paused(false);
        const dur = kid.duration();
        if (p.k < 1 && dur > 0) kid.timeScale(dur / Math.max(P.frames(1), P.q(dur * p.k)));
        tl.add(kid, p.at);
      }
      } catch (e) { throw new Error("E_PRIM_MOUNT animated-gradient-text: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
    });
    P.exitFade(tl, p, [root]);
    return p.result;
  });
})(window.MosioPrims);
