(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  const TONE = { accent: "var(--accent)", main: "var(--main)" };
  // root = .mp-ring holding [data-mp=value] (the final number, written in the HTML; static text such as "%" goes in a
  // sibling span) and optional [data-mp=label]. The primitive adds an SVG ring: a track and an arc that fills to
  // value / max while the number counts up with it. `sweep` < 360 makes an open gauge with its gap at the bottom;
  // a full ring starts at 12 o'clock. Same number formatting as count-up (decimals from the text, locale-free separator).
  P.define("ring-progress", Object.assign({}, C, { value: null, max: 100, from: 0, decimals: null, separator: "", sweep: 360, thickness: 0.09, tone: "accent" }), (tl, target, v) => {
    const id = "ring-progress";
    P.oneOf(id, "tone", v.tone, Object.keys(TONE));
    if (typeof v.max !== "number" || !isFinite(v.max) || v.max <= 0) throw new Error("E_PRIM_VAR ring-progress: max must be a positive number");
    P.num(id, "sweep", v.sweep, 90, 360); P.num(id, "thickness", v.thickness, 0.02, 0.3);
    const root = P.one(target, id), val = P.part(root, "value", true), label = P.part(root, "label");
    const txt = val.textContent.trim();
    const value = v.value != null ? v.value : parseFloat(txt.replace(/[^0-9.\-]/g, ""));
    if (!isFinite(value)) throw new Error("E_PRIM_VAR ring-progress: no value (set 'value' or write the final number in [data-mp=value])");
    P.num(id, "value", value, 0, v.max); P.num(id, "from", v.from, 0, value);
    const dec = v.decimals != null ? P.num(id, "decimals", v.decimals, 0, 6) : (txt.split(".")[1] || "").replace(/\D/g, "").length;
    const p = P.plan(v, 1.6, { hold: P.readTime(P.countWords([label].filter(Boolean))) });
    const k = p.k, f = (x) => Math.max(P.frames(1), P.q(x * k));
    const sw = v.thickness * 100, r = 50 - sw / 2, turn = v.sweep / 360, start = v.sweep >= 360 ? -90 : 90 + (360 - v.sweep) / 2;
    const svg = P.tagId(P.svg("svg", { class: "mp-ring-svg", "data-mp": "ring", viewBox: "0 0 100 100" }), root, "ring");
    root.insertBefore(svg, root.firstChild);
    svg.style.setProperty("--mp-tone", TONE[v.tone]);
    const circle = (cls) => P.svg("circle", { class: cls, cx: "50", cy: "50", r: String(r), pathLength: "1", "stroke-width": String(sw), transform: "rotate(" + start + " 50 50)" }, svg);
    const track = circle("mp-ring-track"), arc = circle("mp-ring-arc");
    track.setAttribute("stroke-dasharray", turn + " 2");
    const state = { x: v.from };
    const draw = () => {
      const len = (state.x / v.max) * turn;
      arc.setAttribute("stroke-dasharray", len + " 2");
      arc.style.opacity = len > 1e-4 ? 1 : 0;   // a zero-length dash would still paint its round cap
      val.textContent = P.fmtNumber(state.x, dec, v.separator);
    };
    draw();
    tl.fromTo(root, { opacity: 0, scale: 0.92 }, { opacity: 1, scale: 1, duration: f(0.4), ease: E.land }, p.at);
    tl.fromTo(state, { x: v.from }, { x: value, duration: f(1.3), ease: E.land, immediateRender: false, onUpdate: draw }, P.q(p.at + 0.15 * k));
    if (label) tl.fromTo(label, { opacity: 0, yPercent: 40 }, { opacity: 1, yPercent: 0, duration: f(0.4), ease: E.land }, P.q(p.at + 1.0 * k));
    if (p.exitOn) tl.fromTo(root, { opacity: 1 }, { opacity: 0, duration: p.exitDur, ease: E.launch, immediateRender: false }, p.exitAt);
    return p.result;
  });
})(window.MosioPrims);
