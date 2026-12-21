(function (P) {
  "use strict";
  // Converted from a permissively licensed catalogue item (see primitive.json "source"). The item runs unchanged in a stage
  // whose short side is 1080 px, scaled to the target; its own timeline is nested into yours and time-scaled when the slot is
  // shorter than the item (a longer slot holds the last frame). Colours are theme tokens, fonts are the theme font.
  const ROOT = "mp-c-headline-slam";
  const NATURAL = 3.5;
  const MARKUP = "<div id=\"headline-slam-clip\" class=\"hs-clip clip\" data-start=\"0\" data-duration=\"3.5\" data-track-index=\"0\" > <div class=\"hs-stage\"> <div class=\"hs-headline\" role=\"heading\" aria-level=\"1\"></div> </div> </div>";
  const ATTRS = {"data-composition-id":"headline-slam","data-duration":"3.5","data-fps":"30"};
  const ROOT_ID = "root";
  function item(document, window) {
    
              (function () {
                "use strict";
    
                var root = document.getElementById("root");
                var stage = root.querySelector(".hs-stage");
                var headline = root.querySelector(".hs-headline");
                var vars =
                  window.__mpHost && window.__mpHost.getVariables
                    ? window.__mpHost.getVariables()
                    : {};
    
                var text = vars.text == null ? "Ship it today" : String(vars.text);
                var indexValue = Number(vars.accent_word_index);
                var accentWordIndex = Number.isFinite(indexValue) ? Math.trunc(indexValue) : 1;
                var accentColors = {
                  green: "var(--brand, var(--main))",
                  blue: "var(--accent, var(--main))",
                  violet: "var(--accent-2, var(--main))",
                };
                var accent = Object.prototype.hasOwnProperty.call(accentColors, vars.accent)
                  ? vars.accent
                  : "green";
                var shadow = !(vars.shadow === false || vars.shadow === "false");
                var words = text.trim() === "" ? [] : text.trim().split(/\s+/);
    
                root.style.setProperty("--hs-accent", accentColors[accent]);
                headline.classList.toggle("hs-shadow", shadow);
                headline.setAttribute("aria-label", text);
    
                words.forEach(function (word, index) {
                  var span = document.createElement("span");
                  span.className = index === accentWordIndex ? "hs-word hs-word-accent" : "hs-word";
                  span.textContent = word;
                  span.setAttribute("aria-hidden", "true");
                  headline.appendChild(span);
                });
    
                // Deterministic fit from character count: DOM measurement is zero at
                // mount time (the template is not laid out yet), so it never fires.
                // 0.62 approximates the average glyph/em width of the bold face; the
                // 56cqw rest-state cap keeps the 1.6x overshoot peak inside 90cqw.
                var approxWidthCqw = text.length * 10.5 * 0.62;
                if (approxWidthCqw > 56) {
                  var fitted = Math.max(3.5, 56 / (text.length * 0.62));
                  root.style.setProperty("--hs-font-size", fitted.toFixed(2) + "cqw");
                }
    
                var IN_BASE = 0.72;
                var OUT_BASE = 0.46;
                var LAND_AT_BASE = 0.58;
                var SHAKE_FRAME_BASE = 1 / 30;
                var duration = Math.max(0.001, parseFloat(root.dataset.duration || "3.5"));
                var baseTotal = IN_BASE + OUT_BASE;
                var envelopeScale = duration < baseTotal ? duration / baseTotal : 1;
                var IN = IN_BASE * envelopeScale;
                var OUT = OUT_BASE * envelopeScale;
                var LAND_AT = LAND_AT_BASE * envelopeScale;
                var SHAKE_FRAME = SHAKE_FRAME_BASE * envelopeScale;
                var HOLD = Math.max(0, duration - IN - OUT);
                var HOLD_START = IN;
                var OUT_START = IN + HOLD;
    
                var tl = gsap.timeline({ paused: true });
    
                tl.fromTo(
                  headline,
                  { scale: 1.6, opacity: 0, y: 0 },
                  { scale: 1, opacity: 1, y: 0, duration: LAND_AT, ease: "expo.out" },
                  0,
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
    
                if (HOLD > 0) {
                  tl.fromTo(
                    headline,
                    { y: 0 },
                    {
                      y: "-0.55cqh",
                      duration: HOLD / 2,
                      ease: "sine.inOut",
                      yoyo: true,
                      repeat: 1,
                      immediateRender: false,
                    },
                    HOLD_START,
                  );
                }
    
                tl.to(headline, { y: "-120cqh", duration: OUT, ease: "power4.in" }, OUT_START);
    
                tl.seek(0);
                window.__timelines = window.__timelines || {};
                window.__timelines["headline-slam"] = tl;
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
  P.define("headline-slam", {"at":0,"duration":null,"motion":null,"exit":false,"accent_word_index":1,"accent":"green","shadow":true,"text":"Ship it today"}, (tl, target, v) => {
    const root = P.one(target, "headline-slam");
    P.oneOf("headline-slam", "accent", v.accent, ["green","blue","violet"]);
    if (v.accent_word_index != null) P.num("headline-slam", "accent_word_index", v.accent_word_index, -1000000, 1000000);
    const p = P.plan(v, NATURAL, { hold: 0 });
    if (root.dataset.mpCat) throw new Error("E_PRIM_TARGET headline-slam: the target is already mounted");
    root.dataset.mpCat = "headline-slam";
    root.classList.add(ROOT);
    const W = root.offsetWidth || P.tokenPx(root, "w") || 1920, H = root.offsetHeight || P.tokenPx(root, "h") || 1080;
    const s = Math.min(W, H) / 1080, doc = root.ownerDocument;
    const wrap = P.el("div", "mp-cw", root);
    wrap.style.width = W / s + "px"; wrap.style.height = H / s + "px"; wrap.style.transform = "scale(" + s + ")";
    const stage = P.el("div", "mp-cr", wrap);
    stage.id = ROOT_ID;
    for (const k of Object.keys(ATTRS)) stage.setAttribute(k, ATTRS[k]);
    stage.innerHTML = MARKUP;
    const vars = { "accent_word_index": v.accent_word_index, "accent": v.accent, "shadow": v.shadow, "text": v.text };
    const timelines = {};
    const own = { __timelines: timelines, __mpHost: { getVariables: () => vars } };
    const fake = new Proxy(window, {
      get: (t, k) => { if (k in own) return own[k]; const x = window[k]; return typeof x === "function" && !/^[A-Z]/.test(String(k)) ? x.bind(window) : x; },
      set: (t, k, x) => { own[k] = x; if (k === "__timelines") Object.assign(timelines, x); return true; },
      has: (t, k) => k in own || k in window,
    });
    P.afterFonts(() => {
      try { item(scoped(stage, doc), fake); } catch (e) { throw new Error("E_PRIM_ITEM headline-slam: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
      try {
      const kids = Object.keys(timelines).map((n) => timelines[n]);
      if (!kids.length) throw new Error("E_PRIM_PART headline-slam: the item registered no timeline");
      for (const kid of kids) {
        kid.paused(false);
        const dur = kid.duration();
        if (p.k < 1 && dur > 0) kid.timeScale(dur / Math.max(P.frames(1), P.q(dur * p.k)));
        tl.add(kid, p.at);
      }
      } catch (e) { throw new Error("E_PRIM_MOUNT headline-slam: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
    });
    P.exitFade(tl, p, [root]);
    return p.result;
  });
})(window.MosioPrims);
