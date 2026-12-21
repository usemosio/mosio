/**
 * Studio state model: ONE store for every mode. Project data is never owned here: `project.snapshot` and
 * `project.revisions` are the last results the SDK runtime returned (the snapshot object IS the SDK ProjectHandle's
 * `last`), replaced only by new runtime results and never edited by the Studio. Modes, tabs, dialogs and layouts are
 * UI state; render jobs are the runtime's `render.progress` / `render.get` results plus a UI link (`retryOf`);
 * selection is the Player's `mosio.selection/1` view.
 */
import type { AgentContextSelectionData, CapabilitiesData, MethodResult, ProjectSnapshotData, RevisionInfoData } from "@mosio/protocol";
import type { AgentActivityView } from "./agent-activity.ts";
import type { HostInfo, PrimitiveInfo, SettingsView } from "./host-api.ts";

export type Mode = "direct" | "review" | "storyboard";
export const MODES: readonly Mode[] = ["direct", "review", "storyboard"];
export const MODE_LABEL: Record<Mode, string> = { direct: "Direct", review: "Review", storyboard: "Storyboard" };

export type InspectorTab = "props" | "history" | "diagnostics" | "renders";
export type DialogKind = "open-project" | "new-project" | "save-layout" | "confirm-rollback" | "new-video" | "settings" | "shortcuts" | null;
export type RuntimeKind = "local" | "mock";

export interface ConnectionView {
  status: "idle" | "connecting" | "open" | "reconnecting" | "closed" | "error";
  kind: RuntimeKind | null;
  error: string | null;
  capabilities: CapabilitiesData | null;
}

export type CheckResult = MethodResult<"project.check">;

export interface ProjectView {
  id: string;
  name: string;
  /** last `project.snapshot` result (same object as the SDK ProjectHandle's `last`) */
  snapshot: ProjectSnapshotData | null;
  /** last `revisions.log` result, newest first */
  revisions: RevisionInfoData[];
  loading: boolean;
  error: string | null;
  /** last `project.check` result */
  check: CheckResult | null;
  /** the recipe the project started from, when the host knows it (Mosio Cloud) */
  recipe?: string | null;
}

export interface SelectionView {
  elementId: string | null;
  sceneId: string | null;
  rect: { x: number; y: number; width: number; height: number } | null;
  text: string | null;
  tag: string | null;
  sourceFile: string | null;
  mapping: "element" | "coordinates";
  frame: number;
  /** the validated `mosio.selection/1` payload an agent would receive */
  payload: AgentContextSelectionData | null;
}

export type RenderJob = MethodResult<"render.start">;
export type RenderState = RenderJob["state"];

export interface RenderJobView {
  job: RenderJob;
  projectId: string;
  startedAt: number;
  updatedAt: number;
  finishedAt: number | null;
  /** job id this one retried (UI link; the runtime has no retry concept) */
  retryOf: string | null;
}

export interface HostView {
  available: boolean;
  info: HostInfo | null;
  error: string | null;
}

export interface StudioState {
  connection: ConnectionView;
  host: HostView;
  project: ProjectView | null;
  mode: Mode;
  inspectorTab: InspectorTab;
  selection: SelectionView | null;
  renders: RenderJobView[];
  paletteOpen: boolean;
  dialog: DialogKind;
  /** path prefilled in the Open dialog (a `?project=` link that is not in recents waits for a click) */
  openDraft: string | null;
  /** Dockview group headers shown so panels can be dragged */
  customizingLayout: boolean;
  busy: string | null;
  /** primitive list from the host (loaded on demand) */
  primitives: PrimitiveInfo[] | null;
  /** Studio settings + Core status, as persisted by the host */
  settings: SettingsView | null;
  /** the version Compare shows next to now (null: the one before now) */
  compareWith: string | null;
  /** an older version shown read-only in the preview (null: the latest, which is editable) */
  viewing: ViewingVersion | null;
  /** what changed in the shown version against the one before it (null: not read yet, or no earlier version) */
  delta: VersionDelta | null;
  /** what the connected agent is doing on the project (`agent.activity` events); null until the host sends one */
  agent: AgentActivityView | null;
}

/** an older version open read-only */
export interface ViewingVersion {
  id: string;
  /** "v2" */
  label: string;
  rev: RevisionInfoData | null;
}

export type SceneMark = "changed" | "new";

/** one line of "Perubahan": a scene (or the whole video) and what happened to it */
export interface ChangeItem {
  sceneId: string | null;
  /** global frame to jump to */
  frame: number | null;
  text: string;
}

/** the shown version against the one before it */
export interface VersionDelta {
  /** the version this describes */
  to: string;
  from: string;
  marks: Record<string, SceneMark>;
  items: ChangeItem[];
  /** scenes in the shown version */
  scenes: number;
}

export function initialState(): StudioState {
  return {
    connection: { status: "idle", kind: null, error: null, capabilities: null },
    host: { available: false, info: null, error: null },
    project: null,
    mode: "direct",
    inspectorTab: "props",
    selection: null,
    renders: [],
    paletteOpen: false,
    dialog: null,
    openDraft: null,
    customizingLayout: false,
    busy: null,
    primitives: null,
    settings: null,
    compareWith: null,
    viewing: null,
    delta: null,
    agent: null,
  };
}

const STATE_RANK: Record<string, number> = { queued: 0, running: 1, succeeded: 2, failed: 2, cancelled: 2, unknown: 1 };
export const isTerminal = (s: RenderState) => s === "succeeded" || s === "failed" || s === "cancelled";

/**
 * Merge a runtime render job into the history (newest first). A job never moves back from a terminal state, and a
 * late `queued` (render.start result arriving after the first progress event) never overwrites `running`.
 */
