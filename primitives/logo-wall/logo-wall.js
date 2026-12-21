(function (P) {
  "use strict";
  // Converted from a permissively licensed catalogue item (see primitive.json "source"). The item runs unchanged in a stage
  // whose short side is 1080 px, scaled to the target; its own timeline is nested into yours and time-scaled when the slot is
  // shorter than the item (a longer slot holds the last frame). Colours are theme tokens, fonts are the theme font.
  const ROOT = "mp-c-logo-wall";
  const NATURAL = 5;
  const MARKUP = "<div id=\"logo-wall-clip\" class=\"lw-clip clip\" data-start=\"0\" data-duration=\"5\" data-track-index=\"0\" > <section class=\"lw-stage\" aria-label=\"Trusted by logo wall\"> <div class=\"lw-heading\">Trusted by teams</div> <div class=\"lw-grid\"></div> </section> </div>";
  const ATTRS = {"data-composition-id":"logo-wall","data-duration":"5","data-fps":"30"};
  const ROOT_ID = "root";
  function item(document, window) {
    
              (function () {
                "use strict";
    
                var root = document.getElementById("root");
                var compositionId = "logo-wall";
                var stage = root.querySelector(".lw-stage");
                var grid = root.querySelector(".lw-grid");
    
                // EDIT ZONE: the runtime variable table is read once. These
                // clamped values own DOM count, grid tracks, and stagger timing.
                var vars =
                  window.__mpHost && window.__mpHost.getVariables
                    ? window.__mpHost.getVariables()
                    : {};
    
                var rawRows = Number(vars.rows);
                var rows = Number.isFinite(rawRows) ? Math.round(rawRows) : 3;
                rows = Math.max(2, Math.min(4, rows));
    
                var rawCols = Number(vars.cols);
                var cols = Number.isFinite(rawCols) ? Math.round(rawCols) : 5;
                cols = Math.max(3, Math.min(6, cols));
    
                var rawStagger = Number(vars.stagger);
                var staggerMs = Number.isFinite(rawStagger) ? rawStagger : 45;
                staggerMs = Math.max(20, Math.min(75, staggerMs));
    
                var lettermarks = [
                  "AX",
                  "BL",
                  "CY",
                  "DQ",
                  "EV",
                  "FK",
                  "GN",
                  "HT",
                  "IP",
                  "JR",
                  "KS",
                  "LU",
                  "MW",
                  "NX",
                  "OZ",
                  "PA",
                  "QC",
                  "RF",
                  "SG",
                  "TJ",
                  "VK",
                  "WL",
                  "XM",
                  "YN",
                ];
                var cellCount = rows * cols;
                var fragment = document.createDocumentFragment();
    
                for (var index = 0; index < cellCount; index += 1) {
                  var cell = document.createElement("div");
                  var mark = document.createElement("span");
                  cell.className = "lw-cell";
                  cell.setAttribute("aria-hidden", "true");
                  mark.className = "lw-mark";
                  mark.textContent = lettermarks[index];
                  cell.appendChild(mark);
                  fragment.appendChild(cell);
                }
    
                grid.replaceChildren(fragment);
                grid.style.setProperty("--lw-rows", String(rows));
                grid.style.setProperty("--lw-cols", String(cols));
    
                var cells = root.querySelectorAll(".lw-cell");
    
                // RETIME RANGE: the 2.50s IN fits the largest public wall of 24
                // cells at the maximum 75ms stagger plus the 0.55s cell settle.
                // HOLD alone absorbs longer host durations.
                var IN_BASE = 2.5;
                var OUT_BASE = 0.5;
                var ASSEMBLE_START_BASE = 0.15;
                var CELL_DURATION_BASE = 0.55;
    
                var duration = Math.max(0.001, parseFloat(root.dataset.duration || "5"));
                var totalBase = IN_BASE + OUT_BASE;
                var scale = duration < totalBase ? duration / totalBase : 1;
                var IN = IN_BASE * scale;
                var OUT = OUT_BASE * scale;
                var HOLD = Math.max(0, duration - (IN + OUT));
                var OUT_START = IN + HOLD;
                var ASSEMBLE_START = ASSEMBLE_START_BASE * scale;
                var CELL_DURATION = CELL_DURATION_BASE * scale;
                var STAGGER_SECONDS = (staggerMs / 1000) * scale;
    
                var timeline = gsap.timeline({ paused: true });
    
                // IN: deterministic DOM-order assembly. power2.out is the GSAP
                // owner of the shared --ease-standard entrance token.
                timeline.fromTo(
                  cells,
                  { opacity: 0, scale: 0.94 },
                  {
                    opacity: 1,
                    scale: 1,
                    duration: CELL_DURATION,
                    ease: "power2.out",
                    stagger: { each: STAGGER_SECONDS, from: "start" },
                  },
                  ASSEMBLE_START,
                );
    
                // HOLD: deliberately still. OUT: the whole proof wall leaves once
                // with the production exit curve, never during the elastic hold.
                timeline.to(stage, { opacity: 0, duration: OUT, ease: "power2.in" }, OUT_START);
    
                timeline.seek(0);
    
                window.__timelines = window.__timelines || {};
                window.__timelines[compositionId] = timeline;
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
  P.define("logo-wall", {"at":0,"duration":null,"motion":null,"exit":false,"rows":3,"cols":5,"stagger":45}, (tl, target, v) => {
    const root = P.one(target, "logo-wall");
    if (v.rows != null) P.num("logo-wall", "rows", v.rows, 2, 4);
    if (v.cols != null) P.num("logo-wall", "cols", v.cols, 3, 6);
    if (v.stagger != null) P.num("logo-wall", "stagger", v.stagger, 20, 75);
    const p = P.plan(v, NATURAL, { hold: 0 });
    if (root.dataset.mpCat) throw new Error("E_PRIM_TARGET logo-wall: the target is already mounted");
    root.dataset.mpCat = "logo-wall";
    root.classList.add(ROOT);
    const W = root.offsetWidth || P.tokenPx(root, "w") || 1920, H = root.offsetHeight || P.tokenPx(root, "h") || 1080;
    const s = Math.min(W, H) / 1080, doc = root.ownerDocument;
    const wrap = P.el("div", "mp-cw", root);
    wrap.style.width = W / s + "px"; wrap.style.height = H / s + "px"; wrap.style.transform = "scale(" + s + ")";
    const stage = P.el("div", "mp-cr", wrap);
    stage.id = ROOT_ID;
    for (const k of Object.keys(ATTRS)) stage.setAttribute(k, ATTRS[k]);
    stage.innerHTML = MARKUP;
    const vars = { "rows": v.rows, "cols": v.cols, "stagger": v.stagger };
    const timelines = {};
    const own = { __timelines: timelines, __mpHost: { getVariables: () => vars } };
    const fake = new Proxy(window, {
      get: (t, k) => { if (k in own) return own[k]; const x = window[k]; return typeof x === "function" && !/^[A-Z]/.test(String(k)) ? x.bind(window) : x; },
      set: (t, k, x) => { own[k] = x; if (k === "__timelines") Object.assign(timelines, x); return true; },
      has: (t, k) => k in own || k in window,
    });
    P.afterFonts(() => {
      try { item(scoped(stage, doc), fake); } catch (e) { throw new Error("E_PRIM_ITEM logo-wall: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
      try {
      const kids = Object.keys(timelines).map((n) => timelines[n]);
      if (!kids.length) throw new Error("E_PRIM_PART logo-wall: the item registered no timeline");
      for (const kid of kids) {
        kid.paused(false);
        const dur = kid.duration();
        if (p.k < 1 && dur > 0) kid.timeScale(dur / Math.max(P.frames(1), P.q(dur * p.k)));
        tl.add(kid, p.at);
      }
      } catch (e) { throw new Error("E_PRIM_MOUNT logo-wall: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
    });
    P.exitFade(tl, p, [root]);
    return p.result;
  });
})(window.MosioPrims);
