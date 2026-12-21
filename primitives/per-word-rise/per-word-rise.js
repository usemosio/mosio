(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  // Each word fades up while it is spoken or read: good for sentences, where a mask reveal would look heavy.
  P.define("per-word-rise", Object.assign({}, C, { distance_pct: 50, stagger: null }), (tl, target, v) => {
    const els = P.all(target);
    const words = els.flatMap((el) => P.split(el, "words"));
    const st = v.stagger != null ? v.stagger : P.RULES.wordStaggerS;
    const p = P.plan(v, 0.5, { n: words.length, stagger: st, hold: P.readTime(words.length) });
    // the mask is only needed by split-reveal: let the words rise visibly outside it
    for (const m of els.flatMap((e) => Array.from(e.querySelectorAll(".mp-m")))) m.style.overflow = "visible";
    tl.fromTo(words, { opacity: 0, yPercent: v.distance_pct }, { opacity: 1, yPercent: 0, duration: p.dur, ease: E.land, stagger: p.stag }, p.at);
    if (p.exitOn) tl.fromTo(els, { opacity: 1 }, { opacity: 0, duration: p.exitDur, ease: E.launch, immediateRender: false }, p.exitAt);
    return p.result;
  });
})(window.MosioPrims);
