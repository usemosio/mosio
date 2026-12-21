/**
 * Agent Runtime Playground (engineering, not the Studio). Inspect what the Agent Host does:
 * the `mosio.agent.event/1` journal, raw ACP traffic, provider discovery, tool contracts, permissions, and the
 * visual context sent with prompts. Live mode: `?token=<host token>` (the dev server proxies /api to
 * MOSIO_AGENT_HOST); without a token it runs the in-browser deterministic host.
 */
import "./index.css";
import { type AgentEvent, type AgentHost, HttpAgentHost, type ProviderInfo, type SessionMeta, type VisualContext, createMockHost } from "@mosio/agent-protocol";
import { AgentPanel, createStaticContext } from "@mosio/agent-react";
import { StrictMode, useEffect, useMemo, useRef, useState } from "react";
import { createRoot } from "react-dom/client";

const token = new URLSearchParams(location.search).get("token");

function makeHost(): AgentHost {
  return token ? new HttpAgentHost({ baseUrl: location.origin, token }) : createMockHost({ stepMs: 60 });
}

const SAMPLE: VisualContext = {
  fps: 30,
  selection: {
    schema: "mosio.selection/1",
    composition_id: "hook",
    element_id: "hook/kicker",
    frame: 45,
    scene_frame: 45,
    bounding_box: { x: 96, y: 820, width: 640, height: 60 },
    source_reference: { file: "scenes/01-hook.html", element_id: "hook/kicker", confidence: "attribute" },
    mapping: "element",
    preview: { provider: "live-html", exact: false },
  },
};

type Tab = "events" | "protocol" | "providers" | "tools" | "context";

function Json({ v }: { v: unknown }) {
  return <pre className="font-mono text-[11px] leading-[1.45] whitespace-pre-wrap break-all text-text-primary">{JSON.stringify(v, null, 2)}</pre>;
}

function Events({ host, sessionId }: { host: AgentHost; sessionId: string }) {
  const [events, setEvents] = useState<AgentEvent[]>([]);
  const [filter, setFilter] = useState("");
  const [open, setOpen] = useState<number | null>(null);
  useEffect(() => {
    setEvents([]);
    const sub = host.subscribe(sessionId, 0, (e) => setEvents((x) => [...x, e]));
    return () => sub.close();
  }, [host, sessionId]);
  const shown = events.filter((e) => !filter || e.kind.includes(filter));
  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <div className="flex items-center gap-2 border-b border-border-default px-3 py-2">
        <input value={filter} onChange={(e) => setFilter(e.target.value)} placeholder="Filter by kind (e.g. permission)" className="h-7 flex-1 rounded-md border border-border-default bg-surface-card px-2 font-sans text-xs text-text-primary outline-none" />
        <span className="font-mono text-[11px] text-text-secondary" data-testid="event-count">
          {events.length} events · last seq {events.at(-1)?.seq ?? 0}
        </span>
      </div>
      <ol className="min-h-0 flex-1 overflow-y-auto" data-testid="event-log">
        {shown.map((e) => (
          <li key={e.seq} className="border-b border-border-default">
            <button type="button" onClick={() => setOpen(open === e.seq ? null : e.seq)} className="flex w-full items-center gap-3 px-3 py-1 text-left hover:bg-surface-hover">
              <span className="w-10 font-mono text-[11px] text-text-secondary">{e.seq}</span>
              <span className="w-44 truncate font-mono text-[11px] text-accent-blue-text">{e.kind}</span>
              <span className="flex-1 truncate font-mono text-[11px] text-text-secondary">{JSON.stringify(e.data).slice(0, 160)}</span>
            </button>
            {open === e.seq && (
              <div className="bg-surface-ground px-3 py-2">
                <Json v={e} />
              </div>
            )}
          </li>
        ))}
      </ol>
    </div>
  );
}

