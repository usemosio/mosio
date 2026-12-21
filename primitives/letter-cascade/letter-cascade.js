(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  // Letters drop (or rise) into place one frame apart, each with a small tilt that straightens. `order` picks where the cascade starts.
  P.define("letter-cascade", Object.assign({}, C, { from: "bottom", distance_pct: 70, tilt_deg: 10, order: "start", stagger: null }), (tl, target, v) => {
    P.oneOf("letter-cascade", "from", v.from, ["bottom", "top"]);
    P.oneOf("letter-cascade", "order", v.order, ["start", "end", "center", "edges"]);
    const els = P.all(target);
    const chars = els.flatMap((el) => P.split(el, "chars"));
    const st = v.stagger != null ? v.stagger : P.frames(P.RULES.letterStaggerFrames);
    const p = P.plan(v, 0.55, { n: chars.length, stagger: st, hold: P.readTime(P.countWords(els)) });
    P.openMasks(els);
    const sign = v.from === "top" ? -1 : 1;
    tl.fromTo(chars, { opacity: 0, yPercent: sign * v.distance_pct, rotation: sign * v.tilt_deg }, { opacity: 1, yPercent: 0, rotation: 0, duration: p.dur, ease: E.land, stagger: { each: p.stag, from: v.order } }, p.at);
    if (p.exitOn) tl.fromTo(els, { opacity: 1 }, { opacity: 0, duration: p.exitDur, ease: E.launch, immediateRender: false }, p.exitAt);
    return p.result;
  });
})(window.MosioPrims);
