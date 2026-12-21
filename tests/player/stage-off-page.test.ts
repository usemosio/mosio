// @vitest-environment jsdom
/**
 * Compare replaces the Review's stage for a while: the Player's root (and every scene iframe in it) leaves the page, and
 * the browser discards those documents. That used to read as hung scenes: pings to a discarded document never come
 * back, so after 4 s the watchdog flagged E_PREVIEW_HUNG ("scene problem stopped responding (watchdog)") on a scene
 * that was fine, and the error stayed when the person closed Compare. Meanwhile Compare kept seeking the main Player,
 * which built more documents into the detached stage that could never load.
 *
 * Now a scene document that left the page is dropped as cancelled (never hung), and the Player holds the frame asked for
 * while its stage is away and draws it once the stage is back.
 */
import { beforeAll, describe, expect, it } from "vitest";
import { LiveHtmlProvider } from "../../packages/player/src/providers/live-html.ts";
import { Player } from "../../packages/player/src/player.ts";

/* eslint-disable @typescript-eslint/no-explicit-any */
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

beforeAll(() => {
  (globalThis as any).ResizeObserver ??= class {
    observe() {}
    unobserve() {}
    disconnect() {}
  };
});

describe("a scene document taken off the page", () => {
  it("is dropped as cancelled, not reported as a hung scene", async () => {
    const snapshot: any = {
      composition: { rate: { num: 30, den: 1 }, total_frames: 300, width: 320, height: 180, background: "#000000" },
      scenes: [{ id: "problem", src: "scenes/02-problem.html", frames: 300 }],
      transitions: [],
      audio: [],
    };
    const stage = document.createElement("div");
    const layer = document.createElement("div");
    stage.appendChild(layer);
    document.body.appendChild(stage);
    const runtime: any = {
      supports: () => false,
      subscribe: () => () => {},
      call: async () => ({ url: "about:srcdoc?mosio_nonce=abc", origin: "null", srcdoc: "<html></html>", config: { timeout_ms: 5000 } }),
    };
    const diagnostics: string[] = [];
    const provider = new LiveHtmlProvider({ media: false });
    provider.attach(layer);
    await provider.load({ runtime, projectId: "p", revisionId: null, snapshot, diagnostic: (d) => diagnostics.push(d.code) });

    const first = provider.present(10, { playing: false });
    await sleep(5);
    const iframe = layer.querySelector("iframe")!;
    // like a browser: a document answers only while its iframe is on the page (a detached iframe has no document)
    (iframe.contentWindow as any).postMessage = (_d: unknown, _o: unknown, ports: MessagePort[]) => {
      ports[0]!.onmessage = (m) => iframe.isConnected && ports[0]!.postMessage({ id: m.data.id, ok: true, result: { ok: true } });
    };
    window.dispatchEvent(new MessageEvent("message", { source: iframe.contentWindow as any, origin: "null", data: { mosio: "preview-hello", nonce: "abc" } }));
    expect(await first).toEqual({ ok: true, frame: 10 });

    // Compare opens: the stage leaves the page, and a seek arrives for the scene while it is away
    stage.remove();
    const during = provider.present(20, { playing: false });
    await sleep(5500); // past the 4 s watchdog grace
    const r = await during;
    expect(r.error).toBeUndefined();
    expect(r.stale).toBe(true);
    expect(diagnostics).not.toContain("E_PREVIEW_HUNG");
    // the discarded document is out of the stage: putting the stage back does not load it again only to drop it
    expect(layer.querySelector("iframe")).toBeNull();
    provider.dispose?.();
  }, 15_000);
});

class FakeProvider {
  readonly kind = "live-html" as const;
  readonly capabilities: any = { exact: false, frameAccurateSeek: true, realtimePlayback: true, audio: false, elementPicking: false, elementBoxes: false, sourceMapping: "none", screenshot: false, transitions: "none", hotReload: true, clock: "player", limitations: [] };
  presents: number[] = [];
  attach() {}
  async load() {}
  async present(frame: number) {
    this.presents.push(frame);
    return { ok: true, frame };
  }
  dispose() {}
}

describe("a Player whose stage is off the page", () => {
  it("holds the frame asked for meanwhile and draws it when the stage is back", async () => {
    const provider = new FakeProvider();
    const runtime: any = { call: async () => ({ composition: { rate: { num: 30, den: 1 }, total_frames: 600, width: 320, height: 180, background: "#000000" }, scenes: [], audio: [] }), supports: () => false, subscribe: () => () => {} };
    const host = document.createElement("div");
    document.body.appendChild(host);
    const player = new Player(host, { provider: provider as any, audio: false, autoReload: false });
    await player.load({ runtime, projectId: "p" });
    await sleep(0);
    expect(player.presented.get()).toBe(0);

    player.root.remove(); // the stage unmounted (Compare)
    player.seek(127); // Compare keeps the main Player on its frame
    await sleep(0);
    expect(provider.presents).not.toContain(127);

    host.appendChild(player.root); // Compare closed: the stage mounts the Player again
    player.unpark();
    await sleep(0);
    expect(provider.presents.at(-1)).toBe(127);
    expect(player.presented.get()).toBe(127);
    player.dispose();
  });

  it("draws the frame on screen again when the stage comes back, even if no other frame was asked for", async () => {
    // Compare shows the same frame as the Review: the main Player is not asked for another one, but its scene documents
    // were discarded with the stage, so the Review came back black until something seeked
    const provider = new FakeProvider();
    const runtime: any = { call: async () => ({ composition: { rate: { num: 30, den: 1 }, total_frames: 600, width: 320, height: 180, background: "#000000" }, scenes: [], audio: [] }), supports: () => false, subscribe: () => () => {} };
    const host = document.createElement("div");
    document.body.appendChild(host);
    const player = new Player(host, { provider: provider as any, audio: false, autoReload: false });
    await player.load({ runtime, projectId: "p" });
    player.seek(127);
    await sleep(0);
    expect(player.presented.get()).toBe(127);
    const before = provider.presents.length;

    player.root.remove(); // the stage unmounts (PlayerStage's cleanup)
    player.park();
    host.appendChild(player.root);
    player.unpark();
    await sleep(0);
    expect(provider.presents.length).toBe(before + 1);
    expect(provider.presents.at(-1)).toBe(127);
    player.dispose();
  });

  it("built on a detached element (headless) presents as before", async () => {
    const provider = new FakeProvider();
    const runtime: any = { call: async () => ({ composition: { rate: { num: 30, den: 1 }, total_frames: 600, width: 320, height: 180, background: "#000000" }, scenes: [], audio: [] }), supports: () => false, subscribe: () => () => {} };
    const player = new Player(document.createElement("div"), { provider: provider as any, audio: false, autoReload: false });
    await player.load({ runtime, projectId: "p" });
    player.seek(42);
    await sleep(0);
    expect(player.presented.get()).toBe(42);
    player.dispose();
  });
});