function Protocol({ host, sessionId }: { host: AgentHost; sessionId: string }) {
  const [msgs, setMsgs] = useState<{ ts_ms: number; dir: string; msg: unknown }[]>([]);
  useEffect(() => {
    let stop = false;
    const tick = async () => {
      const m = (await host.protocol?.(sessionId, 0).catch(() => [])) ?? [];
      if (!stop) setMsgs(m);
    };
    void tick();
    const t = setInterval(tick, 1500);
    return () => {
      stop = true;
      clearInterval(t);
    };
  }, [host, sessionId]);
  if (host.kind === "mock") return <p className="p-3 font-sans text-xs text-text-secondary">ACP traffic exists only with a live host (the in-browser host has no agent process).</p>;
  return (
    <ol className="min-h-0 flex-1 overflow-y-auto" data-testid="protocol-log">
      {msgs.map((m, i) => {
        const msg = m.msg as { method?: string; id?: unknown; result?: unknown; error?: unknown };
        return (
          <li key={i} className="border-b border-border-default px-3 py-1">
            <details>
              <summary className="cursor-pointer font-mono text-[11px] text-text-secondary">
                <span className={m.dir === "out" ? "text-accent-blue-text" : "text-accent-amber"}>{m.dir === "out" ? "→ agent" : "← agent"}</span> {msg.method ?? (msg.error ? "error" : "result")} {msg.id != null ? `#${String(msg.id)}` : ""}
              </summary>
              <Json v={m.msg} />
            </details>
          </li>
        );
      })}
    </ol>
  );
}

function Providers({ host }: { host: AgentHost }) {
  const [p, setP] = useState<ProviderInfo[]>([]);
  useEffect(() => {
    void host.providers().then(setP);
  }, [host]);
  return (
    <table className="w-full font-sans text-xs" data-testid="providers">
      <thead className="text-left text-text-secondary">
        <tr>
          {["Provider", "Available", "Credentials", "Auth", "Licence"].map((h) => (
            <th key={h} className="border-b border-border-default px-3 py-1.5 font-normal">
              {h}
            </th>
          ))}
        </tr>
      </thead>
      <tbody>
        {p.map((x) => (
          <tr key={x.id} className="align-top text-text-primary">
            <td className="border-b border-border-default px-3 py-1.5">
              {x.name}
              {x.test_only ? " (test)" : ""}
            </td>
            <td className="border-b border-border-default px-3 py-1.5">{x.available ? "yes" : (x.unavailable_reason ?? "no")}</td>
            <td className="border-b border-border-default px-3 py-1.5">{x.credentials_required ? (x.credentials_present.length ? x.credentials_present.join(", ") : "missing") : "none needed"}</td>
            <td className="border-b border-border-default px-3 py-1.5 text-text-secondary">{x.auth}</td>
            <td className="border-b border-border-default px-3 py-1.5 text-text-secondary">{x.license}</td>
          </tr>
        ))}
      </tbody>
    </table>
  );
}

function Tools() {
  const [t, setT] = useState<unknown>(null);
  useEffect(() => {
    if (!token) return;
    void fetch("/api/tools", { headers: { Authorization: `Bearer ${token}` } })
      .then((r) => r.json())
      .then(setT);
  }, []);
  if (!token) return <p className="p-3 font-sans text-xs text-text-secondary">Tool contracts come from a live host (GET /api/tools).</p>;
  const tools = (t as { tools?: { name: string; class: string; core_command: string | null; description: string }[] })?.tools ?? [];
  return (
    <table className="w-full font-sans text-xs" data-testid="tools">
      <tbody>
        {tools.map((x) => (
          <tr key={x.name} className="align-top">
            <td className="border-b border-border-default px-3 py-1.5 font-mono text-accent-blue-text">{x.name}</td>
            <td className="border-b border-border-default px-3 py-1.5 text-text-secondary">{x.class}</td>
            <td className="border-b border-border-default px-3 py-1.5 font-mono text-text-secondary">{x.core_command ? `mosio ${x.core_command}` : "host"}</td>
            <td className="border-b border-border-default px-3 py-1.5 text-text-primary">{x.description}</td>
          </tr>
        ))}
      </tbody>
    </table>
  );
}

function ContextEditor({ value, onChange }: { value: VisualContext | null; onChange: (c: VisualContext | null) => void }) {
  const [text, setText] = useState(JSON.stringify(value ?? SAMPLE, null, 2));
  const [err, setErr] = useState<string | null>(null);
  return (
    <div className="flex min-h-0 flex-1 flex-col gap-2 p-3">
      <p className="font-sans text-xs text-text-secondary">Stand-in for the Player: this mosio.selection/1 payload is attached to the next message (the host validates it again).</p>
      <textarea value={text} onChange={(e) => setText(e.target.value)} className="min-h-0 flex-1 rounded-lg border border-border-default bg-surface-card p-2 font-mono text-[11px] text-text-primary outline-none" spellCheck={false} />
      <div className="flex items-center gap-2">
        <button
          type="button"
          className="h-[30px] rounded-lg bg-accent-blue px-3 font-sans text-xs font-semibold text-text-on-accent"
          onClick={() => {
            try {
              onChange(JSON.parse(text) as VisualContext);
              setErr(null);
            } catch (e) {
              setErr(String(e));
            }
          }}
        >
          Attach
        </button>
        <button type="button" className="h-[30px] rounded-lg px-2.5 font-sans text-xs text-text-secondary" onClick={() => onChange(null)}>
          Clear
        </button>
        {err && <span className="font-sans text-xs text-accent-amber">{err}</span>}
      </div>
    </div>
  );
}

