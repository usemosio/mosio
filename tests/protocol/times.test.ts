/**
 * Named time points without the Core: the protocol contract, and the preview path. The preview origin reads the same
 * timing.json the Core reads and injects the scene's entry as __MOSIO_CFG.timing; the shared page runtime
 * (crates/mosio/src/runtime.js) turns a label into a time.
 */
import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import vm from "node:vm";
import { METHODS, featureOf } from "@mosio/protocol";
import { injectPreviewScripts } from "@mosio/runtime";

const RUNTIME_JS = readFileSync(resolve(import.meta.dirname, "../../crates/mosio/src/runtime.js"), "utf8");

/** run the injected config + runtime of a preview document in a bare context and return its __mosio */
function pageRuntime(html: string) {
  const scripts = [...html.matchAll(/<script>([\s\S]*?)<\/script>/g)].map((m) => m[1]!);
  const g: Record<string, unknown> = { requestAnimationFrame: () => 0, setTimeout, clearTimeout, fetch: async () => { throw new Error("offline"); }, performance: { now: () => 0 }, Date };
  g.window = g;
  vm.createContext(g);
  vm.runInContext(scripts[0]! + "\n" + scripts[1]!, g); // __MOSIO_CFG, then runtime.js (the preview agent is not needed)
  return (g.window as { __mosio: { at(l: string, s: number): number; _timePoints(): { points: unknown[]; unknown: string[] } } }).__mosio;
}

describe("times.* protocol", () => {
  it("validates labels, seconds and the mutating flag", () => {
    const set = METHODS["times.set"];
    expect(set.mutating).toBe(true);
    expect(METHODS["times.list"].mutating).toBe(false);
    expect(featureOf("times.set", {})).toBe("times.write");
    expect(featureOf("times.list", {})).toBe("times.read");
    expect(set.params.safeParse({ project_id: "p", scene_id: "s", label: "title-in", seconds: 1.25 }).success).toBe(true);
    expect(set.params.safeParse({ project_id: "p", scene_id: "s", label: "title-in", seconds: null }).success).toBe(true);
    for (const bad of [{ label: "-x", seconds: 1 }, { label: "a b", seconds: 1 }, { label: "x", seconds: -1 }, { label: "x", seconds: Number.NaN }, { label: "x".repeat(65), seconds: 1 }]) {
      expect(set.params.safeParse({ project_id: "p", scene_id: "s", ...bad }).success, JSON.stringify(bad)).toBe(false);
    }
    expect(set.params.safeParse({ project_id: "p", scene_id: "s", label: "x", seconds: 1, extra: 1 }).success).toBe(false);
  });
});

describe("preview documents get the same overrides as a render", () => {
  it("the shared runtime resolves labels from the injected config: override, default, declaration report", () => {
    // what the preview origin reads from timing.json for this scene
    const timing = { "b-in": 0.8, gone: 1 };
    const html = injectPreviewScripts("<html><head></head><body></body></html>", { runtimeJs: RUNTIME_JS, fps: 30, seed: 1, timeoutMs: 1000, nonce: "nonce0001", timing });
    const m = pageRuntime(html);
    expect(m.at("a-in", 0.5)).toBe(0.5);
    expect(m.at("b-in", 1.5)).toBe(0.8);
    expect(m.at("b-in", 1.5)).toBe(0.8); // the same declaration again is fine
    expect(m._timePoints()).toEqual({
      points: [{ label: "a-in", default: 0.5, value: 0.5, overridden: false }, { label: "b-in", default: 1.5, value: 0.8, overridden: true }],
      unknown: ["gone"],
      late: [],
    });
    // no file: every point is its default
    const plain = pageRuntime(injectPreviewScripts("<html><head></head></html>", { runtimeJs: RUNTIME_JS, fps: 30, seed: 1, timeoutMs: 1000, nonce: "nonce0001" }));
    expect(plain.at("b-in", 1.5)).toBe(1.5);
  });
});
