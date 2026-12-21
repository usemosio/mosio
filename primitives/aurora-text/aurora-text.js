(function (P) {
  "use strict";
  // Converted from a permissively licensed catalogue item (see primitive.json "source"). The item runs unchanged in a stage
  // whose short side is 1080 px, scaled to the target; its own timeline is nested into yours and time-scaled when the slot is
  // shorter than the item (a longer slot holds the last frame). Colours are theme tokens, fonts are the theme font.
  const ROOT = "mp-c-aurora-text";
  const NATURAL = 5;
  const MARKUP = "<div id=\"aut-clip\" class=\"aut-stage clip\" data-start=\"0\" data-duration=\"5\" data-track-index=\"0\"> <span id=\"aut-line\" class=\"aut-line\"><span id=\"aut-before\"></span><span id=\"aut-aurora\" class=\"aut-aurora\"></span></span> </div>";
  const ATTRS = {"data-composition-id":"aurora-text","data-duration":"5","data-fps":"30"};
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
                function col(value, fallback) {
                  return typeof value === "string" && value ? value : fallback;
                }
                function pick(value, options, fallback) {
                  return options.indexOf(String(value)) >= 0 ? String(value) : fallback;
                }
                // Shrink an element's font until it fits a share of the frame width.
                function fit(el, size, share) {
                  el.style.fontSize = size + "px";
                  var max = Math.max(1, root.clientWidth * share);
                  if (el.scrollWidth > max) {
                    size = Math.max(12, size * (max / el.scrollWidth));
                    el.style.fontSize = size + "px";
                  }
                  return size;
                }
                // A seeded random generator, so every seek draws the same thing.
                function mulberry32(a) {
                  return function () {
                    a |= 0; a = (a + 0x6d2b79f5) | 0;
                    var t = Math.imul(a ^ (a >>> 15), 1 | a);
                    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
                    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
                  };
                }
                function clamp01(x) { return x < 0 ? 0 : x > 1 ? 1 : x; }
                
                var TAG = "aut";
                var bezN = 0;
                function bez(x1, y1, x2, y2) {
                  return CustomEase.create(TAG + "-" + bezN++, "M0,0 C" + x1 + "," + y1 + " " + x2 + "," + y2 + " 1,1");
                }
                var tl = gsap.timeline({ paused: true });
                function finish() {
                  var total = parseFloat(root.dataset.duration || "5");
                  if (tl.duration() < total) tl.to({}, { duration: total - tl.duration() });
                  tl.seek(0);
                  window.__timelines = window.__timelines || {};
                  window.__timelines["aurora-text"] = tl;
                }
    
                var line = document.getElementById("aut-line");
                var before = document.getElementById("aut-before");
                var aurora = document.getElementById("aut-aurora");
                var lead = typeof vars.text_before === "string" ? vars.text_before : "Ship";
                before.textContent = lead ? lead + " " : "";
                before.style.color = col(vars.text_color, "var(--bg)");
                aurora.textContent = str(vars.text, "beautiful");
                var c1 = col(vars.color_1, "var(--accent)");
                aurora.style.backgroundImage = "linear-gradient(135deg, " + c1 + ", " + col(vars.color_2, "var(--main)") + ", " +
                  col(vars.color_3, "var(--main)") + ", " + col(vars.color_4, "var(--main)") + ", " + c1 + ")";
                fit(line, num(vars.font_size, 96, 12, 260), 0.9);
                var cycle = 10 / num(vars.speed, 2, 0.25, 6);
                var total = parseFloat(root.dataset.duration || "5");
                // Source keyframes (aurora, ease-in-out between them, alternating direction): the
                // gradient slides 0 -> 50 -> 100 -> 50 -> 0 % of its overhang. Rotation and scale in
                // the source sit on an inline element and do not render, so only the slide is ported.
                var inOut = bez(0.42, 0, 0.58, 1);
                var path = [0, 50, 100, 50, 0];
                function slide(u) {
                  var seg = Math.min(3, Math.floor(u * 4));
                  var local = u * 4 - seg;
                  return path[seg] + (path[seg + 1] - path[seg]) * inOut(local);
                }
                var clock = { t: 0 };
                function draw(t) {
                  var k = Math.floor(t / cycle);
                  var u = (t - k * cycle) / cycle;
                  if (k % 2 === 1) u = 1 - u;
                  aurora.style.backgroundPosition = slide(u).toFixed(3) + "% 50%";
                }
                tl.to(clock, { t: total, duration: total, ease: "none", onUpdate: function () { draw(clock.t); } }, 0);
                draw(0);
    
                finish();
              })();
            
  }

  // GSAP's CustomEase is not shipped with the engine: a small equivalent for cubic-bezier path data ("x1,y1,x2,y2" or "M0,0 C ... 1,1")
  const CustomEase = {
    create(name, data) {
      const src = String(data);
      if (/[A-BD-LN-Za-bd-ln-z]/.test(src.replace(/e[-+]?\d/gi, ""))) throw new Error("E_PRIM_ITEM aurora-text: custom ease path uses commands other than M and C");
      const n = (src.match(/-?\d*\.?\d+/g) || []).map(Number);
      const pts = n.length === 4 && !/[MC]/i.test(src) ? [0, 0, n[0], n[1], n[2], n[3], 1, 1] : n;
      const segs = [];
      for (let i = 2; i + 5 < pts.length; i += 6) segs.push([pts[i - 2], pts[i - 1], pts[i], pts[i + 1], pts[i + 2], pts[i + 3], pts[i + 4], pts[i + 5]]);
      if (!segs.length) throw new Error("E_PRIM_ITEM aurora-text: custom ease has no curve");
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
  P.define("aurora-text", {"at":0,"duration":null,"motion":null,"exit":false,"font_size":96,"color_1":"var(--accent)","color_2":"var(--main)","color_3":"var(--main)","color_4":"var(--main)","text_color":"var(--bg)","speed":2,"text_before":"Ship","text":"beautiful"}, (tl, target, v) => {
    const root = P.one(target, "aurora-text");
    if (v.font_size != null) P.num("aurora-text", "font_size", v.font_size, 12, 260);
    if (v.speed != null) P.num("aurora-text", "speed", v.speed, 0.25, 6);
    const p = P.plan(v, NATURAL, { hold: 0 });
    if (root.dataset.mpCat) throw new Error("E_PRIM_TARGET aurora-text: the target is already mounted");
    root.dataset.mpCat = "aurora-text";
    root.classList.add(ROOT);
    const W = root.offsetWidth || P.tokenPx(root, "w") || 1920, H = root.offsetHeight || P.tokenPx(root, "h") || 1080;
    const s = Math.min(W, H) / 1080, doc = root.ownerDocument;
    const wrap = P.el("div", "mp-cw", root);
    wrap.style.width = W / s + "px"; wrap.style.height = H / s + "px"; wrap.style.transform = "scale(" + s + ")";
    const stage = P.el("div", "mp-cr", wrap);
    stage.id = ROOT_ID;
    for (const k of Object.keys(ATTRS)) stage.setAttribute(k, ATTRS[k]);
    stage.innerHTML = MARKUP;
    const vars = { "font_size": v.font_size, "color_1": v.color_1, "color_2": v.color_2, "color_3": v.color_3, "color_4": v.color_4, "text_color": v.text_color, "speed": v.speed, "text_before": v.text_before, "text": v.text };
    const timelines = {};
    const own = { __timelines: timelines, __mpHost: { getVariables: () => vars } };
    const fake = new Proxy(window, {
      get: (t, k) => { if (k in own) return own[k]; const x = window[k]; return typeof x === "function" && !/^[A-Z]/.test(String(k)) ? x.bind(window) : x; },
      set: (t, k, x) => { own[k] = x; if (k === "__timelines") Object.assign(timelines, x); return true; },
      has: (t, k) => k in own || k in window,
    });
    P.afterFonts(() => {
      try { item(scoped(stage, doc), fake, CustomEase); } catch (e) { throw new Error("E_PRIM_ITEM aurora-text: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
      try {
      const kids = Object.keys(timelines).map((n) => timelines[n]);
      if (!kids.length) throw new Error("E_PRIM_PART aurora-text: the item registered no timeline");
      for (const kid of kids) {
        kid.paused(false);
        const dur = kid.duration();
        if (p.k < 1 && dur > 0) kid.timeScale(dur / Math.max(P.frames(1), P.q(dur * p.k)));
        tl.add(kid, p.at);
      }
      } catch (e) { throw new Error("E_PRIM_MOUNT aurora-text: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
    });
    P.exitFade(tl, p, [root]);
    return p.result;
  });
})(window.MosioPrims);
