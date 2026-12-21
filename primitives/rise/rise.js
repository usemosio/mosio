(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  P.define("rise", Object.assign({}, C, { distance_pct: 40, stagger: 0.09 }), (tl, target, v) => {
    const els = P.all(target);
    const p = P.plan(v, 0.6, { n: els.length, stagger: v.stagger });
    tl.fromTo(els, { opacity: 0, yPercent: v.distance_pct }, { opacity: 1, yPercent: 0, duration: p.dur, ease: E.land, stagger: p.stag }, p.at);
    if (p.exitOn) tl.fromTo(els, { opacity: 1, yPercent: 0 }, { opacity: 0, yPercent: -v.distance_pct / 2, duration: p.exitDur, ease: E.launch, immediateRender: false }, p.exitAt);
    return p.result;
  });
})(window.MosioPrims);
