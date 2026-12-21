(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  // root = an empty box (.mp-com). A card with `slots` dashed circles (6 to 10): `filled` stamps press in one after another,
  // each tilted by a seeded angle; the counter steps up with them. When filled reaches slots - 1 the last slot opens as the
  // reward. Stamps land on whole steps of `stamp_gap`; the counter changes on the stamp, never between.
  P.define("loyalty-stamp-card", Object.assign({}, C, { shop: "Kopi Senja", card_title: "Kartu stempel", slots: 10, filled: 9, reward: "GRATIS 1", note: "Beli 9 kopi, yang ke-10 gratis", stamp_gap: 0.26, seed: 11 }), (tl, target, v) => {
    const id = "loyalty-stamp-card";
    P.str(id, "shop", v.shop, 28); P.str(id, "card_title", v.card_title, 28); P.str(id, "reward", v.reward, 10); P.str(id, "note", v.note, 48);
    P.int(id, "slots", v.slots, 6, 10); P.int(id, "filled", v.filled, 0, 10); P.num(id, "stamp_gap", v.stamp_gap, 0.12, 0.6); P.int(id, "seed", v.seed, 1, 999);
    const slots = v.slots, stamps = Math.min(v.filled, slots - 1), reward = v.filled >= slots - 1, rnd = P.rng(v.seed);
    const root = P.one(target, id), card = P.tagId(P.el("div", "mp-lsc", root), root, "card");
    const head = P.el("div", "mp-lsc-head", card), left = P.el("div", "", head);
    P.el("div", "mp-lsc-shop", left, v.shop); if (v.card_title) P.el("div", "mp-lsc-sub", left, v.card_title);
    const count = P.el("div", "mp-lsc-count", head), setCount = (k) => { count.textContent = String(Math.round(k)); P.el("span", "", count, "/" + slots); };
    setCount(0);
    const grid = P.el("div", "mp-lsc-grid", card); grid.style.gridTemplateColumns = "repeat(" + Math.ceil(slots / 2) + ", 1fr)";
    const cells = [], inks = [];
    for (let i = 0; i < slots; i++) {
      const cell = P.el("div", "mp-lsc-slot", grid), ring = P.el("i", "mp-lsc-ring", cell), num = P.el("span", "", cell, String(i + 1));
      cells.push({ cell, ring, num });
      if (i < stamps) {
        const sv = P.svg("svg", { viewBox: "0 0 100 100" }, cell), g = P.svg("g", { class: "mp-lsc-ink" }, sv);
        P.svg("circle", { cx: 50, cy: 50, r: 42, "stroke-width": 4.5 }, g); P.svg("circle", { cx: 50, cy: 50, r: 34, "stroke-width": 1.6 }, g);
        const pts = [];
        for (let k = 0; k < 10; k++) { const r = k % 2 ? 11 : 24, a = -Math.PI / 2 + (k * Math.PI) / 5; pts.push((50 + r * Math.cos(a)).toFixed(2) + "," + (50 + r * Math.sin(a)).toFixed(2)); }
        P.svg("polygon", { points: pts.join(" "), class: "mp-lsc-fill" }, g);
        inks.push({ sv, c: cells[i], rot: Math.round((rnd() - 0.5) * 24) });
      }
    }
    const gift = reward ? P.el("div", "mp-lsc-gift", cells[slots - 1].cell, v.reward) : null;
    const note = v.note ? P.el("div", "mp-lsc-note", card, v.note) : null;
    const g = v.stamp_gap, t0 = 0.95, tg = t0 + stamps * g + 0.45;
    const p = P.plan(v, (reward ? tg + 0.9 : t0 + stamps * g + 0.6), { hold: 1.2 }), s = P.sched(p);
    tl.fromTo(card, { opacity: 0, yPercent: 8 }, { opacity: 1, yPercent: 0, duration: s.d(0.6), ease: E.land }, s.t(0.1));
    inks.forEach((o, i) => {
      const t = t0 + i * g;
      tl.fromTo(o.sv, { scale: 1.9, opacity: 0, rotation: o.rot }, { scale: 1, opacity: 1, rotation: o.rot, duration: s.d(0.14), ease: E.launch, immediateRender: false }, s.t(t));
      tl.fromTo([o.c.num, o.c.ring], { opacity: 1 }, { opacity: 0, duration: s.d(0.06), immediateRender: false }, s.t(t + 0.1));
      tl.fromTo(o.c.cell, { scale: 1 }, { scale: 0.94, duration: s.d(0.06), ease: E.land, immediateRender: false }, s.t(t + 0.13));
      tl.to(o.c.cell, { scale: 1, duration: s.d(0.22), ease: E.overshoot, immediateRender: false }, s.t(t + 0.19));
    });
    if (stamps > 0) {
      const st = { v: 0 };
      tl.fromTo(st, { v: 0 }, { v: stamps, duration: s.d(stamps * g), ease: "steps(" + stamps + ")", immediateRender: false, onUpdate: () => { count.textContent = String(Math.round(st.v)); P.el("span", "", count, "/" + slots); } }, s.t(t0 + 0.14 - g));
    }
    if (gift) {
      const last = cells[slots - 1];
      tl.fromTo(gift, { scale: 0, opacity: 0 }, { scale: 1, opacity: 1, duration: s.d(0.5), ease: E.overshoot, immediateRender: false }, s.t(tg));
      tl.fromTo([last.num, last.ring], { opacity: 1 }, { opacity: 0, duration: s.d(0.06), immediateRender: false }, s.t(tg));
      count.style.transformOrigin = "100% 60%";
      tl.fromTo(count, { scale: 1 }, { scale: 1.12, duration: s.d(0.15), ease: E.land, immediateRender: false }, s.t(tg + 0.25));
      tl.to(count, { scale: 1, duration: s.d(0.3), ease: E.land, immediateRender: false }, s.t(tg + 0.4));
    }
    void note; P.exitFade(tl, p, card);
    return p.result;
  });
})(window.MosioPrims);
