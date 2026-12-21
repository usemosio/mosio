/** The TypeScript model of scene-move / scene-retime (mirrors crates/mosio/src/scene_edit.rs) and the request schema. */
import { describe, expect, it } from "vitest";
import { createMockMediaClient } from "@mosio/media";
import { METHODS, moveScene, parseSceneDuration, rational, retimeScene, sceneBlocks, sceneDropIndex, sceneProgramError } from "@mosio/protocol";

const scenes = [{ id: "a", frames: 30 }, { id: "b", frames: 60 }, { id: "c", frames: 45 }, { id: "d", frames: 30 }];
const transitions = [{ from: "a", to: "b", kind: "crossfade", frames: 10 }, { from: "b", to: "c", kind: "wipe-left", frames: 15 }];
const ids = (s: readonly { id: string }[]) => s.map((x) => x.id).join("");
const seams = (t: readonly { from: string; to: string; kind: string; frames: number }[]) => t.map((x) => `${x.from}>${x.to}:${x.kind}:${x.frames}`);

describe("scene program model", () => {
  it("derives starts, transitions and limits like the Core", () => {
    const b = sceneBlocks(scenes, transitions);
    expect(b.map((x) => x.start)).toEqual([0, 20, 65, 110]);
    expect(b[3]!.end).toBe(140);
    expect(b[1]).toMatchObject({ min_frames: 26, movable: true, retimable: true });
    expect(b[1]!.transition_in?.kind).toBe("crossfade");
    expect(sceneBlocks([{ id: "x", frames: 5 }])[0]!.movable).toBe(false);
  });

  it("a transition is an entry: it travels with its scene", () => {
    let r = moveScene(scenes, transitions, "d", 0);
    expect([ids(r.scenes), ...seams(r.transitions)]).toEqual(["dabc", "a>b:crossfade:10", "b>c:wipe-left:15"]);
    r = moveScene(scenes, transitions, "b", 2);
    expect([ids(r.scenes), ...seams(r.transitions)]).toEqual(["acbd", "a>c:wipe-left:15", "c>b:crossfade:10"]);
    expect(r.retargeted_transitions).toEqual([{ from: ["b", "a"], to: "c", kind: "wipe-left", frames: 15 }, { from: ["a", "c"], to: "b", kind: "crossfade", frames: 10 }]);
    r = moveScene(scenes, transitions, "c", 0);
    expect([ids(r.scenes), ...seams(r.transitions)]).toEqual(["cabd", "a>b:crossfade:10"]);
    expect(r.dropped_transitions).toEqual([{ from: "b", to: "c", kind: "wipe-left", frames: 15 }]);
    expect(moveScene(scenes, transitions, "b", 1).changed).toBe(false);
    expect(() => moveScene(scenes, transitions, "b", 4)).toThrow(/E_SCENE_INDEX/);
    expect(() => moveScene(scenes, transitions, "zz", 0)).toThrow(/E_UNKNOWN_SCENE/);
  });

  it("durations are frame exact, including rational rates", () => {
    const f30 = rational(30);
    for (const [d, rate, want] of [[90, f30, 90], ["90", f30, 90], ["90f", f30, 90], ["3s", f30, 90], ["1.5s", f30, 45], ["3/2s", f30, 45], ["0.5s", rational(24), 12], ["1s", rational(30000, 1001), 30], ["10s", rational(30000, 1001), 300], ["0.017s", f30, 1]] as const) {
      expect(parseSceneDuration(d, rate), `${d}`).toBe(want);
    }
    for (const d of ["", "s", "-3s", "0", "0s", "0.01s", "1.5", "1.5f", "abc", "1e3", "99999999", "3/0s", "99999999999s", "+3s", "1 s", "3 / 2s", " 2s ", "1000001", 1.5, 0]) expect(() => parseSceneDuration(d, f30), `${d}`).toThrow(/E_DURATION/);
    expect(retimeScene(scenes, "b", "4s", f30).scenes[1]!.frames).toBe(120);
  });

  it("validates a program like the Core's check", () => {
    expect(sceneProgramError(scenes, transitions)).toBeNull();
    expect(sceneProgramError(retimeScene(scenes, "b", 25, rational(30)).scenes, transitions)).toMatch(/^E_SCENE_FRAMES/);
    expect(sceneProgramError(retimeScene(scenes, "a", 9, rational(30)).scenes, transitions)).toMatch(/^E_TRANSITION_FRAMES/);
    expect(sceneProgramError(scenes, [{ from: "a", to: "c", kind: "crossfade", frames: 5 }])).toMatch(/^E_TRANSITION_ORDER/);
  });

  it("turns a drop position into the index to send", () => {
    const b = sceneBlocks(scenes, transitions); // centres: a 15, b 80, c 87.5, d 125
    expect(sceneDropIndex(b, "d", 5)).toBe(0);
    expect(sceneDropIndex(b, "d", 85)).toBe(2);
    expect(sceneDropIndex(b, "a", 500)).toBe(3);
    expect(sceneDropIndex(b, "b", 80)).toBe(1);
  });

  it("media.edit accepts exactly the documented scene ops", () => {
    const ok = (edit: unknown) => METHODS["media.edit"].params.safeParse({ project_id: "p", edit }).success;
    expect(ok({ op: "scene-move", scene: "hook", index: 0 })).toBe(true);
    expect(ok({ op: "scene-retime", scene: "hook", duration: 90 })).toBe(true);
    expect(ok({ op: "scene-retime", scene: "hook", duration: "1.5s" })).toBe(true);
    expect(ok({ op: "scene-retime", scene: "hook", duration: "3/2s" })).toBe(true);
    expect(ok({ op: "scene-move", scene: "hook", index: -1 })).toBe(false);
    expect(ok({ op: "scene-move", scene: "a/b", index: 0 })).toBe(false);
    expect(ok({ op: "scene-move", scene: "hook", index: 0, extra: 1 })).toBe(false);
    expect(ok({ op: "scene-retime", scene: "hook", duration: "-1s" })).toBe(false);
    expect(ok({ op: "scene-retime", scene: "hook", duration: 0 })).toBe(false);
  });

  it("the media mock follows the Core: one parser, reports, refusals", async () => {
    const m = createMockMediaClient();
    // "3/2s" is 45 frames at 30 fps (a float parse would give 90)
    const r = await m.edit("mock", { op: "scene-retime", scene: "intro", duration: "3/2s" });
    expect(r.scenes![0]!.frames).toBe(45);
    expect(r.edited).toMatchObject({ frames: [300, 45], changed: true });
    for (const d of ["3/0s", "1.5", "1e3s", "99999999999s"]) await expect(m.edit("mock", { op: "scene-retime", scene: "intro", duration: d })).rejects.toMatchObject({ code: "E_DURATION" });
    await expect(m.edit("mock", { op: "scene-move", scene: "intro", index: 3 })).rejects.toMatchObject({ code: "E_SCENE_INDEX" });
    expect((await m.project("mock")).scenes[0]!.frames).toBe(45);
  });
});
