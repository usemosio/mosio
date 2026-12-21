/**
 * Production showcase of the Agent panel. Three workflows from the Wonder "Penguin" Studio artboards:
 * Direct (refinement options), Review (pending changes), Storyboard (approval + asset choice).
 *
 * Runs against the in-browser deterministic host by default. With `?host=live&token=…` it uses a real
 * `mosio-agent serve` behind the dev proxy (`MOSIO_AGENT_HOST`). The middle column is a stand-in for the Studio
 * workspace (the Player, Timeline and Inspector belong to other components).
 */
import "./index.css";
import { type AgentHost, type ArtifactSummary, HttpAgentHost, createMockHost } from "@mosio/agent-protocol";
import { AgentPanel, StoryboardBoard, createStaticContext } from "@mosio/agent-react";
import { StrictMode, useEffect, useMemo, useRef, useState } from "react";
import { createRoot } from "react-dom/client";
import { frame } from "./frames.ts";

type Flow = "direct" | "review" | "storyboard";

const FLOWS: { id: Flow; label: string; prompt: string; context: Parameters<ReturnType<typeof createStaticContext>["set"]>[0]; suggestions?: string[] }[] = [
  {
    id: "direct",
    label: "Direct",
    prompt: "Caption ini ketutup UI Reels. Naikkan semua caption ke dalam safe zone, tapi jangan nabrak kompresor.",
    context: {
      fps: 30,
      selection: { schema: "mosio.selection/1", composition_id: "kompresor", element_id: "kompresor/caption-02", frame: 282, scene_frame: 162, bounding_box: { x: 96, y: 1480, width: 720, height: 160 }, mapping: "element", preview: { provider: "live-html", exact: false } },
    },
  },
  { id: "review", label: "Review", prompt: "Pakai opsi A.", context: null, suggestions: ["Kecilkan grafik 4%", "Biarkan, sudah cukup"] },
  {
    id: "storyboard",
    label: "Storyboard",
    prompt: "Susun storyboard dari script dan referensi, lalu pilih hero shot untuk beat 03.",
    context: { fps: 30, selection: null, attachments: [{ kind: "annotation", label: "Beat 04 · comment", ref: "beats/04" }] },
  },
];

const media: Record<string, string> = {
  "previews/option-a.png": frame({ caption: 0.58 }),
  "previews/option-b.png": frame({ caption: 0.12 }),
  "previews/option-c.png": frame({ caption: 0.54, shrink: true }),
  "previews/beat-1.png": frame({ caption: 0.7, tint: "#2f6feb" }),
  "previews/beat-2.png": frame({ caption: 0.6, tint: "#7c3aed" }),
  "previews/beat-3.png": frame({ caption: 0.5, tint: "#0ea5e9" }),
  "previews/beat-4.png": frame({ caption: 0.45, tint: "#16a34a" }),
  "previews/hero-cutaway.png": frame({ caption: 0.62, tint: "#0ea5e9" }),
  "previews/hero-closeup.png": frame({ caption: 0.3, tint: "#f59e0b" }),
  "previews/hero-outdoor.png": frame({ caption: 0.8, tint: "#16a34a" }),
};

function makeHost(): AgentHost {
  const q = new URLSearchParams(location.search);
  if (q.get("host") === "live" && q.get("token")) return new HttpAgentHost({ baseUrl: location.origin, token: q.get("token")! });
  return createMockHost({ stepMs: Number(q.get("step") ?? 140), media });
}

function Workspace({ flow, host, board }: { flow: Flow; host: AgentHost; board: ArtifactSummary | null }) {
  if (flow === "storyboard" && board) {
    return (
      <div className="h-full overflow-y-auto p-6">
        <StoryboardBoard
          artifact={board}
          mediaUrl={(p) => host.mediaUrl(p)}
          actions={{
            onApproveArtifact: (id, v) => void host.decideArtifact(id, "approve", { version: v }),
            onRejectArtifact: (id) => void host.decideArtifact(id, "reject"),
            onSelectOption: (id, o) => void host.decideArtifact(id, "select", { option: o }),
            onEditArtifact: (a, d) => void host.editArtifact(a.id, a.version, d),
          }}
        />
      </div>
    );
  }
  return (
    <div className="flex h-full flex-col items-center justify-center gap-3 p-6">
      <div className="relative h-[70%] max-h-[640px] aspect-[9/16] overflow-hidden rounded-md shadow-[0_0_0_1px_var(--color-border-strong),0_12px_40px_var(--color-effect-drop-shadow)]">
        <img src={frame({ caption: 0.78 })} alt="Program frame (stand-in)" className="absolute inset-0 size-full object-cover" />
        {flow === "direct" && <div className="absolute border-[1.5px] border-accent-blue" style={{ left: "8.9%", top: "77%", width: "66.7%", height: "8.3%" }} />}
      </div>
      <p className="max-w-sm text-center font-sans text-xs text-text-secondary">Workspace stand-in. In Studio this is the SDK Player; the agent panel reads its selection through a PlayerContextSource.</p>
    </div>
  );
}

