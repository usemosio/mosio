/**
 * Conversation thread, following the Wonder Agent panel: right-aligned user bubble with a context line, agent turn
 * with a collapsed steps line, text, and cards. Parts that are not in the design (tool call detail, plan, permission
 * request, error recovery, usage) reuse the design's card, row and button primitives instead of a new style.
 */
import {
  type AgentError,
  type ArtifactSummary,
  type ContextChip as Chip,
  type PermissionView,
  type PlanEntry,
  type Proposal,
  type ThreadState,
  type ToolCallView,
  type TurnView,
  stepsSummary,
  visibleTools,
} from "@mosio/agent-protocol";
import { type ReactNode, useEffect, useMemo, useRef, useState } from "react";
import { cn } from "../cn.ts";
import { AlertTriangleIcon, CheckIcon, ChevronRightIcon, RotateIcon } from "../icons.tsx";
import { ArtifactCard, type ArtifactActions } from "./artifacts.tsx";
import { Markdown } from "./Markdown.tsx";
import { Button, Card, CardActions, CardHeader, Dot, SuggestionChip } from "./primitives.tsx";

// ------------------------------------------------------------------------------------------------- user turn

export function UserTurn({ text, chips }: { text: string; chips: Chip[] }) {
  const [open, setOpen] = useState(false);
  return (
    <div className="flex max-w-[280px] flex-col items-end gap-1.5 self-end" data-testid="user-turn">
      <div className="rounded-xl rounded-br-sm bg-surface-hover px-3 py-2.5">
        <span className="font-sans text-[13px] leading-[1.45] break-words whitespace-pre-wrap text-text-primary">{text}</span>
      </div>
      {chips.length > 0 && (
        <div className="flex flex-col items-end gap-1">
          <div className="flex items-center gap-1.5">
            <span className="block font-sans text-[11px] leading-normal text-text-secondary">{chips.map((c) => c.label).join(" · ")}</span>
            <button type="button" onClick={() => setOpen(!open)} aria-expanded={open} className="font-sans text-xs leading-normal text-accent-blue-text hover:underline">
              Context
            </button>
          </div>
          {open && (
            <ul className="flex flex-col items-end gap-0.5">
              {chips.map((c, i) => (
                <li key={i} className="font-sans text-[11px] text-text-secondary">
                  {c.kind}: {c.label}
                </li>
              ))}
            </ul>
          )}
        </div>
      )}
    </div>
  );
}

// -------------------------------------------------------------------------------------------- steps / tools

const statusLabel: Record<string, string> = { pending: "Pending", in_progress: "Running", completed: "Done", failed: "Failed" };

export function ToolCallCard({ tool }: { tool: ToolCallView }) {
  const [open, setOpen] = useState(false);
  const failed = tool.status === "failed";
  const running = tool.status === "pending" || tool.status === "in_progress";
  return (
    <li className="flex flex-col" data-testid="tool-call" data-status={tool.status}>
      <button type="button" onClick={() => setOpen(!open)} aria-expanded={open} className="flex h-[26px] items-center gap-2 rounded-md px-2 text-left hover:bg-surface-hover">
        <Dot tone={failed ? "amber" : running ? "blue" : "muted"} />
        <span className="block min-w-0 flex-1 truncate font-sans text-xs leading-normal text-text-primary">{tool.title}</span>
        <span className={cn("block font-sans text-xs leading-normal", failed ? "text-accent-amber" : "text-text-secondary")}>{statusLabel[tool.status] ?? tool.status}</span>
      </button>
      {open && (
        <div className="mx-2 mb-1 flex flex-col gap-1 rounded-lg border border-border-default bg-surface-ground px-2.5 py-2">
          <span className="font-sans text-[11px] text-text-secondary">
            {tool.source === "mosio" ? "Mosio tool" : "Agent tool"} · {tool.kind}
            {tool.endedMs ? ` · ${((tool.endedMs - tool.startedMs) / 1000).toFixed(1)} s` : ""}
          </span>
          {tool.locations?.length ? <span className="font-mono text-[11px] break-all text-text-secondary">{tool.locations.join(", ")}</span> : null}
          {tool.text && <pre className="max-h-40 overflow-auto font-mono text-[11px] whitespace-pre-wrap break-all text-text-primary">{tool.text}</pre>}
        </div>
      )}
    </li>
  );
}

