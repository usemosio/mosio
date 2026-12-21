import { describe, expect, it } from "vitest";
import { readUrlState } from "../src/state/url-state.ts";

describe("url state", () => {
  it("reads mode, frame and selection; ignores what it does not own or cannot use", () => {
    expect(readUrlState("?project=/w/promo&mode=review&t=96&sel=intro/title")).toEqual({ video: null, mode: "review", frame: 96, sel: "intro/title" });
    expect(readUrlState("?project=/w/promo&mode=nope&t=-3")).toEqual({ video: null, mode: null, frame: null, sel: null });
    expect(readUrlState("?create&t=1.5")).toEqual({ video: null, mode: null, frame: null, sel: null });
    expect(readUrlState("?project=/w/p&video=main-9x16").video).toBe("main-9x16");
    expect(readUrlState("?video=Bad Id").video).toBeNull();
    expect(readUrlState("")).toEqual({ video: null, mode: null, frame: null, sel: null });
  });
});
