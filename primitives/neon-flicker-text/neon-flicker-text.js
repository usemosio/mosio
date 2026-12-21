(function (P) {
  "use strict";
  // Converted from a permissively licensed catalogue item (see primitive.json "source"). The item runs unchanged in a stage
  // whose short side is 1080 px, scaled to the target; its own timeline is nested into yours and time-scaled when the slot is
  // shorter than the item (a longer slot holds the last frame). Colours are theme tokens, fonts are the theme font.
  const ROOT = "mp-c-neon-flicker-text";
  const NATURAL = 5;
  const MARKUP = "<div id=\"nfl-clip\" class=\"nfl-stage clip\" data-start=\"0\" data-duration=\"5\" data-track-index=\"0\"> <span id=\"nfl-text\" class=\"nfl-text\" role=\"img\"></span> </div>";
  const ATTRS = {"data-composition-id":"neon-flicker-text","data-duration":"5","data-fps":"30"};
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
                var TOTAL = parseFloat(root.dataset.duration || "5");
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
    
                var DEFAULT_TEXT = "Open late.", DEF_STAGGER = 4, DEF_DURATION = 24, DEF_EXIT = true;
                var FONTS = { geist: "var(--font-body)", poppins: "var(--font-body)", playfair: '"Playfair Display", Georgia, serif', grotesk: '"Space Grotesk", system-ui, sans-serif' };
                var fontKey = pick(vars.font, ["geist", "poppins", "playfair", "grotesk"], "geist");
                root.style.fontFamily = FONTS[fontKey];
                var text = str(vars.text, DEFAULT_TEXT);
                var mode = pick(vars.mode, ["chars", "words", "lines"], "chars");
                var MODE_STAGGER = { chars: 2, words: 4, lines: 7 };
                var split = splitText(text, mode);
                var T = makeTiming(split, {
                  stagger: num(vars.stagger_frames, DEF_STAGGER, 0, 20), duration: num(vars.duration_frames, DEF_DURATION, 1, 90), delay: num(vars.delay_frames, 6, 0, 120),
                  order: pick(vars.order, ["start", "end", "center", "edges", "random"], "start"), seed: 1, exit: bool(vars.exit, DEF_EXIT)
                });
    
                var textEl = document.getElementById("nfl-text");
                textEl.style.fontSize = num(vars.font_size, 96, 24, 260) + "px";
                textEl.style.fontWeight = String(num(vars.font_weight, 700, 100, 900));
                textEl.style.color = str(vars.color, "var(--text)");
                textEl.setAttribute("aria-label", text);
    
                var glowColor = str(vars.glow_color, "var(--accent)"), glowSize = num(vars.glow_size, 26, 0, 120), offLevel = num(vars.off_level, 0.14, 0, 0.6);
                var hum = num(vars.hum, 0.12, 0, 0.6), buzz = num(vars.buzz, 0.06, 0, 0.5), flickerOut = bool(vars.flicker_on_exit, true);
                var textColor = str(vars.color, "var(--text)"), offColor = "color-mix(in srgb, " + glowColor + " 16%, transparent)";
                function noise(index, beat, seed) { var v = Math.sin(index * 73.19 + beat * 137.51 + seed * 311.7) * 43758.5453; return v - Math.floor(v); }
                buildSplit(textEl, split, "nfl", 0.26, function (el, u) { el.textContent = u.text; el.style.opacity = "0"; });
                function draw(frame) {
                  split.units.forEach(function (u) {
                    var s = unitState(frame, T, u), st = u.el.style, lit;
                    var striking = s.enter > 0 && s.enter < 1, leaving = flickerOut && s.exit > 0;
                    if (s.enter <= 0) lit = 0;
                    else if (striking) lit = noise(u.index, Math.floor(frame / 2), 1) < 0.22 + 0.78 * s.enter ? 1 : offLevel;
                    else {
                      var wave = 0.5 + 0.5 * Math.sin(frame * 0.42 + u.index * 1.3);
                      var stutter = buzz > 0 && noise(u.index, Math.floor(frame / 3), 8) < buzz;
                      lit = stutter ? offLevel + 0.2 : 1 - hum * wave;
                    }
                    if (leaving && noise(u.index, Math.floor(frame / 2), 4) < s.exit) lit = offLevel;
                    var on = lit > offLevel + 0.001, g = Math.max(0, lit);
                    st.opacity = String(s.enter > 0 ? 1 - s.exit : 0);
                    st.color = on ? textColor : offColor;
                    st.textShadow = on ? [0.16, 0.5, 1, 2.2].map(function (k) { return "0 0 " + (glowSize * k * g).toFixed(1) + "px " + glowColor; }).join(", ") : "none";
                  });
                }
                drive("neon-flicker-text", draw);
              })();
            
  }

  // GSAP's CustomEase is not shipped with the engine: a small equivalent for cubic-bezier path data ("x1,y1,x2,y2" or "M0,0 C ... 1,1")
  const CustomEase = {
    create(name, data) {
      const src = String(data);
      if (/[A-BD-LN-Za-bd-ln-z]/.test(src.replace(/e[-+]?\d/gi, ""))) throw new Error("E_PRIM_ITEM neon-flicker-text: custom ease path uses commands other than M and C");
      const n = (src.match(/-?\d*\.?\d+/g) || []).map(Number);
      const pts = n.length === 4 && !/[MC]/i.test(src) ? [0, 0, n[0], n[1], n[2], n[3], 1, 1] : n;
      const segs = [];
      for (let i = 2; i + 5 < pts.length; i += 6) segs.push([pts[i - 2], pts[i - 1], pts[i], pts[i + 1], pts[i + 2], pts[i + 3], pts[i + 4], pts[i + 5]]);
      if (!segs.length) throw new Error("E_PRIM_ITEM neon-flicker-text: custom ease has no curve");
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
  P.define("neon-flicker-text", {"at":0,"duration":null,"motion":null,"exit":false,"font_size":96,"color":"var(--text)","font_weight":700,"font":"geist","mode":"chars","order":"start","stagger_frames":4,"duration_frames":24,"delay_frames":6,"item_exit":true,"glow_color":"var(--accent)","glow_size":26,"off_level":0.14,"hum":0.12,"buzz":0.06,"flicker_on_exit":true,"text":"Open late."}, (tl, target, v) => {
    const root = P.one(target, "neon-flicker-text");
    P.oneOf("neon-flicker-text", "font", v.font, ["geist","poppins","playfair","grotesk"]);
    P.oneOf("neon-flicker-text", "mode", v.mode, ["chars","words","lines"]);
    P.oneOf("neon-flicker-text", "order", v.order, ["start","end","center","edges","random"]);
    if (v.font_size != null) P.num("neon-flicker-text", "font_size", v.font_size, 24, 260);
    if (v.font_weight != null) P.num("neon-flicker-text", "font_weight", v.font_weight, 100, 900);
    if (v.stagger_frames != null) P.num("neon-flicker-text", "stagger_frames", v.stagger_frames, 0, 20);
    if (v.duration_frames != null) P.num("neon-flicker-text", "duration_frames", v.duration_frames, 1, 90);
    if (v.delay_frames != null) P.num("neon-flicker-text", "delay_frames", v.delay_frames, 0, 120);
    if (v.glow_size != null) P.num("neon-flicker-text", "glow_size", v.glow_size, 0, 120);
    if (v.off_level != null) P.num("neon-flicker-text", "off_level", v.off_level, 0, 0.6);
    if (v.hum != null) P.num("neon-flicker-text", "hum", v.hum, 0, 0.6);
    if (v.buzz != null) P.num("neon-flicker-text", "buzz", v.buzz, 0, 0.5);
    const p = P.plan(v, NATURAL, { hold: 0 });
    if (root.dataset.mpCat) throw new Error("E_PRIM_TARGET neon-flicker-text: the target is already mounted");
    root.dataset.mpCat = "neon-flicker-text";
    root.classList.add(ROOT);
    const W = root.offsetWidth || P.tokenPx(root, "w") || 1920, H = root.offsetHeight || P.tokenPx(root, "h") || 1080;
    const s = Math.min(W, H) / 1080, doc = root.ownerDocument;
    const wrap = P.el("div", "mp-cw", root);
    wrap.style.width = W / s + "px"; wrap.style.height = H / s + "px"; wrap.style.transform = "scale(" + s + ")";
    const stage = P.el("div", "mp-cr", wrap);
    stage.id = ROOT_ID;
    for (const k of Object.keys(ATTRS)) stage.setAttribute(k, ATTRS[k]);
    stage.innerHTML = MARKUP;
    const vars = { "font_size": v.font_size, "color": v.color, "font_weight": v.font_weight, "font": v.font, "mode": v.mode, "order": v.order, "stagger_frames": v.stagger_frames, "duration_frames": v.duration_frames, "delay_frames": v.delay_frames, "exit": v.item_exit, "glow_color": v.glow_color, "glow_size": v.glow_size, "off_level": v.off_level, "hum": v.hum, "buzz": v.buzz, "flicker_on_exit": v.flicker_on_exit, "text": v.text };
    const timelines = {};
    const own = { __timelines: timelines, __mpHost: { getVariables: () => vars } };
    const fake = new Proxy(window, {
      get: (t, k) => { if (k in own) return own[k]; const x = window[k]; return typeof x === "function" && !/^[A-Z]/.test(String(k)) ? x.bind(window) : x; },
      set: (t, k, x) => { own[k] = x; if (k === "__timelines") Object.assign(timelines, x); return true; },
      has: (t, k) => k in own || k in window,
    });
    P.afterFonts(() => {
      try { item(scoped(stage, doc), fake, CustomEase); } catch (e) { throw new Error("E_PRIM_ITEM neon-flicker-text: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
      try {
      const kids = Object.keys(timelines).map((n) => timelines[n]);
      if (!kids.length) throw new Error("E_PRIM_PART neon-flicker-text: the item registered no timeline");
      for (const kid of kids) {
        kid.paused(false);
        const dur = kid.duration();
        if (p.k < 1 && dur > 0) kid.timeScale(dur / Math.max(P.frames(1), P.q(dur * p.k)));
        tl.add(kid, p.at);
      }
      } catch (e) { throw new Error("E_PRIM_MOUNT neon-flicker-text: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
    });
    P.exitFade(tl, p, [root]);
    return p.result;
  });
})(window.MosioPrims);
