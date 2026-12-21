/** Camera view edits: the camera block is rewritten, everything else in the scene stays byte for byte. */
import { describe, expect, it } from "vitest";
import { CameraEditError, nudgeShot, retargetStop } from "../src/state/camera-edit.ts";

const scene = (block: string) => `<html><body>\n<div data-mosio-id="a"></div>\n<script type="application/mosio-camera">${block}</script>\n<script>x()</script>\n</body></html>`;
const blockOf = (html: string) => JSON.parse(/application\/mosio-camera">([\s\S]*?)<\/script>/.exec(html)![1]!);
const TOUR = `{ "feel": "firm", "shots": [ { "shot": "tour", "targets": ["#step-1", "#step-2"], "hold": "auto" }, { "shot": "parallax", "strength": 0.3 } ] }`;

describe("camera edits", () => {
  it("aims a tour stop at another element", () => {
    const out = retargetStop(scene(TOUR), 0, 1, "step-9");
    expect(blockOf(out)).toEqual({ feel: "firm", shots: [{ shot: "tour", targets: ["#step-1", "#step-9"], hold: "auto" }, { shot: "parallax", strength: 0.3 }] });
    expect(out.startsWith(`<html><body>\n<div data-mosio-id="a"></div>\n<script type="application/mosio-camera">`)).toBe(true);
    expect(out.endsWith(`</script>\n<script>x()</script>\n</body></html>`)).toBe(true);
  });
  it("numbers from, via and to like the agent reports them", () => {
    const html = scene(`[{ "shot": "earth-zoom", "from": "globe", "via": ["java"], "to": "jakarta" }]`);
    expect(blockOf(retargetStop(html, 0, 0, "world"))[0].from).toBe("#world");
    expect(blockOf(retargetStop(html, 0, 1, "sumatra"))[0].via).toEqual(["#sumatra"]);
    expect(blockOf(retargetStop(html, 0, 2, "bandung"))[0].to).toBe("#bandung");
    expect(() => retargetStop(html, 0, 3, "x")).toThrow(CameraEditError);
  });
  it("adds to a shot's offset, and drops it when it comes back to zero", () => {
    const once = nudgeShot(scene(TOUR), 0, 12.4, -30);
    expect(blockOf(once).shots[0].offset).toEqual([12, -30]);
    expect(blockOf(nudgeShot(once, 0, -12, 30)).shots[0].offset).toBeUndefined();
  });
  it("refuses a scene without a camera or with broken JSON", () => {
    expect(() => nudgeShot("<html></html>", 0, 1, 1)).toThrow(/no camera block/);
    expect(() => nudgeShot(scene("{ nope"), 0, 1, 1)).toThrow(/not valid JSON/);
    expect(() => nudgeShot(scene(TOUR), 5, 1, 1)).toThrow(/shot #5/);
  });
});
