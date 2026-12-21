(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  const pad = (n) => (n < 10 ? "0" : "") + n;
  // root = an empty box (.mp-com). A camera viewfinder overlay: four corner brackets draw in, a REC dot blinks every half second
  // (whole steps on the timeline), a timecode runs on the frame clock from `timecode` (HH:MM:SS:FF), a mode label and a readout sit
  // in the corners, and an autofocus box hunts across the frame and locks on (focus_x, focus_y) as percentages of the box.
  P.define("hud-viewfinder", Object.assign({}, C, { timecode: "00:00:00:00", mode_label: "4K 30", readout: "ISO 400   1/60   f/2.8", af_label: "AF", focus_x: 62, focus_y: 44 }), (tl, target, v) => {
    const id = "hud-viewfinder";
    P.str(id, "mode_label", v.mode_label, 12); P.str(id, "readout", v.readout, 32); P.str(id, "af_label", v.af_label, 6);
    P.int(id, "focus_x", v.focus_x, 5, 95); P.int(id, "focus_y", v.focus_y, 5, 95);
    const m = /^(\d{1,2}):([0-5]\d):([0-5]\d):(\d{2})$/.exec(v.timecode);
    if (!m) throw new Error("E_PRIM_VAR " + id + ": timecode must be HH:MM:SS:FF, got " + JSON.stringify(v.timecode));
    const fps = P.fps(), start = ((+m[1] * 60 + +m[2]) * 60 + +m[3]) * fps + Math.min(+m[4], fps - 1);
    const tcs = (f) => { const s = Math.floor(f / fps); return pad(Math.floor(s / 3600) % 100) + ":" + pad(Math.floor(s / 60) % 60) + ":" + pad(s % 60) + ":" + pad(f % fps); };
    const root = P.one(target, id), wrap = P.tagId(P.el("div", "mp-hud", root), root, "hud");
    const corners = ["tl", "tr", "bl", "br"].map((c) => P.el("i", "mp-hud-c is-" + c, wrap));
    const rec = P.el("div", "mp-hud-rec", wrap), dot = P.el("i", "", rec); P.el("span", "", rec, "REC");
    const tc = P.tagId(P.el("div", "mp-hud-tc", wrap, tcs(start)), root, "timecode"), tr = P.el("div", "mp-hud-tr", wrap, v.mode_label);
    const bl = v.readout ? P.el("div", "mp-hud-bl", wrap, v.readout) : null, scale = P.el("div", "mp-hud-exp", wrap);
    for (let k = 0; k <= 6; k++) P.el("i", k % 3 === 0 ? "is-long" : "", scale);
    const mark = P.el("b", "mp-hud-mark", scale);
    const focus = P.tagId(P.el("div", "mp-hud-focus", wrap), root, "focus"), lock = P.el("div", "mp-hud-lock", focus);
    for (const c of ["tl", "tr", "bl", "br"]) { P.el("i", "mp-hud-fc is-" + c, focus); P.el("i", "mp-hud-fc is-" + c, lock); }
    const tag = v.af_label ? P.el("span", "mp-hud-tag", focus, v.af_label) : null;
    const p = P.plan(v, 3.2, { hold: 1.5 }), s = P.sched(p), dur = p.end - p.at, clock = { t: 0 };
    tl.fromTo(corners, { scale: 0 }, { scale: 1, duration: s.d(0.55), ease: E.land, stagger: s.d(0.06) }, s.t(0.1));
    tl.fromTo([rec, tc, tr, bl, scale].filter(Boolean), { opacity: 0 }, { opacity: 1, duration: s.d(0.4), ease: E.land }, s.t(0.35));
    for (let b = 0; b < Math.floor(dur / 0.5); b++) tl.set(dot, { opacity: b % 2 ? 0.12 : 1 }, q(p.at + 0.4 + b * 0.5));
    tl.fromTo(clock, { t: 0 }, { t: dur, duration: dur, ease: (x) => x, immediateRender: false, onUpdate: () => { tc.textContent = tcs(start + Math.floor(clock.t * fps)); } }, p.at);
    tl.fromTo(mark, { xPercent: -300 }, { xPercent: 300, duration: s.d(1.2), ease: E.move }, s.t(1.0));
    tl.to(mark, { xPercent: 0, duration: s.d(0.6), ease: E.land, immediateRender: false }, s.t(2.4));
    gsap.set(focus, { left: "50%", top: "50%", scale: 1.9, opacity: 0 }); gsap.set(lock, { opacity: 0 });
    tl.to(focus, { opacity: 0.85, duration: s.d(0.25), immediateRender: false }, s.t(0.9));
    tl.to(focus, { left: "38%", top: "56%", duration: s.d(0.5), ease: E.move, immediateRender: false }, s.t(1.0));
    tl.to(focus, { left: "70%", top: "36%", scale: 2.2, duration: s.d(0.5), ease: E.move, immediateRender: false }, s.t(1.6));
    tl.to(focus, { left: v.focus_x + "%", top: v.focus_y + "%", scale: 1, duration: s.d(0.45), ease: E.overshoot, immediateRender: false }, s.t(2.25));
    tl.to(focus, { opacity: 1, duration: s.d(0.12), immediateRender: false }, s.t(2.7)); tl.to(lock, { opacity: 1, duration: s.d(0.12), immediateRender: false }, s.t(2.7));
    if (tag) tl.fromTo(tag, { opacity: 0, yPercent: -30 }, { opacity: 1, yPercent: 0, duration: s.d(0.25), ease: E.land }, s.t(2.75));
    P.exitFade(tl, p, wrap);
    return p.result;
  });
  function q(t) { return P.q(t); }
})(window.MosioPrims);
