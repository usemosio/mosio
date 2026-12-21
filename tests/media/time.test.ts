import { describe, expect, it } from "vitest";
import { Q, clipSourceFrame, frameAt, frameToSample } from "@mosio/media";

describe("rational time (mirrors crates/mosio/src/media.rs tests)", () => {
  it("parses and reduces exactly", () => {
    const a = Q.of("60000/2002", new Q(0n));
    expect([a.n, a.d]).toEqual([30000n, 1001n]);
    expect(Q.of("0.1", new Q(0n)).add(Q.of("0.2", new Q(0n)))).toEqual(Q.of("0.3", new Q(0n)));
    expect(new Q(-7n, 2n).floor()).toBe(-4n);
  });
  it("frameAt is sample-and-hold on VFR", () => {
    const ix = { time_base: { num: 1, den: 15360 }, pts: [0, 512, 1024, 2048], key: [true, false, false, false], format_start: { num: 0, den: 1 } };
    expect(frameAt(ix, new Q(0n))).toBe(0);
    expect(frameAt(ix, new Q(1n, 30n))).toBe(1);
    expect(frameAt(ix, new Q(1n, 10n))).toBe(2);
    expect(frameAt(ix, new Q(100n))).toBe(3);
  });
  it("29.97 mapping does not drift over 10 hours", () => {
    const n = 10 * 3600 * 30;
    const ix = { time_base: { num: 1, den: 30000 }, pts: Array.from({ length: n }, (_, k) => k * 1001), key: [], format_start: { num: 0, den: 1 } };
    for (const k of [0, 1, 29_999, 500_000, n - 1]) expect(frameAt(ix, new Q(BigInt(k * 1001), 30000n))).toBe(k);
  });
  it("clip source frame uses mid-frame sampling and speed", () => {
    const ix = { time_base: { num: 1, den: 30 }, pts: Array.from({ length: 300 }, (_, k) => k), key: [], format_start: { num: 0, den: 1 } };
    expect(clipSourceFrame({ source_in: "1" }, 0, 30, ix)).toBe(30);
    expect(clipSourceFrame({ source_in: "1", speed: "2" }, 10, 30, ix)).toBe(51);
    expect(clipSourceFrame({ source_in: "4.5", speed: 0 }, 99, 30, ix)).toBe(135);
    expect(frameToSample(30 * 36000, 30)).toBe(48000 * 36000);
  });
});
