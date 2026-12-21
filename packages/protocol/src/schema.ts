/**
 * Protocol data contracts (schema-first in TypeScript with zod 4; JSON Schema is emitted to
 * schema/mosio-protocol.schema.json for the Rust Core and other languages — see PROTOCOL-SPEC.md §2 for why).
 *
 * Wire naming is snake_case to match the Core's JSON output (main.rs prints serde structs as-is).
 * Every frame is an integer in the project rate unless a field says otherwise.
 */
import { z } from "zod";
import { VideoInfo } from "./videos.ts";

/**
 * v2 = first forward-compatible baseline: responses, data and events are TOLERANT (unknown fields are
 * stripped, unknown features mean "unsupported", unknown event types are skipped); requests stay STRICT.
 * v1 (3526b56) validated responses strictly, so it cannot interoperate with any additive change and is refused with
 * E_PROTOCOL_VERSION instead of failing later. Semantic (non-additive) changes require a new major version.
 */
export const PROTOCOL_VERSION = 2 as const;
/** Oldest protocol version this package can still speak. */
export const PROTOCOL_MIN_VERSION = 2 as const;

/**
 * Tolerant object for anything a peer SENDS US (responses, data, events), at EVERY depth: unknown
 * keys are stripped, not rejected. Request params use z.strictObject explicitly.
 */
const obj = z.object;

/**
 * Open enum for received values: a value a newer peer adds reads as "unknown" instead of failing the
 * whole message. The JSON Schema input side is a plain string. Requests use z.enum (closed) instead.
 */
export function openEnum<const T extends readonly [string, ...string[]]>(values: T) {
  const known = new Set<string>(values);
  return z
    .string()
    .transform((v): T[number] | "unknown" => (known.has(v) ? (v as T[number]) : "unknown"))
    .describe(`one of: ${values.join(", ")}; values added by newer peers read as "unknown"`);
}

/** unknown `kind` values of received tagged unions read as `{ kind: "unknown", raw_kind }` */
function unknownKind(known: readonly string[]) {
  const kinds = new Set(known);
  return (v: unknown) => {
    if (!v || typeof v !== "object") return v;
    const k = (v as { kind?: unknown }).kind;
    return typeof k === "string" && kinds.has(k) ? v : { kind: "unknown", raw_kind: String(k) };
  };
}
const UnknownVariant = obj({ kind: z.literal("unknown"), raw_kind: z.string().optional() });

// ---------- primitives ----------
export const Frame = z.int().nonnegative().max(Number.MAX_SAFE_INTEGER).describe("frame index in the project rate");
export const PosInt = z.int().positive().max(Number.MAX_SAFE_INTEGER);
export const RationalSchema = obj({ num: PosInt, den: PosInt }).describe("reduced rational, e.g. 30/1 or 30000/1001");
export const FrameRangeSchema = obj({ start: Frame, end: Frame })
  .refine((r) => r.end >= r.start, "end must be >= start")
  .describe("half-open [start, end)");
export const TimestampSchema = obj({ frame: Frame, rate: RationalSchema });

export const ProjectId = z.string().min(1).max(512).describe("opaque project identifier (local adapter: absolute project dir)");
/** Core revision ids are hex BLAKE3/SHA digests (revision.rs); mock ids are any non-empty token. */
export const RevisionId = z.string().min(1).max(128);
export const SceneId = z.string().regex(/^[A-Za-z0-9_-]+$/, "scene id must be [A-Za-z0-9_-]+ (project.rs E_SCENE_ID)");
/** `data-mosio-id="<scene>/<name>"` (PROJECT-FORMAT.md §Semantic IDs). Kept loose: imported projects may differ. */
export const ElementId = z.string().min(1).max(256);
export const CorrelationId = z.string().min(1).max(64);

export const Point = obj({ x: z.number().finite(), y: z.number().finite() });
export const BoundingBox = obj({ x: z.number().finite(), y: z.number().finite(), width: z.number().finite().nonnegative(), height: z.number().finite().nonnegative() })
  .describe("composition pixels, origin top-left of the composition");

