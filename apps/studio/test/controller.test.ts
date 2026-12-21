/**
 * The state model over a real runtime (the SDK mock: real ChannelAdapter + RuntimeServer over a loopback channel).
 * Proves: one store for every mode; project data is the runtime projection (same object as the SDK handle's
 * snapshot, refetched on change events, never edited locally); render jobs follow runtime events; selection mirrors
 * the Player.
 */
import { afterEach, describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";
import { createMockRuntime } from "@mosio/runtime/mock";
import { Store } from "@mosio/player";
import { StudioController, type PlayerLike } from "../src/state/controller.ts";
import type { selectionView } from "../src/state/model.ts";

type Sel = Parameters<typeof selectionView>[0];

const runtimeJs = readFileSync(new URL("../../../crates/mosio/src/runtime.js", import.meta.url), "utf8");
const P = "mock:ac-16c";
const until = async (f: () => boolean, ms = 5000) => {
  const t0 = Date.now();
  while (!f()) {
    if (Date.now() - t0 > ms) throw new Error("timeout");
    await new Promise((r) => setTimeout(r, 10));
  }
};

function fakePlayer() {
  const store = new Store<{ selection: Sel; status: string }>({ selection: null, status: "idle" });
  const loads: string[] = [];
  const seeks: number[] = [];
  const p: PlayerLike = {
    load: async (s) => void loads.push(s.projectId),
    store,
    interaction: { context: (i) => ({ schema: "mosio.selection/1", project_id: P, revision_id: null, composition_id: "kompresor", element_id: "kompresor/caption-02", frame: 162, scene_frame: 12, time_range: null, bounding_box: null, viewport_transform: null, source_reference: null, annotation: null, user_instruction: i, preview: { provider: "live-html", exact: false }, mapping: "element" }) },
    seek: (f) => void seeks.push(f),
  };
  return { p, store, loads, seeks };
}

let c: StudioController | null = null;
afterEach(() => {
  c?.dispose();
  c = null;
});

function make(extra: Partial<ConstructorParameters<typeof StudioController>[0]> = {}) {
  const fp = fakePlayer();
  const notices: string[] = [];
  c = new StudioController({ host: null, connectLocal: () => { throw new Error("no host"); }, connectMock: () => createMockRuntime({ runtimeJs, exactLatencyMs: 5 }), player: fp.p, notify: (n) => void notices.push(`${n.tone}: ${n.message}`), refreshDelayMs: 5, ...extra });
  return { c, fp, notices };
}

describe("StudioController over the mock runtime", () => {
  it("projects the runtime: snapshot is the SDK handle's object, revisions from the log, Player loaded once", async () => {
    const { c, fp } = make();
    await c.openMock(P);
    const s = c.state;
    expect(s.connection).toMatchObject({ status: "open", kind: "mock" });
    expect(s.connection.capabilities?.runtime.kind).toBe("mock");
    expect(s.project?.snapshot).toBe(c.handle!.last);
    expect(s.project?.snapshot?.scenes.map((x) => x.id)).toEqual(["hook", "kompresor", "aturan"]);
    expect(s.project?.revisions.length).toBeGreaterThanOrEqual(2);
    expect(s.project?.name).toBe(s.project?.snapshot?.name);
    expect(fp.loads).toEqual([P]);
  });

  it("switching modes changes only UI state: the project projection is the same object", async () => {
    const { c } = make();
    await c.openMock(P);
    const project = c.state.project;
    for (const m of ["review", "storyboard", "direct"] as const) {
      c.setMode(m);
      expect(c.state.mode).toBe(m);
      expect(c.state.project).toBe(project);
    }
    c.setMode("review");
    expect(c.state.inspectorTab).toBe("history");
  });

  it("refetches the projection after a runtime change (edit through the SDK), never patching it locally", async () => {
    const { c } = make();
    await c.openMock(P);
    const before = c.state.project!.snapshot!;
    await c.editText("kompresor/caption-02", "Kompresor bekerja keras");
    await until(() => c.state.project!.snapshot !== before);
    expect(c.state.project!.snapshot).toBe(c.handle!.last);
    expect(c.state.project!.snapshot!.tree).not.toBe(before.tree);
  });

  it("a text edit is its own revision: undo takes back that edit and nothing before it, redo brings it back", async () => {
    const { c } = make();
    await c.openMock(P);
    const before = c.state.project!.snapshot!;
    const revsBefore = c.state.project!.revisions.length;
    await c.editText("kompresor/caption-02", "Kompresor bekerja keras");
    await until(() => c!.state.project!.revisions.length > revsBefore);
    const edited = c.state.project!.snapshot!;
    expect(edited.revision_id).not.toBe(before.revision_id);
    expect(c.canUndo()).toBe(true);
    await c.undo();
    await until(() => c!.state.project!.snapshot!.tree === before.tree);
    await c.redo();
    await until(() => c!.state.project!.snapshot!.tree === edited.tree);
  });

  it("render: start → frame progress events → done; cancel; retry linked to the cancelled job", async () => {
    const { c } = make();
    await c.openMock(P);
    const a = await c.startRender();
    expect(c.state.inspectorTab).toBe("renders");
    await until(() => (c.state.renders.find((j) => j.job.job_id === a.job_id)?.job.progress?.frames_done ?? 0) > 0);
    await c.cancelRender(a.job_id);
    expect(c.state.renders.find((j) => j.job.job_id === a.job_id)?.job.state).toBe("cancelled");
    await new Promise((r) => setTimeout(r, 5)); // mock job ids are time-based
    const b = await c.retryRender(a.job_id);
    expect(b.job_id).not.toBe(a.job_id);
    await until(() => c.state.renders.find((j) => j.job.job_id === b.job_id)?.job.state === "succeeded");
    const rb = c.state.renders.find((j) => j.job.job_id === b.job_id)!;
    expect(rb.retryOf).toBe(a.job_id);
    expect(rb.finishedAt).not.toBeNull();
    expect(c.state.renders.map((j) => j.job.state)).toEqual(["succeeded", "cancelled"]);
  });

  it("an export on a host that sends no progress after the start (the cloud) is read until it ends", async () => {
    const { c } = make({
      renderPollMs: 10,
      connectMock: () => {
        const rt = createMockRuntime({ runtimeJs, exactLatencyMs: 5 });
        const send = rt.engine.emit;
        // the cloud emits render.progress only when the job is queued (and cancelled), never when the worker ends it
        rt.engine.emit = (e) => (e.type === "render.progress" && e.job.state !== "queued" ? undefined : send(e));
        return rt;
      },
    });
    await c.openMock(P);
    const job = await c.startRender();
    await until(() => c!.state.renders.find((j) => j.job.job_id === job.job_id)?.job.state === "succeeded");
    expect(c.state.renders.find((j) => j.job.job_id === job.job_id)!.finishedAt).not.toBeNull();
  });

  it("mirrors the Player selection with its mosio.selection/1 payload", async () => {
    const { c, fp } = make();
    await c.openMock(P);
    fp.store.set({ selection: { frame: 162, at: { x: 1, y: 1 }, pick: { element_id: "kompresor/caption-02", scene_id: "kompresor", rect: { x: 96, y: 1550, width: 800, height: 120 }, source_reference: { file: "scenes/kompresor.html", confidence: "attribute" }, mapping: "element", text: "Kompresor" } } as never });
    expect(c.state.selection).toMatchObject({ elementId: "kompresor/caption-02", sourceFile: "scenes/kompresor.html", frame: 162 });
    expect(c.state.selection?.payload?.schema).toBe("mosio.selection/1");
    fp.store.set({ selection: null });
    expect(c.state.selection).toBeNull();
  });

  it("seeks the Player to a scene start from the composition navigator", async () => {
    const { c, fp } = make();
    await c.openMock(P);
    const s = c.state.project!.snapshot!.scenes[1]!;
    c.seekScene(s.id);
    expect(fp.seeks).toEqual([s.start_frame]);
  });

  it("without the Studio host, opening a directory fails with a clear message and touches no state", async () => {
    const { c } = make();
    await expect(c.openProject("/tmp/x")).rejects.toThrow(/Studio host/);
    expect(c.state.project).toBeNull();
  });

  it("a project the host titles (Mosio Cloud) keeps that title over its mosio.json name, and its recipe", async () => {
    const opened = { projectId: P, ws: "", token: "", bridgeUrl: "" };
    for (const [titled, want] of [[true, "Promo Desember"], [false, null]] as const) {
      const host = {
        info: async () => ({ templates: [], recents: [], open: [], workspaceDir: "", coreCommit: null }),
        open: async () => ({ ...opened, name: "Promo Desember", titled, recipe: titled ? "Numbers and charts" : null }),
        create: async () => {
          throw new Error("unused");
        },
      };
      const { c } = make({ host: host as never, connectLocal: () => createMockRuntime({ runtimeJs, exactLatencyMs: 5 }) });
      await c.openProject("prj_x");
      const snapshotName = c.state.project?.snapshot?.name;
      expect(snapshotName).toBeTruthy();
      expect(snapshotName).not.toBe("Promo Desember");
      expect(c.state.project?.name).toBe(want ?? snapshotName);
      // the recipe the host says it started from stays on the project (the project menu shows it)
      expect(c.state.project?.recipe).toBe(titled ? "Numbers and charts" : null);
      c.dispose();
    }
  });

  it("?project= opens only a project already in recents; any other path waits in the Open dialog (no host call)", async () => {
    const calls: string[] = [];
    const host = {
      info: async () => ({ templates: [], recents: [{ projectId: "/p/known", name: "known", openedAt: "2026-11-25T00:00:00Z" }], open: [], workspaceDir: "/w", coreCommit: null }),
      open: async (dir: string) => {
        calls.push(dir);
        throw new Error("stop after the host call");
      },
      create: async () => {
        throw new Error("unused");
      },
    };
    const { c } = make({ host: host as never });
    await c.loadHost();
    expect(await c.openFromUrl("/home/u/Downloads/evil")).toBe("needs-confirmation");
    expect(calls).toEqual([]);
    expect(c.state).toMatchObject({ project: null, dialog: "open-project", openDraft: "/home/u/Downloads/evil" });
    await expect(c.openFromUrl("/p/known")).rejects.toThrow(/stop after the host call/);
    expect(calls).toEqual(["/p/known"]);
  });
});

describe("the agent on the timeline (agent.activity)", () => {
  const send = (c: StudioController, e: Record<string, unknown>) => (c as unknown as { onEvent(e: unknown): void }).onEvent({ type: "agent.activity", project_id: P, agent: { name: "Codex" }, ...e });

  it("an outside save with no agent event still gets its toast", async () => {
    const { c, notices } = make();
    await c.openMock(P);
    await c.handle!.revisions.commit("from somewhere else");
    await c.refresh();
    expect(notices.some((n) => n.startsWith("info: Updated by"))).toBe(true);
    expect(c.state.agent).toBeNull();
  });

  it("an agent's save is shown on the timeline (no toast), comparing what the person saw with what it made", async () => {
    const { c, notices } = make();
    await c.openMock(P);
    const before = c.state.project!.snapshot!.revision_id;
    const scene = c.state.project!.snapshot!.scenes[1]!;
    send(c, { state: "editing", files: [scene.src], element: "caption-02" });
    expect(c.state.agent).toMatchObject({ name: "Codex", phase: "editing", scenes: [scene.id], editBase: before });
    await c.handle!.revisions.commit("agent: edit");
    send(c, { state: "saved", files: [scene.src], summary: "Shorter caption" });
    await c.refresh();
    const after = c.state.project!.snapshot!.revision_id;
    expect(after).not.toBe(before);
    expect(c.state.agent?.save).toMatchObject({ scenes: [scene.id], before, after, changes: ["Shorter caption"] });
    expect(notices.filter((n) => n.startsWith("info: Updated by"))).toEqual([]);
    // Bandingkan: the compare opens on that version, the playhead at the scene
    c.compare(before, { frame: scene.start_frame });
    expect(c.state).toMatchObject({ compareWith: before, mode: "review" });
  });

  it("an event for another project is ignored", async () => {
    const { c } = make();
    await c.openMock(P);
    (c as unknown as { onEvent(e: unknown): void }).onEvent({ type: "agent.activity", project_id: "prj_other", state: "editing", agent: { name: "X" } });
    expect(c.state.agent).toBeNull();
  });
});
