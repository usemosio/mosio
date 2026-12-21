// @vitest-environment jsdom
/**
 * Two presents that need the same not-yet-built scene document at once (a re-present after a DOM move racing a user seek)
 * must both wait for the one slot to attach: the later request used to get the unattached slot back and fail with
 * E_PREVIEW_UNAVAILABLE, so the Player never presented the frame it was asked for.
 */
import { describe, expect, it } from "vitest";
import { LiveHtmlProvider } from "../../packages/player/src/providers/live-html.ts";

/* eslint-disable @typescript-eslint/no-explicit-any */
const snapshot: any = {
  composition: { rate: { num: 30, den: 1 }, total_frames: 300, width: 320, height: 180, background: "#000000" },
  scenes: [{ id: "a", src: "scenes/a.html", frames: 300 }],
  transitions: [],
  audio: [],
};
const flush = () => new Promise((r) => setTimeout(r, 5));

describe("live-html concurrent slot creation", () => {
  it("both presents of a scene being built wait for it and the latest one is shown", async () => {
    const layer = document.createElement("div");
    document.body.appendChild(layer);
    const runtime: any = {
      supports: () => false,
      subscribe: () => () => {},
      call: async (m: string) => {
        if (m !== "preview.live") throw new Error(`unexpected ${m}`);
        await flush();
        return { url: "about:srcdoc?mosio_nonce=abc", origin: "null", srcdoc: "<html></html>", config: { timeout_ms: 5000 } };
      },
    };
    const provider = new LiveHtmlProvider({ media: false });
    provider.attach(layer);
    await provider.load({ runtime, projectId: "p", revisionId: null, snapshot, diagnostic: () => {} });

    const first = provider.present(10, { playing: false });
    const second = provider.present(20, { playing: false });
    await flush();
    await flush();
    const iframe = layer.querySelector("iframe")!;
    expect(iframe).toBeTruthy();
    // a minimal agent: answers every call on the port the host hands over
    (iframe.contentWindow as any).postMessage = (_d: unknown, _o: unknown, ports: MessagePort[]) => {
      ports[0]!.onmessage = (m) => ports[0]!.postMessage({ id: m.data.id, ok: true, result: { ok: true } });
    };
    window.dispatchEvent(new MessageEvent("message", { source: iframe.contentWindow as any, origin: "null", data: { mosio: "preview-hello", nonce: "abc" } }));

    const [a, b] = await Promise.all([first, second]);
    expect(b).toEqual({ ok: true, frame: 20 });
    expect(a.error).toBeUndefined();
    provider.dispose?.();
  });
});
