/**
 * AgentPanel: the Studio's left Agent panel (Wonder "Penguin" › Studio Master Direct/Review/Storyboard › Agent
 * Panel, 336 px). Embeddable in Studio (pass the host and a Player context source) or standalone.
 * The header's model pill opens the SessionSwitcher (sessions and providers): the design has no session switcher,
 * so it reuses the pill rather than adding chrome.
 */
import type { AgentHost, ArtifactSummary, ContextChip as Chip, ProviderInfo, Proposal, SessionMeta, VisualContext } from "@mosio/agent-protocol";
import { statusOf } from "@mosio/agent-protocol";
import { type KeyboardEvent, type ReactNode, useCallback, useEffect, useId, useRef, useState } from "react";
import { cn } from "../cn.ts";
import { useAgentSession, useSessions } from "../hooks.ts";
import { ArrowUpIcon, ChevronDownIcon, ChevronsLeftIcon, CodeIcon, PlusIcon, SquareIcon } from "../icons.tsx";
import type { PlayerContextSource } from "../player-context.ts";
import { ContextChip, Dot } from "./primitives.tsx";
import { ConversationThread, ErrorRecovery, type ThreadHandlers, UsageIndicator } from "./thread.tsx";

// ------------------------------------------------------------------------------------------- session switcher

export function SessionSwitcher({
  label,
  sessions,
  providers,
  currentId,
  onSelect,
  onCreate,
  onFork,
}: {
  label: string;
  sessions: SessionMeta[];
  providers: ProviderInfo[];
  currentId: string | null;
  onSelect: (id: string) => void;
  onCreate: (provider: string) => void;
  onFork?: (id: string) => void;
}) {
  const [open, setOpen] = useState(false);
  const ref = useRef<HTMLDivElement>(null);
  const listId = useId();
  useEffect(() => {
    if (!open) return;
    const close = (e: MouseEvent) => !ref.current?.contains(e.target as Node) && setOpen(false);
    document.addEventListener("mousedown", close);
    return () => document.removeEventListener("mousedown", close);
  }, [open]);
  return (
    <div ref={ref} className="relative min-w-0">
      <button
        type="button"
        aria-haspopup="listbox"
        aria-expanded={open}
        aria-controls={listId}
        onClick={() => setOpen(!open)}
        onKeyDown={(e) => e.key === "Escape" && setOpen(false)}
        className="flex h-6 max-w-[132px] items-center gap-1 rounded-md border border-border-default px-2 hover:bg-surface-hover"
        data-testid="session-switcher"
      >
        <span className="block truncate font-sans text-xs leading-normal text-text-secondary">{label}</span>
        <span className="block size-[11px] shrink-0 text-text-secondary">
          <ChevronDownIcon />
        </span>
      </button>
      {open && (
        <div id={listId} role="listbox" aria-label="Sessions" className="absolute top-7 left-0 z-20 flex w-[260px] flex-col overflow-clip rounded-xl border border-border-strong bg-surface-card shadow-[0_8px_24px_var(--color-effect-drop-shadow)]">
          <div className="max-h-64 overflow-y-auto py-1">
            {sessions.length === 0 && <div className="px-3 py-2 font-sans text-xs text-text-secondary">No sessions yet</div>}
            {sessions.map((s) => (
              <div key={s.id} role="option" aria-selected={s.id === currentId} className={cn("group flex min-h-[34px] items-center gap-2 px-3", s.id === currentId && "bg-surface-hover")}>
                <button
                  type="button"
                  className="flex min-w-0 flex-1 flex-col text-left"
                  onClick={() => {
                    onSelect(s.id);
                    setOpen(false);
                  }}
                >
                  <span className="block truncate font-sans text-xs text-text-primary">{s.title}</span>
                  <span className="block truncate font-sans text-[11px] text-text-secondary">
                    {s.provider} · {s.state}
                    {s.forked_from ? " · fork" : ""}
                  </span>
                </button>
                {onFork && (
                  <button type="button" className="invisible font-sans text-[11px] text-accent-blue-text group-hover:visible" onClick={() => onFork(s.id)}>
                    Fork
                  </button>
                )}
              </div>
            ))}
          </div>
          <div className="flex flex-col border-t border-border-default py-1">
            {providers.map((p) => (
              <button
                key={p.id}
                type="button"
                disabled={!p.available}
                title={p.unavailable_reason ?? p.auth}
                onClick={() => {
                  onCreate(p.id);
                  setOpen(false);
                }}
                className="flex h-8 items-center gap-2 px-3 text-left hover:bg-surface-hover disabled:opacity-40"
              >
                <span className="block size-3 text-accent-blue-text">
                  <PlusIcon />
                </span>
                <span className="flex-1 truncate font-sans text-xs text-text-primary">New · {p.name}</span>
              </button>
            ))}
          </div>
        </div>
      )}
    </div>
  );
}

