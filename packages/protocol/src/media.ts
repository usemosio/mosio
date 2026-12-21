/**
 * Native media methods, additive within protocol v2.
 *
 * The Core's media documents are owned by Native Media and versioned by their own `schema` strings
 * (`mosio.media-info/1`, `mosio.filmstrip/1`, …; packages/media/src/types.ts). The protocol therefore validates the
 * fields a client relies on and PRESERVES every other field (looseObject), instead of keeping a second copy of those
 * schemas that would strip what a newer Core adds. Request params are strict.
 *
 * Paths are project-relative and must name a DECLARED asset (mosio.json `assets`; `mosio check` guarantees that clip
 * and caption media are declared). Anything else is refused with E_UNDECLARED_ASSET; declaring footage is an explicit,
 * mutating `media.import`. Path rules (relative, normal components, no `..`) apply to every path; the Core
 * re-checks them.
 */
import { z } from "zod";
import { openEnum, ProtocolErrorSchema, RenderJobState } from "./schema.ts";

/** project-relative path of a declared asset (validated again server-side against mosio.json `assets`) */
export const MediaPath = z
  .string()
  .min(1)
  .max(1024)
  .refine((p) => !p.startsWith("/") && !p.includes("\\") && !p.includes("\0") && p.split("/").every((c) => c !== "" && c !== "." && c !== ".."), "path must be project-relative with normal components (no '..', no absolute path)")
  .describe("project-relative path of a declared asset (mosio.json assets)");

const MediaKind = openEnum(["video", "image", "audio"]);

/** `mosio.media-info/1` (Core `mosio media probe`); every other field is preserved */
export const MediaInfoSchema = z.looseObject({
  schema: z.string(),
  path: z.string(),
  kind: MediaKind,
  duration_us: z.number().nullable(),
});
export const MediaAssetEntry = z.object({
  path: z.string(),
  info: MediaInfoSchema.nullable(),
  error: z.object({ code: z.string(), message: z.string() }).nullable(),
  /** a generated proxy for this asset, when the runtime has one (preview.media {role: "proxy", path}) */
  proxy: z.object({ path: z.string(), url: z.string() }).nullable(),
});
/** `mosio.filmstrip/1` + `url` (browser URL of the tile image, served by the runtime) */
export const FilmstripSchema = z.looseObject({
  schema: z.string(),
  url: z.string(),
  tile_width: z.number(),
  tile_height: z.number(),
  tiles: z.array(z.looseObject({ x: z.number(), frame: z.number(), time_us: z.number() })),
});
/** audiowaveform v2 peaks: [min, max] per channel per bucket */
export const PeaksSchema = z.looseObject({
  version: z.number(),
  channels: z.number(),
  sample_rate: z.number(),
  samples_per_pixel: z.number(),
  length: z.number(),
  data: z.array(z.number()),
});
/** one decoded source frame (exact: pts + RGBA hash) + `url` */
export const MediaStillSchema = z.looseObject({
  frame: z.number(),
  pts: z.number(),
  time_us: z.number(),
  width: z.number(),
  height: z.number(),
  rgba_blake3: z.string(),
  url: z.string(),
});
export const CueSchema = z.looseObject({ start_us: z.number(), end_us: z.number(), text: z.string() });
/** `mosio media capabilities` (decoders, limits, …): opaque beyond the schema id */
export const MediaCapabilitiesSchema = z.looseObject({ schema: z.string() });
const SceneTransitionRef = z.looseObject({ from: z.string(), to: z.string(), kind: z.string(), frames: z.number() });
/** one block of the HTML scene program (`mosio media clips` `scenes[]`): everything a drag needs */
export const SceneBlockSchema = z.looseObject({
  id: z.string(),
  src: z.string().optional(),
  index: z.number(),
  /** derived start frame (order + durations + transition overlaps); a scene has no absolute start in the format */
  start: z.number(),
  frames: z.number(),
  end: z.number(),
  transition_in: SceneTransitionRef.nullable(),
  transition_out: SceneTransitionRef.nullable(),
  /** shortest the scene can be retimed to */
  min_frames: z.number(),
  movable: z.boolean(),
  retimable: z.boolean(),
});

