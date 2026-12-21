/**
 * The preview agent's `inspect` / `declared` ops run the SAME source files `mosio inspect` embeds
 * (crates/mosio/src/inspect/*.js, `include_str!` on the Core side). jsdom has no layout, so the measurements are
 * degenerate, but the reply must equal the probe run directly in the same document, and the ops must be wired.
 */
import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";
// @ts-expect-error jsdom ships no types in this repo
import { JSDOM } from "jsdom";
import { injectPreviewScripts } from "@mosio/runtime";

const src = (f: string) => readFileSync(new URL(`../../crates/mosio/src/inspect/${f}`, import.meta.url), "utf8");
const INSPECTOR_JS = src("inspector.js"), UNIDENTIFIED_JS = src("unidentified_text.js");
const NONCE = "nonce-inspect-1";
const BODY = `<body><h1 data-mosio-id="title" style="font-size:40px">Hello world</h1><p>loose text</p></body>`;

/* eslint-disable @typescript-eslint/no-explicit-any */
async function agent(probes: { inspectorJs?: string; unidentifiedJs?: string }) {
  const html = injectPreviewScripts(`<html><head></head>${BODY}</html>`, { runtimeJs: "", ...probes, fps: 30, seed: 1, timeoutMs: 1000, nonce: NONCE });
  const dom = new JSDOM(html, { runScripts: "dangerously", pretendToBeVisual: true });
  const win = dom.window as any;
  const ch: any = new MessageChannel();
  const ev = new win.MessageEvent("message", { data: { mosio: "preview-port", nonce: NONCE }, source: win });
  Object.defineProperty(ev, "ports", { value: [ch.port2] });
  win.dispatchEvent(ev);
  let n = 0;
  const call = (op: string, extra: object = {}) => new Promise<any>((ok) => {
    const id = ++n;
    const on = (m: MessageEvent) => { if (m.data?.id === id) { ch.port1.off("message", on as never); ok(m.data); } };
    ch.port1.on("message", (d: unknown) => on({ data: d } as MessageEvent));
    ch.port1.postMessage({ id, op, ...extra });
  });
  return { win, call, close: () => { ch.port1.close(); win.close(); } };
}

describe("preview agent inspect ops", () => {
  it("inspect returns what the Core's inspector source computes in the same document", async () => {
    const a = await agent({ inspectorJs: INSPECTOR_JS, unidentifiedJs: UNIDENTIFIED_JS });
    try {
      const direct = JSON.parse(JSON.stringify(a.win.eval(INSPECTOR_JS)));
      const r = await a.call("inspect");
      expect(r.ok).toBe(true);
      expect(r.result).toEqual(direct);
      expect(r.result.elements.map((e: any) => e.id)).toContain("title");
      const u = await a.call("inspect", { unidentified: true });
      expect(u.result.unidentified).toEqual(JSON.parse(JSON.stringify(a.win.eval(UNIDENTIFIED_JS))));
      expect((await a.call("declared")).result).toBeNull(); // no Core runtime in this document
    } finally { a.close(); }
  });
  it("without the probe source the op fails with a typed error", async () => {
    const a = await agent({});
    try {
      const r = await a.call("inspect");
      expect(r.ok).toBe(false);
      expect(r.error.code).toBe("E_PREVIEW_UNSUPPORTED");
    } finally { a.close(); }
  });
});
