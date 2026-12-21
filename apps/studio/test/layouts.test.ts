import { describe, expect, it } from "vitest";
import { LayoutStore, PRESETS, presetSpec, validatePreset, type KeyValueStorage } from "../src/state/layouts.ts";
import { MODES } from "../src/state/model.ts";

const memory = (): KeyValueStorage & { data: Map<string, string> } => {
  const data = new Map<string, string>();
  return { data, getItem: (k) => data.get(k) ?? null, setItem: (k, v) => void data.set(k, v), removeItem: (k) => void data.delete(k) };
};

describe("layout presets (Wonder masters)", () => {
  it("are valid for every mode and use the Wonder layout widths", () => {
    for (const m of MODES) expect(validatePreset(PRESETS[m]), m).toEqual([]);
    const direct = Object.fromEntries(PRESETS.direct.map((p) => [p.id, p]));
    expect([direct.navigator?.width, direct.inspector, direct.timeline?.height]).toEqual([280, undefined, 308]);
    expect(presetSpec("direct", "inspector")).toMatchObject({ width: 296, position: { ref: "viewer", direction: "right" } });
    // the agent panel is opt-in (the agent works from Claude Code, Codex, ... outside Studio)
    for (const m of MODES) expect(PRESETS[m].some((p) => p.id === "agent"), m).toBe(false);
    expect(presetSpec("direct", "agent").width).toBe(336);
    // the side panels never move between modes: navigator left at 208, inspector right at 296, timeline below
    for (const m of ["review", "storyboard"] as const) {
      const byId = Object.fromEntries(PRESETS[m].map((p) => [p.id, p]));
      expect([byId.navigator?.position?.direction, byId.navigator?.width, byId.inspector?.position?.direction, byId.inspector?.width], m).toEqual(["left", 208, "right", 296]);
    }
    expect(PRESETS.storyboard.some((p) => p.id === "viewer")).toBe(false);
    expect(PRESETS.direct.find((p) => p.id === "viewer")?.keepAlive).toBe(true);
  });
  it("detects a reference to a panel that is not added yet", () => {
    expect(validatePreset([{ id: "viewer" }, { id: "agent", position: { ref: "navigator", direction: "left" } }])).toHaveLength(1);
    expect(presetSpec("direct", "inspector3d").position).toBeDefined();
  });
});

describe("layout persistence", () => {
  it("round-trips per mode and named layouts, newest first, replacing by name", () => {
    const s = memory();
    const st = new LayoutStore(s);
    st.saveMode("review", { grid: 1 });
    expect(new LayoutStore(s).forMode("review")).toEqual({ grid: 1 });
    expect(st.forMode("direct")).toBeNull();
    st.saveNamed("wide", "direct", { a: 1 }, new Date(0));
    st.saveNamed("tall", "storyboard", { b: 2 }, new Date(1));
    st.saveNamed("wide", "direct", { a: 3 }, new Date(2));
    expect(st.named().map((n) => [n.name, n.layout])).toEqual([["wide", { a: 3 }], ["tall", { b: 2 }]]);
    st.deleteNamed("tall");
    expect(st.named()).toHaveLength(1);
    st.clearMode("review");
    expect(st.forMode("review")).toBeNull();
  });
  it("reads corrupt or foreign storage as absent and survives an unusable storage", () => {
    const s = memory();
    s.setItem("mosio.studio.layout.v6.direct", "{not json");
    s.setItem("mosio.studio.layouts.v6", JSON.stringify({ nope: true }));
    const st = new LayoutStore(s);
    expect(st.forMode("direct")).toBeNull();
    expect(st.named()).toEqual([]);
    const broken: KeyValueStorage = { getItem: () => { throw new Error("denied"); }, setItem: () => { throw new Error("full"); }, removeItem: () => { throw new Error("x"); } };
    const b = new LayoutStore(broken);
    expect(() => b.saveMode("direct", {})).not.toThrow();
    expect(b.forMode("direct")).toBeNull();
    expect(new LayoutStore(null).named()).toEqual([]);
  });
});
