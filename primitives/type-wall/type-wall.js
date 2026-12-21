(function (P) {
  "use strict";
  // Converted from a permissively licensed catalogue item (see primitive.json "source"). The item runs unchanged in a stage
  // whose short side is 1080 px, scaled to the target; its own timeline is nested into yours and time-scaled when the slot is
  // shorter than the item (a longer slot holds the last frame). Colours are theme tokens, fonts are the theme font.
  const ROOT = "mp-c-type-wall";
  const NATURAL = 5;
  const MARKUP = "<div id=\"tw-clip\" class=\"tw-stage clip\" data-start=\"0\" data-duration=\"5\" data-track-index=\"0\"> <svg width=\"0\" height=\"0\" style=\"position:absolute\" aria-hidden=\"true\"> <defs> <filter id=\"tw-outline\"> <feMorphology id=\"tw-erode\" in=\"SourceAlpha\" operator=\"erode\" radius=\"1.5\" result=\"inner\" /> <feComposite in=\"SourceAlpha\" in2=\"inner\" operator=\"out\" result=\"ring\" /> <feFlood id=\"tw-flood\" flood-color=\"var(--text)\" /> <feComposite in2=\"ring\" operator=\"in\" /> </filter> </defs> </svg> <div id=\"tw-rows\"></div> </div>";
  const ATTRS = {"data-composition-id":"type-wall","data-duration":"5","data-fps":"30"};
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
                var TOTAL = parseFloat(root.dataset.duration || "5");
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
    
                var text = str(vars.text, "MOTION"), sep = typeof vars.separator === "string" ? vars.separator : "·";
                var color = col(vars.color, "var(--text)"), accent = col(vars.accent, "var(--accent)"), accentText = col(vars.accent_text, "var(--bg)");
                var seed = num(vars.seed, 7, 0, 99), speed = num(vars.speed, 1, 0.25, 4);
                var W = root.clientWidth, H = root.clientHeight, unit = H / 720;
                var rowH = Math.max(8, num(vars.font_size, 64, 24, 180) * unit);
                document.getElementById("tw-erode").setAttribute("radius", 1.5 * unit);
                document.getElementById("tw-flood").setAttribute("flood-color", color);
                var token = text + " " + sep + " ";
                var reachRows = Math.ceil((H / 2 - rowH / 2) / rowH) + 1;
                var wrap = document.getElementById("tw-rows");
                var styles = ["solid", "narrow", "outline"];
                var NARROW = 0.7275 / 0.8594;
                var easeOutCubic = function (p) { return 1 - Math.pow(1 - p, 3); };
                var rows = [];
                for (var r = -reachRows; r <= reachRows; r++) {
                  var style = r === 0 ? "solid" : styles[((r % 3) + 3) % 3];
                  var narrow = style === "narrow", size = narrow ? rowH * NARROW : rowH;
                  var count = Math.min(48, Math.ceil(W / (Math.max(1, Array.from(token).length) * 0.4 * size)) + 2);
                  var rowEl = document.createElement("div");
                  rowEl.className = "tw-row"; rowEl.style.top = H / 2 + (r - 0.5) * rowH + "px"; rowEl.style.height = rowH + "px";
                  if (r === 0) { var b = document.createElement("div"); b.className = "tw-band"; b.style.background = accent; rowEl.appendChild(b); }
                  var strip = document.createElement("div");
                  strip.className = "tw-strip";
                  strip.style.fontFamily = narrow ? "var(--font-body)" : "var(--font-body)";
                  strip.style.fontSize = size + "px"; strip.style.fontWeight = narrow ? 400 : 900;
                  strip.style.color = r === 0 ? accentText : color;
                  if (style === "outline") strip.style.filter = "url(#tw-outline)";
                  for (var i = 0; i < count; i++) { var sp = document.createElement("span"); sp.textContent = token; strip.appendChild(sp); }
                  rowEl.appendChild(strip);
                  wrap.appendChild(rowEl);
                  var factor = 0.7 + 0.6 * hash01("type-wall-" + seed + "-speed-" + r);
                  rows.push({ r: r, el: rowEl, strip: strip, band: r === 0 ? rowEl.firstChild : null, count: count,
                    velocity: (0.22 * factor) / 30, phase: hash01("type-wall-" + seed + "-phase-" + r), dir: Math.abs(r) % 2 === 0 ? -1 : 1 });
                }
                function fract(x) { return x - Math.floor(x); }
                tick(function (tt) {
                  var t = tt * 30 * speed;
                  var band = ip(t, 6, 20, 0, 1, easeOutCubic);
                  rows.forEach(function (row) {
                    var e = easeOutCubic(Math.min(1, Math.max(0, (t - 2 * Math.abs(row.r)) / 20)));
                    var travel = row.phase + row.velocity * t + 2.5 * e;
                    var shift = row.dir < 0 ? -fract(travel) : fract(travel) - 1;
                    var hidden = (1 - e) * 100 + "%";
                    row.el.style.clipPath = row.dir < 0 ? "inset(0 0 0 " + hidden + ")" : "inset(0 " + hidden + " 0 0)";
                    row.strip.style.transform = "translateX(" + (shift * 100) / row.count + "%)";
                    if (row.band) row.band.style.transform = "scaleX(" + band + ")";
                  });
                });
                var total = parseFloat(root.dataset.duration || "5");
                if (tl.duration() < total) tl.to({}, { duration: total - tl.duration() });
                tl.seek(0);
                window.__timelines = window.__timelines || {};
                window.__timelines["type-wall"] = tl;
              })();
            
  }

  // GSAP's CustomEase is not shipped with the engine: a small equivalent for cubic-bezier path data ("x1,y1,x2,y2" or "M0,0 C ... 1,1")
  const CustomEase = {
    create(name, data) {
      const src = String(data);
      if (/[A-BD-LN-Za-bd-ln-z]/.test(src.replace(/e[-+]?\d/gi, ""))) throw new Error("E_PRIM_ITEM type-wall: custom ease path uses commands other than M and C");
      const n = (src.match(/-?\d*\.?\d+/g) || []).map(Number);
      const pts = n.length === 4 && !/[MC]/i.test(src) ? [0, 0, n[0], n[1], n[2], n[3], 1, 1] : n;
      const segs = [];
      for (let i = 2; i + 5 < pts.length; i += 6) segs.push([pts[i - 2], pts[i - 1], pts[i], pts[i + 1], pts[i + 2], pts[i + 3], pts[i + 4], pts[i + 5]]);
      if (!segs.length) throw new Error("E_PRIM_ITEM type-wall: custom ease has no curve");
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
  P.define("type-wall", {"at":0,"duration":null,"motion":null,"exit":false,"color":"var(--text)","accent":"var(--accent)","accent_text":"var(--bg)","font_size":64,"seed":7,"speed":1,"text":"MOTION","separator":"·"}, (tl, target, v) => {
    const root = P.one(target, "type-wall");
    if (v.font_size != null) P.num("type-wall", "font_size", v.font_size, 24, 180);
    if (v.seed != null) P.num("type-wall", "seed", v.seed, 0, 99);
    if (v.speed != null) P.num("type-wall", "speed", v.speed, 0.25, 4);
    const p = P.plan(v, NATURAL, { hold: 0 });
    if (root.dataset.mpCat) throw new Error("E_PRIM_TARGET type-wall: the target is already mounted");
    root.dataset.mpCat = "type-wall";
    root.classList.add(ROOT);
    const W = root.offsetWidth || P.tokenPx(root, "w") || 1920, H = root.offsetHeight || P.tokenPx(root, "h") || 1080;
    const s = Math.min(W, H) / 1080, doc = root.ownerDocument;
    const wrap = P.el("div", "mp-cw", root);
    wrap.style.width = W / s + "px"; wrap.style.height = H / s + "px"; wrap.style.transform = "scale(" + s + ")";
    const stage = P.el("div", "mp-cr", wrap);
    stage.id = ROOT_ID;
    for (const k of Object.keys(ATTRS)) stage.setAttribute(k, ATTRS[k]);
    stage.innerHTML = MARKUP;
    const vars = { "color": v.color, "accent": v.accent, "accent_text": v.accent_text, "font_size": v.font_size, "seed": v.seed, "speed": v.speed, "text": v.text, "separator": v.separator };
    const timelines = {};
    const own = { __timelines: timelines, __mpHost: { getVariables: () => vars } };
    const fake = new Proxy(window, {
      get: (t, k) => { if (k in own) return own[k]; const x = window[k]; return typeof x === "function" && !/^[A-Z]/.test(String(k)) ? x.bind(window) : x; },
      set: (t, k, x) => { own[k] = x; if (k === "__timelines") Object.assign(timelines, x); return true; },
      has: (t, k) => k in own || k in window,
    });
    P.afterFonts(() => {
      try { item(scoped(stage, doc), fake, CustomEase); } catch (e) { throw new Error("E_PRIM_ITEM type-wall: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
      try {
      const kids = Object.keys(timelines).map((n) => timelines[n]);
      if (!kids.length) throw new Error("E_PRIM_PART type-wall: the item registered no timeline");
      for (const kid of kids) {
        kid.paused(false);
        const dur = kid.duration();
        if (p.k < 1 && dur > 0) kid.timeScale(dur / Math.max(P.frames(1), P.q(dur * p.k)));
        tl.add(kid, p.at);
      }
      } catch (e) { throw new Error("E_PRIM_MOUNT type-wall: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
    });
    P.exitFade(tl, p, [root]);
    return p.result;
  });
})(window.MosioPrims);
