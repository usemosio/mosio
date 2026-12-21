/**
 * Engineering playground for the Player (not the Studio). Layout borrows the Studio's frame (Wonder "Mosio Studio
 * Final Direct/Review"): top bar, left panel, Viewer, right inspector, so the Player is exercised in its real
 * surroundings. Everything here is driven through public APIs: @mosio/sdk, @mosio/runtime, @mosio/player(-react).
 */
import { useEffect, useMemo, useState, type ReactNode } from "react";
import { ComparePlayer, type Player, type ProviderKind } from "@mosio/player";
import {
  Button, CompareModeToggle, CompareStage, MarkupTools, MosioPlayer, MosioPlayerProvider, PendingChangesToggle, SafeZoneToggle, SegmentedGroup,
  SegmentedItem, ToolbarLabel, ToolbarSpacer, TooltipProvider, TransportBar, ViewerToolbar, cn, useKeyboard, usePresentedFrame, useRevisionComparison,
  type RevisionLabel,
} from "@mosio/player-react";
import { MosioClient } from "@mosio/sdk";
import { formatShort, type CapabilitiesData, type RevisionInfoData } from "@mosio/protocol";
import { makeRuntime, qs } from "./runtime.ts";

type Tab = "context" | "diagnostics" | "stats";

export function App() {
  const [runtimeKind, setRuntimeKind] = useState(qs.get("runtime") ?? "mock");
  const runtime = useMemo(() => makeRuntime(runtimeKind), [runtimeKind]);
  const sdk = useMemo(() => new MosioClient(runtime), [runtime]);
  const [projects, setProjects] = useState<{ project_id: string; name: string }[]>([]);
  const [projectId, setProjectId] = useState<string | null>(qs.get("project"));
  const [revisions, setRevisions] = useState<RevisionInfoData[]>([]);
  const [revision, setRevision] = useState<string | null>(qs.get("revision"));
  const [caps, setCaps] = useState<CapabilitiesData | null>(null);
  const [connErr, setConnErr] = useState<string | null>(null);
  const [player, setPlayer] = useState<Player | null>(null);
  const [comparing, setComparing] = useState(qs.get("compare") === "1");
  const [tab, setTab] = useState<Tab>("context");

  useEffect(() => {
    setConnErr(null);
    sdk.connect().then(
      async () => {
        setCaps(sdk.capabilities.get());
        const list = await sdk.listProjects();
        setProjects(list);
        setProjectId((p) => p ?? list[0]?.project_id ?? null);
      },
      (e) => setConnErr(String(e?.message ?? e)),
    );
    return () => void sdk.close();
  }, [sdk]);

  useEffect(() => {
    if (!projectId || !sdk.capabilities.supports("revisions.log")) return setRevisions([]);
    void sdk.project(projectId).revisions.log().then(setRevisions, () => setRevisions([]));
  }, [sdk, projectId, caps]);

  useEffect(() => {
    (window as unknown as { __mosio: unknown }).__mosio = { player, runtime, sdk };
  }, [player, runtime, sdk]);

  const project = projects.find((p) => p.project_id === projectId);
  const snapshot = player?.snapshot;
  return (
    <TooltipProvider delay={400}>
      <div className="flex h-full flex-col bg-surface-ground font-sans text-text-primary">
        <header className="flex h-[52px] shrink-0 items-center gap-4 border-b border-border-default px-4">
          <span className="flex items-center gap-2 text-lg font-semibold"><span className="size-2.5 rounded-full bg-accent-blue" />mosio</span>
          <span className="text-[15px]">{project?.name ?? "—"}</span>
          {snapshot && <span className="text-xs text-text-secondary">{snapshot.composition.width}×{snapshot.composition.height} · {snapshot.composition.rate.num / snapshot.composition.rate.den} fps</span>}
          <span className="ml-auto rounded-md border border-accent-amber-edge bg-accent-amber-glow px-2 py-1 text-xs">Player playground · engineering validation, not the Studio</span>
        </header>
        <div className="flex min-h-0 flex-1">
          <aside className="flex w-[300px] shrink-0 flex-col gap-4 overflow-y-auto border-r border-border-default p-4 text-xs">
            <Field label="Runtime">
              <SegmentedGroup value={[runtimeKind]} onValueChange={(v) => v[0] && setRuntimeKind(v[0] as string)}>
                <SegmentedItem value="mock">Mock</SegmentedItem>
                <SegmentedItem value="local">Local Core</SegmentedItem>
              </SegmentedGroup>
              <p className="text-text-secondary">{caps ? `${caps.runtime.name}${caps.runtime.core_commit ? ` @ ${caps.runtime.core_commit.slice(0, 7)}` : ""}` : connErr ? <span className="text-accent-amber">{connErr}</span> : "connecting…"}</p>
            </Field>
            <Field label="Project">
              <select data-testid="project-select" className="h-8 rounded-lg border border-border-default bg-surface-raised px-2" value={projectId ?? ""} onChange={(e) => { setProjectId(e.target.value); setRevision(null); setComparing(false); }}>
                {projects.map((p) => <option key={p.project_id} value={p.project_id}>{p.name}</option>)}
              </select>
            </Field>
            <Field label="Revision">
              <select data-testid="revision-select" className="h-8 rounded-lg border border-border-default bg-surface-raised px-2" value={revision ?? ""} onChange={(e) => setRevision(e.target.value || null)}>
                <option value="">working tree</option>
                {revisions.map((r) => <option key={r.id} value={r.id}>{r.id.slice(0, 10)} · {r.status} · {r.message}</option>)}
              </select>
              <Button variant="outline" size="lg" disabled={revisions.length < 2} onClick={() => setComparing((c) => !c)} data-testid="toggle-compare">{comparing ? "Close comparison" : "Compare last two revisions"}</Button>
            </Field>
            {player && !comparing && <ProviderPanel player={player} />}
            {player && !comparing && projectId && <EditPanel sdk={sdk} projectId={projectId} player={player} />}
          </aside>
          <main className="flex min-w-0 flex-1 flex-col">
            {comparing && projectId && revisions.length >= 2 ? (
              <CompareView runtime={runtime} projectId={projectId} a={revisions[1]!} b={revisions[0]!} />
            ) : (
              <MosioPlayer runtime={runtime} projectId={projectId} revisionId={revision} onPlayer={setPlayer} onCompare={revisions.length >= 2 ? () => setComparing(true) : undefined} />
            )}
          </main>
          <aside className="flex w-[320px] shrink-0 flex-col border-l border-border-default">
            <div className="flex h-11 items-center gap-4 border-b border-border-default px-4 text-[13px]">
              {(["context", "diagnostics", "stats"] as Tab[]).map((t) => (
                <button key={t} onClick={() => setTab(t)} className={cn("h-full border-b-2 capitalize", tab === t ? "border-accent-blue text-text-primary" : "border-transparent text-text-secondary")}>{t}</button>
              ))}
            </div>
            <div className="min-h-0 flex-1 overflow-y-auto p-4 text-xs">
              {player && (
                <MosioPlayerProvider player={player}>
                  {tab === "context" && <ContextPanel p={player} />}
                  {tab === "diagnostics" && <DiagnosticsPanel p={player} caps={caps} />}
                  {tab === "stats" && <StatsPanel p={player} />}
                </MosioPlayerProvider>
              )}
            </div>
          </aside>
        </div>
      </div>
    </TooltipProvider>
  );
}

