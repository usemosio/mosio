(function (P) {
  "use strict";
  // Converted from a permissively licensed catalogue item (see primitive.json "source"). The target is the item root:
  // an empty element gets the default markup, an element with text keeps that text. Timeline calls are scaled by the
  // elastic plan: a longer slot becomes hold, a shorter one shrinks motion and stagger together.
  const ROOT = "mp-c-text-stagger";
  const MARKUP = "<span>Build</span><span>motion</span><span>systems</span><span>fast</span>";
  const CALLS = [{"m":"fromTo","sub":"span","from":{"opacity":0,"y":48,"filter":"blur(14px)"},"to":{"opacity":1,"y":0,"filter":"blur(0px)","duration":0.54,"stagger":0.09,"ease":"power3.out"},"pos":0},{"m":"to","sub":"span","from":null,"to":{"backgroundPosition":"100% 0%","duration":0.72,"stagger":0.04,"ease":"power2.inOut"},"pos":0.7}];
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
        var DEFAULT_TEXT = "Build motion systems fast";
        var tones = { ink: "var(--text)", paper: "var(--bg)" };
        var accents = { blue: "var(--main)", green: "var(--main)", violet: "var(--main)" };
    
        function pick(table, value, fallback) {
          return Object.prototype.hasOwnProperty.call(table, value) ? value : fallback;
        }
    
        var words = String(vars.text == null ? DEFAULT_TEXT : vars.text)
          .split(/\s+/)
          .filter(function (word) {
            return word.length > 0;
          });
        if (words.length === 0) words = DEFAULT_TEXT.split(" ");
    
        // Number(null) is 0, so null has to miss the numeric branch and clamp back
        // to the declared default instead of snapping to the minimum.
        var size = typeof vars.size === "number" ? vars.size : parseFloat(vars.size);
        if (!isFinite(size)) size = 74;
        size = Math.min(160, Math.max(24, size));
    
        var tone = tones[pick(tones, vars.tone, "ink")];
        var accent = accents[pick(accents, vars.accent, "blue")];
    
        var roots = [root];
        for (var i = 0; i < roots.length; i += 1) {
          var root = roots[i];
          root.style.setProperty("--mpc-stagger-size", size * __u + "px");
          root.style.setProperty("--mpc-stagger-ink", tone);
          root.style.setProperty("--mpc-stagger-accent", accent);
          // Rebuilt without whitespace between the spans: whitespace-only text
          // between flex items is not rendered, so this matches the markup above.
          root.textContent = "";
          for (var w = 0; w < words.length; w += 1) {
            var span = document.createElement("span");
            span.textContent = words[w];
            root.appendChild(span);
          }
        }
      
  }
  P.define("text-stagger", {"at":0,"duration":null,"motion":null,"exit":false,"size":74,"tone":"ink","accent":"blue"}, (tl, target, v) => {
    const root = P.one(target, "text-stagger");
    P.oneOf("text-stagger", "tone", v.tone, ["ink","paper"]);
    P.oneOf("text-stagger", "accent", v.accent, ["blue","green","violet"]);
    P.num("text-stagger", "size", v.size, 24, 160);
    const u = P.tokenPx(root, "w") / 1920 || 1;
    if (!root.dataset.mpCat) {
      root.dataset.mpCat = "text-stagger";
      root.classList.add(ROOT);
      const literal = root.textContent.trim();
      if (!root.firstElementChild && !literal && MARKUP) root.innerHTML = MARKUP;
      const vars = { "size": v.size, "tone": v.tone, "accent": v.accent };
      if (literal) vars["text"] = literal;
      setup(root, vars, u);
      if (SPLIT && literal && !root.querySelector("span")) {
        root.textContent = "";
        const units = SPLIT === "chars" ? Array.from(literal) : SPLIT === "lines" ? literal.split("\n").map((x) => x.trim()).filter(Boolean) : literal.split(/\s+/);
        for (const x of units) { const sp = document.createElement("span"); sp.textContent = x === " " ? "\u00a0" : x; root.appendChild(sp); }
      }
    }
    const jobs = CALLS.map((c) => {
      const els = c.sub ? Array.from(root.querySelectorAll(c.sub)) : [root];
      if (!els.length) throw new Error("E_PRIM_PART text-stagger: nothing matches " + c.sub + " inside the root element");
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