// ------------------------------------------------------------------------------------------------ composer

export function AgentComposer({
  chips,
  onRemoveChip,
  busy,
  disabled,
  onSend,
  onStop,
  hint,
  placeholder = "Direct the agent…",
}: {
  chips: Chip[];
  onRemoveChip?: (i: number) => void;
  busy: boolean;
  disabled?: boolean;
  onSend: (text: string) => void;
  onStop: () => void;
  hint?: string;
  placeholder?: string;
}) {
  const [text, setText] = useState("");
  const ta = useRef<HTMLTextAreaElement>(null);
  const send = () => {
    const t = text.trim();
    if (!t || busy || disabled) return;
    onSend(t);
    setText("");
  };
  const onKey = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
      e.preventDefault();
      send();
    }
  };
  useEffect(() => {
    const el = ta.current;
    if (!el) return;
    el.style.height = "0px";
    el.style.height = `${Math.min(160, Math.max(20, el.scrollHeight))}px`;
  }, [text]);
  return (
    <div className="shrink-0 border-t border-border-default p-3">
      <div className="flex flex-col gap-2 rounded-xl border border-border-strong bg-surface-card p-2.5 focus-within:border-accent-blue-edge">
        {chips.length > 0 && (
          <div className="flex flex-wrap gap-1.5" data-testid="composer-chips">
            {chips.map((c, i) => (
              <ContextChip key={`${c.kind}:${c.label}`} label={c.label} onRemove={onRemoveChip ? () => onRemoveChip(i) : undefined} />
            ))}
          </div>
        )}
        <textarea
          ref={ta}
          rows={1}
          value={text}
          disabled={disabled}
          onChange={(e) => setText(e.target.value)}
          onKeyDown={onKey}
          placeholder={placeholder}
          aria-label="Message the agent"
          className="min-h-5 resize-none bg-transparent font-sans text-[13px] leading-normal text-text-primary outline-none placeholder:text-text-secondary"
        />
        <div className="flex items-center">
          <span className="block flex-1 font-sans text-xs leading-normal text-text-secondary">{hint ?? (chips.length ? "Selection is attached" : "Nothing selected")}</span>
          {busy ? (
            <button type="button" aria-label="Stop" onClick={onStop} className="flex size-7 items-center justify-center rounded-lg border border-border-strong text-text-primary hover:bg-surface-hover" data-testid="stop">
              <span className="block size-3">
                <SquareIcon />
              </span>
            </button>
          ) : (
            <button type="button" aria-label="Send" onClick={send} disabled={!text.trim() || disabled} className="flex size-7 items-center justify-center rounded-lg bg-accent-blue text-text-on-accent disabled:opacity-50" data-testid="send">
              <span className="block size-3.5">
                <ArrowUpIcon />
              </span>
            </button>
          )}
        </div>
      </div>
    </div>
  );
}

// --------------------------------------------------------------------------------------------------- panel

export interface AgentPanelProps {
  host: AgentHost;
  /** Controlled session; when omitted the panel keeps its own (latest session, or creates one with `defaultProvider`). */
  sessionId?: string | null;
  onSessionChange?: (id: string) => void;
  defaultProvider?: string;
  /** Studio Player adapter: selection, frame, annotations, time range. */
  contextSource?: PlayerContextSource;
  suggestions?: string[];
  onOpenArtifact?: (a: ArtifactSummary) => void;
  onPreviewOption?: (a: ArtifactSummary, option: string) => void;
  onOpenHistory?: (p: Proposal) => void;
  onCollapse?: () => void;
  emptyState?: ReactNode;
  className?: string;
}

