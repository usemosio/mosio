/**
 * Mosio Agent Host wire types. Mirrors the Rust host (crates/mosio-agent): events are `mosio.agent.event/1`
 * records with a per-session gapless `seq` (ordering, replay) and a unique `id` (deduplication).
 * Everything coming from the host is still validated before use (`parseEvent`): agent output is untrusted.
 */

export const EVENT_SCHEMA = "mosio.agent.event/1";

export type SessionState =
  | "idle"
  | "starting"
  | "ready"
  | "running"
  | "awaiting_permission"
  | "cancelling"
  | "interrupted"
  | "failed"
  | "closed";

export interface SessionMeta {
  id: string;
  project: string;
  provider: string;
  title: string;
  created_ms: number;
  updated_ms: number;
  state: SessionState;
  provider_session_id: string | null;
  base_revision: string | null;
  forked_from: { session_id: string; at_seq: number } | null;
  last_seq: number;
}

export type EventKind =
  | "session.created"
  | "session.state"
  | "session.attached"
  | "session.info"
  | "session.rebased"
  | "provider.ready"
  | "provider.exited"
  | "provider.update"
  | "context.updated"
  | "turn.started"
  | "turn.ended"
  | "message.chunk"
  | "tool.call"
  | "tool.update"
  | "plan"
  | "usage"
  | "permission.requested"
  | "permission.resolved"
  | "mosio.tool.started"
  | "mosio.tool.finished"
  | "proposal.created"
  | "proposal.updated"
  | "artifact.created"
  | "artifact.updated"
  | "workspace.changed"
  | "notice"
  | "error";

export interface AgentEvent<D = Record<string, unknown>> {
  schema: typeof EVENT_SCHEMA;
  seq: number;
  id: string;
  session_id: string;
  ts_ms: number;
  turn_id?: string;
  kind: EventKind | (string & {});
  data: D;
}

export interface AgentError {
  code: string;
  message: string;
  retryable: boolean;
  fix?: string;
  details?: unknown;
}

export type PermissionOptionKind = "allow_once" | "allow_always" | "reject_once" | "reject_always";
export interface PermissionOption {
  optionId: string;
  name: string;
  kind: PermissionOptionKind;
}

export type PermissionClass = "read" | "write_workspace" | "write_project" | "render" | "network" | "execute" | "other";

export interface ContextChip {
  kind: string;
  label: string;
}

export type ToolKind = "read" | "edit" | "delete" | "move" | "search" | "execute" | "think" | "fetch" | "switch_mode" | "other";
export type ToolStatus = "pending" | "in_progress" | "completed" | "failed";

export interface PlanEntry {
  content: string;
  priority: "high" | "medium" | "low";
  status: "pending" | "in_progress" | "completed";
}

export interface FileChange {
  path: string;
  kind: "added" | "modified" | "deleted";
  base_digest: string | null;
  new_digest: string | null;
  /** Changed beyond element text (markup, style, script, data). */
  code_changed?: boolean;
  /** Risky constructs on added lines: script, link, import, url, remote URL, event handler, … */
  flags?: string[];
  /** Up to 60 removed ("- ") and added ("+ ") lines. */
  residual?: string[];
}

/** `applying`: writes in progress (or the host stopped during them); `apply_failed`: see `failure`, never re-approved. */
export type ProposalStatus = "pending" | "applied" | "rejected" | "conflict" | "reverted" | "applying" | "apply_failed";

export interface SemanticChange {
  file: string;
  kind: string;
  id?: string;
  pointer?: string;
  before?: unknown;
  after?: unknown;
}

export interface Proposal {
  id: string;
  session_id: string;
  title: string;
  rationale: string;
  status: ProposalStatus;
  base_revision: string;
  /** Content digest (BLAKE3) the reviewer approves; approval must quote it. */
  digest: string;
  revision: string;
  /** Agent configuration files the agent wrote; never part of a proposal. */
  excluded?: string[];
  changes: FileChange[];
  diff: { from?: string; to?: string; changes?: SemanticChange[]; error?: unknown };
  scenes: string[];
  conflicts: { path: string; reason: string }[];
  pre_apply_revision: string | null;
  applied_revision: string | null;
  /** Why an apply did not complete. `rolled_back`: the project is back at `pre_apply_revision`. */
  failure?: { error?: { code?: string; message?: string }; rolled_back?: boolean; at_ms?: number } | null;
  created_ms: number;
  updated_ms: number;
}

export const ARTIFACT_KINDS = [
  "brief",
  "creative_direction",
  "script",
  "storyboard",
  "reference_analysis",
  "styleframes",
  "asset_plan",
  "scene_alternatives",
  "revision_proposal",
  "render_report",
] as const;
export type ArtifactKind = (typeof ARTIFACT_KINDS)[number];
export type ArtifactStatus = "draft" | "proposed" | "approved" | "rejected";

export interface MediaRef {
  uri: string;
  alt?: string;
}

