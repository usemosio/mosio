/**
 * Wire envelopes and the method registry.
 *
 * Shape: JSON messages over any ordered, reliable channel (WebSocket, MessagePort, desktop IPC, HTTP POST for
 * single calls). Requests carry a correlation id; responses echo it; events carry a monotonically increasing
 * `seq` per session so a reconnecting client can resume (session.resume) or is told to resync (E_RESYNC_REQUIRED).
 * Mutations carry `base_revision`; a runtime that cannot honour it must reject with E_REVISION_CONFLICT or
 * report mutations.conflict_detection unsupported. See PROTOCOL-SPEC.md.
 */
import { z } from "zod";
import * as S from "./schema.ts";
import * as M from "./media.ts";
import * as N from "./notes.ts";
import * as V from "./videos.ts";
import * as T from "./times.ts";
import { EditablePath, FILE_MAX_BYTES, FileEntry } from "./files.ts";

export const RequestEnvelope = z.strictObject({
  v: z.int().positive(),
  id: S.CorrelationId,
  method: z.string().min(1),
  params: z.unknown(),
  /** optimistic concurrency: the revision the client's view was based on */
  base_revision: S.RevisionId.nullable().optional(),
  /** soft deadline; the runtime cancels and answers E_TIMEOUT after it */
  timeout_ms: z.int().positive().optional(),
  /**
   * mutations only: a retry with the same key returns the first outcome instead of applying twice.
   * Scoped to the session; the server keeps recent results for at least 10 minutes.
   */
  idempotency_key: z.string().min(8).max(128).optional(),
  /** working-tree token the client's view was based on (content hash; see ProjectSnapshot.tree) */
  base_tree: z.string().min(8).max(128).nullable().optional(),
});
export const CancelEnvelope = z.strictObject({ v: z.int().positive(), cancel: S.CorrelationId });
// responses are tolerant: extra envelope fields from newer servers are ignored
export const ResponseEnvelope = z.union([
  z.object({ v: z.int().positive(), id: S.CorrelationId, ok: z.literal(true), result: z.unknown() }),
  z.object({ v: z.int().positive(), id: S.CorrelationId, ok: z.literal(false), error: S.ProtocolErrorSchema }),
]);

// ---------- events ----------
// known event payloads are tolerant too: a newer server adding e.g. `tree` to project.changed must not
// make the client drop the event
export const EngineEvent = z.discriminatedUnion("type", [
  z.object({ type: z.literal("project.changed"), project_id: S.ProjectId, files: z.array(z.string()), revision_id: S.RevisionId.nullable(), tree: z.string().nullable().optional() }),
  z.object({ type: z.literal("revision.created"), project_id: S.ProjectId, revision: S.RevisionInfo }),
  z.object({ type: z.literal("revision.head_moved"), project_id: S.ProjectId, revision_id: S.RevisionId }),
  /** the background capture of a note (`notes.add` returned `capture: "pending"`) was attached or failed; `note` is the note after it */
  z.object({ type: z.literal("notes.capture"), project_id: S.ProjectId, note_id: z.string(), capture: z.enum(["attached", "failed"]), note: N.NoteSchema }),
  z.object({ type: z.literal("render.progress"), job: S.RenderJob }),
  z.object({ type: z.literal("media.job"), job: M.MediaJobSchema }),
  /** one still of a `preview.board` request, sent the moment its scene finishes; `done` of `total` stills so far */
  z.object({ type: z.literal("preview.still"), project_id: S.ProjectId, request_id: z.string().nullable(), still: S.PreviewFrame, done: z.int().nonnegative(), total: z.int().positive() }),
  z.object({ type: z.literal("diagnostics"), project_id: S.ProjectId, findings: z.array(S.Finding) }),
  z.object({ type: z.literal("session.resynced"), reason: z.string() }),
  /**
   * What an agent (an MCP client) is doing on the project, sent by a host that sees its tool calls: `editing` when a call
   * starts changing `files` (and `element`, when the edit names one), `saved` when the change is stored (`revision_id`),
   * `check_failed` when a check refused it (`error`), `rendering` when it started a render (`job_id`), `idle` when it stopped.
   * Purely informative: the change itself still arrives as `project.changed`.
   */
  z.object({
    type: z.literal("agent.activity"),
    project_id: S.ProjectId,
    state: z.enum(["editing", "saved", "check_failed", "rendering", "idle"]),
    agent: z.object({ name: z.string().max(200) }),
    tool: z.string().max(100).nullable().optional(),
    files: z.array(z.string().max(500)).max(50).optional(),
    element: z.string().max(200).nullable().optional(),
    summary: z.string().max(500).nullable().optional(),
    revision_id: S.RevisionId.nullable().optional(),
    error: z.object({ code: z.string().max(200), message: z.string().max(500).nullable().optional() }).nullable().optional(),
    job_id: z.string().max(100).nullable().optional(),
    /** unix milliseconds on the host */
    at: z.number().optional(),
  }),
]);
export type EngineEventData = z.infer<typeof EngineEvent>;
/** Envelope of a KNOWN event (servers emit only these); tolerant like every received shape. */
export const EventEnvelope = z.object({ v: z.int().positive(), seq: z.int().nonnegative(), event: EngineEvent });
/**
 * Stage 1 of client-side event parsing: any event with a type. Clients advance their sequence with this, then parse the
 * event with EngineEvent; unknown types are skipped (forward compatibility), known-but-invalid ones are reported.
 */
