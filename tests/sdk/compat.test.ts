/**
 * Protocol compatibility fixtures:
 *   - v1 client (vendored 3526b56) ↔ v2 server and v2 client ↔ v1 server: explicit E_PROTOCOL_VERSION, never a silent break
 *   - v2 client ↔ "future" v2 server: unknown result fields, unknown features, unknown events are tolerated
 *   - v2 client ↔ "older" v2 server missing a feature: connects, feature refused locally (E_UNSUPPORTED)
 *   - duplicate request ids, idempotent mutation replay, event-gap → resync
 */
/* eslint-disable @typescript-eslint/no-explicit-any */
import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";
import { ChannelAdapter, RuntimeServer, loopbackPair, type Channel, type Engine } from "@mosio/runtime";
import { MockEngine } from "@mosio/runtime/mock";
import { MosioError, PROTOCOL_VERSION } from "@mosio/protocol";
import { ChannelAdapter as V1Adapter } from "../compat/v1/runtime/adapter.ts";
import { RuntimeServer as V1Server } from "../compat/v1/runtime/server.ts";
import { MockEngine as V1MockEngine } from "../../packages/runtime/src/mock/engine.ts";

const runtimeJs = readFileSync(new URL("../../crates/mosio/src/runtime.js", import.meta.url), "utf8");
const engine = () => new MockEngine({ runtimeJs, exactLatencyMs: 5 });
const connect = (server: { accept(c: Channel): unknown }) =>
  new ChannelAdapter({ kind: "mock", open: async () => { const [c, s] = loopbackPair(); server.accept(s); return c; }, reconnect: false });

/** a server that wraps a v2 engine but behaves like a NEWER release: extra fields, extra features, extra events */
function futureEngine(): Engine & { inner: MockEngine } {
  const inner = engine();
  return {
    inner,
    capabilities() {
      const c = inner.capabilities();
      return { ...c, features: { ...c.features, "preview.hologram": { supported: true, provisional: true } }, future_field: { x: 1 } } as never;
    },
    handlers: {
      ...inner.handlers,
      "project.snapshot": async (p, ctx) => ({ ...(await inner.handlers["project.snapshot"]!(p, ctx)), color_space: "rec2020", renderer: { kind: "gpu" } }) as never,
    },
  };
}

describe("cross-version negotiation (vendored v1 code)", () => {
  it("v1 client → v2 server: E_PROTOCOL_VERSION (explicit, before any data flows)", async () => {
    const server = new RuntimeServer(engine());
    const v1 = new V1Adapter({ kind: "mock", open: async () => { const [c, s] = loopbackPair(); server.accept(s); return c as never; }, reconnect: false });
    await expect(v1.connect()).rejects.toMatchObject({ code: "E_PROTOCOL_VERSION" });
  });
  it("v2 client → v1 server: E_PROTOCOL_VERSION", async () => {
    const v1server = new V1Server(new V1MockEngine({ runtimeJs }) as never);
    const c = new ChannelAdapter({ kind: "mock", open: async () => { const [a, b] = loopbackPair(); v1server.accept(b as never); return a; }, reconnect: false });
    await expect(c.connect()).rejects.toMatchObject({ code: "E_PROTOCOL_VERSION" });
  });
  it("this build speaks v2", () => expect(PROTOCOL_VERSION).toBe(2));
});

