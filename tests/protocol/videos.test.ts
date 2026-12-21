import { describe, expect, it } from "vitest";
import { METHODS, FEATURES, ProjectSnapshot, VideoId, featureOf, videoRate } from "@mosio/protocol";

describe("videos protocol schema", () => {
  it("registers the three methods behind the `videos` feature, and only duplicate mutates", () => {
    expect(FEATURES).toContain("videos");
    for (const m of ["videos.list", "videos.duplicate", "videos.set_active"] as const) expect(featureOf(m, {})).toBe("videos");
    expect([METHODS["videos.list"].mutating, METHODS["videos.duplicate"].mutating, METHODS["videos.set_active"].mutating]).toEqual([false, true, false]);
  });

  it("validates video ids like the Core (E_VIDEO_ID)", () => {
    for (const ok of ["main", "9x16", "vertical-15s", "a"]) expect(VideoId.safeParse(ok).success, ok).toBe(true);
    for (const bad of ["", "Main", "-x", "a_b", "a/b", "../x", "x".repeat(33), "a b"]) expect(VideoId.safeParse(bad).success, bad).toBe(false);
  });

  it("duplicate takes a ratio or a size, never both, with even sides", () => {
    const p = METHODS["videos.duplicate"].params;
    const base = { project_id: "/p", video_id: "main", new_id: "vertical" };
    expect(p.safeParse({ ...base, ratio: "9:16", name: "9:16" }).success).toBe(true);
    expect(p.safeParse({ ...base, size: { width: 1080, height: 1920 } }).success).toBe(true);
    expect(p.safeParse({ ...base, ratio: "9:16", size: { width: 1080, height: 1920 } }).success).toBe(false);
    expect(p.safeParse({ ...base, size: { width: 1081, height: 1920 } }).success).toBe(false);
    expect(p.safeParse({ ...base, ratio: "9-16" }).success).toBe(false);
    expect(p.safeParse({ ...base, new_id: "Bad_ID" }).success).toBe(false);
    expect(p.safeParse({ ...base, extra: 1 }).success).toBe(false);
  });

  it("render.plan and render.start take an optional video_id", () => {
    for (const m of ["render.plan", "render.start"] as const) {
      expect(METHODS[m].params.safeParse({ project_id: "/p" }).success).toBe(true);
      expect(METHODS[m].params.safeParse({ project_id: "/p", video_id: "vertical" }).success).toBe(true);
      expect(METHODS[m].params.safeParse({ project_id: "/p", video_id: "Vertical" }).success).toBe(false);
    }
  });

  it("the snapshot's videos are optional and additive", () => {
    const base = {
      project_id: "/p", name: "n", format_version: 1, revision_id: null, dirty: null, seq: 0, scenes: [], transitions: [], audio: [], assets: [],
      composition: { width: 2, height: 2, rate: { num: 30, den: 1 }, total_frames: 0, background: "#000", seed: 0, libraries: [] },
    };
    expect(ProjectSnapshot.parse(base).videos).toBeUndefined();
    const v = { id: "main", name: null, primary: true, active: false, default: true, width: 2, height: 2, fps: 30, frames: 1, scenes: 1 };
    expect(ProjectSnapshot.parse({ ...base, videos: [v], active_video: null }).videos).toHaveLength(1);
    expect(videoRate({ fps: { num: 30000, den: 1001 } })).toEqual({ num: 30000, den: 1001 });
    expect(videoRate({ fps: 24 })).toEqual({ num: 24, den: 1 });
  });
});
