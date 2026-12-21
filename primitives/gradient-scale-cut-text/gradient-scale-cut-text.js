(function (P) {
  "use strict";
  // Converted from a permissively licensed catalogue item (see primitive.json "source"). The item runs unchanged in a stage
  // whose short side is 1080 px, scaled to the target; its own timeline is nested into yours and time-scaled when the slot is
  // shorter than the item (a longer slot holds the last frame). Colours are theme tokens, fonts are the theme font.
  const ROOT = "mp-c-gradient-scale-cut-text";
  const NATURAL = 1.2;
  const MARKUP = "<div id=\"gsc-clip\" class=\"gsc-stage clip\" data-start=\"0\" data-duration=\"1.2\" data-track-index=\"0\"> <div id=\"gsc-giant\" class=\"gsc-layer\"></div> <div id=\"gsc-compact\" class=\"gsc-layer\"></div> </div>";
  const ATTRS = {"data-composition-id":"gradient-scale-cut-text","data-duration":"1.2","data-fps":"30"};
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
                  return CustomEase.create("gsc-" + id, "M0,0 C" + a + "," + b + " " + c + "," + d + " 1,1");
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
                var TOTAL = parseFloat(root.dataset.duration || "1.2");
                function finish(tl) {
                  if (tl.duration() < TOTAL) tl.to({}, { duration: TOTAL - tl.duration() });
                  tl.seek(0);
                  window.__timelines = window.__timelines || {};
                  window.__timelines["gradient-scale-cut-text"] = tl;
                }
                // interpolate() with clamping, easing given as a function of progress.
                function ip(f, a, b, from, to, ease) {
                  var p = b === a ? 1 : Math.min(1, Math.max(0, (f - a) / (b - a)));
                  return from + (to - from) * (ease ? ease(p) : p);
                }
                var text = str(vars.text, "Introducing");
                var weight = pick(vars.font_weight, ["400", "600", "700", "900"], "700");
                root.style.setProperty("--bg", str(vars.background_color, "var(--bg)"));
                var gStart = str(vars.gradient_start, "var(--accent)");
                var gEnd = str(vars.gradient_end, "var(--text)");
                var ghost = str(vars.ghost_color, "var(--bg)");
                var u = root.clientWidth / 1920;
                var giantSize = num(vars.giant_font_size, 520, 160, 720) * u;
                var compactSize = num(vars.compact_font_size, 132, 40, 240) * u;
                var anchorX = num(vars.anchor_offset_x, -16, -400, 400) * u;
                var giantTravel = num(vars.giant_travel, 400, 0, 800) * u;
                var settleTravel = num(vars.settle_travel, 160, 0, 400) * u;
                var cutFrame = Math.max(num(vars.cut_frame, 13, 4, 24), 1);
                var soft = Math.max(num(vars.reveal_softness, 14, 0, 40), 0);
                var blurPx = Math.max(num(vars.compact_blur, 12, 0, 40), 0) * u;
                var gradient = "linear-gradient(90deg, " + gStart + " 0%, " + gStart + " 4%, " + gEnd + " 26%, " + gEnd + " 100%)";
                function layer(host, size) {
                  var box = document.createElement("div");
                  box.className = "gsc-box";
                  var base = document.createElement("span");
                  base.className = "gsc-text";
                  base.style.color = ghost;
                  var grad = document.createElement("span");
                  grad.className = "gsc-text gsc-grad";
                  grad.style.backgroundImage = gradient;
                  [base, grad].forEach(function (el) { el.textContent = text; el.style.fontSize = size + "px"; el.style.fontWeight = weight; });
                  box.appendChild(base);
                  box.appendChild(grad);
                  host.appendChild(box);
                  return grad;
                }
                var giant = document.getElementById("gsc-giant");
                var compact = document.getElementById("gsc-compact");
                var gradA = layer(giant, giantSize), gradB = layer(compact, compactSize);
    
                var REVEAL_END = 33, SETTLE = 8;
                var revealEase = bz("reveal", 0.22, 0.74, 0.24, 1);
                var out3 = bz("out", 0.215, 0.61, 0.355, 1);
                var P = { f: 0 };
                function apply() {
                  var f = P.f;
                  var rp = ip(f, 0, REVEAL_END, 0.02, 1, revealEase);
                  var edge = rp * (100 + soft / 2);
                  var solid = Math.max(0, edge - soft / 2), fade = edge + soft / 2;
                  var mask = "linear-gradient(90deg, var(--bg) 0%, var(--bg) " + solid + "%, transparent " + fade + "%, transparent " + fade + "%)";
                  gradA.style.webkitMaskImage = gradA.style.maskImage = mask;
                  gradB.style.webkitMaskImage = gradB.style.maskImage = mask;
                  var showGiant = f < cutFrame;
                  giant.style.display = showGiant ? "block" : "none";
                  compact.style.display = showGiant ? "none" : "block";
                  if (showGiant) {
                    var gp = ip(f, 0, Math.max(cutFrame - 1, 1), 0, 1, out3);
                    giant.style.top = "calc(50% + " + -28 * u + "px)";
                    giant.style.left = "calc(50% + " + (anchorX + -48 * u - giantTravel * gp) + "px)";
                    giant.style.transform = "translate3d(0, -50%, 0)";
                  } else {
                    var sp = ip(f, cutFrame, cutFrame + SETTLE, 0, 1, out3);
                    var mp = f < cutFrame + 1 ? 0 : f < cutFrame + 2 ? 0.58 * (f - cutFrame - 1) : f < cutFrame + 4 ? 0.58 + (0.875 - 0.58) * (f - cutFrame - 2) / 2 : ip(f, cutFrame + 4, cutFrame + SETTLE, 0.875, 1);
                    var cx = settleTravel * (1 - mp) + 28 * u * (1 - mp);
                    compact.style.top = "calc(50% + " + 5 * u + "px)";
                    compact.style.left = "calc(50% + " + (anchorX + cx) + "px)";
                    compact.style.filter = "blur(" + blurPx * (1 - sp) + "px)";
                    compact.style.transform = "translate3d(-50%, -50%, 0) scaleX(0.87)";
                  }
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
      if (/[A-BD-LN-Za-bd-ln-z]/.test(src.replace(/e[-+]?\d/gi, ""))) throw new Error("E_PRIM_ITEM gradient-scale-cut-text: custom ease path uses commands other than M and C");
      const n = (src.match(/-?\d*\.?\d+/g) || []).map(Number);
      const pts = n.length === 4 && !/[MC]/i.test(src) ? [0, 0, n[0], n[1], n[2], n[3], 1, 1] : n;
      const segs = [];
      for (let i = 2; i + 5 < pts.length; i += 6) segs.push([pts[i - 2], pts[i - 1], pts[i], pts[i + 1], pts[i + 2], pts[i + 3], pts[i + 4], pts[i + 5]]);
      if (!segs.length) throw new Error("E_PRIM_ITEM gradient-scale-cut-text: custom ease has no curve");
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
  P.define("gradient-scale-cut-text", {"at":0,"duration":null,"motion":null,"exit":false,"giant_font_size":520,"compact_font_size":132,"font_weight":"700","gradient_start":"var(--accent)","gradient_end":"var(--text)","ghost_color":"var(--bg)","background_color":"var(--bg)","anchor_offset_x":-16,"giant_travel":400,"settle_travel":160,"cut_frame":13,"reveal_softness":14,"compact_blur":12,"text":"Introducing"}, (tl, target, v) => {
    const root = P.one(target, "gradient-scale-cut-text");
    P.oneOf("gradient-scale-cut-text", "font_weight", v.font_weight, ["400","600","700","900"]);
    if (v.giant_font_size != null) P.num("gradient-scale-cut-text", "giant_font_size", v.giant_font_size, 160, 720);
    if (v.compact_font_size != null) P.num("gradient-scale-cut-text", "compact_font_size", v.compact_font_size, 40, 240);
    if (v.anchor_offset_x != null) P.num("gradient-scale-cut-text", "anchor_offset_x", v.anchor_offset_x, -400, 400);
    if (v.giant_travel != null) P.num("gradient-scale-cut-text", "giant_travel", v.giant_travel, 0, 800);
    if (v.settle_travel != null) P.num("gradient-scale-cut-text", "settle_travel", v.settle_travel, 0, 400);
    if (v.cut_frame != null) P.num("gradient-scale-cut-text", "cut_frame", v.cut_frame, 4, 24);
    if (v.reveal_softness != null) P.num("gradient-scale-cut-text", "reveal_softness", v.reveal_softness, 0, 40);
    if (v.compact_blur != null) P.num("gradient-scale-cut-text", "compact_blur", v.compact_blur, 0, 40);
    const p = P.plan(v, NATURAL, { hold: 0 });
    if (root.dataset.mpCat) throw new Error("E_PRIM_TARGET gradient-scale-cut-text: the target is already mounted");
    root.dataset.mpCat = "gradient-scale-cut-text";
    root.classList.add(ROOT);
    const W = root.offsetWidth || P.tokenPx(root, "w") || 1920, H = root.offsetHeight || P.tokenPx(root, "h") || 1080;
    const s = Math.min(W, H) / 1080, doc = root.ownerDocument;
    const wrap = P.el("div", "mp-cw", root);
    wrap.style.width = W / s + "px"; wrap.style.height = H / s + "px"; wrap.style.transform = "scale(" + s + ")";
    const stage = P.el("div", "mp-cr", wrap);
    stage.id = ROOT_ID;
    for (const k of Object.keys(ATTRS)) stage.setAttribute(k, ATTRS[k]);
    stage.innerHTML = MARKUP;
    const vars = { "giant_font_size": v.giant_font_size, "compact_font_size": v.compact_font_size, "font_weight": v.font_weight, "gradient_start": v.gradient_start, "gradient_end": v.gradient_end, "ghost_color": v.ghost_color, "background_color": v.background_color, "anchor_offset_x": v.anchor_offset_x, "giant_travel": v.giant_travel, "settle_travel": v.settle_travel, "cut_frame": v.cut_frame, "reveal_softness": v.reveal_softness, "compact_blur": v.compact_blur, "text": v.text };
    const timelines = {};
    const own = { __timelines: timelines, __mpHost: { getVariables: () => vars } };
    const fake = new Proxy(window, {
      get: (t, k) => { if (k in own) return own[k]; const x = window[k]; return typeof x === "function" && !/^[A-Z]/.test(String(k)) ? x.bind(window) : x; },
      set: (t, k, x) => { own[k] = x; if (k === "__timelines") Object.assign(timelines, x); return true; },
      has: (t, k) => k in own || k in window,
    });
    P.afterFonts(() => {
      try { item(scoped(stage, doc), fake, CustomEase); } catch (e) { throw new Error("E_PRIM_ITEM gradient-scale-cut-text: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
      try {
      const kids = Object.keys(timelines).map((n) => timelines[n]);
      if (!kids.length) throw new Error("E_PRIM_PART gradient-scale-cut-text: the item registered no timeline");
      for (const kid of kids) {
        kid.paused(false);
        const dur = kid.duration();
        if (p.k < 1 && dur > 0) kid.timeScale(dur / Math.max(P.frames(1), P.q(dur * p.k)));
        tl.add(kid, p.at);
      }
      } catch (e) { throw new Error("E_PRIM_MOUNT gradient-scale-cut-text: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
    });
    P.exitFade(tl, p, [root]);
    return p.result;
  });
})(window.MosioPrims);
