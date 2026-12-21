// @vitest-environment jsdom
/**
 * Playing into a scene that is still loading holds playback at that frame (clock and sound wait, like a video
 * buffering) and plays on from there once the scene shows, instead of the clock running ahead through scenes that were
 * never on screen. Pause and seek while holding behave like a person expects.
 */
import { beforeAll, describe, expect, it } from "vitest";
import { Player } from "../../packages/player/src/player.ts";

/* eslint-disable @typescript-eslint/no-explicit-any */
const snap = (total: number): any => ({ composition: { rate: { num: 30, den: 1 }, total_frames: total, width: 320, height: 180, background: "#000000" }, scenes: [], audio: [] });

/** frames from `coldFrom` on belong to a scene that loads until `release()` */
class ColdSceneProvider {
  readonly kind = "live-html" as const;
  readonly capabilities: any = { exact: false, frameAccurateSeek: true, realtimePlayback: true, audio: false, elementPicking: false, elementBoxes: false, sourceMapping: "none", screenshot: false, transitions: "none", hotReload: true, clock: "player", limitations: [] };
  loaded = false;
  private waiters: (() => void)[] = [];
  constructor(private coldFrom: number) {}
  attach() {}
  async load() {}
  loadingScenes() {
    return this.loaded ? [] : ["cold"];
  }
  async present(frame: number) {
    if (frame >= this.coldFrom && !this.loaded) await new Promise<void>((r) => this.waiters.push(r));
    return { ok: true, frame };
  }
  release() {
    this.loaded = true;
    this.waiters.splice(0).forEach((r) => r());
  }
  dispose() {}
}

beforeAll(() => {
  (globalThis as any).ResizeObserver ??= class {
    observe() {}
    unobserve() {}
    disconnect() {}
  };
});

const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

async function ready(coldFrom: number) {
  const provider = new ColdSceneProvider(coldFrom);
  const runtime: any = { call: async () => snap(900), supports: () => false, subscribe: () => () => {} };
  const player = new Player(document.createElement("div"), { provider: provider as any, audio: false, autoReload: false });
  await player.load({ runtime, projectId: "p" });
  await sleep(0);
  expect(player.store.get().status).toBe("ready");
  return { provider, player };
}

describe("buffering holds playback at a loading scene", () => {
  it("waits at the first frame of the loading scene, then plays on from it", async () => {
    const { provider, player } = await ready(3);
    await player.play();
    await sleep(700);
    // held: still "playing" for the person, but the clock stopped where the picture is
    expect(player.store.get().playing).toBe(true);
    expect(player.store.get().buffering).toBe(true);
    const held = player.frame.get();
    expect(held).toBeLessThan(15);
    await sleep(300);
    expect(player.frame.get()).toBe(held);
    provider.release();
    await sleep(500);
    expect(player.presented.get()).toBeGreaterThanOrEqual(held);
    expect(player.frame.get()).toBeGreaterThan(held + 3);
    expect(player.store.get().playing).toBe(true);
    player.pause();
  });

  it("pause while holding stops, and play later starts from the held frame", async () => {
    const { provider, player } = await ready(3);
    await player.play();
    await sleep(600);
    const held = player.frame.get();
    player.pause();
    expect(player.store.get().playing).toBe(false);
    provider.release();
    await sleep(400);
    expect(player.frame.get()).toBe(held);
    await player.play();
    await sleep(300);
    expect(player.frame.get()).toBeGreaterThan(held);
    player.pause();
  });

  it("seek while holding holds at the new frame and plays on from there once it shows", async () => {
    const { provider, player } = await ready(3);
    await player.play();
    await sleep(600);
    player.seek(400);
    await sleep(300);
    expect(player.frame.get()).toBe(400);
    provider.release();
    await sleep(500);
    expect(player.presented.get()).toBeGreaterThanOrEqual(400);
    expect(player.frame.get()).toBeGreaterThan(403);
    player.pause();
  });
});

describe("holding never moves the playhead backwards", () => {
  const watch = (player: Player) => {
    const seen: number[] = [];
    player.frame.subscribe((f) => seen.push(f));
    return () => seen.some((f, i) => i > 0 && f < seen[i - 1]!);
  };

  it("without a readiness check (the slow-frame timer holds): the clock stops where it is, not at the held frame", async () => {
    const { provider, player } = await ready(3);
    const wentBack = watch(player);
    await player.play();
    await sleep(700);
    expect(player.store.get().buffering).toBe(true);
    provider.release();
    await sleep(400);
    player.pause();
    expect(wentBack()).toBe(false);
  });

  it("with a readiness check: holds at the first frame of the cold scene at once", async () => {
    const provider = new ColdSceneProvider(30);
    (provider as any).ready = (f: number) => f < 30 || provider.loaded;
    const runtime: any = { call: async () => snap(900), supports: () => false, subscribe: () => () => {} };
    const player = new Player(document.createElement("div"), { provider: provider as any, audio: false, autoReload: false });
    await player.load({ runtime, projectId: "p" });
    await sleep(0);
    const wentBack = watch(player);
    await player.play();
    await sleep(1600);
    // held right at the cut (a frame or two of tick slack), not 250 ms past it
    expect(player.frame.get()).toBeGreaterThanOrEqual(30);
    expect(player.frame.get()).toBeLessThan(34);
    provider.release();
    await sleep(400);
    expect(player.frame.get()).toBeGreaterThan(36);
    player.pause();
    expect(wentBack()).toBe(false);
  });
});

describe("a seek does not wait behind a scene the old frame needed", () => {
  it("asks the provider to drop that load, and shows the new frame at once", async () => {
    const provider = new ColdSceneProvider(3);
    const dropped: number[] = [];
    // dropping the cold scene's load settles the waiting frame as cancelled, as the live provider does
    (provider as any).supersede = (f: number) => {
      dropped.push(f);
      (provider as any).waiters.splice(0).forEach((r: () => void) => r());
    };
    const coldPresent = provider.present.bind(provider);
    provider.present = async (frame: number) => {
      const r = await coldPresent(frame);
      return frame >= 3 && frame < 300 && !provider.loaded ? { ok: false, frame, error: { code: "E_CANCELLED", message: "slot disposed" } } : r;
    };
    const runtime: any = { call: async () => snap(900), supports: () => false, subscribe: () => () => {} };
    const player = new Player(document.createElement("div"), { provider: provider as any, audio: false, autoReload: false });
    await player.load({ runtime, projectId: "p" });
    await sleep(0);
    // frames 300+ belong to a scene that is ready; frame 100 waits on the cold one
    (provider as any).coldFrom = 3;
    const realPresent = provider.present;
    provider.present = async (frame: number) => (frame >= 300 ? { ok: true, frame } : realPresent(frame));
    player.seek(100);
    await sleep(50);
    player.seek(500);
    await sleep(100);
    expect(dropped).toEqual([500]);
    expect(player.presented.get()).toBe(500);
  });
});
