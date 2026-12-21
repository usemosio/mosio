(function (P) {
  "use strict";
  // Converted from a permissively licensed catalogue item (see primitive.json "source"). The item runs unchanged in a stage
  // whose short side is 1080 px, scaled to the target; its own timeline is nested into yours and time-scaled when the slot is
  // shorter than the item (a longer slot holds the last frame). Colours are theme tokens, fonts are the theme font.
  const ROOT = "mp-c-text-match-cut";
  const NATURAL = 3;
  const MARKUP = "<div id=\"text-match-cut-clip\" class=\"tmx-clip clip\" data-start=\"0\" data-duration=\"3\" data-track-index=\"0\" > <div class=\"tmx-shell\" data-bg=\"navy\" data-sweep=\"on\"> <div class=\"tmx-text tmx-text-a\" aria-label=\"Outgoing text\"> <span class=\"tmx-layer tmx-white\" data-layout-allow-occlusion></span ><span class=\"tmx-layer tmx-grad\" aria-hidden=\"true\"></span> </div> <div class=\"tmx-text tmx-text-b\" aria-label=\"Incoming text\"> <span class=\"tmx-layer tmx-white\" data-layout-allow-occlusion></span ><span class=\"tmx-layer tmx-grad\" aria-hidden=\"true\"></span> </div> </div> </div>";
  const ATTRS = {"data-composition-id":"text-match-cut","data-duration":"3","data-fps":"30"};
  const ROOT_ID = "root";
  function item(document, window) {
    
              (function () {
                "use strict";
    
                var root = document.getElementById("root");
                var shell = root.querySelector(".tmx-shell");
                var texts = [root.querySelector(".tmx-text-a"), root.querySelector(".tmx-text-b")];
                var vars =
                  window.__mpHost && window.__mpHost.getVariables
                    ? window.__mpHost.getVariables()
                    : {};
    
                var MODES = {
                  "scale-down": { prop: "scale", v0: 1.7, v1: 1.0, sweep: 1 },
                  "scale-up": { prop: "scale", v0: 0.6, v1: 1.0, sweep: 1 },
                  "tracking-in": { prop: "tracking", v0: 0.22, v1: -0.052, sweep: 1 },
                  "slide-left": { prop: "x", v0: 0.0885, v1: -0.0885, sweep: -1 },
                  "slide-right": { prop: "x", v0: -0.0885, v1: 0.0885, sweep: 1 },
                  "slide-up": { prop: "y", v0: 0.139, v1: -0.139, sweep: 1 },
                  "slide-down": { prop: "y", v0: -0.139, v1: 0.139, sweep: 1 },
                };
                var mode = MODES[vars.mode] ? MODES[vars.mode] : MODES["scale-down"];
                var textA = vars.text_a == null ? "Basic Interface Behavior" : String(vars.text_a);
                var textB = vars.text_b == null ? "Thoughtful Experience Design" : String(vars.text_b);
                shell.dataset.bg = vars.background === "transparent" ? "transparent" : "navy";
                shell.dataset.sweep = vars.sweep === "off" ? "off" : "on";
                var copy = [textA, textB];
                texts.forEach(function (el, i) {
                  el.querySelector(".tmx-white").textContent = copy[i];
                  el.querySelector(".tmx-grad").textContent = copy[i];
                });
    
                // cubic-bezier(a, 0, 1 - a, 1), solved by bisection. 0.85 is the
                // measured AE easy-ease influence; 0.87 is the gradient precomp's.
                function bez(a, x) {
                  var p1x = a,
                    p2x = 1 - a,
                    lo = 0,
                    hi = 1,
                    t,
                    bx;
                  for (var i = 0; i < 28; i++) {
                    t = (lo + hi) / 2;
                    bx = 3 * (1 - t) * (1 - t) * t * p1x + 3 * (1 - t) * t * t * p2x + t * t * t;
                    if (bx < x) lo = t;
                    else hi = t;
                  }
                  t = (lo + hi) / 2;
                  return 3 * (1 - t) * t * t + t * t * t;
                }
                var E85 = function (x) {
                  return bez(0.85, x);
                };
                var EBAR = function (x) {
                  return bez(0.87, x);
                };
    
                var IN_BASE = 2.0;
                var OUT_BASE = 0.3;
                var duration = Math.max(0.001, parseFloat(root.dataset.duration || "3"));
                var envelopeBase = IN_BASE + OUT_BASE;
                var phaseScale = duration < envelopeBase ? duration / envelopeBase : 1;
                var IN = IN_BASE * phaseScale;
                var OUT = OUT_BASE * phaseScale;
                var CUT_AT = IN / 2;
                var HOLD = Math.max(0, duration - IN - OUT);
                var OUT_START = IN + HOLD;
                var FPS = parseFloat(root.dataset.fps || "30") || 30;
    
                // Geometry, measured at build time so the tweens are pure functions of time.
                var W = root.clientWidth || 1920;
                var H = root.clientHeight || 1080;
                var FS = parseFloat(getComputedStyle(texts[0]).fontSize) || H * 0.082;
                var natW = texts.map(function (el, i) {
                  var w = el.querySelector(".tmx-white").getBoundingClientRect().width;
                  return w > 0 ? w : copy[i].length * FS * 0.47;
                });
                var CX = W / 2;
                var D_GRAD = (2316 / 1920) * W; // gradient bar travel
                var XG_CUT = CX - (12 / 1920) * W; // bar centre at the cut
                var BAR = (720 / 1920) * W; // bar width (~620 px of it reads as colour)
                texts.forEach(function (el, i) {
                  gsap.set(el, {
                    width: natW[i],
                    height: FS,
                    xPercent: -50,
                    yPercent: -50,
                    transformOrigin: "50% 50%",
                  });
                });
    
                // One value curve. p = E85(t / IN); value = v0 + (v1 - v0) * p; both texts read it.
                var clock = { t: 0 };
                function apply() {
                  var tt = Math.min(1, Math.max(0, clock.t));
                  var p = E85(tt);
                  var val = mode.v0 + (mode.v1 - mode.v0) * p;
                  var s = mode.prop === "scale" ? val : 1;
                  var x = mode.prop === "x" ? val * W : 0;
                  var y = mode.prop === "y" ? val * H : 0;
                  var ls = mode.prop === "tracking" ? val : -0.052;
                  var xg = XG_CUT + (EBAR(tt) - 0.5) * D_GRAD * mode.sweep;
                  // motion smear stands in for AE motion blur: proportional to px per frame
                  var dp =
                    (E85(Math.min(1, tt + 0.002)) - E85(Math.max(0, tt - 0.002))) / 0.004 / IN / FPS;
                  var v = 0;
                  if (mode.prop === "x") v = Math.abs((mode.v1 - mode.v0) * W * dp);
                  else if (mode.prop === "y") v = Math.abs((mode.v1 - mode.v0) * H * dp);
                  else if (mode.prop === "scale")
                    v = Math.abs(((mode.v1 - mode.v0) * dp * natW[tt < 0.5 ? 0 : 1]) / 2);
                  else v = Math.abs((mode.v1 - mode.v0) * dp * FS * 12);
                  var blur = Math.min(6, v * 0.07) * (H / 1080);
                  texts.forEach(function (el, i) {
                    var w = natW[i] + (ls + 0.052) * FS * copy[i].length;
                    if (mode.prop === "tracking") gsap.set(el, { width: w });
                    el.style.letterSpacing = ls + "em";
                    gsap.set(el, { scale: s, x: x, y: y, filter: "blur(" + blur.toFixed(2) + "px)" });
                    var bw = BAR / s;
                    var g = el.querySelector(".tmx-grad");
                    g.style.backgroundSize = bw + "px 100%";
                    g.style.backgroundPositionX = w / 2 + (xg - CX - x) / s - bw / 2 + "px";
                  });
                }
    
                var tl = gsap.timeline({ paused: true });
    
                tl.set(shell, { opacity: 0 }, 0);
                tl.set(texts[0], { autoAlpha: 1 }, 0);
                tl.set(texts[1], { autoAlpha: 0 }, 0);
                tl.to(shell, { opacity: 1, duration: Math.min(0.2, IN), ease: "power2.out" }, 0);
                tl.fromTo(
                  clock,
                  { t: 0 },
                  { t: 1, duration: IN, ease: "none", onUpdate: apply, immediateRender: false },
                  0,
                );
    
                // HARD CUT at the speed peak: text A leaves, text B arrives at the same value.
                tl.set(texts[0], { autoAlpha: 0 }, CUT_AT);
                tl.set(texts[1], { autoAlpha: 1 }, CUT_AT);
    
                tl.to(shell, { opacity: 0, duration: OUT, ease: "power2.in" }, OUT_START);
    
                apply();
                tl.seek(0);
                window.__timelines = window.__timelines || {};
                window.__timelines["text-match-cut"] = tl;
              })();
            
  }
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
  P.define("text-match-cut", {"at":0,"duration":null,"motion":null,"exit":false,"mode":"scale-down","sweep":"on","background":"navy","text_a":"Basic Interface Behavior","text_b":"Thoughtful Experience Design"}, (tl, target, v) => {
    const root = P.one(target, "text-match-cut");
    P.oneOf("text-match-cut", "mode", v.mode, ["scale-down","scale-up","tracking-in","slide-left","slide-right","slide-up","slide-down"]);
    P.oneOf("text-match-cut", "sweep", v.sweep, ["on","off"]);
    P.oneOf("text-match-cut", "background", v.background, ["navy","transparent"]);
    const p = P.plan(v, NATURAL, { hold: 0 });
    if (root.dataset.mpCat) throw new Error("E_PRIM_TARGET text-match-cut: the target is already mounted");
    root.dataset.mpCat = "text-match-cut";
    root.classList.add(ROOT);
    const W = root.offsetWidth || P.tokenPx(root, "w") || 1920, H = root.offsetHeight || P.tokenPx(root, "h") || 1080;
    const s = Math.min(W, H) / 1080, doc = root.ownerDocument;
    const wrap = P.el("div", "mp-cw", root);
    wrap.style.width = W / s + "px"; wrap.style.height = H / s + "px"; wrap.style.transform = "scale(" + s + ")";
    const stage = P.el("div", "mp-cr", wrap);
    stage.id = ROOT_ID;
    for (const k of Object.keys(ATTRS)) stage.setAttribute(k, ATTRS[k]);
    stage.innerHTML = MARKUP;
    const vars = { "mode": v.mode, "sweep": v.sweep, "background": v.background, "text_a": v.text_a, "text_b": v.text_b };
    const timelines = {};
    const own = { __timelines: timelines, __mpHost: { getVariables: () => vars } };
    const fake = new Proxy(window, {
      get: (t, k) => { if (k in own) return own[k]; const x = window[k]; return typeof x === "function" && !/^[A-Z]/.test(String(k)) ? x.bind(window) : x; },
      set: (t, k, x) => { own[k] = x; if (k === "__timelines") Object.assign(timelines, x); return true; },
      has: (t, k) => k in own || k in window,
    });
    P.afterFonts(() => {
      try { item(scoped(stage, doc), fake); } catch (e) { throw new Error("E_PRIM_ITEM text-match-cut: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
      try {
      const kids = Object.keys(timelines).map((n) => timelines[n]);
      if (!kids.length) throw new Error("E_PRIM_PART text-match-cut: the item registered no timeline");
      for (const kid of kids) {
        kid.paused(false);
        const dur = kid.duration();
        if (p.k < 1 && dur > 0) kid.timeScale(dur / Math.max(P.frames(1), P.q(dur * p.k)));
        tl.add(kid, p.at);
      }
      } catch (e) { throw new Error("E_PRIM_MOUNT text-match-cut: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
    });
    P.exitFade(tl, p, [root]);
    return p.result;
  });
})(window.MosioPrims);
