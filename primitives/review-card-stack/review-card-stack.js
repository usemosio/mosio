(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  const STAR = "M50 6 L62.3 36.5 L95 39 L70 60.5 L77.8 92 L50 74.6 L22.2 92 L30 60.5 L5 39 L37.7 36.5 Z";
  const REVIEWS = [
    { name: "Sari", stars: 5, quote: "Kopinya enak, harganya masuk akal. Langganan tiap minggu." },
    { name: "Budi", stars: 5, quote: "Pesan lewat chat, 15 menit sudah sampai." },
    { name: "Maya", stars: 4, quote: "Roti bakarnya renyah, porsinya pas." },
  ];
  // root = an empty box (.mp-com). 2 to 4 review cards arrive as a stack (front card lowest), then the front card swings out
  // and goes to the back, one card per shuffle, `hold` seconds apart, until every review has been in front. Positions are
  // percentages of the card, so the stack scales with the font size.
  P.define("review-card-stack", Object.assign({}, C, { heading: "Kata pelanggan kami", reviews: REVIEWS, hold: 1.5 }), (tl, target, v) => {
    const id = "review-card-stack";
    P.str(id, "heading", v.heading, 40); P.num(id, "hold", v.hold, 0.8, 2.5);
    const list = P.objs(id, "reviews", v.reviews, 2, 4), n = list.length;
    list.forEach((r, i) => { P.str(id, "reviews[" + i + "].name", r.name, 24); P.int(id, "reviews[" + i + "].stars", r.stars, 1, 5); P.str(id, "reviews[" + i + "].quote", r.quote, 90); });
    const root = P.one(target, id), wrap = P.tagId(P.el("div", "mp-rvs", root), root, "stack");
    const head = v.heading ? P.el("div", "mp-rvs-head", wrap, v.heading) : null, box = P.el("div", "mp-rvs-box", wrap);
    box.style.height = 9 + (n - 1) * 1.1 + "em";
    const cards = list.map((r, i) => {
      const c = P.tagId(P.el("div", "mp-rvs-card", box), root, "card-" + (i + 1)), st = P.el("div", "mp-rvs-stars", c);
      for (let s = 0; s < 5; s++) { const sv = P.svg("svg", { viewBox: "0 0 100 100" }, st); P.svg("path", { d: STAR, class: s < r.stars ? "is-on" : "" }, sv); }
      P.el("div", "mp-rvs-quote", c, "“" + r.quote + "”");
      const who = P.el("div", "mp-rvs-who", c); P.el("i", "", who, (r.name.charAt(0) || "?").toUpperCase()); P.el("span", "", who, r.name);
      c.style.top = (n - 1) * 1.1 + "em";
      return c;
    });
    const sy = (k) => -k * 12.2, ss = (k) => 1 - k * 0.055, gap = v.hold + 0.8;
    const t0 = 0.3 + (n - 1) * 0.17 + 0.75 + 0.5;
    const p = P.plan(v, t0 + (n - 1) * gap, { hold: 0.8 }), s = P.sched(p);
    cards.forEach((c, i) => gsap.set(c, { yPercent: sy(i), scale: ss(i), zIndex: n - i }));
    if (head) tl.fromTo(head, { opacity: 0, yPercent: -40 }, { opacity: 1, yPercent: 0, duration: s.d(0.5), ease: E.land }, s.t(0.1));
    for (let k = n - 1; k >= 0; k--) tl.fromTo(cards[k], { yPercent: sy(k) + 320, opacity: 0 }, { yPercent: sy(k), opacity: 1, duration: s.d(0.75), ease: E.land }, s.t(0.3 + (n - 1 - k) * 0.17));
    let order = cards.slice(), t = t0;
    for (let r = 1; r < n; r++) {
      const front = order[0], rest = order.slice(1);
      tl.to(front, { xPercent: 110, rotation: 6, duration: s.d(0.32), ease: E.launch, immediateRender: false }, s.t(t));
      tl.set(front, { zIndex: 0 }, s.t(t + 0.32));
      tl.to(front, { xPercent: 0, rotation: 0, yPercent: sy(n - 1), scale: ss(n - 1), duration: s.d(0.5), ease: E.land, immediateRender: false }, s.t(t + 0.32));
      rest.forEach((o, j) => { tl.to(o, { yPercent: sy(j), scale: ss(j), duration: s.d(0.55), ease: E.move, immediateRender: false }, s.t(t + 0.18)); tl.set(o, { zIndex: n - j }, s.t(t + 0.3)); });
      order = rest.concat([front]); t += gap;
    }
    P.exitFade(tl, p, wrap);
    return p.result;
  });
})(window.MosioPrims);