function App() {
  const host = useMemo(makeHost, []);
  const [flow, setFlow] = useState<Flow>((new URLSearchParams(location.search).get("flow") as Flow) || "direct");
  const [sessions, setSessions] = useState<Partial<Record<Flow, string>>>({});
  const [board, setBoard] = useState<ArtifactSummary | null>(null);
  const ctx = useMemo(() => createStaticContext(), []);
  const [collapsed, setCollapsed] = useState(false);
  const [notice, setNotice] = useState<string | null>(null);
  const started = useRef(new Set<Flow>());
  const f = FLOWS.find((x) => x.id === flow)!;

  useEffect(() => {
    ctx.set(f.context ?? null);
    if (started.current.has(flow) || host.kind !== "mock") return;
    started.current.add(flow);
    // Each workflow gets its own session, primed with the prompt from the design.
    void (async () => {
      const s = await host.createSession("mock", f.label);
      setSessions((m) => ({ ...m, [flow]: s.id }));
      await host.prompt(s.id, f.prompt, f.context ?? undefined);
    })();
  }, [flow, host, ctx, f]);

  useEffect(() => {
    const id = sessions[flow];
    if (!id || flow !== "storyboard") return;
    const sub = host.subscribe(id, 0, (e) => {
      if ((e.kind === "artifact.created" || e.kind === "artifact.updated") && (e.data as { kind?: string }).kind === "storyboard") setBoard(e.data as unknown as ArtifactSummary);
    });
    return () => sub.close();
  }, [flow, sessions, host]);

  return (
    <div className="flex h-full flex-col">
      <header className="flex h-11 shrink-0 items-center gap-4 border-b border-border-default bg-surface-raised px-4">
        <span className="font-display text-sm font-semibold text-text-primary">Mosio</span>
        <nav className="flex h-[30px] items-center rounded-lg border border-border-default p-0.5" aria-label="Workflow">
          {FLOWS.map((x) => (
            <button key={x.id} type="button" onClick={() => setFlow(x.id)} aria-pressed={flow === x.id} className={`h-[24px] rounded-md px-3 font-sans text-xs ${flow === x.id ? "bg-accent-blue text-text-on-accent" : "text-text-secondary hover:text-text-primary"}`}>
              {x.label}
            </button>
          ))}
        </nav>
        <span className="ml-auto font-sans text-[11px] text-text-secondary">{host.kind === "mock" ? "Deterministic demo host" : "Live Agent Host"}</span>
      </header>
      <main className="flex min-h-0 flex-1">
        {collapsed ? (
          <button type="button" aria-label="Expand agent panel" onClick={() => setCollapsed(false)} className="flex w-11 shrink-0 items-start justify-center border-r border-border-default bg-surface-raised pt-3 font-sans text-xs text-text-secondary hover:text-text-primary">
            »
          </button>
        ) : host.kind === "mock" ? (
          sessions[flow] && (
            <AgentPanel
              key={flow}
              host={host}
              sessionId={sessions[flow]!}
              contextSource={ctx}
              suggestions={f.suggestions}
              onCollapse={() => setCollapsed(true)}
              onOpenArtifact={() => setFlow("storyboard")}
              onPreviewOption={(_, o) => setNotice(`Previewing option ${o} in the player.`)}
              onOpenHistory={(p) => setNotice(`History would open at revision ${p.revision.slice(0, 7)}.`)}
            />
          )
        ) : (
          <AgentPanel host={host} defaultProvider="mock" contextSource={ctx} suggestions={f.suggestions} onCollapse={() => setCollapsed(true)} />
        )}
        <section className="relative min-w-0 flex-1 bg-surface-ground" aria-label="Workspace">
          <Workspace flow={flow} host={host} board={board} />
          {notice && (
            <div role="status" className="absolute bottom-4 left-1/2 -translate-x-1/2 rounded-lg border border-border-strong bg-surface-card px-3 py-2 font-sans text-xs text-text-primary" onClick={() => setNotice(null)}>
              {notice}
            </div>
          )}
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
