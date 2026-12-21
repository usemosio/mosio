(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  // root = an empty box (.mp-com). The primitive builds a title, an optional subtitle and 2 to 5 steps on a line (a row in a
  // wide box, a column in a tall one). A dot travels from the first step to step `current`, the line fills behind it and each
  // step it reaches is checked off; the last label then swells and a ring pulses. Positions are percentages of the box.
  P.define("order-tracker", Object.assign({}, C, {
    title: "Pesanan #A-1048", subtitle: "Kopi Senja · 2 item", steps: ["Diterima", "Dikemas", "Dikirim", "Sampai"], current: 3, step_s: 0.7,
  }), (tl, target, v) => {
    const id = "order-tracker";
    P.str(id, "title", v.title, 40); P.str(id, "subtitle", v.subtitle, 60); P.strings(id, "steps", v.steps, 2, 5, 24);
    const n = v.steps.length;
    P.int(id, "current", v.current, 1, n); P.num(id, "step_s", v.step_s, 0.3, 1.5);
    const root = P.one(target, id), col = root.offsetHeight > root.offsetWidth;
    const wrap = P.tagId(P.el("div", "mp-ot" + (col ? " is-col" : ""), root), root, "tracker");
    const head = P.el("div", "mp-ot-head", wrap), title = P.el("div", "mp-ot-title", head, v.title), sub = v.subtitle ? P.el("div", "mp-ot-sub", head, v.subtitle) : null;
    const line = P.el("div", "mp-ot-line", wrap), base = P.el("div", "mp-ot-base", line), fill = P.el("div", "mp-ot-fill", line);
    const stops = P.el("div", "mp-ot-steps", line), nodes = [], labs = [], ticks = [], discs = [];
    v.steps.forEach((text, i) => {
      const st = P.tagId(P.el("div", "mp-ot-step", stops), root, "step-" + (i + 1)), nd = P.el("div", "mp-ot-node", st);
      discs.push(P.el("i", "", nd));
      const sv = P.svg("svg", { viewBox: "0 0 64 64" }, nd), tk = P.svg("path", { d: "M19 33 L28 42 L45 23", pathLength: "1", class: "mp-ot-tick" }, sv);
      tk.style.strokeDasharray = "1"; tk.style.strokeDashoffset = "1";
      nodes.push(nd); ticks.push(tk); labs.push(P.el("div", "mp-ot-lab", st, text));
    });
    const dot = P.el("div", "mp-ot-dot", line), ring = P.el("div", "mp-ot-ring", line);
    const pos = (i) => ((i + 0.5) / n) * 100 + "%", prop = col ? "top" : "left", scaleProp = col ? "scaleY" : "scaleX", span = (n - 1) / n;
    const travel = (v.current - 1) * (v.step_s + 0.12);
    const p = P.plan(v, 1.0 + 0.35 + travel + 0.9, { hold: 1.0 }), s = P.sched(p);
    base.style[col ? "height" : "width"] = span * 100 + "%"; fill.style[col ? "height" : "width"] = span * 100 + "%";
    base.style[prop] = fill.style[prop] = 50 / n + "%";
    dot.style[prop] = ring.style[prop] = pos(0);
    fill.style.transformOrigin = col ? "50% 0%" : "0% 50%"; base.style.transformOrigin = fill.style.transformOrigin;
    gsap.set(fill, { [scaleProp]: 0 }); gsap.set(discs, { opacity: 0 }); gsap.set(ring, { opacity: 0 }); gsap.set(dot, { opacity: 0 });
    tl.fromTo([title, sub].filter(Boolean), { opacity: 0, yPercent: 40 }, { opacity: 1, yPercent: 0, duration: s.d(0.55), ease: E.land, stagger: s.d(0.08) }, s.t(0.1));
    tl.fromTo(base, { [scaleProp]: 0 }, { [scaleProp]: 1, duration: s.d(0.7), ease: E.land }, s.t(0.35));
    nodes.forEach((nd, i) => tl.fromTo([nd, labs[i]], { opacity: 0 }, { opacity: 1, duration: s.d(0.4), ease: E.land }, s.t(0.45 + i * 0.08)));
    const arrive = (i, t) => {
      tl.fromTo(discs[i], { opacity: 0, scale: 0.4 }, { opacity: 1, scale: 1, duration: s.d(0.3), ease: E.overshoot, immediateRender: false }, s.t(t));
      tl.fromTo(ticks[i], { strokeDashoffset: 1 }, { strokeDashoffset: 0, duration: s.d(0.28), ease: E.land, immediateRender: false }, s.t(t + 0.08));
      tl.fromTo(labs[i], { color: "var(--text-dim)" }, { color: "var(--text)", duration: s.d(0.3), ease: E.land, immediateRender: false }, s.t(t));
    };
    tl.fromTo(dot, { scale: 0, opacity: 0 }, { scale: 1, opacity: 1, duration: s.d(0.35), ease: E.overshoot, immediateRender: false }, s.t(0.8));
    arrive(0, 1.0);
    let tt = 1.35;
    for (let m = 1; m < v.current; m++) {
      tl.fromTo(dot, { [prop]: pos(m - 1) }, { [prop]: pos(m), duration: s.d(v.step_s), ease: E.move, immediateRender: false }, s.t(tt));
      tl.fromTo(fill, { [scaleProp]: (m - 1) / (n - 1) }, { [scaleProp]: m / (n - 1), duration: s.d(v.step_s), ease: E.move, immediateRender: false }, s.t(tt));
      arrive(m, tt + v.step_s - 0.05);
      tt += v.step_s + 0.12;
    }
    labs[v.current - 1].style.transformOrigin = col ? "0% 50%" : "50% 0%";
    tl.fromTo(labs[v.current - 1], { scale: 1 }, { scale: 1.2, duration: s.d(0.5), ease: E.overshoot, immediateRender: false }, s.t(tt - 0.1));
    tl.fromTo(ring, { scale: 0.5, opacity: 0.6 }, { scale: 1.6, opacity: 0, duration: s.d(0.7), ease: E.land, immediateRender: false }, s.t(tt - 0.05));
    P.exitFade(tl, p, wrap);
    return p.result;
  });
})(window.MosioPrims);
