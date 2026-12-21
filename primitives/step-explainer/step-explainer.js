(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  const ICONS = {
    list: '<path d="M9 7h11M9 12h11M9 17h11"/><circle cx="4.5" cy="7" r="1"/><circle cx="4.5" cy="12" r="1"/><circle cx="4.5" cy="17" r="1"/>',
    chat: '<path d="M4 5h16v11H11l-5 4v-4H4z"/><path d="M8 9.5h8M8 12.5h5"/>',
    box: '<path d="M12 3l8 4v10l-8 4-8-4V7z"/><path d="M4 7l8 4 8-4M12 11v10"/>',
    card: '<rect x="3" y="6" width="18" height="12" rx="2"/><path d="M3 10h18M7 15h4"/>',
    clock: '<circle cx="12" cy="12" r="9"/><path d="M12 7v5l3.5 2"/>',
    pin: '<path d="M12 21s-6.5-6-6.5-11a6.5 6.5 0 0 1 13 0c0 5-6.5 11-6.5 11z"/><circle cx="12" cy="10" r="2.3"/>',
    check: '<circle cx="12" cy="12" r="9"/><path d="M8 12.5l3 3 5-6"/>',
  };
  const STEPS = [{ title: "Pilih menu", detail: "Lihat katalog dan tentukan pesananmu", icon: "list" }, { title: "Kirim pesanan", detail: "Lewat chat, tanpa antre", icon: "chat" }, { title: "Terima di rumah", detail: "Dikirim di hari yang sama", icon: "box" }];
  // root = an empty box (.mp-com). A title and 2 to 4 numbered steps (circle, line icon, title, detail) joined by lines that draw from step to step: a
  // row in a wide box, a column in a tall one. Each step lands 1.3 s after the previous one; the line to the next step draws as it lands.
  P.define("step-explainer", Object.assign({}, C, { title: "Cara pesan", steps: STEPS }), (tl, target, v) => {
    const id = "step-explainer";
    P.str(id, "title", v.title, 32);
    const steps = P.objs(id, "steps", v.steps, 2, 4), n = steps.length;
    steps.forEach((r, i) => { P.str(id, "steps[" + i + "].title", r.title, 24); P.str(id, "steps[" + i + "].detail", r.detail, 40); P.oneOf(id, "steps[" + i + "].icon", r.icon, Object.keys(ICONS)); });
    const root = P.one(target, id), col = root.offsetHeight > root.offsetWidth, wrap = P.tagId(P.el("div", "mp-stx" + (col ? " is-col" : ""), root), root, "steps");
    const title = v.title ? P.el("div", "mp-stx-title", wrap, v.title) : null, flow = P.el("div", "mp-stx-flow", wrap), items = [], lines = [];
    steps.forEach((r, i) => {
      if (i) lines.push(P.el("i", "mp-stx-line", flow));
      const st = P.tagId(P.el("div", "mp-stx-step", flow), root, "step-" + (i + 1)), c = P.el("div", "mp-stx-num", st, String(i + 1));
      const tile = P.el("div", "mp-stx-tile", st); P.svg("svg", { viewBox: "0 0 24 24" }, tile).innerHTML = ICONS[r.icon];
      const tx = P.el("div", "mp-stx-txt", st); P.el("span", "mp-stx-t", tx, r.title); P.el("span", "mp-stx-d", tx, r.detail);
      items.push({ c, tile, tx });
    });
    const gap = 1.3, p = P.plan(v, 0.7 + (n - 1) * gap + 1.2, { hold: 1.2 }), s = P.sched(p), prop = col ? "scaleY" : "scaleX";
    if (title) tl.fromTo(title, { opacity: 0, yPercent: -40 }, { opacity: 1, yPercent: 0, duration: s.d(0.6), ease: E.land }, s.t(0.1));
    items.forEach((o, i) => {
      const t0 = 0.7 + i * gap;
      tl.fromTo(o.c, { scale: 0 }, { scale: 1, duration: s.d(0.45), ease: E.overshoot }, s.t(t0));
      tl.fromTo([o.tile, o.tx], { opacity: 0, yPercent: 15 }, { opacity: 1, yPercent: 0, duration: s.d(0.5), ease: E.land, stagger: s.d(0.1) }, s.t(t0 + 0.1));
      if (i < n - 1) tl.fromTo(lines[i], { [prop]: 0 }, { [prop]: 1, duration: s.d(0.6), ease: E.move }, s.t(t0 + 0.6));
    });
    P.exitFade(tl, p, wrap);
    return p.result;
  });
})(window.MosioPrims);