export interface StoryboardData {
  frames: { id: string; title: string; description: string; duration_s?: number; on_screen?: string; beat_id?: string; scene_id?: string; image?: MediaRef }[];
}
export interface SceneAlternativesData {
  question: string;
  options: { id: string; label: string; description?: string; image?: MediaRef; proposal_id?: string }[];
}
export interface BriefData {
  goal: string;
  audience: string;
  message: string;
  call_to_action?: string;
  tone?: string[];
  constraints?: string[];
  format?: { width?: number; height?: number; fps?: number; duration_s?: number };
}

export interface ArtifactSummary {
  id: string;
  kind: ArtifactKind;
  schema: string;
  title: string;
  session_id: string;
  status: ArtifactStatus;
  approved_version: number | null;
  selected: string | null;
  version: number;
  author: "agent" | "user" | (string & {});
  data: Record<string, unknown>;
  updated_ms: number;
}

/** Studio visual context sent with a prompt (validated again by the host). */
export interface MosioSelection {
  schema: "mosio.selection/1";
  project_id?: string;
  revision_id?: string | null;
  composition_id?: string | null;
  element_id?: string | null;
  frame?: number | null;
  scene_frame?: number | null;
  time_range?: { start: number; end: number } | null;
  bounding_box?: { x: number; y: number; width: number; height: number } | null;
  source_reference?: { file?: string; element_id?: string; selector?: string; confidence?: string } | null;
  annotation?: { id?: string; note?: string; frame?: number } | null;
  user_instruction?: string;
  preview?: { provider?: string; exact?: boolean };
  mapping?: "element" | "coordinates";
}

export interface VisualContext {
  selection?: MosioSelection | null;
  annotations?: { note: string; frame?: number }[];
  attachments?: { kind: string; label: string; ref: string }[];
  fps?: number | null;
  revision?: string | null;
}

export interface ProviderInfo {
  id: string;
  name: string;
  license: string;
  auth: string;
  notes: string;
  test_only: boolean;
  available: boolean;
  credentials_present: string[];
  credentials_required: boolean;
  unavailable_reason: string | null;
}

const isObj = (v: unknown): v is Record<string, unknown> => typeof v === "object" && v !== null && !Array.isArray(v);

/** Validate an untrusted wire value as an event. Returns null for anything malformed. */
export function parseEvent(v: unknown): AgentEvent | null {
  if (!isObj(v)) return null;
  if (v.schema !== EVENT_SCHEMA) return null;
  if (typeof v.seq !== "number" || !Number.isInteger(v.seq) || v.seq < 1) return null;
  if (typeof v.id !== "string" || typeof v.kind !== "string" || typeof v.session_id !== "string") return null;
  if (typeof v.ts_ms !== "number") return null;
  if (v.turn_id !== undefined && v.turn_id !== null && typeof v.turn_id !== "string") return null;
  const data = isObj(v.data) ? v.data : {};
  return { schema: EVENT_SCHEMA, seq: v.seq, id: v.id, session_id: v.session_id, ts_ms: v.ts_ms, turn_id: (v.turn_id as string | undefined) ?? undefined, kind: v.kind, data };
}

/** Compact timecode for chips: "SS:FF" under a minute, "M:SS:FF" above (the design's "09:12" = 9 s 12 frames). */
export function shortTimecode(frame: number, fps: number): string {
  const f = Math.max(1, Math.round(fps));
  const secs = Math.floor(frame / f);
  const ff = String(frame % f).padStart(2, "0");
  const ss = String(secs % 60).padStart(2, "0");
  return secs < 60 ? `${ss}:${ff}` : `${Math.floor(secs / 60)}:${ss}:${ff}`;
}

/**
 * Context chips for a user message, in the same order and format as the Rust host (`context.rs` chips):
 * element short name, frame timecode, "1 box", time range, "comment", attachments. Joined with " · " they give
 * the design's context line ("caption-02 · 09:12 · 1 box").
 */
export function contextChips(c: VisualContext | null | undefined): ContextChip[] {
  const out: ContextChip[] = [];
  if (!c) return out;
  const fps = c.fps ?? 30;
  const s = c.selection;
  if (s) {
    if (s.element_id) out.push({ kind: "element", label: s.element_id.split("/").pop() ?? s.element_id });
    if (typeof s.frame === "number") out.push({ kind: "frame", label: shortTimecode(s.frame, fps) });
    if (s.bounding_box) out.push({ kind: "box", label: "1 box" });
    if (s.time_range) out.push({ kind: "range", label: `${shortTimecode(s.time_range.start, fps)} → ${shortTimecode(s.time_range.end, fps)}` });
    if (s.annotation?.note) out.push({ kind: "annotation", label: "comment" });
  }
  for (const a of c.annotations ?? []) out.push({ kind: "annotation", label: a.note ? "comment" : "annotation" });
  for (const a of c.attachments ?? []) out.push({ kind: a.kind, label: a.label });
  return out;
}
