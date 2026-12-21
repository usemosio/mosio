/** An error's message names its code once: wrapping an error again, or a reply whose message already starts with the code,
 * must not read "E_NOT_FOUND: E_NOT_FOUND: …" (seen in Studio error reports). */
import { describe, expect, it } from "vitest";
import { MosioError, withCode } from "@mosio/protocol";

describe("error message code prefix", () => {
  it("prefixes the code once", () => {
    expect(withCode("E_NOT_FOUND", "project not found")).toBe("E_NOT_FOUND: project not found");
    expect(withCode("E_NOT_FOUND", "E_NOT_FOUND: project not found")).toBe("E_NOT_FOUND: project not found");
    expect(withCode("E_NOT_FOUND", "E_NOT_FOUND:E_NOT_FOUND: x")).toBe("E_NOT_FOUND: x");
    // another code in front is part of the message (a cause), kept
    expect(withCode("E_RENDER", "E_NOT_FOUND: asset")).toBe("E_RENDER: E_NOT_FOUND: asset");
  });

  it("a wrapped error keeps one prefix and the wire message none", () => {
    const inner = new MosioError("E_NOT_FOUND", "no revision r1");
    const again = MosioError.from({ code: inner.code, message: inner.message });
    expect(again.message).toBe("E_NOT_FOUND: no revision r1");
    expect(again.toJSON().message).toBe("no revision r1");
    expect(MosioError.from(new Error("E_NOT_FOUND: E_NOT_FOUND: gone")).message).toBe("E_NOT_FOUND: gone");
  });
});