describe("forward compatibility within v2", () => {
  it("future server: unknown features, result fields and events do not break the client", async () => {
    const fe = futureEngine();
    const server = new RuntimeServer(fe);
    const c = connect(server);
    const hello = await c.connect();
    expect(hello.capabilities.features["preview.hologram"]?.supported).toBe(true); // unknown feature kept, harmless
    const snap = await c.call("project.snapshot", { project_id: "mock:ac-16c" });
    expect(snap.composition.total_frames).toBe(450);
    expect("color_space" in snap).toBe(false); // stripped, not rejected
    const seen: string[] = [];
    c.subscribe((e) => seen.push(e.type));
    server.emit({ type: "hologram.updated", payload: 1 } as never); // unknown type from the future
    server.emit({ type: "project.changed", project_id: "mock:ac-16c", files: [], revision_id: null });
    await new Promise((r) => setTimeout(r, 20));
    expect(seen).toEqual(["project.changed"]);
    expect((c as ChannelAdapter).unknownEvents).toBe(1);
  });
  it("older v2 server missing a feature: connect works, the call is refused locally", async () => {
    const e = engine();
    const caps = e.capabilities.bind(e);
    e.capabilities = () => { const c = caps(); const { ["inspection.run"]: _, ...rest } = c.features; return { ...c, features: rest }; };
    const c = connect(new RuntimeServer(e));
    await c.connect();
    expect(c.supports("inspection.run")).toBe(false);
    await expect(c.call("inspection.run", { project_id: "mock:ac-16c" })).rejects.toMatchObject({ code: "E_UNSUPPORTED" });
  });
  it("requests stay strict: unknown params are rejected, unknown methods refused", async () => {
    const c = connect(new RuntimeServer(engine()));
    await c.connect();
    await expect(c.call("project.snapshot", { project_id: "mock:ac-16c", sneaky: true } as never)).rejects.toMatchObject({ code: "E_BAD_REQUEST" });
    await expect(c.call("project.delete_everything" as never, {} as never)).rejects.toBeTruthy();
  });
});

describe("request identity and delivery", () => {
  it("a duplicate in-flight request id is refused, the first completes", async () => {
    const server = new RuntimeServer(engine());
    const [c, s] = loopbackPair();
    server.accept(s);
    const got: Record<string, unknown>[] = [];
    c.onMessage((m) => got.push(m as Record<string, unknown>));
    c.send({ v: 2, id: "h", method: "session.hello", params: { protocol: { min: 2, max: 2 }, client: { name: "t", version: "0" } } });
    await new Promise((r) => setTimeout(r, 10));
    const req = { v: 2, id: "dup-1", method: "preview.frame", params: { project_id: "mock:ac-16c", scene_id: "hook", frame: 3 } };
    c.send(req);
    c.send(req);
    await new Promise((r) => setTimeout(r, 120));
    const replies = got.filter((m) => m.id === "dup-1");
    expect(replies.map((r) => r.ok)).toEqual([false, true]);
    expect(replies[0]).toMatchObject({ error: { code: "E_DUPLICATE_REQUEST" } });
  });
  it("a mutation retried with the same idempotency key is applied once", async () => {
    const e = engine();
    const c = connect(new RuntimeServer(e));
    await c.connect();
    const before = e.project("mock:ac-16c").revisions.length;
    const key = "idk-test-0001";
    const r1 = await c.call("revisions.commit", { project_id: "mock:ac-16c", message: "once" }, { idempotencyKey: key });
    const r2 = await c.call("revisions.commit", { project_id: "mock:ac-16c", message: "once" }, { idempotencyKey: key });
    expect(r2.id).toBe(r1.id);
    expect(e.project("mock:ac-16c").revisions.length).toBe(before + 1);
  });
  it("mutation timeouts are not blindly retryable: the error carries the idempotency key to retry with", async () => {
    const e = engine();
    e.handlers["edit.style"] = () => new Promise(() => {}); // never answers
    const c = connect(new RuntimeServer(e));
    await c.connect();
    const err = await c.call("edit.style", { project_id: "mock:ac-16c", element_id: "kompresor/caption-02", prop: "top", value: "1px" }, { timeoutMs: 30 }).catch((x) => x);
    expect(err).toMatchObject({ code: "E_TIMEOUT", retryable: true, details: { outcome: "unknown" } });
    expect(String(err.details.idempotency_key)).toMatch(/^idk-/);
  });
  it("an event gap triggers session.resynced so consumers refetch", async () => {
    const server = new RuntimeServer(engine());
    let srvCh: Channel | null = null;
    const c = new ChannelAdapter({ kind: "mock", open: async () => { const [a, b] = loopbackPair(); srvCh = b; server.accept(b); return a; }, reconnect: false });
    await c.connect();
    const seen: string[] = [];
    c.subscribe((e) => seen.push(e.type));
    server.emit({ type: "project.changed", project_id: "x", files: [], revision_id: null });
    await new Promise((r) => setTimeout(r, 5));
    srvCh!.send({ v: 2, seq: 99, event: { type: "project.changed", project_id: "x", files: [], revision_id: null } }); // seq jump
    await new Promise((r) => setTimeout(r, 5));
    expect(seen).toEqual(["project.changed", "session.resynced", "project.changed"]);
  });
  it("snapshots carry the event sequence as their resync anchor", async () => {
    const server = new RuntimeServer(engine());
    const c = connect(server);
    await c.connect();
    server.emit({ type: "project.changed", project_id: "x", files: [], revision_id: null });
    server.emit({ type: "project.changed", project_id: "x", files: [], revision_id: null });
    const snap = await c.call("project.snapshot", { project_id: "mock:ac-16c" });
    expect(snap.seq).toBe(2);
  });
});