/** "Agent Steps Disclosure": one summary line, expandable to the tool calls. */
export function StepsDisclosure({ turn }: { turn: TurnView }) {
  const [open, setOpen] = useState(false);
  const tools = visibleTools(turn);
  const summary = stepsSummary(turn);
  if (!summary) return null;
  return (
    <div className="flex flex-col gap-1">
      <button type="button" onClick={() => setOpen(!open)} aria-expanded={open} className="flex items-center gap-1.5 self-start text-text-secondary hover:text-text-primary">
        <span className={cn("block size-3 transition-transform", open && "rotate-90")}>
          <ChevronRightIcon />
        </span>
        <span className="block font-sans text-xs leading-normal">{summary}</span>
      </button>
      {open && (
        <ul className="flex flex-col" aria-label="Tool calls">
          {tools.map((t) => (
            <ToolCallCard key={`${t.source}:${t.id}`} tool={t} />
          ))}
        </ul>
      )}
    </div>
  );
}

// ------------------------------------------------------------------------------------------------- messages

export function StreamingMessage({ text, streaming, role = "agent" }: { text: string; streaming: boolean; role?: "agent" | "thought" }) {
  if (role === "thought") {
    return <p className="font-sans text-xs leading-normal whitespace-pre-wrap text-text-secondary italic">{text}</p>;
  }
  return (
    <div className="font-sans text-[13px] leading-normal break-words text-text-primary" aria-live={streaming ? "polite" : undefined}>
      <Markdown text={text} />
      {streaming && <span className="mosio-agent-caret" aria-hidden />}
    </div>
  );
}

export function PlanCard({ entries }: { entries: PlanEntry[] }) {
  const done = entries.filter((e) => e.status === "completed").length;
  return (
    <Card tone="strong" data-testid="plan-card">
      <CardHeader title="Plan" kind={`${done} of ${entries.length}`} />
      <ol className="flex flex-col py-1.5">
        {entries.map((e, i) => (
          <li key={i} className="flex min-h-[26px] items-center gap-2 px-3">
            <span className={cn("flex size-3.5 shrink-0 items-center justify-center rounded-full border", e.status === "completed" ? "border-accent-blue bg-accent-blue text-text-on-accent" : e.status === "in_progress" ? "border-accent-blue" : "border-border-strong")}>
              {e.status === "completed" && (
                <span className="block size-2.5">
                  <CheckIcon />
                </span>
              )}
            </span>
            <span className={cn("block min-w-0 flex-1 font-sans text-xs leading-normal", e.status === "completed" ? "text-text-secondary line-through decoration-text-secondary/50" : "text-text-primary")}>{e.content}</span>
          </li>
        ))}
      </ol>
    </Card>
  );
}

// ---------------------------------------------------------------------------------------------- permissions

const classLabel: Record<string, string> = {
  read: "Read",
  write_workspace: "Edit workspace",
  write_project: "Change project",
  render: "Render",
  network: "Network",
  execute: "Run command",
  other: "Action",
};

function useCountdown(until: number, active: boolean) {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (!active) return;
    const t = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(t);
  }, [active]);
  return Math.max(0, Math.round((until - now) / 1000));
}

