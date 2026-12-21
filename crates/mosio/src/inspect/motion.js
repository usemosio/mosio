(() => {
  const W = innerWidth, H = innerHeight, out = [], ptr = [];
  const eff = (el) => { let o = 1, b = 0; for (let e = el; e && e.nodeType === 1; e = e.parentElement) { const cs = getComputedStyle(e); if (cs.display === "none" || cs.visibility === "hidden") return [0, b]; o *= +cs.opacity; const f = cs.filter; if (f && f !== "none") { if (f.includes("url(")) b = 1; const m = /blur\(([\d.]+)px\)/.exec(f); if (m && +m[1] >= 0.5) b = 1; } } return [o, b]; };
  const keys = window.__mosioMotionKeys || (window.__mosioMotionKeys = new Map());
  const parents = window.__mosioMotionParents || (window.__mosioMotionParents = new WeakMap());
  const parentKey = (el) => { const a = el.parentElement && el.parentElement.closest("[data-mosio-id]"); const d = el.parentElement;
    if (!d || d === document.body || d === document.documentElement) return "";
    if (a === d) return a.getAttribute("data-mosio-id");
    if (!keys.has(d)) keys.set(d, "~" + keys.size); return keys.get(d); };
  for (const el of document.querySelectorAll("[data-mosio-id]")) {
    const r = el.getBoundingClientRect(), [op, blur] = eff(el);
    const vis = r.width > 0 && r.height > 0 && r.right > 0 && r.bottom > 0 && r.left < W && r.top < H && op > 0.01;
    const own = Array.from(el.childNodes).some((n) => n.nodeType === 3 && n.textContent.trim());
    const legible = own && vis && op >= 0.9 && r.left >= -1 && r.top >= -1 && r.right <= W + 1 && r.bottom <= H + 1;
    const lw = el.offsetWidth, sc = lw > 0 ? r.width / lw : 1;
    let pk = parents.get(el); if (pk === undefined) { pk = parentKey(el); parents.set(el, pk); }
    const pointer = el.closest('[data-mp="cursor"],[data-mp="ripple"]') ? 1 : 0;
    out.push([el.getAttribute("data-mosio-id"), r.x + r.width / 2, r.y + r.height / 2, vis ? 1 : 0, legible ? el.textContent.trim().slice(0, 400) : null,
      r.width, r.height, sc, blur, own ? 1 : 0, pk, pointer]);
  }
  let i = 0;
  for (const el of document.querySelectorAll('[data-mp="cursor"]')) {
    const r = el.getBoundingClientRect(), [op] = eff(el), lw = el.offsetWidth, lh = el.offsetHeight;
    const sx = lw > 0 ? r.width / lw : 1, sy = lh > 0 ? r.height / lh : 1;
    const o = getComputedStyle(el).transformOrigin.split(" ").map(parseFloat);
    const key = el.getAttribute("data-mosio-id") || "cursor#" + i; i++;
    ptr.push([key, r.left + (o[0] || 0) * sx, r.top + (o[1] || 0) * sy, sx, op > 0.01 && r.width > 0 ? 1 : 0]);
  }
  return { e: out, p: ptr };
})()