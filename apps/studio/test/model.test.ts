import { describe, expect, it } from "vitest";
import { initialState, isTerminal, renderFraction, reviewPair, selectionView, tabForMode, upsertRenderJob, type RenderJob } from "../src/state/model.ts";
import { matchShortcut, findShortcut } from "../src/state/shortcuts.ts";
import type { RevisionInfoData } from "@mosio/protocol";

const job = (id: string, state: RenderJob["state"], progress: RenderJob["progress"] = null): RenderJob => ({ job_id: id, state, preset: "default", progress, output: null, revision_id: null, error: null, report: null });

describe("render job projection", () => {
  it("adds new jobs newest first and keeps the start time", () => {
    let jobs = upsertRenderJob([], job("a", "queued"), "p", 100);
    jobs = upsertRenderJob(jobs, job("b", "running"), "p", 200);
    expect(jobs.map((j) => j.job.job_id)).toEqual(["b", "a"]);
    jobs = upsertRenderJob(jobs, job("a", "running"), "p", 300);
    expect(jobs.find((j) => j.job.job_id === "a")).toMatchObject({ startedAt: 100, updatedAt: 300, finishedAt: null });
  });
  it("never moves a job backwards (late queued result, events after a terminal state)", () => {
    let jobs = upsertRenderJob([], job("a", "running"), "p", 1);
    jobs = upsertRenderJob(jobs, job("a", "queued"), "p", 2);
    expect(jobs[0]!.job.state).toBe("running");
    jobs = upsertRenderJob(jobs, job("a", "cancelled"), "p", 3);
    expect(jobs[0]).toMatchObject({ finishedAt: 3 });
    jobs = upsertRenderJob(jobs, job("a", "running"), "p", 4);
    jobs = upsertRenderJob(jobs, job("a", "succeeded"), "p", 5);
    expect(jobs[0]!.job.state).toBe("cancelled");
  });
  it("keeps the retry link when the render.start result arrives after the job's first progress event", () => {
    let jobs = upsertRenderJob([], job("b", "running"), "p", 1); // event first (bridge emits before replying)
    jobs = upsertRenderJob(jobs, job("b", "queued"), "p", 2, "a"); // then the start result with the link
    expect(jobs[0]).toMatchObject({ retryOf: "a", job: { state: "running" } });
    jobs = upsertRenderJob(jobs, job("b", "succeeded"), "p", 3);
    jobs = upsertRenderJob(jobs, job("b", "queued"), "p", 4, "x");
    expect(jobs[0]).toMatchObject({ retryOf: "a", job: { state: "succeeded" } });
  });
  it("keeps the last known frame progress and the retry link", () => {
    let jobs = upsertRenderJob([], job("r", "running", { frames_done: 3, frames_total: 10 }), "p", 1, "a");
    jobs = upsertRenderJob(jobs, job("r", "running"), "p", 2);
    expect(jobs[0]!.job.progress).toEqual({ frames_done: 3, frames_total: 10 });
    expect(jobs[0]!.retryOf).toBe("a");
  });
  it("reports a fraction only when the runtime gives frame progress", () => {
    expect(renderFraction(job("x", "running"))).toBeNull(); // local Core CLI v0: no progress
    expect(renderFraction(job("x", "running", { frames_done: 45, frames_total: 90 }))).toBe(0.5);
    expect(renderFraction(job("x", "succeeded"))).toBe(1);
    expect(renderFraction(job("x", "cancelled"))).toBeNull();
    expect(isTerminal("failed")).toBe(true);
    expect(isTerminal("running")).toBe(false);
  });
});