// ---------- errors ----------
export const PROTOCOL_ERROR_CODES = [
  "E_PROTOCOL_VERSION",
  "E_BAD_REQUEST",
  "E_BAD_RESPONSE",
  "E_UNKNOWN_METHOD",
  "E_UNSUPPORTED",
  "E_CANCELLED",
  "E_TIMEOUT",
  "E_REVISION_CONFLICT",
  "E_RESYNC_REQUIRED",
  "E_TRANSPORT",
  "E_UNAUTHORIZED",
  "E_NOT_FOUND",
  "E_PREVIEW_UNAVAILABLE",
  "E_INTERNAL",
  "E_DUPLICATE_REQUEST",
  // Core hardening (mosio-hardening docs/SDK-INTEGRATION.md §9): retryable
  "E_RENDERER_CRASHED",
  "E_TARGET_CLOSED",
  "E_BROWSER_CRASHED",
  "E_BUSY",
] as const;

/**
 * Codes produced outside the wire protocol. They travel in the same
 * {code, message, …} shape and are documented in PROTOCOL-SPEC.md §11. Core codes pass through unchanged.
 */
export const PLAYER_ERROR_CODES = [
  "E_PREVIEW_ISOLATION", "E_PREVIEW_TIMEOUT", "E_PREVIEW_AGENT", "E_PREVIEW_HUNG", "E_PREVIEW_RELOADED", "E_PREVIEW_LIMIT",
  "E_SCENE_SCRIPT_ERROR", "E_SEEK", "E_MEDIA_SEEK_TIMEOUT", "E_NOT_LOADED", "E_ASSET_DECODE", "E_UNKNOWN_SCENE",
  "E_SUPERSEDED", "E_PREVIEW", "W_CONSOLE_ERROR", "W_AUDIO_BLOCKED", "W_MEDIA_PROXY", "W_MEDIA_LAYER", "W_WEBGL_UNAVAILABLE",
] as const;
/** produced only by the mock runtime, with no Core equivalent yet (mock divergence): never rely on them */
export const MOCK_ONLY_CODES = ["W_UNSAFE_ZONE"] as const;
export const BRIDGE_ERROR_CODES = ["E_CORE", "E_CORE_SPAWN", "E_CORE_OUTPUT_TOO_LARGE", "E_BRIDGE", "E_METHOD", "E_HOST", "E_ORIGIN", "E_CONTENT_TYPE", "E_MEDIA", "E_MANIFEST", "E_NOT_A_PROJECT", "W_WATCH_FAILED", "W_WATCH_UNAVAILABLE"] as const;

/** codes a client may retry automatically (same request; for mutations only with the same idempotency key) */
export const RETRYABLE_CODES = new Set(["E_TIMEOUT", "E_TRANSPORT", "E_RENDERER_CRASHED", "E_TARGET_CLOSED", "E_BROWSER_CRASHED", "E_BUSY"]);

export const ErrorCode = z.string().regex(/^[EW]_[A-Z0-9_]+$/).describe("stable code; Core codes (E_BARRIER_TIMEOUT, E_UNKNOWN_ID, …) pass through unchanged");
export const ProtocolErrorSchema = obj({
  code: ErrorCode,
  message: z.string(),
  fix: z.string().optional(),
  retryable: z.boolean().default(false),
  details: z.record(z.string(), z.unknown()).optional(),
});
export type ProtocolErrorData = z.infer<typeof ProtocolErrorSchema>;

// ---------- assets ----------
export const AssetKind = openEnum(["image", "video", "audio", "font", "data", "style", "script", "other"]);
export const AssetRef = obj({
  path: z.string().min(1).describe("project-relative path as declared in mosio.json"),
  kind: AssetKind,
  declared_as: openEnum(["asset", "shared"]),
  url: z.string().optional().describe("where a client may fetch it (preview origin), when the runtime serves it"),
  sha256: z.string().regex(/^[0-9a-f]{64}$/).optional(),
  bytes: z.int().nonnegative().optional(),
});

