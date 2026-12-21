/**
 * The camera solver (crates/mosio/src/runtime.js, `__mosio._camera`): framing maths, log-space zoom, the van Wijk & Nuij
 * path, seeded shake, hold:auto, the typed errors, the confiner and frame purity. runtime.js runs in a node:vm context
 * with a minimal window (as in determinism.test.ts), so no browser is involved; the rendered check is the
 * `camera` fixture (scripts/acceptance/camera.sh).
 */
import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";
import { createContext, runInContext } from "node:vm";

const runtimeJs = readFileSync(new URL("../../crates/mosio/src/runtime.js", import.meta.url), "utf8");

/* eslint-disable @typescript-eslint/no-explicit-any */
function camera(): any {
  const noop = () => 0;
  const win: any = {
    __MOSIO_CFG: { fps: 30, seed: 7, timeoutMs: 1000 },
    requestAnimationFrame: noop, cancelAnimationFrame: noop, setTimeout: noop, clearTimeout: noop, setInterval: noop, clearInterval: noop,
    fetch: async () => { throw new Error("no network"); },
    document: { readyState: "complete", getAnimations: () => [], querySelectorAll: () => [], images: [], fonts: [] },
    realCrypto: crypto,
  };
  win.window = win;
  const ctx = createContext(win);
  runInContext(`window.Date = Date; window.Math = Math;
    class Crypto { getRandomValues(a) { return realCrypto.getRandomValues(a); } randomUUID() { return realCrypto.randomUUID(); } }
    class Performance { now() { return 0; } get timeOrigin() { return 0; } }
    window.Crypto = Crypto; window.Performance = Performance; window.crypto = new Crypto(); window.performance = new Performance();`, ctx);
  runInContext(runtimeJs, ctx);
  return win.__mosio._camera;
}
const C = camera();
const W = 1920, H = 1080;
type R = { x: number; y: number; w: number; h: number };
const BOXES: Record<string, R> = {
  globe: { x: 160, y: 40, w: 1600, h: 1000 }, region: { x: 900, y: 420, w: 480, h: 270 }, city: { x: 1100, y: 520, w: 48, h: 27 },
  a: { x: 200, y: 200, w: 320, h: 180 }, b: { x: 1000, y: 300, w: 320, h: 180 }, c: { x: 600, y: 700, w: 320, h: 180 },
  corner: { x: 1800, y: 1000, w: 100, h: 60 }, photo: { x: 0, y: 0, w: 1920, h: 1080 },
};
const box = (id: string): R => BOXES[id] as R;
const TEXT: Record<string, number> = { a: 30, b: 3, c: 120 };
const env = (extra: Record<string, unknown> = {}) => ({
  has: (id: string) => id in BOXES, rect: (id: string) => box(id), textLen: (ids: string[]) => ids.reduce((n, id) => n + (TEXT[id] ?? 0), 0), ...extra,
});
const build = (shots: unknown, head: Record<string, unknown> = {}) => C.build(JSON.stringify(Array.isArray(shots) ? { ...head, shots } : shots), { W, H, seed: 7, env: env() });
const at = (plan: any, t: number) => C.solve(plan, env(), t).state;
const code = (fn: () => unknown): string => { try { fn(); } catch (e: any) { return e.code; } return "none"; };
const near = (a: number, b: number, eps = 1e-9) => expect(Math.abs(a - b), `${a} vs ${b}`).toBeLessThan(eps);

