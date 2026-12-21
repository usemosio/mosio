(function (P) {
  "use strict";
  // Converted from a permissively licensed catalogue item (see primitive.json "source"). The target is the item root:
  // an empty element gets the default markup, an element with text keeps that text. Timeline calls are scaled by the
  // elastic plan: a longer slot becomes hold, a shorter one shrinks motion and stagger together.
  const ROOT = "mp-c-chromatic-aberration-wipe";
  const MARKUP = "<div class=\"scene from\">Before</div><div class=\"scene to\">Chromatic Aberration Wipe</div><div class=\"fx\"></div><div class=\"rgb\"></div>";
  const CALLS = [{"m":"fromTo","sub":".to","from":{"--mpc-clip-right":"100%","--mpc-to-x":"60px","--mpc-to-scale":1.04},"to":{"--mpc-clip-right":"0%","--mpc-to-x":"0px","--mpc-to-scale":1,"duration":0.9,"ease":"power3.inOut"},"pos":0},{"m":"to","sub":".from","from":null,"to":{"--mpc-from-x":"-70px","--mpc-from-scale":0.96,"--mpc-from-blur":"5px","duration":0.9,"ease":"power3.inOut"},"pos":0},{"m":"fromTo","sub":".fx","from":{"--mpc-fx-x":"-110%"},"to":{"--mpc-fx-x":"110%","duration":0.58,"ease":"power2.inOut"},"pos":0.18},{"m":"fromTo","sub":".rgb","from":{"--mpc-rgb-opacity":0,"--mpc-rgb-x":"-16px"},"to":{"--mpc-rgb-opacity":1,"--mpc-rgb-x":"16px","repeat":3,"yoyo":true,"duration":0.07,"ease":"steps(1)"},"pos":0.32}];
  const SPLIT = null;
  const PX = /(-?\d*\.?\d+)px/g;
  function scale(o, u, k) {
    const r = {};
    for (const key of Object.keys(o)) {
      const x = o[key];
      if (typeof x === "string") r[key] = x.replace(PX, (m, n) => +n * u + "px");
      else if (typeof x === "number" && (key === "x" || key === "y")) r[key] = x * u;
      else r[key] = x;
    }
    return r;
  }
  function setup(root, __vars, __u) {
    const __px = (n) => +n * __u + "px";
    
        "use strict";
    
        var vars =
          __vars;
    
        // Unrecognised overrides return to their declared defaults.
        var directions = {
          left: { ax: "1", ay: "0", t: "0", r: "1", b: "0", l: "0" },
          right: { ax: "-1", ay: "0", t: "0", r: "0", b: "0", l: "1" },
          up: { ax: "0", ay: "1", t: "1", r: "0", b: "0", l: "0" },
          down: { ax: "0", ay: "-1", t: "0", r: "0", b: "1", l: "0" },
        };
        var accents = {
          blue: ["var(--main)", "var(--main)"],
          green: ["var(--main)", "var(--main)"],
          violet: ["var(--main)", "var(--main)"],
        };
    
        function pick(table, value, fallback) {
          return Object.prototype.hasOwnProperty.call(table, value) ? value : fallback;
        }
    
        var direction = directions[pick(directions, vars.direction, "left")];
        var accent = accents[pick(accents, vars.accent, "blue")];
    
        var raw = typeof vars.aberration === "string" ? parseFloat(vars.aberration) : vars.aberration;
        var aberration = typeof raw === "number" && isFinite(raw) ? Math.min(2, Math.max(0, raw)) : 1;
    
        var roots = [root];
        for (var i = 0; i < roots.length; i += 1) {
          roots[i].style.setProperty("--mpc-wipe-ax", direction.ax);
          roots[i].style.setProperty("--mpc-wipe-ay", direction.ay);
          roots[i].style.setProperty("--mpc-wipe-t", direction.t);
          roots[i].style.setProperty("--mpc-wipe-r", direction.r);
          roots[i].style.setProperty("--mpc-wipe-b", direction.b);
          roots[i].style.setProperty("--mpc-wipe-l", direction.l);
          roots[i].style.setProperty("--mpc-scene-a", accent[0]);
          roots[i].style.setProperty("--mpc-scene-b", accent[1]);
          roots[i].style.setProperty("--mpc-rgb-strength", String(aberration));
        }
      
  }
  P.define("chromatic-aberration-wipe", {"at":0,"duration":null,"motion":null,"exit":false,"direction":"left","accent":"blue","aberration":1}, (tl, target, v) => {
    const root = P.one(target, "chromatic-aberration-wipe");
    P.oneOf("chromatic-aberration-wipe", "direction", v.direction, ["left","right","up","down"]);
    P.oneOf("chromatic-aberration-wipe", "accent", v.accent, ["blue","green","violet"]);
    P.num("chromatic-aberration-wipe", "aberration", v.aberration, 0, 2);
    const u = P.tokenPx(root, "w") / 1920 || 1;
    if (!root.dataset.mpCat) {
      root.dataset.mpCat = "chromatic-aberration-wipe";
      root.classList.add(ROOT);
      const literal = root.textContent.trim();
      if (!root.firstElementChild && !literal && MARKUP) root.innerHTML = MARKUP;
      const vars = { "direction": v.direction, "accent": v.accent, "aberration": v.aberration };

      setup(root, vars, u);
      if (SPLIT && literal && !root.querySelector("span")) {
        root.textContent = "";
        const units = SPLIT === "chars" ? Array.from(literal) : SPLIT === "lines" ? literal.split("\n").map((x) => x.trim()).filter(Boolean) : literal.split(/\s+/);
        for (const x of units) { const sp = document.createElement("span"); sp.textContent = x === " " ? "\u00a0" : x; root.appendChild(sp); }
      }
    }
    const jobs = CALLS.map((c) => {
      const els = c.sub ? Array.from(root.querySelectorAll(c.sub)) : [root];
      if (!els.length) throw new Error("E_PRIM_PART chromatic-aberration-wipe: nothing matches " + c.sub + " inside the root element");
      const to = c.to, st = to.stagger;
      const stag = typeof st === "number" ? st * (els.length - 1) : st && typeof st === "object" ? (st.amount != null ? st.amount : (st.each || 0) * (els.length - 1)) : 0;
      return { c, els, end: c.pos + (to.delay || 0) + (to.duration != null ? to.duration : c.m === "set" ? 0 : 0.5) * ((to.repeat || 0) + 1) + (to.repeatDelay || 0) * (to.repeat || 0) + stag };
    });
    const p = P.plan(v, Math.max(0.1, ...jobs.map((j) => j.end)));
    const k = p.k, fr = P.frames(1);
    for (const j of jobs) {
      const { c, els } = j, at = P.q(p.at + c.pos * k);
      const to = scale(c.to, u, k);
      delete to.delay;
      if (c.to.delay) to.delay = P.q(c.to.delay * k);
      if (c.to.repeatDelay) to.repeatDelay = P.q(c.to.repeatDelay * k);
      if (c.to.duration != null) to.duration = Math.max(fr, P.q(c.to.duration * k));
      const st = c.to.stagger;
      if (typeof st === "number") to.stagger = st * k;
      else if (st && typeof st === "object") to.stagger = Object.assign({}, st, st.amount != null ? { amount: st.amount * k } : { each: (st.each || 0) * k });
      if (c.m === "set") P.setAt(tl, els, to, at);
      else if (c.m === "fromTo") tl.fromTo(els, scale(c.from, u, k), to, at);
      else tl[c.m](els, to, at);
    }
    P.exitFade(tl, p, [root]);
    return p.result;
  });
})(window.MosioPrims);
