// Production component showcase: every @mosio/ui-3d component with real Mosio data, plus its other states.
// State examples that are not from a real run are labelled "state example".
import { StrictMode, useEffect, useState, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import "./app.css";
import {
  AssetCard3D, BlenderRenderProgress, CameraInspector, GpuCapabilityIndicator, Inspector3DPanel, LightingInspector, MaterialInspector,
  ObjectTree, PreviewAvailability, RendererSelector, RenderQualityControls, RenderSnapshotPanel, rendererOptions, TransformInspector,
  type PreviewMode, type RendererKind,
} from "@mosio/ui-3d";
import { loadAll, type Data } from "./data";

function Section({ title, note, children }: { title: string; note: string; children: ReactNode }) {
  return (
    <section style={{ display: "flex", flexDirection: "column", gap: 14, padding: "28px 0", borderBottom: "1px solid var(--border-default)" }}>
      <div><h2 style={{ margin: 0, fontSize: 18, fontWeight: 600, fontFamily: "var(--font-display)" }}>{title}</h2><p className="m3d-sub" style={{ margin: "4px 0 0", whiteSpace: "normal" }}>{note}</p></div>
      <div style={{ display: "flex", gap: 20, flexWrap: "wrap", alignItems: "flex-start" }}>{children}</div>
    </section>
  );
}
const Frame = ({ children, w = 296, label }: { children: ReactNode; w?: number; label?: string }) => (
  <div style={{ display: "flex", flexDirection: "column", gap: 6 }}>
    {label && <span className="m3d-sub">{label}</span>}
    <div style={{ width: w, background: "var(--surface-raised)", border: "1px solid var(--border-default)", borderRadius: 10, padding: 14 }}>{children}</div>
  </div>
);

function App() {
  const [d, setD] = useState<Data | null>(null);
  const [r, setR] = useState<RendererKind>("three-webgl");
  const [sel, setSel] = useState<string | null>("speaker/battery");
  useEffect(() => { loadAll().then(setD); }, []);
  const st = d?.inspect?.frames[d.inspect.frames.length - 1]?.stages[0];
  const obj = st ? st.objects.find((o) => o.id === "speaker/battery") ?? st.objects[0] : undefined;
  const mat = st ? st.materials.find((m) => m.name === "pcb_green") ?? st.materials[0] : undefined;
  if (!d?.inspect || !d.index || !st || !obj) return <div className="m3d" style={{ padding: 24 }}>Loading…</div>;
  const real = d.index.progress[0];
  return (
    <div className="m3d" style={{ background: "var(--surface-ground)", minHeight: "100vh", padding: "24px 40px 80px" }}>
      <h1 style={{ margin: 0, fontFamily: "var(--font-display)", fontSize: 28 }}>@mosio/ui-3d</h1>
      <p className="m3d-sub" style={{ whiteSpace: "normal", maxWidth: 760 }}>3D inspector components for Mosio Studio, on the Penguin design tokens. Data on this page is real Mosio output generated {d.index.generated}: <span className="m3d-mono">mosio inspect3d</span> of {d.index.scene}, <span className="m3d-mono">mosio caps</span>, <span className="m3d-mono">mosio assets3d</span> and a Blender render artifact.</p>
      <Section title="Inspector panel" note="The 3D body of Studio's 296 px Inspector Panel; selection comes from the Player or the object tree.">
        <div style={{ height: 620, border: "1px solid var(--border-default)", borderRadius: 10, overflow: "hidden" }}><Inspector3DPanel stage={st} selected={sel} /></div>
        <Frame w={260} label="3D object tree"><ObjectTree objects={st.objects} selected={sel} onSelect={setSel} /></Frame>
        {d.snapshot && <div style={{ height: 620, border: "1px solid var(--border-default)", borderRadius: 10, overflow: "hidden" }}><RenderSnapshotPanel snap={d.snapshot} selected={null} /></div>}
      </Section>
      <Section title="Inspectors" note="Transform (local / world), camera, material and lighting, each usable on its own.">
        <Frame label="Transform inspector"><TransformInspector object={obj} /></Frame>
        <Frame label="Camera inspector"><CameraInspector camera={st.camera} frame={st.frame} /></Frame>
        {mat && <Frame label="Material inspector"><MaterialInspector material={mat} /></Frame>}
        <Frame label="Lighting inspector"><LightingInspector lights={st.lights} environment={st.environment} /></Frame>
      </Section>
      <Section title="Renderer and quality" note="Options come from mosio caps on the render machine; unavailable renderers say why instead of falling back silently.">
        <Frame w={340} label="Renderer selector"><RendererSelector options={rendererOptions(d.caps)} value={r} onChange={setR} /></Frame>
        <Frame w={280} label="Render quality: final"><RenderQualityControls value={{ quality: "final", scale: 1, samples: 24 }} engine="cycles" size={d.index.size} /></Frame>
        <Frame w={280} label="Render quality: proxy"><RenderQualityControls value={{ quality: "proxy", scale: 0.25, samples: 4 }} engine="eevee" size={d.index.size} /></Frame>
        <div style={{ display: "flex", flexDirection: "column", gap: 10 }}><span className="m3d-sub">GPU capability indicator</span><GpuCapabilityIndicator caps={d.caps} /><GpuCapabilityIndicator caps={d.caps} compact /></div>
      </Section>
      <Section title="Assets and renders" note="3D asset card from mosio assets3d; Blender progress from render events (real run first, then state examples).">
        {d.assets.map((a) => <AssetCard3D key={a.file} report={a} thumbnail={d.index!.exactFrames[d.index!.exactFrames.length - 1]?.src} />)}
        {d.index.progress.map((p) => <BlenderRenderProgress key={p.id + p.quality} p={p} />)}
        {real && <>
          <BlenderRenderProgress p={{ ...real, id: real.id + " (state example)", status: "rendering", done: real.done.slice(0, Math.floor(real.total * 0.4)), reused: [], active: Math.floor(real.total * 0.4) }} onCancel={() => {}} />
          <BlenderRenderProgress p={{ ...real, id: real.id + " (state example)", status: "failed", done: real.done.slice(0, 7), reused: [], error: { code: "E_BLENDER_TIMEOUT", message: "render exceeded 1800 s (7 frames done); rerun resumes from frame 7" } }} />
          <BlenderRenderProgress p={{ ...real, id: real.id + " (state example)", status: "complete", done: real.done.slice(Math.floor(real.total / 2)), reused: real.done.slice(0, Math.floor(real.total / 2)) }} />
        </>}
      </Section>
      <Section title="Preview availability" note="Same shell as Penguin's Player/StatusOverlay. Each mode says what the viewer is showing and how close it is to export.">
        {(["live", "exact", "cached", "proxy", "unavailable"] as PreviewMode[]).map((m) => <PreviewAvailability key={m} mode={m} primaryLabel={m === "unavailable" ? "Render proxy" : undefined} secondaryLabel={m === "unavailable" ? "Render selected frames" : undefined} />)}
      </Section>
    </div>
  );
}

createRoot(document.getElementById("root")!).render(<StrictMode><App /></StrictMode>);
