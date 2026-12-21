(function (P) {
  "use strict";
  // Converted from a permissively licensed catalogue item (see primitive.json "source"). The item runs unchanged in a stage
  // whose short side is 1080 px, scaled to the target; its own timeline is nested into yours and time-scaled when the slot is
  // shorter than the item (a longer slot holds the last frame). Colours are theme tokens, fonts are the theme font.
  const ROOT = "mp-c-camera-dolly-zoom";
  const NATURAL = 4;
  const MARKUP = "<div id=\"dz-stage\" class=\"clip\" data-start=\"0\" data-duration=\"4\" data-track-index=\"0\"> <div id=\"dz-rig\"> <div id=\"dz-backwall\" data-layout-allow-overflow style=\"transform: translateZ(-3200px)\"> <div id=\"dz-portal\"></div> </div> <div class=\"dz-arch\" data-layout-allow-overflow style=\"transform: translateZ(-2360px); border-color: var(--surface)\" ></div> <div class=\"dz-arch\" data-layout-allow-overflow style=\"transform: translateZ(-1720px); border-color: var(--surface)\" ></div> <div class=\"dz-arch\" data-layout-allow-overflow style=\"transform: translateZ(-1120px); border-color: var(--main)\" ></div> <div class=\"dz-arch\" data-layout-allow-overflow style=\"transform: translateZ(-560px); border-color: var(--main)\" ></div> <div class=\"dz-arch\" data-layout-allow-overflow style=\"transform: translateZ(0px); border-color: var(--main)\" ></div> <div id=\"dz-subject\" style=\"transform: translateZ(0px)\"> <div class=\"dz-fig-head\"></div> <div class=\"dz-fig-body\"></div> </div> </div> </div> <div class=\"dz-label\">Dolly zoom &middot; d &times; tan(fov/2) = const</div>";
  const ATTRS = {"data-composition-id":"camera-dolly-zoom","data-duration":"4","data-width":"1920","data-height":"1080"};
  const ROOT_ID = "dz-root";
  function item(document, window) {
    
          window.__timelines = window.__timelines || {};
    
          (function () {
            var DEFAULTS = {
              direction: "out",
              strength: 2,
              subjectDistance: 1400,
              easing: "power2.inOut",
            };
            var declared =
              window.__mpHost && window.__mpHost.getVariables
                ? window.__mpHost.getVariables()
                : {};
            var vars = Object.assign({}, DEFAULTS, declared);
    
            function clamp(value, lo, hi, fallback) {
              var n = Number(value);
              if (!isFinite(n)) return fallback;
              return Math.min(hi, Math.max(lo, n));
            }
            function oneOf(value, allowed, fallback) {
              return allowed.indexOf(String(value)) >= 0 ? String(value) : fallback;
            }
    
            var direction = oneOf(vars.direction, ["in", "out"], DEFAULTS.direction);
            var strength = clamp(vars.strength, 1.1, 4, DEFAULTS.strength);
            var ease = oneOf(
              vars.easing,
              ["none", "sine.inOut", "power1.inOut", "power2.inOut", "power3.inOut"],
              DEFAULTS.easing,
            );
    
            // d0 = camera-to-subject distance at the start of the move (px).
            // d1 = distance at the end. "out" pulls the camera back and zooms in;
            // "in" pushes the camera forward and zooms out.
            var d0 = clamp(vars.subjectDistance, 600, 3000, DEFAULTS.subjectDistance);
            var d1 = direction === "in" ? d0 / strength : d0 * strength;
    
            // ---- the solve --------------------------------------------------
            // Subject size is fixed iff  d * tan(FOV/2) = const. With CSS 3D,
            // tan(FOV/2) = (width/2) / perspective, so that invariant is exactly
            // perspective / distance = SUBJECT_SCALE. Focal length is therefore
            // derived from the dolly, never animated alongside it.
            var SUBJECT_SCALE = 1; // subject renders 1:1 => its plane is z = 0
    
            var stage = document.getElementById("dz-stage");
            var rig = document.getElementById("dz-rig");
    
            function applyCamera(u) {
              var d = d0 + (d1 - d0) * u; // dolly -- pure function of u
              var P = SUBJECT_SCALE * d; // focal length solved from d
              var camZ = P - d; // put the subject plane at camera distance d
              stage.style.perspective = P + "px";
              rig.style.transform = "translateZ(" + camZ + "px)";
            }
    
            // GSAP suppresses timeline-level onUpdate during seek(), so the camera
            // is driven by a property setter on the tweened object instead: that
            // fires on every render, seeks included.
            var camera = {
              _u: 0,
              get u() {
                return this._u;
              },
              set u(value) {
                this._u = value;
                applyCamera(value);
              },
            };
    
            applyCamera(0);
    
            var tl = gsap.timeline({ paused: true });
            tl.to(camera, { u: 1, duration: 4, ease: ease }, 0);
            window.__timelines["camera-dolly-zoom"] = tl;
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
  P.define("camera-dolly-zoom", {"at":0,"duration":null,"motion":null,"exit":false,"direction":"out","strength":2,"subject_distance":1400,"easing":"power2.inOut"}, (tl, target, v) => {
    const root = P.one(target, "camera-dolly-zoom");
    P.oneOf("camera-dolly-zoom", "direction", v.direction, ["out","in"]);
    P.oneOf("camera-dolly-zoom", "easing", v.easing, ["none","sine.inOut","power1.inOut","power2.inOut","power3.inOut"]);
    if (v.strength != null) P.num("camera-dolly-zoom", "strength", v.strength, 1.1, 4);
    if (v.subject_distance != null) P.num("camera-dolly-zoom", "subject_distance", v.subject_distance, 600, 3000);
    const p = P.plan(v, NATURAL, { hold: 0 });
    if (root.dataset.mpCat) throw new Error("E_PRIM_TARGET camera-dolly-zoom: the target is already mounted");
    root.dataset.mpCat = "camera-dolly-zoom";
    root.classList.add(ROOT);
    const W = root.offsetWidth || P.tokenPx(root, "w") || 1920, H = root.offsetHeight || P.tokenPx(root, "h") || 1080;
    const s = Math.min(W, H) / 1080, doc = root.ownerDocument;
    const wrap = P.el("div", "mp-cw", root);
    wrap.style.width = W / s + "px"; wrap.style.height = H / s + "px"; wrap.style.transform = "scale(" + s + ")";
    const stage = P.el("div", "mp-cr", wrap);
    stage.id = ROOT_ID;
    for (const k of Object.keys(ATTRS)) stage.setAttribute(k, ATTRS[k]);
    stage.innerHTML = MARKUP;
    const vars = { "direction": v.direction, "strength": v.strength, "subjectDistance": v.subject_distance, "easing": v.easing };
    const timelines = {};
    const own = { __timelines: timelines, __mpHost: { getVariables: () => vars } };
    const fake = new Proxy(window, {
      get: (t, k) => { if (k in own) return own[k]; const x = window[k]; return typeof x === "function" && !/^[A-Z]/.test(String(k)) ? x.bind(window) : x; },
      set: (t, k, x) => { own[k] = x; if (k === "__timelines") Object.assign(timelines, x); return true; },
      has: (t, k) => k in own || k in window,
    });
    P.afterFonts(() => {
      try { item(scoped(stage, doc), fake); } catch (e) { throw new Error("E_PRIM_ITEM camera-dolly-zoom: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
      try {
      const kids = Object.keys(timelines).map((n) => timelines[n]);
      if (!kids.length) throw new Error("E_PRIM_PART camera-dolly-zoom: the item registered no timeline");
      for (const kid of kids) {
        kid.paused(false);
        const dur = kid.duration();
        if (p.k < 1 && dur > 0) kid.timeScale(dur / Math.max(P.frames(1), P.q(dur * p.k)));
        tl.add(kid, p.at);
      }
      } catch (e) { throw new Error("E_PRIM_MOUNT camera-dolly-zoom: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
    });
    P.exitFade(tl, p, [root]);
    return p.result;
  });
})(window.MosioPrims);
