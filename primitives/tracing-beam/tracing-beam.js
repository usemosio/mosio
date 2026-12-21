(function (P) {
  "use strict";
  // Converted from a permissively licensed catalogue item (see primitive.json "source"). The item runs unchanged in a stage
  // whose short side is 1080 px, scaled to the target; its own timeline is nested into yours and time-scaled when the slot is
  // shorter than the item (a longer slot holds the last frame). Colours are theme tokens, fonts are the theme font.
  const ROOT = "mp-c-tracing-beam";
  const NATURAL = 4.5;
  const MARKUP = "<div id=\"tracing-beam-clip\" class=\"tb-clip clip\" data-start=\"0\" data-duration=\"4.5\" data-track-index=\"0\" > <div class=\"tb-stage\"> <svg class=\"tb-route\" viewBox=\"0 0 1000 520\" preserveAspectRatio=\"none\" aria-hidden=\"true\" > <defs> <filter id=\"tracing-beam-glow\" x=\"-30%\" y=\"-30%\" width=\"160%\" height=\"160%\"> <feGaussianBlur stdDeviation=\"7\" result=\"blur\" /> <feMerge> <feMergeNode in=\"blur\" /> <feMergeNode in=\"SourceGraphic\" /> </feMerge> </filter> </defs> <path class=\"tb-beam\" d=\"M 150 312 C 280 312 335 182 500 182 C 665 182 720 302 850 302\" /> </svg> <div class=\"tb-nodes\"> <div class=\"tb-anchor\"> <div class=\"tb-node\"> <div class=\"tb-halo\"></div> <div class=\"tb-card\"> <div class=\"tb-icon\">01</div> <div class=\"tb-copy\"> <div class=\"tb-kicker\">Step one</div> <div class=\"tb-label\"></div> </div> </div> </div> </div> <div class=\"tb-anchor\"> <div class=\"tb-node\"> <div class=\"tb-halo\"></div> <div class=\"tb-card\"> <div class=\"tb-icon\">02</div> <div class=\"tb-copy\"> <div class=\"tb-kicker\">Step two</div> <div class=\"tb-label\"></div> </div> </div> </div> </div> <div class=\"tb-anchor\"> <div class=\"tb-node\"> <div class=\"tb-halo\"></div> <div class=\"tb-card\"> <div class=\"tb-icon\">03</div> <div class=\"tb-copy\"> <div class=\"tb-kicker\">Step three</div> <div class=\"tb-label\"></div> </div> </div> </div> </div> </div> </div> </div>";
  const ATTRS = {"data-composition-id":"tracing-beam","data-duration":"4.5","data-fps":"30"};
  const ROOT_ID = "root";
  function item(document, window) {
    
              (function () {
                "use strict";
    
                var root = document.getElementById("root");
                var stage = root.querySelector(".tb-stage");
                var beam = root.querySelector(".tb-beam");
                var nodes = root.querySelectorAll(".tb-node");
                var labels = root.querySelectorAll(".tb-label");
                var vars =
                  window.__mpHost && window.__mpHost.getVariables
                    ? window.__mpHost.getVariables()
                    : {};
    
                var defaultLabels = ["Search", "Preview", "Export"];
                var labelValue = vars.labels == null ? defaultLabels.join(",") : String(vars.labels);
                var labelParts = labelValue.split(",");
                for (var i = 0; i < labels.length; i += 1) {
                  var part = labelParts[i] == null ? "" : labelParts[i].trim();
                  labels[i].textContent = part === "" ? defaultLabels[i] : part;
                }
    
                var accentName =
                  vars.accent === "violet" || vars.accent === "amber" ? vars.accent : "cyan";
                var accentColors = {
                  cyan: "var(--accent, var(--main))",
                  violet: "var(--accent-2, var(--main))",
                  amber: "var(--brand, var(--accent))",
                };
                root.style.setProperty("--tb-accent", accentColors[accentName]);
    
                var routeLength = beam.getTotalLength();
                var dashLength = routeLength * 0.24;
                beam.style.strokeDasharray = dashLength + " " + routeLength;
                beam.style.strokeDashoffset = String(dashLength);
    
                var IN_BASE = 3;
                var OUT_BASE = 0.55;
                var BEAM_START_BASE = 0.35;
                var BEAM_TRAVEL_BASE = 2.35;
                var NODE_MOVE_BASE = 0.28;
                var NODE_DIM_DELAY_BASE = 0.65;
                var BEAM_EXIT_BASE = 0.28;
    
                var duration = Math.max(0.001, parseFloat(root.dataset.duration || "4.5"));
                var fixedDuration = IN_BASE + OUT_BASE;
                var scale = duration < fixedDuration ? duration / fixedDuration : 1;
                var IN = IN_BASE * scale;
                var OUT = OUT_BASE * scale;
                var BEAM_START = BEAM_START_BASE * scale;
                var BEAM_TRAVEL = BEAM_TRAVEL_BASE * scale;
                var NODE_MOVE = NODE_MOVE_BASE * scale;
                var NODE_DIM_DELAY = NODE_DIM_DELAY_BASE * scale;
                var BEAM_EXIT = BEAM_EXIT_BASE * scale;
                var HOLD = Math.max(0, duration - (IN + OUT));
                var HOLD_START = IN;
                var OUT_START = IN + HOLD;
                var arrivals = [BEAM_START, BEAM_START + BEAM_TRAVEL * 0.5, BEAM_START + BEAM_TRAVEL];
    
                gsap.set(stage, { opacity: 0 });
                gsap.set(beam, { opacity: 0 });
                gsap.set(nodes, { y: 0 });
                gsap.set(root.querySelectorAll(".tb-halo"), { scale: 0.82 });
    
                var tl = gsap.timeline({ paused: true });
    
                function brighten(node, at) {
                  var card = node.querySelector(".tb-card");
                  var halo = node.querySelector(".tb-halo");
                  tl.to(node, { y: "-2.2cqh", duration: NODE_MOVE, ease: "power3.out" }, at);
                  tl.to(card, { opacity: 1, duration: NODE_MOVE, ease: "power2.out" }, at);
                  tl.to(halo, { opacity: 0.86, scale: 1, duration: NODE_MOVE, ease: "power3.out" }, at);
                }
    
                function dim(node, at) {
                  var card = node.querySelector(".tb-card");
                  var halo = node.querySelector(".tb-halo");
                  tl.to(node, { y: 0, duration: NODE_MOVE, ease: "power2.out" }, at);
                  tl.to(card, { opacity: 0.48, duration: NODE_MOVE, ease: "power2.out" }, at);
                  tl.to(halo, { opacity: 0, scale: 0.82, duration: NODE_MOVE, ease: "power2.out" }, at);
                }
    
                tl.to(stage, { opacity: 1, duration: Math.min(0.35, IN), ease: "power2.out" }, 0);
                tl.to(beam, { opacity: 1, duration: NODE_MOVE, ease: "power2.out" }, BEAM_START);
                tl.to(
                  beam,
                  {
                    strokeDashoffset: -(routeLength - dashLength),
                    duration: BEAM_TRAVEL,
                    ease: "sine.inOut",
                  },
                  BEAM_START,
                );
    
                brighten(nodes[0], arrivals[0]);
                brighten(nodes[1], arrivals[1]);
                brighten(nodes[2], arrivals[2]);
                dim(nodes[0], arrivals[0] + NODE_DIM_DELAY);
                dim(nodes[1], arrivals[1] + NODE_DIM_DELAY);
    
                if (HOLD > 0.2) {
                  tl.to(
                    nodes[2],
                    { y: "-2.7cqh", duration: HOLD * 0.5, ease: "sine.inOut" },
                    HOLD_START,
                  );
                  tl.to(
                    nodes[2],
                    { y: "-2.2cqh", duration: HOLD * 0.5, ease: "sine.inOut" },
                    HOLD_START + HOLD * 0.5,
                  );
                }
    
                tl.to(
                  beam,
                  {
                    strokeDashoffset: -routeLength,
                    opacity: 0,
                    duration: BEAM_EXIT,
                    ease: "power2.in",
                  },
                  OUT_START,
                );
                dim(nodes[2], OUT_START);
                tl.to(stage, { opacity: 0, duration: OUT, ease: "power2.in" }, OUT_START);
    
                tl.seek(0);
                window.__timelines = window.__timelines || {};
                window.__timelines["tracing-beam"] = tl;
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
  P.define("tracing-beam", {"at":0,"duration":null,"motion":null,"exit":false,"accent":"cyan","labels":"Search,Preview,Export"}, (tl, target, v) => {
    const root = P.one(target, "tracing-beam");
    P.oneOf("tracing-beam", "accent", v.accent, ["cyan","violet","amber"]);
    const p = P.plan(v, NATURAL, { hold: 0 });
    if (root.dataset.mpCat) throw new Error("E_PRIM_TARGET tracing-beam: the target is already mounted");
    root.dataset.mpCat = "tracing-beam";
    root.classList.add(ROOT);
    const W = root.offsetWidth || P.tokenPx(root, "w") || 1920, H = root.offsetHeight || P.tokenPx(root, "h") || 1080;
    const s = Math.min(W, H) / 1080, doc = root.ownerDocument;
    const wrap = P.el("div", "mp-cw", root);
    wrap.style.width = W / s + "px"; wrap.style.height = H / s + "px"; wrap.style.transform = "scale(" + s + ")";
    const stage = P.el("div", "mp-cr", wrap);
    stage.id = ROOT_ID;
    for (const k of Object.keys(ATTRS)) stage.setAttribute(k, ATTRS[k]);
    stage.innerHTML = MARKUP;
    const vars = { "accent": v.accent, "labels": v.labels };
    const timelines = {};
    const own = { __timelines: timelines, __mpHost: { getVariables: () => vars } };
    const fake = new Proxy(window, {
      get: (t, k) => { if (k in own) return own[k]; const x = window[k]; return typeof x === "function" && !/^[A-Z]/.test(String(k)) ? x.bind(window) : x; },
      set: (t, k, x) => { own[k] = x; if (k === "__timelines") Object.assign(timelines, x); return true; },
      has: (t, k) => k in own || k in window,
    });
    P.afterFonts(() => {
      try { item(scoped(stage, doc), fake); } catch (e) { throw new Error("E_PRIM_ITEM tracing-beam: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
      try {
      const kids = Object.keys(timelines).map((n) => timelines[n]);
      if (!kids.length) throw new Error("E_PRIM_PART tracing-beam: the item registered no timeline");
      for (const kid of kids) {
        kid.paused(false);
        const dur = kid.duration();
        if (p.k < 1 && dur > 0) kid.timeScale(dur / Math.max(P.frames(1), P.q(dur * p.k)));
        tl.add(kid, p.at);
      }
      } catch (e) { throw new Error("E_PRIM_MOUNT tracing-beam: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
    });
    P.exitFade(tl, p, [root]);
    return p.result;
  });
})(window.MosioPrims);
