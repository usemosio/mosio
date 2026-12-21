(function (P) {
  "use strict";
  // Converted from a permissively licensed catalogue item (see primitive.json "source"). The item runs unchanged in a stage
  // whose short side is 1080 px, scaled to the target; its own timeline is nested into yours and time-scaled when the slot is
  // shorter than the item (a longer slot holds the last frame). Colours are theme tokens, fonts are the theme font.
  const ROOT = "mp-c-paper-collage-reveal";
  const NATURAL = 2.6;
  const MARKUP = "<div id=\"paper-collage-reveal-clip\" class=\"pcr-clip clip\" data-start=\"0\" data-duration=\"2.6\" data-track-index=\"0\" > <svg aria-hidden=\"true\" width=\"0\" height=\"0\" style=\"position: absolute\"> <defs> <filter id=\"pcr-grain-filter\" x=\"0%\" y=\"0%\" width=\"100%\" height=\"100%\" color-interpolation-filters=\"sRGB\" > <feTurbulence type=\"fractalNoise\" baseFrequency=\"0.75\" numOctaves=\"3\" seed=\"41\" stitchTiles=\"stitch\" /> <feColorMatrix type=\"matrix\" values=\"0.33 0.33 0.33 0 0  0.33 0.33 0.33 0 0  0.33 0.33 0.33 0 0  0 0 0 0 1\" /> <feComponentTransfer> <feFuncR type=\"linear\" slope=\"0.7\" intercept=\"0.6\" /> <feFuncG type=\"linear\" slope=\"0.7\" intercept=\"0.6\" /> <feFuncB type=\"linear\" slope=\"0.7\" intercept=\"0.6\" /> </feComponentTransfer> </filter> <filter id=\"pcr-deckle-filter\" x=\"-4%\" y=\"-4%\" width=\"108%\" height=\"108%\"> <feTurbulence type=\"fractalNoise\" baseFrequency=\"0.06\" numOctaves=\"4\" seed=\"7\" /> <feDisplacementMap in=\"SourceGraphic\" scale=\"16\" xChannelSelector=\"R\" yChannelSelector=\"G\" /> </filter> </defs> </svg> <div class=\"pcr-content\" id=\"pcr-content\"> <div class=\"pcr-content-default\"> <span class=\"pcr-content-default-mark\" aria-hidden=\"true\">Revealed</span> </div> </div> <div class=\"pcr-scraps\" id=\"pcr-scraps\"></div> </div>";
  const ATTRS = {"data-composition-id":"paper-collage-reveal","data-duration":"2.6","data-fps":"30"};
  const ROOT_ID = "root";
  function item(document, window) {
    
              (function () {
                "use strict";
    
                var root = document.getElementById("root");
                var content = document.getElementById("pcr-content");
                var scrapsHost = document.getElementById("pcr-scraps");
    
                var vars =
                  window.__mpHost && window.__mpHost.getVariables
                    ? window.__mpHost.getVariables()
                    : {};
    
                var panelsValue = parseInt(vars.panels, 10);
                var PANEL_COUNT = Number.isFinite(panelsValue)
                  ? Math.min(8, Math.max(4, panelsValue))
                  : 6;
    
                var tone = vars.tone === "cream" || vars.tone === "kraft" ? vars.tone : "mixed";
                var spread = vars.spread === "scatter" ? "scatter" : "outward";
    
                var toneColors = {
                  cream: "color-mix(in srgb, var(--surface, var(--text)) 72%, var(--text))",
                  kraft: "color-mix(in srgb, var(--accent-2, var(--accent)) 55%, var(--accent))",
                  white: "var(--surface, var(--text))",
                };
                var toneKeys = ["cream", "kraft", "white"];
    
                // Slot. Caller templates live at the host document level (the
                // mount wipes host-clip children, and templates never render).
                var hostDoc = root.ownerDocument;
                var slotTemplate = null;
                try {
                  slotTemplate = hostDoc.querySelector(
                    'template[data-slot="paper-collage-reveal-content"]',
                  );
                } catch (error) {
                  slotTemplate = null;
                }
                if (slotTemplate) {
                  var defaultMark = content.querySelector(".pcr-content-default");
                  if (defaultMark) defaultMark.remove();
                  content.appendChild(hostDoc.importNode(slotTemplate.content, true));
                }
    
                // Envelope: fixed IN, elastic HOLD, never time-scaled.
                var IN_BASE = 1.35;
                var duration = Math.max(0.001, parseFloat(root.dataset.duration || "2.6"));
                var squeeze = Math.min(1, duration / IN_BASE);
                var FIRST_LIFT = 0.1 * squeeze;
                var PANEL_TRAVEL = 0.45 * squeeze;
                var LAST_START = IN_BASE * squeeze - PANEL_TRAVEL;
    
                // Everything a scrap needs lives in this table, computed once
                // during synchronous timeline construction from a fixed seed.
                var state = 0x2c6b8f19;
                function next() {
                  state = (Math.imul(1664525, state) + 1013904223) >>> 0;
                  return state / 4294967296;
                }
                function range(lo, hi) {
                  return lo + next() * (hi - lo);
                }
    
                var COLS_BY_COUNT = { 4: 2, 5: 3, 6: 3, 7: 4, 8: 4 };
                var cols = COLS_BY_COUNT[PANEL_COUNT];
                var rows = Math.ceil(PANEL_COUNT / cols);
                var OVERSCAN = 3.2;
    
                var scatterBaseAngle = range(75, 105);
    
                // Torn silhouette: each side wanders by up to TORN_AMP % of the
                // frame at SIDE_STEPS points, so no edge runs straight.
                var TORN_AMP = 1.1;
                var SIDE_STEPS = 6;
                var SIDES = [
                  [0, 0, 100, 0, 0, 1],
                  [100, 0, 100, 100, -1, 0],
                  [100, 100, 0, 100, 0, -1],
                  [0, 100, 0, 0, 1, 0],
                ];
                function tornPolygon(w, h) {
                  var pts = [];
                  SIDES.forEach(function (s) {
                    for (var k = 0; k < SIDE_STEPS; k += 1) {
                      var t = (k === 0 ? 0 : k + range(-0.3, 0.3)) / SIDE_STEPS;
                      var d = range(-TORN_AMP, TORN_AMP);
                      var px = s[0] + (s[2] - s[0]) * t + (s[4] * d * 100) / w;
                      var py = s[1] + (s[3] - s[1]) * t + (s[5] * d * 100) / h;
                      pts.push(px.toFixed(2) + "% " + py.toFixed(2) + "%");
                    }
                  });
                  return pts.join(", ");
                }
    
                var startGap = (LAST_START - FIRST_LIFT) / Math.max(1, PANEL_COUNT - 1);
                var panels = [];
                for (var i = 0; i < PANEL_COUNT; i += 1) {
                  var row = Math.floor(i / cols);
                  var panelsInRow = Math.min(cols, PANEL_COUNT - row * cols);
                  var colInRow = i % cols;
                  var cellW = 100 / panelsInRow;
                  var cellH = 100 / rows;
    
                  var jitterX = range(-1, 1);
                  var jitterY = range(-1, 1);
                  var x = colInRow * cellW - OVERSCAN + jitterX;
                  var y = row * cellH - OVERSCAN + jitterY;
                  var w = cellW + OVERSCAN * 2;
                  var h = cellH + OVERSCAN * 2;
    
                  var poly = tornPolygon(w, h);
    
                  var panelTone =
                    tone === "mixed" ? toneKeys[Math.floor(next() * toneKeys.length)] : tone;
    
                  var cx = x + w / 2;
                  var cy = y + h / 2;
                  var angleDeg;
                  if (spread === "outward") {
                    var dx = cx - 50;
                    var dy = cy - 50;
                    angleDeg = (Math.atan2(dy, dx) * 180) / Math.PI;
                  } else {
                    angleDeg = scatterBaseAngle + range(-45, 45);
                  }
                  var rad = (angleDeg * Math.PI) / 180;
                  var ux = Math.cos(rad);
                  var uy = Math.sin(rad);
                  var travelPct = 130;
                  // The arc: a sideways hop perpendicular to the exit, biased
                  // upward, that eases out while the exit eases in.
                  var arcAmp = ux > 0 ? -9 : 9;
                  var rotation = range(8, 15) * (next() < 0.5 ? -1 : 1);
    
                  // Monotonic starts: the first scrap lifts at FIRST_LIFT, the
                  // rest follow in index order with a seeded offset.
                  var startAt = i === 0 ? FIRST_LIFT : FIRST_LIFT + (i - range(0, 0.4)) * startGap;
    
                  panels.push({
                    x: x,
                    y: y,
                    w: w,
                    h: h,
                    poly: poly,
                    tone: panelTone,
                    exitX: ux * travelPct,
                    exitY: uy * travelPct,
                    arcX: -uy * arcAmp,
                    arcY: ux * arcAmp,
                    rotation: rotation,
                    startAt: startAt,
                  });
                }
    
                // DOM per scrap: panel (exit, tilt, shadow) > arc (hop, deckle) >
                // fill (torn clip, colour) > grain. Scraps that lift first sit on top.
                var panelFrag = document.createDocumentFragment();
                var panelEls = panels.map(function (p, idx) {
                  var el = document.createElement("div");
                  el.className = "pcr-panel";
                  el.style.left = p.x + "%";
                  el.style.top = p.y + "%";
                  el.style.width = p.w + "%";
                  el.style.height = p.h + "%";
                  el.style.zIndex = String(PANEL_COUNT - idx);
    
                  var arc = document.createElement("div");
                  arc.className = "pcr-panel-arc";
                  var fill = document.createElement("div");
                  fill.className = "pcr-panel-fill";
                  fill.style.clipPath = "polygon(" + p.poly + ")";
                  fill.style.setProperty("--pcr-panel-color", toneColors[p.tone]);
                  var grain = document.createElement("div");
                  grain.className = "pcr-panel-grain";
                  fill.appendChild(grain);
                  arc.appendChild(fill);
                  el.appendChild(arc);
    
                  panelFrag.appendChild(el);
                  return el;
                });
                scrapsHost.appendChild(panelFrag);
    
                var tl = gsap.timeline({ paused: true });
                panels.forEach(function (p, idx) {
                  tl.fromTo(
                    panelEls[idx],
                    { x: 0, y: 0, rotation: 0, "--lift": 0 },
                    {
                      x: p.exitX + "cqw",
                      y: p.exitY + "cqh",
                      rotation: p.rotation,
                      "--lift": 1,
                      duration: PANEL_TRAVEL,
                      ease: "power2.in",
                      // 2D transforms only: a composited layer caches the filtered
                      // raster by seek history, so the same t can give different pixels.
                      force3D: false,
                    },
                    p.startAt,
                  );
                  tl.fromTo(
                    panelEls[idx].firstChild,
                    { x: 0, y: 0 },
                    {
                      x: p.arcX + "cqmin",
                      y: p.arcY + "cqmin",
                      duration: PANEL_TRAVEL,
                      ease: "power1.out",
                      force3D: false,
                    },
                    p.startAt,
                  );
                });
                tl.set({}, {}, duration);
                tl.seek(0);
    
                window.__timelines = window.__timelines || {};
                window.__timelines["paper-collage-reveal"] = tl;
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
  P.define("paper-collage-reveal", {"at":0,"duration":null,"motion":null,"exit":false,"panels":6,"tone":"mixed","spread":"outward"}, (tl, target, v) => {
    const root = P.one(target, "paper-collage-reveal");
    P.oneOf("paper-collage-reveal", "tone", v.tone, ["cream","kraft","mixed"]);
    P.oneOf("paper-collage-reveal", "spread", v.spread, ["outward","scatter"]);
    if (v.panels != null) P.num("paper-collage-reveal", "panels", v.panels, 4, 8);
    const p = P.plan(v, NATURAL, { hold: 0 });
    if (root.dataset.mpCat) throw new Error("E_PRIM_TARGET paper-collage-reveal: the target is already mounted");
    root.dataset.mpCat = "paper-collage-reveal";
    root.classList.add(ROOT);
    const W = root.offsetWidth || P.tokenPx(root, "w") || 1920, H = root.offsetHeight || P.tokenPx(root, "h") || 1080;
    const s = Math.min(W, H) / 1080, doc = root.ownerDocument;
    const wrap = P.el("div", "mp-cw", root);
    wrap.style.width = W / s + "px"; wrap.style.height = H / s + "px"; wrap.style.transform = "scale(" + s + ")";
    const stage = P.el("div", "mp-cr", wrap);
    stage.id = ROOT_ID;
    for (const k of Object.keys(ATTRS)) stage.setAttribute(k, ATTRS[k]);
    stage.innerHTML = MARKUP;
    const vars = { "panels": v.panels, "tone": v.tone, "spread": v.spread };
    const timelines = {};
    const own = { __timelines: timelines, __mpHost: { getVariables: () => vars } };
    const fake = new Proxy(window, {
      get: (t, k) => { if (k in own) return own[k]; const x = window[k]; return typeof x === "function" && !/^[A-Z]/.test(String(k)) ? x.bind(window) : x; },
      set: (t, k, x) => { own[k] = x; if (k === "__timelines") Object.assign(timelines, x); return true; },
      has: (t, k) => k in own || k in window,
    });
    P.afterFonts(() => {
      try { item(scoped(stage, doc), fake); } catch (e) { throw new Error("E_PRIM_ITEM paper-collage-reveal: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
      try {
      const kids = Object.keys(timelines).map((n) => timelines[n]);
      if (!kids.length) throw new Error("E_PRIM_PART paper-collage-reveal: the item registered no timeline");
      for (const kid of kids) {
        kid.paused(false);
        const dur = kid.duration();
        if (p.k < 1 && dur > 0) kid.timeScale(dur / Math.max(P.frames(1), P.q(dur * p.k)));
        tl.add(kid, p.at);
      }
      } catch (e) { throw new Error("E_PRIM_MOUNT paper-collage-reveal: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
    });
    P.exitFade(tl, p, [root]);
    return p.result;
  });
})(window.MosioPrims);
