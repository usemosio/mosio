/** CloudHost lifecycle (M6): project named by the page, no folder UI, preview label renewal, session / conflict / connection signals, SSE events. */
import { afterEach, describe, expect, it, vi } from "vitest";
import { MosioError } from "@mosio/protocol";
import type { EngineEventData } from "@mosio/protocol";
import { openHttpChannel, type EventSourceLike, type SeqCursor } from "../../packages/runtime/src/http.ts";
import type { RuntimeAdapter } from "../../packages/runtime/src/index.ts";
import { PreviewLabels, Signals, watchRuntime } from "../../apps/studio/src/host/cloud-lifecycle.ts";
import { createCloudHost } from "../../apps/studio/src/host/cloud.ts";
import { hostConfigFromPage } from "../../apps/studio/src/host/index.ts";
import type { HostSignal } from "../../apps/studio/src/host/types.ts";

afterEach(() => vi.useRealTimers());

const json = (status: number, body: unknown) => new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json" } });

describe("host config and the web dashboard link", () => {
  it("reads project, home and login from the meta", () => {
    const doc = { querySelector: () => ({ getAttribute: () => '{"kind":"cloud","api":"/api/studio/host","project":"p1","home":"/videos","login":"/masuk"}' }) } as unknown as Document;
    expect(hostConfigFromPage(doc)).toEqual({ kind: "cloud", api: "/api/studio/host", project: "p1", home: "/videos", login: "/masuk" });
  });

  it("names the project to open, hides the folder UI and points back to /videos", async () => {
    const fetch = vi.fn(async () => json(200, { projects: [{ id: "p1", name: "Promo", updated_at: "2026-12-10T00:00:00Z" }], templates: [] }));
    const host = createCloudHost({ kind: "cloud", project: "p1" }, { fetch: fetch as never, origin: "https://app.test" });
    const info = await host.lifecycle.info();
    expect(info.ui).toEqual({ openFolder: false, homeUrl: "/videos", startProject: "p1" });
    expect(info.recents.map((r) => r.projectId)).toEqual(["p1"]);
    expect(host.caps.openFolder).toBe(false);
  });

  it("never sends the person to another site from the config", async () => {
    const fetch = vi.fn(async () => json(200, { projects: [] }));
    const host = createCloudHost({ kind: "cloud", home: "https://evil.test/x" }, { fetch: fetch as never, origin: "https://app.test" });
    expect((await host.lifecycle.info()).ui?.homeUrl).toBe("/videos");
  });
});

describe("session ended", () => {
  it("says it once, with the sign-in link, and rejects with E_UNAUTHORIZED", async () => {
    const host = createCloudHost({ kind: "cloud", login: "/masuk" }, { fetch: (async () => json(401, { code: "E_UNAUTHORIZED" })) as never, origin: "https://app.test" });
    const seen: HostSignal[] = [];
    host.onSignal!((s) => seen.push(s));
    await expect(host.lifecycle.info()).rejects.toMatchObject({ code: "E_UNAUTHORIZED" });
    await expect(host.lifecycle.open("p1")).rejects.toMatchObject({ code: "E_UNAUTHORIZED" });
    expect(seen).toEqual([{ kind: "session_expired", loginUrl: "/masuk" }]);
  });
});

describe("watchRuntime", () => {
  function stub() {
    const listeners = new Set<(e: EngineEventData, seq: number) => void>();
    const states = new Set<(s: string) => void>();
    const rt = {
      kind: "cloud",
      state: "open",
      capabilities: null,
      connect: vi.fn(async () => ({})),
      call: vi.fn(async () => {
        throw new MosioError("E_REVISION_CONFLICT", "changed", { details: { kind: "project_edited" } });
      }),
      supports: () => false,
      subscribe: (f: never) => (listeners.add(f), () => listeners.delete(f)),
      onState: (f: never) => (states.add(f), () => states.delete(f)),
      close: vi.fn(async () => {}),
    };
    return { rt: rt as unknown as RuntimeAdapter, emit: (e: EngineEventData) => listeners.forEach((f) => f(e, 1)), state: (s: string) => states.forEach((f) => f(s)) };
  }
  const labels = () => new PreviewLabels(async () => ({ previewBase: "https://s1-{n}.p.test", previewTtlSecs: 21600 }));

  it("signals a lost write and still rejects it", async () => {
    const { rt } = stub();
    const signals = new Signals();
    const seen: string[] = [];
    signals.on((s) => seen.push(s.kind));
    const w = watchRuntime(rt, "p1", { signals, labels: labels(), loginUrl: "/" });
    await expect(w.call("revisions.commit", { project_id: "p1", message: "x" } as never)).rejects.toMatchObject({ code: "E_REVISION_CONFLICT" });
    expect(seen).toEqual(["conflict"]);
  });

  it("reports reconnecting, reconnected and offline, but not our own close", async () => {
    const s = stub();
    const signals = new Signals();
    const seen: string[] = [];
    signals.on((x) => seen.push(x.kind));
    const w = watchRuntime(s.rt, "p1", { signals, labels: labels(), loginUrl: "/" });
    s.state("reconnecting");
    s.state("open");
    s.state("closed");
    expect(seen).toEqual(["reconnecting", "reconnected", "offline"]);
    seen.length = 0;
    await w.close();
    s.state("closed");
    expect(seen).toEqual([]);
  });

  it("renews the preview label when the project gets a new version", async () => {
    const s = stub();
    const fetchLabel = vi.fn(async () => ({ previewBase: "https://s2-{n}.p.test", previewTtlSecs: 21600 }));
    const l = new PreviewLabels(fetchLabel);
    watchRuntime(s.rt, "p1", { signals: new Signals(), labels: l, loginUrl: "/" });
    s.emit({ type: "revision.created", project_id: "p1" } as never);
    s.emit({ type: "project.changed", project_id: "other", files: [], revision_id: null } as never);
    await vi.waitFor(() => expect(fetchLabel).toHaveBeenCalledTimes(1));
    expect(await l.base("p1")).toBe("https://s2-{n}.p.test");
    l.dispose();
  });
});

