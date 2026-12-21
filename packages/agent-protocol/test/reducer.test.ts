import { describe, expect, it } from "vitest";
import { type AgentEvent, EVENT_SCHEMA, emptyThread, parseEvent, reduce, reduceAll, statusOf, stepsSummary, visibleTools } from "../src/index.ts";

let seq = 0;
const ev = (kind: string, data: Record<string, unknown> = {}, turn = "t1", ts = 1000 + seq * 100): AgentEvent => ({ schema: EVENT_SCHEMA, seq: ++seq, id: `e${seq}`, session_id: "s", ts_ms: ts, turn_id: turn, kind, data });

describe("reducer", () => {
  it("builds turns, merges streamed chunks and tracks tools, plan and usage", () => {
    seq = 0;
    const evs = [
      ev("turn.started", { text: "Raise the caption", context: [{ kind: "element", label: "caption-02" }] }),
      ev("session.state", { state: "running" }),
      ev("plan", { entries: [{ content: "Read", priority: "medium", status: "in_progress" }] }),
      ev("message.chunk", { role: "agent", text: "Let me " }),
      ev("message.chunk", { role: "agent", text: "look." }),
      ev("tool.call", { toolCallId: "c1", title: "mosio · get_project", kind: "read", status: "pending" }),
      ev("mosio.tool.started", { call_id: "m1", tool: "get_project" }),
      ev("mosio.tool.finished", { call_id: "m1", tool: "get_project", ok: true }),
      ev("tool.update", { toolCallId: "c1", status: "completed", content: [{ type: "content", content: { type: "text", text: "{}" } }] }),
      ev("message.chunk", { role: "agent", text: "Done." }),
      ev("usage", { used: 2400, size: 200000, cost: null }),
      ev("turn.ended", { stop_reason: "end_turn" }),
      ev("session.state", { state: "ready" }),
    ];
    const s = reduceAll("s", evs);
    expect(s.turns).toHaveLength(1);
    const t = s.turns[0]!;
    expect(t.user?.text).toBe("Raise the caption");
    expect(t.user?.chips[0]?.label).toBe("caption-02");
    expect(t.items.filter((i) => i.type === "text").map((i) => (i as { text: string }).text)).toEqual(["Let me look.", "Done."]);
    expect(visibleTools(t)).toHaveLength(1);
    expect(visibleTools(t)[0]?.status).toBe("completed");
    expect(t.tools).toHaveLength(2);
    expect(t.plan?.[0]?.content).toBe("Read");
    expect(t.stopReason).toBe("end_turn");
    expect(s.usage).toEqual({ used: 2400, size: 200000, cost: null });
    expect(stepsSummary(t)).toMatch(/^Read 1 item · \d+\.\d s$/);
    expect(statusOf(s)).toEqual({ text: "Your turn", tone: "blue" });
  });

  it("ignores duplicates and flags gaps without applying them", () => {
    seq = 0;
    const a = ev("turn.started", { text: "x" });
    const b = ev("message.chunk", { role: "agent", text: "hi" });
    let s = reduce(reduce(emptyThread("s"), a), b);
    const same = reduce(s, b);
    expect(same).toBe(s);
    seq = 5;
    const far = ev("message.chunk", { role: "agent", text: "late" });
    s = reduce(s, far);
    expect(s.gap).toBe(true);
    expect(s.lastSeq).toBe(2);
  });

  it("follows permission, proposal and artifact lifecycles", () => {
    seq = 0;
    const s = reduceAll("s", [
      ev("turn.started", { text: "apply" }),
      ev("permission.requested", { request_id: "p1", source: "mosio", class: "write_project", key: "tool:apply_project_patch", options: [{ optionId: "allow_once", name: "Allow once", kind: "allow_once" }], expires_at_ms: 9e12, details: {} }),
      ev("session.state", { state: "awaiting_permission" }),
      ev("proposal.created", { id: "pr1", status: "pending", title: "T", changes: [], diff: {} }),
      ev("artifact.created", { id: "a1", kind: "storyboard", status: "proposed", version: 1, data: { frames: [] } }),
    ]);
    expect(statusOf(s).text).toBe("Needs approval");
    const s2 = reduceAll("s", [
      ...[1, 2, 3, 4, 5].map((n) => ({ ...ev("x"), seq: n })).slice(0, 0),
    ]);
    expect(s2.turns).toHaveLength(0);
    seq = 5;
    const s3 = [ev("permission.resolved", { request_id: "p1", outcome: "allowed", by: "user" }, "t1"), ev("session.state", { state: "ready" }), ev("proposal.updated", { id: "pr1", status: "applied", title: "T", changes: [], diff: {} }, undefined as unknown as string)].reduce(reduce, s);
    expect(s3.permissions.p1?.outcome).toBe("allowed");
    expect(s3.proposals.pr1?.status).toBe("applied");
    expect(s3.turns[0]!.items.map((i) => i.type)).toEqual(["permission", "proposal", "artifact"]);
    expect(statusOf(s3).text).toBe("Your turn");
  });

  it("validates wire events", () => {
    expect(parseEvent({ schema: EVENT_SCHEMA, seq: 1, id: "a", session_id: "s", ts_ms: 1, kind: "x", data: {} })).not.toBeNull();
    expect(parseEvent({ schema: "other", seq: 1 })).toBeNull();
    expect(parseEvent({ schema: EVENT_SCHEMA, seq: 0, id: "a", session_id: "s", ts_ms: 1, kind: "x" })).toBeNull();
    expect(parseEvent("<script>")).toBeNull();
  });
});
