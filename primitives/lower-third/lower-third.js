(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  // root holds [data-mp=bar], [data-mp=name], optional [data-mp=role]. The bar grows, then name and role slide in.
  P.define("lower-third", Object.assign({}, C, { stagger: 0.1 }), (tl, target, v) => {
    const root = P.one(target, "lower-third");
    const bar = P.part(root, "bar"), name = P.part(root, "name", true), role = P.part(root, "role");
    const texts = [name, role].filter(Boolean);
    const p = P.plan(v, 0.6, { n: texts.length, stagger: v.stagger, hold: P.readTime(P.countWords(texts)) + 1 });
    const d = Math.max(P.frames(1), P.q(0.4 * p.k));
    if (bar) tl.fromTo(bar, { scaleY: 0.05 }, { scaleY: 1, duration: d, ease: E.land }, p.at);
    tl.fromTo(texts, { opacity: 0, xPercent: -12 }, { opacity: 1, xPercent: 0, duration: p.dur, ease: E.land, stagger: p.stag }, P.q(p.at + P.frames(3)));
    if (p.exitOn) tl.fromTo(root, { opacity: 1, xPercent: 0 }, { opacity: 0, xPercent: -6, duration: p.exitDur, ease: E.launch, immediateRender: false }, p.exitAt);
    return p.result;
  });
})(window.MosioPrims);
