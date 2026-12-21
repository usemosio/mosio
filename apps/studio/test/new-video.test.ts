/** New video wizard state: a blank video's format, name rules and the typed host request. */
import { describe, expect, it } from "vitest";
import { buildRequest, initialWizard, setDuration, setFps, setName, setRatio, suggestName } from "../src/state/new-video.ts";

describe("wizard state", () => {
  it("starts at 16:9, 30 fps, 10 s with a free name", () => {
    expect(initialWizard()).toMatchObject({ ratio: "16:9", fps: 30, duration_s: 10, name: "blank-video", nameTouched: false });
    expect(suggestName(["blank-video", "blank-video-2"])).toBe("blank-video-3");
  });
  it("keeps what the person set", () => {
    const st = setName(setDuration(setFps(setRatio(initialWizard(), "9:16"), 24), 6), "mine");
    expect(st).toMatchObject({ ratio: "9:16", fps: 24, duration_s: 6, name: "mine", nameTouched: true });
  });
});

describe("request building", () => {
  it("a typed blank request", () => {
    const st = { ...initialWizard(), ratio: "1:1" as const, fps: 24, duration_s: 4, name: "my video" };
    expect(buildRequest(st)).toEqual({ ok: true, request: { kind: "blank", name: "my video", ratio: "1:1", fps: 24, duration_s: 4 } });
  });
  it("or the problems, at JSON pointers", () => {
    const bad = buildRequest({ ...initialWizard(), name: "../x", fps: 29, duration_s: 1 });
    expect(bad.ok).toBe(false);
    expect(!bad.ok && bad.problems.map((p) => p.path).sort()).toEqual(["/format/duration_s", "/fps", "/name"]);
  });
});
