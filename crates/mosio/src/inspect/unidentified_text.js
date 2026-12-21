(() => {
  const skip = "script,style,template,noscript,title,head";
  const seen = new Set(), samples = [];
  const w = document.createTreeWalker(document.body || document.documentElement, NodeFilter.SHOW_TEXT);
  const sel = (e) => { const t = e.tagName.toLowerCase(), id = e.id ? "#" + e.id : "", c = typeof e.className === "string" && e.className.trim() ? "." + e.className.trim().split(/\s+/)[0] : ""; return t + id + c; };
  for (let n; (n = w.nextNode());) {
    const el = n.parentElement;
    if (!el || !n.nodeValue.trim() || el.closest(skip) || el.closest("[data-mosio-id]") || seen.has(el)) continue;
    let op = 1;
    for (let e = el; e && e.nodeType === 1; e = e.parentElement) { const cs = getComputedStyle(e); if (cs.display === "none" || cs.visibility === "hidden") { op = 0; break; } op *= +cs.opacity; }
    const r = el.getBoundingClientRect();
    if (op <= 0.01 || !(r.width > 0 && r.height > 0)) continue;
    seen.add(el);
    if (samples.length < 5) samples.push(sel(el) + ": " + n.nodeValue.trim().replace(/\s+/g, " ").slice(0, 40));
  }
  return { count: seen.size, samples };
})()