/** The edit.text request and the edit.text_runs preflight: exactly the documented shapes. */
import { describe, expect, it } from "vitest";
import { METHODS } from "@mosio/protocol";

describe("edit.text with runs", () => {
  const ok = (m: "edit.text" | "edit.text_runs", p: unknown) => METHODS[m].params.safeParse({ project_id: "p", ...(p as object) }).success;
  it("takes a text or runs", () => {
    expect(ok("edit.text", { element_id: "intro/title", text: "Hai" })).toBe(true);
    expect(ok("edit.text", { element_id: "intro/title", runs: ["Bikin ", "video", " lebih cepat"] })).toBe(true);
    expect(ok("edit.text", { element_id: "intro/title", runs: [] })).toBe(false);
    expect(ok("edit.text", { element_id: "intro/title", runs: [1] })).toBe(false);
    expect(ok("edit.text", { element_id: "intro/title" })).toBe(false);
    expect(ok("edit.text", { element_id: "intro/title", text: "a", runs: ["a"] })).toBe(false);
  });
  it("text_runs answers has_children and runs", () => {
    expect(ok("edit.text_runs", { element_id: "intro/title" })).toBe(true);
    const r = METHODS["edit.text_runs"].result.safeParse({
      element_id: "intro/title", has_children: true, editable: true, text: "Make videos faster",
      runs: [{ kind: "text", text: "Make " }, { kind: "child", tag: "span", id: null, class: "hl", text: "videos" }, { kind: "text", text: " faster" }],
    });
    expect(r.success).toBe(true);
  });
});
