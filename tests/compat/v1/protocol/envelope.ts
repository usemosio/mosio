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

export const RequestEnvelope = z.strictObject({
  v: z.int().positive(),
  id: S.CorrelationId,
  method: z.string().min(1),
  params: z.unknown(),
  /** optimistic concurrency: the revision the client's view was based on */
  base_revision: S.RevisionId.nullable().optional(),
  /** soft deadline; the runtime cancels and answers E_TIMEOUT after it */
  timeout_ms: z.int().positive().optional(),
});
export const CancelEnvelope = z.strictObject({ v: z.int().positive(), cancel: S.CorrelationId });
export const ResponseEnvelope = z.union([
  z.strictObject({ v: z.int().positive(), id: S.CorrelationId, ok: z.literal(true), result: z.unknown() }),
  z.strictObject({ v: z.int().positive(), id: S.CorrelationId, ok: z.literal(false), error: S.ProtocolErrorSchema }),
]);

// ---------- events ----------
export const EngineEvent = z.discriminatedUnion("type", [
  z.strictObject({ type: z.literal("project.changed"), project_id: S.ProjectId, files: z.array(z.string()), revision_id: S.RevisionId.nullable() }),
  z.strictObject({ type: z.literal("revision.created"), project_id: S.ProjectId, revision: S.RevisionInfo }),
  z.strictObject({ type: z.literal("revision.head_moved"), project_id: S.ProjectId, revision_id: S.RevisionId }),
  z.strictObject({ type: z.literal("render.progress"), job: S.RenderJob }),
  z.strictObject({ type: z.literal("diagnostics"), project_id: S.ProjectId, findings: z.array(S.Finding) }),
  z.strictObject({ type: z.literal("session.resynced"), reason: z.string() }),
]);
export type EngineEventData = z.infer<typeof EngineEvent>;
export const EventEnvelope = z.strictObject({ v: z.int().positive(), seq: z.int().nonnegative(), event: EngineEvent });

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
const Ok = z.strictObject({ ok: z.literal(true) });

export const HelloParams = z.strictObject({
  protocol: z.strictObject({ min: z.int().positive(), max: z.int().positive() }),
  client: z.strictObject({ name: z.string(), version: z.string() }),
  resume: z.strictObject({ session_id: z.string(), last_seq: z.int().nonnegative() }).optional(),
});
export const HelloResult = z.strictObject({
  protocol: z.int().positive().describe("negotiated version = min(client.max, server.max) if >= both mins"),
  session_id: z.string(),
  resumed: z.boolean().describe("false = replay impossible; client must refetch snapshots"),
  last_seq: z.int().nonnegative(),
  capabilities: S.Capabilities,
});

export const METHODS = {
  "session.hello": def(HelloParams, HelloResult, { feature: null }),
  "capabilities.get": def(Empty, S.Capabilities, { feature: null }),
  "project.list": def(Empty, z.array(z.strictObject({ project_id: S.ProjectId, name: z.string() })), { feature: "project.snapshot" }),
  "project.snapshot": def(ProjectRef, S.ProjectSnapshot, { feature: "project.snapshot" }),
  "project.check": def(ProjectRef, z.strictObject({ ok: z.boolean(), findings: z.array(S.Finding) }), { feature: "project.check" }),
  "timeline.get": def(ProjectRef, S.TimelineSchema, { feature: "timeline.get" }),
  "assets.list": def(ProjectRef, z.array(S.AssetRef), { feature: "assets.list" }),
  "preview.live": def(ProjectRef.extend({ scene_id: S.SceneId, revision_id: S.RevisionId.nullable().default(null) }), S.LiveDocument, { feature: "preview.live" }),
  "preview.frame": def(ProjectRef.extend(S.PreviewFrameRequest.shape), S.PreviewFrame, { feature: "preview.frame", cancellable: true }),
  "preview.stills": def(
    ProjectRef.extend({ scene_id: S.SceneId, frames: z.array(S.Frame).min(1).max(64), revision_id: S.RevisionId.nullable().default(null) }),
    z.strictObject({ stills: z.array(S.PreviewFrame), contact_sheet_url: z.string().nullable() }),
    { feature: "preview.stills", cancellable: true },
  ),
  "preview.media": def(ProjectRef.extend({ role: z.enum(["proxy", "export"]), revision_id: S.RevisionId.nullable().default(null) }), S.MediaSource, {
    feature: { by: "role", map: { proxy: "preview.media_proxy", export: "preview.final_export" } },
  }),
  "inspection.run": def(ProjectRef.extend({ scene_id: S.SceneId.optional() }), S.InspectionReport, { feature: "inspection.run", cancellable: true }),
  "revisions.log": def(ProjectRef, z.array(S.RevisionInfo), { feature: "revisions.log" }),
  "revisions.diff": def(ProjectRef.extend({ from: S.RevisionId, to: S.RevisionId }), S.ChangeSet, { feature: "revisions.diff" }),
  "revisions.commit": def(ProjectRef.extend({ message: z.string().min(1) }), S.RevisionInfo, { feature: "revisions.commit", mutating: true }),
  "revisions.rollback": def(ProjectRef.extend({ revision_id: S.RevisionId }), S.RevisionInfo, { feature: "revisions.rollback", mutating: true }),
  "revisions.set_status": def(ProjectRef.extend({ revision_id: S.RevisionId, status: S.RevisionStatus }), S.RevisionInfo, { feature: "revisions.status", mutating: true }),
  "edit.text": def(ProjectRef.extend({ element_id: S.ElementId, text: z.string() }), z.strictObject({ files: z.array(z.string()), element_id: S.ElementId, affected_scenes: z.array(S.SceneId) }), { feature: "edit.text", mutating: true }),
  "edit.style": def(
    ProjectRef.extend({ element_id: S.ElementId, prop: z.string().regex(/^-?-?[a-z][a-z0-9-]*$/), value: z.string() }),
    z.strictObject({ files: z.array(z.string()), element_id: S.ElementId, affected_scenes: z.array(S.SceneId) }),
    { feature: "edit.style", mutating: true },
  ),
  "render.plan": def(ProjectRef.extend({ preset: z.string().default("default") }), S.RenderPlan, { feature: "render.plan", cancellable: true }),
  "render.start": def(ProjectRef.extend({ preset: z.string().default("default"), message: z.string().default("render") }), S.RenderJob, { feature: "render.start" }),
  "render.get": def(z.strictObject({ job_id: z.string() }), S.RenderJob, { feature: "render.start" }),
  "render.cancel": def(z.strictObject({ job_id: z.string() }), S.RenderJob, { feature: "render.cancel" }),
  "events.ack": def(z.strictObject({ seq: z.int().nonnegative() }), Ok, { feature: null }),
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
