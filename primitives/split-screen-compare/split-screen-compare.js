(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  const ROWS = [["Bahan segar tiap hari", "Stok seminggu sekali"], ["Tanpa pengawet buatan", "Memakai pengawet"], ["Dikemas saat dipesan", "Dikemas sehari sebelumnya"], ["Garansi uang kembali", "Tanpa garansi"]].map((a) => ({ ours: a[0], theirs: a[1] }));
  // root = an empty box (.mp-com). A title and two columns, ours (ticks) against theirs (crosses). The columns slide in, then each
  // row lands in turn: the tick pops and draws, the text slides in, then the cross, and their text. 2 to 6 rows.
  P.define("split-screen-compare", Object.assign({}, C, { title: "Kenapa pilih kami?", ours_label: "Kami", theirs_label: "Biasanya", rows: ROWS }), (tl, target, v) => {
    const id = "split-screen-compare";
    P.str(id, "title", v.title, 40); P.str(id, "ours_label", v.ours_label, 16); P.str(id, "theirs_label", v.theirs_label, 16);
    const rows = P.objs(id, "rows", v.rows, 2, 6), n = rows.length;
    rows.forEach((r, i) => { P.str(id, "rows[" + i + "].ours", r.ours, 36); P.str(id, "rows[" + i + "].theirs", r.theirs, 36); });
    const root = P.one(target, id), wrap = P.tagId(P.el("div", "mp-ssc", root), root, "compare");
    const title = v.title ? P.el("div", "mp-ssc-title", wrap, v.title) : null, cols = P.el("div", "mp-ssc-cols", wrap);
    const mk = (cls, label) => { const c = P.el("div", "mp-ssc-col " + cls, cols); P.el("div", "mp-ssc-h", c, label); return c; };
    const oc = mk("is-ours", v.ours_label), tc = mk("is-theirs", v.theirs_label);
    const ICON = { ours: '<circle cx="20" cy="20" r="19" class="mp-ssc-bg"/><path d="M11 21 L18 28 L30 13" class="mp-ssc-d" pathLength="1"/>', theirs: '<circle cx="20" cy="20" r="18" class="mp-ssc-bg"/><path d="M13 13 L27 27" class="mp-ssc-d" pathLength="1"/><path d="M27 13 L13 27" class="mp-ssc-d" pathLength="1"/>' };
    const cells = rows.map((r) => {
      const mkc = (col, kind, text) => { const row = P.el("div", "mp-ssc-row", col), ic = P.el("span", "mp-ssc-ic", row); P.svg("svg", { viewBox: "0 0 40 40", class: "is-" + kind }, ic).innerHTML = ICON[kind]; ic.querySelectorAll(".mp-ssc-d").forEach((d) => { d.style.strokeDasharray = "1"; d.style.strokeDashoffset = "1"; }); return { ic, t: P.el("span", "mp-ssc-t", row, text) }; };
      return { a: mkc(oc, "ours", r.ours), b: mkc(tc, "theirs", r.theirs) };
    });
    const p = P.plan(v, 1.0 + (n - 1) * 0.6 + 1.0, { hold: 1.2 }), s = P.sched(p);
    tl.fromTo(oc, { opacity: 0, xPercent: -8 }, { opacity: 1, xPercent: 0, duration: s.d(0.7), ease: E.land }, s.t(0.1));
    tl.fromTo(tc, { opacity: 0, xPercent: 8 }, { opacity: 1, xPercent: 0, duration: s.d(0.7), ease: E.land }, s.t(0.1));
    if (title) tl.fromTo(title, { opacity: 0, yPercent: -40 }, { opacity: 1, yPercent: 0, duration: s.d(0.5), ease: E.land }, s.t(0.1));
    cells.forEach((c, i) => {
      const t0 = 1.0 + i * 0.6;
      tl.fromTo(c.a.ic, { scale: 0 }, { scale: 1, duration: s.d(0.35), ease: E.overshoot }, s.t(t0));
      tl.fromTo(c.a.ic.querySelectorAll(".mp-ssc-d"), { strokeDashoffset: 1 }, { strokeDashoffset: 0, duration: s.d(0.3), ease: E.land, immediateRender: false }, s.t(t0 + 0.12));
      tl.fromTo(c.a.t, { opacity: 0, xPercent: -6 }, { opacity: 1, xPercent: 0, duration: s.d(0.4), ease: E.land }, s.t(t0 + 0.05));
      tl.fromTo(c.b.ic, { scale: 0 }, { scale: 1, duration: s.d(0.3), ease: E.overshoot }, s.t(t0 + 0.22));
      tl.fromTo(c.b.ic.querySelectorAll(".mp-ssc-d"), { strokeDashoffset: 1 }, { strokeDashoffset: 0, duration: s.d(0.2), ease: E.land, stagger: s.d(0.12), immediateRender: false }, s.t(t0 + 0.36));
      tl.fromTo(c.b.t, { opacity: 0, xPercent: -6 }, { opacity: 0.7, xPercent: 0, duration: s.d(0.4), ease: E.land }, s.t(t0 + 0.25));
    });
    P.exitFade(tl, p, wrap);
    return p.result;
  });
})(window.MosioPrims);
