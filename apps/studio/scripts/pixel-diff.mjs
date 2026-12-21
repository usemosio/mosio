#!/usr/bin/env node
/**
 * Studio screenshots vs the Wonder masters (docs/studio/design/wonder-master-*.png, 1440×1080, read-only exports of
 * the Penguin file). Both images are 1440×1080 at DPR 1.
 *
 * Metrics (stated thresholds, no "looks similar"):
 *   pixel    pixelmatch, per-pixel YIQ threshold 0.1, anti-aliasing detection on: % of pixels that differ, overall
 *            and per layout region of the masters (top bar 52 px, left columns, viewer, inspector 296 px, timeline 308 px).
 *   layout   both images reduced to 16×16 px blocks (90×68 grid) of mean luminance; % of blocks within 12 levels
 *            (of 255) and the mean absolute block difference. Content differs by design (the masters show the
 *            designer's sample project; the Studio shows the real w3-promo fixture), so the layout metric is the one
 *            that judges the shell; the pixel metric is reported as is.
 *   baseline a flat image of each master's dominant colour is scored the same way. On a near-black UI
 *            a blank screen already agrees with most blocks, so a score means something only relative to it.
 *   targets  layout: Studio ≥ blank baseline + 10 points; top bar: Studio pixel mismatch ≤ blank baseline − 5 points.
 *            Reported as MET / NOT MET; NOT MET is a finding, not hidden.
 * Usage: node apps/studio/scripts/pixel-diff.mjs <screens dir> <masters dir> <out dir>
 *        node apps/studio/scripts/pixel-diff.mjs --self-test <masters dir>   (a flat image must meet no target)
 */
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { PNG } from "pngjs";
import pixelmatch from "pixelmatch";

const args = process.argv.slice(2);
const selfTest = args[0] === "--self-test";
const [screens, masters, out] = selfTest ? [null, args[1], null] : args;
if (!masters || (!selfTest && (!screens || !out))) {
  console.error("usage: pixel-diff.mjs <screens> <masters> <out> | --self-test <masters>");
  process.exit(2);
}
if (out) mkdirSync(out, { recursive: true });

const W = 1440;
const H = 1080;
const THRESHOLD = 0.1;
const BLOCK = 16;
const BLOCK_TOL = 12;
const LAYOUT_MARGIN = 10; // points above the blank baseline
const TOPBAR_MARGIN = 5; // points below the blank baseline

const REGIONS = {
  topbar: [0, 0, W, 52],
  left: [0, 52, 544, 720],
  viewer: [544, 52, 600, 720],
  inspector: [1144, 52, 296, 720],
  timeline: [0, 772, W, 308],
};

const load = (p) => {
  const png = PNG.sync.read(readFileSync(p));
  if (png.width !== W || png.height !== H) throw new Error(`${p} is ${png.width}×${png.height}, expected ${W}×${H}`);
  return png;
};

function regionMismatch(diffMask, [x0, y0, w, h]) {
  let n = 0;
  for (let y = y0; y < y0 + h; y++) for (let x = x0; x < x0 + w; x++) n += diffMask[y * W + x];
  return Math.round((n / (w * h)) * 10000) / 100;
}

function blocks(png) {
  const gw = Math.floor(W / BLOCK);
  const gh = Math.floor(H / BLOCK);
  const lum = new Float64Array(gw * gh);
  for (let by = 0; by < gh; by++)
    for (let bx = 0; bx < gw; bx++) {
      let s = 0;
      for (let y = by * BLOCK; y < (by + 1) * BLOCK; y++)
        for (let x = bx * BLOCK; x < (bx + 1) * BLOCK; x++) {
          const i = (y * W + x) * 4;
          s += 0.299 * png.data[i] + 0.587 * png.data[i + 1] + 0.114 * png.data[i + 2];
        }
      lum[by * gw + bx] = s / (BLOCK * BLOCK);
    }
  return lum;
}

/** the most frequent colour of an image (the master's background) as a flat PNG */
function flatOf(png) {
  const counts = new Map();
  for (let i = 0; i < png.data.length; i += 4) {
    const k = (png.data[i] << 16) | (png.data[i + 1] << 8) | png.data[i + 2];
    counts.set(k, (counts.get(k) ?? 0) + 1);
  }
  let best = 0;
  let bestN = -1;
  for (const [k, n] of counts) if (n > bestN) [best, bestN] = [k, n];
  const flat = new PNG({ width: W, height: H });
  for (let i = 0; i < flat.data.length; i += 4) {
    flat.data[i] = (best >> 16) & 255;
    flat.data[i + 1] = (best >> 8) & 255;
    flat.data[i + 2] = best & 255;
    flat.data[i + 3] = 255;
  }
  return { flat, hex: `#${best.toString(16).padStart(6, "0")}` };
}

