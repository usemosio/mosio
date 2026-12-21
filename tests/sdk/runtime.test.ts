import { describe, expect, it, beforeEach } from "vitest";
import { readFileSync } from "node:fs";
import { MosioClient } from "@mosio/sdk";
import { createMockRuntime, type MockRuntime } from "@mosio/runtime/mock";
import { ChannelAdapter, RuntimeServer, loopbackPair, createDesktopRuntime } from "@mosio/runtime";
import { MosioError, ProjectSnapshot, PreviewFrame, ChangeSet } from "@mosio/protocol";

const runtimeJs = readFileSync(new URL("../../crates/mosio/src/runtime.js", import.meta.url), "utf8");
const P = "mock:ac-16c";
let rt: MockRuntime;
let mosio: MosioClient;
beforeEach(async () => {
  rt = createMockRuntime({ runtimeJs, exactLatencyMs: 30 });
  mosio = new MosioClient(rt);
  await mosio.connect();
});

describe("mock runtime through the public SDK", () => {
  it("negotiates, reports capabilities honestly", () => {
    const c = mosio.capabilities.get()!;
    expect(c.runtime.kind).toBe("mock");
    expect(c.features["preview.media_proxy"]!.supported).toBe(false);
    expect(c.features["edit.asset"]!.supported).toBe(false);
  });
  it("returns schema-valid snapshot, timeline and exact-frame previews", async () => {
    const p = mosio.project(P);
    const s = await p.snapshot();
    expect(ProjectSnapshot.safeParse(s).success).toBe(true);
    expect(s.composition.total_frames).toBe(450);
    const fr = await p.preview.frame({ scene_id: "kompresor", frame: 162, revision_id: "v13" });
    expect(PreviewFrame.safeParse(fr).success).toBe(true);
    expect(fr.exact).toBe(false); // mock frames are never labelled as Core renders
    expect(fr.boxes.find((b) => b.id === "kompresor/caption-02")!.rect.y).toBe(1560 - 10);
  });
  it("preview.board returns one still per shot and streams each as its scene finishes", async () => {
    const p = mosio.project(P);
    const seen: { request_id: string | null; scene: string; done: number; total: number }[] = [];
    mosio.events.on("preview.still", (e) => seen.push({ request_id: e.request_id, scene: e.still.scene_id, done: e.done, total: e.total }));
    const r = await p.preview.board({ shots: [{ scene_id: "hook", frames: [30] }, { scene_id: "kompresor", frames: [100, 150] }, { scene_id: "aturan", frames: [10] }], request_id: "board-1" });
    expect(r.stills.map((s) => `${s.scene_id}@${s.frame}`)).toEqual(["hook@30", "kompresor@100", "kompresor@150", "aturan@10"]);
    for (const s of r.stills) expect(PreviewFrame.safeParse(s).success).toBe(true);
    expect(seen.map((e) => e.scene)).toEqual(["hook", "kompresor", "kompresor", "aturan"]);
    expect(seen.every((e) => e.request_id === "board-1" && e.total === 4)).toBe(true);
    expect(seen.map((e) => e.done)).toEqual([1, 2, 3, 4]);
    await expect(p.preview.board({ shots: [] })).rejects.toMatchObject({ code: "E_BAD_REQUEST" });
    await expect(p.preview.board({ shots: [{ scene_id: "hook", frames: [] }] })).rejects.toMatchObject({ code: "E_BAD_REQUEST" });
  });
  it("diff of v13→v14 yields verifiable changed scenes and ranges", async () => {
    const d = await mosio.project(P).revisions.diff("v13", "v14");
    expect(ChangeSet.safeParse(d).success).toBe(true);
    expect(d.affected_scenes.sort()).toEqual(["aturan", "hook", "kompresor"]);
    expect(d.changed_ranges).toEqual([{ start: 0, end: 450 }]);
    expect(d.changes.find((c) => c.pointer === "captionY" && c.file === "scenes/kompresor.html")).toMatchObject({ before: 1560, after: 1480 });
  });
  it("cancels in-flight requests on both sides", async () => {
    const ac = new AbortController();
    const pr = mosio.project(P).preview.frame({ scene_id: "hook", frame: 1 }, { signal: ac.signal });
    ac.abort();
    await expect(pr).rejects.toMatchObject({ code: "E_CANCELLED" });
  });
  it("times out with a retryable structured error", async () => {
    await expect(mosio.project(P).preview.frame({ scene_id: "hook", frame: 1 }, { timeoutMs: 5 })).rejects.toMatchObject({ code: "E_TIMEOUT", retryable: true });
  });
  it("rejects unsupported operations locally instead of fabricating results", async () => {
    await expect(mosio.project(P).preview.media("proxy")).rejects.toMatchObject({ code: "E_UNSUPPORTED" });
  });
  it("detects revision conflicts on mutations", async () => {
    const p = mosio.project(P);
    await p.snapshot(); // base = v14
    await rt.call("revisions.rollback", { project_id: P, revision_id: "v13" }, { baseRevision: "v14" }); // someone else moves HEAD
    await expect(p.edit.style("kompresor/caption-02", "top", "1400px")).rejects.toMatchObject({ code: "E_REVISION_CONFLICT" });
    await p.snapshot();
    await expect(p.edit.style("kompresor/caption-02", "top", "1400px")).resolves.toMatchObject({ affected_scenes: ["kompresor"] });
  });
  it("validates params before sending", async () => {
    await expect(rt.call("preview.frame", { project_id: P, scene_id: "bad id!", frame: -1 } as never)).rejects.toMatchObject({ code: "E_BAD_REQUEST" });
  });
  it("replays missed events after a reconnect (resume)", async () => {
    const seen: string[] = [];
    mosio.events.subscribe((e) => seen.push(e.type));
    (rt as unknown as ChannelAdapter)._dropTransport();
    rt.server.emit({ type: "project.changed", project_id: P, files: ["scenes/hook.html"], revision_id: null });
    await new Promise((r) => setTimeout(r, 600));
    expect(rt.state).toBe("open");
    expect(seen).toContain("project.changed");
    expect(seen).not.toContain("session.resynced");
  });
  it("asks for a resync when the replay buffer no longer covers the gap", async () => {
    const engine = rt.engine;
    const server = new RuntimeServer(engine, { bufferSize: 2 });
    const a = new ChannelAdapter({ kind: "mock", open: async () => { const [c, s] = loopbackPair(); server.accept(s); return c; }, reconnect: { attempts: 3, baseDelayMs: 20 } });
    await a.connect();
    const seen: string[] = [];
    a.subscribe((e) => seen.push(e.type));
    a._dropTransport();
    for (let i = 0; i < 5; i++) server.emit({ type: "project.changed", project_id: P, files: [], revision_id: null });
    await new Promise((r) => setTimeout(r, 200));
    expect(seen).toContain("session.resynced");
  });
  // on the microtask loopback the replay arrives ahead of the hello reply; it must not regress lastSeq
  it("a resume on a microtask channel replays without a spurious resync afterwards", async () => {
    const server = new RuntimeServer(rt.engine);
    const a = new ChannelAdapter({ kind: "mock", open: async () => { const [c, s] = loopbackPair(); server.accept(s); return c; }, reconnect: { attempts: 3, baseDelayMs: 20 } });
    await a.connect();
    const seen: string[] = [];
    a.subscribe((e) => seen.push(e.type));
    const ev = { type: "project.changed" as const, project_id: P, files: [], revision_id: null };
    server.emit(ev);
    server.emit(ev);
    await new Promise((r) => setTimeout(r, 20));
    a._dropTransport();
    server.emit(ev);
    server.emit(ev);
    await new Promise((r) => setTimeout(r, 300)); // reconnect + resume (replays 2)
    server.emit(ev);
    await new Promise((r) => setTimeout(r, 20));
    expect(seen.filter((t) => t === "project.changed")).toHaveLength(5);
    expect(seen).not.toContain("session.resynced");
  });
  it("render jobs stream progress and can be cancelled", async () => {
    const p = mosio.project(P);
    const job = await p.render.start();
    const c = await mosio.render.cancel(job.job_id);
    expect(c.state).toBe("cancelled");
  });
  it("structured errors round-trip", () => {
    const e = new MosioError("E_UNKNOWN_ID", "no element", { fix: "run mosio ids" });
    expect(MosioError.from(JSON.parse(JSON.stringify(e.toJSON())))).toMatchObject({ code: "E_UNKNOWN_ID", fix: "run mosio ids" });
    expect(MosioError.from(new Error("E_BARRIER_TIMEOUT: font"))).toMatchObject({ code: "E_BARRIER_TIMEOUT" });
  });
});

