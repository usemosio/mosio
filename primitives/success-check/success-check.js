(function (P) {
  "use strict";
  // Converted from a permissively licensed catalogue item (see primitive.json "source"). The target is the item root:
  // an empty element gets the default markup, an element with text keeps that text. Timeline calls are scaled by the
  // elastic plan: a longer slot becomes hold, a shorter one shrinks motion and stagger together.
  const ROOT = "mp-c-success-check";
  const MARKUP = "<svg viewBox=\"0 0 64 64\"><circle cx=\"32\" cy=\"32\" r=\"27\" /><path d=\"M20 33.5l8 8L45 23\" /></svg>";
  const CALLS = [{"m":"fromTo","sub":"svg","from":{"opacity":0,"--mpc-check-scale":0.72,"--mpc-check-rotate":"-18deg","--mpc-check-blur":"7px"},"to":{"opacity":1,"--mpc-check-scale":1,"--mpc-check-rotate":"0deg","--mpc-check-blur":"0px","duration":0.34,"ease":"back.out(1.8)"},"pos":0},{"m":"fromTo","sub":"path","from":{"--mpc-check-dash":36},"to":{"--mpc-check-dash":0,"duration":0.42,"ease":"power2.out"},"pos":0.12}];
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
        // The mark is the whole composition and its colour is its meaning, so this
        // is the one place an accent belongs. green and amber are the literal
        // success and caution conventions; blue and violet named no state, so they
        // ride the composition's own tokens over a neutral halo and fall back to
        // ink when the composition declares none.
        var tints = {
          green: { halo: "var(--bg)", ink: "var(--main)" },
          blue: { halo: "var(--bg)", ink: "var(--accent, var(--text))" },
          violet: { halo: "var(--bg)", ink: "var(--accent-2, var(--text))" },
          amber: { halo: "var(--bg)", ink: "var(--accent)" },
        };
        var sizes = {
          small: { box: __px("60"), mark: __px("47") },
          standard: { box: __px("82"), mark: __px("64") },
          large: { box: __px("110"), mark: __px("86") },
        };
        var rings = { subtle: "0.12", standard: "0.28", bold: "0.6" };
        var spins = { subtle: "0.4", standard: "1", bold: "2" };
    
        function pick(table, value, fallback) {
          return Object.prototype.hasOwnProperty.call(table, value) ? value : fallback;
        }
    
        var tint = tints[pick(tints, vars.tint, "green")];
        var size = sizes[pick(sizes, vars.size, "standard")];
        var ring = rings[pick(rings, vars.ring, "standard")];
        var spin = spins[pick(spins, vars.spin, "standard")];
    
        var roots = [root];
        for (var i = 0; i < roots.length; i += 1) {
          roots[i].style.setProperty("--mpc-check-halo", tint.halo);
          roots[i].style.setProperty("--mpc-check-ink", tint.ink);
          roots[i].style.setProperty("--mpc-check-size", size.box);
          roots[i].style.setProperty("--mpc-check-mark-size", size.mark);
          roots[i].style.setProperty("--mpc-check-ring-opacity", ring);
          roots[i].style.setProperty("--mpc-check-spin", spin);
        }
      
  }
  P.define("success-check", {"at":0,"duration":null,"motion":null,"exit":false,"tint":"green","size":"standard","ring":"standard","spin":"standard"}, (tl, target, v) => {
    const root = P.one(target, "success-check");
    P.oneOf("success-check", "tint", v.tint, ["green","blue","violet","amber"]);
    P.oneOf("success-check", "size", v.size, ["small","standard","large"]);
    P.oneOf("success-check", "ring", v.ring, ["subtle","standard","bold"]);
    P.oneOf("success-check", "spin", v.spin, ["subtle","standard","bold"]);
    const u = P.tokenPx(root, "w") / 1920 || 1;
    if (!root.dataset.mpCat) {
      root.dataset.mpCat = "success-check";
      root.classList.add(ROOT);
      const literal = root.textContent.trim();
      if (!root.firstElementChild && !literal && MARKUP) root.innerHTML = MARKUP;
      const vars = { "tint": v.tint, "size": v.size, "ring": v.ring, "spin": v.spin };

      setup(root, vars, u);
      if (SPLIT && literal && !root.querySelector("span")) {
        root.textContent = "";
        const units = SPLIT === "chars" ? Array.from(literal) : SPLIT === "lines" ? literal.split("\n").map((x) => x.trim()).filter(Boolean) : literal.split(/\s+/);
        for (const x of units) { const sp = document.createElement("span"); sp.textContent = x === " " ? "\u00a0" : x; root.appendChild(sp); }
      }
    }
    const jobs = CALLS.map((c) => {
      const els = c.sub ? Array.from(root.querySelectorAll(c.sub)) : [root];
      if (!els.length) throw new Error("E_PRIM_PART success-check: nothing matches " + c.sub + " inside the root element");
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
