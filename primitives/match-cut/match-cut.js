(function (P) {
  "use strict";
  // Converted from a permissively licensed catalogue item (see primitive.json "source"). The item runs unchanged in a stage
  // whose short side is 1080 px, scaled to the target; its own timeline is nested into yours and time-scaled when the slot is
  // shorter than the item (a longer slot holds the last frame). Colours are theme tokens, fonts are the theme font.
  const ROOT = "mp-c-match-cut";
  const NATURAL = 4;
  const MARKUP = "<div id=\"match-cut-clip\" class=\"mc-clip clip\" data-start=\"0\" data-duration=\"4\" data-track-index=\"0\" > <div class=\"mc-shell\"> <section class=\"mc-scene mc-scene-a\" aria-label=\"Outgoing scene\"> <div class=\"mc-circle mc-circle-a\"> <span class=\"mc-label-a\"></span> </div> </section> <section class=\"mc-scene mc-scene-b\" aria-label=\"Incoming scene\"> <div class=\"mc-circle mc-circle-b\" aria-hidden=\"true\"> <span class=\"mc-check\"></span> </div> <div class=\"mc-copy-b\"> <span class=\"mc-kicker\">Match complete</span> <span class=\"mc-label-b\"></span> </div> </section> </div> </div>";
  const ATTRS = {"data-composition-id":"match-cut","data-duration":"4","data-fps":"30"};
  const ROOT_ID = "root";
  function item(document, window) {
    
              (function () {
                "use strict";
    
                var root = document.getElementById("root");
                var shell = root.querySelector(".mc-shell");
                var sceneA = root.querySelector(".mc-scene-a");
                var sceneB = root.querySelector(".mc-scene-b");
                var circleA = root.querySelector(".mc-circle-a");
                var circleB = root.querySelector(".mc-circle-b");
                var labelA = root.querySelector(".mc-label-a");
                var labelB = root.querySelector(".mc-label-b");
                var revealB = root.querySelectorAll(".mc-kicker, .mc-label-b");
                var vars =
                  window.__mpHost && window.__mpHost.getVariables
                    ? window.__mpHost.getVariables()
                    : {};
    
                var accentName =
                  vars.accent === "blue" || vars.accent === "violet" ? vars.accent : "green";
                var accents = { green: "var(--main)", blue: "var(--main)", violet: "var(--main)" };
                var labelAText = vars.label_a == null ? "Start" : String(vars.label_a);
                var labelBText = vars.label_b == null ? "Done" : String(vars.label_b);
    
                root.style.setProperty("--mc-accent", accents[accentName]);
                labelA.textContent = labelAText;
                labelB.textContent = labelBText;
    
                var IN_BASE = 2.35;
                var OUT_BASE = 0.5;
                var CUT_AT_BASE = 1.4;
                var A_APPROACH_BASE = 0.45;
                var B_SETTLE_BASE = 0.65;
                var COPY_DELAY_BASE = 0.1;
                var COPY_IN_BASE = 0.55;
    
                var duration = Math.max(0.001, parseFloat(root.dataset.duration || "4"));
                var envelopeBase = IN_BASE + OUT_BASE;
                var phaseScale = duration < envelopeBase ? duration / envelopeBase : 1;
                var IN = IN_BASE * phaseScale;
                var OUT = OUT_BASE * phaseScale;
                var CUT_AT = CUT_AT_BASE * phaseScale;
                var A_APPROACH = A_APPROACH_BASE * phaseScale;
                var B_SETTLE = B_SETTLE_BASE * phaseScale;
                var COPY_DELAY = COPY_DELAY_BASE * phaseScale;
                var COPY_IN = COPY_IN_BASE * phaseScale;
                var HOLD = Math.max(0, duration - IN - OUT);
                var HOLD_START = IN;
                var OUT_START = IN + HOLD;
    
                var tl = gsap.timeline({ paused: true });
    
                tl.set(shell, { opacity: 0 }, 0);
                tl.set(sceneA, { opacity: 1 }, 0);
                tl.set(sceneB, { opacity: 0 }, 0);
                tl.set(circleA, { scale: 0.54 }, 0);
                tl.set(circleB, { scale: 1, y: 0 }, 0);
                tl.set(revealB, { opacity: 0, y: "2.4cqh" }, 0);
    
                tl.to(shell, { opacity: 1, duration: Math.min(0.3, IN), ease: "power2.out" }, 0);
                tl.to(circleA, { scale: 0.64, duration: A_APPROACH, ease: "power3.out" }, 0);
                tl.to(
                  circleA,
                  {
                    scale: 1,
                    duration: Math.max(0, CUT_AT - A_APPROACH),
                    ease: "power4.in",
                  },
                  A_APPROACH,
                );
    
                // HARD CUT: both opacity states change at the exact same instant.
                tl.set(sceneA, { opacity: 0 }, CUT_AT);
                tl.set(sceneB, { opacity: 1 }, CUT_AT);
    
                // Scene B starts at the matching geometry and leaves the cut at
                // peak speed, then decelerates into its smaller resting pose.
                tl.to(circleB, { scale: 0.74, duration: B_SETTLE, ease: "power4.out" }, CUT_AT);
                tl.to(
                  revealB,
                  {
                    opacity: 1,
                    y: 0,
                    duration: COPY_IN,
                    stagger: 0.08 * phaseScale,
                    ease: "power3.out",
                  },
                  CUT_AT + COPY_DELAY,
                );
    
                if (HOLD > 0) {
                  tl.to(
                    circleB,
                    {
                      y: "-0.8cqh",
                      duration: HOLD / 2,
                      ease: "sine.inOut",
                      yoyo: true,
                      repeat: 1,
                    },
                    HOLD_START,
                  );
                }
    
                tl.to(shell, { opacity: 0, duration: OUT, ease: "power2.in" }, OUT_START);
    
                tl.seek(0);
                window.__timelines = window.__timelines || {};
                window.__timelines["match-cut"] = tl;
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
  P.define("match-cut", {"at":0,"duration":null,"motion":null,"exit":false,"accent":"green","label_a":"Start","label_b":"Done"}, (tl, target, v) => {
    const root = P.one(target, "match-cut");
    P.oneOf("match-cut", "accent", v.accent, ["green","blue","violet"]);
    const p = P.plan(v, NATURAL, { hold: 0 });
    if (root.dataset.mpCat) throw new Error("E_PRIM_TARGET match-cut: the target is already mounted");
    root.dataset.mpCat = "match-cut";
    root.classList.add(ROOT);
    const W = root.offsetWidth || P.tokenPx(root, "w") || 1920, H = root.offsetHeight || P.tokenPx(root, "h") || 1080;
    const s = Math.min(W, H) / 1080, doc = root.ownerDocument;
    const wrap = P.el("div", "mp-cw", root);
    wrap.style.width = W / s + "px"; wrap.style.height = H / s + "px"; wrap.style.transform = "scale(" + s + ")";
    const stage = P.el("div", "mp-cr", wrap);
    stage.id = ROOT_ID;
    for (const k of Object.keys(ATTRS)) stage.setAttribute(k, ATTRS[k]);
    stage.innerHTML = MARKUP;
    const vars = { "accent": v.accent, "label_a": v.label_a, "label_b": v.label_b };
    const timelines = {};
    const own = { __timelines: timelines, __mpHost: { getVariables: () => vars } };
    const fake = new Proxy(window, {
      get: (t, k) => { if (k in own) return own[k]; const x = window[k]; return typeof x === "function" && !/^[A-Z]/.test(String(k)) ? x.bind(window) : x; },
      set: (t, k, x) => { own[k] = x; if (k === "__timelines") Object.assign(timelines, x); return true; },
      has: (t, k) => k in own || k in window,
    });
    P.afterFonts(() => {
      try { item(scoped(stage, doc), fake); } catch (e) { throw new Error("E_PRIM_ITEM match-cut: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
      try {
      const kids = Object.keys(timelines).map((n) => timelines[n]);
      if (!kids.length) throw new Error("E_PRIM_PART match-cut: the item registered no timeline");
      for (const kid of kids) {
        kid.paused(false);
        const dur = kid.duration();
        if (p.k < 1 && dur > 0) kid.timeScale(dur / Math.max(P.frames(1), P.q(dur * p.k)));
        tl.add(kid, p.at);
      }
      } catch (e) { throw new Error("E_PRIM_MOUNT match-cut: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
    });
    P.exitFade(tl, p, [root]);
    return p.result;
  });
})(window.MosioPrims);
