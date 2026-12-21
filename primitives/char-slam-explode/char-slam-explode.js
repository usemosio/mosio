(function (P) {
  "use strict";
  // Converted from a permissively licensed catalogue item (see primitive.json "source"). The item runs unchanged in a stage
  // whose short side is 1080 px, scaled to the target; its own timeline is nested into yours and time-scaled when the slot is
  // shorter than the item (a longer slot holds the last frame). Colours are theme tokens, fonts are the theme font.
  const ROOT = "mp-c-char-slam-explode";
  const NATURAL = 3.5;
  const MARKUP = "<div id=\"char-slam-explode-clip\" class=\"cse-clip clip\" data-start=\"0\" data-duration=\"3.5\" data-track-index=\"0\" > <div class=\"cse-stage\"> <div class=\"cse-headline\" role=\"heading\" aria-level=\"1\"></div> </div> </div>";
  const ATTRS = {"data-composition-id":"char-slam-explode","data-duration":"3.5","data-fps":"30"};
  const ROOT_ID = "root";
  function item(document, window) {
    
              (function () {
                "use strict";
    
                var root = document.getElementById("root");
                var stage = root.querySelector(".cse-stage");
                var headline = root.querySelector(".cse-headline");
                var vars =
                  window.__mpHost && window.__mpHost.getVariables
                    ? window.__mpHost.getVariables()
                    : {};
    
                var text = vars.text == null ? "Impact" : String(vars.text);
                var accentColors = {
                  green: "var(--brand, var(--main))",
                  blue: "var(--accent, var(--main))",
                  violet: "var(--accent-2, var(--main))",
                };
                var accent = Object.prototype.hasOwnProperty.call(accentColors, vars.accent)
                  ? vars.accent
                  : "green";
                var spread = vars.spread === "wild" ? "wild" : "tight";
                var spreadValues = {
                  tight: { x: 9, y: 10, rotation: 12 },
                  wild: { x: 17, y: 19, rotation: 22 },
                };
    
                root.style.setProperty("--cse-accent", accentColors[accent]);
                headline.setAttribute("aria-label", text);
    
                var characters = Array.from(text);
                characters.forEach(function (character, index) {
                  var glyph = document.createElement("span");
                  glyph.id = "char-slam-explode-glyph-" + index;
                  glyph.className = "cse-glyph";
                  glyph.textContent = /\s/.test(character) ? "\u00a0" : character;
                  glyph.setAttribute("aria-hidden", "true");
                  headline.appendChild(glyph);
                });
    
                // Conservative one-em-per-character fitting keeps any glyph mix
                // inside the 60cqw composed width. The height cap protects short,
                // wide mounts, while the surrounding clearance protects wild
                // scatter and the return overshoot.
                var fittedCqw = Math.min(13.5, 60 / Math.max(1, characters.length));
                root.style.setProperty(
                  "--cse-font-size",
                  "min(" + fittedCqw.toFixed(3) + "cqw, 27cqh)",
                );
    
                // Fixed-seed LCG table, generated at build time. Each row stores
                // normalized x, y, and rotation values. Long strings wrap the
                // authored table without introducing runtime randomness.
                var scatterTable = [
                  [-0.9, -0.038, 0.677],
                  [0.61, 0.716, -0.967],
                  [0.418, 0.575, 0.822],
                  [-0.76, -0.451, 0.944],
                  [-0.621, 0.579, -0.215],
                  [0.714, 0.437, -0.824],
                  [0.577, 0.567, 0.464],
                  [0.902, 0.346, 0.016],
                  [-0.526, 0.743, -0.275],
                  [-0.571, -0.353, 0.954],
                  [-0.666, 0.61, -0.075],
                  [-0.122, 0.875, -0.783],
                  [-0.141, 0.726, -0.659],
                  [0.606, -0.665, -0.713],
                  [-0.962, 0.131, 0.307],
                  [0.227, 0.813, -0.979],
                  [0.264, -0.754, -0.013],
                  [-0.4, 0.903, 0.573],
                  [0.393, 0.542, -0.992],
                  [0.884, -0.313, -0.834],
                  [-0.048, 0.707, -0.331],
                  [-0.766, 0.226, 0.567],
                  [0.207, 0.734, -0.714],
                  [-0.677, -0.614, 0.462],
                  [0.389, -0.542, -0.384],
                  [0.497, 0.716, 0.414],
                  [0.729, -0.59, -0.774],
                  [0.665, -0.061, -0.58],
                  [-0.758, -0.546, 0.364],
                  [0.113, 0.667, -0.202],
                  [0.963, 0.171, 0.47],
                  [0.662, -0.295, 0.912],
                  [0.555, 0.548, 0.952],
                  [-0.132, -0.677, 0.685],
                  [-0.758, 0.133, -0.469],
                  [-0.296, 0.697, 0.61],
                  [-0.27, 0.786, -0.677],
                  [-0.781, -0.478, -0.384],
                  [-0.216, -0.633, -0.949],
                  [0.721, -0.452, -0.62],
                  [-0.434, 0.816, 0.526],
                  [-0.794, 0.014, -0.971],
                  [-0.683, -0.158, 0.844],
                  [-0.914, 0.066, 0.396],
                  [0.157, -0.721, -0.188],
                  [0.662, -0.087, 0.573],
                  [-0.732, 0.651, -0.935],
                  [0.35, 0.605, 0.152],
                  [-0.317, -0.668, 0.206],
                  [0.139, 0.822, -0.11],
                  [-0.821, 0.464, 0.347],
                  [-0.668, -0.527, -0.879],
                  [-0.578, -0.444, 0.673],
                  [0.573, 0.744, 0.819],
                  [-0.52, -0.449, 0.256],
                  [-0.053, -0.703, 0.258],
                  [-0.646, 0.266, -0.551],
                  [-0.728, -0.448, -0.488],
                  [-0.547, -0.5, -0.099],
                  [0.714, 0.091, 0.084],
                  [-0.114, 0.764, -0.357],
                  [0.02, -0.706, -0.59],
                  [0.144, -0.947, -0.95],
                  [-0.851, 0.232, -0.445],
                ];
                var glyphs = Array.from(root.querySelectorAll(".cse-glyph"));
                var scatter = spreadValues[spread];
    
                glyphs.forEach(function (glyph, index) {
                  var values = scatterTable[index % scatterTable.length];
                  gsap.set(glyph, {
                    x: (values[0] * scatter.x).toFixed(3) + "cqw",
                    y: (values[1] * scatter.y).toFixed(3) + "cqh",
                    rotation: values[2] * scatter.rotation,
                    scale: 0.82,
                  });
                });
    
                var IN_BASE = 1.64;
                var OUT_BASE = 0.4;
                var RETURN_AT_BASE = 0.58;
                var RETURN_DURATION_BASE = 0.66;
                var STAGGER_BASE = 0.28;
                var LAND_AT_BASE = RETURN_AT_BASE + RETURN_DURATION_BASE + STAGGER_BASE;
                var SHAKE_FRAME_BASE = 1 / 30;
                var STILL_HOLD_BASE = 0.3;
                var duration = Math.max(0.001, parseFloat(root.dataset.duration || "3.5"));
                var baseTotal = IN_BASE + OUT_BASE;
                var envelopeScale = duration < baseTotal ? duration / baseTotal : 1;
                var IN = IN_BASE * envelopeScale;
                var OUT = OUT_BASE * envelopeScale;
                var RETURN_AT = RETURN_AT_BASE * envelopeScale;
                var RETURN_DURATION = RETURN_DURATION_BASE * envelopeScale;
                var STAGGER = STAGGER_BASE * envelopeScale;
                var LAND_AT = LAND_AT_BASE * envelopeScale;
                var SHAKE_FRAME = SHAKE_FRAME_BASE * envelopeScale;
                var HOLD = Math.max(0, duration - IN - OUT);
                var ACTIVE_HOLD = Math.max(0, HOLD - Math.min(STILL_HOLD_BASE, HOLD));
                var HOLD_START = IN;
                var OUT_START = IN + HOLD;
    
                var tl = gsap.timeline({ paused: true });
    
                tl.to(
                  glyphs,
                  {
                    x: 0,
                    y: 0,
                    rotation: 0,
                    scale: 1,
                    duration: RETURN_DURATION,
                    ease: "back.out(1.7)",
                    stagger: { amount: STAGGER, from: "center" },
                  },
                  RETURN_AT,
                );
    
                tl.to(
                  stage,
                  { x: "0.55cqw", y: "-0.3cqh", duration: SHAKE_FRAME, ease: "power2.out" },
                  LAND_AT,
                );
                tl.to(stage, {
                  x: "-0.38cqw",
                  y: "0.2cqh",
                  duration: SHAKE_FRAME,
                  ease: "power2.out",
                });
                tl.to(stage, { x: 0, y: 0, duration: SHAKE_FRAME, ease: "power2.out" });
    
                if (ACTIVE_HOLD > 0) {
                  tl.fromTo(
                    headline,
                    { y: 0 },
                    {
                      y: "-0.4cqh",
                      duration: ACTIVE_HOLD / 2,
                      ease: "sine.inOut",
                      yoyo: true,
                      repeat: 1,
                      immediateRender: false,
                    },
                    HOLD_START,
                  );
                }
    
                tl.to(
                  headline,
                  { opacity: 0, scale: 0.96, duration: OUT, ease: "power2.in" },
                  OUT_START,
                );
    
                tl.seek(0);
                window.__timelines = window.__timelines || {};
                window.__timelines["char-slam-explode"] = tl;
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
  P.define("char-slam-explode", {"at":0,"duration":null,"motion":null,"exit":false,"accent":"green","spread":"tight","text":"Impact"}, (tl, target, v) => {
    const root = P.one(target, "char-slam-explode");
    P.oneOf("char-slam-explode", "accent", v.accent, ["green","blue","violet"]);
    P.oneOf("char-slam-explode", "spread", v.spread, ["tight","wild"]);
    const p = P.plan(v, NATURAL, { hold: 0 });
    if (root.dataset.mpCat) throw new Error("E_PRIM_TARGET char-slam-explode: the target is already mounted");
    root.dataset.mpCat = "char-slam-explode";
    root.classList.add(ROOT);
    const W = root.offsetWidth || P.tokenPx(root, "w") || 1920, H = root.offsetHeight || P.tokenPx(root, "h") || 1080;
    const s = Math.min(W, H) / 1080, doc = root.ownerDocument;
    const wrap = P.el("div", "mp-cw", root);
    wrap.style.width = W / s + "px"; wrap.style.height = H / s + "px"; wrap.style.transform = "scale(" + s + ")";
    const stage = P.el("div", "mp-cr", wrap);
    stage.id = ROOT_ID;
    for (const k of Object.keys(ATTRS)) stage.setAttribute(k, ATTRS[k]);
    stage.innerHTML = MARKUP;
    const vars = { "accent": v.accent, "spread": v.spread, "text": v.text };
    const timelines = {};
    const own = { __timelines: timelines, __mpHost: { getVariables: () => vars } };
    const fake = new Proxy(window, {
      get: (t, k) => { if (k in own) return own[k]; const x = window[k]; return typeof x === "function" && !/^[A-Z]/.test(String(k)) ? x.bind(window) : x; },
      set: (t, k, x) => { own[k] = x; if (k === "__timelines") Object.assign(timelines, x); return true; },
      has: (t, k) => k in own || k in window,
    });
    P.afterFonts(() => {
      try { item(scoped(stage, doc), fake); } catch (e) { throw new Error("E_PRIM_ITEM char-slam-explode: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
      try {
      const kids = Object.keys(timelines).map((n) => timelines[n]);
      if (!kids.length) throw new Error("E_PRIM_PART char-slam-explode: the item registered no timeline");
      for (const kid of kids) {
        kid.paused(false);
        const dur = kid.duration();
        if (p.k < 1 && dur > 0) kid.timeScale(dur / Math.max(P.frames(1), P.q(dur * p.k)));
        tl.add(kid, p.at);
      }
      } catch (e) { throw new Error("E_PRIM_MOUNT char-slam-explode: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
    });
    P.exitFade(tl, p, [root]);
    return p.result;
  });
})(window.MosioPrims);
