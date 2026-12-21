/**
 * A <script> or stylesheet that does not load fires `error` on the element only; the event does not bubble, so the
 * agent's window `error` listener never saw it and the Studio showed a scene without its code as if it were fine
 * (prj_34113020f0ae45c4: /_lib/gsap and /_lib/three answered 404, every headline drawn on top of the others). The
 * agent forwards such failures to the Player with the URL. (The page runtime also fails the scene's ready and every
 * seek with E_SCRIPT_LOAD / E_STYLESHEET_LOAD: tests/runtime/script-load-errors.test.mjs, in a real browser.)
 */
import { describe, expect, it } from "vitest";
// @ts-expect-error jsdom ships no types in this repo
import { JSDOM } from "jsdom";
import { injectPreviewScripts } from "@mosio/runtime";

const NONCE = "nonce-load-errors-1";

/* eslint-disable @typescript-eslint/no-explicit-any */
function agent(body: string) {
  const html = injectPreviewScripts(`<html><head></head><body>${body}</body></html>`, { runtimeJs: "", fps: 30, seed: 1, timeoutMs: 1000, nonce: NONCE });
  const dom = new JSDOM(html, { runScripts: "dangerously", url: "https://s1-1.preview.test/scenes/a.html" });
  const win = dom.window as any;
  const ch: any = new MessageChannel();
  const events: any[] = [];
  ch.port1.on("message", (d: any) => d && typeof d.event === "string" && events.push(d));
  const ev = new win.MessageEvent("message", { data: { mosio: "preview-port", nonce: NONCE }, source: win });
  Object.defineProperty(ev, "ports", { value: [ch.port2] });
  win.dispatchEvent(ev);
  /** fire a load failure on the element, as the browser does: no bubbling */
  const fail = (sel: string) => win.document.querySelector(sel).dispatchEvent(new win.Event("error", { bubbles: false }));
  const settle = () => new Promise((r) => setTimeout(r, 20));
  return { win, events, fail, settle, close: () => (ch.port1.close(), win.close()) };
}

describe("preview agent: scripts and stylesheets that do not load", () => {
  it("forwards a failed script, a failed module and a failed stylesheet with their URLs", async () => {
    const a = agent(
      `<script data-k="gsap" src="/_lib/gsap@3.15.1/gsap.min.js"></script><script data-k="mod" type="module">import "/_lib/three@0.187.0/build/three.module.js"</script>` +
        `<link data-k="css" rel="stylesheet" href="/styles/scene.css"><link data-k="pre" rel="modulepreload" href="/_lib/three@0.187.0/build/three.core.js">`,
    );
    try {
      await a.settle();
      a.events.length = 0;
      for (const k of ["gsap", "mod", "css", "pre"]) a.fail(`[data-k="${k}"]`);
      await a.settle();
      expect(a.events.map((e) => e.message)).toEqual([
        "failed to load script https://s1-1.preview.test/_lib/gsap@3.15.1/gsap.min.js",
        "failed to load script (inline module: one of its imports)",
        "failed to load stylesheet https://s1-1.preview.test/styles/scene.css",
        "failed to load script https://s1-1.preview.test/_lib/three@0.187.0/build/three.core.js",
      ]);
      expect(a.events.every((e) => e.event === "error")).toBe(true);
      expect(a.events[0].source).toBe("https://s1-1.preview.test/_lib/gsap@3.15.1/gsap.min.js");
    } finally {
      a.close();
    }
  });

  it("leaves other element errors alone and still reports script exceptions once", async () => {
    const a = agent(`<img data-k="img" src="/missing.png"><link data-k="icon" rel="icon" href="/favicon.ico">`);
    try {
      await a.settle();
      a.events.length = 0;
      a.fail(`[data-k="img"]`);
      a.fail(`[data-k="icon"]`);
      a.win.dispatchEvent(new a.win.ErrorEvent("error", { message: "ReferenceError: gsap is not defined", filename: "https://s1-1.preview.test/scenes/a.html", lineno: 3 }));
      await a.settle();
      expect(a.events).toEqual([{ event: "error", message: "ReferenceError: gsap is not defined", source: "https://s1-1.preview.test/scenes/a.html", line: 3 }]);
    } finally {
      a.close();
    }
  });
});