export function PermissionRequest({ request, onAnswer }: { request: PermissionView; onAnswer: (optionId: string | null) => void }) {
  const open = !request.outcome;
  const left = useCountdown(request.expiresAtMs, open);
  const d = request.details as Record<string, unknown>;
  const toolCall = (d.tool_call ?? {}) as Record<string, unknown>;
  const title = String(d.summary ?? d.title ?? toolCall.title ?? request.key);
  const locs = Array.isArray(d.locations) ? (d.locations as string[]) : [];
  const resolvedText: Record<string, string> = { allowed: "Allowed", denied: "Denied", expired: "Expired — denied", cancelled: "Cancelled" };
  return (
    <Card tone="amber" data-testid="permission-request" data-outcome={request.outcome ?? "open"}>
      <CardHeader lead={<Dot tone="amber" />} title={title} kind={classLabel[request.class] ?? request.class} />
      <div className="flex flex-col gap-1 px-3 py-2">
        {locs.length > 0 && <span className="font-mono text-[11px] break-all text-text-secondary">{locs.join(", ")}</span>}
        <span className="font-sans text-xs leading-[1.4] text-text-secondary">
          {request.source === "mosio" ? "A Mosio tool" : "The agent"} asks to {String(classLabel[request.class] ?? "act").toLowerCase()}
          {open ? ` · expires in ${left} s` : ""}
        </span>
      </div>
      {open ? (
        <CardActions className="px-3 pb-3">
          {request.options.map((o) => (
            <Button key={o.optionId} variant={o.kind === "allow_once" ? "primary" : o.kind === "allow_always" ? "outline" : "ghost"} onClick={() => onAnswer(o.optionId)}>
              {o.name}
            </Button>
          ))}
        </CardActions>
      ) : (
        <div className="px-3 pb-3 font-sans text-xs text-text-secondary">
          {resolvedText[request.outcome!] ?? request.outcome}
          {request.by && request.by !== "user" ? ` by ${request.by}` : ""}
        </div>
      )}
    </Card>
  );
}

// ---------------------------------------------------------------------------------------- revision proposal

function changeRows(p: Proposal): { layer: string; change: string }[] {
  const sem = p.diff?.changes ?? [];
  if (sem.length) {
    return sem.map((c) => ({
      layer: c.id ?? c.pointer ?? c.file,
      change: c.kind === "element_changed" ? `${String(c.before ?? "∅")} → ${String(c.after ?? "∅")}` : c.kind.replace(/_/g, " "),
    }));
  }
  return p.changes.map((c) => ({ layer: c.path, change: c.kind }));
}

/** Every changed file, with code-change and risk flags; residual lines expandable. */
function FileRows({ proposal }: { proposal: Proposal }) {
  return (
    <div className="flex flex-col border-t border-border-default py-1.5" data-testid="proposal-files">
      <span className="px-3 pb-1 font-sans text-[11px] text-text-secondary">
        {proposal.changes.length} {proposal.changes.length === 1 ? "file" : "files"}
      </span>
      {proposal.changes.map((c) => {
        const risky = (c.flags ?? []).length > 0;
        return (
          <details key={c.path} className="px-3" data-testid="proposal-file" data-flags={(c.flags ?? []).join(",")} data-code={c.code_changed ? "1" : "0"}>
            <summary className="flex min-h-[26px] cursor-pointer list-none items-center gap-2">
              <span className="block min-w-0 flex-1 truncate font-mono text-[11px] text-text-primary" title={c.path}>
                {c.path}
              </span>
              <span className="font-sans text-[11px] text-text-secondary">{c.kind}</span>
              {c.code_changed && <span className="rounded bg-surface-hover px-1 font-sans text-[10px] text-text-secondary">code</span>}
              {(c.flags ?? []).map((f) => (
                <span key={f} className="rounded bg-accent-amber-glow px-1 font-sans text-[10px] text-accent-amber" data-testid="proposal-flag">
                  {f}
                </span>
              ))}
            </summary>
            {(c.residual ?? []).length > 0 && (
              <pre className={cn("mb-1.5 max-h-40 overflow-auto rounded-md border px-2 py-1 font-mono text-[10px] leading-[1.4] whitespace-pre-wrap break-all", risky ? "border-accent-amber-edge" : "border-border-default")}>
                {(c.residual ?? []).join("\n")}
              </pre>
            )}
          </details>
        );
      })}
      {(proposal.excluded ?? []).length > 0 && (
        <span className="px-3 pt-1 font-sans text-[11px] text-text-secondary">Not included (agent configuration): {(proposal.excluded ?? []).join(", ")}</span>
      )}
    </div>
  );
}

