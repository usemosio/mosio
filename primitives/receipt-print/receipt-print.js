(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  // root = an empty box (.mp-com). The primitive builds a printer slot and a paper receipt in it: shop, address, an optional
  // line, the items (name, qty, unit price in whole rupiah), a total and a footer. The paper prints out line by line from the
  // slot (a stepped reveal, one step per line), then the stamp lands with a small thunk. Prices are written as Rp45.000.
  P.define("receipt-print", Object.assign({}, C, {
    shop: "Kopi Senja", address: "Jl. Melati No. 12, Bandung", meta: "Struk no. 0412",
    items: [{ name: "Kopi susu", qty: 2, price: 14000 }, { name: "Roti bakar", qty: 1, price: 12000 }, { name: "Es teh", qty: 1, price: 5000 }],
    total: null, total_label: "TOTAL", footer: "Terima kasih", stamp: "LUNAS",
  }), (tl, target, v) => {
    const id = "receipt-print";
    P.str(id, "shop", v.shop, 40); P.str(id, "address", v.address, 60); P.str(id, "meta", v.meta, 60);
    P.str(id, "total_label", v.total_label, 16); P.str(id, "footer", v.footer, 60); P.str(id, "stamp", v.stamp, 12);
    if (!Array.isArray(v.items) || v.items.length < 1 || v.items.length > 7) throw new Error("E_PRIM_VAR receipt-print: items must be a list of 1 to 7 { name, qty, price }");
    v.items.forEach((it, i) => {
      if (!it || typeof it.name !== "string" || !it.name || it.name.length > 22) throw new Error("E_PRIM_VAR receipt-print: items[" + i + "].name must be text of 1 to 22 characters");
      P.int(id, "items[" + i + "].qty", it.qty, 1, 99); P.int(id, "items[" + i + "].price", it.price, 0, 1e9);
    });
    const sum = v.items.reduce((t, it) => t + it.qty * it.price, 0);
    const total = v.total == null ? sum : P.int(id, "total", v.total, 0, 1e12);
    const root = P.one(target, id), S = P.sched(P.plan(v, 1, {}));
    const box = P.tagId(P.el("div", "mp-rcp", root), root, "receipt");
    P.el("div", "mp-rcp-slot", box);
    const paper = P.tagId(P.el("div", "mp-rcp-paper", box), root, "paper");
    let rows = 0;
    const row = (cls, a, b) => { const r = P.el("div", "mp-rcp-row " + cls, paper); P.el("span", "", r, a); if (b != null) P.el("span", "", r, b); rows++; return r; };
    row("is-shop", v.shop);
    if (v.address) row("is-dim", v.address);
    if (v.meta) row("is-dim", v.meta);
    P.el("div", "mp-rcp-rule", paper);
    for (const it of v.items) row("", it.qty + "× " + it.name, P.rp(it.qty * it.price));
    P.el("div", "mp-rcp-rule", paper);
    row("is-total", v.total_label, P.rp(total));
    if (v.footer) row("is-dim", v.footer);
    const stamp = P.tagId(P.el("div", "mp-rcp-stamp", box, v.stamp), root, "stamp");
    const printS = Math.min(4, 0.35 + rows * 0.2), natural = 0.35 + printS + 0.55 + 0.5;
    const p = P.plan(v, natural, { hold: 1.0 }), s = P.sched(p);
    tl.fromTo(box, { opacity: 0, yPercent: -4 }, { opacity: 1, yPercent: 0, duration: s.d(0.3), ease: E.land }, p.at);
    tl.fromTo(paper, { clipPath: "inset(0% 0% 100% 0%)" }, { clipPath: "inset(0% 0% 0% 0%)", duration: s.d(printS), ease: "steps(" + rows + ")" }, s.t(0.35));
    const ts = s.t(0.35 + printS + 0.55);
    tl.fromTo(stamp, { scale: 2.6, opacity: 0, rotation: -12 }, { scale: 1, opacity: 1, rotation: -12, duration: s.d(0.2), ease: E.launch }, ts);
    tl.fromTo(box, { y: 0 }, { y: 6, duration: s.d(0.07), ease: E.land, immediateRender: false }, s.t(0.35 + printS + 0.75));
    tl.to(box, { y: 0, duration: s.d(0.3), ease: E.overshoot }, s.t(0.35 + printS + 0.82));
    P.exitFade(tl, p, box);
    return p.result;
  });
})(window.MosioPrims);
