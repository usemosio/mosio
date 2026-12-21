(function (P) {
  "use strict";
  // Converted from a permissively licensed catalogue item (see primitive.json "source"). The item runs unchanged in a stage
  // whose short side is 1080 px, scaled to the target; its own timeline is nested into yours and time-scaled when the slot is
  // shorter than the item (a longer slot holds the last frame). Colours are theme tokens, fonts are the theme font.
  const ROOT = "mp-c-scramble-in";
  const NATURAL = 4;
  const MARKUP = "<div id=\"si-clip\" class=\"si-stage clip\" data-start=\"0\" data-duration=\"4\" data-track-index=\"0\"> <div id=\"si-block\" class=\"si-block\" role=\"img\"></div> </div>";
  const ATTRS = {"data-composition-id":"scramble-in","data-duration":"4","data-fps":"30"};
  const ROOT_ID = "root";
  function item(document, window, CustomEase) {
    
              (function () {
                "use strict";
    
                var DEFS = [{"id": "text", "type": "string", "role": "content", "label": "Text", "description": "Lines of text, separated by a line break.", "default": "1. Opening Titles - 2:14\n2. Slow Motion - 3:27\n3. Night Drive - 4:58\n4. Paper Planes - 3:45\n5. Interlude - 1:44\n6. Golden Hour - 3:57\n7. Open Road - 3:22\n8. Something About Us - 3:51\n9. Last Light - 5:44\n10. Short Circuit - 3:26"}, {"id": "font_size", "type": "number", "role": "style", "label": "Font size", "description": "Maximum text size in pixels. Long lines shrink to fit the frame.", "default": 34, "min": 12, "max": 120, "step": 1, "unit": "px"}, {"id": "font_weight", "type": "enum", "role": "style", "label": "Font weight", "description": "Weight of the text.", "default": "400", "options": [{"value": "300", "label": "Light"}, {"value": "400", "label": "Regular"}, {"value": "500", "label": "Medium"}, {"value": "600", "label": "Semibold"}]}, {"id": "color", "type": "color", "role": "style", "label": "Color", "description": "Color of the letters that have resolved.", "default": "var(--bg)"}, {"id": "scrambled_color", "type": "color", "role": "style", "label": "Scrambled color", "description": "Color of the random glyphs ahead of the cursor.", "default": "var(--text-dim)"}, {"id": "characters", "type": "string", "role": "content", "label": "Characters", "description": "Pool the random glyphs come from.", "default": "abcdefghijklmnopqrstuvwxyz!@#$%^&*()_+"}, {"id": "line_height", "type": "number", "role": "style", "label": "Line height", "description": "Line height as a multiple of the font size.", "default": 1.6, "min": 1, "max": 3, "step": 0.05}, {"id": "scramble_speed", "type": "number", "role": "motion", "label": "Scramble speed", "description": "Milliseconds per step: each step reveals one more letter.", "default": 25, "min": 10, "max": 200, "step": 5, "unit": "ms"}, {"id": "scrambled_letters", "type": "number", "role": "motion", "label": "Scrambled letters", "description": "How many random glyphs run ahead of the cursor.", "default": 5, "min": 0, "max": 16, "step": 1}, {"id": "line_delay", "type": "number", "role": "motion", "label": "Line delay", "description": "Seconds between the start of one line and the next.", "default": 0.05, "min": 0, "max": 1, "step": 0.01, "unit": "s"}, {"id": "start", "type": "number", "role": "motion", "label": "Start", "description": "Seconds before the first line starts.", "default": 0.2, "min": 0, "max": 3, "step": 0.05, "unit": "s"}];
                var root = document.getElementById("root");
                var raw = window.__mpHost && window.__mpHost.getVariables ? window.__mpHost.getVariables() : {};
                var D = parseFloat(root.dataset.duration || "4");
                function V(id) {
                  var d = null;
                  for (var i = 0; i < DEFS.length; i++) if (DEFS[i].id === id) d = DEFS[i];
                  var v = raw[id];
                  if (v === undefined || v === null || (v === "" && d.type !== "string")) return d.default;
                  if (d.type === "number") { var n = Number(v); return Number.isFinite(n) ? Math.min(d.max, Math.max(d.min, n)) : d.default; }
                  if (d.type === "boolean") return v === true || v === "true";
                  if (d.type === "enum") { for (var j = 0; j < d.options.length; j++) if (String(d.options[j].value) === String(v)) return d.options[j].value; return d.default; }
                  if (d.type === "string") return typeof v === "string" ? v : d.default;
                  return typeof v === "string" && v ? v : d.default;
                }
                function mulberry32(a) { return function () { a |= 0; a = (a + 0x6d2b79f5) | 0; var t = Math.imul(a ^ (a >>> 15), 1 | a); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 4294967296; }; }
                function hash3(a, b, c) { return mulberry32((a * 7919 + b * 104729 + c * 1299709) | 0)(); }
                // Stagger delays in seconds: "first", "last", "center", "random" (seeded shuffle) or an index.
                function stagger(n, from, step, seed) {
                  var out = [], i;
                  if (from === "random") {
                    var rng = mulberry32(seed || 7), idx = [];
                    for (i = 0; i < n; i++) idx.push(i);
                    for (i = n - 1; i > 0; i--) { var j = Math.floor(rng() * (i + 1)); var tmp = idx[i]; idx[i] = idx[j]; idx[j] = tmp; }
                    for (i = 0; i < n; i++) out[idx[i]] = i * step;
                    return out;
                  }
                  for (i = 0; i < n; i++) {
                    var k = from === "last" ? n - 1 - i : from === "center" ? Math.abs(Math.floor(n / 2) - i) : typeof from === "number" ? Math.abs(from - i) : i;
                    out.push(k * step);
                  }
                  return out;
                }
                // Damped spring from 0 to 1 (stiffness/damping/mass or duration/bounce, as Motion defines them).
                function spring(o) {
                  var m = o.mass || 1, k, c;
                  if (o.duration !== undefined) { var w = (2 * Math.PI) / o.duration; k = w * w * m; c = 2 * (1 - (o.bounce || 0)) * Math.sqrt(k * m); }
                  else { k = o.stiffness; c = o.damping; }
                  var w0 = Math.sqrt(k / m), z = c / (2 * Math.sqrt(k * m));
                  function at(t) {
                    if (t <= 0) return 0;
                    if (Math.abs(z - 1) < 1e-6) return 1 - Math.exp(-w0 * t) * (1 + w0 * t);
                    if (z < 1) { var wd = w0 * Math.sqrt(1 - z * z); return 1 - Math.exp(-z * w0 * t) * (Math.cos(wd * t) + ((z * w0) / wd) * Math.sin(wd * t)); }
                    var s = Math.sqrt(z * z - 1), r1 = -w0 * (z - s), r2 = -w0 * (z + s);
                    return 1 - (r2 * Math.exp(r1 * t) - r1 * Math.exp(r2 * t)) / (r2 - r1);
                  }
                  var settle = 6;
                  for (var t = 0.02; t < 6; t += 0.02) {
                    var ok = true;
                    for (var u = t; u < Math.min(t + 0.3, 6); u += 0.05) if (Math.abs(1 - at(u)) > 0.002) { ok = false; break; }
                    if (ok) { settle = t; break; }
                  }
                  return { at: at, duration: settle };
                }
                function fitText(text) { return Array.from(text); }
    
                var block = document.getElementById("si-block");
                var text = V("text") || "Scramble in";
                var lines = text.split("\n");
                block.setAttribute("aria-label", text);
                var longest = 1;
                lines.forEach(function (l) { longest = Math.max(longest, fitText(l).length); });
                block.style.fontSize = "min(" + V("font_size") + "px, calc(88cqw / " + (longest * 0.6).toFixed(2) + "))";
                block.style.fontWeight = V("font_weight");
                block.style.lineHeight = V("line_height");
                block.style.color = V("color");
                var scrambledColor = V("scrambled_color");
                var pool = Array.from(V("characters") || "abc");
                var rows = lines.map(function (l, li) {
                  var row = document.createElement("div"); row.className = "si-line"; row.id = "si-line-" + li; row.setAttribute("aria-hidden", "true");
                  var chars = fitText(l).map(function (ch, j) {
                    var s = document.createElement("span"); s.className = "si-ch"; s.id = "si-ch-" + li + "-" + j;
                    s.textContent = ch; s.style.visibility = "hidden";
                    row.appendChild(s); return { el: s, ch: ch };
                  });
                  if (!chars.length) row.textContent = " ";
                  block.appendChild(row);
                  return chars;
                });
                var count = V("scrambled_letters"), step = V("scramble_speed") / 1000, lineDelay = V("line_delay"), start = V("start");
                var tl = gsap.timeline({ paused: true });
                function draw(t) {
                  for (var li = 0; li < rows.length; li++) {
                    var chars = rows[li], L = chars.length;
                    var n = Math.floor((t - start - li * lineDelay) / step + 1e-6);
                    var v = Math.max(0, Math.min(n, L));
                    var scr = n < 0 ? 0 : Math.min(L - v, count);
                    for (var j = 0; j < L; j++) {
                      var c = chars[j].el;
                      if (n >= 0 && j < v) { c.style.visibility = "visible"; c.style.color = ""; c.textContent = chars[j].ch; }
                      else if (j < v + scr) { c.style.visibility = "visible"; c.style.color = scrambledColor; c.textContent = pool[Math.floor(hash3(li, j, n) * pool.length)]; }
                      else c.style.visibility = "hidden";
                    }
                  }
                }
    
                var clock = { t: 0 };
                tl.to(clock, { t: D, duration: D, ease: "none", onUpdate: function () { draw(clock.t); } }, 0);
                draw(0);
                tl.seek(0);
                window.__timelines = window.__timelines || {};
                window.__timelines["scramble-in"] = tl;
    
              })();
            
  }

  // GSAP's CustomEase is not shipped with the engine: a small equivalent for cubic-bezier path data ("x1,y1,x2,y2" or "M0,0 C ... 1,1")
  const CustomEase = {
    create(name, data) {
      const src = String(data);
      if (/[A-BD-LN-Za-bd-ln-z]/.test(src.replace(/e[-+]?\d/gi, ""))) throw new Error("E_PRIM_ITEM scramble-in: custom ease path uses commands other than M and C");
      const n = (src.match(/-?\d*\.?\d+/g) || []).map(Number);
      const pts = n.length === 4 && !/[MC]/i.test(src) ? [0, 0, n[0], n[1], n[2], n[3], 1, 1] : n;
      const segs = [];
      for (let i = 2; i + 5 < pts.length; i += 6) segs.push([pts[i - 2], pts[i - 1], pts[i], pts[i + 1], pts[i + 2], pts[i + 3], pts[i + 4], pts[i + 5]]);
      if (!segs.length) throw new Error("E_PRIM_ITEM scramble-in: custom ease has no curve");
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
  P.define("scramble-in", {"at":0,"duration":null,"motion":null,"exit":false,"font_size":34,"font_weight":"400","color":"var(--bg)","scrambled_color":"var(--text-dim)","line_height":1.6,"scramble_speed":25,"scrambled_letters":5,"line_delay":0.05,"start":0.2,"text":"1. Opening Titles - 2:14\n2. Slow Motion - 3:27\n3. Night Drive - 4:58\n4. Paper Planes - 3:45\n5. Interlude - 1:44\n6. Golden Hour - 3:57\n7. Open Road - 3:22\n8. Something About Us - 3:51\n9. Last Light - 5:44\n10. Short Circuit - 3:26","characters":"abcdefghijklmnopqrstuvwxyz!@#$%^&*()_+"}, (tl, target, v) => {
    const root = P.one(target, "scramble-in");
    P.oneOf("scramble-in", "font_weight", v.font_weight, ["300","400","500","600"]);
    if (v.font_size != null) P.num("scramble-in", "font_size", v.font_size, 12, 120);
    if (v.line_height != null) P.num("scramble-in", "line_height", v.line_height, 1, 3);
    if (v.scramble_speed != null) P.num("scramble-in", "scramble_speed", v.scramble_speed, 10, 200);
    if (v.scrambled_letters != null) P.num("scramble-in", "scrambled_letters", v.scrambled_letters, 0, 16);
    if (v.line_delay != null) P.num("scramble-in", "line_delay", v.line_delay, 0, 1);
    if (v.start != null) P.num("scramble-in", "start", v.start, 0, 3);
    const p = P.plan(v, NATURAL, { hold: 0 });
    if (root.dataset.mpCat) throw new Error("E_PRIM_TARGET scramble-in: the target is already mounted");
    root.dataset.mpCat = "scramble-in";
    root.classList.add(ROOT);
    const W = root.offsetWidth || P.tokenPx(root, "w") || 1920, H = root.offsetHeight || P.tokenPx(root, "h") || 1080;
    const s = Math.min(W, H) / 1080, doc = root.ownerDocument;
    const wrap = P.el("div", "mp-cw", root);
    wrap.style.width = W / s + "px"; wrap.style.height = H / s + "px"; wrap.style.transform = "scale(" + s + ")";
    const stage = P.el("div", "mp-cr", wrap);
    stage.id = ROOT_ID;
    for (const k of Object.keys(ATTRS)) stage.setAttribute(k, ATTRS[k]);
    stage.innerHTML = MARKUP;
    const vars = { "font_size": v.font_size, "font_weight": v.font_weight, "color": v.color, "scrambled_color": v.scrambled_color, "line_height": v.line_height, "scramble_speed": v.scramble_speed, "scrambled_letters": v.scrambled_letters, "line_delay": v.line_delay, "start": v.start, "text": v.text, "characters": v.characters };
    const timelines = {};
    const own = { __timelines: timelines, __mpHost: { getVariables: () => vars } };
    const fake = new Proxy(window, {
      get: (t, k) => { if (k in own) return own[k]; const x = window[k]; return typeof x === "function" && !/^[A-Z]/.test(String(k)) ? x.bind(window) : x; },
      set: (t, k, x) => { own[k] = x; if (k === "__timelines") Object.assign(timelines, x); return true; },
      has: (t, k) => k in own || k in window,
    });
    P.afterFonts(() => {
      try { item(scoped(stage, doc), fake, CustomEase); } catch (e) { throw new Error("E_PRIM_ITEM scramble-in: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
      try {
      const kids = Object.keys(timelines).map((n) => timelines[n]);
      if (!kids.length) throw new Error("E_PRIM_PART scramble-in: the item registered no timeline");
      for (const kid of kids) {
        kid.paused(false);
        const dur = kid.duration();
        if (p.k < 1 && dur > 0) kid.timeScale(dur / Math.max(P.frames(1), P.q(dur * p.k)));
        tl.add(kid, p.at);
      }
      } catch (e) { throw new Error("E_PRIM_MOUNT scramble-in: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
    });
    P.exitFade(tl, p, [root]);
    return p.result;
  });
})(window.MosioPrims);