describe("PreviewLabels", () => {
  it("renews before the label expires", async () => {
    vi.useFakeTimers();
    const fetchLabel = vi.fn(async () => ({ previewBase: "https://new", previewTtlSecs: 21600 }));
    const l = new PreviewLabels(fetchLabel);
    const changed: (string | null)[] = [];
    l.onChange((_p, b) => changed.push(b));
    l.set("p1", { previewBase: "https://old", previewTtlSecs: 21600 });
    await vi.advanceTimersByTimeAsync(21600 * 1000 - 11 * 60_000);
    expect(fetchLabel).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(2 * 60_000);
    expect(fetchLabel).toHaveBeenCalledTimes(1);
    expect(changed).toEqual(["https://new"]);
    expect(await l.base("p1")).toBe("https://new");
    l.dispose();
  });

  it("asks again when the label it holds is about to end", async () => {
    vi.useFakeTimers();
    const fetchLabel = vi.fn(async () => ({ previewBase: "https://fresh", previewTtlSecs: 21600 }));
    const l = new PreviewLabels(fetchLabel);
    l.set("p1", { previewBase: "https://old", previewTtlSecs: 100 });
    vi.setSystemTime(Date.now() + 50_000);
    expect(await l.base("p1")).toBe("https://fresh");
    l.dispose();
  });

  it("retries once with a fresh label on E_PREVIEW_GONE, and no more", async () => {
    const fetchLabel = vi.fn(async () => ({ previewBase: "https://fresh", previewTtlSecs: 21600 }));
    const l = new PreviewLabels(fetchLabel);
    l.set("p1", { previewBase: "https://old", previewTtlSecs: 21600 });
    const used: string[] = [];
    const out = await l.run("p1", async (base) => {
      used.push(base);
      if (base === "https://old") throw Object.assign(new Error("gone"), { code: "E_PREVIEW_GONE" });
      return "ok";
    });
    expect(out).toBe("ok");
    expect(used).toEqual(["https://old", "https://fresh"]);
    await expect(l.run("p1", async () => { throw Object.assign(new Error("gone"), { code: "E_PREVIEW_GONE" }); })).rejects.toMatchObject({ code: "E_PREVIEW_GONE" });
    expect(fetchLabel).toHaveBeenCalledTimes(2);
    await expect(l.run("p1", async () => { throw new Error("other"); })).rejects.toThrow("other");
    l.dispose();
  });

  it("is unsupported when the host serves no preview origin", async () => {
    const l = new PreviewLabels(async () => ({ previewBase: null, previewTtlSecs: null }));
    await expect(l.run("p1", async () => 1)).rejects.toMatchObject({ code: "E_UNSUPPORTED" });
  });
});

describe("event stream over server-sent events", () => {
  class FakeES implements EventSourceLike {
    static last: FakeES;
    fns = new Map<string, ((e: { data?: unknown }) => void)[]>();
    closed = false;
    constructor(public url: string) {
      FakeES.last = this;
      queueMicrotask(() => this.fire("open", {}));
    }
    addEventListener(t: string, f: (e: { data?: unknown }) => void) {
      this.fns.set(t, [...(this.fns.get(t) ?? []), f]);
    }
    fire(t: string, e: { data?: unknown }) {
      (this.fns.get(t) ?? []).forEach((f) => f(e));
    }
    close() {
      this.closed = true;
    }
  }

  it("delivers frames, tracks the seq, and closes the channel when the stream breaks", async () => {
    const seq: SeqCursor = { value: 4 };
    const ch = await openHttpChannel({ rpcUrl: "/rpc", eventsUrl: (since) => `/events?since=${since}`, eventsTransport: "sse", EventSourceImpl: FakeES, seq });
    expect(FakeES.last.url).toBe("/events?since=4");
    const got: unknown[] = [];
    const closed: string[] = [];
    ch.onMessage((m) => got.push(m));
    ch.onClose((r) => closed.push(r));
    FakeES.last.fire("message", { data: JSON.stringify({ v: 2, seq: 5, event: { type: "project.changed" } }) });
    FakeES.last.fire("message", { data: "not json" });
    expect(got).toHaveLength(1);
    expect(seq.value).toBe(5);
    FakeES.last.fire("error", {});
    expect(FakeES.last.closed).toBe(true);
    expect(closed).toHaveLength(1);
  });

  it("fails to open when the stream cannot be reached", async () => {
    class Down extends FakeES {
      constructor(url: string) {
        super(url);
      }
    }
    Down.prototype.addEventListener = function (this: FakeES, t, f) {
      if (t === "error") queueMicrotask(() => f({}));
    };
    await expect(openHttpChannel({ rpcUrl: "/rpc", eventsUrl: () => "/events", eventsTransport: "sse", EventSourceImpl: Down })).rejects.toMatchObject({ code: "E_TRANSPORT" });
  });
});
