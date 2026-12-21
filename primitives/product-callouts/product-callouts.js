(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  // root = a box (.mp-com.mp-pco) that holds [data-mp=product] (the thing you show: an image or a drawn shape, placed by you).
  // `callouts` is a list of 2 to 4 { label, text, at: [fx, fy], side } where `at` is a point on the product as fractions of
  // its box (like cursor-click `press_at`) and `side` is left or right. Labels stack in a column on each side; a leader line
  // draws from the point to its label, one callout after another. The product box is measured after the fonts have loaded
  // (P.afterFonts), at the time the first leader starts, so the points follow any transform or layout on the product.
  P.define("product-callouts", Object.assign({}, C, {
    title: "", callouts: [
      { label: "Baterai", text: "tahan 48 jam", at: [0.3, 0.3], side: "left" }, { label: "Layar", text: "AMOLED 6,7 inci", at: [0.7, 0.35], side: "right" },
      { label: "Kamera", text: "50 MP", at: [0.3, 0.7], side: "left" }, { label: "Bobot", text: "168 gram", at: [0.7, 0.7], side: "right" }],
  }), (tl, target, v) => {
    const id = "product-callouts";
    P.str(id, "title", v.title, 48);
    if (!Array.isArray(v.callouts) || v.callouts.length < 2 || v.callouts.length > 4) throw new Error("E_PRIM_VAR product-callouts: callouts must be a list of 2 to 4 { label, text, at, side }");
    v.callouts.forEach((c, i) => {
      if (!c) throw new Error("E_PRIM_VAR product-callouts: callouts[" + i + "] must be an object");
      P.str(id, "callouts[" + i + "].label", c.label, 24); P.str(id, "callouts[" + i + "].text", c.text, 32);
      P.pair(id, "callouts[" + i + "].at", c.at); P.num(id, "callouts[" + i + "].at[0]", c.at[0], 0, 1); P.num(id, "callouts[" + i + "].at[1]", c.at[1], 0, 1);
      P.oneOf(id, "callouts[" + i + "].side", c.side, ["left", "right"]);
    });
    const root = P.one(target, id), prod = P.part(root, "product", true), n = v.callouts.length;
    const p = P.plan(v, 0.7 + n * 0.55 + 0.5, { hold: 1.2 }), s = P.sched(p);
    const res = Object.assign({}, p.result, { points_px: null });
    const title = v.title ? P.tagId(P.el("div", "mp-pco-title", root, v.title), root, "title") : null;
    const cnt = { left: 0, right: 0 }, idx = [];
    v.callouts.forEach((c) => idx.push(cnt[c.side]++));
    const labs = v.callouts.map((c, i) => {
      const lab = P.tagId(P.el("div", "mp-pco-label is-" + c.side, root), root, "label-" + (i + 1));
      lab.style.top = ((idx[i] + 1) / (cnt[c.side] + 1)) * 100 + "%";
      P.el("b", "", lab, c.label); P.el("span", "", lab, c.text);
      return lab;
    });
    tl.fromTo(prod, { opacity: 0, yPercent: 6 }, { opacity: 1, yPercent: 0, duration: s.d(0.7), ease: E.land }, s.t(0.1));
    if (title) tl.fromTo(title, { opacity: 0, yPercent: -40 }, { opacity: 1, yPercent: 0, duration: s.d(0.5), ease: E.land }, s.t(0.2));
    const t1 = s.t(0.7);
    P.afterFonts(() => {
      const W = root.offsetWidth, H = root.offsetHeight, B = P.boxAt(tl, prod, root, t1), r1 = (x) => Math.round(x * 10) / 10;
      const svg = P.tagId(P.svg("svg", { class: "mp-pco-svg", viewBox: "0 0 " + W + " " + H }, root), root, "leaders");
      const pts = [];
      v.callouts.forEach((c, i) => {
        const px = B.x + B.w * c.at[0], py = B.y + B.h * c.at[1], left = c.side === "left";
        const ex = W * (left ? 0.27 : 0.73), ly = H * ((idx[i] + 1) / (cnt[c.side] + 1)), kx = ex + (left ? 1 : -1) * 0.06 * W;
        pts.push([r1(px), r1(py)]);
        const t0 = s.t(0.7 + i * 0.55);
        const ring = P.svg("circle", { cx: r1(px), cy: r1(py), r: r1(0.3 * (P.tokenPx(root, "fs-body") || 48)), class: "mp-pco-ring" }, svg);
        const dot = P.svg("circle", { cx: r1(px), cy: r1(py), r: r1(0.11 * (P.tokenPx(root, "fs-body") || 48)), class: "mp-pco-dot" }, svg);
        const path = P.svg("path", { d: "M" + r1(px) + " " + r1(py) + " L" + r1(kx) + " " + r1(ly) + " L" + r1(ex) + " " + r1(ly), pathLength: "1", class: "mp-pco-line" }, svg);
        path.style.strokeDasharray = "1 2";
        tl.fromTo(dot, { scale: 0, opacity: 0 }, { scale: 1, opacity: 1, duration: s.d(0.3), ease: E.overshoot }, t0);
        tl.fromTo(ring, { scale: 0, opacity: 0 }, { scale: 1, opacity: 1, duration: s.d(0.4), ease: E.land }, P.q(t0 + 0.05 * p.k));
        tl.fromTo(path, { attr: { "stroke-dashoffset": 1 } }, { attr: { "stroke-dashoffset": 0 }, duration: s.d(0.55), ease: E.move }, P.q(t0 + 0.2 * p.k));
        gsap.set(labs[i], { opacity: 0 });
        tl.fromTo(labs[i], { opacity: 0, xPercent: left ? -12 : 12 }, { opacity: 1, xPercent: 0, duration: s.d(0.45), ease: E.land, immediateRender: false }, P.q(t0 + 0.5 * p.k));
      });
      P.exitFade(tl, p, [prod, svg, ...labs, ...(title ? [title] : [])]);
      res.points_px = pts;
    });
    return res;
  });
})(window.MosioPrims);
