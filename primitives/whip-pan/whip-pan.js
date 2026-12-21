(function (P) {
  "use strict";
  const T = { at: 0, duration: null, motion: null };
  const E = P.EASE;
  let count = 0;
  const NS = "http://www.w3.org/2000/svg";
  // `dir` is where the content travels: left = the outgoing layer leaves to the left and the next one arrives from the right.
  const DIR = { left: ["xPercent", -1], right: ["xPercent", 1], up: ["yPercent", -1], down: ["yPercent", 1] };
  // Both layers slide together (one ease, joined edges) while a blur along the direction of travel builds to a peak in the
  // middle and clears as the next layer lands. The blur is an SVG filter, so it smears along one axis only.
  P.define("whip-pan", Object.assign({}, T, { from: null, to: null, mode: "between", dir: "left", blur_px: 40 }), (tl, target, v) => {
    P.oneOf("whip-pan", "dir", v.dir, Object.keys(DIR));
    const [A, B] = P.layers(v, "whip-pan");
    const p = P.plan(v, 0.6, { noExit: true, hold: 0 });
    const [prop, sg] = DIR[v.dir], horiz = prop === "xPercent";
    const live = [A, B].filter(Boolean);
    const id = "mp-whip-" + (++count);
    const svg = document.createElementNS(NS, "svg");
    svg.setAttribute("width", "0"); svg.setAttribute("height", "0"); svg.setAttribute("aria-hidden", "true");
    svg.style.position = "absolute";
    const flt = document.createElementNS(NS, "filter");
    flt.setAttribute("id", id); flt.setAttribute("x", "-25%"); flt.setAttribute("y", "-25%"); flt.setAttribute("width", "150%"); flt.setAttribute("height", "150%");
    flt.setAttribute("color-interpolation-filters", "sRGB");
    const blur = document.createElementNS(NS, "feGaussianBlur");
    const dev = (x) => (horiz ? x + " 0" : "0 " + x);
    blur.setAttribute("stdDeviation", dev(0.01));
    flt.appendChild(blur); svg.appendChild(flt); document.body.appendChild(svg);
    if (A) A.style.zIndex = 2;
    if (B) B.style.zIndex = 1;
    if (A) tl.fromTo(A, { [prop]: 0 }, { [prop]: sg * 100, duration: p.dur, ease: E.move }, p.at);
    if (B) tl.fromTo(B, { [prop]: -sg * 100 }, { [prop]: 0, duration: p.dur, ease: E.move }, p.at);
    const half = Math.max(P.frames(1), P.q(p.dur / 2)), rest = Math.max(P.frames(1), P.q(p.dur - half));
    P.setAt(tl, live, { filter: "url(#" + id + ")" }, p.at);
    tl.fromTo(blur, { attr: { stdDeviation: dev(0.01) } }, { attr: { stdDeviation: dev(v.blur_px) }, duration: half, ease: E.launch }, p.at);
    tl.fromTo(blur, { attr: { stdDeviation: dev(v.blur_px) } }, { attr: { stdDeviation: dev(0.01) }, duration: rest, ease: E.land, immediateRender: false }, P.q(p.at + half));
    P.setAt(tl, live, { filter: "none" }, P.q(p.at + half + rest));
    return Object.assign({}, p.result, { end: P.q(p.at + half + rest), entrance_end: P.q(p.at + half + rest) });
  });
})(window.MosioPrims);
