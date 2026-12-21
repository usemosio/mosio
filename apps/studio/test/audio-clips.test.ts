/** The review timeline's audio lane: short sounds are drawn above the long ones they overlap, so they can be clicked. */
import { describe, expect, it } from "vitest";
import { audioClips, lengthOf } from "../src/panels/audio-lengths.ts";

const track = (id: string, start: number, end: number) => ({ kind: "audio", clips: [{ id, label: `${id}.flac`, range: { start, end } }] });

describe("audio clips", () => {
  it("draws the longest first and leaves out the scene and transition tracks", () => {
    const tl = { tracks: [{ kind: "scene", clips: [{ id: "s", label: "s", range: { start: 0, end: 600 } }] }, track("whoosh2", 450, 462), track("bed", 0, 600), track("whoosh1", 150, 162)] };
    expect(audioClips(tl).map((c) => c.id)).toEqual(["bed", "whoosh1", "whoosh2"]);
  });
});

describe("audio length", () => {
  it("reads the file's metadata, then the original's, and downloads the original only when both fail", async () => {
    const asked: string[] = [];
    const meta = (ok: (u: string) => number | null) => async (u: string) => (asked.push(`meta ${u}`), ok(u));
    const whole = async (u: string) => (asked.push(`whole ${u}`), 12.5);
    expect(await lengthOf(meta(() => 75), whole, "https://p/a.flac")).toBe(75);
    expect(asked).toEqual(["meta https://p/a.flac"]);
    // a light copy this browser cannot read (AAC without a decoder): the original's metadata
    asked.length = 0;
    expect(await lengthOf(meta((u) => (u.includes("mosio_original=1") ? 75 : null)), whole, "https://p/a.flac")).toBe(75);
    expect(asked).toEqual(["meta https://p/a.flac", "meta https://p/a.flac?mosio_original=1"]);
    asked.length = 0;
    expect(await lengthOf(meta(() => null), whole, "https://p/a.flac")).toBe(12.5);
    expect(asked.at(-1)).toBe("whole https://p/a.flac?mosio_original=1");
  });
});
