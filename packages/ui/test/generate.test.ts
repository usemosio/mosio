import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";
import { cssValue, cssVarName, diffExports, generate, iconToJsx, svgBodyToJsx, TokenError, validateExport, type WonderExport, type WonderToken } from "../src/tokens/generate.ts";

const snapshot = JSON.parse(readFileSync(new URL("../wonder/export.json", import.meta.url), "utf8")) as WonderExport;
const clone = (): WonderExport => JSON.parse(JSON.stringify(snapshot)) as WonderExport;
const tok = (name: string) => snapshot.tokens.find((t) => t.name === name)!;

describe("Wonder export snapshot", () => {
  it("is the 2026-11-24 Wonder snapshot: 90 tokens, 54 icons, valid", () => {
    expect(snapshot.tokens).toHaveLength(90);
    expect(snapshot.icons).toHaveLength(54);
    expect(() => validateExport(snapshot)).not.toThrow();
  });
});

describe("token rules", () => {
  const byName = new Map(snapshot.tokens.map((t) => [t.name, t]));
  it("keeps Wonder cssVar names and refuses a cssVar that does not follow the token name", () => {
    expect(cssVarName(tok("surface/card"))).toBe("--surface-card");
    expect(cssVarName(tok("space/3-5"))).toBe("--space-3-5");
    expect(() => cssVarName({ ...tok("surface/card"), cssVar: "var(--color-surface-card)" })).toThrow(TokenError);
  });
  it("resolves aliases to references, fonts to stacks, tracking to px and opacity to a fraction", () => {
    expect(cssValue(tok("status/warning"), byName)).toBe("var(--accent-amber)");
    expect(cssValue(tok("font/body"), byName)).toBe('"Inter", ui-sans-serif, system-ui, sans-serif');
    expect(cssValue(tok("tracking/wordmark"), byName)).toBe("-0.45px");
    expect(cssValue(tok("opacity/disabled"), byName)).toBe("0.4");
    expect(cssValue(tok("line-height/body"), byName)).toBe("1.45");
    expect(cssValue(tok("surface/ground"), byName)).toBe("#0a0a0f");
  });
  it("rejects malformed values and dangling aliases", () => {
    const bad = (t: Partial<WonderToken>) => () => cssValue({ ...tok("surface/card"), ...t } as WonderToken, byName);
    expect(bad({ value: "red" })).toThrow(/not hex/);
    expect(bad({ aliasOf: "nope/missing" })).toThrow(/alias target/);
    expect(() => cssValue({ ...tok("space/4"), value: "1rem" }, byName)).toThrow(/not px/);
  });
});

describe("generated files", () => {
  const files = generate(snapshot);
  it("emits every token once, with Wonder names, plus the shadow composites", () => {
    const css = files["src/generated/tokens.css"]!;
    for (const t of snapshot.tokens) expect(css).toContain(`  ${cssVarName(t)}: `);
    expect(css.match(/^ {2}--[a-z0-9-]+: /gm)).toHaveLength(93);
    expect(css).toContain("--shadow-overlay: 0 var(--shadow-overlay-y) var(--shadow-overlay-blur) var(--effect-drop-shadow);");
    // the four status tokens that player-react and agent-react lacked
    for (const v of ["--status-error: #f87171", "--status-error-glow: #f8717124", "--status-success: #34d399", "--status-success-glow: #34d39924"]) expect(css).toContain(v);
  });
  it("maps every colour into the Tailwind theme onto the Wonder variable (no second value)", () => {
    const theme = files["src/generated/theme.css"]!;
    const colors = snapshot.tokens.filter((t) => t.type === "color");
    expect(colors).toHaveLength(29);
    for (const t of colors) expect(theme).toContain(`--color-${cssVarName(t).slice(2)}: var(${cssVarName(t)});`);
    expect(theme).not.toMatch(/#[0-9a-f]{3,8}/i);
    expect(theme).toContain("--font-sans: var(--font-body);");
  });
  it("is deterministic and independent of input order", () => {
    const shuffled = clone();
    shuffled.tokens.reverse();
    shuffled.icons.reverse();
    expect(generate(shuffled)).toEqual(files);
  });
  it("emits one icon component per Wonder icon plus the Feather supplement, without innerHTML", () => {
    const icons = files["src/generated/icons.tsx"]!;
    for (const i of snapshot.icons) expect(icons).toContain(`export const ${i.componentName} = createIcon(`);
    expect(icons).toContain("export const MediaPause = createIcon(");
    expect(icons).not.toContain("dangerouslySetInnerHTML");
    expect(icons).toContain('<path d="m6 9 6 6 6-6" />'); // arrows/chevron-down, verbatim geometry
  });
});

describe("icon parsing", () => {
  it("accepts Feather markup and rejects anything that is not a geometry primitive", () => {
    expect(svgBodyToJsx('<circle cx="12" cy="12" r="3"/><path d="M1 1"/>', "t")).toBe('<circle cx="12" cy="12" r="3" /><path d="M1 1" />');
    expect(() => svgBodyToJsx('<script>alert(1)</script>', "t")).toThrow(TokenError);
    expect(() => svgBodyToJsx('<path d="M1 1" onload="x()"/>', "t")).toThrow(/onload/);
    expect(() => svgBodyToJsx('<image href="x.png"/>', "t")).toThrow(/image/);
  });
  it("refuses an icon whose root is not the Feather template", () => {
    const i = snapshot.icons[0]!;
    expect(() => iconToJsx({ ...i, svg: i.svg.replace('stroke-width="2"', 'stroke-width="1.5"') })).toThrow(/stroke-width/);
  });
});

describe("drift against a fresh Wonder export", () => {
  it("reports nothing for an identical export", () => {
    expect(diffExports(snapshot, clone())).toEqual({ added: [], removed: [], changed: [] });
  });
  it("reports changed, added and removed tokens and icons", () => {
    const fresh = clone();
    fresh.tokens.find((t) => t.name === "accent/blue")!.value = "#3366ff";
    fresh.tokens.push({ name: "radius/2xl", type: "dimension", value: "16px", cssVar: "var(--radius-2xl)" });
    fresh.icons = fresh.icons.filter((i) => i.name !== "actions/x");
    const d = diffExports(snapshot, fresh);
    expect(d.changed.map((c) => c.name)).toEqual(["token accent/blue"]);
    expect(d.added).toEqual(["token radius/2xl"]);
    expect(d.removed).toEqual(["icon actions/x"]);
  });
  it("makes the generated CSS follow a value change in Wonder", () => {
    const fresh = clone();
    fresh.tokens.find((t) => t.name === "accent/blue")!.value = "#3366FF";
    expect(generate(fresh)["src/generated/tokens.css"]).toContain("--accent-blue: #3366ff;");
  });
});