// ---------- composition / project snapshot ----------
export const SceneSchema = obj({
  id: SceneId,
  src: z.string(),
  frames: PosInt,
  start_frame: Frame,
  /** optional label (feature `scene.meta`); absent when none is set */
  title: z.string().optional(),
  /** optional role token, e.g. intro, explain, recap, hook, cta (feature `scene.meta`); absent when none is set */
  role: z.string().optional(),
});
export const TransitionSchema = obj({
  from: SceneId,
  to: SceneId,
  kind: z.string().describe("crossfade | wipe-left | push-left in Core v0"),
  frames: PosInt,
  start_frame: Frame,
});
export const AudioTrackSchema = obj({ id: z.string(), src: z.string(), start_frame: Frame, gain_db: z.number() });

export const CompositionMeta = obj({
  width: PosInt,
  height: PosInt,
  rate: RationalSchema,
  total_frames: Frame,
  background: z.string(),
  seed: z.int().nonnegative(),
  libraries: z.array(z.string()),
});

export const ProjectSnapshot = obj({
  project_id: ProjectId,
  name: z.string(),
  description: z.string().default(""),
  format_version: z.int().nonnegative().describe("mosio.json \"mosio\" field"),
  revision_id: RevisionId.nullable().describe("HEAD revision; null when the project has no revision yet"),
  tree: z.string().nullable().optional().describe("content token of the working tree at snapshot time; send as base_tree on mutations"),
  dirty: z.boolean().nullable().describe("working tree differs from HEAD; null when the runtime cannot tell cheaply"),
  composition: CompositionMeta,
  scenes: z.array(SceneSchema),
  transitions: z.array(TransitionSchema),
  audio: z.array(AudioTrackSchema),
  assets: z.array(AssetRef),
  seq: z.int().nonnegative().describe("event sequence number this snapshot is consistent with (resync anchor)"),
  /** present when the project declares a `videos` block (feature `videos`); `scenes` and `composition` describe the video named by `video_id` */
  videos: z.array(VideoInfo).optional(),
  active_video: z.string().nullable().optional().describe("the video recorded by videos.set_active"),
  video_id: z.string().optional().describe("the video `scenes`, `composition` and `transitions`/`audio` describe: the requested one, else the active one (only with a `videos` block)"),
});
export type ProjectSnapshotData = z.infer<typeof ProjectSnapshot>;

// ---------- timeline (derived projection) ----------
export const ClipSource = z.preprocess(
  unknownKind(["scene", "transition", "audio", "element"]),
  z.discriminatedUnion("kind", [
    obj({ kind: z.literal("scene"), scene_id: SceneId, in_frame: Frame }),
    obj({ kind: z.literal("transition"), from: SceneId, to: SceneId, effect: z.string() }),
    obj({ kind: z.literal("audio"), track_id: z.string(), asset: z.string(), gain_db: z.number() }),
    obj({ kind: z.literal("element"), element_id: ElementId, scene_id: SceneId }),
    UnknownVariant,
  ]),
);
export const ClipSchema = obj({ id: z.string(), track_id: z.string(), range: FrameRangeSchema, label: z.string(), source: ClipSource });
export const TrackKind = openEnum(["scene", "transition", "audio", "caption", "footage", "element"]);
export const TrackSchema = obj({ id: z.string(), kind: TrackKind, label: z.string(), clips: z.array(ClipSchema) });
export const TimelineSchema = obj({
  revision_id: RevisionId.nullable(),
  rate: RationalSchema,
  total_frames: Frame,
  tracks: z.array(TrackSchema),
  derived: z.literal(true).describe("projection of the Core layout; never written back"),
});

// ---------- source mapping / selection / annotations ----------
export const SourceReference = obj({
  file: z.string().describe("project-relative path"),
  line: z.int().positive().optional(),
  column: z.int().positive().optional(),
  selector: z.string().optional(),
  element_id: ElementId.optional(),
  confidence: openEnum(["exact", "attribute", "heuristic"]).describe("exact = runtime source map; attribute = data-mosio-id lookup; heuristic = best guess"),
});

export const ViewportTransform = obj({
  composition_width: PosInt,
  composition_height: PosInt,
  stage_width: z.number().nonnegative(),
  stage_height: z.number().nonnegative(),
  scale: z.number().positive().describe("stage CSS px per composition px"),
  offset_x: z.number().describe("stage CSS px of composition x=0"),
  offset_y: z.number(),
  device_pixel_ratio: z.number().positive(),
  fit: z.enum(["fit", "fill", "actual", "custom"]),
});

