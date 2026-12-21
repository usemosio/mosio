(function (P) {
  "use strict";
  // Converted from a permissively licensed catalogue item (see primitive.json "source"). The item runs unchanged in a stage
  // whose short side is 1080 px, scaled to the target; its own timeline is nested into yours and time-scaled when the slot is
  // shorter than the item (a longer slot holds the last frame). Colours are theme tokens, fonts are the theme font.
  const ROOT = "mp-c-beat-pulse-background";
  const NATURAL = 4;
  const MARKUP = "<div id=\"beat-pulse-background-clip\" class=\"bpb-clip clip\" data-start=\"0\" data-duration=\"4\" data-track-index=\"0\" > <div class=\"bpb-base\"></div> <div class=\"bpb-pulse\"></div> <div class=\"bpb-vignette\"></div> </div>";
  const ATTRS = {"data-composition-id":"beat-pulse-background","data-duration":"4","data-fps":"30"};
  const ROOT_ID = "root";
  function item(document, window) {
    
              (function () {
                "use strict";
    
                var root = document.getElementById("root");
                var pulse = root.querySelector(".bpb-pulse");
                var vars =
                  window.__mpHost && window.__mpHost.getVariables
                    ? window.__mpHost.getVariables()
                    : {};
    
                var accentTokens = {
                  green: "var(--brand, var(--main))",
                  blue: "var(--accent, var(--main))",
                  violet: "var(--accent-2, var(--main))",
                };
                var intensityLevels = {
                  subtle: { baseOpacity: 0.2, peakOpacity: 0.5, peakSaturation: 1.3 },
                  club: { baseOpacity: 0.26, peakOpacity: 0.72, peakSaturation: 1.65 },
                };
                var accent = Object.prototype.hasOwnProperty.call(accentTokens, vars.accent)
                  ? vars.accent
                  : "green";
                var intensity = vars.intensity === "club" ? "club" : "subtle";
                var level = intensityLevels[intensity];
    
                root.style.setProperty("--bpb-accent", accentTokens[accent]);
    
                var durationValue = Number(root.dataset.duration);
                var duration = Number.isFinite(durationValue) && durationValue > 0 ? durationValue : 4;
                var defaultBeats = "0.5,1.0,1.5,2.0,2.5,3.0,3.5";
                var beatsValue = vars.beats == null ? defaultBeats : String(vars.beats);
                var beats = beatsValue.split(",").reduce(function (result, token) {
                  var trimmed = token.trim();
                  if (trimmed === "") return result;
    
                  var seconds = Number(trimmed);
                  if (!Number.isFinite(seconds)) return result;
    
                  result.push(Math.max(0, Math.min(duration, seconds)));
                  return result;
                }, []);
    
                var ATTACK = 0.08;
                var DECAY = 0.36;
    
                gsap.set(pulse, { opacity: level.baseOpacity, "--bpb-saturation": 1 });
    
                var tl = gsap.timeline({ paused: true });
    
                beats.forEach(function (beat) {
                  tl.to(
                    pulse,
                    {
                      opacity: level.peakOpacity,
                      "--bpb-saturation": level.peakSaturation,
                      duration: ATTACK,
                      ease: "expo.out",
                    },
                    beat,
                  );
                  tl.to(
                    pulse,
                    {
                      opacity: level.baseOpacity,
                      "--bpb-saturation": 1,
                      duration: DECAY,
                      ease: "power2.in",
                    },
                    beat + ATTACK,
                  );
                });
    
                tl.seek(0);
    
                window.__timelines = window.__timelines || {};
                window.__timelines["beat-pulse-background"] = tl;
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
  P.define("beat-pulse-background", {"at":0,"duration":null,"motion":null,"exit":false,"beats":"0.5,1.0,1.5,2.0,2.5,3.0,3.5","accent":"green","intensity":"subtle"}, (tl, target, v) => {
    const root = P.one(target, "beat-pulse-background");
    P.oneOf("beat-pulse-background", "accent", v.accent, ["green","blue","violet"]);
    P.oneOf("beat-pulse-background", "intensity", v.intensity, ["subtle","club"]);
    const p = P.plan(v, NATURAL, { hold: 0 });
    if (root.dataset.mpCat) throw new Error("E_PRIM_TARGET beat-pulse-background: the target is already mounted");
    root.dataset.mpCat = "beat-pulse-background";
    root.classList.add(ROOT);
    const W = root.offsetWidth || P.tokenPx(root, "w") || 1920, H = root.offsetHeight || P.tokenPx(root, "h") || 1080;
    const s = Math.min(W, H) / 1080, doc = root.ownerDocument;
    const wrap = P.el("div", "mp-cw", root);
    wrap.style.width = W / s + "px"; wrap.style.height = H / s + "px"; wrap.style.transform = "scale(" + s + ")";
    const stage = P.el("div", "mp-cr", wrap);
    stage.id = ROOT_ID;
    for (const k of Object.keys(ATTRS)) stage.setAttribute(k, ATTRS[k]);
    stage.innerHTML = MARKUP;
    const vars = { "beats": v.beats, "accent": v.accent, "intensity": v.intensity };
    const timelines = {};
    const own = { __timelines: timelines, __mpHost: { getVariables: () => vars } };
    const fake = new Proxy(window, {
      get: (t, k) => { if (k in own) return own[k]; const x = window[k]; return typeof x === "function" && !/^[A-Z]/.test(String(k)) ? x.bind(window) : x; },
      set: (t, k, x) => { own[k] = x; if (k === "__timelines") Object.assign(timelines, x); return true; },
      has: (t, k) => k in own || k in window,
    });
    P.afterFonts(() => {
      try { item(scoped(stage, doc), fake); } catch (e) { throw new Error("E_PRIM_ITEM beat-pulse-background: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
      try {
      const kids = Object.keys(timelines).map((n) => timelines[n]);
      if (!kids.length) throw new Error("E_PRIM_PART beat-pulse-background: the item registered no timeline");
      for (const kid of kids) {
        kid.paused(false);
        const dur = kid.duration();
        if (p.k < 1 && dur > 0) kid.timeScale(dur / Math.max(P.frames(1), P.q(dur * p.k)));
        tl.add(kid, p.at);
      }
      } catch (e) { throw new Error("E_PRIM_MOUNT beat-pulse-background: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
    });
    P.exitFade(tl, p, [root]);
    return p.result;
  });
})(window.MosioPrims);
