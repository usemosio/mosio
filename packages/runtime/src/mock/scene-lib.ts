/**
 * Deterministic mock scene library (plain JS source, evaluated in Node for "exact" SVG frames and embedded
 * verbatim in live srcdoc documents). `mosioMockScene(scene, frame, params) -> { bg, nodes }`.
 * Node: { id?, t: "rect"|"circle"|"text"|"path"|"line", a: attrs, text?, box?: [x,y,w,h], words? }.
 * Same function → same geometry in live and exact previews, so differences are attributable.
 * Visual reference: Wonder file "Penguin" (Mosio Studio Final Direct/Review).
 */
export const MOCK_SCENE_LIB = String.raw`
function mosioMockScene(scene, frame, P) {
  P = P || {};
  var W = P.width || 1080, H = P.height || 1920, f = frame;
  var clamp = function (x, a, b) { return Math.max(a, Math.min(b, x)); };
  var ease = function (x) { x = clamp(x, 0, 1); return 1 - Math.pow(1 - x, 3); };
  var nodes = [];
  var ink = "#f4f7fb", hl = "#2f6feb";
  function caption(id, words, hiIndex, y, size, start) {
    var shown = Math.floor(clamp((f - start) / 6, 0, words.length));
    var lineH = Math.round(size * 1.15), maxW = W - 2 * 96 - 160;
    var lines = [[]], lw = 0, cw = size * 0.56;
    words.forEach(function (w, i) { var ww = (w.length + 1) * cw; if (lw + ww > maxW && lines[lines.length - 1].length) { lines.push([]); lw = 0; } lines[lines.length - 1].push(i); lw += ww; });
    var bh = lines.length * lineH + 20, bw = maxW, bx = (W - bw) / 2 - 40, by = y - 10;
    var g = { id: id, t: "group", a: {}, box: [bx, by, bw, bh], children: [] };
    lines.forEach(function (ln, li) {
      var text = ln.map(function (i) { return words[i]; }).join(" ");
      var tx = W / 2 - 40, ty = y + li * lineH + size * 0.85;
      ln.forEach(function (i) {
        if (i === hiIndex && i < shown) {
          var pre = ln.slice(0, ln.indexOf(i)).map(function (k) { return words[k]; }).join(" ");
          var full = text.length * cw, x0 = tx - full / 2 + (pre ? (pre.length + 1) * cw : 0);
          g.children.push({ t: "rect", a: { x: x0 - 8, y: ty - size * 0.88, width: words[i].length * cw + 16, height: size * 1.12, rx: 6, fill: hl } });
        }
      });
      var vis = ln.filter(function (i) { return i < shown; }).map(function (i) { return words[i]; }).join(" ");
      var pad = text.length - vis.length;
      g.children.push({ t: "text", a: { x: tx - (pad * cw) / 2, y: ty, "font-size": size, "font-weight": 700, fill: ink, "text-anchor": "middle", "font-family": "Inter, Arial, sans-serif" }, text: vis });
    });
    nodes.push(g);
  }
  function hud(label, value) {
    nodes.push({ id: scene + "/hud-label", t: "text", a: { x: 66, y: 150, "font-size": 30, fill: ink, opacity: 0.8, "letter-spacing": 3.6, "font-family": "Inter, Arial, sans-serif" }, text: label.toUpperCase(), box: [66, 122, 420, 36] });
    nodes.push({ id: scene + "/hud-value", t: "text", a: { x: 60, y: 300, "font-size": 140, "font-weight": 700, fill: ink, "letter-spacing": -4, "font-family": "Inter, Arial, sans-serif" }, text: value, box: [60, 180, 470, 140] });
  }
  function compressor(cx, cy, s, spin) {
    var g = { id: scene + "/compressor", t: "group", a: {}, box: [cx - 260 * s, cy - 380 * s, 560 * s, 760 * s], children: [] };
    g.children.push({ t: "rect", a: { x: cx - 220 * s, y: cy - 260 * s, width: 400 * s, height: 520 * s, rx: 70 * s, fill: "#1d2f4a", stroke: "#7aa2d6", "stroke-width": 6 * s } });
    g.children.push({ t: "rect", a: { x: cx - 180 * s, y: cy - 200 * s, width: 320 * s, height: 300 * s, rx: 30 * s, fill: "#b8743a" } });
    for (var k = 0; k < 9; k++) g.children.push({ t: "rect", a: { x: cx - 170 * s + k * 34 * s, y: cy - 190 * s, width: 18 * s, height: 280 * s, fill: "#8a4f22" } });
    g.children.push({ t: "circle", a: { cx: cx - 20 * s, cy: cy + 170 * s, r: 70 * s, fill: "#2a3d5c", stroke: "#9cc0ff", "stroke-width": 5 * s } });
    var a = (spin * Math.PI) / 180;
    for (var b = 0; b < 3; b++) { var aa = a + (b * 2 * Math.PI) / 3; g.children.push({ t: "line", a: { x1: cx - 20 * s, y1: cy + 170 * s, x2: cx - 20 * s + Math.cos(aa) * 60 * s, y2: cy + 170 * s + Math.sin(aa) * 60 * s, stroke: "#cfe0ff", "stroke-width": 10 * s, "stroke-linecap": "round" } }); }
    g.children.push({ t: "rect", a: { x: cx + 200 * s, y: cy - 160 * s, width: 110 * s, height: 360 * s, rx: 50 * s, fill: "#22344f", stroke: "#7aa2d6", "stroke-width": 5 * s } });
    g.children.push({ t: "rect", a: { x: cx + 220 * s, y: cy - 20 * s, width: 70 * s, height: 200 * s, rx: 30 * s, fill: "#2f8bff", opacity: 0.55 } });
    g.children.push({ t: "rect", a: { x: cx - 60 * s, y: cy - 380 * s, width: 30 * s, height: 130 * s, fill: "#c98a52" } });
    g.children.push({ t: "rect", a: { x: cx + 40 * s, y: cy - 350 * s, width: 30 * s, height: 100 * s, fill: "#c98a52" } });
    nodes.push(g);
  }
  if (scene === "hook") {
    var p = ease(f / 30);
    hud("Setelan remote", "16°C");
    nodes.push({ id: "hook/snowflake", t: "circle", a: { cx: W / 2, cy: 900 - 40 * p, r: 120 + 30 * Math.sin(f / 8), fill: "none", stroke: "#8fc3ff", "stroke-width": 14, opacity: p }, box: [W / 2 - 150, 710, 300, 340] });
    caption("hook/caption-01", ["Set", "AC", "16°C", "biar", "cepat", "dingin?"], 2, P.captionY || 1560, P.captionSize || 56, 20);
  } else if (scene === "kompresor") {
    var t = clamp(f / 60, 0, 1);
    hud("Suhu evaporator", (9 - 5.2 * ease(t)).toFixed(1) + "°C");
    compressor(W / 2 - 30, 1000, 1.0, f * 6);
    caption("kompresor/caption-02", ["Kompresor", "memompa", "panas", "keluar"], 1, P.captionY || 1560, P.captionSize || 56, 30);
  } else if (scene === "aturan") {
    hud("Rekomendasi", "24–26°C");
    var lvl = ease(f / 45);
    nodes.push({ id: "aturan/thermo", t: "group", a: {}, box: [W / 2 - 70, 560, 140, 760], children: [
      { t: "rect", a: { x: W / 2 - 45, y: 560, width: 90, height: 640, rx: 45, fill: "#1d2f4a", stroke: "#9cc0ff", "stroke-width": 6 } },
      { t: "rect", a: { x: W / 2 - 25, y: 1180 - 520 * lvl, width: 50, height: 520 * lvl + 20, rx: 25, fill: "#ff8a3d" } },
      { t: "circle", a: { cx: W / 2, cy: 1240, r: 80, fill: "#ff8a3d" } } ] });
    caption("aturan/caption-03", ["Pakai", "24–26°C,", "sama", "dinginnya"], 1, P.captionY || 1560, P.captionSize || 56, 20);
  } else if (scene === "title") {
    var q = ease(f / 24);
    nodes.push({ id: "title/headline", t: "text", a: { x: 160, y: 470 + 40 * (1 - q), "font-size": 132, "font-weight": 800, fill: ink, opacity: q, "font-family": "Inter, Arial, sans-serif" }, text: P.headline || "Programmatic video", box: [160, 350, 1500, 160] });
    nodes.push({ id: "title/sub", t: "text", a: { x: 164, y: 600, "font-size": 54, fill: "#a1a1aa", opacity: ease((f - 12) / 24), "font-family": "Inter, Arial, sans-serif" }, text: "built for agents", box: [164, 552, 700, 64] });
    nodes.push({ id: "title/underline", t: "rect", a: { x: 164, y: 640, width: 900 * ease((f - 6) / 30), height: 10, fill: hl }, box: [164, 640, 900, 10] });
  } else if (scene === "bars") {
    var vals = P.values || [42, 68, 55, 91, 77];
    vals.forEach(function (v, i) {
      var h = 7 * v * ease((f - i * 6) / 30), x = 300 + i * 280;
      nodes.push({ id: "bars/bar-" + (i + 1), t: "rect", a: { x: x, y: 900 - h, width: 180, height: h, rx: 12, fill: i === 3 ? hl : "#3361f5", opacity: i === 3 ? 1 : 0.6 }, box: [x, 900 - 7 * v, 180, 7 * v] });
    });
    nodes.push({ id: "bars/title", t: "text", a: { x: 300, y: 180, "font-size": 72, "font-weight": 700, fill: ink, "font-family": "Inter, Arial, sans-serif" }, text: "Weekly renders", box: [300, 116, 800, 80] });
  } else if (scene === "counter") {
    var sec = Math.floor(f / 30);
    nodes.push({ id: "counter/time", t: "text", a: { x: W / 2, y: H / 2 + 60, "font-size": 200, "font-weight": 700, fill: ink, "text-anchor": "middle", "font-family": "Inter, Arial, sans-serif" }, text: Math.floor(sec / 60) + ":" + String(sec % 60).padStart(2, "0") + ":" + String(f % 30).padStart(2, "0"), box: [W / 2 - 500, H / 2 - 110, 1000, 200] });
    nodes.push({ id: "counter/progress", t: "rect", a: { x: 0, y: H - 24, width: (W * f) / (P.total || 18000), height: 24, fill: hl }, box: [0, H - 24, W, 24] });
  } else if (scene === "canvas") {
    for (var i = 0; i < 24; i++) { var ang = f / 20 + i; nodes.push({ t: "circle", a: { cx: W / 2 + Math.cos(ang) * (200 + i * 14), cy: H / 2 + Math.sin(ang * 1.3) * (120 + i * 8), r: 18 + (i % 5) * 6, fill: i % 2 ? "#3361f5" : "#f59e0b", opacity: 0.8 } }); }
  }
  return { bg: P.background || "#0b1626", nodes: nodes };
}
function mosioNodeToSvg(n) {
  var esc = function (s) { return String(s).replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;"); };
  var attrs = Object.keys(n.a || {}).map(function (k) { var v = n.a[k]; return k + '="' + esc(typeof v === "number" ? Math.round(v * 100) / 100 : v) + '"'; }).join(" ");
  var idAttr = n.id ? ' data-mosio-id="' + esc(n.id) + '"' : "";
  if (n.t === "group") return "<g" + idAttr + ">" + n.children.map(mosioNodeToSvg).join("") + "</g>";
  if (n.t === "text") return "<text" + idAttr + " " + attrs + ">" + esc(n.text || "") + "</text>";
  return "<" + n.t + idAttr + " " + attrs + "/>";
}
function mosioSceneSvg(scene, frame, P) {
  var r = mosioMockScene(scene, frame, P), W = (P && P.width) || 1080, H = (P && P.height) || 1920;
  return '<svg xmlns="http://www.w3.org/2000/svg" width="' + W + '" height="' + H + '" viewBox="0 0 ' + W + " " + H + '">' +
    '<rect width="100%" height="100%" fill="' + r.bg + '"/>' + r.nodes.map(mosioNodeToSvg).join("") + "</svg>";
}
function mosioSceneBoxes(scene, frame, P) {
  return mosioMockScene(scene, frame, P).nodes.filter(function (n) { return n.id && n.box; }).map(function (n) {
    return { id: n.id, rect: { x: n.box[0], y: n.box[1], width: n.box[2], height: n.box[3] }, visible: true };
  });
}
`;