describe("desktop bridge adapter (interface, fake host)", () => {
  it("speaks the same protocol over a host IPC object", async () => {
    const server = new RuntimeServer(rt.engine);
    const [host, native] = loopbackPair();
    server.accept(native);
    const d = createDesktopRuntime({ postMessage: (m) => host.send(m), onMessage: (f) => host.onMessage(f) });
    await d.connect();
    expect(d.kind).toBe("desktop");
    const list = await d.call("project.list", {});
    expect(list.length).toBeGreaterThan(3);
  });
});

describe("mock runtime: scene program edits follow the Core", () => {
  const L = "mock:promo-landscape";
  it("requires a base, reports dropped transitions, refuses what the format refuses", async () => {
    // a raw call without any base is refused (fail closed)
    await expect(rt.call("media.edit", { project_id: L, edit: { op: "scene-move", scene: "bars", index: 0 } }, { baseRevision: null, baseTree: null } as never)).rejects.toMatchObject({ code: "E_BAD_REQUEST" });
    const p = mosio.project(L);
    await p.snapshot();
    // title leads into bars with a crossfade; bars first leaves nothing to lead in from
    const r = await p.media.moveScene("bars", 0);
    expect(r.edited).toMatchObject({ index: [1, 0], changed: true, dropped_transitions: [{ from: "title", to: "bars", kind: "crossfade", frames: 15 }], retargeted_transitions: [] });
    expect(r.scenes!.map((s) => s.id)).toEqual(["bars", "title"]);
    expect(r.revision?.id).toBeTruthy();
    expect((await p.media.clips()).scenes!.map((s) => s.id)).toEqual(["bars", "title"]);
    await expect(p.media.retimeScene("title", "3/0s")).rejects.toMatchObject({ code: "E_DURATION" });
    await expect(p.media.moveScene("title", 5)).rejects.toMatchObject({ code: "E_SCENE_INDEX" });
    expect((await p.media.moveScene("bars", 0)).revision ?? null).toBeNull(); // no-op
  });
});
