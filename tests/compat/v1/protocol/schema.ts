/**
 * Protocol data contracts (schema-first in TypeScript with zod 4; JSON Schema is emitted to
 * schema/mosio-protocol.schema.json for the Rust Core and other languages — see PROTOCOL-SPEC.md §2 for why).
 *
 * Wire naming is snake_case to match the Core's JSON output (main.rs prints serde structs as-is).
 * Every frame is an integer in the project rate unless a field says otherwise.
 */
import { z } from "zod";

export const PROTOCOL_VERSION = 1 as const;
/** Oldest protocol version this package can still speak. */
export const PROTOCOL_MIN_VERSION = 1 as const;

// ---------- primitives ----------
export const Frame = z.int().nonnegative().max(Number.MAX_SAFE_INTEGER).describe("frame index in the project rate");
export const PosInt = z.int().positive().max(Number.MAX_SAFE_INTEGER);
export const RationalSchema = z.strictObject({ num: PosInt, den: PosInt }).describe("reduced rational, e.g. 30/1 or 30000/1001");
export const FrameRangeSchema = z
  .strictObject({ start: Frame, end: Frame })
  .refine((r) => r.end >= r.start, "end must be >= start")
  .describe("half-open [start, end)");
export const TimestampSchema = z.strictObject({ frame: Frame, rate: RationalSchema });

export const ProjectId = z.string().min(1).max(512).describe("opaque project identifier (local adapter: absolute project dir)");
/** Core revision ids are hex BLAKE3/SHA digests (revision.rs); mock ids are any non-empty token. */
export const RevisionId = z.string().min(1).max(128);
export const SceneId = z.string().regex(/^[A-Za-z0-9_-]+$/, "scene id must be [A-Za-z0-9_-]+ (project.rs E_SCENE_ID)");
/** `data-mosio-id="<scene>/<name>"` (PROJECT-FORMAT.md §Semantic IDs). Kept loose: imported projects may differ. */
export const ElementId = z.string().min(1).max(256);
export const CorrelationId = z.string().min(1).max(64);

export const Point = z.strictObject({ x: z.number().finite(), y: z.number().finite() });
export const BoundingBox = z
  .strictObject({ x: z.number().finite(), y: z.number().finite(), width: z.number().finite().nonnegative(), height: z.number().finite().nonnegative() })
  .describe("composition pixels, origin top-left of the composition");

// ---------- errors ----------
export const PROTOCOL_ERROR_CODES = [
  "E_PROTOCOL_VERSION",
  "E_BAD_REQUEST",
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
] as const;

export const ErrorCode = z.string().regex(/^[EW]_[A-Z0-9_]+$/).describe("stable code; Core codes (E_BARRIER_TIMEOUT, E_UNKNOWN_ID, …) pass through unchanged");
export const ProtocolErrorSchema = z.strictObject({
  code: ErrorCode,
  message: z.string(),
  fix: z.string().optional(),
  retryable: z.boolean().default(false),
  details: z.record(z.string(), z.unknown()).optional(),
});
export type ProtocolErrorData = z.infer<typeof ProtocolErrorSchema>;

// ---------- assets ----------
export const AssetKind = z.enum(["image", "video", "audio", "font", "data", "style", "script", "other"]);
export const AssetRef = z.strictObject({
  path: z.string().min(1).describe("project-relative path as declared in mosio.json"),
  kind: AssetKind,
  declared_as: z.enum(["asset", "shared"]),
  url: z.string().optional().describe("where a client may fetch it (preview origin), when the runtime serves it"),
  sha256: z.string().regex(/^[0-9a-f]{64}$/).optional(),
  bytes: z.int().nonnegative().optional(),
});

// ---------- composition / project snapshot ----------
export const SceneSchema = z.strictObject({ id: SceneId, src: z.string(), frames: PosInt, start_frame: Frame });
export const TransitionSchema = z.strictObject({
  from: SceneId,
  to: SceneId,
  kind: z.string().describe("crossfade | wipe-left | push-left in Core v0"),
  frames: PosInt,
  start_frame: Frame,
});
export const AudioTrackSchema = z.strictObject({ id: z.string(), src: z.string(), start_frame: Frame, gain_db: z.number() });

export const CompositionMeta = z.strictObject({
  width: PosInt,
  height: PosInt,
  rate: RationalSchema,
  total_frames: Frame,
  background: z.string(),
  seed: z.int().nonnegative(),
  libraries: z.array(z.string()),
});

