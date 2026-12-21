/**
 * Page-runtime determinism shims (crates/mosio/src/runtime.js) and the preview scene seed.
 * runtime.js runs here in a node:vm context with a minimal window, so the pure parts (seeded entropy, clocks, the
 * spring) are tested without a browser. tests/sdk/det-parity.test.ts compares live preview with the Core render.
 */
import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";
import { createContext, runInContext } from "node:vm";
import { blake3, injectPreviewScripts, sceneSeed } from "@mosio/runtime";

const runtimeJs = readFileSync(new URL("../../crates/mosio/src/runtime.js", import.meta.url), "utf8");

/* eslint-disable @typescript-eslint/no-explicit-any */
function page(seed: number): any {
  const noop = () => 0;
  const win: any = {
    __MOSIO_CFG: { fps: 30, seed, timeoutMs: 1000 },
    requestAnimationFrame: noop, cancelAnimationFrame: noop, setTimeout: noop, clearTimeout: noop, setInterval: noop, clearInterval: noop,
    fetch: async () => { throw new Error("no network"); },
    document: { readyState: "complete", getAnimations: () => [], querySelectorAll: () => [], images: [], fonts: [] },
    realCrypto: crypto,
  };
  win.window = win;
  const ctx = createContext(win);
  // Date and Math come from the context's own realm; Crypto and Performance are classes with the methods on the
  // prototype, as in a browser, delegating to the real Node implementations
  runInContext(`window.Date = Date; window.Math = Math;
    class Crypto { getRandomValues(a) { return realCrypto.getRandomValues(a); } randomUUID() { return realCrypto.randomUUID(); } }
    class Performance { now() { return 123456; } get timeOrigin() { return 999; } }
    window.Crypto = Crypto; window.Performance = Performance; window.crypto = new Crypto(); window.performance = new Performance();`, ctx);
  runInContext(runtimeJs, ctx);
  return win;
}

describe("BLAKE3 and the preview scene seed", () => {
  const hex = (b: Uint8Array) => Buffer.from(b).toString("hex");
  it("matches the BLAKE3 reference vectors", () => {
    expect(hex(blake3(new Uint8Array(0)))).toBe("af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262");
    expect(hex(blake3(new TextEncoder().encode("abc")))).toBe("6437b3ac38465133ffb63b75273a8db548c558465d79db03fd359c6cd5bd9d85");
  });
  it("equals the Core's scene_seed (vectors from crates/mosio/src/render.rs tests)", () => {
    // same table as `scene_seed_vectors` in render.rs; the long id spans several BLAKE3 chunks
    for (const [seed, id, want] of SEED_VECTORS) expect(sceneSeed(seed, id), `${seed}/${id.slice(0, 12)}`).toBe(want);
  });
  it("is injected into live preview documents", () => {
    const html = injectPreviewScripts("<html><head></head><body></body></html>", { runtimeJs: "", fps: 30, seed: sceneSeed(7, "intro"), timeoutMs: 1000, nonce: "nonce-0001" });
    expect(html).toContain(`"seed":${sceneSeed(7, "intro")}`);
  });
  it("rejects seeds the Core cannot have written", () => {
    expect(() => sceneSeed(-1, "a")).toThrow(RangeError);
    expect(() => sceneSeed(1.5, "a")).toThrow(RangeError);
  });
});

/** [project seed, scene id, Core scene_seed] */
const SEED_VECTORS: [number, string, number][] = [
  [0, "a", 1532843205],
  [7, "intro", 2452381844],
  [11, "e", 3913030080],
  [9007199254740991, "scene_1-x", 3043643253],
  [3, "x".repeat(3000), 2266060807],
];

describe("seeded entropy and virtual clocks", () => {
  it("Math.random, getRandomValues and randomUUID repeat per seed and differ across seeds", () => {
    const draw = (w: any) => ({
      r: [w.Math.random(), w.Math.random()],
      b: Array.from(w.crypto.getRandomValues(new Uint8Array(7))),
      w: Array.from(w.crypto.getRandomValues(new Uint32Array(3))),
      u: w.crypto.randomUUID(),
    });
    const a = draw(page(42)), b = draw(page(42)), c = draw(page(43));
    expect(a).toEqual(b);
    expect(a.r).not.toEqual(c.r);
    expect(a.u).not.toBe(c.u);
    expect(a.u).toMatch(/^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/);
  });
  it("crypto draws do not shift the Math.random stream", () => {
    const x = page(5), y = page(5);
    y.crypto.getRandomValues(new Uint8Array(32)); y.crypto.randomUUID();
    expect([x.Math.random(), x.Math.random()]).toEqual([y.Math.random(), y.Math.random()]);
  });
  it("invalid getRandomValues arguments still throw like the platform", () => {
    const w = page(1);
    expect(() => w.crypto.getRandomValues(new Float64Array(2))).toThrow();
    expect(() => w.crypto.getRandomValues(new Uint8Array(65537))).toThrow();
  });
  it("the prototypes are patched, so calling through them gives the seeded values", () => {
    const a = page(9), b = page(9);
    const viaProto = Array.from(a.Crypto.prototype.getRandomValues.call(a.crypto, new Uint8Array(8)));
    expect(viaProto).toEqual(Array.from(b.crypto.getRandomValues(new Uint8Array(8))));
    expect(a.Crypto.prototype.randomUUID.call(a.crypto)).toBe(b.crypto.randomUUID());
    expect(Object.keys(a.crypto)).toEqual([]); // nothing left on the instance to delete
    expect(a.Performance.prototype.now.call(a.performance)).toBe(0);
    expect(Object.getOwnPropertyDescriptor(a.Performance.prototype, "timeOrigin")!.get!.call(a.performance)).toBe(Date.UTC(2026, 0, 1));
  });
  it("Date, performance.now and timeOrigin start at the fixed epoch", () => {
    const w = page(1);
    expect(w.performance.now()).toBe(0);
    expect(w.Date.now()).toBe(Date.UTC(2026, 0, 1));
    expect(new w.Date().toISOString()).toBe("2026-01-01T00:00:00.000Z");
    expect(w.performance.timeOrigin + w.performance.now()).toBe(w.Date.now());
  });
});

