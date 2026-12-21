(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  const SETS = { digits: "0123456789", letters: "ABCDEFGHIJKLMNOPQRSTUVWXYZ", alnum: "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ" };
  // root = .mp-reel holding [data-mp=value]: the final number or word, written in the HTML (or set `value`). Every character
  // that belongs to the `charset` becomes a reel: a vertical strip of the charset that scrolls past one line and lands on its
  // character. All reels start together and stop one after the other, `stagger` apart (the later the reel, the more turns it
  // makes, so they all spin at about the same speed). Each reel overshoots its stop by `settle` of a line and rocks back.
  // Characters outside the charset (a comma, a space, a %) stay still. No randomness: a reel starts at a fixed offset from
  // its landing position, so the same call always draws the same frames.
  P.define("slot-machine-roll", Object.assign({}, C, { value: null, charset: "digits", spins: 2, stagger: 0.15, settle: 0.15 }), (tl, target, v) => {
    const id = "slot-machine-roll";
    P.num(id, "spins", v.spins, 1, 6); P.num(id, "stagger", v.stagger, 0, 0.5); P.num(id, "settle", v.settle, 0, 0.5);
    if (!Number.isInteger(v.spins)) throw new Error("E_PRIM_VAR slot-machine-roll: spins must be a whole number from 1 to 6");
    const set = typeof v.charset === "string" ? (SETS[v.charset] || v.charset) : "";
    const chars = Array.from(set);
    if (chars.length < 2 || chars.length > 62 || new Set(chars.map((c) => c.toUpperCase())).size !== chars.length || chars.some((c) => /\s/.test(c))) throw new Error("E_PRIM_VAR slot-machine-roll: charset must be digits, letters, alnum or 2 to 62 different characters without spaces, got " + JSON.stringify(v.charset));
    const root = P.one(target, id), val = P.part(root, "value", true);
    const text = v.value != null ? v.value : val.textContent.trim();
    if (typeof text !== "string" || !text.length || Array.from(text).length > 16) throw new Error("E_PRIM_VAR slot-machine-roll: value must be 1 to 16 characters (set 'value' or write it in [data-mp=value])");
    const up = chars.map((c) => c.toUpperCase()), glyphs = Array.from(text);
    const reels = glyphs.map((g, i) => ({ g, i, at: up.indexOf(g.toUpperCase()) })).filter((r) => r.at >= 0);
    if (!reels.length) throw new Error("E_PRIM_VAR slot-machine-roll: nothing in " + JSON.stringify(text) + " belongs to the charset, so there is nothing to spin");
    const p = P.plan(v, 1.5, { n: reels.length, stagger: v.stagger, hold: 1.2 });
    const k = p.k, N = chars.length;
    // the first reel makes `spins` turns of the charset in `base`; reel r stops r x stagger later with proportionally more turns
    const base = Math.max(P.frames(2), p.dur);
    val.setAttribute("aria-label", text); val.textContent = "";
    val.classList.add("mp-reel-value");
    let r = 0;
    glyphs.forEach((g, i) => {
      const reel = reels.find((x) => x.i === i);
      if (!reel) { const s = document.createElement("span"); s.className = "mp-reel-still"; s.textContent = g; val.appendChild(s); return; }
      const lower = g !== g.toUpperCase();
      const cell = P.tagId(document.createElement("span"), root, "reel-" + r);
      cell.className = "mp-reel-cell";
      const size = document.createElement("span"); size.className = "mp-reel-size"; size.textContent = g; cell.appendChild(size);
      const dur = P.q(base + r * p.stag), turns = Math.max(1, Math.round(v.spins * dur / base)), copies = turns + 1;
      const start = (reel.at + 3 + 4 * r) % N, endIdx = turns * N + reel.at;
      const lines = [];
      for (let c = 0; c < copies; c++) for (let j = 0; j < N; j++) lines.push(lower ? chars[j].toLowerCase() : chars[j]);
      const strip = document.createElement("span"); strip.className = "mp-reel-strip"; strip.textContent = lines.join("\n");
      cell.appendChild(strip); val.appendChild(cell);
      const total = copies * N, pos = (idx) => -100 * idx / total;
      const over = v.settle > 0 ? v.settle : 0;
      const main = over ? Math.max(P.frames(1), P.q(dur * 0.8)) : dur, back = P.q(dur - main);
      tl.fromTo(strip, { yPercent: pos(start) }, { yPercent: pos(endIdx + over), duration: main, ease: E.land, immediateRender: true }, p.at);
      if (over && back > 0) tl.fromTo(strip, { yPercent: pos(endIdx + over) }, { yPercent: pos(endIdx), duration: back, ease: E.move, immediateRender: false }, P.q(p.at + main));
      else if (over) tl.set(strip, { yPercent: pos(endIdx), immediateRender: false }, P.q(p.at + main));
      r++;
    });
    tl.fromTo(root, { opacity: 0 }, { opacity: 1, duration: Math.max(P.frames(1), P.q(0.2 * k)), ease: E.land }, p.at);
    if (p.exitOn) tl.fromTo(root, { opacity: 1 }, { opacity: 0, duration: p.exitDur, ease: E.launch, immediateRender: false }, p.exitAt);
    return p.result;
  });
})(window.MosioPrims);