export const EventFrame = z.object({ v: z.int().positive(), seq: z.int().nonnegative(), event: z.object({ type: z.string() }).loose() });

// ---------- method registry ----------
type FeatureRule = S.FeatureName | null | { by: string; map: Record<string, S.FeatureName> };
const def = <P extends z.ZodType, R extends z.ZodType>(params: P, result: R, opts: { mutating?: boolean; feature: FeatureRule; cancellable?: boolean }) => ({
  params,
  result,
  mutating: opts.mutating ?? false,
  feature: opts.feature,
  cancellable: opts.cancellable ?? false,
});

const ProjectRef = z.strictObject({ project_id: S.ProjectId });
const Empty = z.strictObject({});

/**
 * The ONE tolerant request: every protocol version must be able to read any version's hello in order to
 * negotiate, so unknown fields from newer clients are ignored here instead of failing with E_BAD_REQUEST.
 */
export const HelloParams = z.object({
  protocol: z.object({ min: z.int().positive(), max: z.int().positive() }),
  client: z.object({ name: z.string(), version: z.string() }),
  resume: z.object({ session_id: z.string(), last_seq: z.int().nonnegative() }).optional(),
});
export const HelloResult = z.object({
  protocol: z.int().positive().describe("negotiated version = min(client.max, server.max) if >= both mins"),
  session_id: z.string(),
  resumed: z.boolean().describe("false = replay impossible; client must refetch snapshots"),
  last_seq: z.int().nonnegative(),
  capabilities: S.Capabilities,
});

/** result of edit.*: `tree` is the working-tree token right after this write, taken under the write lock */
export const TextRun = z.object({
  kind: z.enum(["text", "child"]),
  text: z.string(),
  /** child runs only: the inline child's tag, data-mosio-id and class */
  tag: z.string().optional(),
  id: z.string().nullable().optional(),
  class: z.string().nullable().optional(),
});
export const TextRuns = z.object({
  element_id: S.ElementId,
  has_children: z.boolean(),
  /** false when the child structure is not editable in place (block children, nested elements); `reason` says why */
  editable: z.boolean(),
  runs: z.array(TextRun),
  text: z.string().nullable(),
  reason: z.string().optional(),
});
export const EditResult = z.object({ files: z.array(z.string()), element_id: S.ElementId, affected_scenes: z.array(S.SceneId), tree: z.string().nullable().optional() });

