(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  P.define("pop", Object.assign({}, C, { from_scale: 0.7, stagger: 0.09 }), (tl, target, v) => {
    const els = P.all(target);
    const p = P.plan(v, 0.5, { n: els.length, stagger: v.stagger });
    // the one entrance with overshoot: it settles, so it never moves after it lands
    tl.fromTo(els, { opacity: 0, scale: v.from_scale }, { opacity: 1, scale: 1, duration: p.dur, ease: E.overshoot, stagger: p.stag }, p.at);
    if (p.exitOn) tl.fromTo(els, { opacity: 1, scale: 1 }, { opacity: 0, scale: 0.9, duration: p.exitDur, ease: E.launch, immediateRender: false }, p.exitAt);
    return p.result;
  });
})(window.MosioPrims);
