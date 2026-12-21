(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  // root holds [data-mp=title] (required), optional [data-mp=eyebrow], [data-mp=subtitle], [data-mp=rule].
  // Order: rule draws, eyebrow rises, title words rise (stagger), subtitle follows once the title has landed.
  P.define("title-card", Object.assign({}, C, { gap_s: 0.25 }), (tl, target, v) => {
    const root = P.one(target, "title-card");
    const title = P.part(root, "title", true), eyebrow = P.part(root, "eyebrow"), sub = P.part(root, "subtitle"), rule = P.part(root, "rule");
    const words = P.split(title, "words");
    const st = P.RULES.wordStaggerS, d = 0.6;
    const lead = (eyebrow || rule ? 0.15 : 0), tail = sub ? v.gap_s + 0.2 : 0;
    const natural = lead + d + st * (words.length - 1) + tail;
    const p = P.plan(v, natural, { hold: P.readTime(P.countWords([title, sub].filter(Boolean))) });
    const s = p.k * 1;   // shrink factor when the slot is short
    for (const m of title.querySelectorAll(".mp-m")) m.style.overflow = "visible";
    if (rule) tl.fromTo(rule, { scaleX: 0.05 }, { scaleX: 1, duration: Math.max(P.frames(1), P.q(0.5 * s)), ease: E.land }, p.at);
    if (eyebrow) tl.fromTo(eyebrow, { opacity: 0, yPercent: 60 }, { opacity: 1, yPercent: 0, duration: Math.max(P.frames(1), P.q(0.5 * s)), ease: E.land }, p.at);
    const t0 = P.q(p.at + lead * s);
    tl.fromTo(words, { opacity: 0, yPercent: 50 }, { opacity: 1, yPercent: 0, duration: Math.max(P.frames(1), P.q(d * s)), ease: E.land, stagger: st * s }, t0);
    if (sub) tl.fromTo(sub, { opacity: 0, yPercent: 40 }, { opacity: 1, yPercent: 0, duration: Math.max(P.frames(1), P.q(0.5 * s)), ease: E.land }, P.q(t0 + (d + st * (words.length - 1) + v.gap_s) * s));
    if (p.exitOn) tl.fromTo(root, { opacity: 1 }, { opacity: 0, duration: p.exitDur, ease: E.launch, immediateRender: false }, p.exitAt);
    return p.result;
  });
})(window.MosioPrims);
