(function (P) {
  "use strict";
  // Converted from a permissively licensed catalogue item (see primitive.json "source"). The item runs unchanged in a stage
  // whose short side is 1080 px, scaled to the target; its own timeline is nested into yours and time-scaled when the slot is
  // shorter than the item (a longer slot holds the last frame). Colours are theme tokens, fonts are the theme font.
  const ROOT = "mp-c-ring-text";
  const NATURAL = 6;
  const MARKUP = "<div id=\"rt-clip\" class=\"rt-stage clip\" data-start=\"0\" data-duration=\"6\" data-track-index=\"0\"> <div id=\"rt-ring\" class=\"rt-ring\"></div> </div>";
  const ATTRS = {"data-composition-id":"ring-text","data-duration":"6","data-fps":"30"};
  const ROOT_ID = "root";
  function item(document, window, CustomEase) {
    
              (function () {
                "use strict";
    
                var root = document.getElementById("root");
                var vars =
                  window.__mpHost && window.__mpHost.getVariables
                    ? window.__mpHost.getVariables()
                    : {};
                function num(value, fallback, min, max) {
                  var n = Number(value);
                  return Number.isFinite(n) ? Math.min(max, Math.max(min, n)) : fallback;
                }
                function str(value, fallback) {
                  return typeof value === "string" && value.trim() ? value : fallback;
                }
                function pick(value, options, fallback) {
                  return options.indexOf(String(value)) >= 0 ? String(value) : fallback;
                }
                function col(value, fallback) {
                  return typeof value === "string" && value ? value : fallback;
                }
                function bool(value, fallback) {
                  if (typeof value === "boolean") return value;
                  if (value === "true") return true;
                  if (value === "false") return false;
                  return fallback;
                }
                function fit(el, maxPx, size, ratio) {
                  // Shrink el's font size until its scrollWidth fits ratio of the frame width.
                  el.style.fontSize = size + "px";
                  var max = Math.max(1, root.clientWidth * (ratio || 0.9));
                  if (el.scrollWidth > max) { size = Math.max(10, size * (max / el.scrollWidth)); el.style.fontSize = size + "px"; }
                  return size;
                }
                
                function ease(name, a, b, c, d) { return CustomEase.create(name, "M0,0 C" + a + "," + b + " " + c + "," + d + " 1,1"); }
                function mulberry32(a) { return function () { a |= 0; a = (a + 0x6d2b79f5) | 0; var t = Math.imul(a ^ (a >>> 15), 1 | a); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 4294967296; }; }
                var tl = gsap.timeline({ paused: true });
                var TOTAL = parseFloat(root.dataset.duration || "6");
                function ip(t, a, b, from, to, e) {
                  var p = b === a ? 1 : (t - a) / (b - a);
                  p = Math.min(1, Math.max(0, p));
                  if (e) p = e(p);
                  return from + (to - from) * p;
                }
                function hash01(seed) {
                  var h = 2166136261;
                  for (var i = 0; i < seed.length; i++) { h ^= seed.charCodeAt(i); h = Math.imul(h, 16777619); }
                  h = Math.imul(h ^ (h >>> 13), 2246822519);
                  return ((h ^ (h >>> 16)) >>> 0) / 4294967296;
                }
                function hashRange(seed, lo, hi) { return lo + hash01(seed) * (hi - lo); }
                // Snap a frame number down to a stop-motion pose.
                function qf(frame, step) { return Math.floor(frame / step + 1e-6) * step; }
                function kf(t, keys, vals, e) {
                  if (t <= keys[0]) return vals[0];
                  for (var i = 0; i < keys.length - 1; i++) if (t <= keys[i + 1]) return ip(t, keys[i], keys[i + 1], vals[i], vals[i + 1], e);
                  return vals[vals.length - 1];
                }
                // Per-frame drawing: a pure function of the timeline time, run from a tween's onUpdate.
                function tick(draw) {
                  tl.to({}, { duration: TOTAL, ease: "none", onUpdate: function () { draw(tl.time()); } }, 0);
                  draw(0);
                }
                var cubOut = ease("cub-out", 0.215, 0.61, 0.355, 1);
                var cubIn = ease("cub-in", 0.55, 0.055, 0.675, 0.19);
                var cubInOut = ease("cub-io", 0.645, 0.045, 0.355, 1);
    
                var stage = document.getElementById("rt-clip"), ring = document.getElementById("rt-ring");
                var text = str(vars.text, "Type in motion"), sep = typeof vars.separator === "string" ? vars.separator : "•";
                var color = col(vars.color, "var(--accent)"), band = col(vars.band, "var(--bg)");
                var fontPx = num(vars.font_size, 40, 16, 90), radius0 = num(vars.radius, 210, 80, 340);
                var tilt = num(vars.tilt, 38, 0, 80), roll = num(vars.roll, -16, -60, 60);
                var period = num(vars.period, 240, 60, 900), speed = num(vars.speed, 1, 0.25, 4);
                var unit = Math.min(root.clientWidth / 1280, root.clientHeight / 720);
                var chars = Array.from(sep ? text + " " + sep + " " : text + " ");
                var fontSpec = "800 " + fontPx * unit + "px Inter";
                var panels = [], builtReal = false, built = false, bandH = 1.5 * fontPx * unit, bleed = 1.5 * Math.max(1, unit);
                var layoutRadius = radius0;
                function build() {
                  ring.textContent = ""; panels = [];
                  var probe = document.createElement("span");
                  probe.style.cssText = "position:absolute;visibility:hidden;white-space:pre;font:" + fontSpec;
                  stage.appendChild(probe);
                  var adv = chars.map(function (c) { probe.textContent = c; return probe.getBoundingClientRect().width / unit; });
                  stage.removeChild(probe);
                  var tokenW = adv.reduce(function (s, a) { return s + Math.max(0, a); }, 0);
                  var circ = Math.max(2 * Math.PI * radius0, tokenW);
                  var repeats = Math.max(1, Math.floor(circ / tokenW));
                  var spacing = (circ - repeats * tokenW) / (repeats * chars.length);
                  layoutRadius = circ / (2 * Math.PI);
                  var travelled = 0;
                  for (var r = 0; r < repeats; r++) for (var c = 0; c < chars.length; c++) {
                    var w = Math.max(0, adv[c]) + spacing, angle = (2 * Math.PI * (travelled + w / 2)) / circ;
                    travelled += w;
                    var wpx = w * unit, el = document.createElement("div");
                    el.className = "rt-panel";
                    el.style.cssText += "left:" + (-wpx / 2 - bleed) + "px;top:" + -bandH / 2 + "px;width:" + (wpx + 2 * bleed) + "px;height:" + bandH + "px;background:" + band + ";color:" + color + ";font-size:" + fontPx * unit + "px;transform:rotateY(" + angle + "rad) translateZ(" + layoutRadius * unit + "px)";
                    var sp = document.createElement("span"); sp.textContent = chars[c]; el.appendChild(sp);
                    ring.appendChild(el); panels.push({ el: sp, angle: angle });
                  }
                }
                var easeOutCubic = function (p) { return 1 - Math.pow(1 - p, 3); };
                stage.style.perspective = 1600 * unit + "px";
                tick(function (tt) {
                  var t = tt * 30 * speed;
                  var ok = !document.fonts || document.fonts.check(fontSpec);
                  if (!built || (ok && !builtReal)) { build(); built = true; builtReal = ok; }
                  var settle = easeOutCubic(Math.min(1, Math.max(0, t / 30)));
                  var spin = (360 * t) / period + 90 * settle;
                  var tl2 = tilt + 6 * Math.sin((2 * Math.PI * t) / 150);
                  stage.style.opacity = ip(t, 0, 12, 0, 1);
                  ring.style.transform = "scale(" + (0.85 + 0.15 * settle) + ") rotateZ(" + roll + "deg) rotateX(" + -tl2 + "deg) rotateY(" + -spin + "deg)";
                  panels.forEach(function (p) {
                    var facing = Math.cos(p.angle - (spin * Math.PI) / 180);
                    p.el.style.opacity = 0.55 + (0.45 * (facing + 1)) / 2;
                  });
                });
                var total = parseFloat(root.dataset.duration || "6");
                if (tl.duration() < total) tl.to({}, { duration: total - tl.duration() });
                tl.seek(0);
                window.__timelines = window.__timelines || {};
                window.__timelines["ring-text"] = tl;
              })();
            
  }

  // GSAP's CustomEase is not shipped with the engine: a small equivalent for cubic-bezier path data ("x1,y1,x2,y2" or "M0,0 C ... 1,1")
  const CustomEase = {
    create(name, data) {
      const src = String(data);
      if (/[A-BD-LN-Za-bd-ln-z]/.test(src.replace(/e[-+]?\d/gi, ""))) throw new Error("E_PRIM_ITEM ring-text: custom ease path uses commands other than M and C");
      const n = (src.match(/-?\d*\.?\d+/g) || []).map(Number);
      const pts = n.length === 4 && !/[MC]/i.test(src) ? [0, 0, n[0], n[1], n[2], n[3], 1, 1] : n;
      const segs = [];
      for (let i = 2; i + 5 < pts.length; i += 6) segs.push([pts[i - 2], pts[i - 1], pts[i], pts[i + 1], pts[i + 2], pts[i + 3], pts[i + 4], pts[i + 5]]);
      if (!segs.length) throw new Error("E_PRIM_ITEM ring-text: custom ease has no curve");
      const bz = (a, b, c, d, t) => { const u = 1 - t; return u * u * u * a + 3 * u * u * t * b + 3 * u * t * t * c + t * t * t * d; };
      const fn = (p) => {
        if (p <= 0) return 0;
        if (p >= 1) return 1;
        let s = segs[segs.length - 1];
        for (const g of segs) if (p <= g[6]) { s = g; break; }
        let lo = 0, hi = 1;
        for (let k = 0; k < 32; k++) { const mid = (lo + hi) / 2; if (bz(s[0], s[2], s[4], s[6], mid) < p) lo = mid; else hi = mid; }
        return bz(s[1], s[3], s[5], s[7], (lo + hi) / 2);
      };
      if (name) gsap.registerEase(name, fn);
      return fn;
    },
  };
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
  P.define("ring-text", {"at":0,"duration":null,"motion":null,"exit":false,"color":"var(--accent)","band":"var(--bg)","radius":210,"font_size":40,"tilt":38,"roll":-16,"period":240,"speed":1,"text":"Type in motion","separator":"•"}, (tl, target, v) => {
    const root = P.one(target, "ring-text");
    if (v.radius != null) P.num("ring-text", "radius", v.radius, 80, 340);
    if (v.font_size != null) P.num("ring-text", "font_size", v.font_size, 16, 90);
    if (v.tilt != null) P.num("ring-text", "tilt", v.tilt, 0, 80);
    if (v.roll != null) P.num("ring-text", "roll", v.roll, -60, 60);
    if (v.period != null) P.num("ring-text", "period", v.period, 60, 900);
    if (v.speed != null) P.num("ring-text", "speed", v.speed, 0.25, 4);
    const p = P.plan(v, NATURAL, { hold: 0 });
    if (root.dataset.mpCat) throw new Error("E_PRIM_TARGET ring-text: the target is already mounted");
    root.dataset.mpCat = "ring-text";
    root.classList.add(ROOT);
    const W = root.offsetWidth || P.tokenPx(root, "w") || 1920, H = root.offsetHeight || P.tokenPx(root, "h") || 1080;
    const s = Math.min(W, H) / 1080, doc = root.ownerDocument;
    const wrap = P.el("div", "mp-cw", root);
    wrap.style.width = W / s + "px"; wrap.style.height = H / s + "px"; wrap.style.transform = "scale(" + s + ")";
    const stage = P.el("div", "mp-cr", wrap);
    stage.id = ROOT_ID;
    for (const k of Object.keys(ATTRS)) stage.setAttribute(k, ATTRS[k]);
    stage.innerHTML = MARKUP;
    const vars = { "color": v.color, "band": v.band, "radius": v.radius, "font_size": v.font_size, "tilt": v.tilt, "roll": v.roll, "period": v.period, "speed": v.speed, "text": v.text, "separator": v.separator };
    const timelines = {};
    const own = { __timelines: timelines, __mpHost: { getVariables: () => vars } };
    const fake = new Proxy(window, {
      get: (t, k) => { if (k in own) return own[k]; const x = window[k]; return typeof x === "function" && !/^[A-Z]/.test(String(k)) ? x.bind(window) : x; },
      set: (t, k, x) => { own[k] = x; if (k === "__timelines") Object.assign(timelines, x); return true; },
      has: (t, k) => k in own || k in window,
    });
    P.afterFonts(() => {
      try { item(scoped(stage, doc), fake, CustomEase); } catch (e) { throw new Error("E_PRIM_ITEM ring-text: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
      try {
      const kids = Object.keys(timelines).map((n) => timelines[n]);
      if (!kids.length) throw new Error("E_PRIM_PART ring-text: the item registered no timeline");
      for (const kid of kids) {
        kid.paused(false);
        const dur = kid.duration();
        if (p.k < 1 && dur > 0) kid.timeScale(dur / Math.max(P.frames(1), P.q(dur * p.k)));
        tl.add(kid, p.at);
      }
      } catch (e) { throw new Error("E_PRIM_MOUNT ring-text: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
    });
    P.exitFade(tl, p, [root]);
    return p.result;
  });
})(window.MosioPrims);
