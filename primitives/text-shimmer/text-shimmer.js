(function (P) {
  "use strict";
  // Converted from a permissively licensed catalogue item (see primitive.json "source"). The item runs unchanged in a stage
  // whose short side is 1080 px, scaled to the target; its own timeline is nested into yours and time-scaled when the slot is
  // shorter than the item (a longer slot holds the last frame). Colours are theme tokens, fonts are the theme font.
  const ROOT = "mp-c-text-shimmer";
  const NATURAL = 3;
  const MARKUP = "<div id=\"text-shimmer-clip\" class=\"ts-clip clip\" data-start=\"0\" data-duration=\"3\" data-track-index=\"0\" > <span class=\"ts-headline\"></span> </div>";
  const ATTRS = {"data-composition-id":"text-shimmer","data-duration":"3","data-fps":"30"};
  const ROOT_ID = "root";
  function item(document, window) {
    
              (function () {
                "use strict";
    
                var root = document.getElementById("root");
                var headline = root.querySelector(".ts-headline");
                var vars =
                  window.__mpHost && window.__mpHost.getVariables
                    ? window.__mpHost.getVariables()
                    : {};
    
                var text = vars.text == null ? "Effortless" : String(vars.text);
                var accent = vars.accent === "blue" || vars.accent === "violet" ? vars.accent : "green";
                var accentTokens = {
                  green: "var(--brand, var(--main))",
                  blue: "var(--accent, var(--main))",
                  violet: "var(--accent-2, var(--main))",
                };
                var accentColor = accentTokens[accent];
                var sweepAtValue = vars.sweep_at;
                var sweepAt =
                  typeof sweepAtValue === "number" && Number.isFinite(sweepAtValue)
                    ? Math.max(0.2, Math.min(2, sweepAtValue))
                    : 1.2;
    
                headline.textContent = text;
                headline.style.setProperty("--ts-accent", accentColor);
    
                var SWEEP_BASE = 0.9;
                var durationValue = parseFloat(root.dataset.duration || "3");
                var duration = Number.isFinite(durationValue) ? Math.max(0.001, durationValue) : 3;
                var SWEEP = Math.min(SWEEP_BASE, duration);
                var SWEEP_START = Math.min(sweepAt, Math.max(0, duration - SWEEP));
                var IN = SWEEP_START + SWEEP;
                var HOLD = Math.max(0, duration - IN);
    
                var tl = gsap.timeline({ paused: true });
                tl.fromTo(
                  headline,
                  { backgroundPosition: "100% 50%" },
                  { backgroundPosition: "0% 50%", duration: SWEEP, ease: "sine.inOut" },
                  SWEEP_START,
                );
    
                if (HOLD > 0) {
                  tl.to(
                    headline,
                    { backgroundPosition: "4% 50%", duration: HOLD, ease: "sine.inOut" },
                    IN,
                  );
                }
    
                tl.seek(0);
                window.__timelines = window.__timelines || {};
                window.__timelines["text-shimmer"] = tl;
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
  P.define("text-shimmer", {"at":0,"duration":null,"motion":null,"exit":false,"accent":"green","sweep_at":1.2,"text":"Effortless"}, (tl, target, v) => {
    const root = P.one(target, "text-shimmer");
    P.oneOf("text-shimmer", "accent", v.accent, ["green","blue","violet"]);
    if (v.sweep_at != null) P.num("text-shimmer", "sweep_at", v.sweep_at, 0.2, 2);
    const p = P.plan(v, NATURAL, { hold: 0 });
    if (root.dataset.mpCat) throw new Error("E_PRIM_TARGET text-shimmer: the target is already mounted");
    root.dataset.mpCat = "text-shimmer";
    root.classList.add(ROOT);
    const W = root.offsetWidth || P.tokenPx(root, "w") || 1920, H = root.offsetHeight || P.tokenPx(root, "h") || 1080;
    const s = Math.min(W, H) / 1080, doc = root.ownerDocument;
    const wrap = P.el("div", "mp-cw", root);
    wrap.style.width = W / s + "px"; wrap.style.height = H / s + "px"; wrap.style.transform = "scale(" + s + ")";
    const stage = P.el("div", "mp-cr", wrap);
    stage.id = ROOT_ID;
    for (const k of Object.keys(ATTRS)) stage.setAttribute(k, ATTRS[k]);
    stage.innerHTML = MARKUP;
    const vars = { "accent": v.accent, "sweep_at": v.sweep_at, "text": v.text };
    const timelines = {};
    const own = { __timelines: timelines, __mpHost: { getVariables: () => vars } };
    const fake = new Proxy(window, {
      get: (t, k) => { if (k in own) return own[k]; const x = window[k]; return typeof x === "function" && !/^[A-Z]/.test(String(k)) ? x.bind(window) : x; },
      set: (t, k, x) => { own[k] = x; if (k === "__timelines") Object.assign(timelines, x); return true; },
      has: (t, k) => k in own || k in window,
    });
    P.afterFonts(() => {
      try { item(scoped(stage, doc), fake); } catch (e) { throw new Error("E_PRIM_ITEM text-shimmer: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
      try {
      const kids = Object.keys(timelines).map((n) => timelines[n]);
      if (!kids.length) throw new Error("E_PRIM_PART text-shimmer: the item registered no timeline");
      for (const kid of kids) {
        kid.paused(false);
        const dur = kid.duration();
        if (p.k < 1 && dur > 0) kid.timeScale(dur / Math.max(P.frames(1), P.q(dur * p.k)));
        tl.add(kid, p.at);
      }
      } catch (e) { throw new Error("E_PRIM_MOUNT text-shimmer: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
    });
    P.exitFade(tl, p, [root]);
    return p.result;
  });
})(window.MosioPrims);
