(function (P) {
  "use strict";
  // Converted from a permissively licensed catalogue item (see primitive.json "source"). The item runs unchanged in a stage
  // whose short side is 1080 px, scaled to the target; its own timeline is nested into yours and time-scaled when the slot is
  // shorter than the item (a longer slot holds the last frame). Colours are theme tokens, fonts are the theme font.
  const ROOT = "mp-c-light-sweep-pass";
  const NATURAL = 4;
  const MARKUP = "<div id=\"light-sweep-pass-clip\" class=\"lsp-clip clip\" data-start=\"0\" data-duration=\"4\" data-track-index=\"0\" > <div class=\"lsp-stage\"> <div class=\"lsp-scene\" data-slot=\"scene\"> <div class=\"lsp-default\" aria-hidden=\"true\"> <div class=\"lsp-hero\" data-lit style=\"--lsp-x: 50\"> <div class=\"lsp-hero-bar\"></div> <div class=\"lsp-hero-line\"></div> <div class=\"lsp-hero-line\"></div> </div> <div class=\"lsp-row\"> <div class=\"lsp-card\" data-lit style=\"--lsp-x: 31\"> <div class=\"lsp-dot\"></div> <div class=\"lsp-line\"></div> <div class=\"lsp-line\"></div> </div> <div class=\"lsp-card\" data-lit style=\"--lsp-x: 50\"> <div class=\"lsp-dot\"></div> <div class=\"lsp-line\"></div> <div class=\"lsp-line\"></div> </div> <div class=\"lsp-card\" data-lit style=\"--lsp-x: 69\"> <div class=\"lsp-dot\"></div> <div class=\"lsp-line\"></div> <div class=\"lsp-line\"></div> </div> </div> </div> </div> <div class=\"lsp-ambient\" aria-hidden=\"true\"></div> <div class=\"lsp-band\" aria-hidden=\"true\"></div> </div> </div>";
  const ATTRS = {"data-composition-id":"light-sweep-pass","data-duration":"4","data-fps":"30"};
  const ROOT_ID = "root";
  function item(document, window) {
    
              (function () {
                "use strict";
    
                var root = document.getElementById("root");
                // Literal id: mount flattening strips data-composition-id from the
                // live root before this timeline registers.
                var compositionId = "light-sweep-pass";
                var stage = root.querySelector(".lsp-stage");
                var band = root.querySelector(".lsp-band");
    
                var vars =
                  window.__mpHost && window.__mpHost.getVariables
                    ? window.__mpHost.getVariables()
                    : {};
    
                function clampNumber(raw, fallback, min, max) {
                  var value = raw == null ? fallback : Number(raw);
                  if (!Number.isFinite(value)) return fallback;
                  return Math.max(min, Math.min(max, value));
                }
    
                var angle = clampNumber(vars.angle, 115, 60, 160);
                var sweepAt = clampNumber(vars.sweep_at, 0.9, 0, 8);
                var strength = vars.strength === "subtle" ? "subtle" : "standard";
                var accentTokens = {
                  green: "var(--brand, var(--main))",
                  blue: "var(--accent, var(--main))",
                  violet: "var(--accent-2, var(--main))",
                };
                var accent = Object.prototype.hasOwnProperty.call(accentTokens, vars.accent)
                  ? vars.accent
                  : "green";
                // The bundler mirrors composition variables as scoped CSS custom
                // props, so this unit's own accent variable can shadow the contract
                // --accent token ("blue" is a valid CSS color). When the shadow is
                // present, fall back to the literal contract value.
                var shadowedAccent = getComputedStyle(root).getPropertyValue("--accent").trim();
                if (
                  shadowedAccent === "green" ||
                  shadowedAccent === "blue" ||
                  shadowedAccent === "violet"
                ) {
                  accentTokens.blue = "var(--main)";
                }
                // INVARIANT: only none | fade | up reaches the timeline.
                var exit = vars.exit === "fade" || vars.exit === "up" ? vars.exit : "none";
    
                root.dataset.strength = strength;
                root.style.setProperty("--lsp-angle", String(angle));
                root.style.setProperty("--lsp-accent", accentTokens[accent]);
    
                // RETIME RANGE: fixed IN and OUT scale together only when D is
                // too short. HOLD is the sole elastic phase. Never timeScale().
                var SWEEP_BASE = 1.6;
                var SETTLE_BASE = 0.55;
                var STAGE_IN_BASE = 0.5;
                var IN_BASE = sweepAt + SWEEP_BASE + SETTLE_BASE;
                var OUT_BASE = exit === "none" ? 0 : 0.5;
    
                var duration = Math.max(0.001, parseFloat(root.dataset.duration || "4"));
                var totalBase = IN_BASE + OUT_BASE;
                var scale = duration < totalBase ? duration / totalBase : 1;
                var SWEEP = SWEEP_BASE * scale;
                var SETTLE = SETTLE_BASE * scale;
                var STAGE_IN = Math.min(STAGE_IN_BASE * scale, IN_BASE * scale);
                var SWEEP_AT = sweepAt * scale;
                var SWEEP_END = SWEEP_AT + SWEEP;
                var IN = IN_BASE * scale;
                var OUT = OUT_BASE * scale;
                var HOLD = Math.max(0, duration - (IN + OUT));
                var OUT_START = IN + HOLD;
    
                // The light's authored waypoints: parked off-frame left, fully
                // crossed off-frame right, then the resting key in the upper
                // third of the travel. All in --light-x units (frame percent).
                var LIGHT_START = -35;
                var LIGHT_CROSSED = 118;
                var LIGHT_REST = 62;
    
                function fireSfx(id, t) {
                  root.dispatchEvent(
                    new CustomEvent("hf:sfx", { detail: { id: id, t: t }, bubbles: true }),
                  );
                }
    
                // ONE proxy owns --light-x; every highlight, shadow, ambient
                // lift, and the band transform read it via calc in static CSS.
                var light = { x: LIGHT_START };
                function writeLight() {
                  root.style.setProperty("--light-x", light.x.toFixed(3));
                }
                writeLight();
    
                gsap.set(stage, { opacity: 0, y: "1.5cqh" });
                gsap.set(band, { autoAlpha: 0 });
    
                var tl = gsap.timeline({ paused: true });
    
                // IN: the scene settles first, then one confident crossing.
                tl.to(stage, { opacity: 1, y: "0cqh", duration: STAGE_IN, ease: "power2.out" }, 0);
                tl.fromTo(
                  light,
                  { x: LIGHT_START },
                  {
                    x: LIGHT_CROSSED,
                    duration: SWEEP,
                    ease: "sine.inOut",
                    onUpdate: writeLight,
                  },
                  SWEEP_AT,
                );
                tl.fromTo(
                  band,
                  { autoAlpha: 0 },
                  {
                    autoAlpha: 1,
                    duration: Math.min(0.3 * scale, SWEEP),
                    ease: "power1.out",
                    immediateRender: false,
                  },
                  SWEEP_AT,
                );
                tl.to(
                  band,
                  { autoAlpha: 0, duration: 0.35 * scale, ease: "power1.in" },
                  Math.max(SWEEP_AT, SWEEP_END - 0.35 * scale),
                );
    
                // The settle: the band is gone; the key light glides back to its
                // resting position and the per-element shading follows it there.
                tl.to(
                  light,
                  { x: LIGHT_REST, duration: SETTLE, ease: "power2.out", onUpdate: writeLight },
                  SWEEP_END,
                );
                tl.call(
                  function () {
                    fireSfx("light-settle-soft", IN);
                  },
                  [],
                  IN,
                );
    
                // HOLD: deliberately still under the settled key.
    
                // OUT: only when the exit variable asks for one.
                if (exit !== "none") {
                  tl.to(stage, { opacity: 0, duration: OUT, ease: "power2.in" }, OUT_START);
                  if (exit === "up") {
                    tl.to(stage, { y: "-6cqh", duration: OUT, ease: "power2.in" }, OUT_START);
                  }
                }
    
                tl.seek(0);
    
                window.__timelines = window.__timelines || {};
                window.__timelines[compositionId] = tl;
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
  P.define("light-sweep-pass", {"at":0,"duration":null,"motion":null,"exit":false,"angle":115,"sweep_at":0.9,"strength":"standard","accent":"green","item_exit":"none"}, (tl, target, v) => {
    const root = P.one(target, "light-sweep-pass");
    P.oneOf("light-sweep-pass", "strength", v.strength, ["subtle","standard"]);
    P.oneOf("light-sweep-pass", "accent", v.accent, ["green","blue","violet"]);
    P.oneOf("light-sweep-pass", "item_exit", v.item_exit, ["none","fade","up"]);
    if (v.angle != null) P.num("light-sweep-pass", "angle", v.angle, 60, 160);
    if (v.sweep_at != null) P.num("light-sweep-pass", "sweep_at", v.sweep_at, 0, 8);
    const p = P.plan(v, NATURAL, { hold: 0 });
    if (root.dataset.mpCat) throw new Error("E_PRIM_TARGET light-sweep-pass: the target is already mounted");
    root.dataset.mpCat = "light-sweep-pass";
    root.classList.add(ROOT);
    const W = root.offsetWidth || P.tokenPx(root, "w") || 1920, H = root.offsetHeight || P.tokenPx(root, "h") || 1080;
    const s = Math.min(W, H) / 1080, doc = root.ownerDocument;
    const wrap = P.el("div", "mp-cw", root);
    wrap.style.width = W / s + "px"; wrap.style.height = H / s + "px"; wrap.style.transform = "scale(" + s + ")";
    const stage = P.el("div", "mp-cr", wrap);
    stage.id = ROOT_ID;
    for (const k of Object.keys(ATTRS)) stage.setAttribute(k, ATTRS[k]);
    stage.innerHTML = MARKUP;
    const vars = { "angle": v.angle, "sweep_at": v.sweep_at, "strength": v.strength, "accent": v.accent, "exit": v.item_exit };
    const timelines = {};
    const own = { __timelines: timelines, __mpHost: { getVariables: () => vars } };
    const fake = new Proxy(window, {
      get: (t, k) => { if (k in own) return own[k]; const x = window[k]; return typeof x === "function" && !/^[A-Z]/.test(String(k)) ? x.bind(window) : x; },
      set: (t, k, x) => { own[k] = x; if (k === "__timelines") Object.assign(timelines, x); return true; },
      has: (t, k) => k in own || k in window,
    });
    P.afterFonts(() => {
      try { item(scoped(stage, doc), fake); } catch (e) { throw new Error("E_PRIM_ITEM light-sweep-pass: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
      try {
      const kids = Object.keys(timelines).map((n) => timelines[n]);
      if (!kids.length) throw new Error("E_PRIM_PART light-sweep-pass: the item registered no timeline");
      for (const kid of kids) {
        kid.paused(false);
        const dur = kid.duration();
        if (p.k < 1 && dur > 0) kid.timeScale(dur / Math.max(P.frames(1), P.q(dur * p.k)));
        tl.add(kid, p.at);
      }
      } catch (e) { throw new Error("E_PRIM_MOUNT light-sweep-pass: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
    });
    P.exitFade(tl, p, [root]);
    return p.result;
  });
})(window.MosioPrims);
