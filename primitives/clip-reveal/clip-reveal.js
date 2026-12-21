(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  // inset(top right bottom left): the clipped side is the one the reveal starts from
  const INSET = { left: "inset(0% 100% 0% 0%)", right: "inset(0% 0% 0% 100%)", top: "inset(0% 0% 100% 0%)", bottom: "inset(100% 0% 0% 0%)" };
  const OPEN = "inset(0% 0% 0% 0%)";
  P.define("clip-reveal", Object.assign({}, C, { from: "left", stagger: 0.09 }), (tl, target, v) => {
    if (!INSET[v.from]) throw new Error("E_PRIM_VAR clip-reveal: from must be left, right, top or bottom");
    const els = P.all(target);
    const p = P.plan(v, 0.8, { n: els.length, stagger: v.stagger });
    tl.fromTo(els, { clipPath: INSET[v.from] }, { clipPath: OPEN, duration: p.dur, ease: E.land, stagger: p.stag }, p.at);
    if (p.exitOn) tl.fromTo(els, { clipPath: OPEN }, { clipPath: INSET[v.from], duration: p.exitDur, ease: E.launch, immediateRender: false }, p.exitAt);
    return p.result;
  });
})(window.MosioPrims);
