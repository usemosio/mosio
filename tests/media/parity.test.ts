// Parity with the Rust Core on real fixtures: for every clip of every native-media fixture, the browser-side math
// picks the same first/last source frame the Core's planner reports (`mosio media clips`). Needs MOSIO_BIN.
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { describe, expect, it } from "vitest";
import { clipSourceFrame } from "@mosio/media";

const BIN = process.env.MOSIO_BIN;
const root = resolve(import.meta.dirname, "../..");
const run = (args: string[]) => JSON.parse(execFileSync(BIN!, args, { cwd: root, maxBuffer: 1 << 28 }).toString());

describe.skipIf(!BIN)("TS clip time == Core clip time", () => {
  for (const p of ["nm-footage", "nm-overlay", "nm-mixed", "nm-external", "nm-audio", "nm-hybrid-demo"]) {
    it(p, () => {
      const dir = join(root, "fixtures", p);
      const proj = JSON.parse(readFileSync(join(dir, "mosio.json"), "utf8"));
      const core = run(["media", "clips", dir]);
      let checked = 0;
      for (const t of proj.tracks) {
        for (const c of t.clips) {
          if (t.kind !== "video" || c.src.endsWith("artifact.json")) continue;
          const probe = run(["media", "probe", join(dir, c.src), "--index"]);
          if (!probe.index) continue;
          const cc = core.clips.find((x: { id: string }) => x.id === c.id);
          expect(clipSourceFrame(c, 0, proj.fps, probe.index)).toBe(cc.first_source_frame);
          expect(clipSourceFrame(c, c.frames - 1, proj.fps, probe.index)).toBe(cc.last_source_frame);
          checked++;
        }
      }
      expect(checked).toBeGreaterThan(0);
    });
  }
});
