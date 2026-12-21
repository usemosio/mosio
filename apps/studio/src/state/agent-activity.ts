/**
 * What the connected agent is doing on the open project, from the host's `agent.activity` events (the cloud host sends
 * one per MCP edit, check and render): who, which scenes, and the last change it saved, for the timeline's status line,
 * the glow on the clip being edited and "Bandingkan". Pure: the controller feeds it events and the HEAD it shows.
 */
import type { EngineEventData } from "@mosio/protocol";

export type AgentEvent = Extract<EngineEventData, { type: "agent.activity" }>;
export type AgentPhase = AgentEvent["state"];

/** the last change an agent saved: what "Bandingkan" opens */
export interface AgentSave {
  scenes: string[];
  /** the version the person was looking at before the agent changed it */
  before: string | null;
  /** the version the save made (null until the Studio has read it) */
  after: string | null;
  /** what changed, in the agent's words or the element it named, oldest first, once each */
  changes: string[];
  at: number;
}

export interface AgentActivityView {
  /** "Codex" */
  name: string;
  phase: AgentPhase;
  /** the scenes the latest call is about (empty: the whole video, or files outside a scene) */
  scenes: string[];
  element: string | null;
  error: { code: string; message: string | null } | null;
  jobId: string | null;
  /** host time of the latest event (unix ms), else when it arrived */
  at: number;
  /** when the latest event arrived here (this page's clock: timers and the save's flash use it) */
  seenAt: number;
  /** the HEAD the person saw when the current edit started: the `before` of its save */
  editBase: string | null;
  save: AgentSave | null;
}

/** saves this close together on the same scenes, each on top of the last, are one change to compare */
export const SAVE_GROUP_MS = 30_000;

interface SceneRef {
  id: string;
  src: string;
}

/** the scenes whose source is one of `files` (`scenes/proof.html` is scene `proof` when its `src` says so) */
export function scenesOf(files: readonly string[] | undefined, scenes: readonly SceneRef[]): string[] {
  const out: string[] = [];
  for (const f of files ?? []) {
    const path = f.replace(/^\.\//, "");
    const s = scenes.find((x) => x.src.replace(/^\.\//, "") === path);
    if (s && !out.includes(s.id)) out.push(s.id);
  }
  return out;
}

/** a change in words: the agent's message (without the default `agent: edit <file>`), else the element it named */
function changeOf(e: AgentEvent): string | null {
  const m = e.summary?.trim();
  if (m && !/^agent: (edit|write) /.test(m)) return m;
  return e.element ?? null;
}

/**
 * The view after `e`. `head` is the HEAD the Studio shows right now (before any refresh this event causes); `now` is the
 * arrival time.
 */
export function reduceAgent(prev: AgentActivityView | null, e: AgentEvent, ctx: { head: string | null; scenes: readonly SceneRef[]; now: number }): AgentActivityView {
  const scenes = scenesOf(e.files, ctx.scenes);
  const at = e.at ?? ctx.now;
  const base: AgentActivityView = {
    name: e.agent.name || prev?.name || "Agent",
    phase: e.state,
    scenes: scenes.length ? scenes : e.state === "saved" || e.state === "check_failed" ? (prev?.scenes ?? []) : [],
    element: e.element ?? null,
    error: e.state === "check_failed" ? { code: e.error?.code ?? "check_failed", message: e.error?.message ?? null } : null,
    jobId: e.state === "rendering" ? (e.job_id ?? null) : (prev?.jobId ?? null),
    at,
    seenAt: ctx.now,
    editBase: prev?.editBase ?? null,
    save: prev?.save ?? null,
  };
  if (e.state === "editing") {
    // the first edit after a save (or ever) starts from what the person sees now
    if (!prev || prev.phase !== "editing" || prev.editBase == null) base.editBase = ctx.head;
    return base;
  }
  if (e.state !== "saved") return base;
  const before = prev?.editBase ?? ctx.head;
  const after = e.revision_id ?? null;
  const change = changeOf(e);
  const last = prev?.save;
  const sameScenes = !!last && last.scenes.join() === base.scenes.join();
  const chained = !!last && (last.after == null || last.after === before);
  const grouped = !!last && sameScenes && chained && at - last.at < SAVE_GROUP_MS;
  const changes = grouped ? [...last!.changes] : [];
  if (change && !changes.includes(change)) changes.push(change);
  base.save = { scenes: base.scenes, before: grouped ? last!.before : before, after, changes, at };
  base.editBase = null;
  return base;
}

/** the save once the Studio has read the HEAD it made (a save without `revision_id`, e.g. from `edit_composition`) */
export function withSavedHead(v: AgentActivityView | null, head: string | null): AgentActivityView | null {
  if (!v?.save || v.save.after || !head || head === v.save.before) return v;
  return { ...v, save: { ...v.save, after: head } };
}

/** the activity is stale: nothing came for this long, so the agent is shown as idle (its last save stays) */
export const IDLE_AFTER_MS: Record<AgentPhase, number> = { editing: 90_000, check_failed: 120_000, rendering: 15 * 60_000, saved: 0, idle: 0 };
