/**
 * Thread reducer: folds ordered `mosio.agent.event/1` events into the view model the Agent UI renders.
 * Pure and deterministic: the same events always give the same state, so a reconnecting client can rebuild the
 * thread from a replay. Events at or below `lastSeq` are ignored (deduplication); a jump in `seq` sets `gap`, and
 * the client must replay from `lastSeq` before applying more.
 */

import type {
  AgentError,
  AgentEvent,
  ArtifactSummary,
  ContextChip,
  PermissionClass,
  PermissionOption,
  PlanEntry,
  Proposal,
  SessionState,
  ToolKind,
  ToolStatus,
} from "./types.ts";

export interface ToolCallView {
  id: string;
  title: string;
  kind: ToolKind | string;
  status: ToolStatus | string;
  /** "agent": reported by the agent over ACP; "mosio": a Mosio MCP tool executed by the host. */
  source: "agent" | "mosio";
  tool?: string;
  text?: string;
  locations?: string[];
  startedMs: number;
  endedMs?: number;
}

export interface PermissionView {
  requestId: string;
  source: string;
  class: PermissionClass | string;
  key: string;
  details: Record<string, unknown>;
  options: PermissionOption[];
  /** When the request was made; older hosts omit it, then the event time is used. */
  requestedAtMs: number;
  expiresAtMs: number;
  outcome?: "allowed" | "denied" | "expired" | "cancelled" | string;
  by?: string;
}

export type TurnItem =
  | { type: "text"; role: "agent" | "thought"; text: string }
  | { type: "permission"; requestId: string }
  | { type: "proposal"; id: string }
  | { type: "artifact"; id: string }
  | { type: "error"; error: AgentError }
  | { type: "notice"; level: string; text: string };

export interface TurnView {
  id: string;
  user: { text: string; chips: ContextChip[]; tsMs: number } | null;
  items: TurnItem[];
  tools: ToolCallView[];
  plan: PlanEntry[] | null;
  startedMs: number;
  endedMs?: number;
  stopReason?: string;
  usage?: Record<string, unknown>;
  /** A tool call happened after the last text: the next chunk starts a new paragraph. */
  sealed?: boolean;
}

export interface UsageView {
  used: number | null;
  size: number | null;
  cost: { amount: number; currency: string } | null;
}

export interface ThreadState {
  sessionId: string;
  lastSeq: number;
  gap: boolean;
  state: SessionState;
  turns: TurnView[];
  proposals: Record<string, Proposal>;
  artifacts: Record<string, ArtifactSummary>;
  permissions: Record<string, PermissionView>;
  usage: UsageView | null;
  provider: { name: string; title?: string; version?: string; capabilities: Record<string, unknown> } | null;
  lastError: AgentError | null;
  notices: { level: string; text: string }[];
  contextChips: ContextChip[];
}

export function emptyThread(sessionId: string): ThreadState {
  return {
    sessionId,
    lastSeq: 0,
    gap: false,
    state: "idle",
    turns: [],
    proposals: {},
    artifacts: {},
    permissions: {},
    usage: null,
    provider: null,
    lastError: null,
    notices: [],
    contextChips: [],
  };
}

const str = (v: unknown, d = ""): string => (typeof v === "string" ? v : d);
const num = (v: unknown): number | null => (typeof v === "number" && Number.isFinite(v) ? v : null);
const arr = <T>(v: unknown): T[] => (Array.isArray(v) ? (v as T[]) : []);

function toolText(content: unknown): string | undefined {
  const parts: string[] = [];
  for (const c of arr<Record<string, unknown>>(content)) {
    const inner = (c.content ?? c) as Record<string, unknown>;
    if (typeof inner?.text === "string") parts.push(inner.text);
    else if (c.type === "diff" && typeof c.path === "string") parts.push(`diff ${c.path}`);
  }
  return parts.length ? parts.join("\n") : undefined;
}

/** Find or create the turn an event belongs to. Session-level events attach to the latest turn. */
function turnFor(s: ThreadState, e: AgentEvent): TurnView | null {
  if (e.turn_id) {
    let t = s.turns.find((x) => x.id === e.turn_id);
    if (!t) {
      t = { id: e.turn_id, user: null, items: [], tools: [], plan: null, startedMs: e.ts_ms };
      s.turns.push(t);
    }
    return t;
  }
  return s.turns[s.turns.length - 1] ?? null;
}

function cloneTurn(t: TurnView): TurnView {
  return { ...t, items: [...t.items], tools: [...t.tools] };
}

