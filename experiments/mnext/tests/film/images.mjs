// node images.mjs [--check]
// The twenty pictures of the film (assets/img/01.png to 20.png, 480x320): five motifs in four sets of colours, worked out
// point by point, so they are the same wherever this runs. --check writes nothing and compares the pixels of the files
// that are there (a PNG's bytes depend on the version of zlib, its pixels do not).
import { deflateSync, inflateSync } from "node:zlib";
import { readFileSync, writeFileSync, mkdirSync } from "node:fs";

const W = 480, H = 320, dir = new URL("assets/img/", import.meta.url);
const hex = (s) => [1, 3, 5].map((i) => parseInt(s.slice(i, i + 2), 16));
// sky above, sky below, and three colours that stand on it
const sets = [
  ["#0b1b4d", "#2251ff", "#81d4ff", "#ff8a5b", "#f3f7f6"],
  ["#ffd9c2", "#ff8a5b", "#2251ff", "#0b0d12", "#fff6ee"],
  ["#062b2a", "#0f766e", "#6ee7c8", "#ffd166", "#f3f7f6"],
  ["#dbe6ff", "#a9c4ff", "#2251ff", "#ff6b4a", "#ffffff"],
].map((set) => set.map(hex));
const inside = (x, y, cx, cy, r) => (x - cx) ** 2 + (y - cy) ** 2 < r * r;
const mix = (a, b, t) => a.map((v, i) => v + (b[i] - v) * t);

// each gives the colour at x, y for the n-th set
const motifs = [
  // hills under a sun
  (x, y, [top, low, a, b, light], n) => {
    // (the nearest first)
    for (const [i, colour] of [[2, top], [1, mix(low, top, .5)], [0, mix(a, low, .35)]]) {
      if (y > 176 + i * 44 + Math.sin(x / (52 + i * 24) + n * 1.7 + i * 2) * (14 + i * 8)) return colour;
    }
    return inside(x, y, 140 + n * 62, 112, 58) ? b : mix(top, low, y / H);
  },
  // rings around a corner
  (x, y, [top, low, a, b, light], n) => {
    const d = Math.hypot(n & 1 ? W - x : x, n & 2 ? y : H - y);
    return d < 60 ? b : d > 430 ? mix(top, low, y / H) : [a, low, light, top][Math.floor((d - 60) / 37) % 4];
  },
  // the bars of a sound
  (x, y, [top, low, a, b], n) => {
    const i = Math.floor((x - 24) / 36), cx = 24 + i * 36 + 18, h = 26 + 100 * Math.abs(Math.sin(i * .9 + n * 1.3) * Math.cos(i * .37 + n));
    const on = i >= 0 && i < 12 && (Math.abs(x - cx) < 11 && Math.abs(y - H / 2) < h || inside(x, y, cx, H / 2 - h, 11) || inside(x, y, cx, H / 2 + h, 11));
    return on ? (i === 4 + n ? b : a) : mix(top, low, x / W);
  },
  // a planet and its ring
  (x, y, [top, low, a, b, light], n) => {
    const c = Math.cos(-.35 + n * .2), s = Math.sin(-.35 + n * .2), u = (x - 240) * c + (y - 160) * s, v = (y - 160) * c - (x - 240) * s;
    const e = Math.hypot(u / 190, v / 48), ring = e > .82 && e < 1;
    if (ring && v > 0) return light;
    if (inside(x, y, 240, 160, 92)) return inside(x, y, 205, 130, 92) ? b : mix(b, top, .35);
    if (ring) return mix(light, low, .4);
    return inside(x, y, 70 + n * 20, 64, 9) || inside(x, y, 410 - n * 16, 262, 13) ? a : mix(top, low, y / H);
  },
  // tiles of quarter circles
  (x, y, [top, low, a, b, light], n) => {
    const i = Math.floor(x / 80), j = Math.floor(y / 80), k = (i * 7 + j * 5 + i * j + n * 3) % 8, u = x - i * 80, v = y - j * 80;
    return inside(u, v, k & 1 ? 80 : 0, k & 2 ? 80 : 0, 80) ? [a, b, light, low][(i + j * 3 + n) % 4] : k & 4 ? top : mix(top, low, .55);
  },
];

// red, green and blue of every point, each the mean of nine
function draw(k) {
  const n = k % 4, motif = motifs[Math.floor(k / 4)], rgb = Buffer.alloc(W * H * 3);
  for (let y = 0; y < H; y++) for (let x = 0; x < W; x++) {
    const sum = [0, 0, 0];
    for (let q = 0; q < 9; q++) motif(x + (q % 3 * 2 + 1) / 6, y + (Math.floor(q / 3) * 2 + 1) / 6, sets[n], n).forEach((v, i) => { sum[i] += v; });
    for (let i = 0; i < 3; i++) rgb[(y * W + x) * 3 + i] = Math.round(sum[i] / 9);
  }
  return rgb;
}
const crc = (bytes) => { let c = -1; for (const b of bytes) { c ^= b; for (let i = 0; i < 8; i++) c = c & 1 ? c >>> 1 ^ 0xedb88320 : c >>> 1; } return ~c >>> 0; };
function chunk(type, data) {
  const out = Buffer.alloc(data.length + 12);
  out.writeUInt32BE(data.length, 0); out.write(type, 4, "latin1"); data.copy(out, 8);
  out.writeUInt32BE(crc(out.subarray(4, data.length + 8)), data.length + 8);
  return out;
}
// every row as its difference from the row above (PNG's filter 2)
function png(rgb) {
  const row = W * 3, rows = Buffer.alloc((row + 1) * H), head = Buffer.alloc(13);
  head.writeUInt32BE(W, 0); head.writeUInt32BE(H, 4); head.set([8, 2, 0, 0, 0], 8);
  for (let y = 0; y < H; y++) { rows[y * (row + 1)] = 2; for (let i = 0; i < row; i++) rows[y * (row + 1) + 1 + i] = rgb[y * row + i] - (y ? rgb[(y - 1) * row + i] : 0); }
  return Buffer.concat([Buffer.from("\x89PNG\r\n\x1a\n", "latin1"), chunk("IHDR", head), chunk("IDAT", deflateSync(rows, { level: 9 })), chunk("IEND", Buffer.alloc(0))]);
}
// (of the files written above only: one IDAT, filter 2)
function pixels(file) {
  const row = W * 3, rows = inflateSync(file.subarray(41, 41 + file.readUInt32BE(33))), rgb = Buffer.alloc(row * H);
  for (let y = 0; y < H; y++) for (let i = 0; i < row; i++) rgb[y * row + i] = rows[y * (row + 1) + 1 + i] + (y ? rgb[(y - 1) * row + i] : 0);
  return rgb;
}

mkdirSync(dir, { recursive: true });
for (let k = 0; k < 20; k++) {
  const file = new URL(String(k + 1).padStart(2, "0") + ".png", dir), rgb = draw(k);
  if (!process.argv.includes("--check")) writeFileSync(file, png(rgb));
  else if (!pixels(readFileSync(file)).equals(rgb)) { console.error(`${file.pathname} is not the picture images.mjs draws`); process.exitCode = 1; }
}