function score(a, b, diffOut) {
  const diff = new PNG({ width: W, height: H });
  const n = pixelmatch(a.data, b.data, diff.data, W, H, { threshold: THRESHOLD, includeAA: false, alpha: 0.2 });
  if (diffOut) writeFileSync(diffOut, PNG.sync.write(diff));
  const mask = new Uint8Array(W * H);
  for (let i = 0; i < W * H; i++) mask[i] = diff.data[i * 4] === 255 && diff.data[i * 4 + 1] === 0 ? 1 : 0;
  const la = blocks(a);
  const lb = blocks(b);
  let ok = 0;
  let sum = 0;
  for (let i = 0; i < la.length; i++) {
    const d = Math.abs(la[i] - lb[i]);
    sum += d;
    if (d <= BLOCK_TOL) ok++;
  }
  return {
    pixelMismatchPct: Math.round((n / (W * H)) * 10000) / 100,
    regionsPixelMismatchPct: Object.fromEntries(Object.entries(REGIONS).map(([k, r]) => [k, regionMismatch(mask, r)])),
    layoutBlocksWithinTolPct: Math.round((ok / la.length) * 10000) / 100,
    layoutMeanAbsLuma: Math.round((sum / la.length) * 100) / 100,
  };
}

const report = {
  threshold: THRESHOLD,
  block: BLOCK,
  blockTolerance: BLOCK_TOL,
  targets: { layout: `>= blank baseline + ${LAYOUT_MARGIN} points`, topbar: `<= blank baseline - ${TOPBAR_MARGIN} points` },
  modes: {},
};
let selfTestFailures = 0;
for (const mode of ["direct", "review", "storyboard"]) {
  const b = load(join(masters, `wonder-master-${mode}.png`));
  const { flat, hex } = flatOf(b);
  const base = score(flat, b, null);
  const layoutTarget = Math.round((base.layoutBlocksWithinTolPct + LAYOUT_MARGIN) * 100) / 100;
  const topbarTarget = Math.round((base.regionsPixelMismatchPct.topbar - TOPBAR_MARGIN) * 100) / 100;
  const verdict = (s) => ({
    layout: s.layoutBlocksWithinTolPct >= layoutTarget ? "MET" : "NOT MET",
    topbar: s.regionsPixelMismatchPct.topbar <= topbarTarget ? "MET" : "NOT MET",
  });
  if (selfTest) {
    const v = verdict(base);
    if (v.layout === "MET" || v.topbar === "MET") selfTestFailures++;
    report.modes[mode] = { blankColour: hex, blank: base, verdictOfBlank: v };
    continue;
  }
  const studio = score(load(join(screens, `${mode}.png`)), b, join(out, `diff-${mode}.png`));
  report.modes[mode] = {
    ...studio,
    blankBaseline: { colour: hex, layoutBlocksWithinTolPct: base.layoutBlocksWithinTolPct, topbarPixelMismatchPct: base.regionsPixelMismatchPct.topbar, pixelMismatchPct: base.pixelMismatchPct },
    layoutVsBlankPoints: Math.round((studio.layoutBlocksWithinTolPct - base.layoutBlocksWithinTolPct) * 100) / 100,
    topbarVsBlankPoints: Math.round((base.regionsPixelMismatchPct.topbar - studio.regionsPixelMismatchPct.topbar) * 100) / 100,
    targets: { layoutMin: layoutTarget, topbarMax: topbarTarget },
    verdict: verdict(studio),
  };
}
if (selfTest) {
  console.log(JSON.stringify(report, null, 2));
  console.log(selfTestFailures ? `SELF-TEST FAILED: a blank image met ${selfTestFailures} target(s)` : "self-test ok: a blank image meets no target");
  process.exit(selfTestFailures ? 1 : 0);
}
writeFileSync(join(out, "pixel-diff.json"), JSON.stringify(report, null, 2) + "\n");
console.log(JSON.stringify(report, null, 2));
