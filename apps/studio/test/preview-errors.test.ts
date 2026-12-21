// @vitest-environment jsdom
/** Studio preview errors are counted (PostHog `preview_error`, origin studio) once per code and scene, from the error the
 * Player shows and from its error diagnostics (the watchdog's hung scenes); warnings are not sent. */
import { beforeAll, describe, expect, it } from "vitest";
import { Player } from "@mosio/player";
import { setPreviewErrorReporter, watchPreviewErrors, type PreviewErrorReport } from "../src/state/preview-errors.ts";

beforeAll(() => {
  (globalThis as { ResizeObserver?: unknown }).ResizeObserver ??= class {
    observe() {}
    unobserve() {}
    disconnect() {}
  };
});

describe("preview error reports", () => {
  it("sends each code and scene once, from the shown error and the error diagnostics", () => {
    const got: PreviewErrorReport[] = [];
    setPreviewErrorReporter((e) => got.push(e));
    const player = new Player(document.createElement("div"), { audio: false });
    const stop = watchPreviewErrors(player, "compare");
    const hung = { code: "E_PREVIEW_HUNG", message: "scene problem stopped responding (watchdog)", sceneId: "problem" };
    player.store.set({ error: { ...hung, at: 10 } });
    player.store.set({ error: null });
    player.store.set({ error: { ...hung, at: 11 } }); // the same scene again: not sent twice
    player.store.set({ diagnostics: [{ code: "W_CONSOLE_ERROR", message: "x", sceneId: "a" }, { code: "E_PREVIEW_HUNG", message: "hung", sceneId: "step" }] });
    player.store.set({ error: { code: "E_REVISION_UNAVAILABLE", message: "revision 85100ec49f11f73e could not be loaded", sceneId: "problem", at: 0 } });
    expect(got.map((e) => `${e.code}@${e.scene}:${e.view}`)).toEqual(["E_PREVIEW_HUNG@problem:compare", "E_PREVIEW_HUNG@step:compare", "E_REVISION_UNAVAILABLE@problem:compare"]);
    stop();
    player.store.set({ error: { code: "E_SCENE_SCRIPT_ERROR", message: "boom", sceneId: "fact", at: 0 } });
    expect(got).toHaveLength(3);
    setPreviewErrorReporter(null);
    player.dispose();
  });

  it("sends the message without its code in front (the code is its own field)", () => {
    const got: PreviewErrorReport[] = [];
    setPreviewErrorReporter((e) => got.push(e));
    const player = new Player(document.createElement("div"), { audio: false });
    const stop = watchPreviewErrors(player, "review");
    player.store.set({ error: { code: "E_NOT_FOUND", message: "E_NOT_FOUND: E_NOT_FOUND: revision r9 not found", sceneId: "outro", at: 0 } });
    expect(got.map((e) => e.message)).toEqual(["revision r9 not found"]);
    stop();
    setPreviewErrorReporter(null);
    player.dispose();
  });
});
