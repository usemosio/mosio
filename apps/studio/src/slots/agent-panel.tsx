/**
 * The Studio Agent panel slot: @mosio/agent-react AgentPanel over a running `mosio-agent serve`, reached through the
 * Studio host's loopback proxy (server/agent-proxy.ts). Chat, streaming turns, tool activity, proposal cards with
 * diff and approve/reject (the host only applies the digest the reviewer saw), the Player selection as context,
 * a "Looked at N frames" contact sheet from the Player, and "Open in History" → openRevision. When no host runs
 * for the project it says so and shows the command that starts one; it never invents agent output.
 */
import { AgentPanel, createStaticContext } from "@mosio/agent-react";
import { HttpAgentHost, type ProviderInfo } from "@mosio/agent-protocol";
import { Button, Callout, Card, CardBody, CardHeader, IconButton, PanelHeader, Tag } from "@mosio/ui";
import { ArrowsChevronsLeft, MediaCode } from "@mosio/ui/icons";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { AGENT_PREFIX, type AgentStatus } from "../state/agent-api.ts";
import { HOST_TOKEN_HEADER } from "../state/host-api.ts";
import { hostTokenFromPage } from "../state/host-client.ts";
import { useStudio, useStudioContext } from "../state/react.ts";
import { SlotBoundary } from "./boundary.tsx";
import { contextLine, framesLabel, hostView, pickProvider, revisionOfProposal, visualContextOf, withDecisionHook } from "./agent-logic.ts";
import type { AgentPanelSlotProps } from "./types.ts";

const POLL_MS = 2500;
const SHEET_FRAMES = 8;

/** is a host running for this project? polls while it is not, so starting `mosio-agent serve` later just works */
function useHostStatus(projectId: string, token: string | null) {
  const [status, setStatus] = useState<AgentStatus | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [tick, setTick] = useState(0);
  useEffect(() => {
    if (!token) {
      setError("this Studio was opened without its host (no API token on the page), so it cannot reach an agent host");
      return;
    }
    let live = true;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const run = async () => {
      try {
        const r = await fetch(`${AGENT_PREFIX}/status?project=${encodeURIComponent(projectId)}`, { headers: { [HOST_TOKEN_HEADER]: token } });
        const j = (await r.json()) as AgentStatus & { code?: string };
        if (!live) return;
        if (!r.ok) throw new Error(`${j.code ?? r.status}`);
        setError(null);
        setStatus(j);
        if (!j.running) timer = setTimeout(run, POLL_MS);
      } catch (e) {
        if (!live) return;
        setError(`the Studio host did not answer the agent status request (${e instanceof Error ? e.message : String(e)})`);
        timer = setTimeout(run, POLL_MS);
      }
    };
    setStatus(null);
    void run();
    return () => {
      live = false;
      if (timer) clearTimeout(timer);
    };
  }, [projectId, token, tick]);
  return { status, error, recheck: useCallback(() => setTick((t) => t + 1), []) };
}

function HostDown({ title, message, command, selection, onRetry, onCollapse }: { title: string; message: string; command: string | null; selection: AgentPanelSlotProps["selection"]; onRetry: () => void; onCollapse: () => void }) {
  return (
    <div className="flex h-full flex-col border-r border-border-default bg-surface-raised font-sans" data-testid="panel-agent" data-agent-host="down">
      <PanelHeader
        icon={<span className="flex size-6 items-center justify-center rounded-full border border-accent-blue text-accent-blue-text"><MediaCode size={12} /></span>}
        title="Agent"
        meta={<Tag tone="warning">Not connected</Tag>}
        actions={<IconButton aria-label="Hide agent panel" icon={<ArrowsChevronsLeft size={14} />} onClick={onCollapse} />}
      />
      <div className="flex flex-col gap-3 overflow-y-auto p-3.5" data-testid="agent-host-down">
        {/* plain words first; the technical detail and the start command are one click away */}
        <div className="flex flex-col gap-1">
          <span className="text-[13px] font-medium text-text-primary">The agent is not connected</span>
          <span className="text-xs leading-(--line-height-snug) text-text-secondary">
            The AI agent runs as its own service next to Studio. When it is running, this panel connects by itself. Everything else in Studio works without it.
          </span>
        </div>
        <details className="text-xs text-text-secondary">
          <summary className="cursor-pointer rounded-sm outline-none hover:text-text-primary focus-visible:ring-2 focus-visible:ring-accent-blue-edge">How to start it</summary>
          <div className="mt-2 flex flex-col gap-2">
            <Callout tone="warning">
              <span className="font-medium">{title}.</span> {message}
            </Callout>
            {command && (
              <Card>
                <CardHeader title="Run" kind="shell" />
                <CardBody>
                  <code className="block font-mono text-[11px] leading-normal break-all whitespace-pre-wrap text-text-primary" data-testid="agent-host-command">{command}</code>
                </CardBody>
              </Card>
            )}
          </div>
        </details>
        <span className="text-xs text-text-secondary" data-testid="agent-context">
          {selection ? <>Will attach: <span className="text-text-primary">{contextLine(selection)}</span></> : "Select an element in the Player to attach it to your request."}
        </span>
        <Button variant="outline" size="sm" className="self-start" onClick={onRetry} data-testid="agent-host-retry">
          Check again
        </Button>
      </div>
    </div>
  );
}

