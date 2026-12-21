(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS;
  // The element's text is the FINAL value in the HTML; the primitive draws the count from `from` to it.
  P.define("count-up", Object.assign({}, C, { from: 0, to: null, decimals: null, separator: "" }), (tl, target, v) => {
    const el = P.one(target, "count-up");
    const txt = el.textContent.trim();
    const to = v.to != null ? v.to : parseFloat(txt.replace(/[^0-9.\-]/g, ""));
    if (!isFinite(to)) throw new Error("E_PRIM_VAR count-up: no number to count to (set 'to' or write the final number in the element)");
    const dec = v.decimals != null ? v.decimals : ((txt.split(".")[1] || "").replace(/\D/g, "").length);
    const p = P.plan(v, 1.4, { noExit: true });
    P.countTween(tl, el, Object.assign({}, v, { to, decimals: dec }), p, p.at);
    return p.result;
  });
})(window.MosioPrims);
