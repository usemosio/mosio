/** CloudHost (httpChannel + CloudRuntime) against the in-process fake Cloud API: the contract kit, then the transport rules. */
import { describe, expect, it } from "vitest";
import type { EngineEventData } from "@mosio/protocol";
import { CloudRuntime } from "../../packages/runtime/src/cloud.ts";
import { createCloudHost } from "../../apps/studio/src/host/cloud.ts";
import { hostConfigFromPage } from "../../apps/studio/src/host/index.ts";
import { runHostContract } from "../../packages/runtime/test-kit/index.ts";
import { cloudDeps, cloudHostEnv } from "./cloud-host.ts";
import { startFakeCloud } from "./fake-cloud.ts";

runHostContract("CloudHost (fake Cloud API)", cloudHostEnv, { timeoutMs: 20_000 });

const until = async (f: () => boolean, ms = 5000) => {
  for (let t = 0; !f() && t < ms; t += 20) await new Promise((r) => setTimeout(r, 20));
  expect(f()).toBe(true);
};

async function withCloud<T>(fn: (c: { fake: Awaited<ReturnType<typeof startFakeCloud>>; rt: CloudRuntime; events: { e: EngineEventData; seq: number }[] }) => Promise<T>, o: { events?: boolean } = {}) {
  const fake = await startFakeCloud(o);
  const host = createCloudHost({ kind: "cloud", api: "/api/studio/host" }, cloudDeps(fake));
  const rt = host.connect(await host.lifecycle.open("mock:ac-16c")) as CloudRuntime;
  const events: { e: EngineEventData; seq: number }[] = [];
  rt.subscribe((e, seq) => events.push({ e, seq }));
  try {
    return await fn({ fake, rt, events });
  } finally {
    await rt.close();
    await fake.close();
  }
}

