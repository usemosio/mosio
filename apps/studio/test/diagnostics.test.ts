import { describe, expect, it } from "vitest";
import type { FindingData } from "@mosio/protocol";
import { countsByFile, diagnosticText, parseFinding, sortProblems, toDiagnostics } from "../src/code/diagnostics.ts";

const f = (over: Partial<FindingData>): FindingData => ({ code: "W_GSAP_REPEAT_INFINITE", severity: "warning", detail: "", ...over });

describe("parseFinding", () => {
  it("reads scene, file and line from the Core's message and keeps the computed fix", () => {
    const p = parseFinding(
      f({
        detail: "scene 'features' scenes/03-features.html:31: .to on shot1 repeats forever (repeat: -1); the timeline's duration becomes infinite",
        fix: "set repeat: 4 (5 cycles of 1s fit the 5s left in the scene)",
      }),
    );
    expect(p).toEqual({
      code: "W_GSAP_REPEAT_INFINITE",
      severity: "warning",
      file: "scenes/03-features.html",
      line: 31,
      scene: "features",
      message: ".to on shot1 repeats forever (repeat: -1); the timeline's duration becomes infinite",
      fix: "set repeat: 4 (5 cycles of 1s fit the 5s left in the scene)",
    });
  });

  it("accepts shared files and a column", () => {
    const p = parseFinding(f({ code: "W_MOTION_LINEAR_UI", detail: "scene 'hook' shared/motion.js:7:12: linear entrance" }));
    expect([p.file, p.line, p.message]).toEqual(["shared/motion.js", 7, "linear entrance"]);
  });

  it("a finding with no location stays project-level and keeps its whole text", () => {
    const p = parseFinding(f({ code: "E_REMOTE_URL", severity: "error", detail: "a scene references https://example.com/x.png", fix: "download it" }));
    expect([p.file, p.line, p.severity, p.message]).toEqual([null, null, "error", "a scene references https://example.com/x.png"]);
  });

  it("a location that is not at the start of the message is not trusted as the finding's place", () => {
    const p = parseFinding(f({ detail: "see also scenes/a.html:3 for the first use" }));
    expect(p.file).toBe("scenes/a.html");
    expect(p.message).toBe("see also scenes/a.html:3 for the first use");
  });

  it("falls back to the finding's scene_id when the message names none", () => {
    expect(parseFinding(f({ detail: "something", scene_id: "intro" })).scene).toBe("intro");
  });
});

describe("toDiagnostics", () => {
  const lines = ["<html>", "  <script>", "    tl.to('.a', { repeat: -1 });", "  </script>"];
  const range = (n: number) => {
    if (n < 1 || n > lines.length) return null;
    let from = 0;
    for (let i = 0; i < n - 1; i++) from += lines[i]!.length + 1;
    const lead = lines[n - 1]!.length - lines[n - 1]!.trimStart().length;
    return { from: from + lead, to: from + lines[n - 1]!.length };
  };
  const p = parseFinding(f({ detail: "scene 's' scenes/a.html:3: repeats forever", fix: "set repeat: 2" }));

  it("maps a finding to the trimmed range of its line, with the fix in the text", () => {
    const d = toDiagnostics([p], "scenes/a.html", range);
    expect(d).toHaveLength(1);
    expect(d[0]).toMatchObject({ severity: "warning", source: "mosio check" });
    expect(d[0]!.message).toBe("W_GSAP_REPEAT_INFINITE: repeats forever\nFix: set repeat: 2");
    const from = lines[0]!.length + 1 + lines[1]!.length + 1 + 4;
    expect([d[0]!.from, d[0]!.to]).toEqual([from, from + "tl.to('.a', { repeat: -1 });".length]);
  });

  it("ignores other files, project-level findings and lines the file no longer has", () => {
    const other = parseFinding(f({ detail: "scene 's' scenes/b.html:3: x" }));
    const none = parseFinding(f({ detail: "no place" }));
    const gone = parseFinding(f({ detail: "scene 's' scenes/a.html:99: x" }));
    expect(toDiagnostics([other, none, gone], "scenes/a.html", range)).toEqual([]);
  });

  it("an error keeps its severity", () => {
    const e = parseFinding(f({ code: "E_X", severity: "error", detail: "scene 's' scenes/a.html:1: broken" }));
    expect(toDiagnostics([e], "scenes/a.html", range)[0]!.severity).toBe("error");
  });
});

describe("lists", () => {
  const ps = [
    parseFinding(f({ detail: "scene 's' scenes/b.html:9: w" })),
    parseFinding(f({ detail: "scene 's' scenes/a.html:5: w" })),
    parseFinding(f({ detail: "scene 's' scenes/a.html:2: w" })),
    parseFinding(f({ code: "E_Y", severity: "error", detail: "scene 's' scenes/z.html:1: e" })),
  ];
  it("sorts errors first, then by file and line", () => {
    expect(sortProblems(ps).map((p) => `${p.code}@${p.file}:${p.line}`)).toEqual([
      "E_Y@scenes/z.html:1",
      "W_GSAP_REPEAT_INFINITE@scenes/a.html:2",
      "W_GSAP_REPEAT_INFINITE@scenes/a.html:5",
      "W_GSAP_REPEAT_INFINITE@scenes/b.html:9",
    ]);
  });
  it("counts per file", () => {
    expect(countsByFile(ps).get("scenes/a.html")).toEqual({ errors: 0, warnings: 2 });
    expect(countsByFile(ps).get("scenes/z.html")).toEqual({ errors: 1, warnings: 0 });
  });
  it("diagnosticText without a fix has no Fix line", () => {
    expect(diagnosticText({ ...ps[0]!, fix: null })).not.toContain("Fix:");
  });
});