/** "Pending Changes Card" (Review artboard): amber edge, change rows, every file, warning, actions. */
export function RevisionProposal({ proposal, version, onDecide, onOpenHistory, busy }: { proposal: Proposal; version?: string; onDecide: (a: "approve" | "reject" | "revert") => void; onOpenHistory?: (p: Proposal) => void; busy?: boolean }) {
  const [more, setMore] = useState(false);
  const rows = changeRows(proposal);
  const shown = more ? rows : rows.slice(0, 8);
  const pending = proposal.status === "pending" || proposal.status === "conflict";
  const flagged = proposal.changes.some((c) => (c.flags ?? []).length > 0);
  const n = `${rows.length} ${rows.length === 1 ? "change" : "changes"}`;
  const titles: Record<Proposal["status"], string> = {
    pending: `${n} pending`,
    applied: `${n} applied`,
    conflict: "Conflicts with your edits",
    rejected: "Discarded",
    reverted: "Reverted",
    applying: `Applying ${n}…`,
    apply_failed: "Apply did not complete",
  };
  const title = titles[proposal.status] ?? proposal.status;
  const failed = proposal.status === "apply_failed";
  const rolledBack = proposal.failure?.rolled_back === true;
  return (
    <Card tone={pending ? "amber" : "strong"} data-testid="revision-proposal" data-status={proposal.status}>
      <div className="flex h-[38px] items-center gap-2 border-b border-border-default px-3">
        <Dot tone={pending || failed ? "amber" : "muted"} />
        <span className="block flex-1 font-sans text-[13px] font-medium leading-normal text-text-primary">{title}</span>
        <span className="block font-mono text-xs leading-normal text-text-secondary" title={`Content digest ${proposal.digest ?? ""}`} data-testid="proposal-digest">
          {version ?? (proposal.digest ?? proposal.revision).slice(0, 8)}
        </span>
      </div>
      <div className="flex flex-col py-1.5">
        <span className="px-3 pb-1 font-sans text-xs text-text-secondary">{proposal.title}</span>
        {shown.map((r, i) => (
          <div key={i} className="flex min-h-[26px] items-center gap-2 px-3">
            <span className="block min-w-0 flex-1 truncate font-sans text-xs leading-normal text-text-primary">{r.layer}</span>
            <span className="block max-w-[60%] truncate font-sans text-xs leading-normal text-text-secondary" title={r.change}>
              {r.change}
            </span>
          </div>
        ))}
        {rows.length > 8 && (
          <button type="button" onClick={() => setMore(!more)} className="self-start px-3 font-sans text-xs text-accent-blue-text">
            {more ? "Show fewer" : `Show ${rows.length - 8} more`}
          </button>
        )}
      </div>
      <FileRows proposal={proposal} />
      {flagged && pending && (
        <div className="mx-3 mb-2.5 flex items-start gap-2 rounded-lg bg-accent-amber-glow px-2.5 py-2" data-testid="proposal-risk">
          <span className="mt-0.5 block size-[13px] shrink-0 text-accent-amber">
            <AlertTriangleIcon />
          </span>
          <span className="block font-sans text-xs leading-[1.4] text-text-primary">This change adds code or remote references. Open the flagged files before approving.</span>
        </div>
      )}
      {proposal.status === "conflict" && (
        <div className="mx-3 mb-2.5 flex items-start gap-2 rounded-lg bg-accent-amber-glow px-2.5 py-2">
          <span className="mt-0.5 block size-[13px] shrink-0 text-accent-amber">
            <AlertTriangleIcon />
          </span>
          <span className="block font-sans text-xs leading-[1.4] text-text-primary">
            {proposal.conflicts.map((c) => c.path).join(", ") || "Some files"} changed since the agent started. Nothing was overwritten.
          </span>
        </div>
      )}
      {failed && (
        <div className="mx-3 mb-2.5 flex items-start gap-2 rounded-lg bg-accent-amber-glow px-2.5 py-2" data-testid="proposal-failure">
          <span className="mt-0.5 block size-[13px] shrink-0 text-accent-amber">
            <AlertTriangleIcon />
          </span>
          <span className="block font-sans text-xs leading-[1.4] text-text-primary">
            {rolledBack
              ? "The apply failed and the project was put back as it was. Ask the agent to propose the change again."
              : "The apply stopped part way. Review the project; Roll back restores the revision saved just before the apply and undoes every change made since."}
            {proposal.failure?.error?.message ? ` (${proposal.failure.error.message})` : ""}
          </span>
        </div>
      )}
      {pending ? (
        <CardActions className="px-3 pb-3">
          <Button variant="primary" disabled={busy || proposal.status === "conflict"} onClick={() => onDecide("approve")}>
            Approve
          </Button>
          {onOpenHistory && (
            <Button variant="outline" onClick={() => onOpenHistory(proposal)}>
              Open in History
            </Button>
          )}
          <Button variant="ghost" disabled={busy} onClick={() => onDecide("reject")}>
            Discard run
          </Button>
        </CardActions>
      ) : failed && !rolledBack ? (
        <CardActions className="px-3 pb-3">
          {onOpenHistory && (
            <Button variant="outline" onClick={() => onOpenHistory(proposal)}>
              Open in History
            </Button>
          )}
          <Button variant="ghost" disabled={busy} onClick={() => onDecide("revert")}>
            Roll back
          </Button>
        </CardActions>
      ) : proposal.status === "applied" ? (
        <CardActions className="px-3 pb-3">
          {onOpenHistory && (
            <Button variant="outline" onClick={() => onOpenHistory(proposal)}>
              Open in History
            </Button>
          )}
          <Button variant="ghost" disabled={busy} onClick={() => onDecide("revert")}>
            Revert
          </Button>
        </CardActions>
      ) : null}
    </Card>
  );
}

