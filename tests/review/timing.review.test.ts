/**
 * Independent review: timing correctness across broadcast rates, long durations, invalid inputs, clock behaviour,
 * and layout parity with the REAL Core planner (`mosio plan`, gated on MOSIO_BIN).
 * Property style with a seeded PRNG (no new dependency): thousands of cases per rate, reproducible.
 */
import { describe, expect, it } from "vitest";
import { execFileSync } from "node:child_process";
import { cpSync, mkdtempSync, readFileSync, readdirSync, existsSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import {
  formatTimecode, frameToMicros, frameToSeconds, layoutTimeline, tracksEnd, mediaSeekSeconds, parseTimecode, rational, rescaleFrame, resolveFrame, secondsToFrame,
  type CoreManifest, type FrameRate,
} from "@mosio/protocol";
import { PlaybackClock, type ClockEnv } from "@mosio/player/clock.ts";

const RATES: [string, FrameRate][] = [
  ["23.976", rational(24000, 1001)], ["24", rational(24)], ["25", rational(25)], ["29.97", rational(30000, 1001)],
  ["30", rational(30)], ["50", rational(50)], ["59.94", rational(60000, 1001)], ["60", rational(60)],
];
let seed = 0x5eed;
const rnd = () => ((seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0), seed / 2 ** 32);
const H24 = (r: FrameRate) => Math.floor((24 * 3600 * r.num) / r.den);

describe.each(RATES)("rate %s", (_n, r) => {
  it("frame → seconds → frame round-trips for 20k random frames up to 24 h", () => {
    for (let i = 0; i < 20_000; i++) {
      const f = Math.floor(rnd() * H24(r));
      expect(secondsToFrame(frameToSeconds(f, r), r)).toBe(f);
      expect(secondsToFrame(mediaSeekSeconds(f, r), r)).toBe(f);
    }
  });
  it("time just before the next frame boundary stays in the current frame; at the boundary it advances", () => {
    for (let i = 0; i < 5_000; i++) {
      const f = Math.floor(rnd() * H24(r));
      const next = frameToSeconds(f + 1, r);
      expect(secondsToFrame(next - 1e-4, r)).toBe(f); // 0.1 ms before the boundary
      expect(secondsToFrame(next, r)).toBe(f + 1);
    }
  });
  it("exact integer microseconds are monotonic and match the rational definition", () => {
    for (let i = 0; i < 2_000; i++) {
      const f = Math.floor(rnd() * H24(r));
      const us = frameToMicros(f, r);
      expect(us).toBe((BigInt(f) * BigInt(r.den) * 1_000_000n) / BigInt(r.num));
      expect(frameToMicros(f + 1, r) > us).toBe(true);
    }
  });
  it("repeated conversions do not accumulate error (10k round trips of one value)", () => {
    let f = H24(r) - 7;
    for (let i = 0; i < 10_000; i++) f = secondsToFrame(frameToSeconds(f, r), r);
    expect(f).toBe(H24(r) - 7);
  });
  it("timecode round-trips (non-drop, nominal fps)", () => {
    for (let i = 0; i < 2_000; i++) {
      const f = Math.floor(rnd() * H24(r));
      expect(parseTimecode(formatTimecode(f, r), r)).toBe(f);
    }
  });
});

describe("invalid inputs", () => {
  const r = rational(30);
  // NaN / ±∞ are rejected; negative times clamp to frame 0
  it("secondsToFrame rejects NaN / Infinity and clamps negative times to frame 0", () => {
    expect(() => secondsToFrame(Number.NaN, r)).toThrow(/E_FRAME/);
    expect(() => secondsToFrame(Number.POSITIVE_INFINITY, r)).toThrow(/E_FRAME/);
    expect(() => secondsToFrame(Number.NEGATIVE_INFINITY, r)).toThrow(/E_FRAME/);
    expect(secondsToFrame(-5, r)).toBe(0);
  });
  // rejected
  it("frameToSeconds rejects negative / fractional frames", () => {
    expect(() => frameToSeconds(-1, r)).toThrow();
    expect(() => frameToSeconds(1.5, r)).toThrow();
  });
  // rejected
  it("rescaleFrame rejects fractional frames with E_FRAME", () => {
    expect(() => rescaleFrame(1.5, r, rational(60))).toThrow(/E_FRAME/);
  });
  it("rational() rejects non-integer and zero rates", () => {
    expect(() => rational(29.97)).toThrow(/E_RATE/);
    expect(() => rational(30, 0)).toThrow(/E_RATE/);
  });
});

describe("PlaybackClock (fake time)", () => {
  const env = () => {
    let now = 0;
    const cbs = new Map<number, (t: number) => void>();
    let id = 0;
    const e: ClockEnv & { advance(ms: number, step?: number): void } = {
      now: () => now,
      raf: (cb) => (cbs.set(++id, cb), id),
      caf: (i) => void cbs.delete(i),
      advance(ms, step = 16.667) {
        const end = now + ms;
        while (now < end) {
          now = Math.min(end, now + step);
          const run = [...cbs.values()];
          cbs.clear();
          run.forEach((cb) => cb(now));
        }
      },
    };
    return e;
  };
  it.each(RATES)("no drift over 10 hours of uneven ticks at %s", (_n, r) => {
    const e = env();
    const c = new PlaybackClock(e);
    c.rate = r;
    c.totalFrames = Number.MAX_SAFE_INTEGER;
    c.play();
    let t = 0;
    for (let i = 0; i < 36_000; i++) {
      const step = 1000 * (0.5 + rnd()); // 0.5–1.5 s steps, jittered
      e.advance(step, step);
      t += step;
    }
    expect(c.position).toBe(Math.floor((t * r.num) / (1000 * r.den) + 1e-7));
  });
  it("speed change mid-play continues from the current frame (no jump)", () => {
    const e = env();
    const c = new PlaybackClock(e);
    c.totalFrames = 10_000;
    c.play();
    e.advance(1000);
    expect(c.position).toBe(30);
    c.setSpeed(2);
    e.advance(500);
    expect(c.position).toBe(60);
    c.setSpeed(0.5);
    e.advance(2000);
    expect(c.position).toBe(90);
  });
  // Loop phase: wraps keep the fractional phase (an earlier clock drifted 9 frames over 1000 loops of 0.5 s).
  it("looping a range never shows a frame outside it and stays phase-locked over 1000 loops", () => {
    const e = env();
    const c = new PlaybackClock(e);
    c.totalFrames = 1000;
    c.range = { start: 30, end: 45 };
    c.loop = true;
    c.seek(30);
    const seen: number[] = [];
    c.onTick((f) => seen.push(f));
    c.play();
    e.advance(1000 * 15 / 30 * 1000, 7.3); // 1000 loops of 0.5 s, odd tick size
    expect(seen.every((f) => f >= 30 && f < 45)).toBe(true); // this part holds (checked separately below)
    // after exactly 1000 loops the phase should be back at the range start (±1 frame of tick quantisation)
    expect(Math.abs(c.position - 30)).toBeLessThanOrEqual(1);
  });
  it("looping never shows a frame outside the range over 200 s of odd-sized ticks", () => {
    const e = env();
    const c = new PlaybackClock(e);
    c.totalFrames = 1000;
    c.range = { start: 30, end: 45 };
    c.loop = true;
    c.seek(30);
    const seen: number[] = [];
    c.onTick((f) => seen.push(f));
    c.play();
    e.advance(200_000, 7.3);
    expect(seen.length).toBeGreaterThan(1000);
    expect(seen.every((f) => f >= 30 && f < 45)).toBe(true);
  });
  it("without loop, playback stops on the last frame of the range (not one past it)", () => {
    const e = env();
    const c = new PlaybackClock(e);
    c.totalFrames = 100;
    c.play();
    e.advance(10_000);
    expect(c.isPlaying).toBe(false);
    expect(c.position).toBe(99);
  });
  it("rapid random seeking always lands exactly and clamps to [0, total-1]", () => {
    const c = new PlaybackClock(env());
    c.totalFrames = 1800;
    for (let i = 0; i < 10_000; i++) {
      const f = Math.floor(rnd() * 4000) - 1000;
      c.seek(f);
      expect(c.position).toBe(Math.max(0, Math.min(1799, f)));
    }
  });
});

const BIN = process.env.MOSIO_BIN;
const ROOT = resolve(import.meta.dirname, "../..");
describe.skipIf(!BIN)("layout parity with the real Core planner (mosio plan)", () => {
  const fixtures: string[] = [];
  const walk = (d: string) => {
    if (existsSync(join(d, "mosio.json"))) fixtures.push(d);
    for (const e of readdirSync(d, { withFileTypes: true })) if (e.isDirectory() && e.name !== "assets" && e.name !== ".mosio") walk(join(d, e.name));
  };
  walk(join(ROOT, "fixtures"));
  it.each(fixtures.map((f) => [f.replace(ROOT + "/", ""), f]))("%s: total frames and per-unit frames agree", (_n, dir) => {
    const m = JSON.parse(readFileSync(join(dir, "mosio.json"), "utf8")) as CoreManifest;
    const tmp = mkdtempSync(join(tmpdir(), "plan-"));
    cpSync(dir, tmp, { recursive: true });
    let plan: { mode?: string; total_frames: number; units: { id: string; frames: number }[] };
    try {
      plan = JSON.parse(execFileSync(BIN!, ["--lock", join(ROOT, "toolchain.lock.json"), "plan", tmp], { encoding: "utf8", stdio: ["ignore", "pipe", "pipe"] }));
    } catch (e) {
      const out = String((e as { stdout?: string }).stdout ?? "");
      if (/E_SCENE_FRAMES|E_ASSET|E_UNDECLARED|E_MANIFEST|E_BSCENE_/.test(out)) return; // fixture intentionally invalid
      if (/E_CAPABILITY_UNAVAILABLE/.test(out)) return; // needs hardware this runner lacks (renderer.webgl gpu)
      throw e;
    }
    // media tracks extend the timeline (Core project.rs total_frames = max(scene program, tracks end))
    const L = layoutTimeline(m.scenes, m.transitions ?? [], tracksEnd(m.tracks));
    expect(plan.total_frames).toBe(L.totalFrames);
    if (plan.mode === "hybrid") {
      // hybrid plans are cut into composite/stream-copy WINDOWS, not scene bodies and transitions: the scene-program
      // unit checks below do not apply; the total and the clamp at the end must still match the Core
      expect(resolveFrame(L, L.totalFrames + 50).frame).toBe(L.totalFrames - 1);
      return;
    }
    for (const u of plan.units) {
      if (u.id.startsWith("body:")) {
        const s = L.scenes.find((x) => `body:${x.id}` === u.id)!;
        const tin = L.transitions.find((t) => t.to === s.id)?.frames ?? 0;
        const tout = L.transitions.find((t) => t.from === s.id)?.frames ?? 0;
        expect(u.frames, u.id).toBe(s.frames - tin - tout);
      } else {
        const t = L.transitions.find((x) => `transition:${x.from}>${x.to}` === u.id)!;
        expect(u.frames, u.id).toBe(t.frames);
      }
    }
    // every global frame is covered by exactly body frames + transition frames, in timeline order
    const sum = plan.units.reduce((a, u) => a + u.frames, 0);
    expect(sum).toBe(L.totalFrames);
    expect(resolveFrame(L, L.totalFrames + 50).frame).toBe(L.totalFrames - 1);
  });
});