export const METHODS = {
  "session.hello": def(HelloParams, HelloResult, { feature: null }),
  "capabilities.get": def(Empty, S.Capabilities, { feature: null }),
  "project.list": def(Empty, z.array(z.object({ project_id: S.ProjectId, name: z.string() })), { feature: "project.snapshot" }),
  "project.snapshot": def(ProjectRef.extend({ video_id: V.VideoId.optional(), revision_id: S.RevisionId.nullable().optional().describe("read-only snapshot of this revision (feature project.snapshot_at); omitted or null = the working tree") }), S.ProjectSnapshot, { feature: "project.snapshot" }),
  "project.check": def(ProjectRef, z.object({ ok: z.boolean(), findings: z.array(S.Finding) }), { feature: "project.check" }),
  "timeline.get": def(ProjectRef.extend({ video_id: V.VideoId.optional() }), S.TimelineSchema, { feature: "timeline.get" }),
  "assets.list": def(ProjectRef, z.array(S.AssetRef), { feature: "assets.list" }),
  "preview.live": def(ProjectRef.extend({ scene_id: S.SceneId, revision_id: S.RevisionId.nullable().default(null), video_id: V.VideoId.optional() }), S.LiveDocument, { feature: "preview.live" }),
  "preview.frame": def(ProjectRef.extend(S.PreviewFrameRequest.shape), S.PreviewFrame, { feature: "preview.frame", cancellable: true }),
  "preview.stills": def(
    ProjectRef.extend({ scene_id: S.SceneId, frames: z.array(S.Frame).min(1).max(64), revision_id: S.RevisionId.nullable().default(null) }),
    z.object({ stills: z.array(S.PreviewFrame), contact_sheet_url: z.string().nullable() }),
    { feature: "preview.stills", cancellable: true },
  ),
  // a Storyboard in one call: one or more frames for each of several scenes, rendered in one Core run (scenes in parallel).
  // `request_id` (any string the caller chooses) is echoed in the `preview.still` events that stream each still as its scene finishes.
  "preview.board": def(
    ProjectRef.extend({ shots: z.array(S.BoardShot).min(1).max(32), revision_id: S.RevisionId.nullable().default(null), request_id: z.string().min(1).max(64).optional() }),
    z.object({ stills: z.array(S.PreviewFrame) }),
    { feature: "preview.board", cancellable: true },
  ),
  // `path` (proxy only): a declared footage asset gets its own editing proxy
  "preview.media": def(ProjectRef.extend({ role: z.enum(["proxy", "export"]), revision_id: S.RevisionId.nullable().default(null), path: M.MediaPath.optional(), video_id: V.VideoId.optional() }), S.MediaSource, {
    feature: { by: "role", map: { proxy: "preview.media_proxy", export: "preview.final_export" } },
  }),
  "inspection.run": def(ProjectRef.extend({ scene_id: S.SceneId.optional() }), S.InspectionReport, { feature: "inspection.run", cancellable: true }),
  "revisions.log": def(ProjectRef.extend({ take: z.string().min(1).max(200).optional() }), z.array(S.RevisionInfo), { feature: "revisions.log" }),
  "revisions.diff": def(ProjectRef.extend({ from: S.RevisionId, to: S.RevisionId }), S.ChangeSet, { feature: "revisions.diff" }),
  "revisions.commit": def(ProjectRef.extend({ message: z.string().min(1) }), S.RevisionInfo, { feature: "revisions.commit", mutating: true }),
  "revisions.rollback": def(ProjectRef.extend({ revision_id: S.RevisionId }), S.RevisionInfo, { feature: "revisions.rollback", mutating: true }),
  "revisions.set_status": def(ProjectRef.extend({ revision_id: S.RevisionId, status: S.RevisionStatus }), S.RevisionInfo, { feature: "revisions.status", mutating: true }),
  // an element with inline children keeps them: send `runs` (one string per run, see edit.text_runs) or a plain `text`
  // that maps onto the runs unambiguously. Exactly one of `text` and `runs` is required (E_EDIT_TEXT otherwise).
  "edit.text": def(
    z.xor([
      ProjectRef.extend({ element_id: S.ElementId, text: z.string(), runs: z.never().optional() }),
      ProjectRef.extend({ element_id: S.ElementId, runs: z.array(z.string()).min(1).max(256), text: z.never().optional() }),
    ]),
    EditResult,
    { feature: "edit.text", mutating: true },
  ),
  // read-only preflight for edit.text: the element's text runs and whether it can be edited in place
  "edit.text_runs": def(ProjectRef.extend({ element_id: S.ElementId }), TextRuns, { feature: "edit.text" }),
  "edit.style": def(
    ProjectRef.extend({ element_id: S.ElementId, prop: z.string().regex(/^-?-?[a-z][a-z0-9-]*$/), value: z.string() }),
    EditResult,
    { feature: "edit.style", mutating: true },
  ),
  // provisional (may change before Core freeze): pin a local transform property of a mosio-three object; the Core
  // writes the scene's data-mosio3d-overrides block. value null removes the pin.
  "edit.transform3d": def(
    ProjectRef.extend({
      scene_id: S.SceneId,
      object_id: z.string().regex(/^[A-Za-z0-9][A-Za-z0-9._:/-]{0,127}$/),
      prop: z.enum(["position", "rotation", "scale"]),
      value: z.tuple([z.number().finite(), z.number().finite(), z.number().finite()]).nullable(),
    }),
    EditResult,
    { feature: "edit.transform3d", mutating: true },
  ),
  // Studio code editor. `files.write` is one transaction under the project write lock: verify the base (revision and
  // tree), write the file (confined to the project, editable types only), commit it as a revision. A failed commit
  // restores the file. `tree` is the working-tree token right after the write.
  "files.list": def(ProjectRef, z.object({ files: z.array(FileEntry), tree: z.string() }), { feature: "files.read" }),
  "files.read": def(ProjectRef.extend({ path: EditablePath }), z.object({ path: z.string(), content: z.string(), size: z.int().nonnegative(), tree: z.string() }), { feature: "files.read" }),
  "files.write": def(
    ProjectRef.extend({ path: EditablePath, content: z.string().max(FILE_MAX_BYTES), message: z.string().min(1).max(200).optional() }),
    z.object({ path: z.string(), changed: z.boolean(), revision: S.RevisionInfo, tree: z.string() }),
    { feature: "files.write", mutating: true },
  ),
  "render.plan": def(ProjectRef.extend({ preset: z.string().default("default"), video_id: V.VideoId.optional() }), S.RenderPlan, { feature: "render.plan", cancellable: true }),
  // render.start commits a revision in the Core before exporting (main.rs Render), so it is a mutation
  "render.start": def(ProjectRef.extend({ preset: z.string().default("default"), message: z.string().default("render"), video_id: V.VideoId.optional() }), S.RenderJob, { feature: "render.start", mutating: true }),
  "render.get": def(z.strictObject({ job_id: z.string() }), S.RenderJob, { feature: "render.start" }),
  "render.cancel": def(z.strictObject({ job_id: z.string() }), S.RenderJob, { feature: "render.cancel" }),
  // ---- native media, read-only (results preserve the Core's fields, see media.ts) ----
  "media.capabilities": def(M.MediaParams.capabilities, M.MediaCapabilitiesSchema, { feature: "media.probe" }),
  "media.manifest": def(M.MediaParams.manifest, M.MediaManifestSchema, { feature: "media.probe" }),
  "media.assets": def(M.MediaParams.assets, z.array(M.MediaAssetEntry), { feature: "media.probe" }),
  "media.probe": def(M.MediaParams.probe, M.MediaInfoSchema, { feature: "media.probe", cancellable: true }),
  "media.filmstrip": def(M.MediaParams.filmstrip, M.FilmstripSchema, { feature: "media.filmstrip", cancellable: true }),
  "media.waveform": def(M.MediaParams.waveform, M.PeaksSchema, { feature: "media.waveform", cancellable: true }),
  "media.still": def(M.MediaParams.still, M.MediaStillSchema, { feature: "media.still", cancellable: true }),
  "media.cues": def(M.MediaParams.cues, z.array(M.CueSchema), { feature: "media.cues" }),
  "media.clips": def(M.MediaParams.clips, M.MediaClipsSchema, { feature: "media.clips" }),
  // ---- native media, mutations: they go through the runtime's write lock and return the post-write tree ----
  "media.edit": def(M.MediaParamsB.edit, M.MediaEditResultSchema, { feature: "media.edit", mutating: true }),
  "media.import": def(M.MediaParamsB.import, M.MediaEditResultSchema, { feature: "media.import", mutating: true }),
  "media.frame": def(M.MediaParamsB.frame, M.CompositedFrameSchema, { feature: "media.frame", cancellable: true }),
  "media.cutout": def(M.MediaParamsB.cutout, M.MediaJobSchema, { feature: "media.cutout", mutating: true }),
  "media.cutout_get": def(M.MediaParamsB.job, M.MediaJobSchema, { feature: "media.cutout" }),
  "media.cutout_cancel": def(M.MediaParamsB.job, M.MediaJobSchema, { feature: "media.cutout" }),
  "media.plan": def(M.MediaParamsB.plan, M.MediaPlanSchema, { feature: "render.plan", cancellable: true }),
  // ---- review notes (mosio.notes/1): reads, then writes. Each write records a revision and returns the post-write tree ----
  "notes.list": def(N.NoteParams.list, N.NoteListResult, { feature: "notes.read" }),
  "notes.get": def(N.NoteParams.get, N.NoteGetResult, { feature: "notes.read" }),
  "notes.add": def(N.NoteParams.add, N.NoteWriteResult, { feature: "notes.write", mutating: true, cancellable: true }),
  "notes.reply": def(N.NoteParams.reply, N.NoteWriteResult, { feature: "notes.write", mutating: true }),
  "notes.resolve": def(N.NoteParams.resolve, N.NoteWriteResult, { feature: "notes.write", mutating: true }),
  "notes.reopen": def(N.NoteParams.reopen, N.NoteWriteResult, { feature: "notes.write", mutating: true }),
  "notes.delete": def(N.NoteParams.delete, N.NoteWriteResult, { feature: "notes.write", mutating: true }),
  "notes.restore": def(N.NoteParams.restore, N.NoteWriteResult, { feature: "notes.write", mutating: true }),
  // ---- several videos per project (videos.ts). duplicate takes a base like media.edit scene ops; set_active is not content ----
  "videos.list": def(V.VideosParams.list, V.VideosListResult, { feature: "videos" }),
  "videos.duplicate": def(V.VideosParams.duplicate, V.VideosDuplicateResult, { feature: "videos", mutating: true }),
  "videos.set_active": def(V.VideosParams.set_active, V.VideosSetActiveResult, { feature: "videos" }),
  // ---- named time points (times.ts): what each scene declares, and hand-tuned overrides in timing.json ----
  "times.list": def(T.TimesParams.list, T.TimesListResult, { feature: "times.read", cancellable: true }),
  "times.set": def(T.TimesParams.set, T.TimesSetResult, { feature: "times.write", mutating: true }),

} as const;

export type MethodName = keyof typeof METHODS;

/** capability gating a call; some methods depend on a parameter (e.g. preview.media role) */
export function featureOf(method: MethodName, params: unknown): S.FeatureName | null {
  const f = METHODS[method].feature as FeatureRule;
  if (f === null || typeof f === "string") return f;
  const v = (params as Record<string, unknown> | null)?.[f.by];
  return typeof v === "string" && f.map[v] ? f.map[v]! : null;
}
export type MethodParams<M extends MethodName> = z.input<(typeof METHODS)[M]["params"]>;
export type MethodResult<M extends MethodName> = z.output<(typeof METHODS)[M]["result"]>;

/** Negotiate a protocol version; null = incompatible. */
export function negotiate(client: { min: number; max: number }, server: { min: number; max: number }): number | null {
  const v = Math.min(client.max, server.max);
  return v >= client.min && v >= server.min ? v : null;
}