// ------------------------------------------------------------------------------------------- error / usage

export function ErrorRecovery({ error, onRetry, onDismiss }: { error: AgentError; onRetry?: () => void; onDismiss?: () => void }) {
  return (
    <div className="flex items-start gap-2 rounded-lg bg-accent-amber-glow px-2.5 py-2" role="alert" data-testid="error-recovery" data-code={error.code}>
      <span className="mt-0.5 block size-[13px] shrink-0 text-accent-amber">
        <AlertTriangleIcon />
      </span>
      <div className="flex min-w-0 flex-1 flex-col gap-1.5">
        <span className="block font-sans text-xs leading-[1.4] text-text-primary">{error.message}</span>
        {error.fix && <span className="block font-sans text-[11px] leading-[1.4] text-text-secondary">{error.fix}</span>}
        <div className="flex items-center gap-2">
          {error.retryable && onRetry && (
            <Button variant="outline" onClick={onRetry} className="h-7 gap-1.5">
              <span className="block size-3">
                <RotateIcon />
              </span>
              Retry
            </Button>
          )}
          {onDismiss && (
            <Button variant="ghost" onClick={onDismiss} className="h-7">
              Dismiss
            </Button>
          )}
          <span className="ml-auto font-mono text-[10px] text-text-secondary">{error.code}</span>
        </div>
      </div>
    </div>
  );
}

/** Context-window use and cost, only as reported by the provider. Renders nothing without data. */
export function UsageIndicator({ usage }: { usage: ThreadState["usage"] }) {
  if (!usage || usage.used == null) return null;
  const pct = usage.size ? Math.min(100, Math.round((usage.used / usage.size) * 100)) : null;
  const k = (n: number) => (n >= 1000 ? `${(n / 1000).toFixed(n >= 10000 ? 0 : 1)}k` : String(n));
  const label = `${k(usage.used)}${usage.size ? ` / ${k(usage.size)}` : ""} tokens${usage.cost ? ` · ${usage.cost.amount.toFixed(2)} ${usage.cost.currency}` : ""}`;
  return (
    <span className="flex items-center gap-1.5 font-sans text-[11px] text-text-secondary" title="Reported by the agent" data-testid="usage">
      {pct != null && (
        <span className="block h-1 w-8 overflow-hidden rounded-full bg-border-strong" aria-hidden>
          <span className="block h-full bg-accent-blue-text" style={{ width: `${pct}%` }} />
        </span>
      )}
      {label}
    </span>
  );
}

// ------------------------------------------------------------------------------------------------ agent turn

