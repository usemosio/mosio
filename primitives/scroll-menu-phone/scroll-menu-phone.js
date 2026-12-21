(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  const ITEMS = [["Nasi ayam geprek", "Sambal bawang, lalapan", 22000], ["Nasi ayam bakar", "Bumbu kecap, sambal terasi", 25000], ["Mie goreng jawa", "Telur, sayur, kerupuk", 18000], ["Soto ayam", "Kuah bening, soun", 20000],
    ["Gado-gado", "Bumbu kacang, lontong", 17000], ["Tempe mendoan", "5 potong, sambal kecap", 10000], ["Es teh manis", "Gelas besar", 5000]].map((a) => ({ name: a[0], desc: a[1], price: a[2] }));
  const SHAPES = ['<circle cx="50" cy="50" r="38"/>', '<rect x="14" y="14" width="72" height="72" rx="20"/>', '<path d="M50 10 L90 50 L50 90 L10 50 Z"/>'];
  const RH = 3.6, EXP = 2.6, HEAD = 4, SH = 25.4, SW = 12.1, LH = SH - HEAD;
  // root = an empty box (.mp-com). A drawn phone (all sizes fixed in em) shows a menu list. The list scrolls with a decaying ease so
  // item `tap_item` sits near the top, a touch dot taps it (the row expands to show the price and a button), taps the button, and
  // a cart badge shows 1. Menu rows are typed objects; prices are whole rupiah.
  P.define("scroll-menu-phone", Object.assign({}, C, { title: "Warung Sambal Rina", caption: "Pesan dari meja, tanpa antre", items: ITEMS, tap_item: 6, button: "Tambah" }), (tl, target, v) => {
    const id = "scroll-menu-phone";
    P.str(id, "title", v.title, 28); P.str(id, "caption", v.caption, 40); P.str(id, "button", v.button, 12);
    const list = P.objs(id, "items", v.items, 3, 12), n = list.length;
    list.forEach((r, i) => { P.str(id, "items[" + i + "].name", r.name, 24); P.str(id, "items[" + i + "].desc", r.desc, 32); P.int(id, "items[" + i + "].price", r.price, 0, 1e9); });
    const tapI = P.int(id, "tap_item", v.tap_item, 1, n) - 1;
    const root = P.one(target, id), wrap = P.tagId(P.el("div", "mp-smp", root), root, "menu");
    const cap = v.caption ? P.el("div", "mp-smp-cap", wrap, v.caption) : null, phone = P.tagId(P.el("div", "mp-smp-phone", wrap), root, "phone"), scr = P.el("div", "mp-smp-screen", phone);
    P.el("div", "mp-smp-notch", scr);
    const head = P.el("div", "mp-smp-head", scr), cart = P.el("i", "mp-smp-cart", head, "1"); P.el("span", "", head, v.title); head.appendChild(cart);
    const view = P.el("div", "mp-smp-view", scr), ul = P.el("div", "mp-smp-list", view), exps = [], marks = [], btns = [];
    list.forEach((r, i) => {
      const row = P.el("div", "mp-smp-row", ul), hi = P.el("b", "mp-smp-hi", row), main = P.el("div", "mp-smp-main", row);
      P.svg("svg", { viewBox: "0 0 100 100" }, P.el("div", "mp-smp-thumb", main)).innerHTML = SHAPES[i % 3];
      const tx = P.el("div", "mp-smp-txt", main); P.el("span", "mp-smp-name", tx, r.name); P.el("span", "mp-smp-desc", tx, r.desc);
      const ex = P.el("div", "mp-smp-exp", row); P.el("span", "mp-smp-price", ex, P.rp(r.price)); btns.push(P.el("span", "mp-smp-btn", ex, v.button));
      exps.push(ex); marks.push(hi);
    });
    const rowTop = tapI * RH, maxScroll = Math.max(0, n * RH + EXP - LH), tgt = Math.min(maxScroll, Math.max(0, rowTop - LH * 0.22));
    const touch = P.el("div", "mp-smp-touch", scr), rip = P.el("div", "mp-smp-rip", scr);
    const rowY = HEAD + rowTop - tgt, tapX = SW * 0.62, tapY = rowY + RH / 2, btnX = SW - 1 - 2.2, btnY = rowY + RH + EXP / 2, em = (x) => x + "em";
    const p = P.plan(v, 5.6, { hold: 1.2 }), s = P.sched(p);
    gsap.set(touch, { left: em(SW * 0.86), top: em(SH + 2), opacity: 0 }); gsap.set(rip, { left: em(tapX), top: em(tapY), opacity: 0 }); gsap.set(cart, { opacity: 0 });
    tl.fromTo(phone, { yPercent: 8, opacity: 0 }, { yPercent: 0, opacity: 1, duration: s.d(0.8), ease: E.land }, s.t(0.05));
    if (cap) tl.fromTo(cap, { opacity: 0, yPercent: 20 }, { opacity: 1, yPercent: 0, duration: s.d(0.6), ease: E.land }, s.t(0.3));
    tl.fromTo(ul, { top: "0em" }, { top: em(-tgt * 0.7), duration: s.d(1.3), ease: E.land, immediateRender: false }, s.t(0.9));
    tl.to(ul, { top: em(-tgt), duration: s.d(0.9), ease: E.land, immediateRender: false }, s.t(2.1));
    tl.to(touch, { opacity: 1, duration: s.d(0.2), immediateRender: false }, s.t(2.7));
    tl.to(touch, { left: em(tapX), top: em(tapY), duration: s.d(0.6), ease: E.land, immediateRender: false }, s.t(2.7));
    const tap = (t, x, y) => {
      tl.fromTo(touch, { scale: 1 }, { scale: 0.78, duration: s.d(0.1), ease: E.launch, immediateRender: false }, s.t(t));
      tl.to(touch, { scale: 1, duration: s.d(0.2), ease: E.land, immediateRender: false }, s.t(t + 0.1));
      tl.fromTo(rip, { left: em(x), top: em(y), scale: 0.6, opacity: 0.8 }, { left: em(x), top: em(y), scale: 2, opacity: 0, duration: s.d(0.5), ease: E.land, immediateRender: false }, s.t(t));
    };
    tap(3.4, tapX, tapY);
    tl.fromTo(marks[tapI], { opacity: 0 }, { opacity: 1, duration: s.d(0.2), immediateRender: false }, s.t(3.45));
    tl.fromTo(exps[tapI], { height: "0em", opacity: 0 }, { height: em(EXP), duration: s.d(0.5), ease: E.land, immediateRender: false }, s.t(3.6));
    tl.to(exps[tapI], { opacity: 1, duration: s.d(0.35), ease: E.land, immediateRender: false }, s.t(3.75));
    tl.to(touch, { left: em(btnX), top: em(btnY), duration: s.d(0.55), ease: E.move, immediateRender: false }, s.t(4.2));
    tap(4.85, btnX, btnY);
    tl.fromTo(btns[tapI], { scale: 1 }, { scale: 0.94, duration: s.d(0.1), ease: E.launch, immediateRender: false }, s.t(4.85));
    tl.to(btns[tapI], { scale: 1, duration: s.d(0.25), ease: E.overshoot, immediateRender: false }, s.t(4.95));
    tl.fromTo(cart, { opacity: 0, scale: 0.4 }, { opacity: 1, scale: 1, duration: s.d(0.4), ease: E.overshoot, immediateRender: false }, s.t(5.0));
    tl.to(touch, { opacity: 0, duration: s.d(0.3), immediateRender: false }, s.t(5.3));
    P.exitFade(tl, p, wrap);
    return p.result;
  });
})(window.MosioPrims);
