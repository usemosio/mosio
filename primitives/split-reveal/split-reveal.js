(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  // Words (or letters) slide up out of a mask. Letters stagger by one frame, words by `stagger` seconds.
  P.define("split-reveal", Object.assign({}, C, { by: "words", stagger: null }), (tl, target, v) => {
    if (v.by !== "words" && v.by !== "chars") throw new Error("E_PRIM_VAR split-reveal: by must be words or chars");
    const els = P.all(target);
    const pieces = els.flatMap((el) => P.split(el, v.by));
    const st = v.stagger != null ? v.stagger : (v.by === "chars" ? P.frames(P.RULES.letterStaggerFrames) : P.RULES.wordStaggerS);
    const p = P.plan(v, 0.7, { n: pieces.length, stagger: st, hold: P.readTime(P.countWords(els)) });
    tl.fromTo(pieces, { yPercent: 115 }, { yPercent: 0, duration: p.dur, ease: E.land, stagger: p.stag }, p.at);
    if (p.exitOn) tl.fromTo(els, { opacity: 1, yPercent: 0 }, { opacity: 0, yPercent: -20, duration: p.exitDur, ease: E.launch, immediateRender: false }, p.exitAt);
    return p.result;
  });
})(window.MosioPrims);
