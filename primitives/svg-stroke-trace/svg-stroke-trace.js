(function (P) {
  "use strict";
  // Converted from a permissively licensed catalogue item (see primitive.json "source"). The item runs unchanged in a stage
  // whose short side is 1080 px, scaled to the target; its own timeline is nested into yours and time-scaled when the slot is
  // shorter than the item (a longer slot holds the last frame). Colours are theme tokens, fonts are the theme font.
  const ROOT = "mp-c-svg-stroke-trace";
  const NATURAL = 3.5;
  const MARKUP = "<div id=\"svg-stroke-trace-clip\" class=\"sst-clip clip\" data-start=\"0\" data-duration=\"3.5\" data-track-index=\"0\" > <div class=\"sst-stage\" role=\"img\"> <svg class=\"sst-svg\" viewBox=\"0 0 1024 520\" preserveAspectRatio=\"xMidYMid meet\" aria-hidden=\"true\" > <path class=\"sst-fill\"></path> <path class=\"sst-stroke\"></path> </svg> </div> </div>";
  const ATTRS = {"data-composition-id":"svg-stroke-trace","data-duration":"3.5","data-fps":"30"};
  const ROOT_ID = "root";
  function item(document, window) {
    
              (function () {
                "use strict";
    
                var DEFAULT_PATH =
                  "M 92 328 C 178 142 292 138 366 276 C 430 396 500 414 558 262 C 622 94 724 112 786 274 C 836 406 894 376 930 194";
                var root = document.getElementById("root");
                var stage = root.querySelector(".sst-stage");
                var fillPath = root.querySelector(".sst-fill");
                var strokePath = root.querySelector(".sst-stroke");
                var vars =
                  window.__mpHost && window.__mpHost.getVariables
                    ? window.__mpHost.getVariables()
                    : {};
    
                var suppliedPath = vars.path == null ? DEFAULT_PATH : String(vars.path).trim();
                var pathData = suppliedPath || DEFAULT_PATH;
                var widthValue = vars.stroke_width;
                var strokeWidth = Number.isFinite(widthValue)
                  ? Math.max(2, Math.min(32, widthValue))
                  : 12;
                var accentColors = {
                  green: "var(--brand, var(--main))",
                  blue: "var(--accent, var(--main))",
                  violet: "var(--accent-2, var(--main))",
                };
                var accent = Object.prototype.hasOwnProperty.call(accentColors, vars.accent)
                  ? vars.accent
                  : "green";
                var exit = vars.exit === "fade" || vars.exit === "up" ? vars.exit : "none";
    
                root.style.setProperty("--sst-accent", accentColors[accent]);
                fillPath.setAttribute("d", pathData);
                strokePath.setAttribute("d", pathData);
                strokePath.setAttribute("stroke-width", String(strokeWidth));
                stage.setAttribute("aria-label", "Authored SVG path tracing from start to finish");
    
                var pathLength = strokePath.getTotalLength();
                strokePath.style.strokeDasharray = pathLength + " " + pathLength;
                strokePath.style.strokeDashoffset = String(pathLength);
    
                // A trailing close command is the single owner of fill behavior.
                // Open signatures and waves never receive an implied closing fill.
                var fillEnabled = /[zZ]\s*$/.test(pathData);
    
                var IN_BASE = 1.85;
                var OUT_BASE = exit === "none" ? 0 : 0.45;
                var DRAW_SHARE = 0.84;
                var duration = Math.max(0.001, parseFloat(root.dataset.duration || "3.5"));
                var fixedTotal = Math.max(0.001, IN_BASE + OUT_BASE);
                var phaseScale = duration < fixedTotal ? duration / fixedTotal : 1;
                var IN = IN_BASE * phaseScale;
                var OUT = OUT_BASE * phaseScale;
                var DRAW = IN * DRAW_SHARE;
                var FILL = IN - DRAW;
                var HOLD = Math.max(0, duration - IN - OUT);
                var HOLD_START = IN;
                var OUT_START = IN + HOLD;
    
                var tl = gsap.timeline({ paused: true });
    
                // IN: the path measurement owns both dash values, so every authored
                // path draws exactly once regardless of its geometry.
                tl.to(stage, { opacity: 1, duration: Math.min(0.28, DRAW), ease: "power2.out" }, 0);
                tl.to(strokePath, { strokeDashoffset: 0, duration: DRAW, ease: "sine.inOut" }, 0);
    
                if (fillEnabled) {
                  tl.to(fillPath, { opacity: 0.16, duration: FILL, ease: "power2.out" }, DRAW);
                }
    
                // HOLD: one finite drift cycle keeps longer mounts alive.
                if (HOLD > 0) {
                  tl.to(
                    stage,
                    {
                      y: "-0.7cqh",
                      duration: HOLD / 2,
                      ease: "sine.inOut",
                      yoyo: true,
                      repeat: 1,
                    },
                    HOLD_START,
                  );
                }
    
                // OUT: optional departure; exit none holds until the frame cuts.
                if (exit === "up") {
                  tl.to(
                    stage,
                    { opacity: 0, y: "-2.4cqh", duration: OUT, ease: "power2.in" },
                    OUT_START,
                  );
                } else if (exit === "fade") {
                  tl.to(stage, { opacity: 0, duration: OUT, ease: "power2.in" }, OUT_START);
                }
    
                tl.seek(0);
                window.__timelines = window.__timelines || {};
                window.__timelines["svg-stroke-trace"] = tl;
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
  P.define("svg-stroke-trace", {"at":0,"duration":null,"motion":null,"exit":false,"stroke_width":12,"accent":"green","item_exit":"none","path":"M 92 328 C 178 142 292 138 366 276 C 430 396 500 414 558 262 C 622 94 724 112 786 274 C 836 406 894 376 930 194"}, (tl, target, v) => {
    const root = P.one(target, "svg-stroke-trace");
    P.oneOf("svg-stroke-trace", "accent", v.accent, ["green","blue","violet"]);
    P.oneOf("svg-stroke-trace", "item_exit", v.item_exit, ["none","fade","up"]);
    if (v.stroke_width != null) P.num("svg-stroke-trace", "stroke_width", v.stroke_width, 2, 32);
    const p = P.plan(v, NATURAL, { hold: 0 });
    if (root.dataset.mpCat) throw new Error("E_PRIM_TARGET svg-stroke-trace: the target is already mounted");
    root.dataset.mpCat = "svg-stroke-trace";
    root.classList.add(ROOT);
    const W = root.offsetWidth || P.tokenPx(root, "w") || 1920, H = root.offsetHeight || P.tokenPx(root, "h") || 1080;
    const s = Math.min(W, H) / 1080, doc = root.ownerDocument;
    const wrap = P.el("div", "mp-cw", root);
    wrap.style.width = W / s + "px"; wrap.style.height = H / s + "px"; wrap.style.transform = "scale(" + s + ")";
    const stage = P.el("div", "mp-cr", wrap);
    stage.id = ROOT_ID;
    for (const k of Object.keys(ATTRS)) stage.setAttribute(k, ATTRS[k]);
    stage.innerHTML = MARKUP;
    const vars = { "stroke_width": v.stroke_width, "accent": v.accent, "exit": v.item_exit, "path": v.path };
    const timelines = {};
    const own = { __timelines: timelines, __mpHost: { getVariables: () => vars } };
    const fake = new Proxy(window, {
      get: (t, k) => { if (k in own) return own[k]; const x = window[k]; return typeof x === "function" && !/^[A-Z]/.test(String(k)) ? x.bind(window) : x; },
      set: (t, k, x) => { own[k] = x; if (k === "__timelines") Object.assign(timelines, x); return true; },
      has: (t, k) => k in own || k in window,
    });
    P.afterFonts(() => {
      try { item(scoped(stage, doc), fake); } catch (e) { throw new Error("E_PRIM_ITEM svg-stroke-trace: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
      try {
      const kids = Object.keys(timelines).map((n) => timelines[n]);
      if (!kids.length) throw new Error("E_PRIM_PART svg-stroke-trace: the item registered no timeline");
      for (const kid of kids) {
        kid.paused(false);
        const dur = kid.duration();
        if (p.k < 1 && dur > 0) kid.timeScale(dur / Math.max(P.frames(1), P.q(dur * p.k)));
        tl.add(kid, p.at);
      }
      } catch (e) { throw new Error("E_PRIM_MOUNT svg-stroke-trace: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
    });
    P.exitFade(tl, p, [root]);
    return p.result;
  });
})(window.MosioPrims);