describe("CloudHost transport", () => {
  it("is a cloud runtime with caps that hide the folder dialog", async () => {
    const fake = await startFakeCloud();
    const host = createCloudHost({ kind: "cloud" }, cloudDeps(fake));
    expect(host.kind).toBe("cloud");
    expect(host.caps.openFolder).toBe(false);
    const info = await host.lifecycle.info();
    expect(info.projects?.[0]?.projectId).toBe("mock:ac-16c");
    expect((await host.lifecycle.open("mock:ac-16c")).token).toBe("");
    await fake.close();
  });

  it("reads the host config from the page meta", () => {
    const doc = { querySelector: () => ({ getAttribute: () => '{"kind":"cloud","api":"/api/studio/host"}' }) } as unknown as Document;
    expect(hostConfigFromPage(doc)).toEqual({ kind: "cloud", api: "/api/studio/host" });
  });

  it("answers E_UNAUTHORIZED when the session cookie is missing", async () => {
    const fake = await startFakeCloud();
    const host = createCloudHost({ kind: "cloud" }, { origin: fake.url, fetch, runtime: { reconnect: false, retry: { attempts: 1, baseDelayMs: 1 } } });
    await expect(host.lifecycle.info()).rejects.toMatchObject({ code: "E_UNAUTHORIZED" });
    const rt = host.connect({ projectId: "mock:ac-16c", name: "x", ws: "", token: "", bridgeUrl: "" });
    await expect(rt.connect()).rejects.toMatchObject({ code: "E_UNAUTHORIZED" });
    await fake.close();
  });

  it("retries a transient 503 and a dropped connection for reads", async () => {
    await withCloud(async ({ fake, rt }) => {
      await rt.connect();
      fake.failNext(2, 503);
      expect((await rt.call("revisions.log", { project_id: "mock:ac-16c" })).length).toBeGreaterThan(0);
      fake.hangupNext(1);
      expect((await rt.call("revisions.log", { project_id: "mock:ac-16c" })).length).toBeGreaterThanOrEqual(0);
    });
  });

  it("retries a mutation under the same idempotency key and applies it once", async () => {
    await withCloud(async ({ fake, rt }) => {
      await rt.connect();
      const p = { project_id: "mock:ac-16c", message: "retry" };
      const before = (await rt.call("revisions.log", { project_id: "mock:ac-16c" })).length;
      fake.hangupNext(1);
      const c = await rt.call("revisions.commit", p);
      const keys = fake.requests.filter((r) => r.method === "revisions.commit").map((r) => r.idempotency_key);
      expect(keys.length).toBe(1);
      expect(keys[0]).toMatch(/^idk-/);
      expect((await rt.call("revisions.log", { project_id: "mock:ac-16c" })).length).toBe(before + 1);
      expect(c.id).toBeTruthy();
    });
  });

  it("reports an unknown outcome when the retries are used up", async () => {
    await withCloud(async ({ fake, rt }) => {
      await rt.connect();
      fake.failNext(5, 503);
      const err = await rt.call("revisions.commit", { project_id: "mock:ac-16c", message: "x" }, { timeoutMs: 2000 }).then(() => null, (e) => e);
      expect(err.code).toBe("E_TRANSPORT");
      expect(err.details?.outcome).toBe("unknown");
      expect(err.details?.idempotency_key).toBeTruthy();
    });
  });

  it("cancels a call: the fetch is aborted and the caller gets E_CANCELLED", async () => {
    await withCloud(async ({ rt }) => {
      await rt.connect();
      const ac = new AbortController();
      const p = rt.call("revisions.log", { project_id: "mock:ac-16c" }, { signal: ac.signal }).then(() => null, (e) => e);
      ac.abort();
      expect((await p).code).toBe("E_CANCELLED");
    });
  });

  it("delivers events from the socket, and resumes after a drop with a session.resynced", async () => {
    await withCloud(async ({ fake, rt, events }) => {
      await rt.connect();
      expect(fake.attaches).toEqual([0]);
      fake.emit({ type: "project.changed", project_id: "mock:ac-16c", files: ["scenes/a.html"], revision_id: null } as EngineEventData);
      await until(() => events.some((x) => x.e.type === "project.changed"));
      const seen = events.at(-1)!.seq;
      // drop: the channel reconnects from the last seq seen
      fake.dropEvents();
      fake.emit({ type: "project.changed", project_id: "mock:ac-16c", files: ["scenes/b.html"], revision_id: null } as EngineEventData);
      await until(() => fake.attaches.length === 2);
      expect(fake.attaches[1]).toBe(seen);
      await until(() => events.some((x) => x.e.type === "session.resynced"));
      // the host does not resume a session over HTTP (resumed:false): the missed event is covered by the resync, not replayed
      expect(events.filter((x) => x.e.type === "project.changed").length).toBe(1);
      fake.emit({ type: "project.changed", project_id: "mock:ac-16c", files: ["c"], revision_id: null } as never);
      await until(() => events.filter((x) => x.e.type === "project.changed").length === 2);
      expect(rt.state).toBe("open");
      const seqs = events.filter((x) => x.e.type !== "session.resynced").map((x) => x.seq);
      expect(seqs).toEqual([...seqs].sort((a, b) => a - b));
    });
  });

  it("gives up with state closed when the host stays away", async () => {
    await withCloud(async ({ fake, rt }) => {
      await rt.connect();
      await fake.close();
      await until(() => rt.state === "closed", 8000);
    });
  });

  it("works without an event stream when the host sends none", async () => {
    await withCloud(async ({ rt }) => {
      await rt.connect();
      expect(rt.state).toBe("open");
      expect((await rt.call("revisions.log", { project_id: "mock:ac-16c" })).length).toBeGreaterThan(0);
    }, { events: false });
  });
});