describe("modes and selection", () => {
  it("Review opens History; other modes keep the user's tab", () => {
    expect(tabForMode("review", "props")).toBe("history");
    expect(tabForMode("storyboard", "renders")).toBe("renders");
    expect(tabForMode("direct", "diagnostics")).toBe("diagnostics");
  });
  it("Review compares the previous revision with HEAD (log is newest first)", () => {
    const r = (id: string) => ({ id }) as RevisionInfoData;
    expect(reviewPair([r("c")])).toBeNull();
    expect(reviewPair([r("c"), r("b"), r("a")])).toEqual({ a: r("b"), b: r("c") });
  });
  it("Review skips the revisions that only record a review note edit", () => {
    const r = (id: string, message: string) => ({ id, message }) as RevisionInfoData;
    const log = [r("e", "notes: resolved n1"), r("d", "notes: reply n1"), r("c", "sharper hook"), r("b", "notes: add n1"), r("a", "base")];
    expect(reviewPair(log)).toEqual({ a: r("a", "base"), b: r("c", "sharper hook") });
    expect(reviewPair([r("b", "notes: add n1"), r("a", "base")])).toBeNull();
  });
  it("a note revision is never a side of the pair: not HEAD, not the chosen version", () => {
    const r = (id: string, message: string) => ({ id, message }) as RevisionInfoData;
    const log = [r("e", "notes: reply n1"), r("d", "second cut"), r("c", "notes: add n1"), r("b", "first cut"), r("a", "base")];
    expect(reviewPair(log, "b")).toEqual({ a: r("b", "first cut"), b: r("d", "second cut") });
    expect(reviewPair(log, "c")).toEqual({ a: r("b", "first cut"), b: r("d", "second cut") });
    expect(reviewPair(log, "d")).toEqual({ a: r("b", "first cut"), b: r("d", "second cut") });
  });
  it("maps a Player selection to the inspector view", () => {
    const v = selectionView(
      { frame: 120, pick: { element_id: "hook/title", scene_id: "hook", rect: { x: 1, y: 2, width: 3, height: 4 }, source_reference: { file: "scenes/01-hook.html" }, mapping: "element", tag: "h1", text: "Faster" } },
      null,
    );
    expect(v).toEqual({ elementId: "hook/title", sceneId: "hook", rect: { x: 1, y: 2, width: 3, height: 4 }, text: "Faster", tag: "h1", sourceFile: "scenes/01-hook.html", mapping: "element", frame: 120, payload: null });
    expect(selectionView(null, null)).toBeNull();
  });
  it("starts with no project data at all", () => {
    const s = initialState();
    expect(s.project).toBeNull();
    expect(s.mode).toBe("direct");
  });
});

describe("shortcuts", () => {
  const ev = (o: Partial<{ key: string; code: string; ctrlKey: boolean; metaKey: boolean; shiftKey: boolean; altKey: boolean }>) => ({ key: "", code: "", ctrlKey: false, metaKey: false, shiftKey: false, altKey: false, ...o });
  it("matches by modifier set and key, digits by code (Shift turns 1 into !)", () => {
    expect(matchShortcut("Ctrl K", ev({ key: "k", code: "KeyK", ctrlKey: true }))).toBe(true);
    expect(matchShortcut("Ctrl K", ev({ key: "k", code: "KeyK", metaKey: true }))).toBe(true);
    expect(matchShortcut("Ctrl K", ev({ key: "K", code: "KeyK", ctrlKey: true, shiftKey: true }))).toBe(false);
    expect(findShortcut(ev({ key: "!", code: "Digit1", ctrlKey: true, shiftKey: true }))).toBe("modeDirect");
    expect(findShortcut(ev({ key: "k" }))).toBeNull(); // plain K stays the Player's play/pause
  });
  it("undo, redo and the shortcut list", () => {
    expect(findShortcut(ev({ key: "z", code: "KeyZ", ctrlKey: true }))).toBe("undo");
    expect(findShortcut(ev({ key: "Z", code: "KeyZ", metaKey: true, shiftKey: true }))).toBe("redo");
    expect(findShortcut(ev({ key: "?", code: "Slash", shiftKey: true }))).toBe("shortcuts");
    expect(findShortcut(ev({ key: "?", code: "Slash", shiftKey: true, ctrlKey: true }))).toBeNull();
  });
});
