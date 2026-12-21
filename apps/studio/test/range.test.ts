import { describe, expect, it } from "vitest";
import { clampRange, elementName, frameFromX, moveEdge, stepFor } from "../src/notes/range.ts";

describe("range math", () => {
  it("clamps and orders a range to the video with one frame at least", () => {
    expect(clampRange(50, 10, 100)).toEqual({ frame: 10, endFrame: 50 });
    expect(clampRange(-5, 500, 100)).toEqual({ frame: 0, endFrame: 100 });
    expect(clampRange(99, 99, 100)).toEqual({ frame: 99, endFrame: 100 });
    expect(clampRange(10.4, 20.6, 100)).toEqual({ frame: 10, endFrame: 21 });
  });
  it("moves one end and never crosses the other", () => {
    const r = { frame: 10, endFrame: 20 };
    expect(moveEdge(r, "start", 15, 100)).toEqual({ frame: 15, endFrame: 20 });
    expect(moveEdge(r, "start", 40, 100)).toEqual({ frame: 19, endFrame: 20 });
    expect(moveEdge(r, "start", -3, 100)).toEqual({ frame: 0, endFrame: 20 });
    expect(moveEdge(r, "end", 5, 100)).toEqual({ frame: 10, endFrame: 11 });
    expect(moveEdge(r, "end", 400, 100)).toEqual({ frame: 10, endFrame: 100 });
  });
  it("maps a pointer to a frame", () => {
    expect(frameFromX(150, 100, 200, 100)).toBe(25);
    expect(frameFromX(0, 100, 200, 100)).toBe(0);
    expect(frameFromX(999, 100, 200, 100)).toBe(99);
  });
  it("steps by a frame or a second", () => {
    expect(stepFor("ArrowLeft", false, 30)).toBe(-1);
    expect(stepFor("ArrowRight", true, 30)).toBe(30);
    expect(stepFor("a", false, 30)).toBeNull();
  });
  it("humanizes an element id", () => {
    expect(elementName("hero-title")).toBe("Hero title");
    expect(elementName("scene1/heroTitle")).toBe("Hero title");
    expect(elementName("cta_button")).toBe("Cta button");
  });
});