export function AgentPanel(props: AgentPanelProps) {
  const { host, contextSource } = props;
  const [ownSession, setOwnSession] = useState<string | null>(null);
  const [refresh, setRefresh] = useState(0);
  const { sessions } = useSessions(host, refresh);
  const [providers, setProviders] = useState<ProviderInfo[]>([]);
  const sessionId = props.sessionId !== undefined ? props.sessionId : ownSession;
  const session = useAgentSession(host, sessionId);
  const [context, setContext] = useState<VisualContext | null>(null);
  const [chips, setChips] = useState<Chip[]>([]);

  useEffect(() => {
    host.providers().then(setProviders).catch(() => setProviders([]));
  }, [host]);

  const select = useCallback(
    (id: string) => {
      if (props.sessionId === undefined) setOwnSession(id);
      props.onSessionChange?.(id);
    },
    [props],
  );

  const create = useCallback(
    async (provider: string) => {
      const s = await host.createSession(provider);
      setRefresh((r) => r + 1);
      select(s.id);
    },
    [host, select],
  );

  // Uncontrolled: open the latest session, or create one.
  useEffect(() => {
    if (props.sessionId !== undefined || ownSession) return;
    if (sessions[0]) setOwnSession(sessions[0].id);
    else if (props.defaultProvider) void create(props.defaultProvider);
  }, [sessions, ownSession, props.sessionId, props.defaultProvider, create]);

  useEffect(() => {
    setRefresh((r) => r + 1);
  }, [session.thread.state]);

  useEffect(() => {
    if (!contextSource) return;
    return contextSource.subscribe((c) => {
      setContext(c);
      setChips(contextSource.chips(c));
    });
  }, [contextSource]);

  const status = statusOf(session.thread);
  const current = sessions.find((s) => s.id === sessionId);
  const providerName = providers.find((p) => p.id === current?.provider)?.name ?? session.thread.provider?.title ?? current?.provider ?? "Agent";
  const lastUser = [...session.thread.turns].reverse().find((t) => t.user)?.user?.text;

  const h: ThreadHandlers = {
    mediaUrl: (p) => host.mediaUrl(p),
    onPermission: (rid, o) => void session.answerPermission(rid, o),
    onProposal: (id, a, digest) => void host.decideProposal(id, a, digest).catch(() => undefined),
    onApproveArtifact: (id, v) => void host.decideArtifact(id, "approve", { version: v }).catch(() => undefined),
    onRejectArtifact: (id) => void host.decideArtifact(id, "reject").catch(() => undefined),
    onSelectOption: (id, option) => void host.decideArtifact(id, "select", { option }).catch(() => undefined),
    onEditArtifact: (a, data) => void host.editArtifact(a.id, a.version, data).catch(() => undefined),
    onOpenArtifact: props.onOpenArtifact,
    onPreviewOption: props.onPreviewOption,
    onOpenHistory: props.onOpenHistory,
    onRetry: lastUser ? () => void session.send(lastUser, context ?? undefined) : undefined,
    onSuggestion: (t) => void session.send(t, context ?? undefined),
  };

  return (
    <aside className={cn("relative flex h-full w-[336px] shrink-0 flex-col border-r border-border-default bg-surface-raised font-sans", props.className)} aria-label="Agent" data-testid="agent-panel" data-state={session.thread.state}>
      <header className="flex h-11 shrink-0 items-center gap-2 border-b border-border-default px-3">
        <span className="flex size-[22px] shrink-0 items-center justify-center rounded-full border border-accent-blue">
          <span className="block size-[11px] text-accent-blue-text">
            <CodeIcon />
          </span>
        </span>
        <span className="block font-sans text-sm leading-normal font-semibold text-text-primary">Agent</span>
        <SessionSwitcher
          label={providerName}
          sessions={sessions}
          providers={providers}
          currentId={sessionId}
          onSelect={select}
          onCreate={(p) => void create(p)}
          onFork={(id) => void host.forkSession(id).then((s) => (setRefresh((r) => r + 1), select(s.id)))}
        />
        <span className="block flex-1" />
        <span className="flex items-center gap-[5px]" data-testid="agent-status" data-tone={status.tone}>
          <Dot tone={status.tone} />
          <span className="block font-sans text-xs leading-normal whitespace-nowrap text-text-secondary">{status.text}</span>
        </span>
        {props.onCollapse && (
          <button type="button" aria-label="Collapse agent panel" onClick={props.onCollapse} className="block size-3.5 text-text-secondary hover:text-text-primary">
            <ChevronsLeftIcon />
          </button>
        )}
      </header>
      {session.connection === "reconnecting" && <div className="border-b border-border-default bg-accent-amber-glow px-3 py-1 font-sans text-[11px] text-text-primary">Reconnecting… events will resume where they stopped.</div>}
      <ConversationThread
        thread={session.thread}
        h={h}
        suggestions={props.suggestions}
        empty={props.emptyState ?? <p className="m-auto max-w-[240px] text-center font-sans text-xs leading-[1.5] text-text-secondary">Select something in the player and tell the agent what to change. Changes arrive as proposals you approve.</p>}
      />
      {session.error && (
        <div className="px-3 pb-2">
          <ErrorRecovery error={session.error} onDismiss={session.clearError} />
        </div>
      )}
      <div className="flex justify-end px-3 empty:hidden">
        <UsageIndicator usage={session.thread.usage} />
      </div>
      <AgentComposer
        chips={chips}
        onRemoveChip={(i) => setChips(chips.filter((_, j) => j !== i))}
        busy={session.busy}
        disabled={!sessionId || session.thread.state === "closed"}
        onSend={(t) => void session.send(t, chips.length ? (context ?? undefined) : undefined)}
        onStop={() => void session.cancel()}
      />
      <span aria-hidden className="absolute top-[calc(50%-16px)] right-[-3px] block h-8 w-[5px] rounded-full bg-border-strong" />
    </aside>
  );
}
