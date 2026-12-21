(function (P) {
  "use strict";
  // Converted from a permissively licensed catalogue item (see primitive.json "source"). The item runs unchanged in a stage
  // whose short side is 1080 px, scaled to the target; its own timeline is nested into yours and time-scaled when the slot is
  // shorter than the item (a longer slot holds the last frame). Colours are theme tokens, fonts are the theme font.
  const ROOT = "mp-c-ticker-takeover";
  const NATURAL = 4.5;
  const MARKUP = "<div id=\"ticker-takeover-clip\" class=\"tt-clip clip\" data-start=\"0\" data-duration=\"4.5\" data-track-index=\"0\" > <div class=\"tt-ticker\"> <div class=\"tt-label\">signal</div> <div class=\"tt-window\"> <div class=\"tt-reel\"></div> </div> <div class=\"tt-flash\" aria-hidden=\"true\"></div> </div> <div class=\"tt-headline\"></div> </div>";
  const ATTRS = {"data-composition-id":"ticker-takeover","data-duration":"4.5","data-fps":"30"};
  const ROOT_ID = "root";
  function item(document, window) {
    
              (function () {
                "use strict";
    
                var root = document.getElementById("root");
                var ticker = root.querySelector(".tt-ticker");
                var reel = root.querySelector(".tt-reel");
                var flash = root.querySelector(".tt-flash");
                var headline = root.querySelector(".tt-headline");
                var vars =
                  window.__mpHost && window.__mpHost.getVariables
                    ? window.__mpHost.getVariables()
                    : {};
    
                var defaultOptions = ["faster", "smarter", "together", "everywhere"];
                var finalWord = vars.final_word == null ? "together" : String(vars.final_word).trim();
                if (!finalWord) finalWord = "together";
    
                var rawOptions = vars.options == null ? defaultOptions.join(",") : String(vars.options);
                var candidates = rawOptions
                  .split(",")
                  .map(function (word) {
                    return word.trim();
                  })
                  .filter(Boolean);
                var options = [];
                var finalKey = finalWord.toLowerCase();
    
                function addOption(word) {
                  var normalized = word.toLowerCase();
                  var isFinal = normalized === finalKey;
                  var isDuplicate = options.some(function (option) {
                    return option.toLowerCase() === normalized;
                  });
                  if (!isFinal && !isDuplicate && options.length < 5) options.push(word);
                }
    
                candidates.forEach(addOption);
                defaultOptions.forEach(function (word) {
                  if (options.length < 3) addOption(word);
                });
                options.push(finalWord);
    
                options.forEach(function (word) {
                  var item = document.createElement("span");
                  item.className = "tt-item";
                  item.textContent = word;
                  reel.appendChild(item);
                });
    
                var finalItem = reel.lastElementChild;
                var accentColors = {
                  green: "var(--brand, var(--main))",
                  blue: "var(--accent, var(--main))",
                  violet: "var(--accent-2, var(--main))",
                };
                var accentName = Object.prototype.hasOwnProperty.call(accentColors, vars.accent)
                  ? vars.accent
                  : "green";
                var accentColor = accentColors[accentName];
    
                root.style.setProperty("--tt-accent", accentColor);
                headline.textContent = finalWord;
    
                var IN_BASE = 3.15;
                var OUT_BASE = 0.45;
                var duration = Math.max(0.001, parseFloat(root.dataset.duration || "4.5"));
                var envelopeScale = duration < IN_BASE + OUT_BASE ? duration / (IN_BASE + OUT_BASE) : 1;
                var IN = IN_BASE * envelopeScale;
                var OUT = OUT_BASE * envelopeScale;
                var HOLD = Math.max(0, duration - IN - OUT);
                var OUT_START = IN + HOLD;
    
                var TICKER_IN = 0.35 * envelopeScale;
                var ROLL_START = 0.32 * envelopeScale;
                var ACCEL_DURATION = 0.82 * envelopeScale;
                var DECEL_DURATION = 0.93 * envelopeScale;
                var LOCK_AT = ROLL_START + ACCEL_DURATION + DECEL_DURATION;
                var PROMOTE_AT = LOCK_AT + 0.18 * envelopeScale;
                var PROMOTE_DURATION = Math.max(0.001, IN - PROMOTE_AT);
                var finalOffset = -(options.length - 1) * 12;
                var accelOffset = finalOffset * 0.72;
    
                var tl = gsap.timeline({ paused: true });
    
                tl.fromTo(
                  ticker,
                  { opacity: 0, scale: 0.97 },
                  { opacity: 1, scale: 1, duration: TICKER_IN, ease: "power2.out" },
                  0,
                );
                tl.fromTo(
                  reel,
                  { y: "0cqh" },
                  { y: accelOffset + "cqh", duration: ACCEL_DURATION, ease: "power4.in" },
                  ROLL_START,
                );
                tl.to(
                  reel,
                  { y: finalOffset + "cqh", duration: DECEL_DURATION, ease: "power4.out" },
                  ROLL_START + ACCEL_DURATION,
                );
                tl.fromTo(
                  finalItem,
                  { scale: 1.14, color: accentColor },
                  { scale: 1, color: accentColor, duration: 0.3 * envelopeScale, ease: "expo.out" },
                  LOCK_AT,
                );
                tl.fromTo(
                  flash,
                  { opacity: 0.82 },
                  { opacity: 0, duration: 0.34 * envelopeScale, ease: "power2.out" },
                  LOCK_AT,
                );
                tl.fromTo(
                  headline,
                  { opacity: 0, scale: 0.22, y: "20cqh" },
                  {
                    opacity: 1,
                    scale: 1,
                    y: "0cqh",
                    duration: PROMOTE_DURATION,
                    ease: "power3.out",
                  },
                  PROMOTE_AT,
                );
                tl.to(
                  ticker,
                  { opacity: 0, scale: 0.96, duration: PROMOTE_DURATION * 0.68, ease: "power2.in" },
                  PROMOTE_AT,
                );
    
                if (HOLD > 0) {
                  tl.to(
                    headline,
                    { y: "-0.7cqh", duration: HOLD / 2, ease: "sine.inOut", yoyo: true, repeat: 1 },
                    IN,
                  );
                }
    
                tl.to(
                  headline,
                  { opacity: 0, y: "-3cqh", duration: OUT, ease: "power2.in" },
                  OUT_START,
                );
    
                tl.seek(0);
                window.__timelines = window.__timelines || {};
                window.__timelines["ticker-takeover"] = tl;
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
  P.define("ticker-takeover", {"at":0,"duration":null,"motion":null,"exit":false,"accent":"green","options":"faster,smarter,together,everywhere","final_word":"together"}, (tl, target, v) => {
    const root = P.one(target, "ticker-takeover");
    P.oneOf("ticker-takeover", "accent", v.accent, ["green","blue","violet"]);
    const p = P.plan(v, NATURAL, { hold: 0 });
    if (root.dataset.mpCat) throw new Error("E_PRIM_TARGET ticker-takeover: the target is already mounted");
    root.dataset.mpCat = "ticker-takeover";
    root.classList.add(ROOT);
    const W = root.offsetWidth || P.tokenPx(root, "w") || 1920, H = root.offsetHeight || P.tokenPx(root, "h") || 1080;
    const s = Math.min(W, H) / 1080, doc = root.ownerDocument;
    const wrap = P.el("div", "mp-cw", root);
    wrap.style.width = W / s + "px"; wrap.style.height = H / s + "px"; wrap.style.transform = "scale(" + s + ")";
    const stage = P.el("div", "mp-cr", wrap);
    stage.id = ROOT_ID;
    for (const k of Object.keys(ATTRS)) stage.setAttribute(k, ATTRS[k]);
    stage.innerHTML = MARKUP;
    const vars = { "accent": v.accent, "options": v.options, "final_word": v.final_word };
    const timelines = {};
    const own = { __timelines: timelines, __mpHost: { getVariables: () => vars } };
    const fake = new Proxy(window, {
      get: (t, k) => { if (k in own) return own[k]; const x = window[k]; return typeof x === "function" && !/^[A-Z]/.test(String(k)) ? x.bind(window) : x; },
      set: (t, k, x) => { own[k] = x; if (k === "__timelines") Object.assign(timelines, x); return true; },
      has: (t, k) => k in own || k in window,
    });
    P.afterFonts(() => {
      try { item(scoped(stage, doc), fake); } catch (e) { throw new Error("E_PRIM_ITEM ticker-takeover: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
      try {
      const kids = Object.keys(timelines).map((n) => timelines[n]);
      if (!kids.length) throw new Error("E_PRIM_PART ticker-takeover: the item registered no timeline");
      for (const kid of kids) {
        kid.paused(false);
        const dur = kid.duration();
        if (p.k < 1 && dur > 0) kid.timeScale(dur / Math.max(P.frames(1), P.q(dur * p.k)));
        tl.add(kid, p.at);
      }
      } catch (e) { throw new Error("E_PRIM_MOUNT ticker-takeover: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
    });
    P.exitFade(tl, p, [root]);
    return p.result;
  });
})(window.MosioPrims);
