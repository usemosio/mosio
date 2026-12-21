import { describe, expect, it } from "vitest";
import { AgentContextSelection, EventEnvelope, METHODS, RequestEnvelope, negotiate, intersectsUnsafe, SAFE_AREA_PRESETS } from "@mosio/protocol";

const sel = {
  schema: "mosio.selection/1", project_id: "p", revision_id: "v13", composition_id: "kompresor", element_id: "kompresor/caption-02",
  frame: 282, scene_frame: 162, time_range: { start: 120, end: 330 }, bounding_box: { x: 96, y: 1560, width: 720, height: 160 },
  viewport_transform: null, source_reference: { file: "scenes/kompresor.html", element_id: "kompresor/caption-02", confidence: "attribute" },
  annotation: null, user_instruction: "Naikkan caption", preview: { provider: "exact-frame", exact: true }, mapping: "element",
};

describe("protocol contracts", () => {
  it("accepts a full selection payload and enforces element mapping honesty", () => {
    expect(AgentContextSelection.safeParse(sel).success).toBe(true);
    expect(AgentContextSelection.safeParse({ ...sel, element_id: null }).success).toBe(false);
    expect(AgentContextSelection.safeParse({ ...sel, element_id: null, source_reference: null, mapping: "coordinates" }).success).toBe(true);
    expect(AgentContextSelection.safeParse({ ...sel, time_range: { start: 10, end: 5 } }).success).toBe(false);
  });
  it("rejects malformed envelopes and unknown event types", () => {
    expect(RequestEnvelope.safeParse({ v: 1, id: "1", method: "x", params: {} }).success).toBe(true);
    expect(RequestEnvelope.safeParse({ v: 1, method: "x" }).success).toBe(false);
    expect(EventEnvelope.safeParse({ v: 1, seq: 1, event: { type: "nope" } }).success).toBe(false);
  });
  it("negotiates versions", () => {
    expect(negotiate({ min: 1, max: 3 }, { min: 1, max: 2 })).toBe(2);
    expect(negotiate({ min: 3, max: 4 }, { min: 1, max: 2 })).toBeNull();
  });
  it("every method declares params/result schemas and mutating methods are marked", () => {
    for (const [name, m] of Object.entries(METHODS)) {
      expect(m.params, name).toBeDefined();
      expect(m.result, name).toBeDefined();
    }
    expect(METHODS["edit.style"].mutating).toBe(true);
    expect(METHODS["preview.frame"].mutating).toBe(false);
  });
  it("safe-area check flags a caption in the Reels unsafe band (design: v13 caption at y 1560)", () => {
    const reels = SAFE_AREA_PRESETS[0]!;
    expect(intersectsUnsafe({ x: 96, y: 1560, width: 720, height: 160 }, reels, 1080, 1920)).toBe(true);
    expect(intersectsUnsafe({ x: 96, y: 1400, width: 720, height: 160 }, reels, 1080, 1920)).toBe(false);
  });
});

import { revisionsFromCoreLog } from "@mosio/protocol";
it("revisions.log: newest-first, unique ids, identity from the FIRST occurrence (rollback re-append is a HEAD move)", () => {
  // shape the Core really writes (verified on the real Core): rollback re-appends a with parent = b
  const r = revisionsFromCoreLog([
    { id: "a", parent: null, message: "base", created_unix: 1 },
    { id: "b", parent: "a", message: "edit", created_unix: 2 },
    { id: "a", parent: "b", message: "rollback to a", created_unix: 3 },
  ], "a");
  expect(r.map((x) => x.id)).toEqual(["b", "a"]);
  const a = r.find((x) => x.id === "a")!;
  expect(a).toMatchObject({ parent: null, message: "base", head: true });
  // acyclic: walking parents from any node terminates
  for (const start of r) {
    const seen = new Set<string>();
    let cur: string | null = start.id;
    while (cur) {
      expect(seen.has(cur)).toBe(false);
      seen.add(cur);
      cur = r.find((x) => x.id === cur)?.parent ?? null;
    }
  }
});

// media tracks extend the timeline exactly like the Core (project.rs total_frames = max(scene program, tracks end))
import { layoutTimeline as layoutT7, resolveFrame as resolveT7, snapshotFromManifest as snapT7, tracksEnd as tracksEndT7 } from "@mosio/protocol";
describe("hybrid duration (media tracks)", () => {
  const scenes = [{ id: "a", frames: 60 }, { id: "b", frames: 60 }];
  const tracks = [{ id: "v", clips: [{ start: 0, frames: 90 }, { start: 100, frames: 200 }] }];
  it("total = max(scene program, last clip end)", () => {
    expect(tracksEndT7(tracks)).toBe(300);
    expect(layoutT7(scenes, [], tracksEndT7(tracks)).totalFrames).toBe(300);
    expect(layoutT7(scenes, [], 50).totalFrames).toBe(120); // scenes longer than tracks
    expect(layoutT7([], [], tracksEndT7(tracks)).totalFrames).toBe(300); // tracks only
    expect(tracksEndT7(undefined)).toBe(0);
  });
  it("frames past the scene program hold the last scene's final frame", () => {
    const r = resolveT7(layoutT7(scenes, [], 300), 250);
    expect(r.frame).toBe(250);
    expect(r.layers).toEqual([{ sceneId: "b", sceneIndex: 1, localFrame: 59, role: "solo" }]);
    expect(resolveT7(layoutT7([], [], 300), 10).layers).toEqual([]);
  });
  it("snapshots report the Core duration for hybrid manifests", () => {
    const s = snapT7({ mosio: 0, name: "h", width: 1920, height: 1080, fps: 30, scenes: [{ id: "a", src: "a.html", frames: 60 }], tracks }, { projectId: "p", revisionId: null });
    expect(s.composition.total_frames).toBe(300);
  });
});
