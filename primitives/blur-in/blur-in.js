(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  P.define("blur-in", Object.assign({}, C, { blur_px: 16, stagger: 0.09 }), (tl, target, v) => {
    const els = P.all(target);
    const p = P.plan(v, 0.7, { n: els.length, stagger: v.stagger });
    const b = (x) => "blur(" + x + "px)";
    tl.fromTo(els, { opacity: 0, filter: b(v.blur_px) }, { opacity: 1, filter: b(0), duration: p.dur, ease: E.land, stagger: p.stag }, p.at);
    if (p.exitOn) tl.fromTo(els, { opacity: 1, filter: b(0) }, { opacity: 0, filter: b(v.blur_px), duration: p.exitDur, ease: E.launch, immediateRender: false }, p.exitAt);
    return p.result;
  });
})(window.MosioPrims);
