// @vitest-environment jsdom
/**
 * Short scenes must be loaded before the playhead reaches them: playing, every scene starting within the next 6 s is
 * loaded (as many as the kept documents allow), paused only the next one; ready() tells the Player whether a frame's
 * scene document is there yet.
 */
import { describe, expect, it } from "vitest";
import { LiveHtmlProvider } from "../../packages/player/src/providers/live-html.ts";

/* eslint-disable @typescript-eslint/no-explicit-any */
const ids = ["a", "b", "c", "d", "e", "f", "g", "h"];
const snapshot: any = {
  composition: { rate: { num: 30, den: 1 }, total_frames: 30 * ids.length, width: 320, height: 180, background: "#000000" },
  scenes: ids.map((id) => ({ id, src: `scenes/${id}.html`, frames: 30 })),
  transitions: [],
  audio: [],
};
const flush = () => new Promise((r) => setTimeout(r, 5));

async function setup() {
  const layer = document.createElement("div");
  document.body.appendChild(layer);
  const asked: string[] = [];
  const runtime: any = {
    supports: () => false,
    subscribe: () => () => {},
    call: async (m: string, p: { scene_id: string }) => {
      asked.push(p.scene_id);
      await flush();
      return { url: `about:srcdoc?mosio_nonce=${p.scene_id}`, origin: "null", srcdoc: "<html></html>", config: { timeout_ms: 5000 } };
    },
  };
  const provider = new LiveHtmlProvider({ media: false });
  provider.attach(layer);
  await provider.load({ runtime, projectId: "p", revisionId: null, snapshot, diagnostic: () => {} });
  // every scene document answers at once
  const answer = async () => {
    for (let i = 0; i < 4; i++) {
      await flush();
      for (const iframe of layer.querySelectorAll("iframe")) {
        (iframe.contentWindow as any).postMessage = (_d: unknown, _o: unknown, ports: MessagePort[]) => {
          ports[0]!.onmessage = (m) => ports[0]!.postMessage({ id: m.data.id, ok: true, result: { ok: true } });
        };
        for (const n of ids) window.dispatchEvent(new MessageEvent("message", { source: iframe.contentWindow as any, origin: "null", data: { mosio: "preview-hello", nonce: n } }));
      }
    }
  };
  return { provider, asked, answer };
}

describe("live-html loads the coming scenes ahead", () => {
  it("playing: the scenes of the next 6 s, up to the kept documents minus two", async () => {
    const { provider, asked, answer } = await setup();
    const p = provider.present(0, { playing: true });
    await answer();
    expect(await p).toEqual({ ok: true, frame: 0 });
    await answer();
    expect(asked).toEqual(["a", "b", "c", "d", "e"]);
    expect(provider.ready(0)).toBe(true);
    provider.dispose?.();
  });

  it("paused: only the next scene; a scene never loaded is not ready", async () => {
    const { provider, asked, answer } = await setup();
    const p = provider.present(0, { playing: false });
    await answer();
    await p;
    await answer();
    expect(asked).toEqual(["a", "b"]);
    expect(provider.ready(30 * 5)).toBe(false);
    provider.dispose?.();
  });
});