export const ProjectSnapshot = z.strictObject({
  project_id: ProjectId,
  name: z.string(),
  description: z.string().default(""),
  format_version: z.int().nonnegative().describe("mosio.json \"mosio\" field"),
  revision_id: RevisionId.nullable().describe("HEAD revision; null when the project has no revision yet"),
  dirty: z.boolean().nullable().describe("working tree differs from HEAD; null when the runtime cannot tell cheaply"),
  composition: CompositionMeta,
  scenes: z.array(SceneSchema),
  transitions: z.array(TransitionSchema),
  audio: z.array(AudioTrackSchema),
  assets: z.array(AssetRef),
  seq: z.int().nonnegative().describe("event sequence number this snapshot is consistent with (resync anchor)"),
});
export type ProjectSnapshotData = z.infer<typeof ProjectSnapshot>;

// ---------- timeline (derived projection) ----------
export const ClipSource = z.discriminatedUnion("kind", [
  z.strictObject({ kind: z.literal("scene"), scene_id: SceneId, in_frame: Frame }),
  z.strictObject({ kind: z.literal("transition"), from: SceneId, to: SceneId, effect: z.string() }),
  z.strictObject({ kind: z.literal("audio"), track_id: z.string(), asset: z.string(), gain_db: z.number() }),
  z.strictObject({ kind: z.literal("element"), element_id: ElementId, scene_id: SceneId }),
]);
export const ClipSchema = z.strictObject({ id: z.string(), track_id: z.string(), range: FrameRangeSchema, label: z.string(), source: ClipSource });
export const TrackKind = z.enum(["scene", "transition", "audio", "caption", "footage", "element"]);
export const TrackSchema = z.strictObject({ id: z.string(), kind: TrackKind, label: z.string(), clips: z.array(ClipSchema) });
export const TimelineSchema = z.strictObject({
  revision_id: RevisionId.nullable(),
  rate: RationalSchema,
  total_frames: Frame,
  tracks: z.array(TrackSchema),
  derived: z.literal(true).describe("projection of the Core layout; never written back"),
});

// ---------- source mapping / selection / annotations ----------
export const SourceReference = z.strictObject({
  file: z.string().describe("project-relative path"),
  line: z.int().positive().optional(),
  column: z.int().positive().optional(),
  selector: z.string().optional(),
  element_id: ElementId.optional(),
  confidence: z.enum(["exact", "attribute", "heuristic"]).describe("exact = runtime source map; attribute = data-mosio-id lookup; heuristic = best guess"),
});

export const ViewportTransform = z.strictObject({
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
  z.strictObject({ kind: z.literal("point"), at: Point }),
  z.strictObject({ kind: z.literal("rect"), rect: BoundingBox }),
  z.strictObject({ kind: z.literal("freehand"), points: z.array(Point).min(2).max(4096) }),
]);
export const AnnotationSchema = z.strictObject({
  id: z.string(),
  shape: AnnotationShape.describe("composition pixels; independent of zoom, pan and device pixel ratio"),
  frame: Frame.describe("global frame the annotation was drawn on"),
  revision_id: RevisionId.nullable(),
  note: z.string().max(4000).default(""),
  author: z.strictObject({ kind: z.enum(["user", "agent"]), name: z.string().optional() }),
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
    preview: z.strictObject({
      provider: z.enum(["live-html", "media-proxy", "exact-frame", "final-export"]),
      exact: z.boolean().describe("true when the pixels shown were produced by the Core renderer"),
    }),
    mapping: z.enum(["element", "coordinates"]).describe("element = element_id is reliable; coordinates = only geometry is reliable"),
  })
  .refine((s) => s.mapping !== "element" || s.element_id !== null, "mapping 'element' requires element_id");
export type AgentContextSelectionData = z.infer<typeof AgentContextSelection>;

// ---------- revisions ----------
export const RevisionStatus = z.enum(["working", "proposed", "approved", "historical"]);
export const RevisionInfo = z.strictObject({
  id: RevisionId,
  parent: RevisionId.nullable(),
  message: z.string(),
  created_unix: z.int().nonnegative(),
  status: RevisionStatus,
  status_source: z.enum(["core", "runtime", "client"]).describe("who decided the status; Core v0 has no approval state, so local status is runtime-derived"),
  author: z.strictObject({ kind: z.enum(["user", "agent", "system", "unknown"]), name: z.string().optional() }),
  head: z.boolean(),
});
export type RevisionInfoData = z.infer<typeof RevisionInfo>;