describe("framing", () => {
  it("fits a target by fraction of the frame, centred", () => {
    const p = build([{ shot: "zoom-in", to: "#a", fit: 0.5, dur: 1, ease: "linear" }]);
    const s = at(p, 1);
    near(s.z, Math.min((W * 0.5) / 320, (H * 0.5) / 180));          // 3 on both axes
    near(s.cx, 360); near(s.cy, 290);
  });
  it("fits by padding in px, and the limiting axis decides", () => {
    const s = at(build([{ shot: "zoom-in", to: "a", pad: 40, dur: 1, confine: false }]), 1);
    near(s.z, Math.min(W / (320 + 80), H / (180 + 80)));
  });
  it("places the target on a screen anchor, with an offset", () => {
    const p = build([{ shot: "zoom-in", to: "b", fit: 0.4, anchor: "left-third", offset: [10, -20], dur: 1, confine: false }]);
    const s = at(p, 1), tx = 1160, ty = 390;
    // screen position of the target centre = (target - centre) * z + frame centre
    near((tx - s.cx) * s.z + W / 2, W / 3 + 10); near((ty - s.cy) * s.z + H / 2, H / 2 - 20);
  });
  it("frames a group of targets so both stay in the frame", () => {
    const s = at(build([{ shot: "zoom-in", to: ["a", "b"], fit: 1, dur: 1, confine: false, ease: "linear" }]), 1);
    // union box 200..1320 x 200..480
    near(s.z, Math.min(W / 1120, H / 280)); near(s.cx, 760); near(s.cy, 340);
  });
  it("never shows outside the stage (confiner), and can be turned off", () => {
    const on = at(build([{ shot: "zoom-in", to: "corner", fit: 0.1, dur: 1 }]), 1);
    expect(on.cx + W / (2 * on.z)).toBeLessThanOrEqual(W + 1e-9); expect(on.cy + H / (2 * on.z)).toBeLessThanOrEqual(H + 1e-9);
    const off = at(build([{ shot: "zoom-in", to: "corner", fit: 0.1, dur: 1, confine: false }]), 1);
    expect(off.cx + W / (2 * off.z)).toBeGreaterThan(W);
    // zooming out never goes past the whole stage
    expect(at(build([{ shot: "zoom-out", to: "a", fit: 0.05, dur: 1 }]), 1).z).toBeGreaterThanOrEqual(1 - 1e-12);
  });
});

describe("log-space zoom", () => {
  it("moves the zoom by equal ratios in equal time", () => {
    const p = build([{ shot: "zoom-in", to: "a", fit: 0.5, dur: 2, ease: "linear" }]);   // 1 -> 3
    near(at(p, 1).z, Math.sqrt(3)); near(at(p, 0.5).z, Math.pow(3, 0.25)); near(at(p, 0).z, 1); near(at(p, 2).z, 3);
  });
  it("pans by the share of the visible-width change, so a zoom about a point keeps that point still", () => {
    const p = build([{ shot: "zoom-in", to: "a", fit: 0.5, dur: 2, ease: "linear", confine: false }]);
    const pt = { x: 360, y: 290 };                                                         // the target centre
    // the point's screen position moves monotonically from its start to the frame centre
    const xs = [0, 0.5, 1, 1.5, 2].map((t) => { const s = at(p, t); return (pt.x - s.cx) * s.z + W / 2; });
    for (let i = 1; i < xs.length; i++) expect(xs[i]).toBeGreaterThan(xs[i - 1]!);
    near(xs[4]!, W / 2);
  });
});

