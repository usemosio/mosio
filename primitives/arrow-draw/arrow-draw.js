(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  const TONE = { accent: "var(--accent)", main: "var(--main)", text: "var(--text)" };
  // root = a full-frame layer holding [data-mp=label] (the words, placed by you). The primitive adds an SVG with a curved
  // leader line from the label to the `to` element and an arrowhead. Aiming follows cursor-click `press`: the target's box
  // is measured once the fonts have loaded (P.afterFonts), at the moment the line starts to draw. By default the line leaves the label's edge
  // that faces the target and stops `gap` short of the target's edge that faces the label; `from_at` / `to_at`
  // ([fx, fy] fractions of each box) pin the ends instead. Lengths scale with --fs-body.
  P.define("arrow-draw", Object.assign({}, C, { to: null, to_at: null, from_at: null, gap: 0.3, curve: 0.18, head: true, tone: "accent", draw_s: 0.7 }), (tl, target, v) => {
    const id = "arrow-draw";
    if (!v.to) throw new Error("E_PRIM_VAR arrow-draw: give 'to' (a selector for the element the arrow points at)");
    P.oneOf(id, "tone", v.tone, Object.keys(TONE));
    P.num(id, "curve", v.curve, -0.6, 0.6); P.num(id, "gap", v.gap, 0, 3); P.num(id, "draw_s", v.draw_s, 0.2, 3);
    if (v.to_at != null) P.pair(id, "to_at", v.to_at);
    if (v.from_at != null) P.pair(id, "from_at", v.from_at);
    const root = P.one(target, id), label = P.part(root, "label", true), dest = P.one(v.to, "arrow-draw to");
    const p = P.plan(v, 0.3 + v.draw_s + 0.15, { hold: P.readTime(P.countWords([label])) });
    const k = p.k, f = (x) => Math.max(P.frames(1), P.q(x * k));
    const t0 = P.q(p.at + 0.3 * k), td = f(v.draw_s);
    const res = Object.assign({}, p.result, { from_px: null, to_px: null });   // filled in once the ends are measured
    P.afterFonts(() => {
      const W = root.offsetWidth, H = root.offsetHeight, fs = P.tokenPx(root, "fs-body") || 48;
      const L = P.boxAt(tl, label, root, t0), T = P.boxAt(tl, dest, root, t0);
      const ctr = (b) => [b.x + b.w / 2, b.y + b.h / 2];
      // where the ray from the centre of box b towards point q leaves b
      const edge = (b, q) => {
        const c = ctr(b), dx = q[0] - c[0], dy = q[1] - c[1];
        const s = Math.min(dx ? b.w / 2 / Math.abs(dx) : Infinity, dy ? b.h / 2 / Math.abs(dy) : Infinity);
        return isFinite(s) ? [c[0] + dx * s, c[1] + dy * s] : c;
      };
      const at = (b, fr) => [b.x + b.w * fr[0], b.y + b.h * fr[1]];
      let a = v.from_at ? at(L, v.from_at) : edge(L, ctr(T));
      let z = v.to_at ? at(T, v.to_at) : edge(T, a);
      if (!v.from_at) a = edge(L, z);
      const g = v.gap * fs, d0 = [z[0] - a[0], z[1] - a[1]], len = Math.hypot(d0[0], d0[1]) || 1, u = [d0[0] / len, d0[1] / len];
      if (len < Math.max(3 * g, fs)) throw new Error("E_PRIM_VAR arrow-draw: the label and the target are too close for an arrow (" + Math.round(len) + "px apart)");
      a = [a[0] + u[0] * g, a[1] + u[1] * g]; z = [z[0] - u[0] * g, z[1] - u[1] * g];
      const L2 = len - 2 * g, c = [(a[0] + z[0]) / 2 - u[1] * v.curve * L2, (a[1] + z[1]) / 2 + u[0] * v.curve * L2];
      const hs = 0.42 * fs, tan = [z[0] - c[0], z[1] - c[1]], tn = Math.hypot(tan[0], tan[1]) || 1;
      const end = v.head ? [z[0] - (tan[0] / tn) * hs * 0.6, z[1] - (tan[1] / tn) * hs * 0.6] : z;
      const r1 = (x) => Math.round(x * 10) / 10, pt = (q) => r1(q[0]) + " " + r1(q[1]);
      const svg = P.tagId(P.svg("svg", { class: "mp-arrow-svg", "data-mp": "line", viewBox: "0 0 " + W + " " + H }, root), root, "line");
      svg.style.setProperty("--mp-tone", TONE[v.tone]);
      const shaft = P.svg("path", { class: "mp-arrow-shaft", pathLength: "1", "stroke-dasharray": "1 2", d: "M" + pt(a) + " Q" + pt(c) + " " + pt(end) }, svg);
      tl.fromTo(label, { opacity: 0, yPercent: 25 }, { opacity: 1, yPercent: 0, duration: f(0.3), ease: E.land }, p.at);
      gsap.set(svg, { opacity: 0 });
      P.setAt(tl, svg, { opacity: 1 }, t0);
      tl.fromTo(shaft, { attr: { "stroke-dashoffset": 1 } }, { attr: { "stroke-dashoffset": 0 }, duration: td, ease: E.move }, t0);
      if (v.head) {
        const deg = (Math.atan2(tan[1], tan[0]) * 180) / Math.PI;
        const hg = P.svg("g", { transform: "translate(" + r1(z[0]) + " " + r1(z[1]) + ") rotate(" + r1(deg) + ")" }, svg);
        const head = P.tagId(P.svg("path", { class: "mp-arrow-head", d: "M0 0 L" + r1(-hs) + " " + r1(-hs * 0.55) + " L" + r1(-hs) + " " + r1(hs * 0.55) + " Z" }, hg), root, "head");
        gsap.set(head, { transformOrigin: "100% 50%" });
        tl.fromTo(head, { opacity: 0, scale: 0.3 }, { opacity: 1, scale: 1, duration: f(0.15), ease: E.overshoot }, P.q(t0 + td * 0.9));
      }
      if (p.exitOn) tl.fromTo([label, svg], { opacity: 1 }, { opacity: 0, duration: p.exitDur, ease: E.launch, immediateRender: false }, p.exitAt);
      res.from_px = a.map(r1); res.to_px = z.map(r1);
    });
    return res;
  });
})(window.MosioPrims);
