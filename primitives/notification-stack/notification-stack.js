(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  // root = .mp-notifs. Either write the cards in the HTML (.mp-notif elements with [data-mp=title], optional body, app, time
  // and icon) or pass `items` ({ title, body, app, time, icon }) and the primitive builds them. Card i slides in from above at
  // `interval` x i; the cards before it drop back behind it: each one step further back is smaller, 14% of a card lower and
  // dimmer, and past `maxVisible` a card is gone. With `clear` the stack slides back out upward at the end, newest first.
  const ITEM_KEYS = ["title", "body", "app", "time", "icon"];
  const text = (cls, mp, s) => { const e = document.createElement("div"); e.className = cls; e.setAttribute("data-mp", mp); e.textContent = s; return e; };
  const DEPTH = { scale: 0.06, drop: 14, dim: 0.22 };
  P.define("notification-stack", Object.assign({}, C, { items: null, interval: 0.9, maxVisible: 3, clear: false }), (tl, target, v) => {
    const id = "notification-stack";
    P.num(id, "interval", v.interval, 0.5, 6); P.num(id, "maxVisible", v.maxVisible, 1, 6);
    if (!Number.isInteger(v.maxVisible)) throw new Error("E_PRIM_VAR notification-stack: maxVisible must be a whole number from 1 to 6");
    if (typeof v.clear !== "boolean") throw new Error("E_PRIM_VAR notification-stack: clear must be true or false");
    const root = P.one(target, id);
    if (v.items != null) {
      if (!Array.isArray(v.items) || v.items.length < 1 || v.items.length > 12) throw new Error("E_PRIM_VAR notification-stack: items must be a list of 1 to 12 notifications");
      v.items.forEach((it, i) => {
        if (!it || typeof it !== "object" || Array.isArray(it)) throw new Error("E_PRIM_VAR notification-stack: items[" + i + "] must be an object { title, body?, app?, time?, icon? }");
        for (const k of Object.keys(it)) if (ITEM_KEYS.indexOf(k) < 0) throw new Error("E_PRIM_VAR notification-stack: items[" + i + "] has unknown key '" + k + "' (known: " + ITEM_KEYS.join(", ") + ")");
        if (typeof it.title !== "string" || !it.title.trim()) throw new Error("E_PRIM_VAR notification-stack: items[" + i + "].title must be non-empty text");
        for (const k of ITEM_KEYS.slice(1)) if (it[k] != null && typeof it[k] !== "string") throw new Error("E_PRIM_VAR notification-stack: items[" + i + "]." + k + " must be text");
        if (it.icon != null && Array.from(it.icon).length > 2) throw new Error("E_PRIM_VAR notification-stack: items[" + i + "].icon is one or two characters (a letter or a symbol)");
      });
      v.items.forEach((it, i) => {
        const card = P.tagId(document.createElement("div"), root, "n" + (i + 1));
        card.className = "mp-notif";
        const ic = it.icon || (it.app ? Array.from(it.app)[0].toUpperCase() : "");
        if (ic) card.appendChild(text("mp-notif-icon", "icon", ic));
        const col = document.createElement("div"); col.className = "mp-notif-col";
        const head = document.createElement("div"); head.className = "mp-notif-head";
        if (it.app) head.appendChild(text("mp-notif-app", "app", it.app));
        if (it.time) head.appendChild(text("mp-notif-time", "time", it.time));
        if (head.children.length) col.appendChild(head);
        col.appendChild(text("mp-notif-title", "title", it.title));
        if (it.body) col.appendChild(text("mp-notif-body", "body", it.body));
        card.appendChild(col); root.appendChild(card);
      });
    }
    const cards = Array.from(root.querySelectorAll(".mp-notif"));
    if (!cards.length) throw new Error("E_PRIM_PART notification-stack: no .mp-notif elements in the root and no items");
    cards.forEach((c) => P.part(c, "title", true));
    const n = cards.length, mv = v.maxVisible;
    const clearOn = v.clear;
    const p = P.plan(Object.assign({}, v, { exit: v.exit || clearOn }), 0.5, { n, stagger: v.interval, hold: P.readTime(P.countWords(cards.map((c) => P.part(c, "title")))) });
    const k = p.k, f = (x) => Math.max(P.frames(1), P.q(x * k));
    // state of a card `d` steps behind the newest
    const at = (d) => ({ scale: 1 - DEPTH.scale * d, yPercent: DEPTH.drop * d, opacity: d >= mv ? 0 : 1 - DEPTH.dim * d });
    const OUT = { scale: 1, yPercent: -170, opacity: 0 };
    const arrive = (i) => P.q(p.at + i * p.stag);
    cards.forEach((c, i) => {
      c.style.zIndex = String(i + 1);
      // the card is solid within a few frames of appearing, so the ones behind it never show through
      tl.fromTo(c, { transformOrigin: "50% 0%", scale: 1, yPercent: OUT.yPercent }, { scale: 1, yPercent: 0, duration: f(0.5), ease: E.land }, arrive(i));
      tl.fromTo(c, { opacity: 0 }, { opacity: 1, duration: f(0.12), ease: E.land }, arrive(i));
      for (let j = i + 1; j < n; j++) tl.fromTo(c, at(j - i - 1), Object.assign({}, at(j - i), { duration: f(0.45), ease: E.land, immediateRender: false }), arrive(j));
    });
    if (clearOn) {
      const dur = Math.max(P.frames(2), P.q(p.exitDur * 0.6)), gap = n > 1 ? Math.max(0, P.q((p.exitDur - dur) / (n - 1))) : 0;
      for (let i = n - 1; i >= 0; i--) {
        const d = n - 1 - i;
        tl.fromTo(cards[i], at(d), Object.assign({}, OUT, { duration: dur, ease: E.launch, immediateRender: false }), P.q(p.exitAt + d * gap));
      }
    } else if (p.exitOn) tl.fromTo(root, { opacity: 1 }, { opacity: 0, duration: p.exitDur, ease: E.launch, immediateRender: false }, p.exitAt);
    return p.result;
  });
})(window.MosioPrims);
