import { describe, expect, it } from "vitest";
import {
  formatShort, formatTimecode, fpsRate, frameToMicros, frameToSeconds, mediaSeekSeconds, parseTimecode, rational, rescaleFrame, secondsToFrame,
} from "@mosio/protocol";

describe("rational time", () => {
  it("reduces and rejects invalid rates", () => {
    expect(rational(60000, 2002)).toEqual({ num: 30000, den: 1001 });
    expect(() => rational(0, 1)).toThrow(/E_RATE/);
    expect(() => rational(29.97, 1)).toThrow(/E_RATE/);
  });
  it("maps float media times to the right frame (no off-by-one from binary floats)", () => {
    const r = fpsRate(30);
    expect(secondsToFrame(0.1, r)).toBe(3); // 0.1*30 = 3.0000000000000004
    expect(secondsToFrame(0.3, fpsRate(10))).toBe(3); // 0.3*10 = 2.9999999999999996
    for (let f = 0; f < 10_000; f++) expect(secondsToFrame(frameToSeconds(f, r), r)).toBe(f);
  });
  it("is drift-free at NTSC rates over a 10-hour timeline", () => {
    const r = rational(30000, 1001);
    const f = 30000 * 36; // ~10 h
    expect(frameToMicros(f, r)).toBe(36_036_000_000n);
    expect(secondsToFrame(frameToSeconds(f, r), r)).toBe(f);
    expect(secondsToFrame(mediaSeekSeconds(f, r), r)).toBe(f);
  });
  it("mid-frame seek target matches the Core runtime rule (t + 0.5/fps)", () => {
    expect(mediaSeekSeconds(45, fpsRate(30))).toBeCloseTo(45 / 30 + 0.5 / 30, 12);
  });
  it("rescales exactly", () => {
    expect(rescaleFrame(90, fpsRate(30), fpsRate(60))).toBe(180);
    expect(rescaleFrame(1000, rational(30000, 1001), fpsRate(30))).toBe(1001); // 1000 NTSC frames = 33.3667 s = 1001.0 frames at 30/1
    expect(rescaleFrame(1001, fpsRate(30), rational(30000, 1001))).toBe(1000);
  });
  it("formats and parses timecode as the Studio shows it", () => {
    const r = fpsRate(30);
    expect(formatTimecode(282, r)).toBe("00:00:09:12");
    expect(formatShort(450, r)).toBe("15:00");
    expect(formatShort(120, r)).toBe("04:00");
    expect(parseTimecode("00:00:09:12", r)).toBe(282);
    expect(parseTimecode("11:00", r)).toBe(330);
    expect(parseTimecode("282", r)).toBe(282);
    expect(() => parseTimecode("00:30", r)).toThrow(/E_TIMECODE/);
  });
});