/** a clip of `mosio media clips` `clips[]`: `label` is the optional display name (mosio.json clip `label`; `null` when unset) */
export const MediaClipRefSchema = z.looseObject({ id: z.string(), label: z.string().max(80).nullable().optional() });
/** resolved hybrid layout (`mosio media clips`): kept whole */
export const MediaClipsSchema = z.looseObject({ scenes: z.array(SceneBlockSchema).optional(), clips: z.array(MediaClipRefSchema).optional() });
/** the raw project manifest (mosio.json, format v0 + media extension) as the media UI reads it */
export const MediaManifestSchema = z.looseObject({ name: z.string(), fps: z.number(), width: z.number(), height: z.number() });

const Ref = { project_id: z.string().min(1).max(512) };
export const MediaParams = {
  capabilities: z.strictObject({}),
  manifest: z.strictObject(Ref),
  assets: z.strictObject(Ref),
  probe: z.strictObject({ ...Ref, path: MediaPath }),
  filmstrip: z.strictObject({ ...Ref, path: MediaPath, count: z.int().min(1).max(64).default(10), height: z.int().min(16).max(512).default(60) }),
  waveform: z.strictObject({ ...Ref, path: MediaPath, samples_per_pixel: z.int().min(16).max(65536).default(480) }),
  still: z
    .strictObject({ ...Ref, path: MediaPath, frame: z.int().nonnegative().optional(), time: z.string().regex(/^[0-9][0-9:.]*$/).max(32).optional(), width: z.int().min(16).max(7680).optional() })
    .refine((p) => (p.frame === undefined) !== (p.time === undefined), "exactly one of frame or time"),
  cues: z.strictObject({ ...Ref, path: MediaPath }),
  clips: z.strictObject(Ref),
};

export const MEDIA_FEATURES = ["media.probe", "media.filmstrip", "media.waveform", "media.still", "media.cues", "media.clips"] as const;

// ---------------------------------------------------------------- mutations, frames, plans

const ClipId = z.string().min(1).max(256);
/** a captions track names its file through mosio.json `captions` ({id, src}); edits address it by id, never by path */
const CaptionId = z.string().min(1).max(256).describe("id of a captions track declared in mosio.json captions");
const Int = z.int();
/** an HTML scene of mosio.json `scenes` (the Core's own id rule) */
const SceneId = z.string().min(1).max(256).regex(/^[A-Za-z0-9_-]+$/).describe("id of an HTML scene declared in mosio.json scenes");
/** frames (`90`, `"90f"`) or seconds (`"3s"`, `"1.5s"`, `"3/2s"`, rounded to whole frames at the project rate) */
const SceneDuration = z
  .union([Int.positive().max(1_000_000), z.string().max(32).regex(/^(?:[0-9]+f?|[0-9]+(?:\.[0-9]{1,9})?s|[0-9]+\/[0-9]+s)$/)])
  .describe("frames (90, \"90f\") or seconds (\"3s\", \"1.5s\", \"3/2s\"), rounded to whole frames");
