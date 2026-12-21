(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  // Generic product glyphs (cup, bun, cookie, jar): drawn with currentColor, no brand marks.
  const GLYPH = [
    '<path d="M22 34h50l-5 44a8 8 0 0 1-8 7H35a8 8 0 0 1-8-7z"/><path d="M72 42h6a10 10 0 0 1 0 20h-9" fill="none" stroke="currentColor" stroke-width="6" stroke-linecap="round"/>',
    '<rect x="14" y="36" width="72" height="46" rx="20"/>',
    '<circle cx="50" cy="58" r="38"/>',
    '<rect x="24" y="30" width="52" height="12" rx="5"/><rect x="20" y="42" width="60" height="46" rx="12"/>',
  ];
  const PRODUCTS = [{ name: "Kopi susu", price: 18000 }, { name: "Roti bakar", price: 15000 }, { name: "Cookies", price: 12000 }];
  // root = an empty box (.mp-com). 2 to 4 product tiles drop one by one into a box, `drop_gap` apart; the total counts up with each
  // landing (whole rupiah) and a saving badge stamps on at the end, after which the total falls by the saving.
  P.define("bundle-builder", Object.assign({}, C, { title: "Paket Hemat", products: PRODUCTS, total_label: "Total", saving: 15000, saving_label: "Hemat", drop_gap: 0.7 }), (tl, target, v) => {
    const id = "bundle-builder";
    P.str(id, "title", v.title, 28); P.str(id, "total_label", v.total_label, 20); P.str(id, "saving_label", v.saving_label, 16);
    P.int(id, "saving", v.saving, 0, 1e9); P.num(id, "drop_gap", v.drop_gap, 0.4, 1.4);
    const list = P.objs(id, "products", v.products, 2, 4), n = list.length;
    list.forEach((r, i) => { P.str(id, "products[" + i + "].name", r.name, 22); P.int(id, "products[" + i + "].price", r.price, 0, 1e9); });
    const sum = list.reduce((a, r) => a + r.price, 0);
    if (v.saving > sum) throw new Error("E_PRIM_VAR " + id + ": saving (" + v.saving + ") must not exceed the sum of the prices (" + sum + ")");
    const rnd = P.rng(9), root = P.one(target, id), wrap = P.tagId(P.el("div", "mp-bnd", root), root, "bundle");
    const top = P.el("div", "mp-bnd-top", wrap); P.el("div", "mp-bnd-tl", top, v.total_label);
    const total = P.tagId(P.el("div", "mp-bnd-total", top, P.rp(0)), root, "total");
    const stage = P.el("div", "mp-bnd-stage", wrap); P.el("div", "mp-bnd-back", stage);
    const tiles = list.map((r, i) => {
      const t = P.el("div", "mp-bnd-tile" + (n > 3 ? " is-4" : ""), stage); t.style.width = 100 / n - 3 + "%"; t.style.left = (i * 100) / n + 1.5 + "%";
      P.el("div", "mp-bnd-tn", t, r.name); P.el("div", "mp-bnd-tp", t, P.rp(r.price));
      P.svg("svg", { viewBox: "0 0 100 100" }, t).innerHTML = GLYPH[i % 4];
      return { el: t, rot: Math.round((rnd() - 0.5) * 50) / 10 };
    });
    const front = P.el("div", "mp-bnd-front", stage); P.el("span", "", front, v.title);
    const badge = v.saving ? P.tagId(P.el("div", "mp-bnd-badge", stage, v.saving_label + " " + P.rp(v.saving)), root, "badge") : null;
    const g = v.drop_gap, t0 = 0.9, last = t0 + (n - 1) * g + 0.72, tb = last + 0.15;
    const p = P.plan(v, v.saving ? tb + 1.2 : tb + 0.4, { hold: 1.2 }), s = P.sched(p);
    const show = (x) => { total.textContent = P.rp(x); };
    tl.fromTo(top, { opacity: 0, yPercent: -20 }, { opacity: 1, yPercent: 0, duration: s.d(0.5), ease: E.land }, s.t(0.1));
    tl.fromTo(stage.querySelectorAll(".mp-bnd-back,.mp-bnd-front"), { opacity: 0, yPercent: 30 }, { opacity: 1, yPercent: 0, duration: s.d(0.55), ease: E.land }, s.t(0.2));
    let cum = 0;
    tiles.forEach((o, i) => {
      const t = t0 + i * g, d = 0.42, from = cum, st = { v: from }; cum += list[i].price;
      tl.fromTo(o.el, { yPercent: -420, rotation: o.rot * 4 }, { yPercent: 0, rotation: o.rot, duration: s.d(d), ease: E.launch }, s.t(t));
      tl.fromTo(o.el, { opacity: 0 }, { opacity: 1, duration: s.d(0.06) }, s.t(t));
      tl.to(o.el, { yPercent: -5, duration: s.d(0.11), ease: E.land, immediateRender: false }, s.t(t + d));
      tl.to(o.el, { yPercent: 0, duration: s.d(0.11), ease: E.launch, immediateRender: false }, s.t(t + d + 0.11));
      tl.fromTo(st, { v: from }, { v: cum, duration: s.d(0.35), ease: E.land, immediateRender: false, onUpdate: () => show(st.v) }, s.t(t + d - 0.05));
    });
    if (badge) {
      const c2 = { v: sum };
      tl.fromTo(badge, { scale: 2.2, opacity: 0, rotation: -14 }, { scale: 1, opacity: 1, rotation: -6, duration: s.d(0.22), ease: E.launch }, s.t(tb));
      tl.fromTo(c2, { v: sum }, { v: sum - v.saving, duration: s.d(0.8), ease: E.move, immediateRender: false, onUpdate: () => show(c2.v) }, s.t(tb + 0.3));
    }
    P.exitFade(tl, p, wrap);
    return p.result;
  });
})(window.MosioPrims);