/**
 * additive changes BELOW the top level. A newer server adds a field at every depth and new enum values /
 * union kinds; a v2.0 client must read everything it knows and map new values to "unknown", never fail.
 */
const extra = <T extends object>(o: T, depth: string) => ({ ...o, [`x_added_${depth}`]: { from: "future" } });
function deepFutureEngine(): Engine & { inner: MockEngine } {
  const inner = engine();
  const h = inner.handlers;
  return {
    inner,
    capabilities() {
      const c = inner.capabilities();
      const conflict = c.features["mutations.conflict_detection"]!;
      return extra({
        ...c,
        runtime: extra({ ...c.runtime, kind: "service" }, "runtime"),
        features: { ...c.features, "mutations.conflict_detection": extra({ ...conflict, level: "transactional" }, "feature") },
      }, "caps") as never;
    },
    handlers: {
      ...h,
      "project.list": async (p, ctx) => ((await h["project.list"]!(p, ctx)) as object[]).map((x) => extra(x, "list_item")) as never,
      "project.check": async (p, ctx) => extra((await h["project.check"]!(p, ctx)) as object, "check") as never,
      "project.snapshot": async (p, ctx) => {
        const s = (await h["project.snapshot"]!(p, ctx)) as Record<string, any>;
        return {
          ...s,
          composition: extra(s.composition, "composition"),
          scenes: s.scenes.map((x: object) => extra(x, "scene")),
          assets: [...s.assets.map((x: object) => extra(x, "asset")), { path: "assets/model.glb", kind: "model3d", declared_as: "linked" }],
        } as never;
      },
      "timeline.get": async (p, ctx) => {
        const t = (await h["timeline.get"]!(p, ctx)) as Record<string, any>;
        return {
          ...t,
          tracks: [
            ...t.tracks.map((tr: any) => extra({ ...tr, clips: tr.clips.map((c: any) => extra({ ...c, range: extra(c.range, "range"), source: extra(c.source, "source") }, "clip")) }, "track")),
            { id: "holo", kind: "hologram", label: "Hologram", clips: [{ id: "h1", track_id: "holo", range: { start: 0, end: 10 }, label: "h", source: { kind: "lidar", sweep: 3 } }] },
          ],
        } as never;
      },
      "preview.frame": async (p, ctx) => {
        const f = (await h["preview.frame"]!(p, ctx)) as Record<string, any>;
        return { ...f, boxes: f.boxes.map((b: any) => extra({ ...b, rect: extra(b.rect, "rect") }, "box")) } as never;
      },
      "edit.text": async (p, ctx) => extra({ ...((await h["edit.text"]!(p, ctx)) as object), tree: "tree-after-edit" }, "edit") as never,
      "revisions.log": async (p, ctx) => ((await h["revisions.log"]!(p, ctx)) as any[]).map((r, i) => extra({ ...r, status: i === 0 ? "archived" : r.status, author: extra({ ...r.author, kind: "bot" }, "author") }, "revision")) as never,
      "render.get": async (p, ctx) => {
        const j = (await h["render.get"]!(p, ctx)) as Record<string, any>;
        return extra({ ...j, state: "paused", progress: extra({ frames_done: 1, frames_total: 2 }, "progress") }, "job") as never;
      },
    },
  };
}