export function upsertRenderJob(jobs: RenderJobView[], job: RenderJob, projectId: string, now: number, retryOf: string | null = null): RenderJobView[] {
  const i = jobs.findIndex((j) => j.job.job_id === job.job_id);
  if (i < 0) {
    return [{ job, projectId, startedAt: now, updatedAt: now, finishedAt: isTerminal(job.state) ? now : null, retryOf }, ...jobs];
  }
  const cur = jobs[i]!;
  // a stale state (e.g. the render.start result arriving after the first progress event) is dropped, but the UI
  // link it carries is kept
  const stale = (STATE_RANK[job.state] ?? 1) < (STATE_RANK[cur.job.state] ?? 1) || (isTerminal(cur.job.state) && job.state !== cur.job.state);
  if (stale) {
    if (!retryOf || cur.retryOf) return jobs;
    const out = [...jobs];
    out[i] = { ...cur, retryOf };
    return out;
  }
  const next: RenderJobView = {
    ...cur,
    job: { ...cur.job, ...job, progress: job.progress ?? cur.job.progress },
    updatedAt: now,
    finishedAt: cur.finishedAt ?? (isTerminal(job.state) ? now : null),
    retryOf: cur.retryOf ?? retryOf,
  };
  const out = [...jobs];
  out[i] = next;
  return out;
}

/** fraction done, or null when the runtime reports no frame progress (local Core CLI v0) */
export function renderFraction(j: RenderJob): number | null {
  if (isTerminal(j.state)) return j.state === "succeeded" ? 1 : null;
  const p = j.progress;
  return p && p.frames_total > 0 ? p.frames_done / p.frames_total : null;
}

/** the Player selection → inspector view (pure; the payload comes from player.interaction.context) */
export function selectionView(
  sel: { frame: number; pick: { element_id: string | null; scene_id: string | null; rect: SelectionView["rect"]; source_reference: { file: string } | null; mapping: "element" | "coordinates"; tag?: string | null; text?: string } } | null,
  payload: AgentContextSelectionData | null,
): SelectionView | null {
  if (!sel) return null;
  const p = sel.pick;
  return {
    elementId: p.element_id,
    sceneId: p.scene_id,
    rect: p.rect,
    text: p.text ?? null,
    tag: p.tag ?? null,
    sourceFile: p.source_reference?.file ?? null,
    mapping: p.mapping,
    frame: sel.frame,
    payload,
  };
}

/** inspector tab a mode opens on (Review master: History; others keep the user's tab) */
export function tabForMode(mode: Mode, current: InspectorTab): InspectorTab {
  return mode === "review" ? "history" : current;
}

/** the two revisions Review compares: a chosen version or the previous revision (a) and HEAD (b); the log is newest first */
export function reviewPair(revs: RevisionInfoData[], compareWith: string | null = null): { a: RevisionInfoData; b: RevisionInfoData } | null {
  // a review-note edit records a revision with the same video: it is not a change to compare, on either side
  const content = versionsOf(revs);
  const latest = content[0];
  if (!latest) return null;
  const chosen = compareWith ? content.find((r) => r.id === compareWith) : undefined;
  if (chosen && chosen.id !== latest.id) return { a: chosen, b: latest };
  return content.length >= 2 ? { a: content[1]!, b: latest } : null;
}

/** the revisions that change the video (a review-note edit is also a revision, but not a version of the video) */
export const versionsOf = (revs: RevisionInfoData[]) => revs.filter((r) => !/^notes: /.test(r.message ?? ""));

/** "v14": versions are numbered from the first one (the log is newest first) */
export function versionNumber(revs: RevisionInfoData[], id: string | null | undefined): number | null {
  const v = versionsOf(revs);
  const i = v.findIndex((r) => r.id === id);
  return i < 0 ? null : v.length - i;
}

export const authorWord = (kind: string) => (kind === "agent" ? "by agent" : kind === "user" ? "by you" : kind === "system" ? "by Mosio" : "");

/** "just now", "2 min ago", "3 h ago", "5 d ago" */
export function ago(unix: number, now = Date.now()): string {
  const s = Math.max(0, Math.round(now / 1000 - unix));
  if (s < 45) return "just now";
  if (s < 3600) return `${Math.round(s / 60)} min ago`;
  if (s < 86400) return `${Math.round(s / 3600)} h ago`;
  return `${Math.round(s / 86400)} d ago`;
}

/** the same in Indonesian, for the review UI: "baru saja", "12 mnt lalu", "3 jam lalu", "5 hari lalu" */
export function agoId(unix: number, now = Date.now()): string {
  const s = Math.max(0, Math.round(now / 1000 - unix));
  if (s < 45) return "baru saja";
  if (s < 3600) return `${Math.round(s / 60)} mnt lalu`;
  if (s < 86400) return `${Math.round(s / 3600)} jam lalu`;
  return `${Math.round(s / 86400)} hari lalu`;
}

export const shortRev = (id: string | null | undefined) => (id ? id.slice(0, 7) : "—");
/** The revision a rollback revision restored (the Core records a rollback as a new revision "rollback to <id>"). */
export const restoredFrom = (message: string | undefined): string | null => /^rollback to ([0-9a-f]{7,64})\b/.exec(message ?? "")?.[1] ?? null;

/**
 * The scene playing at a frame. Inside a transition two scenes overlap: the incoming (later) one is the scene you are
 * in, as the Core reports for notes.
 */
export function sceneIndexAt(scenes: readonly { start_frame: number; frames: number }[], frame: number): number {
  for (let i = scenes.length - 1; i >= 0; i--) if (frame >= scenes[i]!.start_frame && frame < scenes[i]!.start_frame + scenes[i]!.frames) return i;
  return -1;
}
