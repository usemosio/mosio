/**
 * Live media preview: clip timing (the Core's sampling rule), layer order against the HTML program, and the clock sync
 * of the <video> stack (seek while paused, rate-locked while playing, hard re-seek only past the drift threshold).
 * The DOM is faked: only what the stack touches.
 */
import { readFileSync } from "node:fs";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { MediaLayerStack, RESYNC_SECONDS, clipAt, parseRational, planLiveMedia } from "../../packages/player/src/providers/media-layers.ts";

/* eslint-disable @typescript-eslint/no-explicit-any */
const manifest = JSON.parse(readFileSync(new URL("../../fixtures/nm-hybrid-demo/mosio.json", import.meta.url), "utf8"));

class FakeVideo {
  style: Record<string, string> = {};
  dataset: Record<string, string> = {};
  muted = false;
  playbackRate = 1;
  paused = true;
  duration = 40;
  readyState = 0;
  seeking = false;
  error = null;
  private _t = 0;
  private fns = new Map<string, Set<() => void>>();
  plays = 0;
  seeks: number[] = [];
  parent: unknown = null;
  addEventListener(e: string, f: () => void) {
    (this.fns.get(e) ?? this.fns.set(e, new Set()).get(e)!).add(f);
  }
  removeEventListener(e: string, f: () => void) {
    this.fns.get(e)?.delete(f);
  }
  private fire(e: string) {
    for (const f of [...(this.fns.get(e) ?? [])]) f();
  }
  setAttribute() {}
  removeAttribute() {}
  remove() {}
  src = "";
  load() {
    queueMicrotask(() => {
      this.readyState = 4;
      this.fire("loadeddata");
    });
  }
  get currentTime() {
    return this._t;
  }
  set currentTime(t: number) {
    this._t = t;
    this.seeks.push(t);
    queueMicrotask(() => this.fire("seeked"));
  }
  play() {
    this.paused = false;
    this.plays++;
    return Promise.resolve();
  }
  pause() {
    this.paused = true;
  }
}

const made: FakeVideo[] = [];
beforeEach(() => {
  made.length = 0;
  (globalThis as any).document = { createElement: () => (made.push(new FakeVideo()), made.at(-1)) };
  (globalThis as any).requestAnimationFrame = (cb: () => void) => setTimeout(cb, 0);
});
afterEach(() => {
  delete (globalThis as any).document;
  delete (globalThis as any).requestAnimationFrame;
});

function ctx(calls: string[] = []) {
  return {
    runtime: {
      supports: () => true,
      subscribe: () => () => {},
      call: async (m: string, p: any) => {
        calls.push(`${m}:${p.path ?? ""}`);
        return { url: `http://bridge/files/${String(p.path).replace(/\W/g, "_")}.mp4` };
      },
    },
    projectId: "p",
    revisionId: null,
    snapshot: {
      composition: { rate: { num: 30, den: 1 }, width: 1080, height: 1920, total_frames: 660 },
      assets: manifest.assets.map((path: string) => ({ path, url: `http://bridge/media/t/${path}` })),
    },
    diagnostic: () => {},
  } as any;
}

describe("clip timing", () => {
  it("parses exact rationals", () => {
    expect(parseRational("1/2", 1)).toBe(0.5);
    expect(parseRational("0.5", 1)).toBe(0.5);
    expect(parseRational(9, 1)).toBe(9);
    expect(parseRational("1/0", 7)).toBe(7);
    expect(parseRational(undefined, 7)).toBe(7);
  });

  it("samples source_in + (k + 1/2) * speed / fps and holds outside the record range", () => {
    const plan = planLiveMedia(manifest);
    const slow = plan.clips.find((c) => c.id === "cam-slow")!;
    expect(slow.speed).toBe(0.5);
    expect(clipAt(slow, 464, 30, 1080)).toBeNull();
    expect(clipAt(slow, 465, 30, 1080)!.time).toBeCloseTo(9 + (0.5 * 0.5) / 30, 9);
    expect(clipAt(slow, 465 + 30, 30, 1080)!.time).toBeCloseTo(9 + (30.5 * 0.5) / 30, 9);
    expect(clipAt(slow, 465 + 195, 30, 1080)).toBeNull();
    const phone = plan.clips.find((c) => c.id === "phone")!;
    expect(clipAt(phone, 0, 30, 1080)!.time).toBeCloseTo(0.5 / 30, 9);
  });

  it("fades and entry transitions follow the Core's progress formula", () => {
    const plan = planLiveMedia(manifest);
    const cam = plan.clips.find((c) => c.id === "cam")!; // crossfade 15 frames at 255
    expect(clipAt(cam, 255, 30, 1080)!.opacity).toBeCloseTo(1 / 16, 9);
    expect(clipAt(cam, 255 + 14, 30, 1080)!.opacity).toBeCloseTo(15 / 16, 9);
    expect(clipAt(cam, 255 + 15, 30, 1080)!.opacity).toBe(1);
    const slow = plan.clips.find((c) => c.id === "cam-slow")!; // wipe-left 15 frames, fade_out 20
    expect(clipAt(slow, 465, 30, 1080)!.clipPath).toBe(`inset(0 0 0 ${Math.floor(1080 * (1 - 1 / 16))}px)`);
    expect(clipAt(slow, 465 + 194, 30, 1080)!.opacity).toBeCloseTo(1 / 21, 9);
  });
});

