(function (P) {
  "use strict";
  // Converted from a permissively licensed catalogue item (see primitive.json "source"). The item runs unchanged in a stage
  // whose short side is 1080 px, scaled to the target; its own timeline is nested into yours and time-scaled when the slot is
  // shorter than the item (a longer slot holds the last frame). Colours are theme tokens, fonts are the theme font.
  const ROOT = "mp-c-type-match-cut";
  const NATURAL = 4;
  const MARKUP = "<div id=\"type-match-cut-clip\" class=\"tmc-clip clip\" data-start=\"0\" data-duration=\"4\" data-track-index=\"0\" > <section class=\"tmc-panel\" aria-label=\"Incoming editor scene\"> <div class=\"tmc-editor\"> <div class=\"tmc-toolbar\"> <span class=\"tmc-mark\" aria-hidden=\"true\"></span> <span class=\"tmc-title\">New editor</span> <span class=\"tmc-status\">Ready</span> </div> <div class=\"tmc-sidebar\" aria-hidden=\"true\"> <span class=\"tmc-nav\"></span> <span class=\"tmc-nav\"></span> <span class=\"tmc-nav\"></span> </div> <div class=\"tmc-canvas\"> <div class=\"tmc-preview\"> <span class=\"tmc-play\" aria-hidden=\"true\">▶</span> </div> </div> </div> </section> <div class=\"tmc-copy\" role=\"heading\" aria-level=\"1\"> <span class=\"tmc-half tmc-top\" aria-hidden=\"true\"></span> <span class=\"tmc-half tmc-bottom\" aria-hidden=\"true\"></span> </div> </div>";
  const ATTRS = {"data-composition-id":"type-match-cut","data-duration":"4","data-fps":"30"};
  const ROOT_ID = "root";
  function item(document, window) {
    
              (function () {
                "use strict";
    
                var root = document.getElementById("root");
                var panel = root.querySelector(".tmc-panel");
                var copy = root.querySelector(".tmc-copy");
                var topWords = root.querySelector(".tmc-top");
                var bottomWords = root.querySelector(".tmc-bottom");
                var vars =
                  window.__mpHost && window.__mpHost.getVariables
                    ? window.__mpHost.getVariables()
                    : {};
    
                var text = vars.text == null ? "Meet the new editor" : String(vars.text);
                var accentName =
                  vars.accent === "blue" || vars.accent === "violet" ? vars.accent : "green";
                var accents = { green: "var(--main)", blue: "var(--main)", violet: "var(--main)" };
                var words = text.trim() === "" ? [""] : text.trim().split(/\s+/);
                var splitAt = Math.ceil(words.length / 2);
                var topText = words.slice(0, splitAt).join(" ");
                var bottomText = words.slice(splitAt).join(" ");
    
                root.style.setProperty("--tmc-accent", accents[accentName]);
                copy.setAttribute("aria-label", text);
                topWords.textContent = topText;
                bottomWords.textContent = bottomText;
    
                // Deterministic fit from character count. Layout measurement is
                // zero while the mounted template is being constructed, so each
                // half is sized against its authored 40cqw box instead. One em per
                // character is the conservative ceiling, so even wide glyph runs
                // remain inside the box.
                var longestHalf = Math.max(1, topText.length, bottomText.length);
                var fittedSize = Math.min(10.5, 40 / longestHalf);
                root.style.setProperty("--tmc-font-size", fittedSize.toFixed(2) + "cqw");
    
                var IN_BASE = 1.05;
                var OUT_BASE = 1.15;
                var SPLIT_AT_BASE = 0.14;
                var SPLIT_DURATION_BASE = 0.58;
                var PANEL_AT_BASE = 0.58;
                var PANEL_DURATION_BASE = 0.47;
                var duration = Math.max(0.001, parseFloat(root.dataset.duration || "4"));
                var fixedTotal = IN_BASE + OUT_BASE;
                var phaseScale = duration < fixedTotal ? duration / fixedTotal : 1;
                var IN = IN_BASE * phaseScale;
                var OUT = OUT_BASE * phaseScale;
                var SPLIT_AT = SPLIT_AT_BASE * phaseScale;
                var SPLIT_DURATION = SPLIT_DURATION_BASE * phaseScale;
                var PANEL_AT = PANEL_AT_BASE * phaseScale;
                var PANEL_DURATION = PANEL_DURATION_BASE * phaseScale;
                var HOLD = Math.max(0, duration - IN - OUT);
                var HOLD_START = IN;
                var OUT_START = IN + HOLD;
                var ARC_FIRST = OUT * 0.42;
                var ARC_SECOND = OUT - ARC_FIRST;
    
                var tl = gsap.timeline({ paused: true });
    
                tl.set(panel, { scaleX: 0.02, scaleY: 0.02, borderRadius: "12cqmin" }, 0);
                tl.set(topWords, { x: 0, y: 0 }, 0);
                tl.set(bottomWords, { x: 0, y: 0 }, 0);
    
                tl.to(
                  topWords,
                  { y: "-20cqh", duration: SPLIT_DURATION, ease: "power3.out" },
                  SPLIT_AT,
                );
                tl.to(
                  bottomWords,
                  { y: "20cqh", duration: SPLIT_DURATION, ease: "power3.out" },
                  SPLIT_AT,
                );
                tl.to(
                  panel,
                  {
                    scaleX: 0.46,
                    scaleY: 0.14,
                    borderRadius: "6cqmin",
                    duration: PANEL_DURATION,
                    ease: "power3.out",
                  },
                  PANEL_AT,
                );
    
                if (HOLD > 0) {
                  tl.to(
                    panel,
                    {
                      scaleX: 0.47,
                      scaleY: 0.145,
                      duration: HOLD / 2,
                      ease: "sine.inOut",
                      yoyo: true,
                      repeat: 1,
                    },
                    HOLD_START,
                  );
                }
    
                tl.to(
                  panel,
                  {
                    scaleX: 1,
                    scaleY: 1,
                    borderRadius: 0,
                    duration: OUT,
                    ease: "power4.out",
                  },
                  OUT_START,
                );
    
                // Two authored segments create an arc instead of a straight exit.
                tl.to(
                  topWords,
                  { x: "3cqw", y: "-42cqh", duration: ARC_FIRST, ease: "power2.in" },
                  OUT_START,
                );
                tl.to(
                  topWords,
                  {
                    x: "-5cqw",
                    y: "-125cqh",
                    duration: ARC_SECOND,
                    ease: "power2.in",
                  },
                  OUT_START + ARC_FIRST,
                );
                tl.to(
                  bottomWords,
                  { x: "-3cqw", y: "42cqh", duration: ARC_FIRST, ease: "power2.in" },
                  OUT_START,
                );
                tl.to(
                  bottomWords,
                  {
                    x: "5cqw",
                    y: "125cqh",
                    duration: ARC_SECOND,
                    ease: "power2.in",
                  },
                  OUT_START + ARC_FIRST,
                );
    
                tl.seek(0);
                window.__timelines = window.__timelines || {};
                window.__timelines["type-match-cut"] = tl;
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
  P.define("type-match-cut", {"at":0,"duration":null,"motion":null,"exit":false,"accent":"green","text":"Meet the new editor"}, (tl, target, v) => {
    const root = P.one(target, "type-match-cut");
    P.oneOf("type-match-cut", "accent", v.accent, ["green","blue","violet"]);
    const p = P.plan(v, NATURAL, { hold: 0 });
    if (root.dataset.mpCat) throw new Error("E_PRIM_TARGET type-match-cut: the target is already mounted");
    root.dataset.mpCat = "type-match-cut";
    root.classList.add(ROOT);
    const W = root.offsetWidth || P.tokenPx(root, "w") || 1920, H = root.offsetHeight || P.tokenPx(root, "h") || 1080;
    const s = Math.min(W, H) / 1080, doc = root.ownerDocument;
    const wrap = P.el("div", "mp-cw", root);
    wrap.style.width = W / s + "px"; wrap.style.height = H / s + "px"; wrap.style.transform = "scale(" + s + ")";
    const stage = P.el("div", "mp-cr", wrap);
    stage.id = ROOT_ID;
    for (const k of Object.keys(ATTRS)) stage.setAttribute(k, ATTRS[k]);
    stage.innerHTML = MARKUP;
    const vars = { "accent": v.accent, "text": v.text };
    const timelines = {};
    const own = { __timelines: timelines, __mpHost: { getVariables: () => vars } };
    const fake = new Proxy(window, {
      get: (t, k) => { if (k in own) return own[k]; const x = window[k]; return typeof x === "function" && !/^[A-Z]/.test(String(k)) ? x.bind(window) : x; },
      set: (t, k, x) => { own[k] = x; if (k === "__timelines") Object.assign(timelines, x); return true; },
      has: (t, k) => k in own || k in window,
    });
    P.afterFonts(() => {
      try { item(scoped(stage, doc), fake); } catch (e) { throw new Error("E_PRIM_ITEM type-match-cut: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
      try {
      const kids = Object.keys(timelines).map((n) => timelines[n]);
      if (!kids.length) throw new Error("E_PRIM_PART type-match-cut: the item registered no timeline");
      for (const kid of kids) {
        kid.paused(false);
        const dur = kid.duration();
        if (p.k < 1 && dur > 0) kid.timeScale(dur / Math.max(P.frames(1), P.q(dur * p.k)));
        tl.add(kid, p.at);
      }
      } catch (e) { throw new Error("E_PRIM_MOUNT type-match-cut: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
    });
    P.exitFade(tl, p, [root]);
    return p.result;
  });
})(window.MosioPrims);
