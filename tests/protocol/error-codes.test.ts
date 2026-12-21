/**
 * Error-code registry check: every code literal the Player, runtime and bridge produce
 * is registered in PROTOCOL_ERROR_CODES, PLAYER_ERROR_CODES or BRIDGE_ERROR_CODES, or is a known Core pass-through.
 * A new code fails this test until it is registered (and documented in PROTOCOL-SPEC.md §11).
 */
import { describe, expect, it } from "vitest";
import { readdirSync, readFileSync, statSync } from "node:fs";
import { join, resolve } from "node:path";
import { BRIDGE_ERROR_CODES, MOCK_ONLY_CODES, PLAYER_ERROR_CODES, PROTOCOL_ERROR_CODES } from "@mosio/protocol";

const ROOT = resolve(import.meta.dirname, "../..");
/** codes the Core itself emits and the bridge/preview origin pass through unchanged */
const CORE_PASSTHROUGH = ["E_MEDIA_CORRUPT", "E_MEDIA_MISSING", "E_FRAME_RANGE", "E_UNDECLARED_READ", "E_EDIT_TEXT", "E_EDIT_TEXT_STRUCTURE", "E_EDIT_STYLE", "E_BARRIER_TIMEOUT", "E_UNKNOWN_ID", "E_FONT_FALLBACK", "E_FRAME", "E_UNDECLARED_ASSET", "E_PATH", "E_ASSET_MISSING", "E_NOTES", "E_NOTE_NOT_FOUND", "E_NOTE_TIME", "E_NOTE_REVISION", "E_NOTE_CLOSED", "E_NOTE_OPEN", "E_NOTE_LABEL", "E_NOTE_DELETE", "E_NOTE_EXISTS", "E_BASE_REQUIRED", "E_VIDEO_UNSUPPORTED", "E_CUTOUT_INFER", "E_CAMERA_BAD_SHOT", "E_TEXT_OVERFLOW", "W_LOW_CONTRAST", "E_OFF_CANVAS", "W_TEXT_NO_ID", "W_TIME_LABEL_UNKNOWN", "W_TIME_FAR", "W_TIME_REORDER", "W_TIME_LATE"];
const files = (d: string): string[] => readdirSync(d).flatMap((f) => { const p = join(d, f); return statSync(p).isDirectory() ? files(p) : /\.tsx?$/.test(f) ? [p] : []; });

describe("error-code registry", () => {
  it("mock-only codes are not produced outside the mock runtime", () => {
    for (const dir of ["packages/player/src", "packages/sdk/src", "packages/player-react/src"]) {
      for (const f of files(join(ROOT, dir))) for (const c of MOCK_ONLY_CODES) expect(readFileSync(f, "utf8").includes(`"${c}"`), `${c} in ${f}`).toBe(false);
    }
  });
  it("every produced code is registered", () => {
    const known = new Set<string>([...PROTOCOL_ERROR_CODES, ...PLAYER_ERROR_CODES, ...BRIDGE_ERROR_CODES, ...MOCK_ONLY_CODES, ...CORE_PASSTHROUGH]);
    const used = new Map<string, string>();
    for (const dir of ["packages/player/src", "packages/runtime/src", "packages/sdk/src", "packages/player-react/src", "packages/media/src"]) {
      for (const f of files(join(ROOT, dir))) for (const m of readFileSync(f, "utf8").matchAll(/"([EW]_[A-Z0-9_]+)"/g)) used.set(m[1]!, f.slice(ROOT.length + 1));
    }
    const missing = [...used].filter(([c]) => !known.has(c)).map(([c, f]) => `${c} (${f})`);
    expect(missing).toEqual([]);
  });
});
