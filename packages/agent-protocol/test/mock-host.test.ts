import { describe, expect, it } from "vitest";
import { type AgentEvent, HttpAgentHost, createMockHost, reduceAll } from "../src/index.ts";

const until = async (f: () => boolean | Promise<boolean>, ms = 3000) => {
  const t0 = Date.now();
  while (!(await f())) {
    if (Date.now() - t0 > ms) throw new Error("timeout");
    await new Promise((r) => setTimeout(r, 5));
  }
};

describe("mock host", () => {
  it("runs the review flow end to end through the AgentHost contract", async () => {
    const h = createMockHost({ stepMs: 0 });
    const s = await h.createSession("mock", "t");
    const seen: AgentEvent[] = [];
    const sub = h.subscribe(s.id, 0, (e) => seen.push(e));
    await h.prompt(s.id, "Pakai opsi A.");
    await until(() => seen.some((e) => e.kind === "turn.ended"));
    const st = reduceAll(s.id, seen);
    const p = Object.values(st.proposals)[0]!;
    expect(p.status).toBe("pending");
    await expect(h.decideProposal(p.id, "approve", "0".repeat(64))).rejects.toMatchObject({ code: "E_REVISION_CONFLICT" });
    await h.decideProposal(p.id, "approve", p.digest);
    await until(() => seen.some((e) => e.kind === "proposal.updated"));
    expect(reduceAll(s.id, seen).proposals[p.id]?.status).toBe("applied");
    expect(seen.map((e) => e.seq)).toEqual(seen.map((_, i) => i + 1));
    sub.close();
  });

  it("asks for permission and cancels cleanly", async () => {
    const h = createMockHost({ stepMs: 0 });
    const s = await h.createSession("mock");
    const seen: AgentEvent[] = [];
    h.subscribe(s.id, 0, (e) => seen.push(e));
    await h.prompt(s.id, "export the video");
    await until(() => seen.some((e) => e.kind === "permission.requested"));
    await expect(h.prompt(s.id, "again")).rejects.toMatchObject({ code: "E_TURN_ACTIVE" });
    expect(await h.cancel(s.id)).toBe(true);
    await until(() => seen.some((e) => e.kind === "turn.ended"));
    const st = reduceAll(s.id, seen);
    expect(Object.values(st.permissions)[0]?.outcome).toBe("cancelled");
    expect(st.turns[0]?.stopReason).toBe("cancelled");
  });

  it("rejects stale artifact edits", async () => {
    const h = createMockHost({ stepMs: 0 });
    const s = await h.createSession("mock");
    const seen: AgentEvent[] = [];
    h.subscribe(s.id, 0, (e) => seen.push(e));
    await h.prompt(s.id, "storyboard");
    await until(() => seen.some((e) => e.kind === "turn.ended"));
    const a = Object.values(reduceAll(s.id, seen).artifacts).find((x) => x.kind === "storyboard")!;
    await h.editArtifact(a.id, 1, a.data);
    await expect(h.editArtifact(a.id, 1, a.data)).rejects.toMatchObject({ code: "E_STALE_VERSION" });
  });
});

class FakeWS {
  static all: FakeWS[] = [];
  onopen: (() => void) | null = null;
  onmessage: ((m: { data: string }) => void) | null = null;
  onclose: (() => void) | null = null;
  onerror: (() => void) | null = null;
  constructor(public url: string) {
    FakeWS.all.push(this);
    setTimeout(() => this.onopen?.(), 0);
  }
  send() {}
  close() {
    this.onclose?.();
  }
}

describe("http host subscription", () => {
  it("resumes from the last seq after a drop and replays gaps over HTTP", async () => {
    const mk = (seq: number) => ({ schema: "mosio.agent.event/1", seq, id: `e${seq}`, session_id: "s", ts_ms: seq, kind: "notice", data: { text: `n${seq}` } });
    const fetched: string[] = [];
    const fakeFetch = (async (url: string) => {
      fetched.push(url);
      return new Response(JSON.stringify({ events: [mk(3), mk(4)] }), { status: 200 });
    }) as unknown as typeof fetch;
    const h = new HttpAgentHost({ baseUrl: "http://127.0.0.1:1", token: "t", fetch: fakeFetch, WebSocket: FakeWS as unknown as typeof WebSocket, backoff: [1, 2] });
    const got: number[] = [];
    const sub = h.subscribe("s", 0, (e) => got.push(e.seq));
    await until(() => FakeWS.all.length === 1);
    const ws1 = FakeWS.all[0]!;
    ws1.onmessage?.({ data: JSON.stringify(mk(1)) });
    ws1.onmessage?.({ data: JSON.stringify(mk(2)) });
    ws1.onmessage?.({ data: JSON.stringify(mk(2)) }); // duplicate
    ws1.onmessage?.({ data: "not json" });
    ws1.onmessage?.({ data: JSON.stringify(mk(5)) }); // gap → replay 3,4 over HTTP
    await until(() => got.length >= 4);
    expect(fetched[0]).toContain("since=2");
    ws1.close(); // drop → reconnect with since=4
    await until(() => FakeWS.all.length === 2);
    expect(FakeWS.all[1]!.url).toContain("since=4");
    expect(FakeWS.all[1]!.url).toContain("token=t");
    FakeWS.all[1]!.onmessage?.({ data: JSON.stringify(mk(5)) });
    await until(() => got.includes(5));
    expect(got).toEqual([1, 2, 3, 4, 5]);
    sub.close();
  });
});