export function reduce(prev: ThreadState, e: AgentEvent): ThreadState {
  if (e.session_id !== prev.sessionId || e.seq <= prev.lastSeq) return prev;
  if (e.seq !== prev.lastSeq + 1 && prev.lastSeq !== 0) return { ...prev, gap: true };
  const s: ThreadState = {
    ...prev,
    lastSeq: e.seq,
    gap: false,
    turns: prev.turns.map((t) => (t.id === e.turn_id || t === prev.turns[prev.turns.length - 1] ? cloneTurn(t) : t)),
    proposals: prev.proposals,
    artifacts: prev.artifacts,
    permissions: prev.permissions,
  };
  const d = e.data as Record<string, unknown>;
  switch (e.kind) {
    case "session.state":
      s.state = str(d.state, s.state) as SessionState;
      break;
    case "provider.ready": {
      const c = (d.capabilities ?? {}) as Record<string, unknown>;
      s.provider = { name: str(c.agent_name, str(d.provider)), title: str(c.agent_title) || undefined, version: str(c.agent_version) || undefined, capabilities: c };
      break;
    }
    case "context.updated":
      s.contextChips = arr<ContextChip>(d.context ?? d.chips);
      break;
    case "turn.started": {
      const t = turnFor(s, e);
      if (t) {
        t.user = { text: str(d.text), chips: arr<ContextChip>(d.context), tsMs: e.ts_ms };
        t.startedMs = e.ts_ms;
      }
      s.lastError = null;
      break;
    }
    case "message.chunk": {
      const t = turnFor(s, e);
      const role = d.role === "thought" ? "thought" : d.role === "agent" ? "agent" : null;
      const text = str(d.text);
      if (!t || !role || !text) break;
      const last = t.items[t.items.length - 1];
      if (last && last.type === "text" && last.role === role && !t.sealed) t.items[t.items.length - 1] = { ...last, text: last.text + text };
      else t.items.push({ type: "text", role, text });
      t.sealed = false;
      break;
    }
    case "tool.call":
    case "tool.update": {
      const t = turnFor(s, e);
      const id = str(d.toolCallId);
      if (!t || !id) break;
      const i = t.tools.findIndex((x) => x.id === id && x.source === "agent");
      const prevTool = i >= 0 ? t.tools[i] : undefined;
      const status = str(d.status, prevTool?.status ?? "pending");
      const next: ToolCallView = {
        id,
        source: "agent",
        title: str(d.title, prevTool?.title ?? id),
        kind: str(d.kind, prevTool?.kind ?? "other"),
        status,
        text: toolText(d.content) ?? prevTool?.text,
        locations: arr<Record<string, unknown>>(d.locations).map((l) => str(l.path)).filter(Boolean),
        startedMs: prevTool?.startedMs ?? e.ts_ms,
        endedMs: status === "completed" || status === "failed" ? e.ts_ms : prevTool?.endedMs,
      };
      if (!next.locations?.length) next.locations = prevTool?.locations;
      if (i >= 0) t.tools[i] = next;
      else {
        t.tools.push(next);
        t.sealed = true;
      }
      break;
    }
    case "mosio.tool.started":
    case "mosio.tool.finished": {
      const t = turnFor(s, e);
      const id = str(d.call_id);
      if (!t || !id) break;
      const i = t.tools.findIndex((x) => x.id === id);
      const ok = d.ok !== false;
      const view: ToolCallView =
        i >= 0
          ? { ...t.tools[i]!, status: e.kind === "mosio.tool.finished" ? (ok ? "completed" : "failed") : "in_progress", endedMs: e.kind === "mosio.tool.finished" ? e.ts_ms : undefined, text: ok ? t.tools[i]!.text : str((d.error as Record<string, unknown> | undefined)?.message) }
          : { id, source: "mosio", tool: str(d.tool), title: str(d.tool).replace(/_/g, " "), kind: "other", status: "in_progress", startedMs: e.ts_ms };
      if (i >= 0) t.tools[i] = view;
      else t.tools.push(view);
      break;
    }
    case "plan": {
      const t = turnFor(s, e);
      if (t && Array.isArray(d.entries)) t.plan = arr<PlanEntry>(d.entries);
      break;
    }
    case "usage":
      s.usage = { used: num(d.used), size: num(d.size), cost: (d.cost as UsageView["cost"]) ?? null };
      break;
    case "permission.requested": {
      const rid = str(d.request_id);
      if (!rid) break;
      s.permissions = {
        ...s.permissions,
        [rid]: {
          requestId: rid,
          source: str(d.source),
          class: str(d.class),
          key: str(d.key),
          details: (d.details as Record<string, unknown>) ?? {},
          options: arr<PermissionOption>(d.options),
          requestedAtMs: num(d.requested_at_ms) ?? e.ts_ms,
          expiresAtMs: num(d.expires_at_ms) ?? e.ts_ms,
        },
      };
      turnFor(s, e)?.items.push({ type: "permission", requestId: rid });
      break;
    }
    case "permission.resolved": {
      const rid = str(d.request_id);
      if (rid && s.permissions[rid]) s.permissions = { ...s.permissions, [rid]: { ...s.permissions[rid]!, outcome: str(d.outcome), by: str(d.by) } };
      else if (!rid && d.outcome === "denied" && d.by === "policy") {
        // Denied without asking (e.g. commands are never run): say so, or the user only sees a failed step.
        const what = str(d.class, "action").replace(/_/g, " ");
        turnFor(s, e)?.items.push({ type: "notice", level: "warning", text: `Mosio blocked a ${what} request (policy: never allowed).` });
      }
      break;
    }
    case "proposal.created":
    case "proposal.updated": {
      const p = d as unknown as Proposal;
      if (!p || typeof p.id !== "string") break;
      const isNew = !s.proposals[p.id];
      s.proposals = { ...s.proposals, [p.id]: p };
      if (isNew) turnFor(s, e)?.items.push({ type: "proposal", id: p.id });
      break;
    }
    case "artifact.created":
    case "artifact.updated": {
      const a = d as unknown as ArtifactSummary;
      if (!a || typeof a.id !== "string") break;
      const isNew = !s.artifacts[a.id];
      s.artifacts = { ...s.artifacts, [a.id]: a };
      if (isNew) turnFor(s, e)?.items.push({ type: "artifact", id: a.id });
      break;
    }
    case "error": {
      const err = d as unknown as AgentError;
      s.lastError = err;
      turnFor(s, e)?.items.push({ type: "error", error: err });
      break;
    }
    case "notice": {
      const n = { level: str(d.level, "info"), text: str(d.text, str((d as Record<string, unknown>).message)) };
      if (n.text) {
        s.notices = [...s.notices, n].slice(-20);
        turnFor(s, e)?.items.push({ type: "notice", ...n });
      }
      break;
    }
    case "provider.exited": {
      const n = { level: "warning", text: str(d.reason, "The agent process stopped.") };
      s.notices = [...s.notices, n].slice(-20);
      break;
    }
    case "turn.ended": {
      const t = turnFor(s, e);
      if (t) {
        t.endedMs = e.ts_ms;
        t.stopReason = str(d.stop_reason);
        if (d.usage && typeof d.usage === "object") t.usage = d.usage as Record<string, unknown>;
      }
      break;
    }
    default:
      break;
  }
  return s;
}

