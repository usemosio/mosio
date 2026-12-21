(function (P) {
  "use strict";
  // Converted from a permissively licensed catalogue item (see primitive.json "source"). The item runs unchanged in a stage
  // whose short side is 1080 px, scaled to the target; its own timeline is nested into yours and time-scaled when the slot is
  // shorter than the item (a longer slot holds the last frame). Colours are theme tokens, fonts are the theme font.
  const ROOT = "mp-c-ink-bleed-reveal";
  const NATURAL = 4;
  const MARKUP = "<div id=\"ink-bleed-reveal-clip\" class=\"ibr-clip clip\" data-start=\"0\" data-duration=\"4\" data-track-index=\"0\" > <svg aria-hidden=\"true\" width=\"0\" height=\"0\" style=\"position: absolute\"> <defs> <filter id=\"ibr-grain-filter\" x=\"0%\" y=\"0%\" width=\"100%\" height=\"100%\" color-interpolation-filters=\"sRGB\" > <feTurbulence type=\"fractalNoise\" baseFrequency=\"0.82\" numOctaves=\"2\" seed=\"11\" stitchTiles=\"stitch\" result=\"noise\" /> <feColorMatrix in=\"noise\" type=\"matrix\" values=\"0 0 0 0 0  0 0 0 0 0  0 0 0 0 0  0.14 0.14 0.14 0 0\" /> </filter> </defs> </svg> <div class=\"ibr-stage\"> <div class=\"ibr-mark\"> <div class=\"ibr-monogram\"> <span class=\"ibr-monogram-glyph\" aria-hidden=\"true\">H</span> </div> </div> <canvas class=\"ibr-canvas\" aria-hidden=\"true\"></canvas> <div class=\"ibr-grain\"></div> </div> </div>";
  const ATTRS = {"data-composition-id":"ink-bleed-reveal","data-duration":"4","data-fps":"30"};
  const ROOT_ID = "root";
  function item(document, window) {
    
              (function () {
                "use strict";
    
                var root = document.getElementById("root");
                var stage = root.querySelector(".ibr-stage");
                var canvas = root.querySelector(".ibr-canvas");
                var mark = root.querySelector(".ibr-mark");
                var vars =
                  window.__mpHost && window.__mpHost.getVariables
                    ? window.__mpHost.getVariables()
                    : {};
    
                var blobCount = Math.round(Number(vars.blobs));
                if (!Number.isFinite(blobCount)) blobCount = 5;
                blobCount = Math.min(6, Math.max(4, blobCount));
                // Each enum choice routes to a DIFFERENT contract token so the
                // variable stays meaningful under a theme.
                var accentColors = {
                  green: "var(--brand, var(--main))",
                  blue: "var(--accent, var(--main))",
                  violet: "var(--accent-2, var(--main))",
                };
                var accent = Object.prototype.hasOwnProperty.call(accentColors, vars.accent)
                  ? vars.accent
                  : "green";
                var exit = vars.exit === "fade" || vars.exit === "up" ? vars.exit : "none";
    
                root.style.setProperty("--ibr-accent", accentColors[accent]);
    
                // SLOT. Caller templates live at HOST DOCUMENT level (the mount
                // wipes host-clip children, and templates never render). The
                // scoped document proxy filters queries to this composition's
                // subtree, so the lookup deliberately goes through ownerDocument.
                var hostDoc = root.ownerDocument;
                var slotTemplate = null;
                try {
                  slotTemplate = hostDoc.querySelector('template[data-slot="ink-bleed-reveal-mark"]');
                } catch (error) {
                  slotTemplate = null;
                }
                if (slotTemplate) {
                  mark.querySelector(".ibr-monogram").remove();
                  mark.appendChild(hostDoc.importNode(slotTemplate.content, true));
                }
    
                // Envelope: fixed IN/OUT, elastic HOLD, never time-scaled.
                var IN_BASE = 2.8;
                var OUT_BASE = exit === "none" ? 0 : 0.45;
                var duration = Math.max(0.001, parseFloat(root.dataset.duration || "4"));
                var totalBase = Math.max(0.001, IN_BASE + OUT_BASE);
                var scale = duration < totalBase ? duration / totalBase : 1;
                var IN = IN_BASE * scale;
                var OUT = OUT_BASE * scale;
                var HOLD = Math.max(0, duration - (IN + OUT));
                var OUT_START = IN + HOLD;
    
                // Geometry basis is fixed once at mount from the host box, like
                // the particle-image-reveal canvas raster: the same host always
                // yields the same pixel coordinates and blur radius. The display
                // canvas rides the host raster; the goo itself is computed in a
                // low-resolution work buffer (the blur radius dwarfs the lost
                // detail, and the upscale softens the ink edge pleasantly).
                var dpr = Math.min(2, Math.max(1, Number(window.devicePixelRatio) || 1));
                var box = root.getBoundingClientRect();
                var cssW = Math.max(1, Math.round(box.width) || 640);
                var cssH = Math.max(1, Math.round(box.height) || 360);
                var minDim = Math.min(cssW, cssH);
                var cx = cssW / 2;
                var cy = cssH / 2;
                canvas.width = Math.round(cssW * dpr);
                canvas.height = Math.round(cssH * dpr);
                var ctx = canvas.getContext("2d");
                var LOW = 3;
                var work = hostDoc.createElement("canvas");
                work.width = Math.max(1, Math.ceil(cssW / LOW));
                work.height = Math.max(1, Math.ceil(cssH / LOW));
                var workCtx = work.getContext("2d", { willReadFrequently: true });
    
                // Gooey ratio: the blur radius vs. threshold slope is what makes
                // this read as liquid instead of blur. Same math as the classic
                // SVG chain (feGaussianBlur stdDeviation, then feColorMatrix
                // alpha row 22 / -9), computed in-buffer for byte-stable seeks.
                var blurLow = Math.max(2, (minDim * 0.028) / LOW);
    
                // Resolve the ink color to a concrete value once at mount so
                // canvas fills never depend on style recalc during seeks.
                var probe = hostDoc.createElement("span");
                probe.style.color =
                  "color-mix(in srgb, " + accentColors[accent] + " 62%, var(--fg, var(--bg)))";
                root.appendChild(probe);
                var inkColor = getComputedStyle(probe).color || "var(--bg)";
                probe.remove();
    
                // The LCG and every per-blob decision live here. This IIFE runs
                // once before timeline construction; afterwards only the table is
                // read. Blob state at any time is a pure closed-form function of
                // (table row, timeline time). No velocities, no integration.
                var blobRows = (function () {
                  var state = 0x1b1eedca;
                  function next() {
                    state = (Math.imul(1664525, state) + 1013904223) >>> 0;
                    return state / 4294967296;
                  }
                  var rows = [];
                  for (var i = 0; i < blobCount; i += 1) {
                    var angle = (i / blobCount) * Math.PI * 2 + next() * 0.9;
                    rows.push({
                      dirX: Math.cos(angle),
                      dirY: Math.sin(angle),
                      // How far this blob bleeds outward from the drop point.
                      spread: (0.16 + 0.16 * next()) * minDim,
                      // Base diameter; the first blob is the fat mother drop.
                      size: (i === 0 ? 0.34 : 0.14 + 0.12 * next()) * minDim,
                      // Bloom stagger and death schedule, fractions of IN.
                      birth: i === 0 ? 0 : 0.04 + 0.3 * next(),
                      die: 0.5 + 0.16 * next(),
                      // Wobble makes the bleed organic; amplitude rides (1 - die)
                      // so it is exactly zero once the blob is gone.
                      wobbleAmp: (0.02 + 0.03 * next()) * minDim,
                      wobblePhase: next() * Math.PI * 2,
                      wobbleFreq: 2 + Math.floor(next() * 3),
                    });
                  }
                  return rows;
                })();
    
                function clamp01(v) {
                  return v < 0 ? 0 : v > 1 ? 1 : v;
                }
                function easeOutCubic(v) {
                  return 1 - Math.pow(1 - v, 3);
                }
                function easeInOut(v) {
                  return v < 0.5 ? 2 * v * v : 1 - Math.pow(-2 * v + 2, 2) / 2;
                }
    
                // Pure repaint: clear the work buffer, draw every blob from its
                // closed-form (row, p) state, blur, threshold the readback, then
                // blit up to the display canvas. Every step is a pure function
                // of (table, timeline time); no history survives a frame.
                function paint(timeSeconds) {
                  var p = IN > 0 ? clamp01(timeSeconds / IN) : 1;
                  ctx.clearRect(0, 0, canvas.width, canvas.height);
                  // The layer fades over the mark as the last blobs die,
                  // guaranteeing an exactly-empty canvas through the HOLD.
                  var layerAlpha = 1 - clamp01((p - 0.86) / 0.12);
                  if (layerAlpha === 0) return;
                  workCtx.filter = "none";
                  workCtx.clearRect(0, 0, work.width, work.height);
                  workCtx.filter = "blur(" + blurLow + "px)";
                  workCtx.fillStyle = inkColor;
                  var drew = false;
                  for (var i = 0; i < blobRows.length; i += 1) {
                    var row = blobRows[i];
                    // Bloom: the blob surfaces and bleeds outward.
                    var grow = easeOutCubic(clamp01((p - row.birth) / 0.34));
                    // Settle: the ink pulls back to the drop point and dies.
                    // Every die ramp completes by p = 0.97 exactly.
                    var die = easeInOut(clamp01((p - row.die) / (0.97 - row.die)));
                    var r = (row.size / 2) * grow * (1 - die);
                    if (r <= 0.01) continue;
                    var reach = row.spread * grow * (1 - die);
                    var wob =
                      Math.sin(p * Math.PI * 2 * row.wobbleFreq + row.wobblePhase) *
                      row.wobbleAmp *
                      grow *
                      (1 - die);
                    var x = cx + row.dirX * reach + wob * row.dirY;
                    var y = cy + row.dirY * reach - wob * row.dirX;
                    workCtx.beginPath();
                    workCtx.arc(x / LOW, y / LOW, r / LOW, 0, Math.PI * 2);
                    workCtx.fill();
                    drew = true;
                  }
                  workCtx.filter = "none";
                  if (!drew) return;
                  // The colormatrix threshold (alpha row 22 / -9) applied to the
                  // blurred buffer: this snap is what turns overlap into goo.
                  var image = workCtx.getImageData(0, 0, work.width, work.height);
                  var data = image.data;
                  for (var j = 3; j < data.length; j += 4) {
                    var a = (data[j] / 255) * 22 - 9;
                    data[j] = a <= 0 ? 0 : a >= 1 ? 255 : Math.round(a * 255);
                  }
                  workCtx.putImageData(image, 0, 0);
                  ctx.globalAlpha = layerAlpha;
                  ctx.drawImage(work, 0, 0, canvas.width, canvas.height);
                  ctx.globalAlpha = 1;
                }
    
                gsap.set(stage, { opacity: 1, y: "0cqh" });
                gsap.set(mark, { opacity: 0, scale: 0.94, transformOrigin: "50% 50%" });
    
                var tl = gsap.timeline({
                  paused: true,
                  onUpdate: function () {
                    paint(tl.time());
                  },
                });
    
                // Anchor tween: an inert plain-object tween spanning the full
                // authored duration so tl.time() covers [0, D] and onUpdate
                // (the blob painter) fires for every eventful seek anywhere in
                // the piece, including the hold.
                tl.to({ p: 0 }, { p: 1, duration: duration, ease: "none" }, 0);
    
                // IN: the crisp mark resolves beneath the contracting puddle.
                // Both endpoints authored; the ink supplies the drama, the mark
                // lands with one restrained settle.
                tl.fromTo(
                  mark,
                  { opacity: 0 },
                  { opacity: 1, duration: IN * 0.34, ease: "power2.out" },
                  IN * 0.52,
                );
                tl.fromTo(
                  mark,
                  { scale: 0.94 },
                  { scale: 1, duration: IN * 0.4, ease: "power2.out" },
                  IN * 0.52,
                );
    
                // HOLD: truly still. The goo canvas is one clear rect (every
                // blob dead, layer alpha zero) and the grain is a static seeded
                // raster.
    
                // OUT: optional departure; exit none holds until the frame cuts.
                if (exit === "up") {
                  tl.to(stage, { y: "-4cqh", duration: OUT, ease: "power2.in" }, OUT_START);
                  tl.to(stage, { opacity: 0, duration: OUT, ease: "power2.in" }, OUT_START);
                } else if (exit === "fade") {
                  tl.to(stage, { opacity: 0, duration: OUT, ease: "power2.in" }, OUT_START);
                }
    
                tl.seek(0);
                paint(0);
                window.__timelines = window.__timelines || {};
                window.__timelines["ink-bleed-reveal"] = tl;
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
  P.define("ink-bleed-reveal", {"at":0,"duration":null,"motion":null,"exit":false,"blobs":5,"accent":"green","item_exit":"none"}, (tl, target, v) => {
    const root = P.one(target, "ink-bleed-reveal");
    P.oneOf("ink-bleed-reveal", "accent", v.accent, ["green","blue","violet"]);
    P.oneOf("ink-bleed-reveal", "item_exit", v.item_exit, ["none","fade","up"]);
    if (v.blobs != null) P.num("ink-bleed-reveal", "blobs", v.blobs, 4, 6);
    const p = P.plan(v, NATURAL, { hold: 0 });
    if (root.dataset.mpCat) throw new Error("E_PRIM_TARGET ink-bleed-reveal: the target is already mounted");
    root.dataset.mpCat = "ink-bleed-reveal";
    root.classList.add(ROOT);
    const W = root.offsetWidth || P.tokenPx(root, "w") || 1920, H = root.offsetHeight || P.tokenPx(root, "h") || 1080;
    const s = Math.min(W, H) / 1080, doc = root.ownerDocument;
    const wrap = P.el("div", "mp-cw", root);
    wrap.style.width = W / s + "px"; wrap.style.height = H / s + "px"; wrap.style.transform = "scale(" + s + ")";
    const stage = P.el("div", "mp-cr", wrap);
    stage.id = ROOT_ID;
    for (const k of Object.keys(ATTRS)) stage.setAttribute(k, ATTRS[k]);
    stage.innerHTML = MARKUP;
    const vars = { "blobs": v.blobs, "accent": v.accent, "exit": v.item_exit };
    const timelines = {};
    const own = { __timelines: timelines, __mpHost: { getVariables: () => vars } };
    const fake = new Proxy(window, {
      get: (t, k) => { if (k in own) return own[k]; const x = window[k]; return typeof x === "function" && !/^[A-Z]/.test(String(k)) ? x.bind(window) : x; },
      set: (t, k, x) => { own[k] = x; if (k === "__timelines") Object.assign(timelines, x); return true; },
      has: (t, k) => k in own || k in window,
    });
    P.afterFonts(() => {
      try { item(scoped(stage, doc), fake); } catch (e) { throw new Error("E_PRIM_ITEM ink-bleed-reveal: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
      try {
      const kids = Object.keys(timelines).map((n) => timelines[n]);
      if (!kids.length) throw new Error("E_PRIM_PART ink-bleed-reveal: the item registered no timeline");
      for (const kid of kids) {
        kid.paused(false);
        const dur = kid.duration();
        if (p.k < 1 && dur > 0) kid.timeScale(dur / Math.max(P.frames(1), P.q(dur * p.k)));
        tl.add(kid, p.at);
      }
      } catch (e) { throw new Error("E_PRIM_MOUNT ink-bleed-reveal: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
    });
    P.exitFade(tl, p, [root]);
    return p.result;
  });
})(window.MosioPrims);
