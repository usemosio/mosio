import { describe, expect, it } from "vitest";
import { execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, readdirSync, existsSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { ProjectSnapshot, TimelineSchema, deriveTimeline, layoutTimeline, resolveFrame, snapshotFromManifest, type CoreManifest } from "@mosio/protocol";

const FIX = new URL("../../fixtures/", import.meta.url).pathname;
function manifests(): [string, CoreManifest][] {
  const out: [string, CoreManifest][] = [];
  const walk = (d: string) => {
    if (existsSync(join(d, "mosio.json"))) out.push([d.replace(FIX, ""), JSON.parse(readFileSync(join(d, "mosio.json"), "utf8"))]);
    for (const e of readdirSync(d, { withFileTypes: true })) if (e.isDirectory() && e.name !== "assets") walk(join(d, e.name));
  };
  walk(FIX);
  return out;
}

describe("timeline layout parity with Core (project.rs total_frames, export.rs plan/blend)", () => {
  it("w3-promo: 6 scenes, 5 crossfade/wipe transitions", () => {
    const m = JSON.parse(readFileSync(join(FIX, "w3-promo/mosio.json"), "utf8")) as CoreManifest;
    const L = layoutTimeline(m.scenes, m.transitions ?? []);
    expect(L.totalFrames).toBe(315 * 5 + 300 - 5 * 15);
    // transition hook>product occupies the last 15 frames of hook
    expect(L.transitions[0]!.range).toEqual({ start: 300, end: 315 });
    const r = resolveFrame(L, 300);
    expect(r.layers.map((l) => [l.sceneId, l.localFrame, l.role])).toEqual([["hook", 300, "outgoing"], ["product", 0, "incoming"]]);
    expect(r.transition!.progress).toEqual({ num: 1, den: 16 });
    // first frame after the transition is product body frame 15 (export.rs body range [t_in, end))
    expect(resolveFrame(L, 315).layers).toEqual([{ sceneId: "product", sceneIndex: 1, localFrame: 15, role: "solo" }]);
    expect(resolveFrame(L, L.totalFrames - 1).layers[0]).toMatchObject({ sceneId: "cta", localFrame: 299 });
  });

  it("every committed fixture manifest yields a schema-valid snapshot and timeline", () => {
    const all = manifests();
    expect(all.length).toBeGreaterThan(5);
    for (const [name, m] of all) {
      const snap = snapshotFromManifest(m, { projectId: name, revisionId: null });
      const ok = ProjectSnapshot.safeParse(snap);
      expect(ok.success, `${name}: ${ok.success ? "" : JSON.stringify(ok.error.issues)}`).toBe(true);
      expect(TimelineSchema.safeParse(deriveTimeline(snap)).success, name).toBe(true);
      // contiguous coverage: every global frame resolves to at least one scene
      const L = layoutTimeline(m.scenes, m.transitions ?? []);
      for (let f = 0; f < L.totalFrames; f += Math.max(1, Math.floor(L.totalFrames / 97))) expect(resolveFrame(L, f).layers.length).toBeGreaterThan(0);
    }
  });
});

// The field report (Studio showed another moment than the MP4 at 0:03) used this layout: five scenes whose 18-frame
// transitions overlap, so the video is 72 frames shorter than its scenes. The engine's own plan is the authority.
const BIN = process.env.MOSIO_BIN;
describe.skipIf(!BIN)("player scene and local frame equal the engine's on a video with overlapping transitions", () => {
  it("every sampled frame resolves to the scenes and local frames the engine renders", () => {
    const scenes = [["intro", 234], ["aroma", 186], ["grind", 234], ["brew", 147], ["ritual", 351]] as const;
    const kinds = ["crossfade", "wipe-left", "push-left", "crossfade"];
    const m = {
      mosio: 0, name: "overlap", width: 360, height: 640, fps: 30, seed: 1, background: "#000000", libraries: [], shared: [], assets: [], audio: [],
      scenes: scenes.map(([id, frames]) => ({ id, src: `scenes/${id}.html`, frames })),
      transitions: kinds.map((kind, i) => ({ from: scenes[i]![0], to: scenes[i + 1]![0], kind, frames: 18 })),
    };
    const dir = mkdtempSync(join(tmpdir(), "overlap-"));
    mkdirSync(join(dir, "scenes"));
    for (const [id] of scenes) writeFileSync(join(dir, `scenes/${id}.html`), `<!doctype html><html><body><p data-mosio-id="${id}/t">${id}</p></body></html>`);
    writeFileSync(join(dir, "mosio.json"), JSON.stringify(m));
    const root = resolve(import.meta.dirname, "../..");
    const plan = JSON.parse(execFileSync(BIN!, ["--lock", join(root, "toolchain.lock.json"), "plan", dir], { encoding: "utf8" })) as { total_frames: number; units: { id: string; frames: number }[] };

    // the engine's frame → [scene, local frame] list, from its units in output order: a body runs from the frame after
    // the incoming transition; a transition shows the outgoing scene's last n frames under the incoming scene's first n
    const frames = new Map(scenes);
    const engine: [string, number][][] = [];
    let tIn = 0;
    for (const u of plan.units) {
      const [kind, name] = [u.id.slice(0, u.id.indexOf(":")), u.id.slice(u.id.indexOf(":") + 1)];
      if (kind === "body") {
        for (let k = 0; k < u.frames; k++) engine.push([[name, tIn + k]]);
        tIn = 0;
      } else {
        const [a, b] = name.split(">") as [string, string];
        for (let k = 0; k < u.frames; k++) engine.push([[a, frames.get(a as never)! - u.frames + k], [b, k]]);
        tIn = u.frames;
      }
    }
    expect(plan.total_frames).toBe(1080);
    expect(engine.length).toBe(plan.total_frames);

    const L = layoutTimeline(m.scenes, m.transitions);
    expect(L.totalFrames).toBe(plan.total_frames);
    // 0:03, 0:18 and 0:33 from the report, both edges of every transition, and a frame every 7 in between
    const sampled = new Set([90, 540, 990, 0, plan.total_frames - 1]);
    for (const t of L.transitions) [t.range.start - 1, t.range.start, t.range.end - 1, t.range.end].forEach((f) => sampled.add(f));
    for (let f = 0; f < plan.total_frames; f += 7) sampled.add(f);
    for (const f of sampled) expect(resolveFrame(L, f).layers.map((l) => [l.sceneId, l.localFrame]), `frame ${f}`).toEqual(engine[f]);
    expect(resolveFrame(L, 90).layers.map((l) => l.sceneId)).toEqual(["intro"]);
  });
});

describe("audio clips in the derived timeline", () => {
  const m = {
    mosio: 0, name: "sfx", width: 360, height: 640, fps: 30, seed: 1, background: "#000000", libraries: [], shared: [], assets: ["assets/bed.mp3", "assets/whoosh.flac"],
    scenes: [{ id: "a", src: "scenes/a.html", frames: 300 }, { id: "b", src: "scenes/b.html", frames: 300 }],
    audio: [{ id: "bed", src: "assets/bed.mp3" }, { id: "whoosh", src: "assets/whoosh.flac", start_frame: 300 }],
  } as unknown as CoreManifest;
  const snap = snapshotFromManifest(m, { projectId: "p", revisionId: null });
  const ranges = (t: ReturnType<typeof deriveTimeline>) => t.tracks.filter((x) => x.kind === "audio").map((x) => x.clips[0]!.range);

  it("a sound whose length is not known spans the rest of the video", () => {
    expect(ranges(deriveTimeline(snap))).toEqual([{ start: 0, end: 600 }, { start: 300, end: 600 }]);
  });
  it("a probed sound ends where its file ends, never past the video", () => {
    expect(ranges(deriveTimeline(snap, { "assets/whoosh.flac": 0.4, "assets/bed.mp3": 95 }))).toEqual([{ start: 0, end: 600 }, { start: 300, end: 312 }]);
  });
});
