(function (P) {
  "use strict";
  // Converted from a permissively licensed catalogue item (see primitive.json "source"). The item runs unchanged in a stage
  // whose short side is 1080 px, scaled to the target; its own timeline is nested into yours and time-scaled when the slot is
  // shorter than the item (a longer slot holds the last frame). Colours are theme tokens, fonts are the theme font.
  const ROOT = "mp-c-chromatic-wave";
  const NATURAL = 5;
  const MARKUP = "<div id=\"cw-clip\" class=\"cw-stage clip\" data-start=\"0\" data-duration=\"5\" data-track-index=\"0\"> <svg id=\"cw-svg\" class=\"cw-svg\" viewBox=\"0 0 1920 1080\" preserveAspectRatio=\"xMidYMid meet\"> <defs> <linearGradient id=\"cw-g\" x1=\"0\" y1=\"0\" x2=\"0\" y2=\"1\"> <stop offset=\"0\" stop-color=\"rgb(128,128,128)\" /> <stop offset=\"0.25\" stop-color=\"rgb(0,0,0)\" /> <stop offset=\"0.5\" stop-color=\"rgb(128,128,128)\" /> <stop offset=\"0.75\" stop-color=\"rgb(255,255,255)\" /> <stop offset=\"1\" stop-color=\"rgb(128,128,128)\" /> </linearGradient> <g id=\"cw-filters\"></g> </defs> <rect id=\"cw-bg\" width=\"1920\" height=\"1080\" fill=\"var(--bg)\" /> <g id=\"cw-passes\"></g> </svg> </div>";
  const ATTRS = {"data-composition-id":"chromatic-wave","data-duration":"5","data-fps":"30"};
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
    
                var NS = "http://www.w3.org/2000/svg";
                var W = 1920, H = 1080;
                var fill = col(vars.fill, "var(--text)");
                var waveHeight = num(vars.wave_height, 28, 0, 40);
                var maxDisp = num(vars.max_displacement_px, 39, 0, 60);
                var turb = num(vars.turbulence, 130, 0, 200);
                document.getElementById("cw-bg").setAttribute("fill", col(vars.background, "var(--bg)"));
                var font = "Arimo, 'Helvetica Neue', Helvetica, Arial, sans-serif";
                function mk(tag, attrs, parent) {
                  var el = document.createElementNS(NS, tag);
                  for (var k in attrs) el.setAttribute(k, attrs[k]);
                  if (parent) parent.appendChild(el);
                  return el;
                }
                // Three passes, one per colour channel, each displaced a little deeper; screen blending sums them back.
                var channels = ["blue", "green", "red"];
                var matrices = {
                  red: "1 0 0 0 0  0 0 0 0 0  0 0 0 0 0  0 0 0 1 0",
                  green: "0 0 0 0 0  0 1 0 0 0  0 0 0 0 0  0 0 0 1 0",
                  blue: "0 0 0 0 0  0 0 0 0 0  0 0 1 0 0  0 0 0 1 0"
                };
                var sigma = Math.sqrt((6 * (27 * 27 - 1)) / 12);
                var offsets = [], images = [];
                var passes = document.getElementById("cw-passes");
                channels.forEach(function (ch, i) {
                  var depth = ((i + 1) / 3) * maxDisp;
                  var f = mk("filter", { id: "cw-f" + i, filterUnits: "userSpaceOnUse", x: 0, y: 0, width: W, height: H, "color-interpolation-filters": "sRGB" }, document.getElementById("cw-filters"));
                  images.push(mk("feImage", { href: mapUri(31, 0), x: 0, y: 0, width: W, height: H, result: "rawMap" }, f));
                  mk("feTurbulence", { type: "turbulence", baseFrequency: 1 / 163, numOctaves: 1, seed: 11, result: "noise" }, f);
                  offsets.push(mk("feOffset", { "in": "noise", dx: 0, dy: 0, result: "noiseMoved" }, f));
                  mk("feDisplacementMap", { "in": "rawMap", in2: "noiseMoved", scale: turb, xChannelSelector: "R", yChannelSelector: "G", result: "turbulentMap" }, f);
                  mk("feGaussianBlur", { "in": "turbulentMap", stdDeviation: sigma, result: "slopeMap" }, f);
                  mk("feDisplacementMap", { "in": "SourceGraphic", in2: "slopeMap", scale: depth, xChannelSelector: "R", yChannelSelector: "R", result: "displaced" }, f);
                  mk("feColorMatrix", { "in": "displaced", type: "matrix", values: matrices[ch] }, f);
                  var g = mk("g", { filter: "url(#cw-f" + i + ")", "class": "cw-pass" }, passes);
                  var k1 = mk("text", { x: 960, y: 444, "text-anchor": "middle", "font-family": font, "font-size": 52, "letter-spacing": 32, fill: fill }, g);
                  k1.textContent = str(vars.kicker, "LIVE");
                  var hd = mk("text", { x: 960, y: 601, "text-anchor": "middle", "font-family": font, "font-weight": 700, "font-size": 174, fill: fill }, g);
                  hd.textContent = str(vars.headline, "MUSIC");
                  var k2 = mk("text", { x: 960, y: 670, "text-anchor": "middle", "font-family": font, "font-size": 52, "letter-spacing": 32, fill: fill }, g);
                  k2.textContent = str(vars.kicker, "LIVE");
                  if (i === 0) { [k1, hd, k2].forEach(function (el) { el.id = "cw-t" + [k1, hd, k2].indexOf(el); }); }
                });
                function mapUri(mapY, phase) {
                  var overhang = 120, segs = 48, paths = "";
                  for (var i = 0; i < 7; i++) {
                    var top = mapY + i * 750 - 147.1 / 2, pts = [], back = [], s, x, y;
                    for (s = 0; s <= segs; s++) {
                      x = -overhang + (s / segs) * (W + overhang * 2);
                      y = top + Math.sin((x / 272) * Math.PI * 2 + phase) * waveHeight;
                      pts.push(x + "," + y);
                    }
                    for (s = 0; s <= segs; s++) {
                      x = -overhang + ((segs - s) / segs) * (W + overhang * 2);
                      y = top + 147.1 + Math.sin((x / 272) * Math.PI * 2 + phase) * waveHeight;
                      back.push(x + "," + y);
                    }
                    paths += '<path d="M' + pts.join("L") + "L" + back.join("L") + 'Z" fill="url(#g)"/>';
                  }
                  var svgText = '<svg xmlns="http://www.w3.org/2000/svg" width="' + W + '" height="' + H + '"><defs><linearGradient id="g" x1="0" y1="0" x2="0" y2="1">' +
                    '<stop offset="0" stop-color="rgb(128,128,128)"/><stop offset="0.25" stop-color="rgb(0,0,0)"/><stop offset="0.5" stop-color="rgb(128,128,128)"/>' +
                    '<stop offset="0.75" stop-color="rgb(255,255,255)"/><stop offset="1" stop-color="rgb(128,128,128)"/></linearGradient></defs>' +
                    '<rect width="' + W + '" height="' + H + '" fill="rgb(128,128,128)"/>' + paths + "</svg>";
                  return "data:image/svg+xml;utf8," + encodeURIComponent(svgText);
                }
                tick(function (t) {
                  var f = t * 30;
                  var uri = mapUri(ip(f, 0, 150, 31, 1560), t * Math.PI * 2);
                  images.forEach(function (im) { im.setAttribute("href", uri); });
                  var ev = t * 50;
                  offsets.forEach(function (o) { o.setAttribute("dx", ev); o.setAttribute("dy", ev * 0.4); });
                });
                var total = parseFloat(root.dataset.duration || "5");
                if (tl.duration() < total) tl.to({}, { duration: total - tl.duration() });
                tl.seek(0);
                window.__timelines = window.__timelines || {};
                window.__timelines["chromatic-wave"] = tl;
              })();
            
  }

  // GSAP's CustomEase is not shipped with the engine: a small equivalent for cubic-bezier path data ("x1,y1,x2,y2" or "M0,0 C ... 1,1")
  const CustomEase = {
    create(name, data) {
      const src = String(data);
      if (/[A-BD-LN-Za-bd-ln-z]/.test(src.replace(/e[-+]?\d/gi, ""))) throw new Error("E_PRIM_ITEM chromatic-wave: custom ease path uses commands other than M and C");
      const n = (src.match(/-?\d*\.?\d+/g) || []).map(Number);
      const pts = n.length === 4 && !/[MC]/i.test(src) ? [0, 0, n[0], n[1], n[2], n[3], 1, 1] : n;
      const segs = [];
      for (let i = 2; i + 5 < pts.length; i += 6) segs.push([pts[i - 2], pts[i - 1], pts[i], pts[i + 1], pts[i + 2], pts[i + 3], pts[i + 4], pts[i + 5]]);
      if (!segs.length) throw new Error("E_PRIM_ITEM chromatic-wave: custom ease has no curve");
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
  P.define("chromatic-wave", {"at":0,"duration":null,"motion":null,"exit":false,"fill":"var(--text)","background":"var(--bg)","wave_height":28,"max_displacement_px":39,"turbulence":130,"headline":"MUSIC","kicker":"LIVE"}, (tl, target, v) => {
    const root = P.one(target, "chromatic-wave");
    if (v.wave_height != null) P.num("chromatic-wave", "wave_height", v.wave_height, 0, 40);
    if (v.max_displacement_px != null) P.num("chromatic-wave", "max_displacement_px", v.max_displacement_px, 0, 60);
    if (v.turbulence != null) P.num("chromatic-wave", "turbulence", v.turbulence, 0, 200);
    const p = P.plan(v, NATURAL, { hold: 0 });
    if (root.dataset.mpCat) throw new Error("E_PRIM_TARGET chromatic-wave: the target is already mounted");
    root.dataset.mpCat = "chromatic-wave";
    root.classList.add(ROOT);
    const W = root.offsetWidth || P.tokenPx(root, "w") || 1920, H = root.offsetHeight || P.tokenPx(root, "h") || 1080;
    const s = Math.min(W, H) / 1080, doc = root.ownerDocument;
    const wrap = P.el("div", "mp-cw", root);
    wrap.style.width = W / s + "px"; wrap.style.height = H / s + "px"; wrap.style.transform = "scale(" + s + ")";
    const stage = P.el("div", "mp-cr", wrap);
    stage.id = ROOT_ID;
    for (const k of Object.keys(ATTRS)) stage.setAttribute(k, ATTRS[k]);
    stage.innerHTML = MARKUP;
    const vars = { "fill": v.fill, "background": v.background, "wave_height": v.wave_height, "max_displacement_px": v.max_displacement_px, "turbulence": v.turbulence, "headline": v.headline, "kicker": v.kicker };
    const timelines = {};
    const own = { __timelines: timelines, __mpHost: { getVariables: () => vars } };
    const fake = new Proxy(window, {
      get: (t, k) => { if (k in own) return own[k]; const x = window[k]; return typeof x === "function" && !/^[A-Z]/.test(String(k)) ? x.bind(window) : x; },
      set: (t, k, x) => { own[k] = x; if (k === "__timelines") Object.assign(timelines, x); return true; },
      has: (t, k) => k in own || k in window,
    });
    P.afterFonts(() => {
      try { item(scoped(stage, doc), fake, CustomEase); } catch (e) { throw new Error("E_PRIM_ITEM chromatic-wave: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
      try {
      const kids = Object.keys(timelines).map((n) => timelines[n]);
      if (!kids.length) throw new Error("E_PRIM_PART chromatic-wave: the item registered no timeline");
      for (const kid of kids) {
        kid.paused(false);
        const dur = kid.duration();
        if (p.k < 1 && dur > 0) kid.timeScale(dur / Math.max(P.frames(1), P.q(dur * p.k)));
        tl.add(kid, p.at);
      }
      } catch (e) { throw new Error("E_PRIM_MOUNT chromatic-wave: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
    });
    P.exitFade(tl, p, [root]);
    return p.result;
  });
})(window.MosioPrims);
