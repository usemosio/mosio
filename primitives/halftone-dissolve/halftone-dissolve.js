(function (P) {
  "use strict";
  // Converted from a permissively licensed catalogue item (see primitive.json "source"). The item runs unchanged in a stage
  // whose short side is 1080 px, scaled to the target; its own timeline is nested into yours and time-scaled when the slot is
  // shorter than the item (a longer slot holds the last frame). Colours are theme tokens, fonts are the theme font.
  const ROOT = "mp-c-halftone-dissolve";
  const NATURAL = 3.5;
  const MARKUP = "<div id=\"halftone-dissolve-clip\" class=\"htd-clip clip\" data-start=\"0\" data-duration=\"3.5\" data-track-index=\"0\" > <div class=\"htd-stage\"> <div class=\"htd-scene htd-scene-a\"> <div class=\"htd-tile\" style=\"--htd-tile-tint: var(--muted, var(--text-dim))\"> <span class=\"htd-tile-glyph\" aria-hidden=\"true\">A</span> </div> </div> <canvas class=\"htd-ink\" aria-hidden=\"true\"></canvas> <div class=\"htd-scene htd-scene-b\"> <div class=\"htd-tile\" style=\"--htd-tile-tint: var(--htd-accent, var(--main))\"> <span class=\"htd-tile-glyph\" aria-hidden=\"true\">B</span> </div> </div> </div> </div>";
  const ATTRS = {"data-composition-id":"halftone-dissolve","data-duration":"3.5","data-fps":"30"};
  const ROOT_ID = "root";
  function item(document, window) {
    
              (function () {
                "use strict";
    
                var root = document.getElementById("root");
                var stage = root.querySelector(".htd-stage");
                var sceneA = root.querySelector(".htd-scene-a");
                var sceneB = root.querySelector(".htd-scene-b");
                var canvas = root.querySelector(".htd-ink");
                var vars =
                  window.__mpHost && window.__mpHost.getVariables
                    ? window.__mpHost.getVariables()
                    : {};
    
                function num(value, fallback, min, max) {
                  var n = Number(value);
                  if (!isFinite(n)) n = fallback;
                  return Math.max(min, Math.min(max, n));
                }
    
                var dotSize =
                  vars.dot_size === "small" || vars.dot_size === "large" ? vars.dot_size : "medium";
                var direction =
                  vars.direction === "center" || vars.direction === "noise" ? vars.direction : "ltr";
                var exit = vars.exit === "fade" || vars.exit === "up" ? vars.exit : "none";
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
                // The bundler mirrors composition variables as scoped CSS custom
                // props, so this unit's own accent variable shadows the contract
                // --accent token inside the subtree ("blue" is a valid CSS color
                // and would render pure blue). When the shadow is present, fall
                // back to the literal contract value instead of var(--accent).
                var computedAccent = getComputedStyle(root).getPropertyValue("--accent").trim();
                if (
                  computedAccent === "green" ||
                  computedAccent === "blue" ||
                  computedAccent === "violet"
                ) {
                  accentColors.blue = "var(--main)";
                }
                root.style.setProperty("--htd-accent", accentColors[accent]);
    
                // SLOTS. Caller templates live at HOST DOCUMENT level (the mount
                // wipes host-clip children, and templates never render).
                var hostDoc = root.ownerDocument;
                function fillSlot(scene, slotName) {
                  var slotTemplate = null;
                  try {
                    slotTemplate = hostDoc.querySelector('template[data-slot="' + slotName + '"]');
                  } catch (error) {
                    slotTemplate = null;
                  }
                  if (slotTemplate) {
                    scene.querySelector(".htd-tile").remove();
                    scene.appendChild(hostDoc.importNode(slotTemplate.content, true));
                  }
                }
                fillSlot(sceneA, "halftone-dissolve-a");
                fillSlot(sceneB, "halftone-dissolve-b");
    
                // Envelope.
                var duration = Math.max(0.001, parseFloat(root.dataset.duration || "3.5"));
                var OUT = exit === "none" ? 0 : 0.45;
                var DISSOLVE = Math.min(1.3, Math.max(0.4, duration - OUT - 0.6));
                var maxAt = Math.max(0.2, duration - DISSOLVE - OUT - 0.05);
                var dissolveAt = num(vars.dissolve_at, 1.1, 0.2, maxAt);
                var OUT_START = duration - OUT;
    
                // Raster and clip-path basis, fixed once at mount.
                var dpr = Math.min(2, Math.max(1, Number(window.devicePixelRatio) || 1));
                var box = root.getBoundingClientRect();
                var cssW = Math.max(1, Math.round(box.width) || 640);
                var cssH = Math.max(1, Math.round(box.height) || 360);
                canvas.width = Math.round(cssW * dpr);
                canvas.height = Math.round(cssH * dpr);
                var ctx = canvas.getContext("2d");
    
                var probe = hostDoc.createElement("span");
                probe.style.color = accentColors[accent];
                root.appendChild(probe);
                var inkColor = getComputedStyle(probe).color || "var(--main)";
                probe.remove();
    
                // The grid: fixed cells with alternate rows offset half a pitch
                // (the classic halftone stagger). Thresholds order the growth;
                // a seeded jitter keeps every front granular instead of ruled.
                var pitches = { small: 1 / 44, medium: 1 / 30, large: 1 / 20 };
                var cell = Math.max(8, cssW * pitches[dotSize]);
                var cols = Math.ceil(cssW / cell) + 2;
                var rows = Math.ceil(cssH / cell) + 1;
                var R_MAX = cell * 0.78; // overlapping full coverage
                var dots = (function () {
                  var state = 0x4a17f03d;
                  function next() {
                    state = (Math.imul(1664525, state) + 1013904223) >>> 0;
                    return state / 4294967296;
                  }
                  var list = [];
                  var maxDist = Math.hypot(cssW / 2, cssH / 2);
                  for (var r = 0; r < rows; r += 1) {
                    for (var c = 0; c < cols; c += 1) {
                      var x = (c + (r % 2 === 0 ? 0.25 : 0.75)) * cell;
                      var y = (r + 0.5) * cell;
                      var base;
                      if (direction === "center") {
                        base = Math.hypot(x - cssW / 2, y - cssH / 2) / maxDist;
                      } else if (direction === "noise") {
                        base = next();
                      } else {
                        base = x / cssW;
                      }
                      var jitter = direction === "noise" ? 0 : (next() - 0.5) * 0.22;
                      var th = Math.max(0, Math.min(1, base + jitter));
                      list.push({ x: x, y: y, th: th * 0.62 });
                    }
                  }
                  return list;
                })();
    
                function clamp01(v) {
                  return v < 0 ? 0 : v > 1 ? 1 : v;
                }
                function smooth(v) {
                  return v * v * (3 - 2 * v);
                }
    
                // Per-dot growth: the window opens over 38 percent of progress
                // after its threshold; the ink dot leads it by a small offset so
                // each site pops as accent ink before B fills it.
                function windowRadius(dot, p) {
                  return R_MAX * smooth(clamp01((p - dot.th) / 0.38));
                }
                function inkRadius(dot, p) {
                  return R_MAX * smooth(clamp01((p + 0.07 - dot.th) / 0.38));
                }
    
                // One progress object feeds one painter. The painter redraws the
                // ink canvas from scratch and rebuilds B's clip-path string, all
                // a pure function of P.p. The last applied clip string is cached
                // only to skip identical style writes, never to skip repaints of
                // changed frames.
                var P = { p: 0 };
                var lastClip = null;
                function applyClip(value) {
                  if (value !== lastClip) {
                    sceneB.style.clipPath = value;
                    lastClip = value;
                  }
                }
                function paint() {
                  var p = P.p;
                  ctx.clearRect(0, 0, canvas.width, canvas.height);
                  if (p >= 1) {
                    applyClip("none");
                    return;
                  }
                  if (p <= 0) {
                    applyClip('path("M 0 0 Z")');
                    return;
                  }
                  ctx.fillStyle = inkColor;
                  var parts = [];
                  for (var i = 0; i < dots.length; i += 1) {
                    var dot = dots[i];
                    var ri = inkRadius(dot, p);
                    if (ri > 0.25) {
                      ctx.beginPath();
                      ctx.arc(dot.x * dpr, dot.y * dpr, ri * dpr, 0, Math.PI * 2);
                      ctx.fill();
                    }
                    var rw = windowRadius(dot, p);
                    if (rw > 0.25) {
                      var x0 = (dot.x + rw).toFixed(2);
                      var xr = rw.toFixed(2);
                      var yy = dot.y.toFixed(2);
                      parts.push(
                        "M " +
                          x0 +
                          " " +
                          yy +
                          " A " +
                          xr +
                          " " +
                          xr +
                          " 0 1 0 " +
                          (dot.x - rw).toFixed(2) +
                          " " +
                          yy +
                          " A " +
                          xr +
                          " " +
                          xr +
                          " 0 1 0 " +
                          x0 +
                          " " +
                          yy +
                          " Z",
                      );
                    }
                  }
                  applyClip(parts.length ? 'path("' + parts.join(" ") + '")' : 'path("M 0 0 Z")');
                }
    
                gsap.set(stage, { opacity: 1, y: "0cqh" });
    
                var tl = gsap.timeline({
                  paused: true,
                  onUpdate: paint,
                });
    
                // Anchor tween: spans the full authored duration so onUpdate
                // (canvas + clip rebuild) fires for every eventful seek in [0, D]
                // and holds keep tl.time() honest.
                tl.to({ t: 0 }, { t: 1, duration: duration, ease: "none" }, 0);
    
                // The dissolve: one plain-object progress tween. power1.inOut
                // keeps the front unhurried at both ends (smallest-first pops,
                // unforced merge).
                tl.fromTo(P, { p: 0 }, { p: 1, duration: DISSOLVE, ease: "power1.inOut" }, dissolveAt);
    
                // HOLD: dead still on B (clip released, ink canvas clear).
    
                // OUT: optional departure; exit none holds until the frame cuts.
                if (exit === "up") {
                  tl.to(stage, { y: "-4cqh", duration: OUT, ease: "power2.in" }, OUT_START);
                  tl.to(stage, { opacity: 0, duration: OUT, ease: "power2.in" }, OUT_START);
                } else if (exit === "fade") {
                  tl.to(stage, { opacity: 0, duration: OUT, ease: "power2.in" }, OUT_START);
                }
    
                tl.seek(0);
                paint();
                window.__timelines = window.__timelines || {};
                window.__timelines["halftone-dissolve"] = tl;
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
  P.define("halftone-dissolve", {"at":0,"duration":null,"motion":null,"exit":false,"dot_size":"medium","direction":"ltr","dissolve_at":1.1,"accent":"green","item_exit":"none"}, (tl, target, v) => {
    const root = P.one(target, "halftone-dissolve");
    P.oneOf("halftone-dissolve", "dot_size", v.dot_size, ["small","medium","large"]);
    P.oneOf("halftone-dissolve", "direction", v.direction, ["ltr","center","noise"]);
    P.oneOf("halftone-dissolve", "accent", v.accent, ["green","blue","violet"]);
    P.oneOf("halftone-dissolve", "item_exit", v.item_exit, ["none","fade","up"]);
    if (v.dissolve_at != null) P.num("halftone-dissolve", "dissolve_at", v.dissolve_at, 0.2, 10);
    const p = P.plan(v, NATURAL, { hold: 0 });
    if (root.dataset.mpCat) throw new Error("E_PRIM_TARGET halftone-dissolve: the target is already mounted");
    root.dataset.mpCat = "halftone-dissolve";
    root.classList.add(ROOT);
    const W = root.offsetWidth || P.tokenPx(root, "w") || 1920, H = root.offsetHeight || P.tokenPx(root, "h") || 1080;
    const s = Math.min(W, H) / 1080, doc = root.ownerDocument;
    const wrap = P.el("div", "mp-cw", root);
    wrap.style.width = W / s + "px"; wrap.style.height = H / s + "px"; wrap.style.transform = "scale(" + s + ")";
    const stage = P.el("div", "mp-cr", wrap);
    stage.id = ROOT_ID;
    for (const k of Object.keys(ATTRS)) stage.setAttribute(k, ATTRS[k]);
    stage.innerHTML = MARKUP;
    const vars = { "dot_size": v.dot_size, "direction": v.direction, "dissolve_at": v.dissolve_at, "accent": v.accent, "exit": v.item_exit };
    const timelines = {};
    const own = { __timelines: timelines, __mpHost: { getVariables: () => vars } };
    const fake = new Proxy(window, {
      get: (t, k) => { if (k in own) return own[k]; const x = window[k]; return typeof x === "function" && !/^[A-Z]/.test(String(k)) ? x.bind(window) : x; },
      set: (t, k, x) => { own[k] = x; if (k === "__timelines") Object.assign(timelines, x); return true; },
      has: (t, k) => k in own || k in window,
    });
    P.afterFonts(() => {
      try { item(scoped(stage, doc), fake); } catch (e) { throw new Error("E_PRIM_ITEM halftone-dissolve: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
      try {
      const kids = Object.keys(timelines).map((n) => timelines[n]);
      if (!kids.length) throw new Error("E_PRIM_PART halftone-dissolve: the item registered no timeline");
      for (const kid of kids) {
        kid.paused(false);
        const dur = kid.duration();
        if (p.k < 1 && dur > 0) kid.timeScale(dur / Math.max(P.frames(1), P.q(dur * p.k)));
        tl.add(kid, p.at);
      }
      } catch (e) { throw new Error("E_PRIM_MOUNT halftone-dissolve: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
    });
    P.exitFade(tl, p, [root]);
    return p.result;
  });
})(window.MosioPrims);