describe("__mosio.spring", () => {
  const spring = (o?: object) => page(1).__mosio.spring(o);
  it("starts at from, ends exactly at to, and reports its settling time", () => {
    const s = spring({ stiffness: 170, damping: 12, from: 20, to: 560 });
    expect(s(0)).toBe(20);
    expect(s(-1)).toBe(20);
    expect(s(s.duration)).toBe(560);
    expect(s(100)).toBe(560);
    expect(s.duration).toBeGreaterThan(0.3);
    expect(s.duration).toBeLessThan(2);
    // under-damped: it overshoots
    const peak = Math.max(...Array.from({ length: 600 }, (_, i) => s(i / 600)));
    expect(peak).toBeGreaterThan(560);
  });
  it("is a pure function of time: any frame rate samples the same curve", () => {
    const s = spring({ stiffness: 200, damping: 15, from: 0, to: 1 });
    const at30 = Array.from({ length: 31 }, (_, f) => s(f / 30));
    const at60 = Array.from({ length: 61 }, (_, f) => s(f / 60)).filter((_, f) => f % 2 === 0);
    expect(at60).toEqual(at30);
    // evaluation order does not matter (no integration state)
    const rev = Array.from({ length: 31 }, (_, f) => s((30 - f) / 30)).reverse();
    expect(rev).toEqual(at30);
  });
  it("same options give the same values on two pages", () => {
    const o = { stiffness: 90, damping: 8, mass: 2, from: -3, to: 7, velocity: 4 };
    const a = spring(o), b = spring(o);
    expect(a.duration).toBe(b.duration);
    for (let t = 0; t < 3; t += 0.037) expect(a(t)).toBe(b(t));
  });
  it("critically and over-damped springs approach without overshoot and are continuous at the boundary", () => {
    const k = 100, m = 1, crit = 2 * Math.sqrt(k * m);
    for (const c of [crit, crit * 3]) {
      const s = spring({ stiffness: k, damping: c, mass: m, from: 0, to: 1 });
      let prev = -1;
      for (let t = 0; t <= s.duration; t += 0.01) { const v = s(t); expect(v).toBeLessThanOrEqual(1); expect(v).toBeGreaterThanOrEqual(prev - 1e-12); prev = v; }
    }
    const near = spring({ stiffness: k, damping: crit * (1 + 1e-6) }), at = spring({ stiffness: k, damping: crit });
    for (const t of [0.05, 0.1, 0.2]) expect(Math.abs(near(t) - at(t))).toBeLessThan(1e-4);
  });
  it("ease maps 0..1 onto the normalised curve for GSAP", () => {
    const s = spring({ stiffness: 170, damping: 12, from: 100, to: 300 });
    expect(s.ease(0)).toBe(0);
    expect(s.ease(1)).toBe(1);
    for (const p of [0.1, 0.25, 0.5]) expect(s.ease(p)).toBeCloseTo((s(p * s.duration) - 100) / 200, 12);
  });
  it("velocity starts at the given value and is zero at rest", () => {
    const s = spring({ velocity: 5 });
    expect(s.velocity(0)).toBe(5);
    expect(s.velocity(s.duration)).toBe(0);
    const h = 1e-6;
    expect(s.velocity(0.2)).toBeCloseTo((s(0.2 + h) - s(0.2 - h)) / (2 * h), 4);
  });
  it("a spring that does not settle within 60 s throws instead of jumping to its target", () => {
    for (const o of [{ stiffness: 100, damping: 0.01 }, { stiffness: 1, damping: 1e9 }])
      expect(() => spring(o), JSON.stringify(o)).toThrow(expect.objectContaining({ name: "RangeError", message: expect.stringMatching(/does not settle within 60 s/) }));
  });
  it("rejects invalid options with a TypeError", () => {
    for (const o of [{ stiffness: 0 }, { mass: -1 }, { damping: -1 }, { damping: -1e-310 }, { damping: 0 }, { from: NaN }, { to: "1" }, { stiffness: Infinity }])
      // the error comes from the page realm, so check its name rather than instanceof
      expect(() => spring(o), JSON.stringify(o)).toThrow(expect.objectContaining({ name: "TypeError", message: expect.stringMatching(/^__mosio\.spring: /) }));
  });
});