/** free text label of a scene, 1 to 80 characters (the Core trims it and refuses control characters) */
export const SceneTitle = z.string().min(1).max(80).regex(/^[^\u0000-\u001f\u007f]+$/);
/** what a scene is for: a short lowercase token. Only the format is validated; SUGGESTED_SCENE_ROLES lists the common ones */
export const SceneRole = z.string().min(1).max(32).regex(/^[a-z][a-z0-9_-]*$/);
/** suggested roles, for teaching and storytelling as much as for marketing; any other token of the right format is valid */
export const SUGGESTED_SCENE_ROLES = ["intro", "question", "explain", "example", "step", "compare", "recap", "answer", "hook", "problem", "product", "proof", "price", "cta", "other"] as const;
/** the Core's structured media edits (`mosio media edit P <op>`), one strict shape per op */
export const MediaEditOp = z.discriminatedUnion("op", [
  z.strictObject({ op: z.literal("trim"), clip: ClipId, head: Int.nonnegative().optional(), tail: Int.nonnegative().optional() }),
  z.strictObject({ op: z.literal("split"), clip: ClipId, at: Int.nonnegative(), new_id: ClipId.optional() }),
  z.strictObject({ op: z.literal("slip"), clip: ClipId, by: z.string().max(64) }),
  z.strictObject({ op: z.literal("move"), clip: ClipId, to: Int.nonnegative() }),
  z.strictObject({ op: z.literal("speed"), clip: ClipId, speed: z.string().max(32), keep_source_range: z.boolean().optional() }),
  z.strictObject({ op: z.literal("freeze"), clip: ClipId, at: Int.nonnegative(), frames: Int.positive() }),
  z.strictObject({ op: z.literal("crop"), clip: ClipId, crop: z.strictObject({ left: z.number().optional(), top: z.number().optional(), right: z.number().optional(), bottom: z.number().optional() }) }),
  z.strictObject({ op: z.literal("fit"), clip: ClipId, fit: z.enum(["contain", "cover", "fill", "none"]) }),
  z.strictObject({ op: z.literal("transform"), clip: ClipId, transform: z.strictObject({ x: z.number().optional(), y: z.number().optional(), scale: z.number().optional(), rotation: z.number().optional() }) }),
  z.strictObject({ op: z.literal("opacity"), clip: ClipId, opacity: z.number().min(0).max(1) }),
  z.strictObject({ op: z.literal("gain"), clip: ClipId, db: z.number().min(-120).max(48) }),
  z.strictObject({ op: z.literal("fade"), clip: ClipId, fade_in: Int.nonnegative().optional(), fade_out: Int.nonnegative().optional() }),
  z.strictObject({ op: z.literal("mute"), clip: ClipId }),
  z.strictObject({ op: z.literal("unmute"), clip: ClipId }),
  z.strictObject({ op: z.literal("transition"), clip: ClipId, kind: z.enum(["crossfade", "wipe-left", "none"]), frames: Int.positive().optional() }),
  z.strictObject({ op: z.literal("track"), track: ClipId, gain_db: z.number().optional(), mute: z.boolean().optional(), solo: z.boolean().optional() }),
  /** reorder the HTML scene program: scene `scene` goes to zero-based position `index`; its entry transition travels with it */
  z.strictObject({ op: z.literal("scene-move"), scene: SceneId, index: Int.nonnegative() }),
  /** set an HTML scene's length; later scenes ripple (media clips, at absolute frames, do not move) */
  z.strictObject({ op: z.literal("scene-retime"), scene: SceneId, duration: SceneDuration }),
  /** set or clear a scene's label and role (`null` clears, absent keeps); labels never change a render. See SceneTitle / SceneRole */
  z.strictObject({ op: z.literal("scene-meta"), scene: SceneId, title: SceneTitle.nullable().optional(), role: SceneRole.nullable().optional() }).refine((e) => e.title !== undefined || e.role !== undefined, "scene-meta needs title and/or role"),
  z.strictObject({ op: z.literal("caption-text"), captions: CaptionId, index: Int.nonnegative(), text: z.string().max(4000) }),
]);
export type MediaEditOpData = z.infer<typeof MediaEditOp>;

/** `mosio media edit` result (+ `tree`: the working-tree token right after the write, under the write lock) */
export const MediaEditResultSchema = z.looseObject({
  revision: z.looseObject({ id: z.string() }).nullable().optional(),
  /** what the Core did; scene ops: `index: [from, to]` or `frames: [old, new]`, `retargeted_transitions`, `dropped_transitions`, `moved_clips`, `unmoved_clips` */
  edited: z
    .looseObject({
      op: z.string().optional(),
      scene: z.string().optional(),
      changed: z.boolean().optional(),
      index: z.tuple([z.number(), z.number()]).optional(),
      frames: z.tuple([z.number(), z.number()]).optional(),
      retargeted_transitions: z.array(z.looseObject({ from: z.tuple([z.string(), z.string()]), to: z.string(), kind: z.string(), frames: z.number() })).optional(),
      dropped_transitions: z.array(z.looseObject({ from: z.string(), to: z.string(), kind: z.string(), frames: z.number() })).optional(),
      /** audio clips that rippled with the scene they start in (scene-move, scene-retime): `from`/`to` are start frames */
      moved_clips: z.array(z.looseObject({ id: z.string(), track: z.string(), scene: z.string(), from: z.number(), to: z.number() })).optional(),
      /** audio clips that span several scenes and stayed at their frame (`reason: "spans_scenes"`) */
      unmoved_clips: z.array(z.looseObject({ id: z.string(), track: z.string(), start: z.number(), scene: z.string(), reason: z.string() })).optional(),
      /** notes anchored to a scene whose time followed it (scene-move, scene-retime): `from`/`to` are start frames */
      moved_notes: z.array(z.looseObject({ id: z.string(), scene: z.string(), from: z.number(), to: z.number() })).optional(),
      /** notes whose scene no longer exists; their absolute time is left as it is */
      orphaned_notes: z.array(z.looseObject({ id: z.string(), scene: z.string() })).optional(),
    })
    .optional(),
  /** scene ops: the scene program after the edit (same shape as `media.clips` `scenes`) */
  scenes: z.array(SceneBlockSchema).optional(),
  tree: z.string().nullable().optional(),
});
/** one exact composited timeline frame of a hybrid project + `url` */
export const CompositedFrameSchema = z.looseObject({ frame: z.number(), url: z.string(), exact: z.boolean() });
/** `mosio plan` (scene or hybrid project): kept whole */
export const MediaPlanSchema = z.looseObject({ total_frames: z.number() });