export const AnnotationShape = z.discriminatedUnion("kind", [
  obj({ kind: z.literal("point"), at: Point }),
  obj({ kind: z.literal("rect"), rect: BoundingBox }),
  obj({ kind: z.literal("freehand"), points: z.array(Point).min(2).max(4096) }),
]);
export const AnnotationSchema = obj({
  id: z.string(),
  shape: AnnotationShape.describe("composition pixels; independent of zoom, pan and device pixel ratio"),
  frame: Frame.describe("global frame the annotation was drawn on"),
  revision_id: RevisionId.nullable(),
  note: z.string().max(4000).default(""),
  author: obj({ kind: z.enum(["user", "agent"]), name: z.string().optional() }),
  created_at: z.string().describe("ISO-8601"),
});

export const AgentContextSelection = z
  .strictObject({
    schema: z.literal("mosio.selection/1"),
    project_id: ProjectId,
    revision_id: RevisionId.nullable(),
    composition_id: z.string().describe("scene id the selection lives in, or \"timeline\" for whole-video ranges"),
    element_id: ElementId.nullable().describe("null when no reliable element mapping exists (canvas/WebGL/video or coordinate-only annotation)"),
    frame: Frame.describe("global frame"),
    scene_frame: Frame.nullable().describe("scene-local frame when composition_id is a scene"),
    time_range: FrameRangeSchema.nullable(),
    bounding_box: BoundingBox.nullable(),
    viewport_transform: ViewportTransform.nullable().describe("how the user saw it; not needed to interpret composition-space coordinates"),
    source_reference: SourceReference.nullable(),
    annotation: AnnotationSchema.nullable(),
    user_instruction: z.string().max(8000).default(""),
    preview: obj({
      provider: z.enum(["live-html", "media-proxy", "exact-frame", "final-export"]),
      exact: z.boolean().describe("true when the pixels shown were produced by the Core renderer"),
    }),
    mapping: z.enum(["element", "coordinates"]).describe("element = element_id is reliable; coordinates = only geometry is reliable"),
  })
  .refine((s) => s.mapping !== "element" || s.element_id !== null, "mapping 'element' requires element_id");
export type AgentContextSelectionData = z.infer<typeof AgentContextSelection>;

// ---------- revisions ----------
/** closed: what a client may REQUEST (revisions.set_status) */
export const RevisionStatus = z.enum(["working", "proposed", "approved", "historical"]);
/** open: what a runtime may REPORT */
export const RevisionStatusReported = openEnum(["working", "proposed", "approved", "historical"]);
export const RevisionInfo = obj({
  id: RevisionId,
  parent: RevisionId.nullable(),
  message: z.string(),
  created_unix: z.int().nonnegative(),
  status: RevisionStatusReported,
  status_source: openEnum(["core", "runtime", "client"]).describe("who decided the status; Core v0 has no approval state, so local status is runtime-derived"),
  author: obj({ kind: openEnum(["user", "agent", "system", "unknown"]), name: z.string().optional() }),
  head: z.boolean(),
  /** the user requests that led to this revision (`mosio commit --prompt`); absent on older revisions. Experimental. */
  prompt: z.array(z.string()).optional(),
  /** the model that made the change (`mosio commit --model`); absent on older revisions. Experimental. */
  model: z.string().optional(),
  /** the take the revision was made on; absent on older revisions */
  take: z.string().optional(),
  /** mutation results only: working-tree token right after the write, taken under the write lock */
  tree: z.string().nullable().optional(),
});
export type RevisionInfoData = z.infer<typeof RevisionInfo>;