describe("van Wijk & Nuij smooth zoom and pan", () => {
  const sweep = (w0: number, w1: number, d: number, rho: number) => {
    const v = C.vanWijk(w0, w1, d, rho), out: any[] = [];
    for (let i = 0; i <= 200; i++) out.push(v.at((v.S * i) / 200));
    return { v, out };
  };
  it("starts at the first view and ends at the second", () => {
    for (const [w0, w1, d, rho] of [[1920, 160, 900, Math.SQRT2], [160, 1920, 900, 0.9], [800, 800, 1500, Math.SQRT2], [1920, 480, 1, 1.2]] as const) {
      const { v } = sweep(w0, w1, d, rho), a = v.at(0), b = v.at(v.S);
      near(a.u, 0, 1e-9); near(a.w, w0, 1e-9); near(b.u, d, 1e-6 * Math.max(1, d)); near(b.w, w1, 1e-6 * w1);
    }
  });
  it("advances along the line monotonically, and zooms out then in when the pan is long", () => {
    const { out } = sweep(500, 500, 3000, Math.SQRT2);
    for (let i = 1; i < out.length; i++) expect(out[i].u).toBeGreaterThanOrEqual(out[i - 1].u - 1e-9);
    const peak = Math.max(...out.map((o) => o.w)), k = out.findIndex((o) => o.w === peak);
    expect(peak).toBeGreaterThan(500 * 2);                  // pulled back to see across the distance
    expect(k).toBeGreaterThan(20); expect(k).toBeLessThan(180);
    for (let i = 1; i <= k; i++) expect(out[i].w).toBeGreaterThanOrEqual(out[i - 1].w - 1e-9);   // width rises to the peak...
    for (let i = k + 1; i < out.length; i++) expect(out[i].w).toBeLessThanOrEqual(out[i - 1].w + 1e-9); // ...then falls
  });
  it("is a pure monotonic zoom when the centres coincide", () => {
    for (const [w0, w1] of [[1920, 96], [96, 1920]] as [number, number][]) {
      const { out } = sweep(w0, w1, 0, Math.SQRT2), sign = Math.sign(w1 - w0);
      for (let i = 1; i < out.length; i++) expect((out[i].w - out[i - 1].w) * sign).toBeGreaterThan(0);
      near(out[0].w, w0); near(out[200].w, w1, 1e-6 * Math.max(w0, w1));
    }
  });
  it("earth-zoom hits both views exactly, zooms out in between, and is a function of time only", () => {
    const p = build([{ shot: "earth-zoom", from: "a", to: "city", fit: 0.3, dur: 2, ease: "linear", confine: false }]);
    const A = at(p, 0), B = at(p, 2);
    near(B.z, Math.min((W * 0.3) / 48, (H * 0.3) / 27)); near(B.cx, 1124); near(B.cy, 533.5);
    near(A.z, Math.min((W * 0.3) / 320, (H * 0.3) / 180));
    expect(Math.min(...[0.4, 0.8, 1.2, 1.6].map((t) => at(p, t).z))).toBeLessThan(A.z);   // pulled back on the way
  });
  it("earth-zoom through waypoints (globe, region, place)", () => {
    const p = build([{ shot: "earth-zoom", from: "globe", via: ["region"], to: "city", fit: 0.4, dur: 3, ease: "linear", confine: false }]);
    const zs = [0, 1, 2, 3].map((t) => at(p, t).z);
    near(zs[0], Math.min((W * 0.4) / 1600, (H * 0.4) / 1000)); expect(zs[3]).toBeGreaterThan(zs[0] * 10);
    // z rises overall with no pull-back this deep on a mostly pure zoom
    for (let i = 1; i < zs.length; i++) expect(zs[i]).toBeGreaterThan(zs[i - 1]);
  });
});

