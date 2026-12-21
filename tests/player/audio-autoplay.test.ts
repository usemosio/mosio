/**
 * Blocked autoplay with a fake AudioContext: Playwright's Chromium could not be made to hold a context "suspended" (E2B
 * evidence), so the blocked-autoplay path is exercised here at unit level.
 *   - while the context is suspended, positionSec() is null (the clock falls back to wall time: the picture is not frozen)
 *     and `blocked` is true;
 *   - when the context starts running during playback, onResumed fires (the Player restarts the sources at the
 *     current frame) and the heard position is followed again.
 */
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { AudioEngine } from "../../packages/player/src/audio.ts";

/* eslint-disable @typescript-eslint/no-explicit-any */
class FakeParam {
  value = 1;
}
class FakeNode {
  gain = new FakeParam();
  playbackRate = new FakeParam();
  buffer: unknown = null;
  onended: (() => void) | null = null;
  started: unknown[] = [];
  connect(n: unknown) {
    return n;
  }
  disconnect() {}
  start(...a: unknown[]) {
    this.started.push(a);
  }
  stop() {}
}
class FakeAudioContext {
  static last: FakeAudioContext | null = null;
  state: "suspended" | "running" | "closed" = "suspended";
  currentTime = 0;
  outputLatency = 0.02;
  baseLatency = 0.01;
  destination = new FakeNode();
  onstatechange: (() => void) | null = null;
  resumes = 0;
  constructor() {
    FakeAudioContext.last = this;
  }
  createGain() {
    return new FakeNode();
  }
  createBufferSource() {
    return new FakeNode();
  }
  async decodeAudioData() {
    return { duration: 10 } as unknown as AudioBuffer;
  }
  async resume() {
    this.resumes++; // the autoplay policy keeps it suspended: nothing changes without a gesture
  }
  async close() {
    this.state = "closed";
  }
  getOutputTimestamp() {
    return { contextTime: this.currentTime, performanceTime: performance.now() };
  }
  /** test helper: the browser lets the context run (user gesture) */
  unblock() {
    this.state = "running";
    this.onstatechange?.();
  }
}

const snap = {
  composition: { rate: { num: 30, den: 1 } },
  audio: [{ id: "music", src: "assets/music.wav", start_frame: 0, gain_db: 0 }],
  assets: [{ path: "assets/music.wav", url: "http://media.test/music.wav" }],
} as any;

describe("blocked autoplay with a fake AudioContext", () => {
  const saved: Record<string, unknown> = {};
  beforeEach(() => {
    saved.AudioContext = (globalThis as any).AudioContext;
    saved.fetch = globalThis.fetch;
    (globalThis as any).AudioContext = FakeAudioContext;
    globalThis.fetch = (async () => ({ ok: true, arrayBuffer: async () => new ArrayBuffer(8) })) as any;
  });
  afterEach(() => {
    (globalThis as any).AudioContext = saved.AudioContext;
    globalThis.fetch = saved.fetch as typeof fetch;
  });

  it("suspended: no audio-master position (picture runs on wall time), reported as blocked", async () => {
    const a = new AudioEngine();
    a.load(snap);
    await a.ready;
    expect(a.hasAudio).toBe(true);
    a.play(0, 1);
    const ctx = FakeAudioContext.last!;
    expect(ctx.resumes).toBeGreaterThan(0); // it asked
    expect(ctx.state).toBe("suspended");
    expect(a.positionSec()).toBeNull(); // following a frozen context would freeze the picture
    expect(a.blocked).toBe(true);
    a.close();
  });

  it("unblocked during playback: onResumed fires and the heard position is followed again", async () => {
    const a = new AudioEngine();
    let resumed = 0;
    a.onResumed = () => {
      resumed++;
      a.play(45, 1); // what the Player does: restart at the current (wall-clock) frame
    };
    a.load(snap);
    await a.ready;
    a.play(0, 1);
    const ctx = FakeAudioContext.last!;
    ctx.unblock();
    expect(resumed).toBe(1);
    expect(a.blocked).toBe(false);
    ctx.currentTime = 5; // well past the scheduled start
    const pos = a.positionSec();
    expect(pos).not.toBeNull();
    expect(pos!).toBeGreaterThan(1.5); // anchored at frame 45 = 1.5 s, advancing with the context
    a.close();
  });

  it("not playing: unblocking does not start anything", async () => {
    const a = new AudioEngine();
    let resumed = 0;
    a.onResumed = () => resumed++;
    a.load(snap);
    await a.ready;
    FakeAudioContext.last!.unblock();
    expect(resumed).toBe(0);
    a.close();
  });
});
