(function (P) {
  "use strict";
  // Converted from a permissively licensed catalogue item (see primitive.json "source"). The item runs unchanged in a stage
  // whose short side is 1080 px, scaled to the target; its own timeline is nested into yours and time-scaled when the slot is
  // shorter than the item (a longer slot holds the last frame). Colours are theme tokens, fonts are the theme font.
  const ROOT = "mp-c-morph-swap";
  const NATURAL = 3.5;
  const MARKUP = "<div id=\"morph-swap-clip\" class=\"msw-clip clip\" data-start=\"0\" data-duration=\"3.5\" data-track-index=\"0\" > <div class=\"msw-stage\"> <section class=\"msw-panel msw-a\" aria-label=\"Outgoing panel\"> <div class=\"msw-slot\" data-slot=\"a\"> <div class=\"msw-card\" aria-hidden=\"true\"> <div class=\"msw-bar\"></div> <div class=\"msw-line\"></div> <div class=\"msw-line\"></div> <div class=\"msw-line\"></div> </div> </div> </section> <section class=\"msw-panel msw-b\" aria-label=\"Incoming panel\"> <div class=\"msw-slot\" data-slot=\"b\"> <div class=\"msw-card\" aria-hidden=\"true\"> <div class=\"msw-bar\"></div> <div class=\"msw-line\"></div> <div class=\"msw-line\"></div> <div class=\"msw-line\"></div> </div> </div> </section> </div> </div>";
  const ATTRS = {"data-composition-id":"morph-swap","data-duration":"3.5","data-fps":"30"};
  const ROOT_ID = "root";
  function item(document, window) {
    
              (function () {
                "use strict";
    
                var root = document.getElementById("root");
                // Literal id: mount flattening strips data-composition-id from the
                // live root before this timeline registers.
                var compositionId = "morph-swap";
                var stage = root.querySelector(".msw-stage");
                var panelA = root.querySelector(".msw-a");
                var panelB = root.querySelector(".msw-b");
    
                var vars =
                  window.__mpHost && window.__mpHost.getVariables
                    ? window.__mpHost.getVariables()
                    : {};
    
                var rawSwapAt = vars.swap_at == null ? 1.4 : Number(vars.swap_at);
                // INVARIANT: swap_at always clamps into the declared 0.1-8 range.
                var swapAt = Number.isFinite(rawSwapAt) ? Math.max(0.1, Math.min(8, rawSwapAt)) : 1.4;
                // INVARIANT: only condense | reshape reaches the timeline.
                var register = vars.register === "reshape" ? "reshape" : "condense";
                // Each enum choice routes to a DIFFERENT contract token so the
                // variable stays meaningful under a theme.
                var accentColors = {
                  green: "var(--brand, var(--main))",
                  blue: "var(--accent, var(--main))",
                  violet: "var(--accent-2, var(--main))",
                };
                var accent = Object.prototype.hasOwnProperty.call(accentColors, vars.accent)
                  ? vars.accent
                  : "green";
                // INVARIANT: only none | fade | up reaches the timeline.
                var exit = vars.exit === "fade" || vars.exit === "up" ? vars.exit : "none";
    
                root.style.setProperty("--msw-accent", accentColors[accent]);
    
                // RETIME RANGE: fixed IN and OUT scale together only when D is too
                // short. HOLD is the sole elastic phase. Never use timeScale().
                var STAGE_IN_BASE = 0.32;
                var SPAN_BASE = register === "condense" ? 0.75 : 1.05;
                var IN_BASE = swapAt + SPAN_BASE;
                var OUT_BASE = exit === "none" ? 0 : 0.5;
    
                var duration = Math.max(0.001, parseFloat(root.dataset.duration || "3.5"));
                var totalBase = IN_BASE + OUT_BASE;
                var scale = duration < totalBase ? duration / totalBase : 1;
                var IN = IN_BASE * scale;
                var OUT = OUT_BASE * scale;
                var STAGE_IN = Math.min(STAGE_IN_BASE * scale, IN);
                var SWAP = swapAt * scale;
                var SWAP_END = IN;
                var HOLD = Math.max(0, duration - (IN + OUT));
                var OUT_START = IN + HOLD;
    
                function fireSfx(id, t) {
                  root.dispatchEvent(
                    new CustomEvent("hf:sfx", { detail: { id: id, t: t }, bubbles: true }),
                  );
                }
    
                // Explicit both-endpoints state makes tl.seek(0) deterministic:
                // A fully present, B parked hidden at its pre-morph shape.
                gsap.set(stage, { opacity: 0, y: 0 });
                gsap.set(panelA, { scale: 1, scaleX: 1, scaleY: 1, autoAlpha: 1 });
                gsap.set(panelB, { scale: 1, scaleX: 1, scaleY: 1, autoAlpha: 0 });
    
                var tl = gsap.timeline({ paused: true });
    
                // IN part 1: the stage settles and A holds alone.
                tl.to(stage, { opacity: 1, duration: STAGE_IN, ease: "power2.out" }, 0);
    
                // IN part 2: the morph, both registers on the shared 50% 50% origin.
                if (register === "condense") {
                  // A condenses toward center as B scales up through the same
                  // silhouette, 0.15s overlap (flagship close morph).
                  tl.to(
                    panelA,
                    { scale: 0.72, autoAlpha: 0, duration: 0.35 * scale, ease: "power2.in" },
                    SWAP,
                  );
                  tl.fromTo(
                    panelB,
                    { scale: 0.72, autoAlpha: 0 },
                    {
                      scale: 1,
                      autoAlpha: 1,
                      duration: 0.55 * scale,
                      ease: "back.out(1.6)",
                      immediateRender: false,
                    },
                    SWAP + 0.2 * scale,
                  );
                } else {
                  // A reshapes its silhouette on scaleX/scaleY (NEVER width or
                  // height tweens) while fading; B picks up from the same
                  // mid-morph silhouette and relaxes to its natural shape.
                  tl.to(
                    panelA,
                    { scaleX: 0.68, scaleY: 1.34, duration: 0.6 * scale, ease: "power2.inOut" },
                    SWAP,
                  );
                  tl.to(
                    panelA,
                    { autoAlpha: 0, duration: 0.45 * scale, ease: "power1.in" },
                    SWAP + 0.15 * scale,
                  );
                  tl.fromTo(
                    panelB,
                    { scaleX: 0.68, scaleY: 1.34, autoAlpha: 0 },
                    {
                      scaleX: 1,
                      scaleY: 1,
                      autoAlpha: 1,
                      duration: 0.65 * scale,
                      ease: "power2.out",
                      immediateRender: false,
                    },
                    SWAP + 0.4 * scale,
                  );
                }
                tl.call(
                  function () {
                    fireSfx("morph-land-soft", SWAP_END);
                  },
                  [],
                  SWAP_END,
                );
    
                // HOLD: B dead-still at its natural shape.
    
                // OUT: only when the exit variable asks for one; exit none holds
                // the final frame (frame roots own transitions).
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
  P.define("morph-swap", {"at":0,"duration":null,"motion":null,"exit":false,"swap_at":1.4,"register":"condense","accent":"green","item_exit":"none"}, (tl, target, v) => {
    const root = P.one(target, "morph-swap");
    P.oneOf("morph-swap", "register", v.register, ["condense","reshape"]);
    P.oneOf("morph-swap", "accent", v.accent, ["green","blue","violet"]);
    P.oneOf("morph-swap", "item_exit", v.item_exit, ["none","fade","up"]);
    if (v.swap_at != null) P.num("morph-swap", "swap_at", v.swap_at, 0.1, 8);
    const p = P.plan(v, NATURAL, { hold: 0 });
    if (root.dataset.mpCat) throw new Error("E_PRIM_TARGET morph-swap: the target is already mounted");
    root.dataset.mpCat = "morph-swap";
    root.classList.add(ROOT);
    const W = root.offsetWidth || P.tokenPx(root, "w") || 1920, H = root.offsetHeight || P.tokenPx(root, "h") || 1080;
    const s = Math.min(W, H) / 1080, doc = root.ownerDocument;
    const wrap = P.el("div", "mp-cw", root);
    wrap.style.width = W / s + "px"; wrap.style.height = H / s + "px"; wrap.style.transform = "scale(" + s + ")";
    const stage = P.el("div", "mp-cr", wrap);
    stage.id = ROOT_ID;
    for (const k of Object.keys(ATTRS)) stage.setAttribute(k, ATTRS[k]);
    stage.innerHTML = MARKUP;
    const vars = { "swap_at": v.swap_at, "register": v.register, "accent": v.accent, "exit": v.item_exit };
    const timelines = {};
    const own = { __timelines: timelines, __mpHost: { getVariables: () => vars } };
    const fake = new Proxy(window, {
      get: (t, k) => { if (k in own) return own[k]; const x = window[k]; return typeof x === "function" && !/^[A-Z]/.test(String(k)) ? x.bind(window) : x; },
      set: (t, k, x) => { own[k] = x; if (k === "__timelines") Object.assign(timelines, x); return true; },
      has: (t, k) => k in own || k in window,
    });
    P.afterFonts(() => {
      try { item(scoped(stage, doc), fake); } catch (e) { throw new Error("E_PRIM_ITEM morph-swap: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
      try {
      const kids = Object.keys(timelines).map((n) => timelines[n]);
      if (!kids.length) throw new Error("E_PRIM_PART morph-swap: the item registered no timeline");
      for (const kid of kids) {
        kid.paused(false);
        const dur = kid.duration();
        if (p.k < 1 && dur > 0) kid.timeScale(dur / Math.max(P.frames(1), P.q(dur * p.k)));
        tl.add(kid, p.at);
      }
      } catch (e) { throw new Error("E_PRIM_MOUNT morph-swap: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
    });
    P.exitFade(tl, p, [root]);
    return p.result;
  });
})(window.MosioPrims);
