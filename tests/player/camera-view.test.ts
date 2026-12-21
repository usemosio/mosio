// @vitest-environment jsdom
/**
 * The camera view: the agent's camera reply is sanitized into a plan, the frame is sampled at any scene time, and the
 * Player films without the camera while the view is on, fetching the plan of the scene under the playhead.
 */
import { beforeAll, describe, expect, it } from "vitest";
import { Player } from "../../packages/player/src/player.ts";
import { cameraAt, elementAt, frameRect, sanitizeCameraPlan, type CameraPlan } from "../../packages/player/src/camera.ts";

/* eslint-disable @typescript-eslint/no-explicit-any */
const snap: any = {
  composition: { rate: { num: 30, den: 1 }, total_frames: 120, width: 640, height: 360, background: "#000000" },
  scenes: [{ id: "a", frames: 60 }, { id: "b", frames: 60 }],
  transitions: [],
  audio: [],
};
const reply = {
  W: 640, H: 360, SW: 640, SH: 360, end: 2,
  shots: [{ index: 0, kind: "tour", at: 0, dur: 2, stops: [{ ids: ["step-1"], box: { x: 100, y: 50, w: 150, h: 90 }, start: 0, move: 0.6, hold: 0.8, holdAuto: true }] }, { index: 1, kind: "parallax", at: 0, dur: 0, stops: [] }],
  path: [{ t: 0, cx: 320, cy: 180, z: 1 }, { t: 1, cx: 175, cy: 95, z: 2 }, { t: 2, cx: 175, cy: 95, z: 2 }],
  elements: [{ id: "step-1", box: { x: 100, y: 50, w: 150, h: 90 } }, { id: "card", box: { x: 0, y: 0, w: 640, h: 360 } }, { id: "", box: { x: 0, y: 0, w: 1, h: 1 } }],
  error: null,
};

describe("camera plan", () => {
  it("keeps a well-formed reply and samples the frame between path points", () => {
    const plan = sanitizeCameraPlan(reply)!;
    expect(plan.shots).toHaveLength(2);
    expect(plan.shots[0]!.stops[0]).toMatchObject({ ids: ["step-1"], hold: 0.8, holdAuto: true });
    const mid = cameraAt(plan, 0.5)!;
    expect(mid.cx).toBeCloseTo(247.5);
    expect(mid.z).toBeCloseTo(Math.SQRT2); // zoom mixes in log space
    expect(frameRect(plan, cameraAt(plan, 5)!)).toEqual({ x: 15, y: 5, w: 320, h: 180 });
    expect(cameraAt(plan, -1)).toEqual(plan.path[0]);
  });
  it("finds the smallest element under a point, other than the stop's own", () => {
    const plan = sanitizeCameraPlan(reply)!;
    expect(plan.elements.map((e) => e.id)).toEqual(["step-1", "card"]);
    expect(elementAt(plan, 120, 60)).toBe("step-1");
    expect(elementAt(plan, 120, 60, ["#step-1"])).toBe("card");
    expect(elementAt(plan, 900, 60)).toBeNull();
  });
  it("drops what is not a plan: junk, bad numbers, unordered samples, oversized lists", () => {
    expect(sanitizeCameraPlan(null)).toBeNull();
    expect(sanitizeCameraPlan({ W: 0, H: 360 })).toBeNull();
    const p = sanitizeCameraPlan({ ...reply, path: [{ t: 0, cx: 1, cy: 1, z: 1 }, { t: 0, cx: 2, cy: 2, z: 1 }, { t: 1, cx: NaN, cy: 0, z: 1 }, { t: 2, cx: 1, cy: 1, z: -1 }], shots: [...Array(500)].map(() => reply.shots[0]), error: { code: "<script>", message: 5 } })!;
    expect(p.path).toHaveLength(1);
    expect(p.shots).toHaveLength(64);
    expect(p.error).toEqual({ code: "E_CAMERA_BAD_SHOT", message: "" });
  });
});

class CameraProvider {
  readonly kind = "live-html" as const;
  readonly capabilities: any = { exact: false, frameAccurateSeek: true, realtimePlayback: true, audio: false, elementPicking: false, elementBoxes: false, sourceMapping: "none", screenshot: false, transitions: "none", hotReload: true, clock: "player", limitations: [] };
  bypass: boolean[] = [];
  asked: number[] = [];
  attach() {}
  async load() {}
  async present(frame: number) {
    return { ok: true, frame };
  }
  async camera(frame: number): Promise<{ sceneId: string; plan: CameraPlan } | null> {
    this.asked.push(frame);
    return frame < 60 ? { sceneId: "a", plan: sanitizeCameraPlan(reply)! } : null;
  }
  async cameraBypass(on: boolean) {
    this.bypass.push(on);
  }
  dispose() {}
}

beforeAll(() => {
  (globalThis as any).ResizeObserver ??= class {
    observe() {}
    unobserve() {}
    disconnect() {}
  };
});
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));
const settle = async (player: Player, f: number) => {
  for (let i = 0; i < 50 && player.presented.get() !== f; i++) await sleep(10);
  await sleep(10);
};

describe("camera view in the Player", () => {
  it("is off by default; on films without the camera and fetches the plan once per scene", async () => {
    const provider = new CameraProvider();
    const runtime: any = { call: async () => snap, supports: () => false, subscribe: () => () => {} };
    const player = new Player(document.createElement("div"), { provider: provider as any, audio: false, autoReload: false });
    await player.load({ runtime, projectId: "p" });
    await sleep(0);
    expect(player.store.get().camera.on).toBe(false);
    expect(provider.bypass).toEqual([]);

    player.setCameraView(true);
    await sleep(10);
    expect(provider.bypass).toEqual([true]);
    expect(player.store.get().camera).toMatchObject({ on: true, sceneId: "a", sceneStart: 0 });
    expect(player.store.get().camera.plan?.shots).toHaveLength(2);

    // moving within the scene does not ask again; the next scene does
    player.seek(30);
    await settle(player, 30);
    expect(provider.asked).toHaveLength(1);
    player.seek(90);
    await settle(player, 90);
    expect(provider.asked).toHaveLength(2);
    expect(player.store.get().camera).toMatchObject({ on: true, sceneId: "b", plan: null });

    player.setCameraView(false);
    expect(provider.bypass).toEqual([true, false]);
    expect(player.store.get().camera.on).toBe(false);
  });
});
