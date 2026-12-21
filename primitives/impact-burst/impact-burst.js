(function (P) {
  "use strict";
  // The contact frame of a hit, a landing or a stamp: a one-frame flash, a ring that bursts out, radial speed lines and a
  // jagged star that pops and fades. Everything is placed from `at` in whole frames, so it lands exactly on the frame the
  // sound and the camera shake use. Angles and lengths come from a seeded generator: same seed, same burst.
  P.define("impact-burst", Object.assign({}, P.COMMON_DEFAULTS, {
    point: [50, 50], on: null, size: 1, lines: 10, color: "--text", accent: "--accent", flash: true, star: true, seed: 1,
  }), (tl, target, v) => {
    const id = "impact-burst", root = P.one(target, id), F = P.frames;
    P.num(id, "size", v.size, 0.2, 5); P.int(id, "lines", v.lines, 0, 32); P.int(id, "seed", v.seed, 0, 1e9);
    const col = (c) => (c && c.startsWith("--") ? "var(" + c + ")" : c);
    if (getComputedStyle(root).position === "static") root.style.position = "absolute";
    // lengths are 1080p design px: the shorter side of the box is 1080, so the same numbers fit any output size
    const BW = root.offsetWidth || 1080, BH = root.offsetHeight || 1920, K = 1080 / Math.min(BW, BH), W = BW * K, H = BH * K;
    const svg = P.svg("svg", { viewBox: "0 0 " + W.toFixed(2) + " " + H.toFixed(2), width: BW, height: BH, style: "position:absolute;left:0;top:0;overflow:visible;pointer-events:none" }, root);
    P.tagId(svg, root, "burst");
    const g = P.svg("g", { opacity: 0 }, svg);
    const p = P.plan(v, 0.4, { noExit: true, hold: 0 });
    const t = p.at, s = v.size, rnd = P.rng(v.seed);
    const place = () => {
      let x = (P.pair(id, "point", v.point)[0] / 100) * W, y = (v.point[1] / 100) * H;
      if (v.on) { const b = P.boxAt(tl, P.one(v.on, id + " on"), root, t); x = (b.x + b.w / 2) * K; y = (b.y + b.h / 2) * K; }
      g.setAttribute("transform", "translate(" + x.toFixed(1) + " " + y.toFixed(1) + ")");
    };
    if (v.on) P.afterFonts(place); else place();
    const flash = v.flash ? P.svg("circle", { r: 95 * s, fill: col(v.color) }, g) : null;
    const ring = P.svg("circle", { r: 60 * s, fill: "none", stroke: col(v.color), "stroke-width": 10 * s }, g);
    let star = null;
    if (v.star) {
      const pts = []; const n = 9;
      for (let i = 0; i < n * 2; i++) { const a = (i / (n * 2)) * Math.PI * 2 + rnd() * 0.2, r = (i % 2 ? 48 : 120 + rnd() * 50) * s; pts.push((Math.cos(a) * r).toFixed(1) + "," + (Math.sin(a) * r).toFixed(1)); }
      star = P.svg("polygon", { points: pts.join(" "), fill: col(v.accent), stroke: col(v.color), "stroke-width": 6 * s, "stroke-linejoin": "round" }, g);
    }
    const lines = [];
    for (let i = 0; i < v.lines; i++) {
      const a = (i / v.lines) * Math.PI * 2 + (rnd() - 0.5) * 0.5, r0 = (130 + rnd() * 40) * s, len = (90 + rnd() * 110) * s;
      const ln = P.svg("line", { x1: (Math.cos(a) * r0).toFixed(1), y1: (Math.sin(a) * r0).toFixed(1), x2: (Math.cos(a) * (r0 + len)).toFixed(1), y2: (Math.sin(a) * (r0 + len)).toFixed(1), stroke: col(v.color), "stroke-width": (7 + rnd() * 5) * s, "stroke-linecap": "round", "stroke-dasharray": len.toFixed(1), "stroke-dashoffset": len.toFixed(1) }, g);
      lines.push([ln, len]);
    }
    P.setAt(tl, g, { opacity: 1 }, t);
    if (flash) { P.setAt(tl, flash, { opacity: 1 }, t); P.setAt(tl, flash, { opacity: 0 }, t + F(2)); }
    tl.fromTo(ring, { attr: { r: 60 * s }, opacity: 1 }, { attr: { r: 250 * s }, opacity: 0, duration: F(8), ease: "power3.out", immediateRender: false }, t);
    if (star) {
      tl.fromTo(star, { scale: 1.35, rotation: -8, transformOrigin: "0 0" }, { scale: 1, rotation: 0, duration: F(4), ease: "power3.out", immediateRender: false }, t);
      tl.to(star, { scale: 0.6, opacity: 0, duration: F(5), ease: "power2.in" }, t + F(7));
    }
    for (const [ln, len] of lines) tl.fromTo(ln, { attr: { "stroke-dashoffset": len }, opacity: 1 }, { attr: { "stroke-dashoffset": -len }, opacity: 0.2, duration: F(7), ease: "power3.out", immediateRender: false }, t);
    P.setAt(tl, g, { opacity: 0 }, t + F(12));
    return Object.assign({}, p.result, { contact: t, end: P.q(t + F(12)) });
  });
})(window.MosioPrims);
