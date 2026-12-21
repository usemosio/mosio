/** The resolve-key builder: how a person's answers become `--resolve KEY=ours|theirs|<json>`. */
import { describe, expect, it } from "vitest";
import { buildResolutions, checkResolution, editChoice, editable, editStart, resolveArg, showValue, type Conflict } from "../src/state/merge.ts";

const c = (key: string, field: string, over: Partial<Conflict> = {}): Conflict => ({ kind: "edit_edit", file: "scenes/a.html", id: "hook/title", field, base: "Hello", ours: "Hi", theirs: "Hey", key, ...over });

describe("resolveArg", () => {
  it("takes the key as the Core printed it, then a side or JSON", () => {
    expect(resolveArg("scenes/a.html#hook/title.text", "ours")).toBe("scenes/a.html#hook/title.text=ours");
    expect(resolveArg("scenes/a.html#hook/title.text", "theirs")).toBe("scenes/a.html#hook/title.text=theirs");
    expect(resolveArg("scenes/a.html#hook/title.text", { json: '"Howdy"' })).toBe('scenes/a.html#hook/title.text="Howdy"');
  });
  it("keeps `=` and `.` inside ids and values (the Core splits at the first `=`)", () => {
    expect(resolveArg("project.json#/scenes/[id=s1]/frames.value", { json: "90" })).toBe("project.json#/scenes/[id=s1]/frames.value=90");
  });
});

describe("editChoice", () => {
  it("turns typed text of text, attribute and style fields into a JSON string", () => {
    expect(editChoice("text", 'say "hi"\nthere')).toEqual({ json: '"say \\"hi\\"\\nthere"' });
    expect(editChoice("attr:class", "big")).toEqual({ json: '"big"' });
    expect(editChoice("style:color", "red")).toEqual({ json: '"red"' });
  });
  it("removes an attribute or style property with null, never text", () => {
    expect(editChoice("attr:class", "x", true)).toEqual({ json: "null" });
    expect(editChoice("style:color", "x", true)).toEqual({ json: "null" });
    expect(editChoice("text", "x", true)).toEqual({ json: '"x"' });
  });
  it("takes JSON as typed for a JSON value and refuses what is not JSON", () => {
    expect(editChoice("value", ' {"a": [1, 2]} ')).toEqual({ json: '{"a": [1, 2]}' });
    expect(editChoice("value", "90")).toEqual({ json: "90" });
    expect(editChoice("value", "{nope")).toEqual({ error: "not valid JSON" });
  });
  it("offers no typed value for structure changes", () => {
    for (const f of ["order", "parent", "exists", "element", "tag", "file", "structure"]) {
      expect(editable(f), f).toBeNull();
      expect(editChoice(f, "x"), f).toHaveProperty("error");
    }
  });
});

describe("buildResolutions", () => {
  const cs = [c("a#x.text", "text"), c("a#x.attr:class", "attr:class")];
  it("lists one resolution per conflict, in conflict order", () => {
    expect(buildResolutions(cs, { "a#x.attr:class": "theirs", "a#x.text": { json: '"Yo"' } })).toEqual([
      { key: "a#x.text", choice: { json: '"Yo"' } },
      { key: "a#x.attr:class", choice: "theirs" },
    ]);
  });
  it("is null until every conflict has an answer", () => {
    expect(buildResolutions(cs, { "a#x.text": "ours" })).toBeNull();
    expect(buildResolutions([], {})).toEqual([]);
  });
});

describe("checkResolution", () => {
  it("accepts sides and JSON values, refuses the rest", () => {
    expect(checkResolution({ key: "a#x.text", choice: "ours" })).toBeNull();
    expect(checkResolution({ key: "a#x.text", choice: { json: "null" } })).toBeNull();
    expect(checkResolution({ key: "a#x.text", choice: { json: "{" } })).toMatch(/not valid JSON/);
    expect(checkResolution({ key: "no-hash.text", choice: "ours" })).toMatch(/key/);
    expect(checkResolution({ key: "a#x.text\n--other", choice: "ours" })).toMatch(/key/);
    expect(checkResolution({ key: "a#x.text", choice: "both" })).toMatch(/JSON/);
    expect(checkResolution(null)).toMatch(/object/);
  });
});

describe("values for the panes", () => {
  it("shows strings as they are, absent and empty as words, the rest as JSON", () => {
    expect(showValue("Hi")).toBe("Hi");
    expect(showValue("")).toBe("(empty)");
    expect(showValue(null)).toBe("(absent)");
    expect(showValue({ digest: "ab", bytes: 3 })).toBe('{\n  "digest": "ab",\n  "bytes": 3\n}');
  });
  it("starts an edit from the string, or from JSON for a value", () => {
    expect(editStart(c("k#a.text", "text"), "theirs")).toBe("Hey");
    expect(editStart(c("k#a.value", "value", { ours: 5 }), "ours")).toBe("5");
  });
});
