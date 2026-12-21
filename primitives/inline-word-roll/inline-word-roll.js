(function (P) {
  "use strict";
  // Converted from a permissively licensed catalogue item (see primitive.json "source"). The item runs unchanged in a stage
  // whose short side is 1080 px, scaled to the target; its own timeline is nested into yours and time-scaled when the slot is
  // shorter than the item (a longer slot holds the last frame). Colours are theme tokens, fonts are the theme font.
  const ROOT = "mp-c-inline-word-roll";
  const NATURAL = 3.5;
  const MARKUP = "<div id=\"iwr-clip\" class=\"iwr-stage clip\" data-start=\"0\" data-duration=\"3.5\" data-track-index=\"0\"> <div id=\"iwr-measure\" class=\"iwr-measure\"></div> <div id=\"iwr-anchor\" class=\"iwr-anchor\"> <div id=\"iwr-row\" class=\"iwr-row\"> <span id=\"iwr-prefix\" class=\"iwr-prefix\"></span> <div id=\"iwr-slot\" class=\"iwr-slot\"><span id=\"iwr-from\" class=\"iwr-word\"></span><span id=\"iwr-to\" class=\"iwr-word\"></span></div> </div> </div> </div>";
  const ATTRS = {"data-composition-id":"inline-word-roll","data-duration":"3.5","data-fps":"30"};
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
                var TOTAL = parseFloat(root.dataset.duration || "3.5");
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
    
                var stage = document.getElementById("iwr-clip");
                var prefix = typeof vars.prefix === "string" ? vars.prefix : "Looking for";
                var suffix = typeof vars.suffix === "string" ? vars.suffix : "?";
                var words = str(vars.text, "leads | customers | subscribers | appointments | demos | quotes | registrants | trials | conversions").split(/[|\n\r]+/).map(function (w) { return w.trim(); }).filter(Boolean);
                if (!words.length) words = ["leads"];
                var size = num(vars.font_size, 60, 16, 260);
                var interval = num(vars.interval, 12, 6, 60), accel = num(vars.acceleration, 0.9, 0.5, 1), trans = num(vars.transition_frames, 6, 1, 20);
                stage.style.color = col(vars.color, "var(--text)");
                stage.style.fontSize = size + "px";
                stage.style.fontWeight = pick(vars.font_weight, ["400", "700"], "400");
                var meas = document.getElementById("iwr-measure");
                var mp = document.createElement("span"); mp.textContent = prefix; meas.appendChild(mp);
                var mw = words.map(function (w) { var s = document.createElement("span"); s.textContent = w + suffix; meas.appendChild(s); return s; });
                var prefixW = mp.getBoundingClientRect().width;
                var widths = mw.map(function (s) { return s.getBoundingClientRect().width; });
                var rowH = size * 1.2, gap = prefix ? size * 0.23 : 0;
                var widest = prefixW + gap + Math.max.apply(null, widths);
                var fitS = Math.min(1, (root.clientWidth * 0.84) / Math.max(1, widest), (root.clientHeight * 0.5) / rowH);
                var anchor = document.getElementById("iwr-anchor"), row = document.getElementById("iwr-row"), slot = document.getElementById("iwr-slot");
                var elPrefix = document.getElementById("iwr-prefix"), elFrom = document.getElementById("iwr-from"), elTo = document.getElementById("iwr-to");
                anchor.style.transform = "scale(" + fitS + ")";
                row.style.height = rowH + "px"; row.style.top = -rowH / 2 + "px";
                elPrefix.textContent = prefix;
                slot.style.height = rowH + "px"; slot.style.left = prefixW + gap + "px";
                var rollEase = ease("iwr-roll", 0.22, 0.75, 0.25, 1);
                var pace = Math.max(trans, interval), rate = accel;
                function stateAt(f) {
                  var start = 0;
                  for (var index = 1; index < words.length; index++) {
                    start += Math.max(trans, pace * Math.pow(rate, index - 1));
                    if (f < start) return { from: index - 1, to: index - 1, p: 1 };
                    if (f < start + trans) return { from: index - 1, to: index, p: Math.min(1, Math.max(0, (f - start) / trans)) };
                  }
                  var last = words.length - 1;
                  return { from: last, to: last, p: 1 };
                }
                tick(function (t) {
                  var st = stateAt(t * 30), moving = st.from !== st.to, p = rollEase(st.p);
                  var fw = widths[st.from], tw = widths[st.to], slotW = fw + (tw - fw) * p;
                  var total = prefixW + gap + slotW;
                  row.style.left = -total / 2 + "px";
                  slot.style.width = Math.max(fw, tw) + size * 0.12 + "px";
                  elFrom.textContent = words[st.from] + suffix;
                  elFrom.style.transform = "translateY(" + (moving ? -p * rowH : 0) + "px)";
                  elFrom.style.opacity = moving ? 1 - Math.min(1, p * 1.2) : 1;
                  elTo.style.display = moving ? "block" : "none";
                  if (moving) {
                    elTo.textContent = words[st.to] + suffix;
                    elTo.style.transform = "translateY(" + (1 - p) * rowH + "px)";
                    elTo.style.opacity = Math.min(1, p * 1.6);
                  }
                });
                var total = parseFloat(root.dataset.duration || "3.5");
                if (tl.duration() < total) tl.to({}, { duration: total - tl.duration() });
                tl.seek(0);
                window.__timelines = window.__timelines || {};
                window.__timelines["inline-word-roll"] = tl;
              })();
            
  }

  // GSAP's CustomEase is not shipped with the engine: a small equivalent for cubic-bezier path data ("x1,y1,x2,y2" or "M0,0 C ... 1,1")
  const CustomEase = {
    create(name, data) {
      const src = String(data);
      if (/[A-BD-LN-Za-bd-ln-z]/.test(src.replace(/e[-+]?\d/gi, ""))) throw new Error("E_PRIM_ITEM inline-word-roll: custom ease path uses commands other than M and C");
      const n = (src.match(/-?\d*\.?\d+/g) || []).map(Number);
      const pts = n.length === 4 && !/[MC]/i.test(src) ? [0, 0, n[0], n[1], n[2], n[3], 1, 1] : n;
      const segs = [];
      for (let i = 2; i + 5 < pts.length; i += 6) segs.push([pts[i - 2], pts[i - 1], pts[i], pts[i + 1], pts[i + 2], pts[i + 3], pts[i + 4], pts[i + 5]]);
      if (!segs.length) throw new Error("E_PRIM_ITEM inline-word-roll: custom ease has no curve");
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
  P.define("inline-word-roll", {"at":0,"duration":null,"motion":null,"exit":false,"font_size":60,"font_weight":"400","interval":12,"acceleration":0.9,"transition_frames":6,"color":"var(--text)","prefix":"Looking for","text":"leads | customers | subscribers | appointments | demos | quotes | registrants | trials | conversions","suffix":"?"}, (tl, target, v) => {
    const root = P.one(target, "inline-word-roll");
    P.oneOf("inline-word-roll", "font_weight", v.font_weight, ["400","700"]);
    if (v.font_size != null) P.num("inline-word-roll", "font_size", v.font_size, 16, 260);
    if (v.interval != null) P.num("inline-word-roll", "interval", v.interval, 6, 60);
    if (v.acceleration != null) P.num("inline-word-roll", "acceleration", v.acceleration, 0.5, 1);
    if (v.transition_frames != null) P.num("inline-word-roll", "transition_frames", v.transition_frames, 1, 20);
    const p = P.plan(v, NATURAL, { hold: 0 });
    if (root.dataset.mpCat) throw new Error("E_PRIM_TARGET inline-word-roll: the target is already mounted");
    root.dataset.mpCat = "inline-word-roll";
    root.classList.add(ROOT);
    const W = root.offsetWidth || P.tokenPx(root, "w") || 1920, H = root.offsetHeight || P.tokenPx(root, "h") || 1080;
    const s = Math.min(W, H) / 1080, doc = root.ownerDocument;
    const wrap = P.el("div", "mp-cw", root);
    wrap.style.width = W / s + "px"; wrap.style.height = H / s + "px"; wrap.style.transform = "scale(" + s + ")";
    const stage = P.el("div", "mp-cr", wrap);
    stage.id = ROOT_ID;
    for (const k of Object.keys(ATTRS)) stage.setAttribute(k, ATTRS[k]);
    stage.innerHTML = MARKUP;
    const vars = { "font_size": v.font_size, "font_weight": v.font_weight, "interval": v.interval, "acceleration": v.acceleration, "transition_frames": v.transition_frames, "color": v.color, "prefix": v.prefix, "text": v.text, "suffix": v.suffix };
    const timelines = {};
    const own = { __timelines: timelines, __mpHost: { getVariables: () => vars } };
    const fake = new Proxy(window, {
      get: (t, k) => { if (k in own) return own[k]; const x = window[k]; return typeof x === "function" && !/^[A-Z]/.test(String(k)) ? x.bind(window) : x; },
      set: (t, k, x) => { own[k] = x; if (k === "__timelines") Object.assign(timelines, x); return true; },
      has: (t, k) => k in own || k in window,
    });
    P.afterFonts(() => {
      try { item(scoped(stage, doc), fake, CustomEase); } catch (e) { throw new Error("E_PRIM_ITEM inline-word-roll: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
      try {
      const kids = Object.keys(timelines).map((n) => timelines[n]);
      if (!kids.length) throw new Error("E_PRIM_PART inline-word-roll: the item registered no timeline");
      for (const kid of kids) {
        kid.paused(false);
        const dur = kid.duration();
        if (p.k < 1 && dur > 0) kid.timeScale(dur / Math.max(P.frames(1), P.q(dur * p.k)));
        tl.add(kid, p.at);
      }
      } catch (e) { throw new Error("E_PRIM_MOUNT inline-word-roll: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
    });
    P.exitFade(tl, p, [root]);
    return p.result;
  });
})(window.MosioPrims);