/** a file to import, relative to one of the runtime's configured import roots (never an arbitrary host path) */
export const ImportSource = z
  .string()
  .min(1)
  .max(1024)
  .refine((p) => !p.startsWith("/") && !p.includes("\\") && !p.includes("\0") && p.split("/").every((c) => c !== "" && c !== "." && c !== ".."), "source must be relative to an import root");

const Pid = z.string().min(1).max(512);
export const MediaParamsB = {
  edit: z.strictObject({ project_id: Pid, edit: MediaEditOp }),
  import: z.strictObject({ project_id: Pid, source: ImportSource, as: MediaPath.optional() }),
  frame: z.strictObject({ project_id: Pid, frame: Int.nonnegative() }),
  plan: z.strictObject({ project_id: Pid }),
  /**
   * Cut a person out of a declared video (`mosio media cutout`): a long-running job. The result is a WebM with alpha,
   * imported into the project as a declared asset at `as` (default `assets/cutouts/<name>-cutout.webm`).
   * `model` is a registry id or role (`portrait`, `subject`); `subject` is for stills only.
   */
  cutout: z.strictObject({
    project_id: Pid,
    path: MediaPath,
    as: MediaPath.optional(),
    model: z.string().regex(/^[a-z0-9][a-z0-9-]{0,62}$/).default("portrait"),
    feather: z.int().min(0).max(32).default(1),
    erode: z.int().min(0).max(16).default(1),
    clamp: z.tuple([z.int().min(0).max(254), z.int().min(1).max(255)]).refine(([lo, hi]) => lo < hi, "clamp must be [lo, hi] with lo < hi").optional(),
    smooth: z.int().min(0).max(8).default(0),
    /** static garbage matte, `x,y,w,h` in pixels or percent: alpha outside `keep` and inside `drop` becomes 0 (agents fill them from a still) */
    keep: z.array(z.string().regex(/^[0-9.%]+(,[0-9.%]+){3}$/).max(64)).max(8).optional(),
    drop: z.array(z.string().regex(/^[0-9.%]+(,[0-9.%]+){3}$/).max(64)).max(16).optional(),
    keep_all: z.boolean().default(false),
    decontaminate: z.boolean().default(true),
    /** percent of the frame below which a frame is made transparent; omitted = off */
    skip_empty: z.int().min(0).max(90).optional(),
  }),
  job: z.strictObject({ job_id: z.string().min(1).max(128) }),
};

/** a long-running media job (`media.cutout`): progress in frames, the declared output asset, the Core's report */
export const MediaJobSchema = z.object({
  job_id: z.string(),
  kind: openEnum(["media.cutout"]),
  state: RenderJobState,
  progress: z.object({ frames_done: z.int().nonnegative(), frames_total: z.int().nonnegative() }).nullable(),
  /** project-relative path of the declared output asset, once the job succeeded */
  output: z.string().nullable(),
  revision_id: z.string().nullable(),
  error: ProtocolErrorSchema.nullable(),
  /** the Core's `mosio.cutout/1` document (model, fingerprint, alpha hash, empty and skipped frames, warnings) */
  report: z.record(z.string(), z.unknown()).nullable(),
  tree: z.string().nullable().optional(),
});

export const MEDIA_FEATURES_B = ["media.edit", "media.import", "media.frame", "media.scene_edit", "media.cutout"] as const;
