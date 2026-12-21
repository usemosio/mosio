(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  const PRODUCTS = [["Kue lapis", 3000], ["Klepon", 2500], ["Dadar gulung", 3500], ["Lemper ayam", 4000], ["Bika ambon", 6000], ["Onde-onde", 2500]].map((a) => ({ name: a[0], price: a[1] }));
  const SHAPES = ['<circle cx="50" cy="50" r="40" opacity=".6"/><circle cx="50" cy="50" r="18"/>', '<rect x="14" y="14" width="72" height="72" rx="22" opacity=".6"/><rect x="34" y="34" width="32" height="32" rx="10"/>', '<path d="M50 8 L92 50 L50 92 L8 50 Z" opacity=".6"/><circle cx="50" cy="50" r="14"/>'];
  // root = an empty box (.mp-com). A title and a grid of 4 to 9 product tiles (name, price in whole rupiah, a drawn placeholder shape)
  // flip in one after another; `highlight` (1-based, 0 = none) is then promoted: the others dim, it grows and a badge lands on it.
  P.define("product-grid-reveal", Object.assign({}, C, { title: "Kue basah favorit", products: PRODUCTS, highlight: 5, badge: "Terlaris" }), (tl, target, v) => {
    const id = "product-grid-reveal";
    P.str(id, "title", v.title, 40); P.str(id, "badge", v.badge, 16);
    const list = P.objs(id, "products", v.products, 4, 9), n = list.length;
    P.int(id, "highlight", v.highlight, 0, n);
    list.forEach((r, i) => { P.str(id, "products[" + i + "].name", r.name, 20); P.int(id, "products[" + i + "].price", r.price, 0, 1e9); });
    const root = P.one(target, id), wrap = P.tagId(P.el("div", "mp-pgr", root), root, "grid");
    const title = v.title ? P.el("div", "mp-pgr-title", wrap, v.title) : null, grid = P.el("div", "mp-pgr-grid", wrap), cols = n <= 4 ? 2 : 3;
    grid.style.gridTemplateColumns = "repeat(" + cols + ", 1fr)";
    const tiles = list.map((r, i) => {
      const t = P.el("div", "mp-pgr-tile", grid), art = P.el("div", "mp-pgr-art", t);
      P.svg("svg", { viewBox: "0 0 100 100" }, art).innerHTML = SHAPES[i % 3];
      const m = P.el("div", "mp-pgr-meta", t); P.el("span", "mp-pgr-name", m, r.name); P.el("span", "mp-pgr-price", m, P.rp(r.price));
      return t;
    });
    const hi = v.highlight - 1, badge = hi >= 0 && v.badge ? P.el("span", "mp-pgr-badge", tiles[hi], v.badge) : null;
    const hiT = 0.3 + (n - 1) * 0.09 + 0.6 + 0.5;
    const p = P.plan(v, hi >= 0 ? hiT + 1.0 : hiT, { hold: 1.2 }), s = P.sched(p);
    if (title) tl.fromTo(title, { opacity: 0, yPercent: -40 }, { opacity: 1, yPercent: 0, duration: s.d(0.5), ease: E.land }, s.t(0.1));
    tiles.forEach((t, i) => tl.fromTo(t, { rotationY: -90, opacity: 0, transformPerspective: 600 }, { rotationY: 0, opacity: 1, transformPerspective: 600, duration: s.d(0.6), ease: E.land }, s.t(0.3 + i * 0.09)));
    if (hi >= 0) {
      tiles.forEach((t, i) => { if (i !== hi) tl.fromTo(t, { opacity: 1 }, { opacity: 0.45, duration: s.d(0.4), ease: E.land, immediateRender: false }, s.t(hiT)); });
      tl.set(tiles[hi], { zIndex: 5 }, s.t(hiT));
      tl.fromTo(tiles[hi], { scale: 1 }, { scale: 1.12, duration: s.d(0.5), ease: E.land, immediateRender: false }, s.t(hiT));
      if (badge) tl.fromTo(badge, { scale: 0.4, opacity: 0 }, { scale: 1, opacity: 1, duration: s.d(0.4), ease: E.overshoot }, s.t(hiT + 0.3));
    }
    P.exitFade(tl, p, wrap);
    return p.result;
  });
})(window.MosioPrims);
