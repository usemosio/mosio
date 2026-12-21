import { describe, expect, it } from "vitest";
import type { RuntimeAdapter } from "@mosio/runtime";
import { browserChecksFor, withBrowserChecks, type BrowserCheckDriver } from "../src/host/browser-checks.ts";
import { beatFrames, sceneTimes } from "@mosio/runtime";

/* eslint-disable @typescript-eslint/no-explicit-any */
const snapshot = { scenes: [{ id: "a", frames: 100 }], composition: { rate: { num: 30, den: 1 } }, tree: "t1" };
function inner(): RuntimeAdapter & { calls: string[] } {
  const calls: string[] = [];
  return {
    calls,
    kind: "cloud",
    state: "open",
    capabilities: { protocol_version: 2, runtime: { kind: "cloud", name: "x", version: "1", core_commit: null }, features: { "inspection.run": { supported: false, provisional: false } } },
    connect: async () => ({}) as never,
    call: (async (m: string) => (calls.push(m), m === "project.snapshot" ? snapshot : "inner")) as never,
    supports: () => false,
    subscribe: () => () => {},
    onState: () => () => {},
    close: async () => {},
  };
}
const el = (id: string, code: string) => ({ id, rect: [0, 0, 10, 10], visible: true, findings: [{ code, detail: "d", fix: "f", rect: [0, 0, 10, 10] }] });
function driver(log: string[]): BrowserCheckDriver {
  return {
    open: async () => ({
      close: () => log.push("close"),
      call: async (op: string, args: any = {}) => {
        log.push(op === "seek" ? `seek ${args.frame}` : op);
        if (op === "inspect") return { width: 1280, height: 720, elements: [el("a/x", "E_TEXT_OVERFLOW"), el("a/y", "W_LOW_CONTRAST")], ...(args.unidentified ? { unidentified: { count: 2, samples: ["p"] } } : {}) };
        if (op === "declared") return { points: [{ label: "in", default: 1, value: 2.5, overridden: true }], unknown: ["gone"], late: [] };
        if (op === "capture") return { unsupported: "canvas, video or iframe in the scene" };
        return null;
      },
    }),
  };
}

describe("browser checks by host capability", () => {
  it("a host with server inspection and stills is left untouched", () => {
    const r = inner();
    expect(withBrowserChecks(r, { openFolder: true, serverInspection: true, serverStills: true }, driver([]))).toBe(r);
    expect(browserChecksFor({ openFolder: false, serverInspection: false, serverStills: true })).toEqual({ inspection: true, stills: false });
  });
  it("inspection.run measures each beat in the browser and reports like mosio inspect", async () => {
    const log: string[] = [];
    const r = withBrowserChecks(inner(), { openFolder: false, serverInspection: false, serverStills: true }, driver(log));
    expect(r.supports("inspection.run")).toBe(true);
    const rep = await r.call("inspection.run", { project_id: "p" });
    expect(beatFrames(100)).toEqual([15, 50, 89]);
    expect(log.filter((l) => l.startsWith("seek"))).toEqual(["seek 15", "seek 50", "seek 89"]);
    // first beat skipped except contrast; each (code, element) once
    expect(rep.findings.map((f) => [f.code, f.element_id, f.frame, f.severity])).toEqual([
      ["W_LOW_CONTRAST", "a/y", 15, "warning"],
      ["E_TEXT_OVERFLOW", "a/x", 50, "error"],
      ["W_TEXT_NO_ID", undefined, undefined, "warning"],
    ]);
    expect([rep.ok, rep.errors, rep.warnings, rep.contact_sheet]).toEqual([false, 1, 2, null]);
    expect(rep.stills).toHaveLength(3);
    expect(log.at(-1)).toBe("close");
  });
  it("a scene that fails to load becomes an error finding, not a failed run", async () => {
    const bad: BrowserCheckDriver = { open: async () => ({ close() {}, call: async () => { throw new Error("E_SCENE_SCRIPT_ERROR: boom"); } }) };
    const r = withBrowserChecks(inner(), { openFolder: false, serverInspection: false, serverStills: true }, bad);
    const rep = await r.call("inspection.run", { project_id: "p" });
    expect(rep.findings).toMatchObject([{ code: "E_SCENE_SCRIPT_ERROR", scene_id: "a", detail: "a: boom" }]);
  });
  it("times.list reads declared points with the timing.rs warnings", async () => {
    const r = withBrowserChecks(inner(), { openFolder: false, serverInspection: false, serverStills: true }, driver([]));
    const t = await r.call("times.list", { project_id: "p" });
    expect(t.tree).toBe("t1");
    expect(t.scenes[0]).toMatchObject({ scene: "a", frames: 100, points: [{ label: "in", value: 2.5, overridden: true }], unknown: ["gone"] });
    expect(t.scenes[0]!.warnings.map((w) => w.code)).toEqual(["W_TIME_LABEL_UNKNOWN", "W_TIME_FAR"]);
    expect(sceneTimes({ id: "a", frames: 30 }, 30, null).points).toEqual([]);
  });
  it("a still the browser cannot draw is a clear E_UNSUPPORTED; other methods pass through", async () => {
    const i = inner();
    const r = withBrowserChecks(i, { openFolder: false, serverInspection: true, serverStills: false }, driver([]));
    await expect(r.call("preview.frame", { project_id: "p", scene_id: "a", frame: 3, revision_id: null })).rejects.toMatchObject({ code: "E_UNSUPPORTED" });
    expect(await r.call("project.list", {} as never)).toBe("inner");
    expect(r.supports("preview.frame")).toBe(true);
    expect((r.capabilities as any).features["preview.frame"].supported).toBe(true);
  });
});
