(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  // root holds [data-mp=headline], [data-mp=button] (required) and an optional [data-mp=sub] (url, handle).
  // Headline words rise, the button pops, the sub line fades in. Default hold after landing is >= 1.5 s.
  P.define("cta-lockup", Object.assign({}, C, { hold_min_s: 1.5 }), (tl, target, v) => {
    const root = P.one(target, "cta-lockup");
    const head = P.part(root, "headline", true), btn = P.part(root, "button", true), sub = P.part(root, "sub");
    const words = P.split(head, "words");
    for (const m of head.querySelectorAll(".mp-m")) m.style.overflow = "visible";
    const st = P.RULES.wordStaggerS, headT = 0.5 + st * (words.length - 1);
    const natural = headT + 0.15 + 0.5 + (sub ? 0.3 : 0);
    const p = P.plan(v, natural, { hold: Math.max(v.hold_min_s, P.readTime(P.countWords([head]))) });
    const s = p.k, f = (x) => Math.max(P.frames(1), P.q(x * s));
    tl.fromTo(words, { opacity: 0, yPercent: 50 }, { opacity: 1, yPercent: 0, duration: f(0.5), ease: E.land, stagger: st * s }, p.at);
    const tb = P.q(p.at + (headT + 0.15) * s);
    tl.fromTo(btn, { opacity: 0, scale: 0.8 }, { opacity: 1, scale: 1, duration: f(0.5), ease: E.overshoot }, tb);
    if (sub) tl.fromTo(sub, { opacity: 0 }, { opacity: 1, duration: f(0.4), ease: E.land }, P.q(tb + 0.3 * s));
    if (p.exitOn) tl.fromTo(root, { opacity: 1 }, { opacity: 0, duration: p.exitDur, ease: E.launch, immediateRender: false }, p.exitAt);
    return p.result;
  });
})(window.MosioPrims);