export function reduceAll(sessionId: string, events: AgentEvent[]): ThreadState {
  return [...events].sort((a, b) => a.seq - b.seq).reduce(reduce, emptyThread(sessionId));
}

/** Short summary for the collapsed steps line ("Looked at 8 frames · 2.4 s" in the design). */
export function stepsSummary(turn: TurnView): string | null {
  const t = { ...turn, tools: visibleTools(turn) };
  if (!t.tools.length) return null;
  const read = t.tools.filter((x) => x.kind === "read" || x.kind === "search" || /^(get|list|inspect|render_preview|plan|compare)/.test(x.tool ?? "")).length;
  const edits = t.tools.filter((x) => x.kind === "edit" || /^(propose|apply|create|update)/.test(x.tool ?? "")).length;
  const failed = t.tools.filter((x) => x.status === "failed").length;
  const parts: string[] = [];
  if (read) parts.push(`Read ${read} ${read === 1 ? "item" : "items"}`);
  if (edits) parts.push(`${edits} ${edits === 1 ? "change" : "changes"}`);
  if (!read && !edits) parts.push(`${t.tools.length} ${t.tools.length === 1 ? "step" : "steps"}`);
  if (failed) parts.push(`${failed} failed`);
  const end = t.endedMs ?? Math.max(...t.tools.map((x) => x.endedMs ?? x.startedMs));
  const secs = (end - t.startedMs) / 1000;
  if (secs > 0) parts.push(`${secs.toFixed(1)} s`);
  return parts.join(" · ");
}

/** Status line text + tone for the header ("Your turn" / "In review" in the design). */
export function statusOf(s: ThreadState): { text: string; tone: "blue" | "amber" | "muted" | "red" } {
  const pendingPerm = Object.values(s.permissions).some((p) => !p.outcome);
  const pendingProposal = Object.values(s.proposals).some((p) => p.status === "pending" || p.status === "conflict");
  switch (s.state) {
    case "starting":
      return { text: "Starting", tone: "muted" };
    case "running":
      return { text: "Working", tone: "blue" };
    case "awaiting_permission":
      return { text: "Needs approval", tone: "amber" };
    case "cancelling":
      return { text: "Stopping", tone: "muted" };
    case "interrupted":
      return { text: "Interrupted", tone: "red" };
    case "failed":
      return { text: "Failed", tone: "red" };
    case "closed":
      return { text: "Closed", tone: "muted" };
    default:
      if (pendingPerm) return { text: "Needs approval", tone: "amber" };
      if (pendingProposal) return { text: "In review", tone: "amber" };
      return { text: "Your turn", tone: "blue" };
  }
}

/**
 * Tool calls to show. Agents usually report Mosio MCP calls as their own ACP tool calls, and the host also records
 * them (`mosio.tool.*`); show the agent's view when it exists, the host's otherwise.
 */
export function visibleTools(t: TurnView): ToolCallView[] {
  const agent = t.tools.filter((x) => x.source === "agent");
  return agent.length ? agent : t.tools;
}