describe("additive changes at every depth", () => {
  it("nested fields, new enum values and new union kinds read as known data or \"unknown\"", async () => {
    const fe = deepFutureEngine();
    const c = connect(new RuntimeServer(fe));
    const hello = await c.connect(); // RuntimeKind "service" must not break connect
    expect(hello.capabilities.runtime.kind).toBe("unknown");
    expect(hello.capabilities.features["mutations.conflict_detection"]?.level).toBe("unknown");
    const list = await c.call("project.list", {});
    expect(list.length).toBeGreaterThan(0);
    expect((await c.call("project.check", { project_id: "mock:ac-16c" })).ok).toBeTypeOf("boolean");
    const snap = await c.call("project.snapshot", { project_id: "mock:ac-16c" });
    const glb = snap.assets.find((a) => a.path === "assets/model.glb")!;
    expect([glb.kind, glb.declared_as]).toEqual(["unknown", "unknown"]);
    expect("x_added_composition" in snap.composition).toBe(false);
    const tl = await c.call("timeline.get", { project_id: "mock:ac-16c" });
    const holo = tl.tracks.find((t) => t.id === "holo")!;
    expect(holo.kind).toBe("unknown");
    expect(holo.clips[0]!.source).toEqual({ kind: "unknown", raw_kind: "lidar" });
    const fr = await c.call("preview.frame", { project_id: "mock:ac-16c", scene_id: "hook", frame: 3 });
    for (const b of fr.boxes) expect(Object.keys(b.rect).sort()).toEqual(["height", "width", "x", "y"]);
    const ed = await c.call("edit.text", { project_id: "mock:ac-16c", element_id: "kompresor/caption-02", text: "baru" });
    expect(ed.tree).toBe("tree-after-edit"); // the edit was applied AND its result is readable
    const log = await c.call("revisions.log", { project_id: "mock:ac-16c" });
    expect(log[0]!.status).toBe("unknown");
    expect(log[0]!.author.kind).toBe("unknown");
    const job = await c.call("render.start", { project_id: "mock:ac-16c" });
    const got = await c.call("render.get", { job_id: job.job_id });
    expect(got.state).toBe("unknown");
    expect(got.progress).toEqual({ frames_done: 1, frames_total: 2 });
  });

  it("a known event with added fields is delivered (not dropped as unknown)", async () => {
    const server = new RuntimeServer(engine());
    const c = connect(server);
    await c.connect();
    const seen: unknown[] = [];
    c.subscribe((e) => seen.push(e));
    server.emit({ type: "project.changed", project_id: "x", files: ["a.html"], revision_id: null, tree: "t-new", x_added_event: { y: 1 } } as never);
    server.emit({ type: "render.progress", job: { job_id: "j", state: "running", preset: "default", progress: { frames_done: 1, frames_total: 9, segment: "s1" }, output: null, revision_id: null, error: null, report: null, eta_ms: 4 } } as never);
    await new Promise((r) => setTimeout(r, 10));
    expect(seen).toHaveLength(2);
    expect(seen[0]).toMatchObject({ type: "project.changed", tree: "t-new" });
    expect((c as ChannelAdapter).unknownEvents).toBe(0);
  });

  it("a known event whose payload is unreadable triggers session.resynced instead of vanishing", async () => {
    const server = new RuntimeServer(engine());
    const c = connect(server);
    await c.connect();
    const seen: string[] = [];
    c.subscribe((e) => seen.push(e.type));
    server.emit({ type: "project.changed", project_id: "x", files: "not-an-array", revision_id: null } as never);
    await new Promise((r) => setTimeout(r, 10));
    expect(seen).toEqual(["session.resynced"]);
    expect((c as ChannelAdapter).invalidEvents).toBe(1);
  });

  it("errors with added fields keep their code and details", async () => {
    const e = engine();
    // a hand-written future server: extra envelope fields, and an error object: extra top-level and nested fields
    const c = new ChannelAdapter({ kind: "mock", open: async () => { const [x, y] = loopbackPair(); y.onMessage((m: any) => {
      if (m.method === "session.hello") y.send({ v: 2, id: m.id, ok: true, result: { protocol: 2, session_id: "s", resumed: false, last_seq: 0, capabilities: e.capabilities(), x_added: 1 }, x_env: 1 });
      else y.send({ v: 2, id: m.id, ok: false, error: { code: "E_BUSY", message: "full", retryable: true, details: { queue: "render", limit: 2, reason: "admission" }, x_added_error: { trace: "t" } } });
    }); return x; }, reconnect: false });
    await c.connect();
    const err = await c.call("project.snapshot", { project_id: "mock:ac-16c" }).catch((x) => x);
    expect(err).toMatchObject({ code: "E_BUSY", retryable: true, details: { queue: "render", reason: "admission" } });
  });

  it("a newer client's hello (extra fields, higher max) negotiates instead of failing", async () => {
    const server = new RuntimeServer(engine());
    const [c, s] = loopbackPair();
    server.accept(s);
    const got: Record<string, any>[] = [];
    c.onMessage((m) => got.push(m as never));
    c.send({ v: 3, id: "h", method: "session.hello", params: { protocol: { min: 2, max: 3, preferred: 3 }, client: { name: "studio", version: "9", build: "x" }, wants: ["events.resume"] } });
    await new Promise((r) => setTimeout(r, 10));
    expect(got[0]).toMatchObject({ id: "h", ok: true, result: { protocol: 2 } });
  });
});

