/** Agent panel slot logic: context from the Player selection, provider choice, decision hook, host status view. */
import { describe, expect, it, vi } from "vitest";
import type { AgentHost, Proposal, ProviderInfo } from "@mosio/agent-protocol";
import type { AgentContextSelectionData } from "@mosio/protocol";
import { contextLine, framesLabel, hostView, pickProvider, revisionOfProposal, visualContextOf, withDecisionHook } from "../src/slots/agent-logic.ts";
import { startCommand } from "../src/state/agent-api.ts";

const sel = { schema: "mosio.selection/1", composition_id: "hook", element_id: "hook/title", frame: 12, mapping: "element" } as unknown as AgentContextSelectionData;
const provider = (id: string, o: Partial<ProviderInfo> = {}) => ({ id, name: id, license: "", auth: "", notes: "", test_only: false, available: true, ...o }) as ProviderInfo;

describe("visualContextOf", () => {
  it("passes the Player selection and fps; empty without a selection", () => {
    expect(visualContextOf(sel, 30)).toEqual({ selection: sel, fps: 30 });
    expect(visualContextOf(null, 30)).toEqual({});
    expect(visualContextOf({ schema: "other" } as unknown as AgentContextSelectionData, 30)).toEqual({});
  });
  it("describes the selection in one line", () => {
    expect(contextLine(sel)).toBe("hook/title · hook · frame 12 · mapping element");
    expect(contextLine({ schema: "mosio.selection/1", mapping: "coordinates" } as unknown as AgentContextSelectionData)).toBe("coordinates only · mapping coordinates");
  });
});

describe("pickProvider", () => {
  const all = [provider("mock", { test_only: true }), provider("claude", { available: false }), provider("codex")];
  it("never picks the test provider unless asked, and only a provider that can run", () => {
    expect(pickProvider(all, null)).toBe("codex");
    expect(pickProvider(all, "mock")).toBe("mock");
    expect(pickProvider(all, "claude")).toBeUndefined();
    expect(pickProvider([provider("mock", { test_only: true })], null)).toBeUndefined();
  });
});

describe("revisionOfProposal", () => {
  it("opens the revision a proposal created, else the one it started from", () => {
    expect(revisionOfProposal({ applied_revision: "r2", base_revision: "r1" })).toBe("r2");
    expect(revisionOfProposal({ applied_revision: null, base_revision: "r1" })).toBe("r1");
  });
});

describe("withDecisionHook", () => {
  const proposal = { id: "p1", status: "applied", applied_revision: "r2" } as Proposal;
  const base = { kind: "http", decideProposal: vi.fn(async () => proposal), providers: vi.fn(async function (this: unknown) { return this === base ? [] : "wrong this"; }) } as unknown as AgentHost;
  it("reports every decision with its result, and returns the result unchanged", async () => {
    const seen: [string, string][] = [];
    const h = withDecisionHook(base, (p, a) => seen.push([p.id, a]));
    expect(await h.decideProposal("p1", "approve", "dg")).toBe(proposal);
    expect(base.decideProposal).toHaveBeenCalledWith("p1", "approve", "dg");
    expect(seen).toEqual([["p1", "approve"]]);
    expect(h.kind).toBe("http");
    expect(await h.providers()).toEqual([]); // methods keep their host as `this`
  });
  it("does not hide a decision when the hook throws, nor call it when the decision fails", async () => {
    const h = withDecisionHook(base, () => {
      throw new Error("refresh failed");
    });
    expect(await h.decideProposal("p1", "approve")).toBe(proposal);
    const failing = { decideProposal: vi.fn(async () => Promise.reject(new Error("E_DIGEST"))) } as unknown as AgentHost;
    const hook = vi.fn();
    await expect(withDecisionHook(failing, hook).decideProposal("p1", "approve")).rejects.toThrow("E_DIGEST");
    expect(hook).not.toHaveBeenCalled();
  });
});

describe("host status", () => {
  it("labels frames and the not-running states with the command that starts a host", () => {
    expect(framesLabel(8)).toBe("Looked at 8 frames");
    expect(framesLabel(1)).toBe("Looked at 1 frame");
    expect(hostView(null, null)).toEqual({ kind: "checking" });
    expect(hostView({ running: true, project: "/p", version: "0.1.0" }, null)).toEqual({ kind: "running" });
    const down = hostView({ running: false, code: "E_AGENT_NOT_RUNNING", message: "Agent host not running: x", command: startCommand("/p", "/s/agent-token") }, null);
    expect(down).toMatchObject({ kind: "down", title: "Agent host not running", command: "mosio-agent serve /p --port 7421 --token-file /s/agent-token" });
    expect(hostView({ running: false, code: "E_AGENT_WRONG_PROJECT", message: "m", command: "c" }, null)).toMatchObject({ title: "Agent host serves another project" });
    expect(hostView(null, "boom")).toMatchObject({ kind: "down", command: null });
  });
  it("quotes paths with spaces in the start command", () => {
    expect(startCommand("/home/me/My Projects/a", "/s/agent-token", "http://127.0.0.1:7500")).toBe('mosio-agent serve "/home/me/My Projects/a" --port 7500 --token-file /s/agent-token');
  });
});
