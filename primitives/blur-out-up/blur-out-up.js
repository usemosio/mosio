(function (P) {
  "use strict";
  // Converted from a permissively licensed catalogue item (see primitive.json "source"). The target is the item root:
  // an empty element gets the default markup, an element with text keeps that text. Timeline calls are scaled by the
  // elastic plan: a longer slot becomes hold, a shorter one shrinks motion and stagger together.
  const ROOT = "mp-c-blur-out-up";
  const MARKUP = "<span>HELLO</span>";
  const CALLS = [{"m":"fromTo","sub":"span","from":{"opacity":0,"--mpc-word-y":"22px","--mpc-word-scale":0.92,"--mpc-word-blur":"5px"},"to":{"opacity":1,"--mpc-word-y":"0px","--mpc-word-scale":1,"--mpc-word-blur":"0px","duration":0.3,"stagger":0.055,"ease":"power3.out"},"pos":0}];
  const SPLIT = "words";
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
        var axes = {
          up: { x: 0, y: 1 },
          down: { x: 0, y: -1 },
          left: { x: -1, y: 0 },
          right: { x: 1, y: 0 },
        };
        var reaches = { close: 0.5, standard: 1, far: 1.85 };
        var blurScales = { soft: 0.45, standard: 1, heavy: 2.2 };
        var tones = {
          ink: "var(--text)",
          paper: "var(--bg)",
          accent: "var(--brand, var(--main))",
        };
    
        function pick(table, value, fallback) {
          return Object.prototype.hasOwnProperty.call(table, value) ? value : fallback;
        }
    
        var axis = axes[pick(axes, vars.direction, "up")];
        var reach = reaches[pick(reaches, vars.distance, "standard")];
        var blurScale = blurScales[pick(blurScales, vars.blur, "standard")];
        var tone = tones[pick(tones, vars.tone, "ink")];
    
        var roots = [root];
        for (var i = 0; i < roots.length; i += 1) {
          roots[i].style.setProperty("--mpc-word-axis-x", String(axis.x * reach));
          roots[i].style.setProperty("--mpc-word-axis-y", String(axis.y * reach));
          roots[i].style.setProperty("--mpc-word-blur-scale", String(blurScale));
          roots[i].style.setProperty("--mpc-word-color", tone);
        }
      
  }
  P.define("blur-out-up", {"at":0,"duration":null,"motion":null,"exit":false,"direction":"up","distance":"standard","blur":"standard","tone":"ink"}, (tl, target, v) => {
    const root = P.one(target, "blur-out-up");
    P.oneOf("blur-out-up", "direction", v.direction, ["up","down","left","right"]);
    P.oneOf("blur-out-up", "distance", v.distance, ["close","standard","far"]);
    P.oneOf("blur-out-up", "blur", v.blur, ["soft","standard","heavy"]);
    P.oneOf("blur-out-up", "tone", v.tone, ["ink","paper","accent"]);
    const u = P.tokenPx(root, "w") / 1920 || 1;
    if (!root.dataset.mpCat) {
      root.dataset.mpCat = "blur-out-up";
      root.classList.add(ROOT);
      const literal = root.textContent.trim();
      if (!root.firstElementChild && !literal && MARKUP) root.innerHTML = MARKUP;
      const vars = { "direction": v.direction, "distance": v.distance, "blur": v.blur, "tone": v.tone };

      setup(root, vars, u);
      if (SPLIT && literal && !root.querySelector("span")) {
        root.textContent = "";
        const units = SPLIT === "chars" ? Array.from(literal) : SPLIT === "lines" ? literal.split("\n").map((x) => x.trim()).filter(Boolean) : literal.split(/\s+/);
        for (const x of units) { const sp = document.createElement("span"); sp.textContent = x === " " ? "\u00a0" : x; root.appendChild(sp); }
      }
    }
    const jobs = CALLS.map((c) => {
      const els = c.sub ? Array.from(root.querySelectorAll(c.sub)) : [root];
      if (!els.length) throw new Error("E_PRIM_PART blur-out-up: nothing matches " + c.sub + " inside the root element");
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