describe("CloudRuntime routing and capabilities", () => {
  it("runs a browser handler in the page and merges its capability", async () => {
    const fake = await startFakeCloud();
    const host = createCloudHost({ kind: "cloud" }, { ...cloudDeps(fake), runtime: { ...cloudDeps(fake).runtime, browser: {
      features: { "media.probe": { note: "in the page" } },
      handlers: { "media.probe": async () => ({}) as never },
    } } });
    const rt = host.connect(await host.lifecycle.open("mock:ac-16c"));
    await rt.connect();
    expect(rt.capabilities!.features["media.probe"]).toMatchObject({ supported: true, note: "in the page" });
    const before = fake.requests.length;
    await rt.call("project.check", { project_id: "mock:ac-16c" });
    expect(fake.requests.length).toBe(before + 1); // forwarded
    await rt.close();
    await fake.close();
  });

  it("derives project.snapshot, timeline.get and assets.list in the page from the host's source", async () => {
    await withCloud(async ({ fake, rt }) => {
      await rt.connect();
      for (const f of ["project.snapshot", "timeline.get", "assets.list"] as const) expect(rt.supports(f)).toBe(true);
      const before = fake.requests.length;
      const snap = await rt.call("project.snapshot", { project_id: "mock:ac-16c" });
      expect(snap.scenes.length).toBeGreaterThan(0);
      expect(snap.revision_id).toBeTruthy();
      expect(snap.tree).toMatch(/\S{8}/);
      const tl = await rt.call("timeline.get", { project_id: "mock:ac-16c" });
      expect(tl.total_frames).toBe(snap.composition.total_frames);
      expect(await rt.call("assets.list", { project_id: "mock:ac-16c" })).toEqual(snap.assets);
      expect(fake.requests.length).toBe(before); // never sent to the host as an rpc
      expect(fake.sources.length).toBe(3);
      // an older revision (Compare) comes from the host's read-only view of it, once per page; an unknown one says so
      const old = await rt.call("project.snapshot", { project_id: "mock:ac-16c", revision_id: "r1" });
      expect(old.revision_id).toBe("r1");
      expect(fake.sources.at(-1)).toContain("revision=r1");
      const n = fake.sources.length;
      await rt.call("project.snapshot", { project_id: "mock:ac-16c", revision_id: "r1" });
      expect(fake.sources.filter((u) => u.includes("revision=r1")).length).toBe(1);
      expect(fake.sources.length).toBe(n + 1); // only the current source, to see whether r1 became HEAD
      await expect(rt.call("project.snapshot", { project_id: "mock:ac-16c", revision_id: "zz" })).rejects.toMatchObject({ code: "E_REVISION_UNAVAILABLE" });
      // its scene documents load from that view's own preview name, not the current version's
      const doc = await rt.call("preview.live", { project_id: "mock:ac-16c", scene_id: old.scenes[0]!.id, revision_id: "r1" });
      expect(doc.url).toMatch(/^https:\/\/sr1-\d+\.preview\.test\//);
      await expect(rt.call("project.snapshot", { project_id: "mock:ac-16c", video_id: "v2" })).resolves.toBeTruthy();
      expect(fake.sources.at(-1)).toContain("video_id=v2");
    });
  });
});

describe("CloudHost preview error reports", () => {
  it("posts a preview error to the project's preview-error endpoint", async () => {
    const fake = await startFakeCloud();
    const host = createCloudHost({ kind: "cloud", api: "/api/studio/host" }, cloudDeps(fake));
    try {
      host.reportPreviewError!("mock:ac-16c", { code: "E_PREVIEW_HUNG", scene: "problem", message: "stopped responding", view: "review" });
      await until(() => fake.previewErrors.length === 1);
      expect(fake.previewErrors[0]).toEqual({ code: "E_PREVIEW_HUNG", scene: "problem", message: "stopped responding", view: "review" });
    } finally {
      await fake.close();
    }
  });
});

describe("CloudHost in-page checks", () => {
  it("advertises inspection, times and thumbnails and answers them in the page, not from the host", async () => {
    const fake = await startFakeCloud();
    const opened: string[] = [];
    const checkDriver = {
      open: async (_p: string, scene: { id: string }) => (
        opened.push(scene.id),
        { close() {}, call: async (op: string) => (op === "declared" ? { points: [], unknown: [], late: [] } : op === "capture" ? { unsupported: "canvas" } : null) }
      ),
    };
    const host = createCloudHost({ kind: "cloud", api: "/api/studio/host" }, { ...cloudDeps(fake), checkDriver });
    const rt = host.connect(await host.lifecycle.open("mock:ac-16c"));
    await rt.connect();
    for (const f of ["inspection.run", "times.read", "preview.frame"] as const) expect(rt.capabilities!.features[f]).toMatchObject({ supported: true, level: "limited" });
    const before = fake.requests.map((r) => r.method);
    const times = await rt.call("times.list", { project_id: "mock:ac-16c" });
    expect(times.complete).toBe(true);
    expect(opened.length).toBeGreaterThan(0);
    await expect(rt.call("preview.frame", { project_id: "mock:ac-16c", scene_id: opened[0]!, frame: 0 } as never)).rejects.toMatchObject({ code: "E_UNSUPPORTED" });
    expect(fake.requests.map((r) => r.method)).toEqual(before); // nothing went to the host as an rpc
    await rt.close();
    await fake.close();
  });
});
