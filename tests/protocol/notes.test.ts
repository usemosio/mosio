/**
 * notes.* protocol shapes (the local-server guards, at the schema): requests are strict and bounded, the author is never a client
 * field, results keep what a newer Core adds and read unknown enum values as "unknown".
 */
import { describe, expect, it } from "vitest";
import { METHODS, NoteParams, NoteSchema, featureOf } from "@mosio/protocol";

const box = { kind: "box", rect: { x: 1, y: 2, width: 30, height: 40 } };
const add = (extra: object) => METHODS["notes.add"].params.safeParse({ project_id: "p", frame: 60, text: "tighten", ...extra });

describe("notes.* requests", () => {
  it("accepts every shape kind and a time range", () => {
    for (const shape of [{ kind: "point", at: { x: 1, y: 2 } }, box, { kind: "arrow", from: { x: 0, y: 0 }, to: { x: 5, y: 5 } }, { kind: "stroke", points: [{ x: 0, y: 0 }, { x: 1, y: 1 }] }]) expect(add({ shape }).success, shape.kind).toBe(true);
    expect(add({ end_frame: 90, shape: box }).success).toBe(true);
    expect(add({}).success).toBe(true); // a note on a time only
  });
  it("takes an optional kind and drawings (1600x900 space) and refuses bad ones; a result keeps them and reads old notes without", () => {
    const drawings = [{ type: "rect", color: "#ff4d6d", x: 1, y: 2, width: 3, height: 4 }, { type: "arrow", color: "#2f6bff", from: { x: 0, y: 0 }, to: { x: 5, y: 5 } }, { type: "pen", color: "#ffd24d", points: [{ x: 0, y: 0 }, { x: 1, y: 1 }] }];
    expect(add({ kind: "transition", drawings }).success).toBe(true);
    expect(add({ kind: "scribble" }).success).toBe(false);
    expect(add({ drawings: [{ type: "rect", color: "red", x: 0, y: 0, width: 1, height: 1 }] }).success).toBe(false);
    expect(add({ drawings: [{ type: "pen", color: "#ffffff", points: [{ x: 0, y: 0 }] }] }).success).toBe(false);
    const n = { id: "n1", created: "t", updated: "t", author: { kind: "human", id: "studio" }, revision: { id: null, tree: "t" }, time: { fps: { num: 30, den: 1 }, frame: 1, time_s: 0.03 }, text: "x", replies: [], status: "open" };
    const out = NoteSchema.parse({ ...n, kind: "audio", drawings });
    expect([out.kind, out.drawings?.length]).toEqual(["audio", 3]);
    expect(NoteSchema.parse(n).drawings).toBeUndefined();
  });
  it("refuses a forged author, unknown fields, bad shapes, bad ranges and bad text", () => {
    expect(add({ author: "agent:claude" }).success).toBe(false);
    expect(add({ shape: { ...box, extra: 1 } }).success).toBe(false);
    expect(add({ shape: { kind: "circle" } }).success).toBe(false);
    expect(add({ shape: { kind: "box", rect: { x: 0, y: 0, width: -1, height: 1 } } }).success).toBe(false);
    expect(add({ shape: { kind: "point", at: { x: Number.NaN, y: 1 } } }).success).toBe(false);
    expect(add({ shape: { kind: "point", at: { x: 1e9, y: 1 } } }).success).toBe(false);
    expect(add({ shape: { kind: "stroke", points: [{ x: 0, y: 0 }] } }).success).toBe(false);
    expect(add({ shape: { kind: "stroke", points: Array.from({ length: 2001 }, (_, i) => ({ x: i, y: 0 })) } }).success).toBe(false);
    expect(add({ end_frame: 60 }).success).toBe(false);
    expect(add({ end_frame: 10 }).success).toBe(false);
    expect(add({ frame: -1 }).success).toBe(false);
    expect(add({ frame: 1.5 }).success).toBe(false);
    expect(add({ text: "   " }).success).toBe(false);
    expect(add({ text: "x".repeat(4001) }).success).toBe(false);
  });
  it("note ids are n<digits>; resolve must name a revision and a closed status", () => {
    const get = (id: string) => METHODS["notes.get"].params.safeParse({ project_id: "p", id }).success;
    expect([get("n1"), get("n123456789"), get("n"), get("1"), get("n1; rm"), get("../n1"), get("n1234567890")]).toEqual([true, true, false, false, false, false, false]);
    const resolve = (o: object) => METHODS["notes.resolve"].params.safeParse({ project_id: "p", id: "n1", ...o }).success;
    expect([resolve({ revision_id: "HEAD" }), resolve({ revision_id: "ab12cd34ef56ab12" }), resolve({}), resolve({ revision_id: "--help" }), resolve({ revision_id: "HEAD", status: "open" }), resolve({ revision_id: "HEAD", status: "wont-fix", text: "no" })]).toEqual([true, true, false, false, false, true]);
    expect(NoteParams.list.parse({ project_id: "p" }).status).toBe("all");
    expect(METHODS["notes.list"].params.safeParse({ project_id: "p", status: "closed" }).success).toBe(false);
  });
  it("reads are not mutations; every write is, and each needs its capability", () => {
    expect(["notes.list", "notes.get"].map((m) => METHODS[m as "notes.list"].mutating)).toEqual([false, false]);
    expect(["notes.add", "notes.reply", "notes.resolve"].map((m) => METHODS[m as "notes.add"].mutating)).toEqual([true, true, true]);
    expect([featureOf("notes.list", {}), featureOf("notes.get", {}), featureOf("notes.add", {}), featureOf("notes.resolve", {})]).toEqual(["notes.read", "notes.read", "notes.write", "notes.write"]);
  });
});

describe("notes.* results", () => {
  const core = {
    id: "n1", created: "2026-01-01T00:00:00Z", updated: "2026-01-01T00:00:00Z", author: { kind: "human", id: "studio" },
    revision: { id: "ab12cd34ef56ab12", tree: "00ff00ff00ff00ff" }, time: { fps: { num: 30, den: 1 }, frame: 60, time_s: 2 },
    scene: { id: "hook", frame: 60 }, shape: box, element: { id: "hook/title", scene: "hook", rect: { x: 1, y: 2, width: 3, height: 4 }, at: "scenes/01-hook.html:27" },
    text: "Title is too small", replies: [{ id: "r1", created: "2026-01-01T00:01:00Z", author: { kind: "agent", id: "sess_1" }, text: "on it" }], status: "open",
    capture: { path: "review/captures/n1.png", width: 1280, height: 720 },
  };
  it("parses a Core note and keeps nothing it does not know", () => {
    const n = NoteSchema.parse({ ...core, x_added: 1, element: { ...core.element, z: 2 } });
    expect(n.element?.at).toBe("scenes/01-hook.html:27");
    expect("x_added" in n).toBe(false);
  });
  it("reads a status or author kind a newer Core adds as unknown", () => {
    const n = NoteSchema.parse({ ...core, status: "snoozed", author: { kind: "robot", id: "x" } });
    expect([n.status, n.author.kind]).toEqual(["unknown", "unknown"]);
  });
  it("a note on a time only has no shape, element or capture", () => {
    const { shape: _s, element: _e, capture: _c, ...rest } = core;
    expect(NoteSchema.safeParse(rest).success).toBe(true);
  });
});
