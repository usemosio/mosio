(function (P) {
  "use strict";
  // Converted from a permissively licensed catalogue item (see primitive.json "source"). The item runs unchanged in a stage
  // whose short side is 1080 px, scaled to the target; its own timeline is nested into yours and time-scaled when the slot is
  // shorter than the item (a longer slot holds the last frame). Colours are theme tokens, fonts are the theme font.
  const ROOT = "mp-c-outline-draw";
  const NATURAL = 4;
  const MARKUP = "<div id=\"outline-draw-clip\" class=\"od-clip clip\" data-start=\"0\" data-duration=\"4\" data-track-index=\"0\" > <div class=\"od-outline\" data-layout-ignore aria-hidden=\"true\"></div> </div>";
  const ATTRS = {"data-composition-id":"outline-draw","data-duration":"4","data-fps":"30"};
  const ROOT_ID = "root";
  function item(document, window) {
    
              (function () {
                "use strict";
    
                var root = document.getElementById("root");
                var outline = root.querySelector(".od-outline");
                var vars =
                  window.__mpHost && window.__mpHost.getVariables
                    ? window.__mpHost.getVariables()
                    : {};
    
                // INVARIANT: invalid values return to declared defaults. Valid
                // zero values survive because each scalar is checked explicitly.
                var progressValue = Number(vars.progress);
                var thicknessValue = Number(vars.thickness);
                var radiusValue = Number(vars.radius);
                var progress = Number.isFinite(progressValue)
                  ? Math.max(0, Math.min(100, progressValue))
                  : 100;
                var thickness = Number.isFinite(thicknessValue)
                  ? Math.max(1, Math.min(20, thicknessValue))
                  : 6;
                var radius = Number.isFinite(radiusValue) ? Math.max(0, Math.min(80, radiusValue)) : 24;
    
                outline.style.setProperty("--od-thickness", String(thickness));
                outline.style.setProperty("--od-radius", String(radius));
    
                // RETIME RANGE: only these fixed envelope lengths may be tuned.
                // HOLD is the sole elastic phase. Never use timeScale.
                var IN_BASE = 0.8;
                var OUT_BASE = 0.4;
                var duration = Math.max(0.001, parseFloat(root.dataset.duration || "4"));
                var envelope = IN_BASE + OUT_BASE;
                var scale = duration < envelope ? duration / envelope : 1;
                var IN = IN_BASE * scale;
                var OUT = OUT_BASE * scale;
                var HOLD = Math.max(0, duration - IN - OUT);
                var OUT_START = IN + HOLD;
    
                gsap.set(outline, { "--od-progress": 0, opacity: 1 });
    
                var tl = gsap.timeline({ paused: true });
                // --ease-standard maps to the production GSAP name power2.out.
                // The registered scalar is tweened directly, with no proxy clock.
                tl.to(outline, { "--od-progress": progress, duration: IN, ease: "power2.out" }, 0);
                tl.to(outline, { opacity: 0, duration: OUT, ease: "power2.out" }, OUT_START);
                tl.seek(0);
    
                window.__timelines = window.__timelines || {};
                window.__timelines["outline-draw"] = tl;
              })();
            
  }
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
  P.define("outline-draw", {"at":0,"duration":null,"motion":null,"exit":false,"progress":100,"thickness":6,"radius":24}, (tl, target, v) => {
    const root = P.one(target, "outline-draw");
    if (v.progress != null) P.num("outline-draw", "progress", v.progress, 0, 100);
    if (v.thickness != null) P.num("outline-draw", "thickness", v.thickness, 1, 20);
    if (v.radius != null) P.num("outline-draw", "radius", v.radius, 0, 80);
    const p = P.plan(v, NATURAL, { hold: 0 });
    if (root.dataset.mpCat) throw new Error("E_PRIM_TARGET outline-draw: the target is already mounted");
    root.dataset.mpCat = "outline-draw";
    root.classList.add(ROOT);
    const W = root.offsetWidth || P.tokenPx(root, "w") || 1920, H = root.offsetHeight || P.tokenPx(root, "h") || 1080;
    const s = Math.min(W, H) / 1080, doc = root.ownerDocument;
    const wrap = P.el("div", "mp-cw", root);
    wrap.style.width = W / s + "px"; wrap.style.height = H / s + "px"; wrap.style.transform = "scale(" + s + ")";
    const stage = P.el("div", "mp-cr", wrap);
    stage.id = ROOT_ID;
    for (const k of Object.keys(ATTRS)) stage.setAttribute(k, ATTRS[k]);
    stage.innerHTML = MARKUP;
    const vars = { "progress": v.progress, "thickness": v.thickness, "radius": v.radius };
    const timelines = {};
    const own = { __timelines: timelines, __mpHost: { getVariables: () => vars } };
    const fake = new Proxy(window, {
      get: (t, k) => { if (k in own) return own[k]; const x = window[k]; return typeof x === "function" && !/^[A-Z]/.test(String(k)) ? x.bind(window) : x; },
      set: (t, k, x) => { own[k] = x; if (k === "__timelines") Object.assign(timelines, x); return true; },
      has: (t, k) => k in own || k in window,
    });
    P.afterFonts(() => {
      try { item(scoped(stage, doc), fake); } catch (e) { throw new Error("E_PRIM_ITEM outline-draw: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
      try {
      const kids = Object.keys(timelines).map((n) => timelines[n]);
      if (!kids.length) throw new Error("E_PRIM_PART outline-draw: the item registered no timeline");
      for (const kid of kids) {
        kid.paused(false);
        const dur = kid.duration();
        if (p.k < 1 && dur > 0) kid.timeScale(dur / Math.max(P.frames(1), P.q(dur * p.k)));
        tl.add(kid, p.at);
      }
      } catch (e) { throw new Error("E_PRIM_MOUNT outline-draw: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
    });
    P.exitFade(tl, p, [root]);
    return p.result;
  });
})(window.MosioPrims);