describe("idempotent retry after an unknown outcome", () => {
  it("timeout, then retry with the same key: one application, the retry gets the first outcome", async () => {
    const e = engine();
    const commit = e.handlers["revisions.commit"]!;
    let applied = 0;
    e.handlers["revisions.commit"] = async (p, ctx) => { await new Promise((r) => setTimeout(r, 60)); applied++; return commit(p, ctx); };
    const c = connect(new RuntimeServer(e));
    await c.connect();
    const key = "idk-retry-0001";
    const first = await c.call("revisions.commit", { project_id: "mock:ac-16c", message: "slow" }, { idempotencyKey: key, timeoutMs: 20 }).catch((x) => x);
    expect(first).toMatchObject({ code: "E_TIMEOUT", details: { outcome: "unknown" } });
    const retry = await c.call("revisions.commit", { project_id: "mock:ac-16c", message: "slow" }, { idempotencyKey: key });
    expect(retry.message).toBe("slow");
    expect(applied).toBe(1);
  });
  it("a retryable failure is not replayed: the retry with the same key executes", async () => {
    const e = engine();
    const commit = e.handlers["revisions.commit"]!;
    let calls = 0;
    e.handlers["revisions.commit"] = async (p, ctx) => {
      if (++calls === 1) throw new MosioError("E_BUSY", "admission full", { retryable: true, details: { queue: "write", limit: 1 } });
      return commit(p, ctx);
    };
    const c = connect(new RuntimeServer(e));
    await c.connect();
    const key = "idk-busy-0001";
    await expect(c.call("revisions.commit", { project_id: "mock:ac-16c", message: "busy" }, { idempotencyKey: key })).rejects.toMatchObject({ code: "E_BUSY" });
    const r = await c.call("revisions.commit", { project_id: "mock:ac-16c", message: "busy" }, { idempotencyKey: key });
    expect(r.message).toBe("busy");
    expect(calls).toBe(2);
    // and a definite outcome IS replayed
    const again = await c.call("revisions.commit", { project_id: "mock:ac-16c", message: "busy" }, { idempotencyKey: key });
    expect(again.id).toBe(r.id);
    expect(calls).toBe(2);
  });
  it("the same key for a different mutation is refused", async () => {
    const c = connect(new RuntimeServer(engine()));
    await c.connect();
    await c.call("revisions.commit", { project_id: "mock:ac-16c", message: "a" }, { idempotencyKey: "idk-reuse-0001" });
    await expect(c.call("revisions.commit", { project_id: "mock:ac-16c", message: "b" }, { idempotencyKey: "idk-reuse-0001" })).rejects.toMatchObject({ code: "E_BAD_REQUEST" });
  });
  it("keys survive a new session (non-resumed reconnect)", async () => {
    const server = new RuntimeServer(engine());
    const c1 = connect(server);
    await c1.connect();
    const r1 = await c1.call("revisions.commit", { project_id: "mock:ac-16c", message: "x" }, { idempotencyKey: "idk-across-0001" });
    const c2 = connect(server);
    await c2.connect();
    const r2 = await c2.call("revisions.commit", { project_id: "mock:ac-16c", message: "x" }, { idempotencyKey: "idk-across-0001" });
    expect(r2.id).toBe(r1.id);
  });
});
