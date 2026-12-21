(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  const STAR = "M12 2l2.9 6.6 7.1.6-5.4 4.7 1.6 7L12 17.3 5.8 20.9l1.6-7L2 9.2l7.1-.6z";
  // root = an empty box (.mp-com). A heading, a customer (avatar, name, note), and a chat bubble that shows three bouncing dots and then
  // types the `review` one letter per step (words stay whole at line breaks). An optional reply bubble, a star row with a score line and
  // a call-to-action pill follow. The typing speed is capped so the review always takes at most 3.2 s.
  P.define("chat-review-typed", Object.assign({}, C, {
    headline_lead: "Kata mereka tentang", subject: "Kue Rumahan Bunda", customer_name: "Bu Sari", customer_note: "pelanggan sejak 2023",
    review: "Kue lapisnya lembut banget, anak-anak sampai rebutan. Minggu depan pesan lagi ya!", reply: "Terima kasih, Bu Sari! Ditunggu pesanannya", score_text: "4,9 dari 1.200+ ulasan", cta: "Pesan: 0812-3456-7890",
  }), (tl, target, v) => {
    const id = "chat-review-typed";
    P.str(id, "headline_lead", v.headline_lead, 32); P.str(id, "subject", v.subject, 32); P.str(id, "customer_name", v.customer_name, 24); P.str(id, "customer_note", v.customer_note, 32);
    P.str(id, "review", v.review, 140); P.str(id, "reply", v.reply, 60); P.str(id, "score_text", v.score_text, 32); P.str(id, "cta", v.cta, 32);
    if (!v.review.trim()) throw new Error("E_PRIM_VAR " + id + ": review must not be empty");
    const root = P.one(target, id), wrap = P.tagId(P.el("div", "mp-crt", root), root, "chat");
    const head = P.el("div", "mp-crt-head", wrap); P.el("span", "", head, v.headline_lead); P.el("b", "", head, v.subject);
    const who = P.el("div", "mp-crt-who", wrap); P.el("i", "", who, Array.from(v.customer_name || "?")[0].toUpperCase());
    const wt = P.el("div", "", who); P.el("span", "mp-crt-name", wt, v.customer_name); if (v.customer_note) P.el("span", "mp-crt-note", wt, v.customer_note);
    const b1 = P.tagId(P.el("div", "mp-crt-b1", wrap), root, "review"), typing = P.el("div", "mp-crt-typing", b1), dots = [0, 1, 2].map(() => P.el("i", "", typing)), text = P.el("div", "mp-crt-text", b1);
    v.review.split(" ").forEach((w, wi) => { if (wi) text.appendChild(g_text(" ")); const nw = P.el("span", "mp-crt-nw", text); for (const ch of Array.from(w)) P.el("span", "mp-crt-ch", nw, ch); });
    function g_text(t) { return window.document.createTextNode(t); }
    const chars = Array.from(text.querySelectorAll(".mp-crt-ch")), b2 = v.reply ? P.el("div", "mp-crt-b2", wrap, v.reply) : null;
    const rating = v.score_text ? P.el("div", "mp-crt-rating", wrap) : null; let stars = [], score = null;
    if (rating) { const sr = P.el("div", "mp-crt-stars", rating); stars = [0, 1, 2, 3, 4].map(() => { const sv = P.svg("svg", { viewBox: "0 0 24 24" }, sr); P.svg("path", { d: STAR }, sv); return sv; }); score = P.el("span", "mp-crt-score", rating, v.score_text); }
    const cta = v.cta ? P.el("div", "mp-crt-cta", wrap, v.cta) : null;
    const per = Math.max(P.frames(1), Math.min(0.035, 3.2 / chars.length)), T0 = 2.55, T1 = T0 + chars.length * per, TS = T1 + (v.reply ? 1.5 : 0.7), TC = TS + (v.score_text ? 1.4 : 0);
    const p = P.plan(v, TC + (v.cta ? 1.2 : 0.4), { hold: 1.2 }), s = P.sched(p);
    gsap.set(chars, { opacity: 0 });
    tl.fromTo(head, { yPercent: 60, opacity: 0 }, { yPercent: 0, opacity: 1, duration: s.d(0.7), ease: E.land }, s.t(0.2));
    tl.fromTo(who, { xPercent: -30, opacity: 0 }, { xPercent: 0, opacity: 1, duration: s.d(0.5), ease: E.land }, s.t(0.8));
    tl.fromTo(b1, { scale: 0.6, opacity: 0, transformOrigin: "0% 0%" }, { scale: 1, opacity: 1, duration: s.d(0.45), ease: E.land }, s.t(1.1));
    tl.fromTo(dots, { yPercent: 0 }, { yPercent: -90, duration: s.d(0.2), yoyo: true, repeat: 5, ease: "sine.inOut", stagger: s.d(0.1), immediateRender: false }, s.t(1.3));
    tl.fromTo(typing, { opacity: 1 }, { opacity: 0, duration: s.d(0.15), immediateRender: false }, s.t(2.5));
    tl.fromTo(chars, { opacity: 0 }, { opacity: 1, duration: P.frames(1), ease: E.land, stagger: per * p.k, immediateRender: false }, s.t(T0));
    if (b2) tl.fromTo(b2, { xPercent: 30, opacity: 0 }, { xPercent: 0, opacity: 1, duration: s.d(0.5), ease: E.land }, s.t(T1 + 0.5));
    if (rating) {
      tl.fromTo(stars, { scale: 0.6, opacity: 0 }, { scale: 1, opacity: 1, duration: s.d(0.45), ease: E.land, stagger: s.d(0.14) }, s.t(TS));
      tl.fromTo(score, { yPercent: 40, opacity: 0 }, { yPercent: 0, opacity: 1, duration: s.d(0.5), ease: E.land }, s.t(TS + 0.9));
    }
    if (cta) {
      tl.fromTo(cta, { yPercent: 200, opacity: 0 }, { yPercent: 0, opacity: 1, duration: s.d(0.7), ease: E.land }, s.t(TC));
      tl.to(cta, { scale: 1.04, duration: s.d(0.5), yoyo: true, repeat: 1, ease: "sine.inOut", immediateRender: false }, s.t(TC + 0.9));
    }
    P.exitFade(tl, p, wrap);
    return p.result;
  });
})(window.MosioPrims);