function Field({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className="flex flex-col gap-1.5">
      <span className="text-[11px] uppercase tracking-wider text-text-secondary">{label}</span>
      {children}
    </div>
  );
}

function ProviderPanel({ player }: { player: Player }) {
  const [kind, setKind] = useState<ProviderKind>(player.providerKind);
  const [err, setErr] = useState<string | null>(null);
  useEffect(() => player.events.on("providerchange", (e) => setKind(e.kind)), [player]);
  const kinds: { k: ProviderKind; l: string }[] = [
    { k: "live-html", l: "Live HTML" },
    { k: "exact-frame", l: "Exact frame" },
    { k: "media-proxy", l: "Proxy media" },
    { k: "final-export", l: "Final export" },
  ];
  return (
    <Field label="Preview provider">
      <div className="grid grid-cols-2 gap-1">
        {kinds.map(({ k, l }) => (
          <Button key={k} data-testid={`provider-${k}`} variant={kind === k ? "strong" : "outline"} size="lg" onClick={() => { setErr(null); void player.setProvider(k).catch((e) => setErr(String(e.message))); }}>{l}</Button>
        ))}
      </div>
      {err && <p className="text-accent-amber" data-testid="provider-error">{err}</p>}
    </Field>
  );
}

function EditPanel({ sdk, projectId, player }: { sdk: MosioClient; projectId: string; player: Player }) {
  const [msg, setMsg] = useState("");
  const canEdit = sdk.capabilities.supports("edit.style");
  const scene = player.snapshot?.scenes.find((s) => s.id === "kompresor");
  return (
    <Field label="Hot reload / edits">
      <Button variant="outline" size="lg" disabled={!canEdit || !scene} data-testid="edit-caption" onClick={() => {
        const y = 1300 + Math.floor(Math.random() * 300);
        const t0 = performance.now();
        const off = player.events.on("reloaded", (r) => { off(); setMsg(`edit → reloaded in ${(performance.now() - t0).toFixed(0)} ms (provider ${r.ms.toFixed(0)} ms)`); });
        sdk.project(projectId).edit.style("kompresor/caption-02", "top", `${y}px`).catch((e) => setMsg(`${e.code}: ${e.message}`));
      }}>Agent edit: move caption-02</Button>
      <Button variant="outline" size="lg" data-testid="reload" onClick={() => void player.reload()}>Hot reload now</Button>
      {msg && <p className="text-text-secondary" data-testid="edit-msg">{msg}</p>}
    </Field>
  );
}

