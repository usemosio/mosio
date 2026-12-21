(function (P) {
  "use strict";
  // Converted from a permissively licensed catalogue item (see primitive.json "source"). The target is the item root:
  // an empty element gets the default markup, an element with text keeps that text. Timeline calls are scaled by the
  // elastic plan: a longer slot becomes hold, a shorter one shrinks motion and stagger together.
  const ROOT = "mp-c-line-by-line-slide";
  const MARKUP = "<span>Design faster</span><span>Render cleaner</span><span>Ship louder</span>";
  const CALLS = [{"m":"fromTo","sub":"span","from":{"opacity":0,"--mpc-line-x":"-36px","--mpc-line-y":"18px","--mpc-line-blur":"6px"},"to":{"opacity":1,"--mpc-line-x":"0px","--mpc-line-y":"0px","--mpc-line-blur":"0px","duration":0.34,"stagger":0.08,"ease":"power3.out"},"pos":0}];
  const SPLIT = "lines";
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
        function pick(table, value, fallback) {
          return Object.prototype.hasOwnProperty.call(table, value) ? value : fallback;
        }
    
        var sizes = { compact: __px("40"), standard: __px("52"), display: __px("68") };
        var tones = {
          ink: "var(--text)",
          paper: "var(--bg)",
          accent: "var(--brand, var(--main))",
        };
        var gaps = { fine: __px("4"), standard: __px("10"), coarse: __px("20") };
        var axes = { left: 1, right: -1 };
    
        var size = sizes[pick(sizes, vars.size, "standard")];
        var tone = tones[pick(tones, vars.tone, "ink")];
        var gap = gaps[pick(gaps, vars.density, "standard")];
        var axis = axes[pick(axes, vars.direction, "left")];
    
        var roots = [root];
        for (var i = 0; i < roots.length; i += 1) {
          var root = roots[i];
          root.style.setProperty("--mpc-line-size", size);
          root.style.setProperty("--mpc-line-color", tone);
          root.style.setProperty("--mpc-line-gap", gap);
          root.style.setProperty("--mpc-line-axis-x", String(axis));
        }
      
  }
  P.define("line-by-line-slide", {"at":0,"duration":null,"motion":null,"exit":false,"size":"standard","tone":"ink","density":"standard","direction":"left"}, (tl, target, v) => {
    const root = P.one(target, "line-by-line-slide");
    P.oneOf("line-by-line-slide", "size", v.size, ["compact","standard","display"]);
    P.oneOf("line-by-line-slide", "tone", v.tone, ["ink","paper","accent"]);
    P.oneOf("line-by-line-slide", "density", v.density, ["fine","standard","coarse"]);
    P.oneOf("line-by-line-slide", "direction", v.direction, ["left","right"]);
    const u = P.tokenPx(root, "w") / 1920 || 1;
    if (!root.dataset.mpCat) {
      root.dataset.mpCat = "line-by-line-slide";
      root.classList.add(ROOT);
      const literal = root.textContent.trim();
      if (!root.firstElementChild && !literal && MARKUP) root.innerHTML = MARKUP;
      const vars = { "size": v.size, "tone": v.tone, "density": v.density, "direction": v.direction };

      setup(root, vars, u);
      if (SPLIT && literal && !root.querySelector("span")) {
        root.textContent = "";
        const units = SPLIT === "chars" ? Array.from(literal) : SPLIT === "lines" ? literal.split("\n").map((x) => x.trim()).filter(Boolean) : literal.split(/\s+/);
        for (const x of units) { const sp = document.createElement("span"); sp.textContent = x === " " ? "\u00a0" : x; root.appendChild(sp); }
      }
    }
    const jobs = CALLS.map((c) => {
      const els = c.sub ? Array.from(root.querySelectorAll(c.sub)) : [root];
      if (!els.length) throw new Error("E_PRIM_PART line-by-line-slide: nothing matches " + c.sub + " inside the root element");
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
