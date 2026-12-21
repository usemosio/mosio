(function (P) {
  "use strict";
  // Converted from a permissively licensed catalogue item (see primitive.json "source"). The item runs unchanged in a stage
  // whose short side is 1080 px, scaled to the target; its own timeline is nested into yours and time-scaled when the slot is
  // shorter than the item (a longer slot holds the last frame). Colours are theme tokens, fonts are the theme font.
  const ROOT = "mp-c-torn-paper-rip";
  const NATURAL = 2.4;
  const MARKUP = "<div id=\"torn-paper-rip-clip\" class=\"tpr-clip clip\" data-start=\"0\" data-duration=\"2.4\" data-track-index=\"0\" > <svg aria-hidden=\"true\" width=\"0\" height=\"0\" style=\"position: absolute\"> <defs> <filter id=\"tpr-grain-filter\" x=\"0%\" y=\"0%\" width=\"100%\" height=\"100%\" color-interpolation-filters=\"sRGB\" > <feTurbulence type=\"fractalNoise\" baseFrequency=\"0.9\" numOctaves=\"2\" seed=\"27\" stitchTiles=\"stitch\" result=\"noise\" /> <feColorMatrix in=\"noise\" type=\"matrix\" values=\"0 0 0 0 0  0 0 0 0 0  0 0 0 0 0  0.18 0.18 0.18 0 0\" /> </filter> </defs> </svg> <div class=\"tpr-stage\"> <div class=\"tpr-layer tpr-to\" id=\"tpr-to\"> <div class=\"tpr-default\"> <span class=\"tpr-default-mark\" aria-hidden=\"true\">Chapter two</span> </div> </div> <div class=\"tpr-layer tpr-from\" id=\"tpr-from\"> <div class=\"tpr-rim\"> <div class=\"tpr-rim-shape\" id=\"tpr-rim\"> <div class=\"tpr-rim-grain\"></div> </div> </div> <div class=\"tpr-from-clip\" id=\"tpr-from-clip\"> <div class=\"tpr-default\"> <span class=\"tpr-default-mark\" aria-hidden=\"true\">Chapter one</span> </div> </div> </div> </div> </div>";
  const ATTRS = {"data-composition-id":"torn-paper-rip","data-duration":"2.4","data-fps":"30"};
  const ROOT_ID = "root";
  function item(document, window) {
    
              (function () {
                "use strict";
    
                var root = document.getElementById("root");
                var fromLayer = document.getElementById("tpr-from");
                var fromClip = document.getElementById("tpr-from-clip");
                var toLayer = document.getElementById("tpr-to");
                var rimLayer = document.getElementById("tpr-rim");
    
                var vars =
                  window.__mpHost && window.__mpHost.getVariables
                    ? window.__mpHost.getVariables()
                    : {};
    
                var direction = vars.direction === "right-to-left" ? "right-to-left" : "left-to-right";
    
                var rimColors = {
                  cream: "var(--text)",
                  kraft: "var(--text-dim)",
                  white: "var(--text)",
                };
                var tone = Object.prototype.hasOwnProperty.call(rimColors, vars.tone)
                  ? vars.tone
                  : "cream";
                root.style.setProperty("--tpr-rim-color", rimColors[tone]);
    
                var roughnessValue = parseFloat(vars.roughness);
                var roughness = Number.isFinite(roughnessValue)
                  ? Math.min(90, Math.max(20, roughnessValue))
                  : 55;
                var roughnessNorm = (roughness - 20) / 70;
    
                // Slots. Caller templates live at the host document level (the
                // mount wipes host-clip children, and templates never render),
                // so the lookup deliberately goes through ownerDocument.
                var hostDoc = root.ownerDocument;
                function mountSlot(slotName, layer) {
                  var tpl = null;
                  try {
                    tpl = hostDoc.querySelector('template[data-slot="' + slotName + '"]');
                  } catch (error) {
                    tpl = null;
                  }
                  if (!tpl) return;
                  var defaultMark = layer.querySelector(".tpr-default");
                  if (defaultMark) defaultMark.remove();
                  layer.appendChild(hostDoc.importNode(tpl.content, true));
                }
                mountSlot("torn-paper-rip-from", fromClip);
                mountSlot("torn-paper-rip-to", toLayer);
    
                // Envelope: fixed IN, elastic HOLD, never time-scaled.
                var IN_BASE = 1.0;
                var duration = Math.max(0.001, parseFloat(root.dataset.duration || "2.4"));
                var IN = Math.min(IN_BASE, duration);
    
                // Edge table, built once. Sizes are px at 1920 wide, stored as %
                // of width: a low-frequency wander (~40 px at roughness 55), a
                // 2-4 px per-vertex fibre, and a 6-14 px paper-core band.
                var PX = 100 / 1920;
                var ROWS = 180;
                var WANDER_PX = 22 + roughnessNorm * 36;
                var FIBRE_PX = 2 + roughnessNorm * 2;
                var DIAGONAL_PCT = 1 + roughnessNorm * 4;
                var RIM_MIN_PX = 6;
                var RIM_MAX_PX = 14;
    
                var state = 0x7a9e11cf;
                function rand() {
                  state = (Math.imul(1664525, state) + 1013904223) >>> 0;
                  return state / 4294967296;
                }
                // Seeded value noise over [0, 1] with smoothstep between knots.
                function valueNoise(knots) {
                  var k = [];
                  for (var i = 0; i <= knots; i += 1) k.push(rand() * 2 - 1);
                  return function (v) {
                    var f = v * knots;
                    var i = Math.min(knots - 1, Math.floor(f));
                    var u = f - i;
                    u = u * u * (3 - 2 * u);
                    return k[i] + (k[i + 1] - k[i]) * u;
                  };
                }
                var wander = valueNoise(6);
                var coreWidth = valueNoise(14);
                var edge = [];
                for (var r = 0; r <= ROWS; r += 1) {
                  var v = r / ROWS;
                  var rimPx = RIM_MIN_PX + (RIM_MAX_PX - RIM_MIN_PX) * (coreWidth(v) * 0.5 + 0.5);
                  rimPx = Math.min(
                    RIM_MAX_PX,
                    Math.max(RIM_MIN_PX, rimPx + (rand() * 2 - 1) * FIBRE_PX),
                  );
                  edge.push({
                    y: (v * 100).toFixed(2) + "%",
                    offset:
                      (v - 0.5) * DIAGONAL_PCT +
                      (wander(v) * WANDER_PX + (rand() * 2 - 1) * FIBRE_PX) * PX,
                    rim: rimPx * PX,
                  });
                }
    
                var maxOffset = edge.reduce(function (m, row) {
                  return Math.max(m, Math.abs(row.offset));
                }, 0);
                // Clears the worst row plus the core band and its feather, so no
                // edge is on screen at p=0 or p=1.
                var MARGIN = maxOffset + RIM_MAX_PX * PX + 0.5;
                // side: which side of the boundary still shows "from" (ltr tears
                // from the left, so "from" lives on the right; rtl mirrors).
                var side = direction === "left-to-right" ? "right" : "left";
                var START = side === "right" ? -MARGIN : 100 + MARGIN;
                var END = side === "right" ? 100 + MARGIN : -MARGIN;
                var CORNER_X = side === "right" ? "100%" : "0%";
                var RIM_SIGN = side === "right" ? -1 : 1;
                var LIFT_SIGN = -RIM_SIGN;
                fromLayer.style.transformOrigin = CORNER_X + " 100%";
    
                // power2.in over the first 20% of travel in 30% of the time,
                // then power3.out; the speed jump is the paper giving way.
                var RESIST_T = 0.3;
                function tearEase(p) {
                  if (p < RESIST_T) return 0.2 * Math.pow(p / RESIST_T, 2);
                  return 0.2 + 0.8 * (1 - Math.pow(1 - (p - RESIST_T) / (1 - RESIST_T), 3));
                }
    
                function paint(p) {
                  var e = tearEase(Math.max(0, Math.min(1, p)));
                  var bx = START + (END - START) * e;
    
                  var fromPts = CORNER_X + " 0%, " + CORNER_X + " 100%";
                  var rimPts = fromPts;
                  for (var i = ROWS; i >= 0; i -= 1) {
                    var row = edge[i];
                    var x = bx + row.offset;
                    fromPts += ", " + x.toFixed(2) + "% " + row.y;
                    rimPts += ", " + (x + RIM_SIGN * row.rim).toFixed(2) + "% " + row.y;
                  }
                  fromClip.style.clipPath = "polygon(" + fromPts + ")";
                  rimLayer.style.clipPath = "polygon(" + rimPts + ")";
    
                  // The sheet lifts toward the tear: up to 3% travel, 1.5deg,
                  // and a shadow growing to 0 12px 24px (1080 tall).
                  fromLayer.style.transform =
                    "translateX(" +
                    (LIFT_SIGN * 3 * e).toFixed(3) +
                    "%) rotate(" +
                    (LIFT_SIGN * 1.5 * e).toFixed(3) +
                    "deg)";
                  fromLayer.style.filter =
                    "drop-shadow(0 " +
                    (1.111 * e).toFixed(3) +
                    "cqmin " +
                    (2.222 * e).toFixed(3) +
                    "cqmin rgba(0, 0, 0, 0.25))";
                }
    
                paint(0);
    
                var tl = gsap.timeline({
                  paused: true,
                  onUpdate: function () {
                    paint(this.progress());
                  },
                });
                tl.to({}, { duration: IN, ease: "none" }, 0);
                tl.seek(0);
    
                window.__timelines = window.__timelines || {};
                window.__timelines["torn-paper-rip"] = tl;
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
  P.define("torn-paper-rip", {"at":0,"duration":null,"motion":null,"exit":false,"direction":"left-to-right","tone":"cream","roughness":55}, (tl, target, v) => {
    const root = P.one(target, "torn-paper-rip");
    P.oneOf("torn-paper-rip", "direction", v.direction, ["left-to-right","right-to-left"]);
    P.oneOf("torn-paper-rip", "tone", v.tone, ["cream","kraft","white"]);
    if (v.roughness != null) P.num("torn-paper-rip", "roughness", v.roughness, 20, 90);
    const p = P.plan(v, NATURAL, { hold: 0 });
    if (root.dataset.mpCat) throw new Error("E_PRIM_TARGET torn-paper-rip: the target is already mounted");
    root.dataset.mpCat = "torn-paper-rip";
    root.classList.add(ROOT);
    const W = root.offsetWidth || P.tokenPx(root, "w") || 1920, H = root.offsetHeight || P.tokenPx(root, "h") || 1080;
    const s = Math.min(W, H) / 1080, doc = root.ownerDocument;
    const wrap = P.el("div", "mp-cw", root);
    wrap.style.width = W / s + "px"; wrap.style.height = H / s + "px"; wrap.style.transform = "scale(" + s + ")";
    const stage = P.el("div", "mp-cr", wrap);
    stage.id = ROOT_ID;
    for (const k of Object.keys(ATTRS)) stage.setAttribute(k, ATTRS[k]);
    stage.innerHTML = MARKUP;
    const vars = { "direction": v.direction, "tone": v.tone, "roughness": v.roughness };
    const timelines = {};
    const own = { __timelines: timelines, __mpHost: { getVariables: () => vars } };
    const fake = new Proxy(window, {
      get: (t, k) => { if (k in own) return own[k]; const x = window[k]; return typeof x === "function" && !/^[A-Z]/.test(String(k)) ? x.bind(window) : x; },
      set: (t, k, x) => { own[k] = x; if (k === "__timelines") Object.assign(timelines, x); return true; },
      has: (t, k) => k in own || k in window,
    });
    P.afterFonts(() => {
      try { item(scoped(stage, doc), fake); } catch (e) { throw new Error("E_PRIM_ITEM torn-paper-rip: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
      try {
      const kids = Object.keys(timelines).map((n) => timelines[n]);
      if (!kids.length) throw new Error("E_PRIM_PART torn-paper-rip: the item registered no timeline");
      for (const kid of kids) {
        kid.paused(false);
        const dur = kid.duration();
        if (p.k < 1 && dur > 0) kid.timeScale(dur / Math.max(P.frames(1), P.q(dur * p.k)));
        tl.add(kid, p.at);
      }
      } catch (e) { throw new Error("E_PRIM_MOUNT torn-paper-rip: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
    });
    P.exitFade(tl, p, [root]);
    return p.result;
  });
})(window.MosioPrims);
