/**
 * media.* schemas: received media documents keep every Core field (Native Media owns those schemas), new
 * enum values read as "unknown", and request paths are strict (relative, normal components, no traversal).
 */
import { describe, expect, it } from "vitest";
import { METHODS, MediaPath } from "@mosio/protocol";

describe("media.* protocol shapes", () => {
  it("a media-info document keeps fields the protocol does not name, including ones a newer Core adds", () => {
    const doc = { schema: "mosio.media-info/1", path: "/p/assets/a.mp4", kind: "video", duration_us: 8_000_000, blake3: "ab", video: { width: 1920, codec: "h264" }, x_added: { hdr10plus: true } };
    const r = METHODS["media.probe"].result.parse(doc) as Record<string, unknown>;
    expect(r.video).toEqual({ width: 1920, codec: "h264" });
    expect(r.x_added).toEqual({ hdr10plus: true });
  });
  it("an unknown media kind reads as \"unknown\"", () => {
    const r = METHODS["media.probe"].result.parse({ schema: "mosio.media-info/2", path: "x", kind: "volumetric", duration_us: null });
    expect(r.kind).toBe("unknown");
  });
  it("filmstrip tiles keep their extra fields", () => {
    const r = METHODS["media.filmstrip"].result.parse({ schema: "mosio.filmstrip/1", url: "/f/1", tile_width: 71, tile_height: 40, tiles: [{ x: 0, frame: 0, time_us: 0, key: true }] }) as any;
    expect(r.tiles[0].key).toBe(true);
  });
  it("paths are project-relative with normal components", () => {
    for (const ok of ["assets/a.mp4", "assets/sub dir/b.wav"]) expect(MediaPath.safeParse(ok).success, ok).toBe(true);
    for (const bad of ["", "/etc/passwd", "../x.mp4", "assets/../../x", "assets//a.mp4", "./a.mp4", "a\\b.mp4", "a\0.mp4"]) expect(MediaPath.safeParse(bad).success, JSON.stringify(bad)).toBe(false);
  });
  it("requests are strict and bounded", () => {
    expect(METHODS["media.filmstrip"].params.safeParse({ project_id: "p", path: "assets/a.mp4", count: 65 }).success).toBe(false);
    expect(METHODS["media.probe"].params.safeParse({ project_id: "p", path: "assets/a.mp4", sneaky: 1 }).success).toBe(false);
    expect(METHODS["media.still"].params.safeParse({ project_id: "p", path: "assets/a.mp4", frame: 1, time: "00:01" }).success).toBe(false);
    expect(METHODS["media.still"].params.safeParse({ project_id: "p", path: "assets/a.mp4" }).success).toBe(false);
    expect(METHODS["media.still"].params.safeParse({ project_id: "p", path: "assets/a.mp4", time: "00:00:01.5" }).success).toBe(true);
  });
  it("defaults match the bridge (count 10, height 60, 480 samples per pixel)", () => {
    expect(METHODS["media.filmstrip"].params.parse({ project_id: "p", path: "assets/a.mp4" })).toMatchObject({ count: 10, height: 60 });
    expect(METHODS["media.waveform"].params.parse({ project_id: "p", path: "assets/a.mp4" })).toMatchObject({ samples_per_pixel: 480 });
  });
  it("caption-text edits address a captions track by its mosio.json id", () => {
    const edit = (captions: unknown) => METHODS["media.edit"].params.safeParse({ project_id: "p", edit: { op: "caption-text", captions, index: 0, text: "hi" } }).success;
    expect(edit("subs")).toBe(true);
    for (const bad of ["", "x".repeat(257), 7, null]) expect(edit(bad), JSON.stringify(bad)).toBe(false);
  });
  it("media.clips entries carry the optional clip label and keep every other Core field", () => {
    const r = METHODS["media.clips"].result.parse({ ok: true, clips: [{ id: "c1", label: "Camera A", src: "assets/a.mp4", start: 0 }, { id: "c2", label: null }, { id: "c3" }] }) as any;
    expect(r.clips.map((c: any) => c.label)).toEqual(["Camera A", null, undefined]);
    expect(r.clips[0].src).toBe("assets/a.mp4");
    expect(METHODS["media.clips"].result.safeParse({ clips: [{ id: "c1", label: "x".repeat(81) }] }).success).toBe(false);
  });
});
