(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  // root = an empty box (.mp-com). Two headline words stamp in, a big percent (1 to 99) pops with a short shake and a suffix slides in, and two
  // crossed ribbons run their repeated text in opposite directions (the run moves by exactly two repeats, a whole number of units, so the
  // loop has no jump). The headline and ribbons then leave and a deadline label and stamp land.
  P.define("flash-sale-burst", Object.assign({}, C, { word_1: "Flash", word_2: "Sale!", percent: 50, percent_suffix: "OFF", ribbon_1: "SEMUA MENU DISKON", ribbon_2: "SAMPAI MINGGU", deadline_label: "Berakhir", deadline: "Minggu, 23.59 WIB" }), (tl, target, v) => {
    const id = "flash-sale-burst";
    P.str(id, "word_1", v.word_1, 12); P.str(id, "word_2", v.word_2, 12); P.int(id, "percent", v.percent, 1, 99); P.str(id, "percent_suffix", v.percent_suffix, 8);
    P.str(id, "ribbon_1", v.ribbon_1, 28); P.str(id, "ribbon_2", v.ribbon_2, 28); P.str(id, "deadline_label", v.deadline_label, 16); P.str(id, "deadline", v.deadline, 28);
    const root = P.one(target, id), wrap = P.tagId(P.el("div", "mp-fsb", root), root, "burst");
    const bands = [v.ribbon_1, v.ribbon_2].map((t, k) => {
      const b = P.el("div", "mp-fsb-band is-" + (k + 1), wrap), run = P.el("div", "mp-fsb-run", b);
      for (let i = 0; i < 16; i++) P.el("span", "", run, t + "  •  ");
      return { b, run };
    });
    const head = P.el("div", "mp-fsb-head", wrap), words = [v.word_1, v.word_2].map((w) => P.el("span", "", head, w));
    const pw = P.el("div", "mp-fsb-pw", wrap), pct = P.tagId(P.el("span", "mp-fsb-pct", pw, v.percent + "%"), root, "percent"), off = v.percent_suffix ? P.el("span", "mp-fsb-off", pw, v.percent_suffix) : null;
    const label = v.deadline_label ? P.el("div", "mp-fsb-label", wrap, v.deadline_label) : null, stamp = P.el("div", "mp-fsb-stamp", wrap, v.deadline);
    const p = P.plan(v, 5.6, { hold: 1.2 }), s = P.sched(p);
    tl.fromTo(words, { scale: 2.6, opacity: 0 }, { scale: 1, opacity: 1, duration: s.d(0.45), ease: E.land, stagger: s.d(0.22) }, s.t(0.15));
    tl.fromTo(pct, { scale: 0.2, opacity: 0 }, { scale: 1, opacity: 1, duration: s.d(0.7), ease: E.overshoot }, s.t(0.6));
    tl.fromTo(pct, { xPercent: 0 }, { xPercent: 2, duration: s.d(0.05), yoyo: true, repeat: 9, ease: "sine.inOut", immediateRender: false }, s.t(1.3));
    if (off) tl.fromTo(off, { xPercent: 300, opacity: 0 }, { xPercent: 0, opacity: 1, duration: s.d(0.5), ease: E.land }, s.t(1.4));
    tl.fromTo(bands[0].b, { xPercent: -100 }, { xPercent: 0, duration: s.d(0.6), ease: E.land }, s.t(1.8));
    tl.fromTo(bands[1].b, { xPercent: 100 }, { xPercent: 0, duration: s.d(0.6), ease: E.land }, s.t(2.0));
    tl.fromTo(bands[0].run, { xPercent: 0 }, { xPercent: -12.5, duration: s.d(2.6), ease: E.move, immediateRender: false }, s.t(1.8));
    tl.fromTo(bands[1].run, { xPercent: -12.5 }, { xPercent: 0, duration: s.d(2.6), ease: E.move, immediateRender: false }, s.t(2.0));
    tl.to([bands[0].b, bands[1].b, head], { yPercent: -200, opacity: 0, duration: s.d(0.4), ease: E.launch, immediateRender: false }, s.t(4.2));
    if (label) tl.fromTo(label, { yPercent: 80, opacity: 0 }, { yPercent: 0, opacity: 1, duration: s.d(0.5), ease: E.land }, s.t(4.5));
    tl.fromTo(stamp, { scale: 1.4, opacity: 0 }, { scale: 1, opacity: 1, duration: s.d(0.45), ease: E.land }, s.t(4.7));
    P.exitFade(tl, p, wrap);
    return p.result;
  });
})(window.MosioPrims);
