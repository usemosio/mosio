(function (P) {
  "use strict";
  // Converted from a permissively licensed catalogue item (see primitive.json "source"). The item runs unchanged in a stage
  // whose short side is 1080 px, scaled to the target; its own timeline is nested into yours and time-scaled when the slot is
  // shorter than the item (a longer slot holds the last frame). Colours are theme tokens, fonts are the theme font.
  const ROOT = "mp-c-period-drop";
  const NATURAL = 2.5;
  const MARKUP = "<div id=\"pd-clip\" class=\"pd-stage clip\" data-start=\"0\" data-duration=\"2.5\" data-track-index=\"0\"> <div id=\"pd-line\" class=\"pd-line\"></div> </div>";
  const ATTRS = {"data-composition-id":"period-drop","data-duration":"2.5","data-fps":"30"};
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
                var TOTAL = parseFloat(root.dataset.duration || "2.5");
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
    
                var line = document.getElementById("pd-line");
                var text = str(vars.text, "studio"), speed = num(vars.speed, 1, 0.25, 4);
                var weight = num(vars.font_weight, 800, 100, 900), dotSize = num(vars.dot_size, 0.2, 0.08, 0.5);
                var unit = Math.min(root.clientWidth / 1280, root.clientHeight / 720);
                line.style.color = col(vars.color, "var(--text)");
                line.style.fontWeight = weight; line.style.fontVariationSettings = '"wght" ' + weight;
                var chars = Array.from(text).map(function (ch) {
                  var cell = document.createElement("span"); cell.className = "pd-cell";
                  var inner = document.createElement("span"); inner.className = "pd-char"; inner.textContent = ch;
                  cell.appendChild(inner); line.appendChild(cell); return inner;
                });
                var dotEl = document.createElement("span");
                dotEl.className = "pd-dot"; dotEl.style.width = dotSize + "em"; dotEl.style.height = dotSize + "em";
                dotEl.style.background = col(vars.dot_color, "var(--accent)");
                line.appendChild(dotEl);
                fit(line, 0, num(vars.font_size, 160, 60, 280) * unit, 0.9);
                var drop = 0.62 * root.clientHeight;
                var DROP = 20, FALL = 12, REST = 0.35, BOUNCES = 2, STRETCH = 0.3, SQUASH = 0.22, RECOVER = 1.1;
                var outQuart = function (p) { return 1 - Math.pow(1 - p, 4); };
                var impacts = [DROP + FALL];
                for (var n = 1; n <= BOUNCES; n++) impacts.push(impacts[n - 1] + 2 * Math.pow(REST, n) * FALL);
                // Gravity comes from the fall: g = 2 / fall^2, so the landing speed is 2 / fall.
                function dotAt(t) {
                  if (t < DROP) return { visible: false, y: -1, sx: 1, sy: 1 };
                  var g = 2 / (FALL * FALL), landing = g * FALL, y = 0, sp = 0, deform = 0;
                  if (t < impacts[0]) {
                    var u = t - DROP; y = -1 + 0.5 * g * u * u; sp = g * u; deform = sp / landing;
                  } else {
                    var k = impacts.length - 1;
                    while (k > 0 && t < impacts[k]) k--;
                    var tau = t - impacts[k], bounce = k + 1;
                    var launch = bounce < impacts.length ? Math.pow(REST, bounce) * landing : 0;
                    var flight = launch > 0 ? (2 * launch) / g : 0;
                    if (tau < flight) { y = -(launch * tau - 0.5 * g * tau * tau); sp = Math.abs(launch - g * tau); }
                    var decay = Math.exp(-tau / RECOVER);
                    deform = -Math.pow(REST, k) * decay + (1 - decay) * (sp / landing);
                  }
                  if (Math.abs(deform) < 0.005) deform = 0;
                  var sy = deform >= 0 ? 1 + STRETCH * deform : 1 + SQUASH * Math.max(-1, deform);
                  return { visible: true, y: Math.min(0, y), sx: 1 / sy, sy: sy };
                }
                tick(function (tt) {
                  var t = tt * 30 * speed;
                  chars.forEach(function (el, i) {
                    el.style.transform = "translateY(" + ip(t, 2 * i, 2 * i + 12, 1, 0, outQuart) * 115 + "%)";
                  });
                  var d = dotAt(t);
                  dotEl.style.visibility = d.visible ? "visible" : "hidden";
                  dotEl.style.transform = "translateY(" + d.y * drop + "px) scale(" + d.sx + "," + d.sy + ")";
                });
                var total = parseFloat(root.dataset.duration || "2.5");
                if (tl.duration() < total) tl.to({}, { duration: total - tl.duration() });
                tl.seek(0);
                window.__timelines = window.__timelines || {};
                window.__timelines["period-drop"] = tl;
              })();
            
  }

  // GSAP's CustomEase is not shipped with the engine: a small equivalent for cubic-bezier path data ("x1,y1,x2,y2" or "M0,0 C ... 1,1")
  const CustomEase = {
    create(name, data) {
      const src = String(data);
      if (/[A-BD-LN-Za-bd-ln-z]/.test(src.replace(/e[-+]?\d/gi, ""))) throw new Error("E_PRIM_ITEM period-drop: custom ease path uses commands other than M and C");
      const n = (src.match(/-?\d*\.?\d+/g) || []).map(Number);
      const pts = n.length === 4 && !/[MC]/i.test(src) ? [0, 0, n[0], n[1], n[2], n[3], 1, 1] : n;
      const segs = [];
      for (let i = 2; i + 5 < pts.length; i += 6) segs.push([pts[i - 2], pts[i - 1], pts[i], pts[i + 1], pts[i + 2], pts[i + 3], pts[i + 4], pts[i + 5]]);
      if (!segs.length) throw new Error("E_PRIM_ITEM period-drop: custom ease has no curve");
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
  P.define("period-drop", {"at":0,"duration":null,"motion":null,"exit":false,"color":"var(--text)","dot_color":"var(--accent)","font_size":160,"font_weight":800,"dot_size":0.2,"speed":1,"text":"studio"}, (tl, target, v) => {
    const root = P.one(target, "period-drop");
    if (v.font_size != null) P.num("period-drop", "font_size", v.font_size, 60, 280);
    if (v.font_weight != null) P.num("period-drop", "font_weight", v.font_weight, 100, 900);
    if (v.dot_size != null) P.num("period-drop", "dot_size", v.dot_size, 0.08, 0.5);
    if (v.speed != null) P.num("period-drop", "speed", v.speed, 0.25, 4);
    const p = P.plan(v, NATURAL, { hold: 0 });
    if (root.dataset.mpCat) throw new Error("E_PRIM_TARGET period-drop: the target is already mounted");
    root.dataset.mpCat = "period-drop";
    root.classList.add(ROOT);
    const W = root.offsetWidth || P.tokenPx(root, "w") || 1920, H = root.offsetHeight || P.tokenPx(root, "h") || 1080;
    const s = Math.min(W, H) / 1080, doc = root.ownerDocument;
    const wrap = P.el("div", "mp-cw", root);
    wrap.style.width = W / s + "px"; wrap.style.height = H / s + "px"; wrap.style.transform = "scale(" + s + ")";
    const stage = P.el("div", "mp-cr", wrap);
    stage.id = ROOT_ID;
    for (const k of Object.keys(ATTRS)) stage.setAttribute(k, ATTRS[k]);
    stage.innerHTML = MARKUP;
    const vars = { "color": v.color, "dot_color": v.dot_color, "font_size": v.font_size, "font_weight": v.font_weight, "dot_size": v.dot_size, "speed": v.speed, "text": v.text };
    const timelines = {};
    const own = { __timelines: timelines, __mpHost: { getVariables: () => vars } };
    const fake = new Proxy(window, {
      get: (t, k) => { if (k in own) return own[k]; const x = window[k]; return typeof x === "function" && !/^[A-Z]/.test(String(k)) ? x.bind(window) : x; },
      set: (t, k, x) => { own[k] = x; if (k === "__timelines") Object.assign(timelines, x); return true; },
      has: (t, k) => k in own || k in window,
    });
    P.afterFonts(() => {
      try { item(scoped(stage, doc), fake, CustomEase); } catch (e) { throw new Error("E_PRIM_ITEM period-drop: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
      try {
      const kids = Object.keys(timelines).map((n) => timelines[n]);
      if (!kids.length) throw new Error("E_PRIM_PART period-drop: the item registered no timeline");
      for (const kid of kids) {
        kid.paused(false);
        const dur = kid.duration();
        if (p.k < 1 && dur > 0) kid.timeScale(dur / Math.max(P.frames(1), P.q(dur * p.k)));
        tl.add(kid, p.at);
      }
      } catch (e) { throw new Error("E_PRIM_MOUNT period-drop: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
    });
    P.exitFade(tl, p, [root]);
    return p.result;
  });
})(window.MosioPrims);
