import { describe, expect, it } from "vitest";
import { INSPECT3D_LIMITS, sanitizeInspect3d, sanitizePick3d, validObjectId } from "@mosio/player";

const T = { position: [0, 0, 0], quaternion: [0, 0, 0, 1], scale: [1, 1, 1] };
const obj = (over: Record<string, unknown> = {}) => ({ id: "speaker/grille", name: "grille", type: "Mesh", parent: "speaker", visible: true, local: T, world: T, bbox: null, screen: null, materials: ["m"], ...over });
const stage = (over: Record<string, unknown> = {}) => ({ adapter: "mosio-three@0.1.0", frame: 3, time: 0.1, size: [64, 36], capabilities: { backend: "webgl", three: "187" }, camera: { fov: 30 }, objects: [obj()], lights: [], materials: [], clips: [], ...over });

describe("3D preview replies are untrusted data", () => {
  it("pick3d keeps only a well-formed hit", () => {
    expect(sanitizePick3d("s", { id: "speaker/grille", object: "grille", distance: 0.4, point: [0, 0.1, 0.2] })).toEqual({ scene_id: "s", id: "speaker/grille", object: "grille", distance: 0.4, point: [0, 0.1, 0.2] });
    for (const bad of [null, 1, "x", [], { id: "/assets/x", distance: 1, point: [0, 0, 0] }, { id: "a<b", distance: 1, point: [0, 0, 0] },
      { id: "ok", distance: Number.NaN, point: [0, 0, 0] }, { id: "ok", distance: 1, point: [0, 0] }, { id: "ok", distance: 1, point: [0, 1e300, 0] }]) {
      expect(sanitizePick3d("s", bad)).toBeNull();
    }
    expect(sanitizePick3d("s", { id: "ok", object: "x".repeat(999), distance: 1, point: [0, 0, 0] })!.object).toHaveLength(128);
    expect(validObjectId("a".repeat(129))).toBeNull();
  });

  it("a minimal hostile stage is rebuilt into the full documented shape (no missing fields)", () => {
    const [s] = sanitizeInspect3d([{ objects: [], lights: [], materials: [], camera: {} }]) as any[];
    expect(s.capabilities.backend).toBe("webgl");
    expect(s.clips).toEqual([]);
    expect(s.labels).toEqual([]);
    expect(s.camera.position).toEqual([0, 0, 0]);
    expect(s.environment).toEqual({ background: null, environment: false, fog: null });
    expect(s.size).toEqual([0, 0]);
  });

  it("objects with bad ids, transforms or numbers are dropped; prototype keys and functions never pass", () => {
    const evil = JSON.parse('{"__proto__": {"polluted": true}, "id": "x", "type": "Mesh", "local": {"position":[0,0,0],"quaternion":[0,0,0,1],"scale":[1,1,1]}, "world": {"position":[0,0,0],"quaternion":[0,0,0,1],"scale":[1,1,1]}}');
    const [s] = sanitizeInspect3d([stage({ objects: [obj(), obj({ id: "/etc" }), obj({ local: { position: [1, Number.NaN, 2] } }), obj({ world: null }), obj({ id: "big", local: { ...T, position: [1e12, 0, 0] } }), evil, () => 1, 5] })]) as any[];
    expect(s.objects.map((o: any) => o.id)).toEqual(["speaker/grille", "x"]);
    expect(({} as Record<string, unknown>).polluted).toBeUndefined();
    expect(Object.prototype.hasOwnProperty.call(s.objects[1], "__proto__")).toBe(false);
    expect(sanitizeInspect3d([{ objects: "no", camera: {} }, 5])).toEqual([]);
    expect(sanitizeInspect3d({ not: "array" })).toEqual([]);
  });

  it("enforces the node and character budgets before rebuilding", () => {
    const many = Array.from({ length: INSPECT3D_LIMITS.totalNodes }, () => obj());
    expect(sanitizeInspect3d([stage({ objects: many })])).toEqual([]);
    expect(sanitizeInspect3d([stage({ adapter: "x".repeat(INSPECT3D_LIMITS.totalChars + 1) })])).toEqual([]);
    let deep: unknown = 1;
    for (let i = 0; i < 50; i++) deep = { d: deep };
    expect(sanitizeInspect3d([stage({ deep })])[0]).not.toHaveProperty("deep");
  });
});
