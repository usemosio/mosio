(function (P) {
  "use strict";
  // Converted from a permissively licensed catalogue item (see primitive.json "source"). The item runs unchanged in a stage
  // whose short side is 1080 px, scaled to the target; its own timeline is nested into yours and time-scaled when the slot is
  // shorter than the item (a longer slot holds the last frame). Colours are theme tokens, fonts are the theme font.
  const ROOT = "mp-c-gloss-sweep";
  const NATURAL = 2.5;
  const MARKUP = "<div id=\"gloss-sweep-clip\" class=\"gs-clip clip\" data-start=\"0\" data-duration=\"2.5\" data-track-index=\"0\" > <div class=\"gs-card\"> <span class=\"gs-label\"></span> <span class=\"gs-gloss\" aria-hidden=\"true\"></span> </div> </div>";
  const ATTRS = {"data-composition-id":"gloss-sweep","data-duration":"2.5","data-fps":"30"};
  const ROOT_ID = "root";
  function item(document, window) {
    
              (function () {
                "use strict";
    
                var root = document.getElementById("root");
                var card = root.querySelector(".gs-card");
                var label = root.querySelector(".gs-label");
                var gloss = root.querySelector(".gs-gloss");
                var vars =
                  window.__mpHost && window.__mpHost.getVariables
                    ? window.__mpHost.getVariables()
                    : {};
    
                var accents = {
                  green: {
                    surface: "var(--surface)",
                    surfaceBright: "var(--surface)",
                    edge: "var(--main)",
                    label: "var(--text)",
                  },
                  blue: {
                    surface: "var(--main)",
                    surfaceBright: "var(--main)",
                    edge: "var(--main)",
                    label: "var(--text)",
                  },
                  violet: {
                    surface: "var(--surface)",
                    surfaceBright: "var(--main)",
                    edge: "var(--main)",
                    label: "var(--text)",
                  },
                };
                var accent = accents[vars.accent] ? vars.accent : "green";
                var palette = accents[accent];
                var text = vars.text == null ? "Pro" : String(vars.text);
                var angleValue = Number(vars.sweep_angle);
                var sweepAngle = Number.isFinite(angleValue)
                  ? Math.max(-60, Math.min(60, angleValue))
                  : 25;
    
                label.textContent = text;
                card.style.setProperty("--gs-surface", palette.surface);
                card.style.setProperty("--gs-surface-bright", palette.surfaceBright);
                card.style.setProperty("--gs-edge", palette.edge);
                card.style.setProperty("--gs-label", palette.label);
                gloss.style.setProperty("--gs-angle", sweepAngle + "deg");
    
                var IN_BASE = 1.35;
                var LAND_BASE = 0.5;
                var SWEEP_AT_BASE = 0.65;
                var SWEEP_BASE = 0.7;
                var duration = Math.max(0.001, parseFloat(root.dataset.duration || "2.5"));
                var scale = duration < IN_BASE ? duration / IN_BASE : 1;
                var LAND = LAND_BASE * scale;
                var SWEEP_AT = SWEEP_AT_BASE * scale;
                var SWEEP = SWEEP_BASE * scale;
    
                var tl = gsap.timeline({ paused: true });
    
                tl.fromTo(
                  card,
                  { y: "-5cqh", scale: 1.06 },
                  { y: "0cqh", scale: 1, duration: LAND, ease: "expo.out" },
                  0,
                );
                tl.set(gloss, { opacity: 1, "--gs-sweep": -30 }, SWEEP_AT);
                tl.to(gloss, { "--gs-sweep": 130, duration: SWEEP, ease: "power2.out" }, SWEEP_AT);
                tl.set(gloss, { opacity: 0 }, SWEEP_AT + SWEEP);
                tl.seek(0);
    
                window.__timelines = window.__timelines || {};
                window.__timelines["gloss-sweep"] = tl;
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
  P.define("gloss-sweep", {"at":0,"duration":null,"motion":null,"exit":false,"accent":"green","sweep_angle":25,"text":"Pro"}, (tl, target, v) => {
    const root = P.one(target, "gloss-sweep");
    P.oneOf("gloss-sweep", "accent", v.accent, ["green","blue","violet"]);
    if (v.sweep_angle != null) P.num("gloss-sweep", "sweep_angle", v.sweep_angle, -60, 60);
    const p = P.plan(v, NATURAL, { hold: 0 });
    if (root.dataset.mpCat) throw new Error("E_PRIM_TARGET gloss-sweep: the target is already mounted");
    root.dataset.mpCat = "gloss-sweep";
    root.classList.add(ROOT);
    const W = root.offsetWidth || P.tokenPx(root, "w") || 1920, H = root.offsetHeight || P.tokenPx(root, "h") || 1080;
    const s = Math.min(W, H) / 1080, doc = root.ownerDocument;
    const wrap = P.el("div", "mp-cw", root);
    wrap.style.width = W / s + "px"; wrap.style.height = H / s + "px"; wrap.style.transform = "scale(" + s + ")";
    const stage = P.el("div", "mp-cr", wrap);
    stage.id = ROOT_ID;
    for (const k of Object.keys(ATTRS)) stage.setAttribute(k, ATTRS[k]);
    stage.innerHTML = MARKUP;
    const vars = { "accent": v.accent, "sweep_angle": v.sweep_angle, "text": v.text };
    const timelines = {};
    const own = { __timelines: timelines, __mpHost: { getVariables: () => vars } };
    const fake = new Proxy(window, {
      get: (t, k) => { if (k in own) return own[k]; const x = window[k]; return typeof x === "function" && !/^[A-Z]/.test(String(k)) ? x.bind(window) : x; },
      set: (t, k, x) => { own[k] = x; if (k === "__timelines") Object.assign(timelines, x); return true; },
      has: (t, k) => k in own || k in window,
    });
    P.afterFonts(() => {
      try { item(scoped(stage, doc), fake); } catch (e) { throw new Error("E_PRIM_ITEM gloss-sweep: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
      try {
      const kids = Object.keys(timelines).map((n) => timelines[n]);
      if (!kids.length) throw new Error("E_PRIM_PART gloss-sweep: the item registered no timeline");
      for (const kid of kids) {
        kid.paused(false);
        const dur = kid.duration();
        if (p.k < 1 && dur > 0) kid.timeScale(dur / Math.max(P.frames(1), P.q(dur * p.k)));
        tl.add(kid, p.at);
      }
      } catch (e) { throw new Error("E_PRIM_MOUNT gloss-sweep: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
    });
    P.exitFade(tl, p, [root]);
    return p.result;
  });
})(window.MosioPrims);
