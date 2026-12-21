import { describe, expect, it } from "vitest";
import { buildDelta } from "../src/state/delta.ts";

const scenes = [{ id: "a", src: "scenes/a.html", start_frame: 0, frames: 90 }];

describe("buildDelta ignores review notes", () => {
  it("a note-only difference lists no shared-file line", () => {
    const d = buildDelta("t", "f", { changes: [{ file: "review/notes.json", kind: "modified" }, { file: "review/captures/n1.png", kind: "added" }], affected_scenes: [] }, scenes, scenes);
    expect(d.items).toEqual([]);
  });
  it("a real shared file still does", () => {
    const d = buildDelta("t", "f", { changes: [{ file: "assets/shared.css", kind: "modified" }], affected_scenes: [] }, scenes, scenes);
    expect(d.items).toHaveLength(1);
  });
});
