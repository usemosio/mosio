(function (P) {
  "use strict";
  // Converted from a permissively licensed catalogue item (see primitive.json "source"). The item runs unchanged in a stage
  // whose short side is 1080 px, scaled to the target; its own timeline is nested into yours and time-scaled when the slot is
  // shorter than the item (a longer slot holds the last frame). Colours are theme tokens, fonts are the theme font.
  const ROOT = "mp-c-zoom-words";
  const NATURAL = 2.5;
  const MARKUP = "<div id=\"zmw-clip\" class=\"zmw-stage clip\" data-start=\"0\" data-duration=\"2.5\" data-track-index=\"0\"> <div id=\"zmw-world\" class=\"zmw-world\"> <div id=\"zmw-head\" class=\"zmw-head\"><span id=\"zmw-line\" class=\"zmw-line\"></span></div> </div> </div>";
  const ATTRS = {"data-composition-id":"zoom-words","data-duration":"2.5","data-fps":"30"};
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
                function pick(value, list, fallback) {
                  return list.indexOf(String(value)) >= 0 ? String(value) : fallback;
                }
                
                function bz(id, a, b, c, d) {
                  return CustomEase.create("zmw-" + id, "M0,0 C" + a + "," + b + " " + c + "," + d + " 1,1");
                }
                // interpolate(frame, [a, b], [from, to], { easing }) as a tween (frames at 30 fps).
                function tw(tl, el, from, to, a, b, ease, keep) {
                  var t = Object.assign({}, to, { duration: (b - a) / 30, ease: ease || "none", immediateRender: !keep });
                  tl.fromTo(el, from, t, a / 30);
                }
                // Shrink an element's font size so it fits a fraction of the frame width.
                function fit(el, size, frac) {
                  el.style.fontSize = size + "px";
                  var maxWidth = Math.max(1, root.clientWidth * frac);
                  if (el.scrollWidth > maxWidth) {
                    size = Math.max(12, size * (maxWidth / el.scrollWidth));
                    el.style.fontSize = size + "px";
                  }
                  return size;
                }
                var TOTAL = parseFloat(root.dataset.duration || "2.5");
                function finish(tl) {
                  if (tl.duration() < TOTAL) tl.to({}, { duration: TOTAL - tl.duration() });
                  tl.seek(0);
                  window.__timelines = window.__timelines || {};
                  window.__timelines["zoom-words"] = tl;
                }
                var text = str(vars.text, "Still piecing together tools");
                var weight = pick(vars.font_weight, ["400", "500", "600", "700"], "400");
                if (typeof vars.color === "string" && vars.color) root.style.setProperty("--color", vars.color);
                // interpolate() with clamping, easing given as a function of progress.
                function ip(f, a, b, from, to, ease) {
                  var p = b === a ? 1 : Math.min(1, Math.max(0, (f - a) / (b - a)));
                  return from + (to - from) * (ease ? ease(p) : p);
                }
    
                var size = num(vars.font_size, 64, 12, 160);
                var zoom = num(vars.zoom, 2.2, 1, 4);
                var gap = num(vars.word_gap, 12, 4, 24);
                var anchor = num(vars.anchor, 0.5, 0.2, 0.9);
                var blur = num(vars.blur, 0.04, 0, 0.3);
                var blurFrames = num(vars.blur_frames, 60, 10, 120);
                var world = document.getElementById("zmw-world");
                var head = document.getElementById("zmw-head");
                var line = document.getElementById("zmw-line");
                line.style.fontWeight = weight;
                line.style.fontSize = size + "px";
                head.style.left = anchor * 100 + "%";
                world.style.transform = "scale(" + zoom + ")";
                var words = text.trim().split(/\s+/).filter(Boolean);
                var spans = words.map(function (w, i) {
                  var s = document.createElement("span");
                  s.id = "zmw-word-" + i;
                  s.className = "zmw-word";
                  s.textContent = w + (i < words.length - 1 ? " " : "");
                  line.appendChild(s);
                  return s;
                });
    
                function smooth(t) { var x = Math.min(Math.max(t, 0), 1); return x * x * (3 - 2 * x); }
                function wEm(w) { return Array.from(w).length * 0.52 + 0.3; }
                var phraseEase = bz("phrase", 0.5, 0, 0.7, 0.7);
                var phraseFrames = words.length * gap;
                var totalEm = words.reduce(function (s, w) { return s + wEm(w); }, 0);
                var firstHalf = wEm(words[0]) / 2;
                var lastHalf = wEm(words[words.length - 1]) / 2;
                var travelMax = Math.max(totalEm - lastHalf - firstHalf, 0.001);
                var P = { f: 0 };
                function apply() {
                  var f = P.f;
                  var wp = words.length * ip(f, 0, phraseFrames, 0, 1, phraseEase);
                  var revealed = 0;
                  words.forEach(function (w, i) { revealed += wEm(w) * smooth((wp - i + 0.5) / 2); });
                  var raw = Math.min(Math.max(revealed, 0), travelMax);
                  var cam = firstHalf + travelMax * smooth(raw / travelMax);
                  line.style.transform = "translateX(-" + ((cam / totalEm) * 100).toFixed(3) + "%)";
                  var b = blur * size * zoom * ip(f, 0, blurFrames, 1, 0);
                  world.style.filter = b > 0.05 ? "blur(" + b + "px)" : "none";
                  spans.forEach(function (s, i) {
                    var p = smooth((wp - i + 0.5) / 2);
                    var wb = 0.05 * size * (1 - p);
                    var arrive = 1 - smooth(p * 1.6);
                    s.style.opacity = smooth(p * 1.2);
                    s.style.filter = wb > 0.05 ? "blur(" + wb + "px)" : "none";
                    s.style.transform = "translate(" + 0.16 * size * arrive + "px, " + 0.12 * size * arrive + "px)";
                  });
                }
                apply();
                var tl = gsap.timeline({ paused: true });
                tl.to(P, { f: TOTAL * 30, duration: TOTAL, ease: "none", onUpdate: apply }, 0);
                finish(tl);
              })();
            
  }

  // GSAP's CustomEase is not shipped with the engine: a small equivalent for cubic-bezier path data ("x1,y1,x2,y2" or "M0,0 C ... 1,1")
  const CustomEase = {
    create(name, data) {
      const src = String(data);
      if (/[A-BD-LN-Za-bd-ln-z]/.test(src.replace(/e[-+]?\d/gi, ""))) throw new Error("E_PRIM_ITEM zoom-words: custom ease path uses commands other than M and C");
      const n = (src.match(/-?\d*\.?\d+/g) || []).map(Number);
      const pts = n.length === 4 && !/[MC]/i.test(src) ? [0, 0, n[0], n[1], n[2], n[3], 1, 1] : n;
      const segs = [];
      for (let i = 2; i + 5 < pts.length; i += 6) segs.push([pts[i - 2], pts[i - 1], pts[i], pts[i + 1], pts[i + 2], pts[i + 3], pts[i + 4], pts[i + 5]]);
      if (!segs.length) throw new Error("E_PRIM_ITEM zoom-words: custom ease has no curve");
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
  P.define("zoom-words", {"at":0,"duration":null,"motion":null,"exit":false,"font_size":64,"zoom":2.2,"color":"var(--text-dim)","font_weight":"400","word_gap":12,"anchor":0.5,"blur":0.04,"blur_frames":60,"text":"Still piecing together tools"}, (tl, target, v) => {
    const root = P.one(target, "zoom-words");
    P.oneOf("zoom-words", "font_weight", v.font_weight, ["400","500","600","700"]);
    if (v.font_size != null) P.num("zoom-words", "font_size", v.font_size, 12, 160);
    if (v.zoom != null) P.num("zoom-words", "zoom", v.zoom, 1, 4);
    if (v.word_gap != null) P.num("zoom-words", "word_gap", v.word_gap, 4, 24);
    if (v.anchor != null) P.num("zoom-words", "anchor", v.anchor, 0.2, 0.9);
    if (v.blur != null) P.num("zoom-words", "blur", v.blur, 0, 0.3);
    if (v.blur_frames != null) P.num("zoom-words", "blur_frames", v.blur_frames, 10, 120);
    const p = P.plan(v, NATURAL, { hold: 0 });
    if (root.dataset.mpCat) throw new Error("E_PRIM_TARGET zoom-words: the target is already mounted");
    root.dataset.mpCat = "zoom-words";
    root.classList.add(ROOT);
    const W = root.offsetWidth || P.tokenPx(root, "w") || 1920, H = root.offsetHeight || P.tokenPx(root, "h") || 1080;
    const s = Math.min(W, H) / 1080, doc = root.ownerDocument;
    const wrap = P.el("div", "mp-cw", root);
    wrap.style.width = W / s + "px"; wrap.style.height = H / s + "px"; wrap.style.transform = "scale(" + s + ")";
    const stage = P.el("div", "mp-cr", wrap);
    stage.id = ROOT_ID;
    for (const k of Object.keys(ATTRS)) stage.setAttribute(k, ATTRS[k]);
    stage.innerHTML = MARKUP;
    const vars = { "font_size": v.font_size, "zoom": v.zoom, "color": v.color, "font_weight": v.font_weight, "word_gap": v.word_gap, "anchor": v.anchor, "blur": v.blur, "blur_frames": v.blur_frames, "text": v.text };
    const timelines = {};
    const own = { __timelines: timelines, __mpHost: { getVariables: () => vars } };
    const fake = new Proxy(window, {
      get: (t, k) => { if (k in own) return own[k]; const x = window[k]; return typeof x === "function" && !/^[A-Z]/.test(String(k)) ? x.bind(window) : x; },
      set: (t, k, x) => { own[k] = x; if (k === "__timelines") Object.assign(timelines, x); return true; },
      has: (t, k) => k in own || k in window,
    });
    P.afterFonts(() => {
      try { item(scoped(stage, doc), fake, CustomEase); } catch (e) { throw new Error("E_PRIM_ITEM zoom-words: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
      try {
      const kids = Object.keys(timelines).map((n) => timelines[n]);
      if (!kids.length) throw new Error("E_PRIM_PART zoom-words: the item registered no timeline");
      for (const kid of kids) {
        kid.paused(false);
        const dur = kid.duration();
        if (p.k < 1 && dur > 0) kid.timeScale(dur / Math.max(P.frames(1), P.q(dur * p.k)));
        tl.add(kid, p.at);
      }
      } catch (e) { throw new Error("E_PRIM_MOUNT zoom-words: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
    });
    P.exitFade(tl, p, [root]);
    return p.result;
  });
})(window.MosioPrims);
