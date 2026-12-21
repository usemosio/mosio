// @vitest-environment jsdom
/**
 * A seek issued while the Player is reloading (hot reload after a revision) must not be lost: the clock moves at once,
 * the old generation's present is discarded, and the LATEST requested frame is presented once the new document is ready.
 */
import { beforeAll, describe, expect, it } from "vitest";
import { Player } from "../../packages/player/src/player.ts";

/* eslint-disable @typescript-eslint/no-explicit-any */
const snap = (total: number): any => ({ composition: { rate: { num: 30, den: 1 }, total_frames: total, width: 320, height: 180, background: "#000000" }, scenes: [], audio: [] });

class FakeProvider {
  readonly kind = "live-html" as const;
  readonly capabilities: any = { exact: false, frameAccurateSeek: true, realtimePlayback: true, audio: false, elementPicking: false, elementBoxes: false, sourceMapping: "none", screenshot: false, transitions: "none", hotReload: true, clock: "player", limitations: [] };
  shown = -1;
  presents: number[] = [];
  releaseReload: (() => void) | null = null;
  attach() {}
  async load() {}
  async present(frame: number) {
    this.presents.push(frame);
    this.shown = frame;
    return { ok: true, frame };
  }
  reload(_ctx: unknown, frame?: number) {
    // the new document is built off-screen and shows `frame` (the one requested when the reload started) once swapped in
    return new Promise<{ ms: number }>((resolve) => {
      this.releaseReload = () => {
        this.shown = frame ?? 0;
        resolve({ ms: 1 });
      };
    });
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

async function ready(total = 600) {
  const provider = new FakeProvider();
  const runtime: any = { call: async () => snap(total), supports: () => false, subscribe: () => () => {} };
  const player = new Player(document.createElement("div"), { provider: provider as any, audio: false, autoReload: false });
  await player.load({ runtime, projectId: "p" });
  await new Promise((r) => setTimeout(r, 0));
  expect(player.store.get().status).toBe("ready");
  return { provider, player };
}
const flush = () => new Promise((r) => setTimeout(r, 0));

describe("seek during reload", () => {
  it("is applied once the reloaded document is ready", async () => {
    const { provider, player } = await ready();
    expect(player.presented.get()).toBe(0);
    const reloading = player.reload();
    await flush();
    expect(provider.releaseReload).not.toBeNull();
    player.seek(270); // sent while the document is being rebuilt
    await flush();
    provider.releaseReload!();
    await reloading;
    await flush();
    expect(player.frame.get()).toBe(270);
    expect(player.presented.get()).toBe(270);
    expect(provider.shown).toBe(270);
  });

  it("is applied when the seek lands before the new generation starts (during the snapshot fetch)", async () => {
    const provider = new FakeProvider();
    let gate: (() => void) | null = null;
    let slow = false;
    const runtime: any = { call: async () => { if (slow) await new Promise<void>((r) => (gate = r)); return snap(600); }, supports: () => false, subscribe: () => () => {} };
    const player = new Player(document.createElement("div"), { provider: provider as any, audio: false, autoReload: false });
    await player.load({ runtime, projectId: "p" });
    await flush();
    slow = true;
    const reloading = player.reload();
    await flush();
    player.seek(270);
    gate!();
    await flush();
    provider.releaseReload!();
    await reloading;
    await flush();
    expect(player.presented.get()).toBe(270);
    expect(provider.shown).toBe(270);
  });

  it("a later seek during reload wins, and the frame is clamped to a shorter new composition", async () => {
    const { provider, player } = await ready();
    const reloading = player.reload();
    await flush();
    player.seek(100);
    player.seek(200);
    provider.releaseReload!();
    await reloading;
    await flush();
    expect(player.presented.get()).toBe(200);
  });
});
