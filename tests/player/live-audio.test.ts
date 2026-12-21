/** planLiveAudio: the media timeline's audible clips, mixed as the Core mixes them on export. */
import { describe, expect, it } from "vitest";
import { planLiveAudio } from "../../packages/player/src/providers/media-layers.ts";

const url = (p: string) => `https://x/${p}`;
const manifest = {
  tracks: [
    { id: "footage", kind: "video", clips: [{ id: "f1", src: "a/clip.mp4", start: 30, frames: 60, audio: false }, { id: "f2", src: "a/talk.mp4", start: 90, frames: 30 }] },
    { id: "vo", kind: "audio", clips: [{ id: "v1", src: "a/vo.wav", start: 0, frames: 300, source_in: "3/2", gain_db: -6 }] },
    { id: "music", kind: "audio", gain_db: -10, clips: [{ id: "m1", src: "a/music.wav", start: 0, frames: 300, fade_in: 15, fade_out: 30, speed: "1/2" }] },
    { id: "muted", kind: "audio", mute: true, clips: [{ id: "x1", src: "a/x.wav", start: 0, frames: 30 }] },
    { id: "sfx", kind: "audio", clips: [{ id: "s1", src: "a/pop.wav", start: 15, frames: 6, mute: true }, { id: "s2", src: "a/missing.wav", start: 15, frames: 6 }] },
    { id: "title", kind: "html", clips: [{ id: "h1", src: "scenes/a.html", start: 0, frames: 30 }] },
  ],
};
const known = (p: string) => (p.includes("missing") ? null : url(p));

describe("planLiveAudio", () => {
  it("keeps audio-track clips and video clips' own sound, skipping muted clips, muted tracks, audio:false and unresolved files", () => {
    expect(planLiveAudio(manifest, 30, known).map((c) => c.id)).toEqual(["f2", "v1", "m1"]);
  });
  it("converts frames to seconds, reads the in-point and speed as exact rationals, and sums track and clip gain", () => {
    const [, v1, m1] = planLiveAudio(manifest, 30, known);
    expect(v1).toMatchObject({ url: url("a/vo.wav"), startSec: 0, durSec: 10, offsetSec: 1.5, speed: 1 });
    expect(v1!.gain).toBeCloseTo(10 ** (-6 / 20));
    expect(m1).toMatchObject({ fadeInSec: 0.5, fadeOutSec: 1, speed: 0.5 });
    expect(m1!.gain).toBeCloseTo(10 ** (-10 / 20));
  });
  it("a soloed track silences the others", () => {
    const solo = { tracks: manifest.tracks.map((t) => (t.id === "music" ? { ...t, solo: true } : t)) };
    expect(planLiveAudio(solo, 30, known).map((c) => c.id)).toEqual(["m1"]);
  });
  it("is tolerant of a missing or malformed manifest", () => {
    expect(planLiveAudio(null, 30, known)).toEqual([]);
    expect(planLiveAudio({ tracks: "no" }, 30, known)).toEqual([]);
  });
});
