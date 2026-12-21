// @vitest-environment jsdom
/**
 * A scene document that misses its load barrier during a load or a hot reload keeps its scene in the Player's error, so
 * the Studio's report names it (prod: E_BARRIER_TIMEOUT "main: its fonts, images or video were not ready in time" arrived
 * with no scene).
 */
import { beforeAll, describe, expect, it } from "vitest";
import { MosioError } from "@mosio/protocol";
import { Player } from "../../packages/player/src/player.ts";

/* eslint-disable @typescript-eslint/no-explicit-any */
const snap: any = { composition: { rate: { num: 30, den: 1 }, total_frames: 90, width: 320, height: 180, background: "#000000" }, scenes: [], audio: [] };
const barrier = () => new MosioError("E_BARRIER_TIMEOUT", "main: its fonts, images or video were not ready in time", { details: { sceneId: "main" } });

class FakeProvider {
  readonly kind = "live-html" as const;
  readonly capabilities: any = { exact: false, frameAccurateSeek: true, realtimePlayback: true, audio: false, elementPicking: false, elementBoxes: false, sourceMapping: "none", screenshot: false, transitions: "none", hotReload: true, clock: "player", limitations: [] };
  constructor(private failLoad: boolean) {}
  attach() {}
  async load() {
    if (this.failLoad) throw barrier();
  }
  async present(frame: number) {
    return { ok: true, frame };
  }
  async reload(): Promise<{ ms: number }> {
    throw barrier();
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

const runtime: any = { call: async () => snap, supports: () => false, subscribe: () => () => {} };
const flush = () => new Promise((r) => setTimeout(r, 0));

describe("preview error scene", () => {
  it("a load that fails on a scene names the scene", async () => {
    const player = new Player(document.createElement("div"), { provider: new FakeProvider(true) as any, audio: false, autoReload: false });
    const seen: unknown[] = [];
    player.events.on("error", (e) => seen.push(e));
    await player.load({ runtime, projectId: "p" });
    expect(player.store.get().error).toMatchObject({ code: "E_BARRIER_TIMEOUT", sceneId: "main" });
    expect(seen[0]).toMatchObject({ code: "E_BARRIER_TIMEOUT", sceneId: "main" });
    player.dispose();
  });

  it("a reload that fails on a scene names the scene", async () => {
    const player = new Player(document.createElement("div"), { provider: new FakeProvider(false) as any, audio: false, autoReload: false });
    await player.load({ runtime, projectId: "p" });
    await flush();
    await player.reload().catch(() => {});
    await flush();
    expect(player.store.get().error).toMatchObject({ code: "E_BARRIER_TIMEOUT", sceneId: "main" });
    player.dispose();
  });
});