describe("shots", () => {
  it("tour visits each stop and holds there", () => {
    const p = build([{ shot: "tour", targets: ["a", "b", "c"], hold: 1, move: 1, fit: 0.5, ease: "linear", confine: false }]);
    expect(p.shots[0].dur).toBe(6);
    for (const [t, id] of [[1, "a"], [1.7, "a"], [3, "b"], [3.9, "b"], [5, "c"], [6, "c"]] as const) { const s = at(p, t); near(s.cx, box(id).x + box(id).w / 2, 1e-6); near(s.z, 3, 1e-6); }
  });
  it("ends every hold with the fitted target centred on its anchor (confiner on)", () => {
    const p = build([{ shot: "tour", targets: ["a", "b", "c"], hold: 1, move: 1, fit: 0.5 }, ]);
    const screen = (id: string, t: number) => { const s = at(p, t), r = box(id); return [(r.x + r.w / 2 - s.cx) * s.z + W / 2, (r.y + r.h / 2 - s.cy) * s.z + H / 2]; };
    for (const [t, id] of [[1.5, "a"], [1.999, "a"], [3.5, "b"], [3.999, "b"], [5.5, "c"], [5.999, "c"]] as const) {
      const [x, y] = screen(id, t) as [number, number];
      expect(Math.abs(x - W / 2) / W, `${id} x at ${t}`).toBeLessThan(0.01); expect(Math.abs(y - H / 2) / H, `${id} y at ${t}`).toBeLessThan(0.01);
    }
    const third = build([{ shot: "tour", targets: ["b"], hold: 1, move: 0.5, fit: 0.4, anchor: "left-third" }]);
    const s = at(third, 1.4); near((1160 - s.cx) * s.z + W / 2, W / 3, W * 0.01);
  });
  it("a target nearer the stage edge than half the view cannot be centred: the confiner keeps the edge out", () => {
    const p = build([{ shot: "tour", targets: ["corner"], hold: 1, move: 0.5, fit: 0.4 }]);
    const s = at(p, 1.2), x = (1850 - s.cx) * s.z + W / 2;
    expect(x).toBeGreaterThan(W / 2 + W * 0.01); expect(s.cx + W / (2 * s.z)).toBeLessThanOrEqual(W + 1e-9);
  });
  it("pan keeps the zoom and trace follows a path", () => {
    const p = build([{ shot: "pan", by: [300, 0], dur: 1, ease: "linear" }]);
    near(at(p, 1).cx, W / 2);                                                  // z = 1: the confiner holds it at the centre
    const q = build([{ shot: "zoom-in", to: "a", fit: 0.5, dur: 1 }, { shot: "pan", by: [100, 50], dur: 1, ease: "linear", confine: false }]);
    near(at(q, 2).cx, at(q, 1).cx + 100); near(at(q, 2).z, at(q, 1).z);
    const tr = C.build(JSON.stringify([{ shot: "trace", along: "a", dur: 2, ease: "linear", zoom: 2, confine: false }]), { W, H, seed: 7, env: env({ pathPoint: (_: string, f: number) => ({ x: 100 + 1000 * f, y: 500 }) }) });
    const s = C.solve(tr, env({ pathPoint: (_: string, f: number) => ({ x: 100 + 1000 * f, y: 500 }) }), 1).state;
    near(s.cx, 600); near(s.cy, 500); near(s.z, 2);
  });
  it("orbit sweeps a yaw and leaves the frame unconfined", () => {
    const p = build([{ shot: "orbit", to: "a", yaw: [-20, 20], dur: 2, ease: "linear", blend: "cut" }]);
    near(at(p, 1).yaw, 0, 1e-9); near(at(p, 2).yaw, 20);
    expect(C.css(C.solve(p, env(), 1.5), 0, 0)).toMatch(/^matrix3d\(/);
  });
  it("ken-burns drifts and zooms slowly over a still", () => {
    const p = build([{ shot: "ken-burns", to: "photo", dur: 6, ease: "linear", fit: 1 }]);
    near(at(p, 0).z, 1.1); near(at(p, 6).z, 1.25); expect(at(p, 6).cx).toBeGreaterThan(at(p, 0).cx);
  });
  it("whip blurs in the middle and lands on the target", () => {
    const p = build([{ shot: "zoom-in", to: "a", fit: 0.4, dur: 1 }, { shot: "whip", to: "b", fit: 0.4, dur: 0.4 }]);
    expect(C.solve(p, env(), 1.2).blur).toBeGreaterThan(5);
    near(C.solve(p, env(), 1.4).blur, 0); near(at(p, 1.4).cx, 1160, 1e-6);
  });
  it("cut and blend styles", () => {
    const base = { shot: "reveal", from: "a", to: "b", fit: 0.4, dur: 1, ease: "linear", confine: false };
    const cut = build([{ shot: "zoom-in", to: "city", fit: 0.4, dur: 1 }, { ...base, blend: "cut" }]);
    near(at(cut, 1).cx, box("a").x + 160, 1e-6);                                   // jumps to the start of the reveal
    const soft = build([{ shot: "zoom-in", to: "city", fit: 0.4, dur: 1 }, { ...base, blend: "ease-in-out", blendDur: 0.5 }]);
    near(at(soft, 1).cx, 1124, 1e-6);                                              // starts where the last shot ended
    expect(Math.abs(at(soft, 1.01).cx - 1124)).toBeLessThan(5);                    // and eases away from it
    for (const s of ["cut", "ease-in-out", "ease-in", "ease-out", "hard-in", "hard-out", "linear"]) { const f = C.ease(s); near(f(0), 0); near(f(1), 1); }
  });
  it("feel sets the default ease, and every number can be overridden", () => {
    const z = (feel: string, extra = {}) => at(build([{ shot: "zoom-in", to: "a", fit: 0.5, dur: 2, feel, ...extra }]), 0.5).z;
    expect(z("dramatic")).toBeLessThan(z("calm"));                       // expo.inOut starts slower than sine.inOut
    expect(z("calm", { ease: "linear" })).toBeCloseTo(Math.pow(3, 0.25), 9);
    const firm = build([{ shot: "zoom-in", to: "a", fit: 0.5, dur: 2, feel: "firm", confine: false }]);
    expect(Math.max(...[1.2, 1.4, 1.6, 1.8].map((t) => at(firm, t).z))).toBeGreaterThan(3);      // firm overshoots...
    near(at(firm, 2).z, 3);                                                                       // ...and lands on the target
    const none = build([{ shot: "zoom-in", to: "a", fit: 0.5, dur: 2, feel: "firm", overshoot: 0, confine: false }]);
    expect(Math.max(...[1.2, 1.4, 1.6, 1.8].map((t) => at(none, t).z))).toBeLessThanOrEqual(3 + 1e-9);
  });
});

describe("seeded shake and handheld", () => {
  const grid = (p: any) => { const o: number[] = []; for (let i = 0; i <= 60; i++) { const v = C.solve(p, env(), i / 30).shake; o.push(v.dx, v.dy, v.rot); } return o; };
  it("is reproducible for the same seed and differs for another", () => {
    const a = build([{ shot: "shake", at: 0.2, preset: "bump" }]), b = build([{ shot: "shake", at: 0.2, preset: "bump" }]);
    expect(grid(a)).toEqual(grid(b));
    const other = C.build(JSON.stringify([{ shot: "shake", at: 0.2, preset: "bump" }]), { W, H, seed: 8, env: env() });
    expect(grid(other)).not.toEqual(grid(a));
    expect(grid(build([{ shot: "shake", at: 0.2, preset: "bump", seed: 3 }]))).not.toEqual(grid(a));
  });
  it("is a function of time only, in any evaluation order", () => {
    const p = build([{ shot: "zoom-in", to: "a", dur: 1 }, { shot: "shake", at: 0.5, preset: "rumble" }], { damping: 0.2 });
    const ts = [1.1, 0.2, 0.7, 0.45, 2, 0.9, 0.7], first = ts.map((t) => C.css(C.solve(p, env(), t), 0, 0));
    const fresh = ts.map((t) => C.css(C.solve(build([{ shot: "zoom-in", to: "a", dur: 1 }, { shot: "shake", at: 0.5, preset: "rumble" }], { damping: 0.2 }), env(), t), 0, 0));
    expect(first).toEqual(fresh);
  });
  it("presets: bump decays to nothing, recoil pushes along its direction, nothing outside the window", () => {
    const bump = build([{ shot: "shake", at: 1, preset: "bump" }]);
    expect(C.overlayAt(bump.overlays[0], 0.9)).toBeNull(); expect(C.overlayAt(bump.overlays[0], 1.6)).toBeNull();
    const m = (t: number) => Math.hypot(C.overlayAt(bump.overlays[0], t).dx, C.overlayAt(bump.overlays[0], t).dy);
    expect(m(1.0)).toBeGreaterThan(0); expect(m(1.49)).toBeLessThan(m(1.02) / 2);
    const rec = build([{ shot: "shake", at: 0, preset: "recoil", dir: [1, 0] }]);
    expect(C.overlayAt(rec.overlays[0], 0.1).dx).toBeGreaterThan(10);
    near(C.solve(bump, env(), 3).shake.dx, 0);
  });
  it("wiggle parameters: amp bounds the offset, octaves and ampMult are accepted", () => {
    const p = build([{ shot: "shake", at: 0, dur: 2, freq: 5, amp: 10, rot: 0, octaves: 3, ampMult: 0.5, blendIn: 0, blendOut: 0 }]);
    let peak = 0; for (let i = 0; i <= 60; i++) peak = Math.max(peak, Math.abs(C.overlayAt(p.overlays[0], i / 30).dx));
    expect(peak).toBeGreaterThan(1); expect(peak).toBeLessThanOrEqual(10);
  });
  it("seeded value noise stays in [-1, 1] and is continuous", () => {
    let prev = C.fbm(1, 0, 2, 0.5);
    for (let i = 1; i < 2000; i++) { const v = C.fbm(1, i / 100, 2, 0.5); expect(Math.abs(v)).toBeLessThanOrEqual(1); expect(Math.abs(v - prev)).toBeLessThan(0.2); prev = v; }
  });
  it("a handheld feel adds noise only while its shot runs, and handheld is off unless declared", () => {
    const p = build([{ shot: "zoom-in", to: "a", dur: 2, feel: "handheld" }]);
    expect(Math.abs(C.solve(p, env(), 1).shake.dx) + Math.abs(C.solve(p, env(), 1).shake.dy)).toBeGreaterThan(0);
    near(C.solve(p, env(), 5).shake.dx, 0);
    const plain = build([{ shot: "zoom-in", to: "a", dur: 2 }]);
    expect(plain.overlays.length).toBe(0);
  });
});

describe("hold: auto", () => {
  it("holds at least max(0.8 s, characters / 15) on each stop", () => {
    expect(C.holdFor(0)).toBe(0.8); expect(C.holdFor(12)).toBe(0.8); expect(C.holdFor(30)).toBe(2); expect(C.holdFor(150)).toBe(10);
    const p = build([{ shot: "tour", targets: ["a", "b", "c"], hold: "auto", move: 1 }]);
    const s = p.shots[0];
    expect(Array.from(s.hold)).toEqual([2, 0.8, 8]);                       // 30, 3 and 120 characters
    near(s.dur, 3 + 2 + 0.8 + 8);
    expect(Array.from(s.starts)).toEqual([0, 3, 4.8]);
  });
  it("auto is the default, a group stop adds its text, and dur only ever lengthens the last hold", () => {
    const p = build([{ shot: "tour", targets: [["a", "b"], "c"], move: 0.5 }]);
    expect(Array.from(p.shots[0].hold)).toEqual([2.2, 8]);
    const long = build([{ shot: "tour", targets: ["a", "b"], hold: "auto", move: 1, dur: 20 }]);
    near(long.shots[0].dur, 20); near(long.shots[0].hold[1], 20 - 1 - 2 - 1);
    const even = build([{ shot: "tour", targets: ["a", "b"], move: 1, dur: 6 }]);   // no hold given: dur is split
    expect(Array.from(even.shots[0].hold)).toEqual([2, 2]);
  });
});

describe("typed errors", () => {
  it("unknown target, bad shot and overlapping shots have their own codes", () => {
    expect(code(() => build([{ shot: "zoom-in", to: "#nope" }]))).toBe("E_CAMERA_UNKNOWN_TARGET");
    expect(code(() => build([{ shot: "tour", targets: ["a", "ghost"] }]))).toBe("E_CAMERA_UNKNOWN_TARGET");
    expect(code(() => build([{ shot: "fly", to: "a" }]))).toBe("E_CAMERA_BAD_SHOT");
    expect(code(() => build([{ shot: "zoom-in", to: "a", speed: 3 }]))).toBe("E_CAMERA_BAD_SHOT");
    expect(code(() => build([{ shot: "reveal", to: "a" }]))).toBe("E_CAMERA_BAD_SHOT");
    expect(code(() => build([{ shot: "zoom-in", to: "a", ease: "wobble" }]))).toBe("E_CAMERA_BAD_SHOT");
    expect(code(() => build([{ shot: "shake", preset: "quake" }]))).toBe("E_CAMERA_BAD_SHOT");
    expect(code(() => C.build("{not json", { W, H, seed: 1, env: env() }))).toBe("E_CAMERA_BAD_SHOT");
    expect(code(() => build([{ shot: "zoom-in", to: "a", dur: 2 }, { shot: "pan", to: "b", at: 1, dur: 2 }]))).toBe("E_CAMERA_OVERLAP");
    expect(code(() => build([{ shot: "zoom-in", to: "a", dur: 2 }, { shot: "pan", to: "b", at: 2, dur: 2 }]))).toBe("none");
  });
  it("a shake or parallax may overlap a shot", () => {
    expect(code(() => build([{ shot: "zoom-in", to: "a", dur: 2 }, { shot: "shake", at: 1 }, { shot: "parallax" }]))).toBe("none");
  });
  it("a missing box fails the frame with the unknown-target code", () => {
    const p = build([{ shot: "zoom-in", to: "a", dur: 1 }]);
    expect(code(() => C.solve(p, { rect: () => { throw new C.CamErr("E_CAMERA_UNKNOWN_TARGET", "gone", "a"); } }, 0.5))).toBe("E_CAMERA_UNKNOWN_TARGET");
  });
});

describe("parallax and the matrix", () => {
  it("parallax reports the pan that layers scale by their depth", () => {
    const p = build([{ shot: "zoom-in", to: "b", fit: 0.4, dur: 1 }, { shot: "parallax", strength: 0.25 }]);
    const r = C.solve(p, env(), 1);
    near(r.parallax.k, 0.25); near(r.parallax.dx, at(p, 1).cx - W / 2);
    expect(C.solve(build([{ shot: "zoom-in", to: "b", dur: 1 }]), env(), 1).parallax).toBeNull();
  });
  it("the identity camera is the identity transform, and a frame is a pure function of its time", () => {
    const p = build([]);
    expect(C.css(C.solve(p, env(), 0), 0, 0)).toBe("matrix(1,0,0,1,0,0)");
    const q = build([{ shot: "zoom-in", to: "a", fit: 0.5, dur: 2, ease: "linear", confine: false }]);
    const m = C.css(C.solve(q, env(), 2), 0, 0);       // scale 3 about the target centre (360, 290) put at (960, 540)
    expect(m).toBe(`matrix(3,0,0,3,${960 - 3 * 360},${540 - 3 * 290})`);
  });
  it("is stable: 300 random seeks equal the sequential solve", () => {
    const shots = [{ shot: "earth-zoom", from: "globe", to: "city", fit: 0.3, dur: 2 }, { shot: "tour", targets: ["a", "b"], hold: "auto" }, { shot: "zoom-through", to: "c", dur: 1 }, { shot: "shake", at: 3, preset: "bump" }];
    const p = build(shots, { damping: 0.1 });
    const seq: string[] = []; for (let f = 0; f < 300; f++) seq.push(C.css(C.solve(p, env(), f / 30), 3, 4));
    let s = 12345; const rnd = () => { s = (Math.imul(s, 1664525) + 1013904223) >>> 0; return s / 4294967296; };
    for (let i = 0; i < 300; i++) { const f = Math.floor(rnd() * 300); expect(C.css(C.solve(p, env(), f / 30), 3, 4)).toBe(seq[f]); }
  });
});

describe("describe (the plan as data for mosio inspect)", () => {
  const desc = (shots: unknown, head: Record<string, unknown> = {}) => C.describe(build(shots, head), env());
  it("lists the main shots with their framing, and the rest of a tour stop as a hold", () => {
    const d = desc([{ shot: "tour", targets: ["#a", "#b", "#c"], move: 1, hold: "auto", fit: 0.5 }]);
    expect(d.w).toBe(W); expect(d.sw).toBe(W);
    expect(d.mains).toHaveLength(1);
    expect(d.mains[0]).toMatchObject({ index: 0, kind: "tour", at: 0, confine: true, fit: 0.5, offset: [0, 0] });
    // stops: 30, 3 and 120 characters: holds of 2 s, 0.8 s and 8 s after a 1 s move each
    expect(d.holds.map((h: any) => [h.stop, h.from, h.to, h.chars])).toEqual([[0, 1, 3, 30], [1, 4, 4.8, 3], [2, 5.8, 13.8, 120]]);
    expect(d.holds[0].ids).toEqual(["a"]);
  });
  it("holds a single-target shot on its target until the next shot, or to the end of the scene", () => {
    const d = desc([{ shot: "zoom-in", to: "a", dur: 1 }, { shot: "zoom-out", to: "b", at: 3, dur: 1 }]);
    expect(d.holds.map((h: any) => [h.shot, h.from, h.to])).toEqual([[0, 1, 3], [1, 4, null]]);
    // no hold on a pan by an offset, a whip or a shot aimed at the whole stage
    expect(desc([{ shot: "pan", by: [100, 0] }, { shot: "whip", to: "a" }, { shot: "zoom-out" }]).holds).toEqual([]);
  });
  it("reports shakes, parallax and the confiner per shot", () => {
    const d = desc([{ shot: "zoom-in", to: "a", dur: 1, confine: false }, { shot: "shake", at: 1, preset: "bump" }, { shot: "shake", at: 2, dur: 1.5 }, { shot: "parallax", strength: 0.4 }]);
    expect(d.mains[0].confine).toBe(false);
    expect(d.shakes.map((s: any) => [s.index, s.at, s.dur])).toEqual([[1, 1, 0.5], [2, 2, 1.5]]);
    expect(d.parallax).toEqual([{ index: 3, at: 0, dur: null, strength: 0.4 }]);
  });
  it("is plain JSON (no Infinity, no functions)", () => {
    const d = desc([{ shot: "zoom-in", to: "a" }, { shot: "handheld" }, { shot: "parallax" }]);
    expect(JSON.parse(JSON.stringify(d))).toEqual(d);
  });
});
