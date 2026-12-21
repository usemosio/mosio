(function (P) {
  "use strict";
  // Converted from a permissively licensed catalogue item (see primitive.json "source"). The target is the item root:
  // an empty element gets the default markup, an element with text keeps that text. Timeline calls are scaled by the
  // elastic plan: a longer slot becomes hold, a shorter one shrinks motion and stagger together.
  const ROOT = "mp-c-strikethrough-replace";
  const MARKUP = "<span>Slow</span><i></i><strong>Fast</strong>";
  const CALLS = [{"m":"fromTo","sub":"i","from":{"--mpc-strike-progress":0},"to":{"--mpc-strike-progress":1,"duration":0.28,"ease":"power2.out"},"pos":0},{"m":"fromTo","sub":"strong","from":{"--mpc-replace-opacity":0,"y":14},"to":{"--mpc-replace-opacity":1,"y":0,"duration":0.3,"ease":"power2.out"},"pos":0.24}];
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
        var origins = { left: "left center", center: "center", right: "right center" };
        var thicknesses = { thin: __px("3"), standard: __px("6"), thick: __px("10") };
        var tints = {
          red: "var(--accent)",
          amber: "var(--accent)",
          blue: "var(--accent, var(--main))",
          violet: "var(--accent-2, var(--main))",
        };
        var tones = { ink: "var(--text)", paper: "var(--bg)" };
    
        function pick(table, value, fallback) {
          return Object.prototype.hasOwnProperty.call(table, value) ? value : fallback;
        }
    
        var origin = origins[pick(origins, vars.origin, "left")];
        var thickness = thicknesses[pick(thicknesses, vars.thickness, "standard")];
        var tint = tints[pick(tints, vars.tint, "red")];
        var tone = tones[pick(tones, vars.tone, "ink")];
    
        var roots = [root];
        for (var i = 0; i < roots.length; i += 1) {
          roots[i].style.setProperty("--mpc-strike-origin", origin);
          roots[i].style.setProperty("--mpc-strike-thickness", thickness);
          roots[i].style.setProperty("--mpc-strike-color", tint);
          roots[i].style.setProperty("--mpc-strike-text-color", tone);
        }
      
  }
  P.define("strikethrough-replace", {"at":0,"duration":null,"motion":null,"exit":false,"origin":"left","thickness":"standard","tint":"red","tone":"ink"}, (tl, target, v) => {
    const root = P.one(target, "strikethrough-replace");
    P.oneOf("strikethrough-replace", "origin", v.origin, ["left","center","right"]);
    P.oneOf("strikethrough-replace", "thickness", v.thickness, ["thin","standard","thick"]);
    P.oneOf("strikethrough-replace", "tint", v.tint, ["red","amber","blue","violet"]);
    P.oneOf("strikethrough-replace", "tone", v.tone, ["ink","paper"]);
    const u = P.tokenPx(root, "w") / 1920 || 1;
    if (!root.dataset.mpCat) {
      root.dataset.mpCat = "strikethrough-replace";
      root.classList.add(ROOT);
      const literal = root.textContent.trim();
      if (!root.firstElementChild && !literal && MARKUP) root.innerHTML = MARKUP;
      const vars = { "origin": v.origin, "thickness": v.thickness, "tint": v.tint, "tone": v.tone };

      setup(root, vars, u);
      if (SPLIT && literal && !root.querySelector("span")) {
        root.textContent = "";
        const units = SPLIT === "chars" ? Array.from(literal) : SPLIT === "lines" ? literal.split("\n").map((x) => x.trim()).filter(Boolean) : literal.split(/\s+/);
        for (const x of units) { const sp = document.createElement("span"); sp.textContent = x === " " ? "\u00a0" : x; root.appendChild(sp); }
      }
    }
    const jobs = CALLS.map((c) => {
      const els = c.sub ? Array.from(root.querySelectorAll(c.sub)) : [root];
      if (!els.length) throw new Error("E_PRIM_PART strikethrough-replace: nothing matches " + c.sub + " inside the root element");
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
