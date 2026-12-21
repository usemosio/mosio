(function (P) {
  "use strict";
  // Converted from a permissively licensed catalogue item (see primitive.json "source"). The item runs unchanged in a stage
  // whose short side is 1080 px, scaled to the target; its own timeline is nested into yours and time-scaled when the slot is
  // shorter than the item (a longer slot holds the last frame). Colours are theme tokens, fonts are the theme font.
  const ROOT = "mp-c-rubber-band-bumper";
  const NATURAL = 2.5;
  const MARKUP = "<div id=\"rubber-band-bumper-clip\" class=\"rbb-clip clip\" data-start=\"0\" data-duration=\"2.5\" data-track-index=\"0\" > <section class=\"rbb-panel rbb-incoming\"> <div class=\"rbb-copy\"> <span class=\"rbb-kicker\">NEXT</span> <h2 class=\"rbb-title\">Clean release</h2> <p class=\"rbb-subtitle\">The incoming scene settles behind the snap.</p> </div> </section> <span class=\"rbb-band rbb-band-a\" aria-hidden=\"true\"></span> <span class=\"rbb-band rbb-band-b\" aria-hidden=\"true\"></span> <section class=\"rbb-panel rbb-outgoing\"> <div class=\"rbb-copy\"> <span class=\"rbb-kicker\">CURRENT</span> <h2 class=\"rbb-title\">Hold the tension</h2> <p class=\"rbb-subtitle\">Each pull travels less as resistance builds.</p> </div> </section> </div>";
  const ATTRS = {"data-composition-id":"rubber-band-bumper","data-duration":"2.5","data-fps":"30"};
  const ROOT_ID = "root";
  function item(document, window) {
    
              (function () {
                "use strict";
    
                var root = document.getElementById("root");
                var outgoing = root.querySelector(".rbb-outgoing");
                var incoming = root.querySelector(".rbb-incoming");
                var bands = root.querySelectorAll(".rbb-band");
                var vars =
                  window.__mpHost && window.__mpHost.getVariables
                    ? window.__mpHost.getVariables()
                    : {};
    
                var direction = vars.direction === "left" ? "left" : "up";
                var accentColors = {
                  green: "var(--brand, var(--main))",
                  blue: "var(--accent, var(--main))",
                  violet: "var(--accent-2, var(--main))",
                };
                var accent = Object.prototype.hasOwnProperty.call(accentColors, vars.accent)
                  ? vars.accent
                  : "green";
                var motionByDirection = {
                  up: {
                    rootClass: "rbb-up",
                    axis: "y",
                    crossAxis: "x",
                    bandAxis: "scaleY",
                    outgoingArc: "3%",
                    incomingArc: "-1.6%",
                  },
                  left: {
                    rootClass: "rbb-left",
                    axis: "x",
                    crossAxis: "y",
                    bandAxis: "scaleX",
                    outgoingArc: "-3%",
                    incomingArc: "1.6%",
                  },
                };
                var motion = motionByDirection[direction];
    
                root.classList.add(motion.rootClass);
                root.style.setProperty("--rbb-accent", accentColors[accent]);
    
                var IN_BASE = 1.25;
                var OUT_BASE = 0.95;
                var duration = Math.max(0.001, parseFloat(root.dataset.duration || "2.5"));
                var totalBase = IN_BASE + OUT_BASE;
                var scale = duration < totalBase ? duration / totalBase : 1;
                var IN = IN_BASE * scale;
                var OUT = OUT_BASE * scale;
                var HOLD = Math.max(0, duration - IN - OUT);
                var OUT_START = IN + HOLD;
    
                // One authored table owns the resistance curve. Equal-time steps
                // add 5, 3.5, 2, 1.25, then 0.5 percent displacement.
                var pullPositions = [5, 8.5, 10.5, 11.75, 12.25];
                var segmentDuration = IN / pullPositions.length;
                var exitPosition = "-112%";
                var incomingStart = "-5%";
    
                gsap.set(outgoing, { x: "0%", y: "0%" });
                gsap.set(incoming, { x: "0%", y: "0%", scale: 0.985, opacity: 0.82 });
                var incomingOffset = {};
                incomingOffset[motion.axis] = incomingStart;
                gsap.set(incoming, incomingOffset);
                gsap.set(bands, { opacity: 0.7, scaleX: 1, scaleY: 1 });
                var bandStart = {};
                bandStart[motion.bandAxis] = 0.08;
                gsap.set(bands, bandStart);
    
                var tl = gsap.timeline({ paused: true });
    
                pullPositions.forEach(function (position, index) {
                  var at = index * segmentDuration;
                  var panelTween = { duration: segmentDuration, ease: "power2.out" };
                  var bandTween = { duration: segmentDuration, ease: "power2.out" };
                  panelTween[motion.axis] = position + "%";
                  bandTween[motion.bandAxis] = 0.08 + position / 14;
                  tl.to(outgoing, panelTween, at);
                  tl.to(bands, bandTween, at);
                });
    
                var releaseDuration = OUT * 0.84;
                var releaseTween = { duration: releaseDuration, ease: "back.out(1.7)" };
                var outgoingArc = {
                  duration: releaseDuration * 0.5,
                  ease: "sine.inOut",
                  yoyo: true,
                  repeat: 1,
                };
                releaseTween[motion.axis] = exitPosition;
                outgoingArc[motion.crossAxis] = motion.outgoingArc;
                tl.to(outgoing, releaseTween, OUT_START);
                tl.to(outgoing, outgoingArc, OUT_START);
                var bandRelease = {
                  opacity: 0,
                  duration: OUT * 0.28,
                  ease: "power4.out",
                };
                bandRelease[motion.bandAxis] = 0.04;
                tl.to(bands, bandRelease, OUT_START);
                var incomingDuration = OUT * 0.78;
                var incomingSettle = {
                  scale: 1,
                  opacity: 1,
                  duration: incomingDuration,
                  ease: "back.out(1.7)",
                };
                var incomingArc = {
                  duration: incomingDuration * 0.5,
                  ease: "sine.inOut",
                  yoyo: true,
                  repeat: 1,
                };
                incomingSettle[motion.axis] = "0%";
                incomingArc[motion.crossAxis] = motion.incomingArc;
                tl.to(incoming, incomingSettle, OUT_START);
                tl.to(incoming, incomingArc, OUT_START);
    
                tl.seek(0);
                window.__timelines = window.__timelines || {};
                window.__timelines["rubber-band-bumper"] = tl;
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
  P.define("rubber-band-bumper", {"at":0,"duration":null,"motion":null,"exit":false,"direction":"up","accent":"green"}, (tl, target, v) => {
    const root = P.one(target, "rubber-band-bumper");
    P.oneOf("rubber-band-bumper", "direction", v.direction, ["up","left"]);
    P.oneOf("rubber-band-bumper", "accent", v.accent, ["green","blue","violet"]);
    const p = P.plan(v, NATURAL, { hold: 0 });
    if (root.dataset.mpCat) throw new Error("E_PRIM_TARGET rubber-band-bumper: the target is already mounted");
    root.dataset.mpCat = "rubber-band-bumper";
    root.classList.add(ROOT);
    const W = root.offsetWidth || P.tokenPx(root, "w") || 1920, H = root.offsetHeight || P.tokenPx(root, "h") || 1080;
    const s = Math.min(W, H) / 1080, doc = root.ownerDocument;
    const wrap = P.el("div", "mp-cw", root);
    wrap.style.width = W / s + "px"; wrap.style.height = H / s + "px"; wrap.style.transform = "scale(" + s + ")";
    const stage = P.el("div", "mp-cr", wrap);
    stage.id = ROOT_ID;
    for (const k of Object.keys(ATTRS)) stage.setAttribute(k, ATTRS[k]);
    stage.innerHTML = MARKUP;
    const vars = { "direction": v.direction, "accent": v.accent };
    const timelines = {};
    const own = { __timelines: timelines, __mpHost: { getVariables: () => vars } };
    const fake = new Proxy(window, {
      get: (t, k) => { if (k in own) return own[k]; const x = window[k]; return typeof x === "function" && !/^[A-Z]/.test(String(k)) ? x.bind(window) : x; },
      set: (t, k, x) => { own[k] = x; if (k === "__timelines") Object.assign(timelines, x); return true; },
      has: (t, k) => k in own || k in window,
    });
    P.afterFonts(() => {
      try { item(scoped(stage, doc), fake); } catch (e) { throw new Error("E_PRIM_ITEM rubber-band-bumper: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
      try {
      const kids = Object.keys(timelines).map((n) => timelines[n]);
      if (!kids.length) throw new Error("E_PRIM_PART rubber-band-bumper: the item registered no timeline");
      for (const kid of kids) {
        kid.paused(false);
        const dur = kid.duration();
        if (p.k < 1 && dur > 0) kid.timeScale(dur / Math.max(P.frames(1), P.q(dur * p.k)));
        tl.add(kid, p.at);
      }
      } catch (e) { throw new Error("E_PRIM_MOUNT rubber-band-bumper: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
    });
    P.exitFade(tl, p, [root]);
    return p.result;
  });
})(window.MosioPrims);