describe("layer order and labelling", () => {
  it("orders footage under and over the HTML program by track z; 3D and captions are labelled as not shown", () => {
    const plan = planLiveMedia(manifest);
    const z = Object.fromEntries(plan.clips.map((c) => [c.id, c.zIndex]));
    expect(plan.clips.map((c) => c.id).sort()).toEqual(["cam", "cam-slow", "lower", "phone"]); // the 3D artifact clip is not a video
    // footage z -10 < html z 0 < gfx z 3
    expect(z.phone).toBeLessThan(plan.htmlZ);
    expect(z.cam).toBeLessThan(plan.htmlZ);
    expect(z.lower).toBeGreaterThan(plan.htmlZ + 2); // above both iframes of a transition
    expect(plan.info!.fidelity).toBe("approximate");
    expect(plan.info!.layers).toBe(4);
    expect(plan.info!.notShown.join("|")).toMatch(/3D/);
    expect(plan.info!.notShown.join("|")).toMatch(/captions/);
    // timeline audio is played by the Player now (planLiveAudio), so it is no longer listed as not shown
    expect(plan.info!.notShown.join("|")).not.toMatch(/audio/);
  });

  it("at equal z media tracks come before the HTML program (declaration order)", () => {
    const plan = planLiveMedia({ html_layer: { z: 0 }, tracks: [{ id: "a", kind: "video", z: 0, clips: [{ id: "x", src: "a.mp4", start: 0, frames: 5 }] }, { id: "b", kind: "video", z: 0, clips: [{ id: "y", src: "b.mp4", start: 0, frames: 5 }] }] });
    const [x, y] = plan.clips;
    expect(x!.zIndex).toBeLessThan(y!.zIndex);
    expect(y!.zIndex).toBeLessThan(plan.htmlZ);
  });

  it("a project without video clips has no live media", () => {
    expect(planLiveMedia({ tracks: [{ id: "m", kind: "audio", clips: [{ id: "a", src: "a.wav", start: 0, frames: 3 }] }] }).info).toBeNull();
    expect(planLiveMedia(null).clips).toEqual([]);
  });
});

