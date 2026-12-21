(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  // root holds [data-mp=figure] (required; contains [data-mp=value] with the final number and optional static
  // prefix/[data-mp=unit]), optional [data-mp=label] and [data-mp=rule]. The number counts, then the label rises.
  P.define("stat-counter", Object.assign({}, C, { from: 0, to: null, decimals: null, separator: "" }), (tl, target, v) => {
    const root = P.one(target, "stat-counter");
    const fig = P.part(root, "figure", true), val = P.part(fig, "value", true), label = P.part(root, "label"), rule = P.part(root, "rule");
    const txt = val.textContent.trim();
    const to = v.to != null ? v.to : parseFloat(txt.replace(/[^0-9.\-]/g, ""));
    if (!isFinite(to)) throw new Error("E_PRIM_VAR stat-counter: no number to count to");
    const dec = v.decimals != null ? v.decimals : ((txt.split(".")[1] || "").replace(/\D/g, "").length);
    const p = P.plan(v, 1.6, { hold: P.readTime(P.countWords([label].filter(Boolean))) });
    const k = p.k, f = (x) => Math.max(P.frames(1), P.q(x * k));
    tl.fromTo(fig, { opacity: 0, yPercent: 20 }, { opacity: 1, yPercent: 0, duration: f(0.4), ease: E.land }, p.at);
    const cp = Object.assign({}, p, { dur: f(1.2) });
    P.countTween(tl, val, Object.assign({}, v, { to, decimals: dec }), cp, p.at);
    if (rule) tl.fromTo(rule, { scaleX: 0.05 }, { scaleX: 1, duration: f(0.6), ease: E.land }, P.q(p.at + 0.2 * k));
    if (label) tl.fromTo(label, { opacity: 0, yPercent: 40 }, { opacity: 1, yPercent: 0, duration: f(0.5), ease: E.land }, P.q(p.at + 1.1 * k));
    if (p.exitOn) tl.fromTo(root, { opacity: 1 }, { opacity: 0, duration: p.exitDur, ease: E.launch, immediateRender: false }, p.exitAt);
    return p.result;
  });
})(window.MosioPrims);
