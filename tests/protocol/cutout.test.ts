/**
 * media.cutout: a long-running job (start, get, cancel, `media.job` events). Requests are strict and bounded; the job
 * document carries frame progress, the declared output asset and the Core's report.
 */
import { describe, expect, it } from "vitest";
import { EngineEvent, METHODS } from "@mosio/protocol";

const job = { job_id: "job-1", kind: "media.cutout", state: "running", progress: { frames_done: 3, frames_total: 90 }, output: null, revision_id: null, error: null, report: null };

describe("media.cutout protocol shapes", () => {
  it("is a mutating, feature-gated job method with get and cancel", () => {
    expect(METHODS["media.cutout"].mutating).toBe(true);
    expect(METHODS["media.cutout"].feature).toBe("media.cutout");
    expect(METHODS["media.cutout_get"].mutating).toBe(false);
    expect(METHODS["media.cutout_cancel"].feature).toBe("media.cutout");
  });
  it("defaults mirror the CLI", () => {
    const p = METHODS["media.cutout"].params.parse({ project_id: "p", path: "assets/talk.mp4" });
    expect(p).toMatchObject({ model: "portrait", feather: 1, erode: 1, smooth: 0, keep_all: false, decontaminate: true });
    expect(p.clamp).toBeUndefined();
    expect(p.skip_empty).toBeUndefined();
  });
  it("requests are strict and bounded", () => {
    const ok = { project_id: "p", path: "assets/talk.mp4" };
    expect(METHODS["media.cutout"].params.safeParse({ ...ok, clamp: [12, 243], keep: ["10%,0,50%,100%"], drop: ["0,0,5,5"], smooth: 2, skip_empty: 3, as: "assets/cutouts/a.webm" }).success).toBe(true);
    for (const bad of [
      { ...ok, path: "../x.mp4" },
      { ...ok, as: "/abs.webm" },
      { ...ok, smooth: 9 },
      { ...ok, keep: ["1,2,3"] },
      { ...ok, drop: ["a,b,c,d"] },
      { ...ok, feather: 33 },
      { ...ok, clamp: [200, 100] },
      { ...ok, model: "Not A Model" },
      { ...ok, skip_empty: 95 },
      { ...ok, sneaky: 1 },
    ]) expect(METHODS["media.cutout"].params.safeParse(bad).success, JSON.stringify(bad)).toBe(false);
    expect(METHODS["media.cutout_cancel"].params.safeParse({ job_id: "" }).success).toBe(false);
  });
  it("a job document parses, and a newer state reads as unknown", () => {
    expect(METHODS["media.cutout"].result.parse(job).progress).toEqual({ frames_done: 3, frames_total: 90 });
    expect(METHODS["media.cutout_get"].result.parse({ ...job, state: "paused" }).state).toBe("unknown");
    const done = METHODS["media.cutout_get"].result.parse({ ...job, state: "succeeded", output: "assets/cutouts/talk-cutout.webm", revision_id: "abc123", report: { schema: "mosio.cutout/1", empty_frames: [4] } });
    expect(done.output).toBe("assets/cutouts/talk-cutout.webm");
    expect(done.report).toEqual({ schema: "mosio.cutout/1", empty_frames: [4] });
  });
  it("progress arrives as media.job events", () => {
    const e = EngineEvent.parse({ type: "media.job", job });
    expect(e.type).toBe("media.job");
    expect(EngineEvent.safeParse({ type: "media.job", job: { job_id: "x" } }).success).toBe(false);
  });
});
