/** A Compare pane says "Memuat versi…" while its version loads instead of staying black, and its error box when it fails. */
import { describe, expect, it } from "vitest";
import { comparePaneLoading } from "../../../packages/player-react/src/components/compare.tsx";

const base = { status: "ready" as const, error: null, buffering: false, loadingScenes: [] as string[] };

describe("Compare pane loading", () => {
  it("is loading before the first frame and while a scene of the version loads", () => {
    expect(comparePaneLoading({ ...base, status: "idle" })).toBe(true);
    expect(comparePaneLoading({ ...base, status: "loading" })).toBe(true);
    expect(comparePaneLoading({ ...base, buffering: true, loadingScenes: ["intro"] })).toBe(true);
  });
  it("is not loading once shown, for a slow frame, or with an error", () => {
    expect(comparePaneLoading(base)).toBe(false);
    expect(comparePaneLoading({ ...base, buffering: true })).toBe(false);
    expect(comparePaneLoading({ ...base, status: "error" })).toBe(false);
    expect(comparePaneLoading({ ...base, status: "loading", error: { code: "E_REVISION_UNAVAILABLE", message: "x", at: 0 } })).toBe(false);
  });
});
