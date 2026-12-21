/**
 * The agent on the timeline: `agent.activity` events become who is editing which scene, the save "Bandingkan" compares
 * (from the version the person saw to the one the agent made), and an idle agent after a quiet spell; the boot screen
 * names the scenes it waits for.
 */
import { describe, expect, it } from "vitest";
import { EngineEvent } from "@mosio/protocol";
import { reduceAgent, scenesOf, withSavedHead, type AgentEvent } from "../src/state/agent-activity.ts";
import { shownPhase } from "../src/panels/AgentActivity.tsx";
import { bootMessage } from "../src/shell/boot-loader.ts";

const scenes = [
  { id: "hook", src: "scenes/hook.html" },
  { id: "proof", src: "scenes/proof.html" },
];
const ev = (state: AgentEvent["state"], extra: Partial<AgentEvent> = {}): AgentEvent => ({ type: "agent.activity", project_id: "prj_a", state, agent: { name: "Codex" }, files: ["scenes/proof.html"], ...extra });

describe("agent activity", () => {
  it("is a protocol event the runtime delivers (extra host fields are tolerated)", () => {
    const parsed = EngineEvent.safeParse({ ...ev("saved", { revision_id: "r2", summary: "Bigger stat" }), version: "abc", error: null });
    expect(parsed.success).toBe(true);
  });

  it("maps files to scenes by their src", () => {
    expect(scenesOf(["./scenes/proof.html", "shared/base.css", "scenes/proof.html"], scenes)).toEqual(["proof"]);
  });

  it("editing remembers the version the person saw; the save compares from it to the new one", () => {
    let a = reduceAgent(null, ev("editing", { element: "stat" }), { head: "r1", scenes, now: 1000 });
    expect(a).toMatchObject({ name: "Codex", phase: "editing", scenes: ["proof"], element: "stat", editBase: "r1" });
    // the Studio refreshed after a first project.changed: a second edit still compares from r1
    a = reduceAgent(a, ev("editing"), { head: "r1b", scenes, now: 1500 });
    expect(a.editBase).toBe("r1");
    a = reduceAgent(a, ev("saved", { revision_id: "r2", summary: "Bigger stat" }), { head: "r1b", scenes, now: 2000 });
    expect(a.phase).toBe("saved");
    expect(a.save).toMatchObject({ scenes: ["proof"], before: "r1", after: "r2", changes: ["Bigger stat"] });
    expect(a.editBase).toBeNull();
  });

  it("saves in a row on the same scene are one change; the default revision message is not a summary", () => {
    let a = reduceAgent(null, ev("editing"), { head: "r1", scenes, now: 0 });
    a = reduceAgent(a, ev("saved", { revision_id: "r2", element: "stat", summary: "agent: edit scenes/proof.html" }), { head: "r1", scenes, now: 10 });
    a = reduceAgent(a, ev("editing"), { head: "r2", scenes, now: 20 });
    a = reduceAgent(a, ev("saved", { revision_id: "r3", summary: "Shorter subtitle" }), { head: "r2", scenes, now: 30 });
    expect(a.save).toMatchObject({ before: "r1", after: "r3", changes: ["stat", "Shorter subtitle"] });
  });

  it("a save without a revision (edit_composition) takes the HEAD the Studio reads next", () => {
    let a = reduceAgent(null, ev("editing"), { head: "r1", scenes, now: 0 });
    a = reduceAgent(a, ev("saved"), { head: "r1", scenes, now: 10 });
    expect(a.save?.after).toBeNull();
    expect(withSavedHead(a, "r1")?.save?.after).toBeNull();
    expect(withSavedHead(a, "r2")?.save?.after).toBe("r2");
  });

  it("a failed check keeps the scene and says why; a quiet agent shows as idle", () => {
    let a = reduceAgent(null, ev("editing"), { head: "r1", scenes, now: 0 });
    a = reduceAgent(a, ev("check_failed", { files: [], error: { code: "W_GSAP_OFFSCREEN", message: "stat leaves the frame" } }), { head: "r1", scenes, now: 10 });
    expect(a).toMatchObject({ phase: "check_failed", scenes: ["proof"], error: { code: "W_GSAP_OFFSCREEN", message: "stat leaves the frame" } });
    expect(shownPhase(a, 60_000)).toBe("check_failed");
    expect(shownPhase(a, 10 + 121_000)).toBe("idle");
    const r = reduceAgent(a, ev("rendering", { files: [], job_id: "vid_1" }), { head: "r1", scenes, now: 20 });
    expect(r).toMatchObject({ phase: "rendering", jobId: "vid_1", scenes: [] });
  });

  it("the boot screen names the scenes the preview waits for", () => {
    const base = { busy: null, projectLoading: false, status: "loading", sceneNames: { proof: "Proof" } };
    expect(bootMessage({ ...base, loadingScenes: [] })).toBe("Menyiapkan preview…");
    expect(bootMessage({ ...base, projectLoading: true, loadingScenes: [] })).toBe("Membuka proyek…");
    expect(bootMessage({ ...base, loadingScenes: ["proof"] })).toBe("Memuat scene Proof…");
    expect(bootMessage({ ...base, loadingScenes: ["proof", "cta"] })).toBe("Memuat 2 scene: Proof, cta…");
  });
});