function ContextPanel({ p }: { p: Player }) {
  const [instruction, setInstruction] = useState("Caption ini ketutup UI Reels. Naikkan ke dalam safe zone.");
  const [payload, setPayload] = useState<string>("");
  const [sheet, setSheet] = useState<{ url: string; frames: number[] } | null>(null);
  const [busy, setBusy] = useState(false);
  const frame = usePresentedFrame();
  const rate = p.store.get().rate;
  return (
    <div className="flex flex-col gap-3">
      <div className="rounded-xl border border-border-strong bg-surface-raised p-3">
        <textarea data-testid="instruction" value={instruction} onChange={(e) => setInstruction(e.target.value)} rows={3} className="w-full resize-none bg-transparent text-[13px] outline-none" />
        <div className="mt-2 flex items-center gap-2">
          <Button variant="outline" size="lg" data-testid="set-range" onClick={() => p.setTimeRange({ start: Math.max(0, frame - 45), end: Math.min(p.store.get().totalFrames, frame + 45) })}>Range ±1.5 s</Button>
          <Button variant="primary" size="lg" data-testid="build-context" onClick={() => { try { setPayload(JSON.stringify(p.interaction.context(instruction), null, 2)); } catch (e) { setPayload(String((e as Error).message)); } }}>Build context</Button>
        </div>
      </div>
      <Button variant="outline" size="lg" data-testid="contact-sheet" disabled={busy} onClick={async () => {
        setBusy(true);
        try {
          const r = await p.contactSheet({ count: 8 });
          setSheet({ url: URL.createObjectURL(r.sheet), frames: r.frames });
        } catch (e) { setPayload(String((e as Error).message)); }
        setBusy(false);
      }}>{busy ? "Sampling frames…" : "Contact sheet (8 frames)"}</Button>
      {sheet && (
        <div className="flex flex-col gap-1">
          <img data-testid="contact-sheet-img" src={sheet.url} className="w-full rounded-lg border border-border-default" />
          <span className="text-text-secondary">Looked at {sheet.frames.length} frames: {sheet.frames.map((f) => formatShort(f, rate)).join(", ")}</span>
        </div>
      )}
      {payload && <pre data-testid="context-payload" className="max-h-[420px] overflow-auto rounded-lg border border-border-default bg-surface-raised p-2 font-mono text-[10.5px] leading-snug text-text-secondary">{payload}</pre>}
    </div>
  );
}

function DiagnosticsPanel({ p, caps }: { p: Player; caps: CapabilitiesData | null }) {
  const [, force] = useState(0);
  useEffect(() => p.store.subscribe(() => force((x) => x + 1)), [p]);
  const s = p.store.get();
  return (
    <div className="flex flex-col gap-3">
      <section>
        <h4 className="mb-1 font-medium">Provider · {s.provider}</h4>
        <ul className="grid grid-cols-2 gap-x-2 text-text-secondary">
          {s.capabilities && Object.entries(s.capabilities).filter(([k]) => k !== "limitations").map(([k, v]) => <li key={k}>{k}: <span className="text-text-primary">{String(v)}</span></li>)}
        </ul>
        <ul className="mt-1 list-disc pl-4 text-text-secondary">{s.capabilities?.limitations.map((l) => <li key={l}>{l}</li>)}</ul>
      </section>
      <section>
        <h4 className="mb-1 font-medium">Runtime features</h4>
        <ul className="text-text-secondary">
          {caps && Object.entries(caps.features).map(([k, v]) => <li key={k} className={v.supported ? "" : "text-accent-amber"}>{v.supported ? "✓" : "✗"} {k}{v.note ? ` — ${v.note}` : ""}</li>)}
        </ul>
      </section>
      <section>
        <h4 className="mb-1 font-medium">Composition diagnostics</h4>
        {s.error && <p className="text-accent-amber" data-testid="diag-error">{s.error.code}: {s.error.message}</p>}
        <ul className="text-text-secondary">{s.diagnostics.map((d, i) => <li key={i}>{d.code} {d.sceneId}: {d.message}</li>)}</ul>
      </section>
    </div>
  );
}

