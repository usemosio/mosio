(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  const AXIS = { left: ["xPercent", -1], right: ["xPercent", 1], top: ["yPercent", -1], bottom: ["yPercent", 1] };
  P.define("slide", Object.assign({}, C, { from: "left", distance_pct: 60, stagger: 0.09 }), (tl, target, v) => {
    const a = AXIS[v.from];
    if (!a) throw new Error("E_PRIM_VAR slide: from must be left, right, top or bottom");
    const els = P.all(target);
    const p = P.plan(v, 0.6, { n: els.length, stagger: v.stagger });
    const off = a[1] * v.distance_pct;
    tl.fromTo(els, { opacity: 0, [a[0]]: off }, { opacity: 1, [a[0]]: 0, duration: p.dur, ease: E.land, stagger: p.stag }, p.at);
    if (p.exitOn) tl.fromTo(els, { opacity: 1, [a[0]]: 0 }, { opacity: 0, [a[0]]: off, duration: p.exitDur, ease: E.launch, immediateRender: false }, p.exitAt);
    return p.result;
  });
})(window.MosioPrims);