/** "Looked at N frames": the Player's contact sheet of the current project, on demand */
function ContactSheet({ contactSheet }: { contactSheet: AgentPanelSlotProps["contactSheet"] }) {
  const [sheet, setSheet] = useState<{ url: string; frames: number[] } | null>(null);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const url = useRef<string | null>(null);
  useEffect(() => () => void (url.current && URL.revokeObjectURL(url.current)), []);
  const look = async () => {
    setBusy(true);
    setErr(null);
    try {
      const r = await contactSheet(SHEET_FRAMES);
      if (url.current) URL.revokeObjectURL(url.current);
      url.current = URL.createObjectURL(r.sheet);
      setSheet({ url: url.current, frames: r.frames });
    } catch (e) {
      setErr(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <div className="flex shrink-0 flex-col gap-2 border-b border-border-default bg-surface-raised px-3 py-2" data-testid="agent-contact-sheet">
      <div className="flex items-center gap-2">
        <span className="flex-1 text-xs text-text-secondary" data-testid="agent-frames-label">{sheet ? framesLabel(sheet.frames.length) : "Frames from the Player"}</span>
        <Button variant="outline" size="sm" disabled={busy} onClick={() => void look()} data-testid="agent-contact-sheet-open">
          {busy ? "Sampling…" : sheet ? "Refresh" : "Contact sheet"}
        </Button>
      </div>
      {err && <Callout tone="error">{err}</Callout>}
      {sheet && (
        <>
          <img src={sheet.url} alt={framesLabel(sheet.frames.length)} className="w-full rounded-md border border-border-default" data-testid="agent-contact-sheet-img" />
          <span className="font-mono text-[11px] text-text-secondary">frames {sheet.frames.join(" · ")}</span>
        </>
      )}
    </div>
  );
}

function AgentSlotBody({ selection, contactSheet, openRevision, projectId }: AgentPanelSlotProps) {
  const { controller, player, workspace } = useStudioContext();
  const token = useMemo(() => hostTokenFromPage(), []);
  const { status, error, recheck } = useHostStatus(projectId, token);
  const view = hostView(status, error);
  const collapse = useCallback(() => workspace.current?.toggle("agent"), [workspace]);

  // the Studio host proxies the agent host under the same origin; the page's token is the Studio token
  const host = useMemo(() => {
    if (!token || view.kind !== "running") return null;
    const base = new HttpAgentHost({ baseUrl: `${location.origin}${AGENT_PREFIX}`, token });
    // an approved (or reverted) proposal changed the project outside the Studio's own bridge: refresh the history and the Player
    return withDecisionHook(base, () => {
      void controller.refresh().then(() => controller.runtime && player.load({ runtime: controller.runtime, projectId, revisionId: null })).catch(() => undefined);
    });
  }, [token, view.kind, controller, player, projectId]);

  const [providers, setProviders] = useState<ProviderInfo[] | null>(null);
  useEffect(() => {
    setProviders(null);
    host?.providers().then(setProviders).catch(() => setProviders([]));
  }, [host]);
  const preferred = useMemo(() => new URLSearchParams(location.search).get("agentProvider"), []);

  const ctx = useMemo(() => createStaticContext(), []);
  const fps = useStudioFps();
  useEffect(() => ctx.set(selection ? visualContextOf(selection, fps) : null), [ctx, selection, fps]);

  if (view.kind === "checking")
    return (
      <div className="flex h-full flex-col border-r border-border-default bg-surface-raised p-3.5 text-xs text-text-secondary" data-testid="panel-agent" data-agent-host="checking">
        Looking for the agent host…
      </div>
    );
  if (view.kind === "down") return <HostDown title={view.title} message={view.message} command={view.command} selection={selection} onRetry={recheck} onCollapse={collapse} />;
  if (!host || !providers) return <div className="p-3.5 text-xs text-text-secondary" data-testid="panel-agent" data-agent-host="connecting">Connecting to the agent host…</div>;
  return (
    <div className="flex h-full min-h-0 flex-col" data-testid="panel-agent" data-agent-host="running">
      <ContactSheet contactSheet={contactSheet} />
      <AgentPanel
        className="w-full min-h-0 flex-1"
        host={host}
        contextSource={ctx}
        defaultProvider={pickProvider(providers, preferred)}
        onOpenHistory={(p) => {
          const r = revisionOfProposal(p);
          if (r) openRevision(r);
        }}
        onCollapse={collapse}
      />
    </div>
  );
}

function useStudioFps(): number | null {
  const rate = useStudio((s) => s.project?.snapshot?.composition.rate ?? null);
  return rate ? rate.num / rate.den : null;
}

export function AgentPanelSlot(props: AgentPanelSlotProps) {
  return (
    <SlotBoundary name="Agent" resetKey={props.projectId}>
      <AgentSlotBody {...props} />
    </SlotBoundary>
  );
}
