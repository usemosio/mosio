(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  const TONE = { accent: "var(--accent)", main: "var(--main)" };
  // root = a sized box (.mp-line-chart) with optional [data-mp=dot] and [data-mp=label] (the end value, written in the
  // HTML). The primitive adds an SVG with a baseline and the line of `data` (evenly spaced, first value at the left
  // edge), which draws left to right; then the dot lands on the last point and the label rises above it. The vertical
  // range is `min`..`max` (null = the data's own); `smooth` bends the line through the points.
  P.define("line-draw", Object.assign({}, C, { data: null, min: null, max: null, smooth: false, tone: "main" }), (tl, target, v) => {
    const id = "line-draw";
    P.numbers(id, "data", v.data, 2, 400);
    P.oneOf(id, "tone", v.tone, Object.keys(TONE));
    for (const key of ["min", "max"]) if (v[key] != null && (typeof v[key] !== "number" || !isFinite(v[key]))) throw new Error("E_PRIM_VAR line-draw: " + key + " must be a number or null");
    if (typeof v.smooth !== "boolean") throw new Error("E_PRIM_VAR line-draw: smooth must be true or false");
    const lo = v.min != null ? v.min : Math.min.apply(null, v.data), hi0 = v.max != null ? v.max : Math.max.apply(null, v.data);
    if (hi0 < lo) throw new Error("E_PRIM_VAR line-draw: max is below min");
    // flat data gets a range around its value; a range that is not a finite positive number (overflow, or a step lost to
    // float precision on huge values) would draw NaN, so it is refused
    const hi = hi0 > lo ? hi0 : lo + Math.max(1, Math.abs(lo) * 1e-6);
    if (!(isFinite(hi - lo) && hi - lo > 0)) throw new Error("E_PRIM_VAR line-draw: the data range " + lo + ".." + hi0 + " is too large to draw (scale the values or set min/max)");
    const root = P.one(target, id), dot = P.part(root, "dot"), label = P.part(root, "label");
    const p = P.plan(v, 1.2, { hold: P.readTime(P.countWords([label].filter(Boolean))) });
    const k = p.k, f = (x) => Math.max(P.frames(1), P.q(x * k));
    const W = root.offsetWidth, H = root.offsetHeight, fs = P.tokenPx(root, "fs-body") || 48, inset = 0.3 * fs;
    const r1 = (x) => Math.round(x * 10) / 10, n = v.data.length;
    const pts = v.data.map((d, i) => [inset + (i / (n - 1)) * (W - 2 * inset), inset + (1 - (Math.min(hi, Math.max(lo, d)) - lo) / (hi - lo)) * (H - 2 * inset)]);
    let d = "M" + r1(pts[0][0]) + " " + r1(pts[0][1]);
    for (let i = 1; i < n; i++) {
      const q = pts[i];
      if (!v.smooth) { d += " L" + r1(q[0]) + " " + r1(q[1]); continue; }
      // Catmull-Rom through the points, as cubic Beziers (closed form, no state)
      const a = pts[Math.max(0, i - 2)], b = pts[i - 1], c = pts[Math.min(n - 1, i + 1)];
      const c1 = [b[0] + (q[0] - a[0]) / 6, b[1] + (q[1] - a[1]) / 6], c2 = [q[0] - (c[0] - b[0]) / 6, q[1] - (c[1] - b[1]) / 6];
      d += " C" + [c1, c2, q].map((z) => r1(z[0]) + " " + r1(z[1])).join(" ");
    }
    const svg = P.tagId(P.svg("svg", { class: "mp-line-svg", "data-mp": "line", viewBox: "0 0 " + W + " " + H }, root), root, "line");
    svg.style.setProperty("--mp-tone", TONE[v.tone]);
    const base = P.svg("path", { class: "mp-line-base", d: "M" + r1(inset) + " " + r1(H - inset * 0.5) + " H" + r1(W - inset) }, svg);
    const line = P.svg("path", { class: "mp-line-path", pathLength: "1", "stroke-dasharray": "1 2", d }, svg);
    if (dot || label) root.insertBefore(svg, root.firstChild);   // the dot and the label paint above the line
    const tEnd = P.q(p.at + p.dur);
    tl.fromTo(base, { opacity: 0 }, { opacity: 1, duration: f(0.3), ease: E.land }, p.at);
    gsap.set(line, { opacity: 0 });   // until it starts: a zero-length dash would still paint its round cap
    P.setAt(tl, line, { opacity: 1 }, p.at);
    tl.fromTo(line, { attr: { "stroke-dashoffset": 1 } }, { attr: { "stroke-dashoffset": 0 }, duration: p.dur, ease: E.move }, p.at);
    const last = pts[n - 1];
    if (dot) {
      gsap.set(dot, { left: r1(last[0]), top: r1(last[1]), xPercent: -50, yPercent: -50 });
      tl.fromTo(dot, { opacity: 0, scale: 0.2 }, { opacity: 1, scale: 1, duration: f(0.25), ease: E.overshoot }, P.q(tEnd - f(0.05)));
    }
    if (label) {
      gsap.set(label, { left: r1(last[0]), top: r1(last[1] - 0.45 * fs), xPercent: -100 });
      tl.fromTo(label, { opacity: 0, yPercent: -60 }, { opacity: 1, yPercent: -100, duration: f(0.35), ease: E.land }, tEnd);
    }
    if (p.exitOn) tl.fromTo(root, { opacity: 1 }, { opacity: 0, duration: p.exitDur, ease: E.launch, immediateRender: false }, p.exitAt);
    return Object.assign({}, p.result, { end_px: last.map(r1) });
  });
})(window.MosioPrims);