function StatsPanel({ p }: { p: Player }) {
  const [, tick] = useState(0);
  useEffect(() => { const t = setInterval(() => tick((x) => x + 1), 500); return () => clearInterval(t); }, []);
  const renders = (globalThis as unknown as { __mosioRenders?: Record<string, number> }).__mosioRenders ?? {};
  const a = p.audioStats;
  const drift = a.drift.length ? (a.drift.reduce((x, y) => x + Math.abs(y), 0) / a.drift.length) * 1000 : null;
  return (
    <div className="flex flex-col gap-2 font-mono text-[11px] text-text-secondary">
      <div>presented {p.stats.presented} · dropped {p.stats.dropped} · last {p.stats.lastPresentMs.toFixed(1)} ms</div>
      <div>reloads {p.store.get().reloads} · last {p.store.get().lastReloadMs?.toFixed(0) ?? "—"} ms</div>
      <div>audio tracks {a.hasAudio ? "yes" : "none"} · mean |drift| {drift?.toFixed(1) ?? "—"} ms · resyncs {a.resyncs}</div>
      <div className="mt-2 text-text-primary">React renders (cumulative)</div>
      {Object.entries(renders).map(([k, v]) => <div key={k}>{k}: {v}</div>)}
    </div>
  );
}

const LABELS: Record<string, string> = { user: "You", agent: "Agent", system: "System", unknown: "—" };
const toLabel = (r: RevisionInfoData): RevisionLabel => ({ version: r.id.slice(0, 10), author: r.author.kind === "agent" ? "Agent" : LABELS[r.author.kind]!, status: r.status });

function CompareView({ runtime, projectId, a, b }: { runtime: ReturnType<typeof makeRuntime>; projectId: string; a: RevisionInfoData; b: RevisionInfoData }) {
  const [host] = useState(() => document.createElement("div"));
  const [compare] = useState(() => new ComparePlayer(host, { mode: "split", provider: (qs.get("cprovider") as ProviderKind) ?? "live-html", player: { overlay: false, padding: 24 } }));
  const { state, setMode } = useRevisionComparison(compare);
  const [pending, setPending] = useState(true);
  useEffect(() => {
    void compare.load({ runtime, projectId, a: a.id, b: b.id });
    (window as unknown as { __mosioCompare: ComparePlayer }).__mosioCompare = compare;
  }, [compare, runtime, projectId, a.id, b.id]);
  // StrictMode-safe: dispose after unmount only (a dev double-mount cancels the pending dispose)
  useEffect(() => {
    const c = compare as ComparePlayer & { __t?: ReturnType<typeof setTimeout> };
    clearTimeout(c.__t);
    return () => {
      c.__t = setTimeout(() => c.dispose(), 0);
    };
  }, [compare]);
  return (
    <MosioPlayerProvider player={compare.a}>
      <CompareKeys />
      <div className="flex h-full min-h-0 flex-col" data-testid="compare-view">
        <ViewerToolbar>
          <MarkupTools />
          <CompareModeToggle value={state?.mode ?? "split"} onChange={setMode} />
          <CompareFrameLabel exact={compare.a.capabilities?.exact ?? false} />
          <ToolbarSpacer />
          <SafeZoneSync compare={compare} />
          <PendingChangesToggle on={pending} onChange={setPending} />
        </ViewerToolbar>
        <CompareStage compare={compare} labels={{ a: toLabel(a), b: toLabel(b) }} showPending={pending} />
        <TransportBar />
        {state?.changes && (
          <div className="flex h-7 items-center gap-2 border-t border-border-default bg-surface-raised px-4 text-[11px] text-text-secondary" data-testid="changed-ranges">
            Changed ranges: {state.changes.changed_ranges.map((r) => `${formatShort(r.start, compare.a.store.get().rate)}→${formatShort(r.end, compare.a.store.get().rate)}`).join(", ") || "none"} · scenes {state.changes.affected_scenes.join(", ")}
            <Button variant="ghost" size="md" onClick={() => compare.nextChange()}>Next change</Button>
          </div>
        )}
      </div>
    </MosioPlayerProvider>
  );
}

function CompareKeys() {
  useKeyboard(true);
  return null;
}

function CompareFrameLabel({ exact }: { exact: boolean }) {
  const f = usePresentedFrame();
  return <ToolbarLabel>Frame {f} · {exact ? "exact" : "live"}</ToolbarLabel>;
}

/** one safe-zone toggle drives both panes */
function SafeZoneSync({ compare }: { compare: ComparePlayer }) {
  useEffect(() => compare.a.store.select((s) => s.safeArea, (v) => compare.b.setSafeArea(v)), [compare]);
  return <SafeZoneToggle />;
}