type Lib = {
  scene: (scene: string, frame: number, p: Record<string, unknown>) => { bg: string; nodes: unknown[] };
  svg: (scene: string, frame: number, p: Record<string, unknown>) => string;
  boxes: (scene: string, frame: number, p: Record<string, unknown>) => { id: string; rect: { x: number; y: number; width: number; height: number }; visible: boolean }[];
};
let lib: Lib | null = null;
export function mockLib(): Lib {
  lib ??= new Function(`${MOCK_SCENE_LIB}; return { scene: mosioMockScene, svg: mosioSceneSvg, boxes: mosioSceneBoxes };`)() as Lib;
  return lib;
}

/**
 * Live document for a mock scene. "svg" mode draws into an <svg> with data-mosio-id elements (element picking
 * works); "canvas" mode draws the same nodes into a <canvas> with no IDs (opaque composition → coordinate fallback).
 * Animation is driven only through __mosio.onSeek (the Core runtime contract).
 */
export function mockSceneHtml(scene: string, params: Record<string, unknown>, mode: "svg" | "canvas" = "svg", extraScript = ""): string {
  const W = Number(params.width ?? 1080);
  const H = Number(params.height ?? 1920);
  const draw =
    mode === "svg"
      ? `var root=document.getElementById("stage");__mosio.onSeek(function(t,f){root.innerHTML=mosioSceneSvg(${JSON.stringify(scene)},f,P).replace(/^<svg[^>]*>|<\\/svg>$/g,"");});`
      : `var c=document.getElementById("stage"),x=c.getContext("2d");__mosio.onSeek(function(t,f){var r=mosioMockScene(${JSON.stringify(scene)},f,P);x.fillStyle=r.bg;x.fillRect(0,0,${W},${H});(function walk(ns){ns.forEach(function(n){if(n.t==="group")return walk(n.children);x.globalAlpha=n.a.opacity==null?1:+n.a.opacity;x.fillStyle=n.a.fill||"#fff";if(n.t==="circle"){x.beginPath();x.arc(n.a.cx,n.a.cy,n.a.r,0,7);x.fill();}else if(n.t==="rect"){x.fillRect(n.a.x,n.a.y,n.a.width,n.a.height);}else if(n.t==="text"){x.font=(n.a["font-weight"]||400)+" "+n.a["font-size"]+"px Inter, Arial";x.fillText(n.text,n.a.x,n.a.y);}x.globalAlpha=1;});})(r.nodes);});`;
  const stage =
    mode === "svg"
      ? `<svg id="stage" xmlns="http://www.w3.org/2000/svg" width="${W}" height="${H}" viewBox="0 0 ${W} ${H}"></svg>`
      : `<canvas id="stage" width="${W}" height="${H}"></canvas>`;
  return `<!doctype html><html><head><meta charset="utf-8"><style>html,body{margin:0;width:${W}px;height:${H}px;overflow:hidden;background:${String(params.background ?? "#0b1626")}}#stage{display:block}</style></head><body>${stage}<script>var P=${JSON.stringify(params)};${MOCK_SCENE_LIB}${extraScript}${draw}</script></body></html>`;
}
