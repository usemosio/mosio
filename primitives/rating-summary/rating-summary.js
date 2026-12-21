(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  const STAR = "M12 2.5 L14.9 8.9 L21.8 9.6 L16.6 14.2 L18.1 21 L12 17.5 L5.9 21 L7.4 14.2 L2.2 9.6 L9.1 8.9 Z";
  // root = an empty box (.mp-com). The primitive builds an average score, five stars, a review count and five share bars
  // (5 stars down to 1). The score counts up with one decimal and a comma (4,8), the stars fill to score / 5 and the bars grow
  // to their share of the total, one after another. `dist` is the number of reviews per star, 5 stars first.
  P.define("rating-summary", Object.assign({}, C, { title: "Rating pelanggan", score: 4.8, count: 1248, reviews_label: "ulasan", dist: [1000, 160, 50, 22, 16] }), (tl, target, v) => {
    const id = "rating-summary";
    P.str(id, "title", v.title, 40); P.str(id, "reviews_label", v.reviews_label, 16);
    P.num(id, "score", v.score, 0, 5); P.int(id, "count", v.count, 0, 1e9);
    P.numbers(id, "dist", v.dist, 5, 5);
    if (v.dist.some((x) => x < 0)) throw new Error("E_PRIM_VAR rating-summary: dist must be five counts that are not negative");
    const total = v.dist.reduce((a, b) => a + b, 0);
    if (!(total > 0)) throw new Error("E_PRIM_VAR rating-summary: dist must add up to more than zero");
    const root = P.one(target, id), wrap = P.tagId(P.el("div", "mp-rs", root), root, "rating");
    const title = P.el("div", "mp-rs-title", wrap, v.title), top = P.el("div", "mp-rs-top", wrap);
    const score = P.tagId(P.el("div", "mp-rs-score", top, P.idNumber(0, 1)), root, "score"), side = P.el("div", "mp-rs-side", top);
    const sbox = P.el("div", "mp-rs-stars", side), base = P.el("div", "mp-rs-layer", sbox), fillBox = P.el("div", "mp-rs-layer is-fill", sbox);
    for (const layer of [base, fillBox]) {
      const row = P.el("div", "mp-rs-row", layer);
      for (let i = 0; i < 5; i++) { const sv = P.svg("svg", { viewBox: "0 0 24 24", class: "mp-rs-star" }, row); P.svg("path", { d: STAR }, sv); }
    }
    const cnt = P.el("div", "mp-rs-count", side, P.idNumber(v.count, 0) + " " + v.reviews_label);
    const bars = P.el("div", "mp-rs-bars", wrap), rows = [];
    for (let i = 0; i < 5; i++) {
      const share = v.dist[i] / total, r = P.tagId(P.el("div", "mp-rs-bar", bars), root, "bar-" + (5 - i));
      P.el("span", "", r, String(5 - i)); const tr = P.el("div", "mp-rs-track", r), f = P.el("div", "mp-rs-fillbar", tr); const pc = P.el("span", "mp-rs-pct", r, Math.round(share * 100) + "%");
      rows.push({ r, f, pc, share });
    }
    const p = P.plan(v, 2.9, { hold: 1.2 }), s = P.sched(p);
    tl.fromTo(title, { opacity: 0, yPercent: 40 }, { opacity: 1, yPercent: 0, duration: s.d(0.5), ease: E.land }, s.t(0.1));
    const st = { x: 0 };
    tl.fromTo(st, { x: 0 }, { x: v.score, duration: s.d(1.2), ease: E.land, immediateRender: false, onUpdate: () => { score.textContent = P.idNumber(st.x, 1); } }, s.t(0.3));
    tl.fromTo(score, { opacity: 0, scale: 0.92 }, { opacity: 1, scale: 1, duration: s.d(0.5), ease: E.land }, s.t(0.3));
    tl.fromTo(fillBox, { width: "0%" }, { width: (v.score / 5) * 100 + "%", duration: s.d(1.2), ease: E.land }, s.t(0.45));
    tl.fromTo(cnt, { opacity: 0 }, { opacity: 1, duration: s.d(0.5), ease: E.land }, s.t(0.6));
    rows.forEach((o, i) => {
      const t = s.t(1.0 + i * 0.12);
      tl.fromTo(o.f, { scaleX: 0 }, { scaleX: Math.max(0.0001, o.share), duration: s.d(0.8), ease: E.land }, t);
      tl.fromTo([o.r.firstChild, o.pc], { opacity: 0 }, { opacity: 1, duration: s.d(0.4), ease: E.land }, t);
    });
    P.exitFade(tl, p, wrap);
    return p.result;
  });
})(window.MosioPrims);