describe("clock sync of the video stack", () => {
  const stack = (calls: string[] = []) => new MediaLayerStack(planLiveMedia(manifest), ctx(calls), new Map());
  const byClip = (s: MediaLayerStack, id: string) => made[s.status().findIndex((x) => x.clip_id === id)]!;

  it("paused: every visible clip seeks to the frame's sample time and hidden clips stay hidden", async () => {
    const s = stack();
    await s.present(0, { playing: false });
    const st = s.status();
    const phone = st.find((x) => x.clip_id === "phone")!;
    expect(phone.visible).toBe(true);
    expect(phone.state).toBe("ready");
    expect(Math.abs(phone.drift_ms!)).toBeLessThan(1);
    expect(st.find((x) => x.clip_id === "cam")!.visible).toBe(false);
    expect(byClip(s, "cam").style.visibility).toBe("hidden");
    // scrub into the overlap of phone and cam: both on screen, each at its own source time
    await s.present(260, { playing: false });
    const mid = s.status();
    expect(mid.filter((x) => x.visible).map((x) => x.clip_id).sort()).toEqual(["cam", "phone"]);
    for (const x of mid.filter((y) => y.visible)) expect(Math.abs(x.drift_ms!)).toBeLessThan(1);
    expect(mid.find((x) => x.clip_id === "cam")!.wanted_s).toBeCloseTo(0.5 + (5.5 / 30), 9);
  });

  it("proxies come from the runtime once per asset; alpha WebM plays the declared original", async () => {
    const calls: string[] = [];
    const s = stack(calls);
    await s.present(0, { playing: false });
    await s.present(100, { playing: false });
    s.warm();
    await new Promise((r) => setTimeout(r, 10));
    expect(calls.filter((c) => c === "preview.media:assets/phone.mp4")).toHaveLength(1);
    expect(calls.some((c) => c.includes("lowerthird"))).toBe(false);
    expect(s.status().find((x) => x.clip_id === "phone")!.source).toBe("proxy");
    expect(s.status().find((x) => x.clip_id === "lower")!.source).toBe("original");
  });

  it("playing: rate-locked to clip speed times player speed, no re-seek while in tolerance", async () => {
    const s = stack();
    await s.present(465, { playing: false });
    s.setSpeed(2);
    const v = byClip(s, "cam-slow");
    const before = v.seeks.length;
    await s.present(466, { playing: true });
    await new Promise((r) => setTimeout(r, 5));
    expect(v.paused).toBe(false);
    expect(v.playbackRate).toBeCloseTo(0.5 * 2, 9); // speed 1/2 clip at 2x
    v.currentTime = 9 + (1.5 * 0.5) / 30 + RESYNC_SECONDS * 0.5; // slightly ahead, inside the tolerance
    const n = v.seeks.length;
    await s.present(466, { playing: true });
    await new Promise((r) => setTimeout(r, 5));
    expect(v.seeks.length).toBe(n);
    expect(before).toBeLessThan(n);
  });

  it("playing: a clip that drifted past the tolerance, or a scrub while playing, is re-seeked", async () => {
    const s = stack();
    await s.present(10, { playing: false });
    const v = byClip(s, "phone");
    await s.present(11, { playing: true });
    await new Promise((r) => setTimeout(r, 5));
    v.currentTime = 5; // far behind
    const n = v.seeks.length;
    await s.present(12, { playing: true });
    await new Promise((r) => setTimeout(r, 5));
    expect(v.seeks.length).toBe(n + 1);
    expect(v.seeks.at(-1)).toBeCloseTo((12.5) / 30, 9);
  });

  it("clips leaving the frame pause; pause() stops everything and lands on the shown frame", async () => {
    const s = stack();
    await s.present(10, { playing: false });
    await s.present(11, { playing: true });
    await new Promise((r) => setTimeout(r, 5));
    const v = byClip(s, "phone");
    expect(v.paused).toBe(false);
    s.pause();
    expect(v.paused).toBe(true);
    await new Promise((r) => setTimeout(r, 10));
    expect(Math.abs(s.status().find((x) => x.clip_id === "phone")!.drift_ms!)).toBeLessThan(1);
    await s.present(300, { playing: false }); // phone is over at 270
    expect(byClip(s, "phone").style.visibility).toBe("hidden");
  });

  it("a freeze clip (speed 0) never plays and shows source_in", async () => {
    const m = { tracks: [{ id: "v", kind: "video", z: 0, clips: [{ id: "f", src: "assets/phone.mp4", start: 0, frames: 30, source_in: "2", speed: 0 }] }] };
    const s = new MediaLayerStack(planLiveMedia(m), ctx(), new Map());
    await s.present(3, { playing: true });
    await new Promise((r) => setTimeout(r, 5));
    expect(made[0]!.paused).toBe(true);
    expect(made[0]!.currentTime).toBe(2);
  });

  it("an unreachable source is reported and does not block the frame", async () => {
    const diags: string[] = [];
    const c = ctx();
    c.snapshot.assets = [];
    c.runtime.supports = () => false;
    c.diagnostic = (d: any) => diags.push(d.code);
    const s = new MediaLayerStack(planLiveMedia(manifest), c, new Map());
    await s.present(0, { playing: false });
    expect(s.status().find((x) => x.clip_id === "phone")!.state).toBe("failed");
    expect(diags).toContain("W_MEDIA_LAYER");
  });
});