export const ChangeKind = z.enum(["added", "removed", "bytes_changed", "element_changed", "code_or_style_changed", "value_changed", "text_changed"]);
export const ChangeSchema = z.looseObject({
  file: z.string(),
  kind: ChangeKind,
  id: ElementId.optional(),
  pointer: z.string().optional(),
  before: z.unknown().optional(),
  after: z.unknown().optional(),
  added_lines: z.unknown().optional(),
});
export const ChangeSet = z.strictObject({
  from: RevisionId,
  to: RevisionId,
  changes: z.array(ChangeSchema),
  affected_scenes: z.array(SceneId).describe("derived from changed files"),
  changed_ranges: z.array(FrameRangeSchema).describe("global frame ranges of affected scenes (layout of `to`)"),
  whole_project: z.boolean().describe("a shared/manifest change can affect every scene"),
});

// ---------- inspection / diagnostics ----------
export const Severity = z.enum(["error", "warning", "info"]);
export const Finding = z.strictObject({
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
export const ElementBox = z.strictObject({
  id: ElementId,
  rect: BoundingBox,
  visible: z.boolean(),
  text: z.string().optional(),
  text_overflow: z.boolean().optional(),
});
export const Still = z.strictObject({ scene_id: SceneId, frame: Frame, image: z.string(), boxes: z.array(ElementBox) });
export const InspectionReport = z.strictObject({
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
export const PreviewFrame = z.strictObject({
  scene_id: SceneId,
  frame: Frame,
  revision_id: RevisionId.nullable(),
  image_url: z.string(),
  width: PosInt,
  height: PosInt,
  boxes: z.array(ElementBox),
  exact: z.boolean().describe("rendered by the Core frame pipeline (deterministic), not a live approximation"),
  renderer_fingerprint: z.string().nullable(),
  elapsed_ms: z.number().nonnegative(),
});
export const LiveDocument = z.strictObject({
  scene_id: SceneId,
  url: z.string().describe("absolute URL on an isolated preview origin, or a data: srcdoc marker for mock runtimes"),
  origin: z.string(),
  srcdoc: z.string().optional().describe("self-contained document (mock runtime only)"),
  config: z.strictObject({ fps: PosInt, seed: z.int().nonnegative(), timeout_ms: PosInt }),
  revision_id: RevisionId.nullable(),
});
export const MediaSource = z.strictObject({
  role: z.enum(["proxy", "export"]),
  url: z.string(),
  mime: z.string(),
  rate: RationalSchema,
  total_frames: Frame,
  revision_id: RevisionId.nullable(),
  has_audio: z.boolean(),
});

// ---------- render ----------
export const RenderJobState = z.enum(["queued", "running", "succeeded", "failed", "cancelled"]);
export const RenderPlanUnit = z.strictObject({ id: z.string(), status: z.string(), frames: z.int().nonnegative(), reason: z.string() });
export const RenderPlan = z.strictObject({
  total_frames: Frame,
  frames_to_render: Frame,
  units: z.array(RenderPlanUnit),
  opaque_scenes: z.array(z.string()),
});
export const RenderJob = z.strictObject({
  job_id: z.string(),
  state: RenderJobState,
  preset: z.string(),
  progress: z
    .strictObject({ frames_done: Frame, frames_total: Frame })
    .nullable()
    .describe("null when the runtime cannot observe progress (Core CLI v0 prints one JSON document at the end)"),
  output: z.string().nullable(),
  revision_id: RevisionId.nullable(),
  error: ProtocolErrorSchema.nullable(),
  report: z.record(z.string(), z.unknown()).nullable(),
});

// ---------- capabilities ----------
export const FEATURES = [
  "project.snapshot",
  "project.check",
  "timeline.get",
  "assets.list",
  "preview.live",
  "preview.frame",
  "preview.stills",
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
  "render.plan",
  "render.start",
  "render.cancel",
  "render.progress",
  "events.project_changed",
  "events.resume",
  "mutations.conflict_detection",
] as const;
export const Feature = z.enum(FEATURES);
export type FeatureName = z.infer<typeof Feature>;

export const FeatureSupport = z.strictObject({
  supported: z.boolean(),
  /** e.g. "emulated: base revision checked against HEAD before the CLI edit (not atomic)" */
  note: z.string().optional(),
  provisional: z.boolean().default(false).describe("works today but depends on an interface not yet committed in Core"),
});
export const RuntimeKind = z.enum(["mock", "local", "cloud", "desktop"]);
export const Capabilities = z.strictObject({
  protocol_version: z.int().positive(),
  runtime: z.strictObject({ kind: RuntimeKind, name: z.string(), version: z.string(), core_commit: z.string().nullable() }),
  features: z.record(Feature, FeatureSupport),
});
export type CapabilitiesData = z.infer<typeof Capabilities>;
