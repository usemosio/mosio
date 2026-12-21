/** Drawing and note kinds in the simple Review: the pure shapes, the agent request text and the note being composed. */
import { describe, expect, it } from "vitest";
import type { NoteData } from "@mosio/protocol";
import { captureShape, clock, drawingFromDrag, drawingsText, kindOf, noteText, notesPrompt } from "../src/notes/draw.ts";
import { NotesStore, freshCompose, type NotesBackend } from "../src/notes/store.ts";

const rate = { num: 30, den: 1 };
const note = (id: string, over: Record<string, unknown> = {}): NoteData =>
  ({ id, created: "t", updated: "t", author: { kind: "human", id: "studio" }, revision: { id: "r", tree: "t" }, time: { fps: rate, frame: 60, time_s: 2 }, text: `note ${id}`, replies: [], status: "open", ...over }) as NoteData;
const scenes = [
  { id: "title", start_frame: 0, frames: 150 },
  { id: "png-flow", start_frame: 150, frames: 300, title: "Alur PNG" },
];

describe("drawings from a drag", () => {
  it("makes a normalised box, an arrow and a pen stroke, and drops what is too small", () => {
    expect(drawingFromDrag("rect", [{ x: 300, y: 200 }, { x: 100, y: 50 }], "#ff4d6d")).toEqual({ type: "rect", color: "#ff4d6d", x: 100, y: 50, width: 200, height: 150 });
    expect(drawingFromDrag("arrow", [{ x: 0, y: 0 }, { x: 30, y: 40 }], "#fff")).toMatchObject({ type: "arrow", from: { x: 0, y: 0 }, to: { x: 30, y: 40 } });
    const pen = drawingFromDrag("pen", Array.from({ length: 100 }, (_, i) => ({ x: i * 5, y: i })), "#ffd24d");
    expect(pen?.type === "pen" && pen.points.length).toBeGreaterThan(20);
    expect(drawingFromDrag("rect", [{ x: 5, y: 5 }, { x: 9, y: 400 }], "#fff")).toBeNull();
    expect(drawingFromDrag("arrow", [{ x: 5, y: 5 }, { x: 6, y: 6 }], "#fff")).toBeNull();
    expect(drawingFromDrag("pen", [{ x: 5, y: 5 }, { x: 5.5, y: 5 }], "#fff")).toBeNull();
  });
  it("keeps drawings inside the 1600x900 space", () => {
    expect(drawingFromDrag("arrow", [{ x: -50, y: 5000 }, { x: 4000, y: 10 }], "#fff")).toMatchObject({ from: { x: 0, y: 900 }, to: { x: 1600, y: 10 } });
  });
  it("hands the Core a box around the first drawing, in composition pixels", () => {
    const d = drawingFromDrag("rect", [{ x: 160, y: 90 }, { x: 320, y: 180 }], "#fff")!;
    expect(captureShape([d], { w: 1920, h: 1080 })).toEqual({ kind: "box", rect: { x: 192, y: 108, width: 192, height: 108 } });
    expect(captureShape([], { w: 1920, h: 1080 })).toBeUndefined();
  });
});

describe("note kinds and the agent request", () => {
  it("reads the kind of older notes from their range", () => {
    expect(kindOf(note("n1"))).toBe("frame");
    expect(kindOf(note("n2", { time: { fps: rate, frame: 1, time_s: 0, end_frame: 9, end_time_s: 1 } }))).toBe("range");
    expect(kindOf(note("n3", { kind: "audio" }))).toBe("audio");
  });
  it("writes a line per open note with where it is and what was drawn", () => {
    const drawn = note("n1", { drawings: [{ type: "rect", color: "#fff", x: 320, y: 450, width: 10, height: 10 }, { type: "arrow", color: "#fff", from: { x: 0, y: 0 }, to: { x: 1120, y: 720 } }, { type: "pen", color: "#fff", points: [] }] });
    expect(noteText(drawn, scenes)).toBe("- [0:02 (scene title)] note n1 (kotak di x20% y50%, panah ke x70% y80%, coretan)");
    expect(noteText(note("n2", { kind: "transition", time: { fps: rate, frame: 150, time_s: 5 } }), scenes)).toBe("- [transisi title → Alur PNG] note n2");
    expect(noteText(note("n3", { kind: "audio", time: { fps: rate, frame: 900, time_s: 30, end_frame: 1080, end_time_s: 36 } }), scenes)).toBe("- [suara 0:30–0:36] note n3");
    expect(drawingsText([])).toBe("");
    const p = notesPrompt([drawn, note("n9", { status: "resolved" })], scenes, "demo", "v3");
    expect(p.split("\n")).toHaveLength(2);
    expect(p.startsWith("Perbaiki video demo (v3) sesuai catatan ini:")).toBe(true);
    expect(clock(65)).toBe("1:05");
  });
});

describe("the note being composed", () => {
  const backend = () => {
    const calls: unknown[] = [];
    const b = {
      notes: { list: async () => ({ counts: { open: 0, resolved: 0, "wont-fix": 0 }, notes: [] }), get: async () => ({ capture_url: null, source: null, changed_since_note: false }), add: async (p: unknown) => void calls.push(p), reply: async () => {}, resolve: async () => {} },
      snapshot: async () => ({}),
    } as unknown as NotesBackend;
    return { b, calls };
  };
  it("draws, undoes, clears and restores, and goes back to a frame note when a tool is picked", () => {
    const s = new NotesStore();
    const d = drawingFromDrag("rect", [{ x: 0, y: 0 }, { x: 100, y: 100 }], "#fff")!;
    s.addDrawing(d, 42);
    expect(s.get().compose.frame).toBe(42);
    s.addDrawing(d, 50);
    s.undoDrawing();
    expect(s.get().compose.drawings).toHaveLength(1);
    const prev = s.clearDrawings();
    expect(s.get().compose.drawings).toHaveLength(0);
    s.restoreDrawings(prev);
    expect(s.get().compose.drawings).toHaveLength(1);
    s.startNote("audio", { frame: 10, endFrame: 20 });
    s.setComposeTool("pen");
    expect(s.get().compose).toMatchObject({ kind: "frame", tool: "pen", frame: null });
    s.setComposeTool("pen");
    expect(s.get().compose.tool).toBeNull();
  });
  it("sends kind, range and drawings with the note and resets afterwards", async () => {
    const s = new NotesStore();
    const { b, calls } = backend();
    s.retain({ backend: b });
    await new Promise((r) => setTimeout(r, 0));
    s.startNote("range", { frame: 30, endFrame: 90 });
    s.addDrawing(drawingFromDrag("arrow", [{ x: 0, y: 0 }, { x: 160, y: 90 }], "#ff4d6d")!, 30);
    expect(await s.addCompose("pelan", 10, { w: 1920, h: 1080 })).toBe(true);
    expect(calls[0]).toMatchObject({ frame: 30, end_frame: 90, kind: "range", text: "pelan", shape: { kind: "arrow" }, drawings: [{ type: "arrow" }] });
    expect(s.get().compose).toEqual(freshCompose());
  });
});