export interface ThreadHandlers extends ArtifactActions {
  onPermission(requestId: string, optionId: string | null): void;
  /** `digest` is the content digest shown on the card (required by the host to approve). */
  onProposal(id: string, action: "approve" | "reject" | "revert", digest?: string): void;
  onOpenHistory?: (p: Proposal) => void;
  onRetry?: () => void;
  onDismissError?: () => void;
  onSuggestion?: (text: string) => void;
  mediaUrl(path: string): string;
}

export function AgentTurn({ turn, thread, live, h, suggestions }: { turn: TurnView; thread: ThreadState; live: boolean; h: ThreadHandlers; suggestions?: string[] }) {
  const lastText = useMemo(() => {
    for (let i = turn.items.length - 1; i >= 0; i--) if (turn.items[i]!.type === "text") return i;
    return -1;
  }, [turn.items]);
  const nodes: ReactNode[] = [];
  turn.items.forEach((it, i) => {
    switch (it.type) {
      case "text":
        nodes.push(<StreamingMessage key={i} text={it.text} role={it.role} streaming={live && i === lastText && i === turn.items.length - 1} />);
        break;
      case "permission": {
        const p = thread.permissions[it.requestId];
        if (p) nodes.push(<PermissionRequest key={i} request={p} onAnswer={(o) => h.onPermission(p.requestId, o)} />);
        break;
      }
      case "proposal": {
        const p = thread.proposals[it.id];
        if (p) nodes.push(<RevisionProposal key={i} proposal={p} onDecide={(a) => h.onProposal(p.id, a, p.digest)} onOpenHistory={h.onOpenHistory} />);
        break;
      }
      case "artifact": {
        const a: ArtifactSummary | undefined = thread.artifacts[it.id];
        if (a) nodes.push(<ArtifactCard key={i} artifact={a} actions={h} mediaUrl={h.mediaUrl} />);
        break;
      }
      case "error":
        nodes.push(<ErrorRecovery key={i} error={it.error} onRetry={h.onRetry} />);
        break;
      case "notice":
        nodes.push(
          <p key={i} className="font-sans text-xs leading-[1.4] text-text-secondary">
            {it.text}
          </p>,
        );
        break;
    }
  });
  const showPlan = turn.plan && turn.plan.length > 1 && (live || turn.plan.some((e) => e.status !== "completed"));
  return (
    <div className="flex flex-col gap-2.5" data-testid="agent-turn" data-stop={turn.stopReason ?? ""}>
      <StepsDisclosure turn={turn} />
      {showPlan && <PlanCard entries={turn.plan!} />}
      {nodes}
      {live && turn.items.length === 0 && <span className="font-sans text-xs text-text-secondary">Thinking…</span>}
      {turn.stopReason === "cancelled" && <span className="font-sans text-xs text-text-secondary">Stopped.</span>}
      {!live && suggestions && suggestions.length > 0 && h.onSuggestion && (
        <div className="flex flex-wrap gap-1.5">
          {suggestions.map((s) => (
            <SuggestionChip key={s} onClick={() => h.onSuggestion!(s)}>
              {s}
            </SuggestionChip>
          ))}
        </div>
      )}
    </div>
  );
}

export function ConversationThread({ thread, h, suggestions, empty }: { thread: ThreadState; h: ThreadHandlers; suggestions?: string[]; empty?: ReactNode }) {
  const end = useRef<HTMLDivElement>(null);
  const busy = ["starting", "running", "awaiting_permission", "cancelling"].includes(thread.state);
  useEffect(() => {
    end.current?.scrollIntoView?.({ block: "end" });
  }, [thread.lastSeq]);
  return (
    <div className="flex min-h-0 min-w-0 flex-1 flex-col gap-3.5 overflow-y-auto p-3" data-testid="thread" role="log" aria-label="Agent conversation">
      {thread.turns.length === 0 && empty}
      {thread.turns.map((t, i) => {
        const live = busy && i === thread.turns.length - 1;
        return (
          <div key={t.id} className="flex flex-col gap-3.5">
            {t.user && <UserTurn text={t.user.text} chips={t.user.chips} />}
            <AgentTurn turn={t} thread={thread} live={live} h={h} suggestions={i === thread.turns.length - 1 ? suggestions : undefined} />
          </div>
        );
      })}
      <div ref={end} />
    </div>
  );
}
