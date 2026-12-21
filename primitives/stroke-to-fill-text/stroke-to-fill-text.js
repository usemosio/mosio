(function (P) {
  "use strict";
  // Converted from a permissively licensed catalogue item (see primitive.json "source"). The item runs unchanged in a stage
  // whose short side is 1080 px, scaled to the target; its own timeline is nested into yours and time-scaled when the slot is
  // shorter than the item (a longer slot holds the last frame). Colours are theme tokens, fonts are the theme font.
  const ROOT = "mp-c-stroke-to-fill-text";
  const NATURAL = 4;
  const MARKUP = "<div id=\"stf-clip\" class=\"stf-stage clip\" data-start=\"0\" data-duration=\"4\" data-track-index=\"0\"> <span id=\"stf-text\" class=\"stf-text\" role=\"img\"></span> </div>";
  const ATTRS = {"data-composition-id":"stroke-to-fill-text","data-duration":"4","data-fps":"30"};
  const ROOT_ID = "root";
  function item(document, window, CustomEase) {
    
              (function () {
                "use strict";
                var root = document.getElementById("root");
                var vars = window.__mpHost && window.__mpHost.getVariables ? window.__mpHost.getVariables() : {};
                function num(v, f, min, max) { var n = Number(v); return Number.isFinite(n) && v !== "" && v !== null ? Math.min(max, Math.max(min, n)) : f; }
                function str(v, f) { return typeof v === "string" && v.trim() ? v : f; }
                function bool(v, f) { if (v === undefined || v === null || v === "") return f; return !(v === false || v === "false" || v === 0 || v === "0"); }
                function pick(v, list, f) { v = String(v); return list.indexOf(v) >= 0 ? v : f; }
                function clamp01(v) { return v < 0 ? 0 : v > 1 ? 1 : v; }
                function lerp(a, b, t) { return a + (b - a) * t; }
                function ramp(v, a, b, from, to, ease) { var p = b === a ? 1 : clamp01((v - a) / (b - a)); if (ease) p = ease(p); return from + (to - from) * p; }
                function bez(x1, y1, x2, y2) {
                  return function (x) {
                    if (x <= 0) return 0;
                    if (x >= 1) return 1;
                    var lo = 0, hi = 1, t = x;
                    for (var i = 0; i < 30; i++) {
                      var cx = 3 * (1 - t) * (1 - t) * t * x1 + 3 * (1 - t) * t * t * x2 + t * t * t;
                      if (cx < x) lo = t; else hi = t;
                      t = (lo + hi) / 2;
                    }
                    return 3 * (1 - t) * (1 - t) * t * y1 + 3 * (1 - t) * t * t * y2 + t * t * t;
                  };
                }
                function mulberry32(a) { return function () { a |= 0; a = (a + 0x6d2b79f5) | 0; var t = Math.imul(a ^ (a >>> 15), 1 | a); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 4294967296; }; }
                function mk(tag, parent, cls, text) { var e = document.createElement(tag); if (cls) e.className = cls; if (text !== undefined) e.textContent = text; if (parent) parent.appendChild(e); return e; }
                var TOTAL = parseFloat(root.dataset.duration || "4");
                // Every frame is drawn from the frame number alone, so seeking anywhere draws the same frame.
                function drive(name, frameFn) {
                  var clock = { f: 0 };
                  var tl = gsap.timeline({ paused: true });
                  tl.to(clock, { f: TOTAL * 30, duration: TOTAL, ease: "none", onUpdate: function () { frameFn(clock.f); } }, 0);
                  frameFn(0);
                  tl.seek(0);
                  window.__timelines = window.__timelines || {};
                  window.__timelines[name] = tl;
                }
    
                // ---- Split text into lines, words and units (characters, words or lines), staggered like source-ui's useSplitText ----
                var ENTER = bez(0.16, 1, 0.3, 1);
                function EXIT(t) { return t * t * t; }
                function splitText(text, mode) {
                  var lines = [], units = [];
                  String(text).split(/\r?\n/).forEach(function (raw) {
                    var words = [];
                    var rawWords = mode === "lines" ? [raw.trim()].filter(Boolean) : raw.split(/\s+/).filter(Boolean);
                    rawWords.forEach(function (w) {
                      var pieces = mode === "chars" ? Array.from(w) : [w];
                      var us = pieces.map(function (p) { var u = { text: p, index: units.length }; units.push(u); return u; });
                      words.push({ units: us });
                    });
                    lines.push({ words: words });
                  });
                  return { lines: lines, units: units };
                }
                function staggerRanks(total, order, seed) {
                  var idx = [], i, mid = (total - 1) / 2;
                  for (i = 0; i < total; i++) idx.push(i);
                  if (order === "end") return idx.map(function (k) { return total - 1 - k; });
                  if (order === "center") return idx.map(function (k) { return Math.round(Math.abs(k - mid)); });
                  if (order === "edges") return idx.map(function (k) { return Math.round(mid - Math.abs(k - mid)); });
                  if (order === "random") {
                    var rng = mulberry32(seed || 1), keys = idx.map(function () { return rng(); });
                    var sorted = idx.slice().sort(function (a, b) { return keys[a] - keys[b]; });
                    var out = new Array(total);
                    sorted.forEach(function (orig, rank) { out[orig] = rank; });
                    return out;
                  }
                  return idx;
                }
                // o: stagger, duration, delay (frames), order, seed, exit (bool), exitFrames
                function makeTiming(split, o) {
                  var rk = staggerRanks(split.units.length, o.order, o.seed);
                  var maxRank = rk.length ? Math.max.apply(null, rk) : 0;
                  var lastEnter = o.delay + maxRank * o.stagger + o.duration;
                  var exitFrames = Math.max(1, Math.round(o.exitFrames || Math.max(6, Math.round(o.duration * 0.7))));
                  var exitStart = null;
                  if (o.exit) exitStart = Math.max(TOTAL * 30 - exitFrames - maxRank * o.stagger, lastEnter);
                  return { ranks: rk, o: o, exitFrames: exitFrames, exitStart: exitStart, lastEnter: lastEnter };
                }
                function unitState(frame, T, u) {
                  var rank = T.ranks[u.index], o = T.o;
                  var start = o.delay + rank * o.stagger;
                  var et = clamp01((frame - start) / o.duration);
                  var enter = ENTER(et), eo = clamp01(et / 0.55);
                  if (T.exitStart === null) return { enter: enter, exit: 0, displace: 1 - enter, opacity: eo, value: enter };
                  var us = T.exitStart + rank * o.stagger;
                  var xt = clamp01((frame - us) / T.exitFrames);
                  var ex = EXIT(xt), xo = 1 - clamp01(xt / 0.7);
                  return { enter: enter, exit: ex, displace: ex > 0 ? ex : 1 - enter, opacity: eo * xo, value: enter * (1 - ex) };
                }
                // Builds lines > words > unit spans into parent. fill(unitEl, u) fills each unit.
                function buildSplit(parent, split, pre, wordGap, fill) {
                  split.lines.forEach(function (line) {
                    var lineEl = mk("span", parent, pre + "-line");
                    line.words.forEach(function (word, wi) {
                      var wordEl = mk("span", lineEl, pre + "-word");
                      if (wi < line.words.length - 1) wordEl.style.marginRight = wordGap + "em";
                      word.units.forEach(function (u) {
                        u.el = mk("span", wordEl, pre + "-unit");
                        fill(u.el, u);
                      });
                    });
                  });
                }
                function splitCss(pre) {
                  return "." + pre + "-text { display: inline-flex; flex-direction: column; align-items: center; text-align: center; max-width: 90%; line-height: 1.15; }\n" +
                    "." + pre + "-line { display: block; white-space: normal; }\n" +
                    "." + pre + "-word { display: inline-block; }\n" +
                    "." + pre + "-unit { display: inline-block; white-space: pre; }\n";
                }
    
                var DEFAULT_TEXT = "Fill it in.", DEF_STAGGER = 3, DEF_DURATION = 24, DEF_EXIT = false;
                var FONTS = { geist: "var(--font-body)", poppins: "var(--font-body)", playfair: '"Playfair Display", Georgia, serif', grotesk: '"Space Grotesk", system-ui, sans-serif' };
                var fontKey = pick(vars.font, ["geist", "poppins", "playfair", "grotesk"], "poppins");
                root.style.fontFamily = FONTS[fontKey];
                var text = str(vars.text, DEFAULT_TEXT);
                var mode = pick(vars.mode, ["chars", "words", "lines"], "chars");
                var MODE_STAGGER = { chars: 2, words: 4, lines: 7 };
                var split = splitText(text, mode);
                var T = makeTiming(split, {
                  stagger: num(vars.stagger_frames, DEF_STAGGER, 0, 20), duration: num(vars.duration_frames, DEF_DURATION, 1, 90), delay: num(vars.delay_frames, 6, 0, 120),
                  order: pick(vars.order, ["start", "end", "center", "edges", "random"], "start"), seed: 1, exit: bool(vars.exit, DEF_EXIT)
                });
    
                var textEl = document.getElementById("stf-text");
                textEl.style.fontSize = num(vars.font_size, 120, 24, 260) + "px";
                textEl.style.fontWeight = String(num(vars.font_weight, 800, 100, 900));
                textEl.style.color = str(vars.color, "var(--text)");
                textEl.setAttribute("aria-label", text);
    
                var strokeColor = str(vars.stroke_color, "var(--text)"), strokeWidth = num(vars.stroke_width, 3, 0.5, 16);
                var dir = pick(vars.direction, ["up", "down", "left", "right"], "up");
                var DIRS = { up: "to top", down: "to bottom", left: "to left", right: "to right" };
                var softness = num(vars.edge_softness, 0.12, 0, 1) * 100, retain = num(vars.stroke_retain, 0.35, 0, 1);
                var outlineFrames = num(vars.outline_frames, 16, 1, 90), delay = T.o.delay;
                var ease = ENTER;
                buildSplit(textEl, split, "stf", 0.26, function (el, u) {
                  u.line = mk("span", el, "stf-line1", u.text);
                  u.line.style.color = "transparent";
                  u.line.style.webkitTextStrokeColor = strokeColor;
                  u.fill = mk("span", el, "stf-fill", u.text);
                  u.fill.setAttribute("aria-hidden", "true");
                });
                function draw(frame) {
                  var outline = ease(clamp01((frame - delay) / outlineFrames));
                  split.units.forEach(function (u) {
                    var s = unitState(frame, T, u);
                    var flooded = ramp(s.enter, 0.1, 1, 0, 1), fp = flooded * (1 - s.exit), stop = fp * 100;
                    var mask = "linear-gradient(" + DIRS[dir] + ", var(--bg) " + stop.toFixed(2) + "%, rgba(0,0,0,0) " + Math.min(100, stop + softness).toFixed(2) + "%)";
                    u.line.style.webkitTextStrokeWidth = (strokeWidth * (1 - (1 - retain) * fp)).toFixed(3) + "px";
                    u.line.style.opacity = String(outline * (1 - s.exit));
                    u.fill.style.opacity = String(s.opacity);
                    u.fill.style.webkitMaskImage = mask;
                    u.fill.style.maskImage = mask;
                  });
                }
                drive("stroke-to-fill-text", draw);
              })();
            
  }

  // GSAP's CustomEase is not shipped with the engine: a small equivalent for cubic-bezier path data ("x1,y1,x2,y2" or "M0,0 C ... 1,1")
  const CustomEase = {
    create(name, data) {
      const src = String(data);
      if (/[A-BD-LN-Za-bd-ln-z]/.test(src.replace(/e[-+]?\d/gi, ""))) throw new Error("E_PRIM_ITEM stroke-to-fill-text: custom ease path uses commands other than M and C");
      const n = (src.match(/-?\d*\.?\d+/g) || []).map(Number);
      const pts = n.length === 4 && !/[MC]/i.test(src) ? [0, 0, n[0], n[1], n[2], n[3], 1, 1] : n;
      const segs = [];
      for (let i = 2; i + 5 < pts.length; i += 6) segs.push([pts[i - 2], pts[i - 1], pts[i], pts[i + 1], pts[i + 2], pts[i + 3], pts[i + 4], pts[i + 5]]);
      if (!segs.length) throw new Error("E_PRIM_ITEM stroke-to-fill-text: custom ease has no curve");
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
  P.define("stroke-to-fill-text", {"at":0,"duration":null,"motion":null,"exit":false,"font_size":120,"color":"var(--text)","font_weight":800,"font":"poppins","mode":"chars","order":"start","stagger_frames":3,"duration_frames":24,"delay_frames":6,"item_exit":false,"stroke_color":"var(--text)","stroke_width":3,"direction":"up","edge_softness":0.12,"stroke_retain":0.35,"outline_frames":16,"text":"Fill it in."}, (tl, target, v) => {
    const root = P.one(target, "stroke-to-fill-text");
    P.oneOf("stroke-to-fill-text", "font", v.font, ["geist","poppins","playfair","grotesk"]);
    P.oneOf("stroke-to-fill-text", "mode", v.mode, ["chars","words","lines"]);
    P.oneOf("stroke-to-fill-text", "order", v.order, ["start","end","center","edges","random"]);
    P.oneOf("stroke-to-fill-text", "direction", v.direction, ["up","down","left","right"]);
    if (v.font_size != null) P.num("stroke-to-fill-text", "font_size", v.font_size, 24, 260);
    if (v.font_weight != null) P.num("stroke-to-fill-text", "font_weight", v.font_weight, 100, 900);
    if (v.stagger_frames != null) P.num("stroke-to-fill-text", "stagger_frames", v.stagger_frames, 0, 20);
    if (v.duration_frames != null) P.num("stroke-to-fill-text", "duration_frames", v.duration_frames, 1, 90);
    if (v.delay_frames != null) P.num("stroke-to-fill-text", "delay_frames", v.delay_frames, 0, 120);
    if (v.stroke_width != null) P.num("stroke-to-fill-text", "stroke_width", v.stroke_width, 0.5, 16);
    if (v.edge_softness != null) P.num("stroke-to-fill-text", "edge_softness", v.edge_softness, 0, 1);
    if (v.stroke_retain != null) P.num("stroke-to-fill-text", "stroke_retain", v.stroke_retain, 0, 1);
    if (v.outline_frames != null) P.num("stroke-to-fill-text", "outline_frames", v.outline_frames, 1, 90);
    const p = P.plan(v, NATURAL, { hold: 0 });
    if (root.dataset.mpCat) throw new Error("E_PRIM_TARGET stroke-to-fill-text: the target is already mounted");
    root.dataset.mpCat = "stroke-to-fill-text";
    root.classList.add(ROOT);
    const W = root.offsetWidth || P.tokenPx(root, "w") || 1920, H = root.offsetHeight || P.tokenPx(root, "h") || 1080;
    const s = Math.min(W, H) / 1080, doc = root.ownerDocument;
    const wrap = P.el("div", "mp-cw", root);
    wrap.style.width = W / s + "px"; wrap.style.height = H / s + "px"; wrap.style.transform = "scale(" + s + ")";
    const stage = P.el("div", "mp-cr", wrap);
    stage.id = ROOT_ID;
    for (const k of Object.keys(ATTRS)) stage.setAttribute(k, ATTRS[k]);
    stage.innerHTML = MARKUP;
    const vars = { "font_size": v.font_size, "color": v.color, "font_weight": v.font_weight, "font": v.font, "mode": v.mode, "order": v.order, "stagger_frames": v.stagger_frames, "duration_frames": v.duration_frames, "delay_frames": v.delay_frames, "exit": v.item_exit, "stroke_color": v.stroke_color, "stroke_width": v.stroke_width, "direction": v.direction, "edge_softness": v.edge_softness, "stroke_retain": v.stroke_retain, "outline_frames": v.outline_frames, "text": v.text };
    const timelines = {};
    const own = { __timelines: timelines, __mpHost: { getVariables: () => vars } };
    const fake = new Proxy(window, {
      get: (t, k) => { if (k in own) return own[k]; const x = window[k]; return typeof x === "function" && !/^[A-Z]/.test(String(k)) ? x.bind(window) : x; },
      set: (t, k, x) => { own[k] = x; if (k === "__timelines") Object.assign(timelines, x); return true; },
      has: (t, k) => k in own || k in window,
    });
    P.afterFonts(() => {
      try { item(scoped(stage, doc), fake, CustomEase); } catch (e) { throw new Error("E_PRIM_ITEM stroke-to-fill-text: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
      try {
      const kids = Object.keys(timelines).map((n) => timelines[n]);
      if (!kids.length) throw new Error("E_PRIM_PART stroke-to-fill-text: the item registered no timeline");
      for (const kid of kids) {
        kid.paused(false);
        const dur = kid.duration();
        if (p.k < 1 && dur > 0) kid.timeScale(dur / Math.max(P.frames(1), P.q(dur * p.k)));
        tl.add(kid, p.at);
      }
      } catch (e) { throw new Error("E_PRIM_MOUNT stroke-to-fill-text: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
    });
    P.exitFade(tl, p, [root]);
    return p.result;
  });
})(window.MosioPrims);