export const ChangeKind = openEnum(["added", "removed", "bytes_changed", "element_changed", "code_or_style_changed", "value_changed", "text_changed"]);
export const ChangeSchema = z.looseObject({
  file: z.string(),
  kind: ChangeKind,
  id: ElementId.optional(),
  pointer: z.string().optional(),
  before: z.unknown().optional(),
  after: z.unknown().optional(),
  added_lines: z.unknown().optional(),
});
export const ChangeSet = obj({
  from: RevisionId,
  to: RevisionId,
  changes: z.array(ChangeSchema),
  affected_scenes: z.array(SceneId).describe("derived from changed files"),
  changed_ranges: z.array(FrameRangeSchema).describe("global frame ranges of affected scenes (layout of `to`)"),
  whole_project: z.boolean().describe("a shared/manifest change can affect every scene"),
});

// ---------- inspection / diagnostics ----------
export const Severity = openEnum(["error", "warning", "info"]);
export const Finding = obj({
  code: ErrorCode,
  severity: Severity,
  detail: z.string(),
  fix: z.string().optional(),
  scene_id: SceneId.optional(),
  element_id: ElementId.optional(),
  frame: Frame.optional().describe("scene-local frame (Core convention)"),
  evidence_image: z.string().optional(),
  source: z.string().optional(),
});
export type FindingData = z.infer<typeof Finding>;
export const ElementBox = obj({
  id: ElementId,
  rect: BoundingBox,
  visible: z.boolean(),
  text: z.string().optional(),
  text_overflow: z.boolean().optional(),
});
export const Still = obj({ scene_id: SceneId, frame: Frame, image: z.string(), boxes: z.array(ElementBox) });
export const InspectionReport = obj({
  ok: z.boolean(),
  errors: z.int().nonnegative(),
  warnings: z.int().nonnegative(),
  findings: z.array(Finding),
  stills: z.array(Still),
  contact_sheet: z.string().nullable(),
});

// ---------- preview ----------
export const PreviewProviderKind = z.enum(["live-html", "media-proxy", "exact-frame", "final-export"]);
export const PreviewFrameRequest = z.strictObject({
  revision_id: RevisionId.nullable().default(null).describe("null = working tree"),
  scene_id: SceneId,
  frame: Frame.describe("scene-local"),
  width: PosInt.optional().describe("requested downscale width; runtime may ignore"),
});
/**
 * A smaller transport copy of a still for the Studio (lossy, capped width). Its URL is content-addressed (the same bytes
 * always have the same URL), so the browser may cache it for good. `image_url` stays the lossless PNG.
 */
export const PreviewThumbnail = obj({
  url: z.string().describe("content-addressed: safe to cache as immutable"),
  mime: z.enum(["image/jpeg", "image/webp"]),
  width: PosInt,
  height: PosInt,
  bytes: z.int().nonnegative(),
});
export const PreviewFrame = obj({
  scene_id: SceneId,
  frame: Frame,
  revision_id: RevisionId.nullable(),
  image_url: z.string().describe("lossless PNG at the project's size (exports, comparisons)"),
  thumbnail: PreviewThumbnail.optional().describe("smaller JPEG for display; absent when the runtime cannot transcode"),
  width: PosInt,
  height: PosInt,
  boxes: z.array(ElementBox),
  exact: z.boolean().describe("rendered by the Core frame pipeline (deterministic), not a live approximation"),
  renderer_fingerprint: z.string().nullable(),
  elapsed_ms: z.number().nonnegative(),
});
/** One Storyboard shot list entry: a scene and the scene-local frames wanted from it. */
export const BoardShot = z.strictObject({ scene_id: SceneId, frames: z.array(Frame).min(1).max(8) });
export const LiveDocument = obj({
  scene_id: SceneId,
  url: z.string().describe("absolute URL on an isolated preview origin, or a data: srcdoc marker for mock runtimes"),
  origin: z.string(),
  srcdoc: z.string().optional().describe("self-contained document (mock runtime only)"),
  config: obj({ fps: PosInt, seed: z.int().nonnegative(), timeout_ms: PosInt }),
  revision_id: RevisionId.nullable(),
});
export const MediaSource = obj({
  role: openEnum(["proxy", "export"]),
  url: z.string(),
  mime: z.string(),
  rate: RationalSchema,
  total_frames: Frame,
  revision_id: RevisionId.nullable(),
  has_audio: z.boolean(),
});

