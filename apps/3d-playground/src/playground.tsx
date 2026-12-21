// Engineering playground: the @mosio/ui-3d components wired to real Mosio output and to a live mosio-three scene.
// The frame scrubber here is an engineering control, not a Player.
import { StrictMode, useEffect, useMemo, useRef, useState } from "react";
import { createRoot } from "react-dom/client";
import "./app.css";
import {
  BlenderRenderProgress, GpuCapabilityIndicator, Inspector3DPanel, ObjectTree, PreviewAvailability, RendererSelector,
  RenderQualityControls, RenderSnapshotPanel, rendererOptions, type QualityValue, type RendererKind, type StageInspection,
} from "@mosio/ui-3d";
import { loadAll, type Data } from "./data";

type Mode = "exact" | "live" | "blender";

function App() {
  const [d, setD] = useState<Data | null>(null);
  const [mode, setMode] = useState<Mode>("exact");
  const [fi, setFi] = useState(0);
  const [selected, setSelected] = useState<string | null>("speaker/pcb");
  const [liveStage, setLiveStage] = useState<StageInspection | null>(null);
  const [renderer, setRenderer] = useState<RendererKind>("three-webgl");
  const [quality, setQuality] = useState<QualityValue>({ quality: "final", scale: 1, samples: 16 });
  const [filter, setFilter] = useState("");
  const [snapSel, setSnapSel] = useState<string | null>(null);
  const frame = useRef<HTMLIFrameElement>(null);
  useEffect(() => { loadAll().then(setD); }, []);
  useEffect(() => {
    const on = (e: MessageEvent) => {
      if (e.data?.type === "mosio3d:inspection") setLiveStage(e.data.stages[0]);
      if (e.data?.type === "mosio3d:picked" && e.data.hit) setSelected(e.data.hit.id);
      if (e.data?.type === "mosio:frame" && mode === "live") frame.current?.contentWindow?.postMessage({ type: "mosio3d:inspect" }, "*");
    };
    window.addEventListener("message", on);
    return () => window.removeEventListener("message", on);
  }, [mode]);
  const frames = d?.inspect?.frames ?? [];
  const exact = frames[Math.min(fi, frames.length - 1)];
  const stage = mode === "live" && liveStage ? liveStage : exact?.stages[0];
  const opts = useMemo(() => rendererOptions(d?.caps ?? null), [d]);
  if (!d) return <div className="m3d" style={{ padding: 24, color: "var(--text-secondary)" }}>Loading Mosio output…</div>;
  if (!d.index || !d.inspect) return <div className="m3d" style={{ padding: 24 }}>No data: run scripts/build-3d-ui.sh</div>;
  const size = d.index.size;
  const seekLive = (f: number) => frame.current?.contentWindow?.postMessage({ type: "mosio:seek", frame: f }, "*");
  const pickExact = (e: React.MouseEvent<HTMLDivElement>) => {
    if (!stage) return;
    const r = e.currentTarget.getBoundingClientRect();
    const x = ((e.clientX - r.left) / r.width) * size[0], y = ((e.clientY - r.top) / r.height) * size[1];
    if (mode === "live") { frame.current?.contentWindow?.postMessage({ type: "mosio3d:pick", x, y }, "*"); return; }
    // exact frames: smallest projected box under the cursor (approximate; live mode raycasts)
    const hits = stage.objects.filter((o) => o.screen && "x" in o.screen && o.screen.onscreen && x >= o.screen.x && x <= o.screen.x + o.screen.w && y >= o.screen.y && y <= o.screen.y + o.screen.h && o.type === "Mesh");
    hits.sort((a, b) => ("w" in a.screen! ? a.screen.w * a.screen.h : 0) - ("w" in b.screen! ? b.screen.w * b.screen.h : 0));
    if (hits[0]?.id) setSelected(hits[0].id);
  };
  const sel = stage?.objects.find((o) => o.id === selected);
  const box = sel?.screen && "x" in sel.screen ? sel.screen : null;
  const bf = d.index.blenderFrames;
  return (
    <div className="m3d" style={{ display: "grid", gridTemplateColumns: "248px 1fr 296px", gridTemplateRows: "44px 1fr 260px", height: "100vh", background: "var(--surface-ground)" }}>
      <header style={{ gridColumn: "1 / 4", display: "flex", alignItems: "center", gap: 12, padding: "0 14px", borderBottom: "1px solid var(--border-default)", background: "var(--surface-raised)" }}>
        <span style={{ fontWeight: 600 }}>mosio</span><span className="m3d-sub">3D engineering playground · {d.index.scene} · {size[0]}×{size[1]} · {d.index.fps} fps</span>
        <span style={{ flex: 1 }} />
        <div className="m3d-seg" style={{ width: 300 }}>
          {(["exact", "live", "blender"] as Mode[]).map((m) => <button key={m} aria-pressed={mode === m} disabled={m === "live" && !d.index!.live} onClick={() => setMode(m)}>{m === "exact" ? "Exact frames" : m === "live" ? "Live 3D" : "Blender render"}</button>)}
        </div>
        <GpuCapabilityIndicator caps={d.caps} compact />
      </header>
      <aside style={{ borderRight: "1px solid var(--border-default)", background: "var(--surface-raised)", display: "flex", flexDirection: "column", minHeight: 0 }}>
        <div style={{ padding: "10px 12px", borderBottom: "1px solid var(--border-default)" }}>
          <input placeholder="Filter objects" value={filter} onChange={(e) => setFilter(e.target.value)} className="m3d-box" style={{ width: "100%", color: "var(--text-primary)", font: "inherit", outline: "none" }} />
        </div>
        <div style={{ overflow: "auto", padding: "4px 6px", flex: 1 }}>{stage && <ObjectTree objects={stage.objects} selected={selected} onSelect={setSelected} filter={filter} />}</div>
      </aside>
      <main style={{ display: "flex", flexDirection: "column", minHeight: 0, minWidth: 0 }}>
        <div style={{ flex: 1, display: "grid", placeItems: "center", padding: 16, minHeight: 0 }}>
          <div onClick={pickExact} style={{ position: "relative", width: "100%", maxWidth: `calc((100vh - 400px) * ${size[0] / size[1]})`, aspectRatio: `${size[0]} / ${size[1]}`, background: "var(--scene-ground)", borderRadius: 8, overflow: "hidden", cursor: "crosshair" }}>
            {mode === "exact" && exact && <img src={d.index.exactFrames.find((x) => x.frame === exact.frame)?.src} style={{ width: "100%", height: "100%", display: "block" }} alt={`frame ${exact.frame}`} />}
            {mode === "live" && d.index.live && <iframe ref={frame} src={d.index.live} title="live 3D" style={{ width: size[0], height: size[1], border: 0, transform: "scale(var(--k))", transformOrigin: "0 0", position: "absolute", inset: 0, pointerEvents: "none" }} onLoad={(e) => { const k = (e.currentTarget.parentElement!.clientWidth / size[0]).toFixed(4); e.currentTarget.style.setProperty("--k", k); }} />}
            {mode === "blender" && (bf.length ? <img src={bf[Math.min(fi, bf.length - 1)]?.src} style={{ width: "100%", height: "100%", display: "block" }} alt="blender frame" /> : <div style={{ position: "absolute", inset: 0, display: "grid", placeItems: "center" }}><PreviewAvailability mode="unavailable" /></div>)}
            {mode !== "blender" && box && box.onscreen && (
              <div style={{ position: "absolute", left: `${(box.x / size[0]) * 100}%`, top: `${(box.y / size[1]) * 100}%`, width: `${(box.w / size[0]) * 100}%`, height: `${(box.h / size[1]) * 100}%`, border: "1.5px dashed var(--accent-blue)", background: "var(--accent-blue-glow)", pointerEvents: "none" }}>
                <span style={{ position: "absolute", top: -22, left: -1, background: "var(--accent-blue)", color: "#fff", fontSize: 11, padding: "2px 6px", borderRadius: 4, whiteSpace: "nowrap" }}>{selected}</span>
              </div>
            )}
          </div>
        </div>
        <div style={{ display: "flex", alignItems: "center", gap: 12, padding: "8px 16px", borderTop: "1px solid var(--border-default)" }}>
          <span className="m3d-sub">engineering scrubber</span>
          <input type="range" min={0} max={Math.max(0, (mode === "blender" ? bf.length : frames.length) - 1)} value={fi} onChange={(e) => { const v = +e.target.value; setFi(v); if (mode === "live") seekLive(frames[v]?.frame ?? 0); }} style={{ flex: 1, accentColor: "var(--accent-blue)" }} />
          <span className="m3d-value">{mode === "blender" ? `frame ${bf[Math.min(fi, bf.length - 1)]?.frame ?? "—"}` : `frame ${exact?.frame ?? 0} · ${exact?.render_ms.toFixed(0)} ms`}</span>
          <span className={`m3d-tag ${mode === "exact" ? "info" : mode === "live" ? "ok" : "warn"}`}>{mode === "exact" ? "exact = export" : mode === "live" ? "live, approximate" : "cached render"}</span>
        </div>
      </main>
      <div style={{ gridRow: "2 / 4", gridColumn: 3, minHeight: 0 }}>
        {mode === "blender" && d.snapshot ? <RenderSnapshotPanel snap={d.snapshot} selected={snapSel} onSelect={setSnapSel} /> : stage && <Inspector3DPanel stage={stage} selected={selected} onAskAgent={(id) => alert(`Agent request: change ${id}`)} />}
      </div>
      <section style={{ gridColumn: "1 / 3", display: "grid", gridTemplateColumns: "300px 260px 1fr", gap: 14, padding: 14, borderTop: "1px solid var(--border-default)", overflow: "auto", background: "var(--surface-raised)" }}>
        <RendererSelector options={opts} value={renderer} onChange={setRenderer} />
        <RenderQualityControls value={quality} onChange={setQuality} engine={renderer === "blender-cycles" ? "cycles" : renderer === "blender-eevee" ? "eevee" : "three"} size={size} />
        <div style={{ display: "flex", gap: 14, flexWrap: "wrap", alignItems: "flex-start" }}>
          {d.index.progress.map((p) => <BlenderRenderProgress key={p.id + p.quality} p={p} />)}
        </div>
      </section>
    </div>
  );
}

createRoot(document.getElementById("root")!).render(<StrictMode><App /></StrictMode>);