function App() {
  const host = useMemo(makeHost, []);
  const [sessions, setSessions] = useState<SessionMeta[]>([]);
  const [sid, setSid] = useState<string | null>(null);
  const [tab, setTab] = useState<Tab>("events");
  const [ctxValue, setCtxValue] = useState<VisualContext | null>(null);
  const ctx = useMemo(() => createStaticContext(), []);
  useEffect(() => ctx.set(ctxValue), [ctx, ctxValue]);
  const reload = () => void host.listSessions().then(setSessions);
  useEffect(reload, [host, sid]);
  const created = useRef(false);
  useEffect(() => {
    if (sid || sessions.length || created.current) return;
    created.current = true;
    void host.listSessions().then((l) => (l[0] ? setSid(l[0].id) : host.createSession("mock", "Playground").then((s) => setSid(s.id))));
  }, [host, sid, sessions.length]);
  useEffect(() => {
    if (!sid && sessions[0]) setSid(sessions[0].id);
  }, [sid, sessions]);

  return (
    <div className="flex h-full flex-col">
      <header className="flex h-11 shrink-0 items-center gap-3 border-b border-border-default bg-surface-raised px-4">
        <span className="font-display text-sm font-semibold">Agent Runtime Playground</span>
        <span className="rounded-md border border-border-default px-2 font-mono text-[11px] text-text-secondary">{host.kind === "http" ? "live host" : "in-browser mock host"}</span>
        <select value={sid ?? ""} onChange={(e) => setSid(e.target.value)} className="h-7 rounded-md border border-border-default bg-surface-card px-2 font-sans text-xs text-text-primary" aria-label="Session">
          {sessions.map((s) => (
            <option key={s.id} value={s.id}>
              {s.title} · {s.provider} · {s.state}
            </option>
          ))}
        </select>
        <button type="button" onClick={() => void host.createSession("mock", "Playground").then((s) => setSid(s.id))} className="h-7 rounded-md border border-border-strong px-2 font-sans text-xs">
          New mock session
        </button>
        {sid && (
          <button type="button" onClick={() => void host.forkSession(sid).then((s) => setSid(s.id))} className="h-7 rounded-md px-2 font-sans text-xs text-text-secondary hover:text-text-primary">
            Fork
          </button>
        )}
        <span className="ml-auto font-sans text-[11px] text-text-secondary">Try: “change the kicker to "Hi"”, “apply "X"”, “storyboard”, “permission”, “write file”, “slow”, “crash”</span>
      </header>
      <main className="flex min-h-0 flex-1">
        {sid && <AgentPanel host={host} sessionId={sid} onSessionChange={setSid} contextSource={ctx} />}
        <section className="flex min-w-0 flex-1 flex-col bg-surface-ground">
          <nav className="flex h-9 shrink-0 items-center gap-1 border-b border-border-default px-2" aria-label="Inspector">
            {(["events", "protocol", "providers", "tools", "context"] as Tab[]).map((t) => (
              <button key={t} type="button" onClick={() => setTab(t)} aria-pressed={tab === t} className={`h-7 rounded-md px-2.5 font-sans text-xs capitalize ${tab === t ? "bg-surface-hover text-text-primary" : "text-text-secondary"}`}>
                {t}
              </button>
            ))}
          </nav>
          {sid && tab === "events" && <Events host={host} sessionId={sid} />}
          {sid && tab === "protocol" && <Protocol host={host} sessionId={sid} />}
          {tab === "providers" && <Providers host={host} />}
          {tab === "tools" && <Tools />}
          {tab === "context" && <ContextEditor value={ctxValue} onChange={setCtxValue} />}
        </section>
      </main>
    </div>
  );
}

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