// ---------- render ----------
export const RenderJobState = openEnum(["queued", "running", "succeeded", "failed", "cancelled"]);
export const RenderPlanUnit = obj({ id: z.string(), status: z.string(), frames: z.int().nonnegative(), reason: z.string() });
export const RenderPlan = obj({
  total_frames: Frame,
  frames_to_render: Frame,
  units: z.array(RenderPlanUnit),
  opaque_scenes: z.array(z.string()),
});
export const RenderJob = obj({
  job_id: z.string(),
  state: RenderJobState,
  preset: z.string(),
  progress: obj({ frames_done: Frame, frames_total: Frame })
    .nullable()
    .describe("null when the runtime cannot observe progress (Core CLI v0 prints one JSON document at the end)"),
  output: z.string().nullable(),
  revision_id: RevisionId.nullable(),
  error: ProtocolErrorSchema.nullable(),
  report: z.record(z.string(), z.unknown()).nullable(),
  /** render.start only: working-tree token right after the commit it made, taken under the write lock */
  tree: z.string().nullable().optional(),
});

// ---------- capabilities ----------
export const FEATURES = [
  "project.snapshot",
  "project.check",
  "timeline.get",
  "assets.list",
  "preview.live",
  /** `__mosio._seek(frame, { live: true })`: inline <video> follows playback without waiting for `seeked` (not frame-exact) */
  "preview.live_video_seek",
  /** the live preview origin serves a lighter proxy of declared video/audio at the original's URL (renders and stills keep the originals) */
  "preview.inline_media_proxy",
  "preview.frame",
  "preview.stills",
  "preview.board",
  "preview.media_proxy",
  "preview.final_export",
  "inspection.run",
  "revisions.log",
  "revisions.diff",
  "revisions.commit",
  "revisions.rollback",
  "revisions.status",
  "edit.text",
  "edit.style",
  "edit.asset",
  "edit.transform3d",
  "files.read",
  "files.write",
  "render.plan",
  "render.start",
  "render.cancel",
  "render.progress",
  "events.project_changed",
  "events.resume",
  "mutations.conflict_detection",
  // native media: reads
  "media.probe",
  "media.filmstrip",
  "media.waveform",
  "media.still",
  "media.cues",
  "media.clips",
  "media.edit",
  "media.import",
  "media.frame",
  /** `media.cutout` (+ `media.cutout_get`, `media.cutout_cancel`, `media.job` events): a long-running person cutout job */
  "media.cutout",
  /** `media.edit` ops scene-move / scene-retime (reorder and retime HTML scenes) and `scenes[]` in media.clips */
  "media.scene_edit",
  /** `title` and `role` on `scenes[]` and the `scene-meta` op of `media.edit` */
  "scene.meta",
  /** `project.snapshot` with `revision_id`: a read-only snapshot of an older revision (previews already take `revision_id`) */
  "project.snapshot_at",
  /** `videos.list|duplicate|set_active`, `video_id` on render.plan|start, `videos[]` in project.snapshot */
  "videos",
  // review notes (protocol/notes.ts)
  "notes.read",
  "notes.write",
  // named time points (protocol/times.ts)
  "times.read",
  "times.write",
] as const;
export const Feature = z.enum(FEATURES);
export type FeatureName = z.infer<typeof Feature>;

export const FeatureSupport = obj({
  supported: z.boolean(),
  /** finer grading where "supported" alone would overstate a guarantee (e.g. conflict detection) */
  level: openEnum(["none", "limited", "full"]).optional(),
  /** e.g. "emulated: base revision checked against HEAD before the CLI edit (not atomic)" */
  note: z.string().optional(),
  provisional: z.boolean().default(false).describe("works today but depends on an interface not yet committed in Core"),
});
export const RuntimeKind = openEnum(["mock", "local", "cloud", "desktop"]);
export const Capabilities = obj({
  protocol_version: z.int().positive(),
  runtime: obj({ kind: RuntimeKind, name: z.string(), version: z.string(), core_commit: z.string().nullable() }),
  /** open record: unknown feature names are ignored by older clients; a missing feature means unsupported */
  features: z.record(z.string(), FeatureSupport),
});
export type CapabilitiesData = z.infer<typeof Capabilities>;
