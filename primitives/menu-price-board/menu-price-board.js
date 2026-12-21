(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  const ITEMS = [["Nasi Ayam Bakar", 25000, "sambal matah, lalapan"], ["Soto Betawi", 28000, "kuah santan gurih"], ["Mie Goreng Jawa", 22000, "pakai telur bebek"], ["Es Teh Serai", 8000, "segar, tidak terlalu manis"]].map((a) => ({ name: a[0], price: a[1], note: a[2] }));
  // root = an empty box (.mp-com). A kicker and title, then 2 to 8 menu rows (name, dotted leader, price in whole rupiah) slide in one by
  // one; the type size follows the number of rows, and row notes show only up to 5 rows. A note, a footer (name, line, button) and a light
  // sweep along the prices follow.
  P.define("menu-price-board", Object.assign({}, C, { kicker: "Dari dapur kami,", title: "Menu Hari Ini", items: ITEMS, note: "favorit!", footer_name: "Dapur Mama Ika", footer_line: "Buka setiap hari 10.00–21.00", footer_button: "Pesan: 0812-3456-7890" }), (tl, target, v) => {
    const id = "menu-price-board";
    P.str(id, "kicker", v.kicker, 24); P.str(id, "title", v.title, 28); P.str(id, "note", v.note, 16); P.str(id, "footer_name", v.footer_name, 28); P.str(id, "footer_line", v.footer_line, 40); P.str(id, "footer_button", v.footer_button, 28);
    const rows = P.objs(id, "items", v.items, 2, 8), N = rows.length;
    rows.forEach((r, i) => { P.str(id, "items[" + i + "].name", r.name, 24); P.int(id, "items[" + i + "].price", r.price, 0, 1e9); P.str(id, "items[" + i + "].note", r.note, 32); });
    const root = P.one(target, id), wrap = P.tagId(P.el("div", "mp-mpb is-n" + (N <= 4 ? "4" : N <= 6 ? "6" : "8"), root), root, "board");
    const kicker = v.kicker ? P.el("div", "mp-mpb-kicker", wrap, v.kicker) : null, title = P.el("span", "", P.el("div", "mp-mpb-mask", wrap), v.title); title.className = "mp-mpb-title";
    const list = P.el("div", "mp-mpb-list", wrap), showNote = N <= 5;
    const items = rows.map((r, i) => {
      const it = P.tagId(P.el("div", "mp-mpb-item", list), root, "item-" + (i + 1)), left = P.el("div", "mp-mpb-left", it);
      P.el("div", "mp-mpb-name", left, r.name); if (showNote && r.note) P.el("span", "mp-mpb-sub", left, r.note);
      const dots = P.el("i", "mp-mpb-dots", it), price = P.el("div", "mp-mpb-price", it, P.rp(r.price));
      return { it, dots, price };
    });
    const hand = v.note ? P.el("div", "mp-mpb-hand", wrap, v.note) : null;
    const foot = P.el("div", "mp-mpb-foot", wrap), fparts = [];
    if (v.footer_name) fparts.push(P.el("div", "mp-mpb-fname", foot, v.footer_name)); if (v.footer_line) fparts.push(P.el("div", "mp-mpb-fline", foot, v.footer_line)); if (v.footer_button) fparts.push(P.el("div", "mp-mpb-fbtn", foot, v.footer_button));
    const t0 = 1.6, step = Math.min(0.55, 3.2 / N), done = t0 + (N - 1) * step + 0.9, sw = done + 1.6, sstep = Math.min(0.3, 1.5 / N);
    const p = P.plan(v, sw + N * sstep + 0.5, { hold: 1.2 }), s = P.sched(p);
    if (kicker) tl.fromTo(kicker, { yPercent: -60, opacity: 0 }, { yPercent: 0, opacity: 1, duration: s.d(0.6), ease: E.land }, s.t(0.3));
    tl.fromTo(title, { yPercent: 115 }, { yPercent: 0, duration: s.d(0.8), ease: E.land }, s.t(0.5));
    items.forEach((o, i) => {
      const at = t0 + i * step;
      tl.fromTo(o.it, { xPercent: -15, opacity: 0 }, { xPercent: 0, opacity: 1, duration: s.d(0.55), ease: E.land }, s.t(at));
      tl.fromTo(o.dots, { scaleX: 0 }, { scaleX: 1, duration: s.d(0.5), ease: E.land }, s.t(at + 0.2));
      tl.fromTo(o.price, { scale: 0.4, opacity: 0 }, { scale: 1, opacity: 1, duration: s.d(0.45), ease: E.land }, s.t(at + 0.45));
      tl.fromTo(o.price, { scale: 1 }, { scale: 1.08, duration: s.d(0.25), yoyo: true, repeat: 1, ease: "sine.inOut", immediateRender: false }, s.t(sw + i * sstep));
    });
    if (hand) tl.fromTo(hand, { yPercent: 60, opacity: 0 }, { yPercent: 0, opacity: 1, duration: s.d(0.5), ease: E.land }, s.t(done));
    if (fparts.length) tl.fromTo(fparts, { yPercent: 60, opacity: 0 }, { yPercent: 0, opacity: 1, duration: s.d(0.6), ease: E.land, stagger: s.d(0.18) }, s.t(done + 0.3));
    P.exitFade(tl, p, wrap);
    return p.result;
  });
})(window.MosioPrims);
