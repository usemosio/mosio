/**
 * Named time points, additive within protocol v2: `times.list` and `times.set` (docs/design/TIME-EVENTS.md).
 *
 * A scene declares a point with `__mosio.at(label, seconds)`; the Core learns each scene's points by loading it to
 * frame 0 (`mosio scene times`) and stores hand-tuned overrides in the project's `timing.json`
 * (`mosio edit P time-point`). A timeline draws one handle per point at `value` and, on drop, sends `times.set` with
 * the snapshot's tree token (`base_tree`) or revision; the Core refuses a stale base and a time outside the scene.
 * Request params are STRICT and bounded; results are tolerant like every received shape.
 */
import { z } from "zod";
import { RevisionId, SceneId } from "./schema.ts";

/** the runtime's rule (runtime.js `at`): 1-64 letters, digits, `.`, `_`, `-`, starting with a letter or digit */
export const TimeLabel = z.string().regex(/^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$/, "time point label must be 1-64 of [A-Za-z0-9._-], starting with a letter or digit");
const Seconds = z.number().finite().min(0).max(1_000_000);

export const TimePointSchema = z.object({
  label: z.string(),
  /** the default written in the scene code */
  default: z.number(),
  /** the effective time: the override if one is stored, else the default */
  value: z.number(),
  overridden: z.boolean(),
});
export type TimePointData = z.infer<typeof TimePointSchema>;

export const TimeWarningSchema = z.object({ code: z.string(), message: z.string(), fix: z.string().optional() });

export const SceneTimesSchema = z.object({
  scene: z.string(),
  frames: z.number(),
  duration_s: z.number(),
  /** false when the points could not be read without starting other work (a render with no cached frames); see `reason` */
  complete: z.boolean().default(true),
  reason: z.string().optional(),
  /** in declaration order */
  points: z.array(TimePointSchema),
  /** stored overrides whose label the scene does not declare (ignored by the runtime; W_TIME_LABEL_UNKNOWN) */
  unknown: z.array(z.string()),
  /** W_TIME_LABEL_UNKNOWN, W_TIME_FAR, W_TIME_REORDER, W_TIME_LATE */
  warnings: z.array(TimeWarningSchema),
});
export type SceneTimesData = z.infer<typeof SceneTimesSchema>;

/** `tree` is the working-tree token the points were read at (the Core refuses with E_TREE_CHANGED if it moved meanwhile) */
export const TimesListResult = z.object({ scenes: z.array(SceneTimesSchema), tree: z.string(), complete: z.boolean().default(true) });

export const TimesSetResult = z.object({
  edited: z.object({ op: z.literal("time-point"), scene: z.string(), label: z.string(), from: z.number().nullable(), to: z.number().nullable(), changed: z.boolean() }),
  /** the revision the edit recorded; null when nothing changed */
  revision: z.object({ id: RevisionId, created: z.boolean() }).nullable(),
  /** working-tree token right after the write */
  tree: z.string(),
});

const ProjectRef = z.strictObject({ project_id: z.string().min(1).max(512) });

export const TimesParams = {
  list: ProjectRef.extend({ scene_id: SceneId.optional() }),
  /** `seconds: null` removes the override (the point goes back to its default) */
  set: ProjectRef.extend({ scene_id: SceneId, label: TimeLabel, seconds: Seconds.nullable() }),
};

export const TIMES_FEATURES = ["times.read", "times.write"] as const;
