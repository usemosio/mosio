import type { Asset3dReport, CapsReport, RendererKind, RenderProgress } from "../types";
import { ActionsCheck, LayoutSquare, MediaBox, MediaFilm } from "@mosio/ui/icons";

export interface RendererOption { kind: RendererKind; label: string; available: boolean; reason?: string; detail?: string }

/** Which renderers this machine can use, from `mosio caps` (no silent fallback: unavailable options say why). */
export function rendererOptions(caps: CapsReport | null): RendererOption[] {
  const base = caps?.chromium?.baseline;
  const gpu = Object.values(caps?.chromium ?? {}).find((c) => c.webgpu?.available);
  const b = caps?.blender;
  const eevee = b?.probe?.render_BLENDER_EEVEE;
  const cycles = b?.probe?.render_CYCLES;
  return [
    { kind: "three-webgl", label: "Three.js · WebGL 2", available: !!base?.webgl2?.available, reason: base?.webgl2?.available ? undefined : "WebGL 2 unavailable", detail: base?.webgl2?.renderer?.replace(/^ANGLE \((.*)\)$/, "$1") },
    { kind: "three-webgpu", label: "Three.js · WebGPU", available: !!gpu, reason: gpu ? undefined : "No WebGPU adapter in any renderer profile", detail: gpu ? `${gpu.webgpu.adapter?.architecture ?? "adapter"}${gpu.webgpu.adapter?.is_fallback ? " (CPU fallback)" : ""} · needs renderer.webgpu` : undefined },
    { kind: "blender-eevee", label: "Blender · EEVEE", available: !!eevee?.ok, reason: !b?.available ? "Blender not installed" : eevee?.ok ? undefined : "EEVEE has no GPU context", detail: b?.probe?.gpu_context?.renderer ? `${b.probe.gpu_context.backend} · ${b.probe.gpu_context.renderer}` : undefined },
    { kind: "blender-cycles", label: "Blender · Cycles", available: !!cycles?.ok, reason: !b?.available ? "Blender not installed" : cycles?.ok ? undefined : "Cycles failed its test render", detail: cycles?.ok ? "CPU" : undefined },
  ];
}

export function RendererSelector({ options, value, onChange }: { options: RendererOption[]; value: RendererKind; onChange?: (k: RendererKind) => void }) {
  return (
    <div className="m3d" role="radiogroup" aria-label="Renderer" style={{ display: "flex", flexDirection: "column", gap: 6 }}>
      {options.map((o) => (
        <button key={o.kind} role="radio" aria-checked={value === o.kind} disabled={!o.available} onClick={() => onChange?.(o.kind)}
          className="m3d-box" style={{ display: "flex", alignItems: "center", gap: 10, textAlign: "left", cursor: o.available ? "pointer" : "not-allowed", opacity: o.available ? 1 : 0.55,
            borderColor: value === o.kind ? "var(--accent-blue)" : undefined, boxShadow: value === o.kind ? "0 0 0 3px var(--accent-blue-glow)" : undefined, color: "var(--text-primary)", font: "inherit" }}>
          {o.kind.startsWith("blender") ? <MediaFilm size={14} /> : <MediaBox size={14} />}
          <span style={{ display: "flex", flexDirection: "column", flex: 1, minWidth: 0 }}>
            <span className="m3d-name">{o.label}</span>
            <span className="m3d-sub">{o.available ? o.detail ?? "available" : o.reason}</span>
          </span>
          <span className={`m3d-tag ${o.available ? "ok" : "err"}`}><span className="m3d-dot" />{o.available ? "ready" : "unavailable"}</span>
        </button>
      ))}
    </div>
  );
}

export interface QualityValue { quality: "proxy" | "final"; scale: number; samples: number | null }

export function RenderQualityControls({ value, onChange, engine, size }: { value: QualityValue; onChange?: (v: QualityValue) => void; engine: "eevee" | "cycles" | "three"; size: [number, number] }) {
  const w = Math.round((size[0] * value.scale) / 2) * 2, h = Math.round((size[1] * value.scale) / 2) * 2;
  return (
    <div className="m3d" style={{ display: "flex", flexDirection: "column", gap: 14 }}>
      <div className="m3d-seg" role="group" aria-label="Quality">
        {(["proxy", "final"] as const).map((q) => (
          <button key={q} aria-pressed={value.quality === q} onClick={() => onChange?.({ ...value, quality: q, scale: q === "proxy" ? 0.25 : 1 })}>{q === "proxy" ? "Proxy" : "Final"}</button>
        ))}
      </div>
      <div className="m3d-field">
        <div className="m3d-row"><span className="m3d-label">Resolution</span><span className="m3d-value">{w} × {h}</span></div>
        <div className="m3d-slider"><i style={{ width: `${value.scale * 100}%` }} /><b style={{ left: `calc(${value.scale * 100}% - 6px)` }} /></div>
      </div>
      {engine !== "three" && (
        <div className="m3d-row"><span className="m3d-label">{engine === "cycles" ? "Samples (path tracing)" : "Samples (TAA)"}</span><span className="m3d-value">{value.samples ?? "scene default"}</span></div>
      )}
      <span className="m3d-sub" style={{ whiteSpace: "normal" }}>
        {value.quality === "proxy" ? "Proxy frames are cached separately and never used for export." : "Final frames are what export uses; they are content-keyed and reused across edits."}
      </span>
    </div>
  );
}

export function GpuCapabilityIndicator({ caps, compact }: { caps: CapsReport | null; compact?: boolean }) {
  if (!caps) return <span className="m3d m3d-tag"><span className="m3d-dot" />Capabilities unknown</span>;
  const gpu = caps.host.gpu_present;
  const webgpu = Object.values(caps.chromium).some((c) => c.webgpu?.available);
  const label = gpu ? "GPU" : "CPU rendering";
  if (compact) return <span className={`m3d m3d-tag ${gpu ? "ok" : "warn"}`} title={caps.host.cpu ?? ""}><LayoutSquare size={11} />{label}</span>;
  const rows: [string, string, string][] = [
    ["Host", `${caps.host.cpu ?? "?"} · ${caps.host.logical_cpus ?? "?"} threads · ${caps.host.memory_gib ?? "?"} GiB`, ""],
    ["GPU device", gpu ? caps.host.nvidia_smi ?? caps.host.dev_dri.join(", ") : "none (no /dev/dri)", gpu ? "ok" : "warn"],
    ["WebGL 2", caps.chromium.baseline?.webgl2?.available ? (caps.chromium.baseline.webgl2.renderer ?? "").replace(/^ANGLE \((.*)\)$/, "$1") : "unavailable", caps.chromium.baseline?.webgl2?.available ? "ok" : "err"],
    ["WebGPU", webgpu ? "SwiftShader fallback adapter (explicit profile)" : "no adapter", webgpu ? "warn" : "err"],
    ["Blender", caps.blender.available ? `${caps.blender.info?.version} · ${caps.blender.probe?.gpu_context?.renderer ?? "no GPU context"}` : "not installed", caps.blender.available ? "ok" : "err"],
  ];
  return (
    <div className="m3d m3d-card">
      <div className="m3d-row"><LayoutSquare size={14} /><h4 style={{ flex: 1 }}>Render capabilities</h4><span className={`m3d-tag ${gpu ? "ok" : "warn"}`}><span className="m3d-dot" />{label}</span></div>
      <dl className="m3d-kv">{rows.map(([k, v, tone]) => [<dt key={k + "k"}>{k}</dt>, <dd key={k + "v"} title={v} style={{ color: tone === "err" ? "var(--status-error)" : tone === "warn" ? "var(--accent-amber)" : undefined }}>{v}</dd>])}</dl>
    </div>
  );
}

export function AssetCard3D({ report, thumbnail, onOpen }: { report: Asset3dReport; thumbnail?: string; onOpen?: () => void }) {
  const kb = report.bytes / 1024;
  const bb = report.bbox;
  const dims = bb ? bb[1].map((v, i) => ((v - (bb[0][i] ?? 0)) * 100).toFixed(1)).join(" × ") + " cm" : "—";
  return (
    <div className="m3d m3d-card" style={{ width: 280 }}>
      <div className="m3d-thumb">{thumbnail ? <img src={thumbnail} alt={report.file} /> : <MediaBox size={28} />}</div>
      <div className="m3d-row">
        <div className="m3d-header-text"><span className="m3d-name">{report.file.split("/").pop()}</span><span className="m3d-sub">{report.container.toUpperCase()} · {kb > 1024 ? `${(kb / 1024).toFixed(1)} MB` : `${kb.toFixed(0)} KB`}</span></div>
        {report.errors.length > 0 ? <span className="m3d-tag err">{report.errors.length} error{report.errors.length > 1 ? "s" : ""}</span> : <span className="m3d-tag ok"><ActionsCheck size={10} />ready</span>}
      </div>
      <dl className="m3d-kv">
        <dt>Triangles</dt><dd>{report.triangles.toLocaleString()}</dd>
        <dt>Semantic ids</dt><dd>{report.semantic_ids.length}</dd>
        <dt>Clips</dt><dd>{report.clips.map((c) => `${c.name} ${c.duration_s}s`).join(", ") || "none"}</dd>
        <dt>Size</dt><dd>{dims}</dd>
        <dt>Identity</dt><dd className="m3d-mono" title={report.asset_hash}>{report.asset_hash.slice(0, 12)}</dd>
      </dl>
      {[...report.errors, ...report.warnings].slice(0, 3).map((d, i) => <span key={i} className={`m3d-tag ${d.code.startsWith("E_") ? "err" : "warn"}`} style={{ whiteSpace: "normal", height: "auto", padding: "4px 8px" }}>{d.code}: {d.message}</span>)}
      {onOpen && <button className="m3d-btn ghost" onClick={onOpen}>Inspect hierarchy</button>}
    </div>
  );
}

export function BlenderRenderProgress({ p, onCancel }: { p: RenderProgress; onCancel?: () => void }) {
  const n = p.done.length + p.reused.length;
  const pct = Math.round((n / p.total) * 100);
  const avg = p.frameMs?.length ? p.frameMs.reduce((a, b) => a + b, 0) / p.frameMs.length : null;
  const left = avg ? ((p.total - n) * avg) / 1000 : null;
  const done = new Set(p.done), reused = new Set(p.reused);
  const tone = p.status === "failed" ? "err" : p.status === "complete" ? "ok" : p.status === "cancelled" ? "warn" : "info";
  return (
    <div className="m3d m3d-card" style={{ width: 340 }}>
      <div className="m3d-row">
        <MediaFilm size={14} />
        <div className="m3d-header-text"><span className="m3d-name">{p.id}</span><span className="m3d-sub">Blender {p.engine === "eevee" ? "EEVEE" : "Cycles"} · {p.quality}{p.sandbox ? " · sandboxed" : ""}</span></div>
        <span className={`m3d-tag ${tone}`}><span className="m3d-dot" />{p.status}</span>
      </div>
      <div className="m3d-progress"><i style={{ width: `${pct}%`, background: p.status === "failed" ? "var(--status-error)" : undefined }} /></div>
      <div className="m3d-row"><span className="m3d-label">{n} / {p.total} frames{p.reused.length ? ` (${p.reused.length} reused)` : ""}</span><span className="m3d-value">{avg ? `${(avg / 1000).toFixed(1)} s/frame` : ""}{left ? ` · ~${Math.ceil(left)} s left` : ""}</span></div>
      <div className="m3d-frames" aria-label="frame map">{Array.from({ length: p.total }, (_, i) => <i key={i} className={reused.has(i) ? "reused" : done.has(i) ? "done" : p.active === i ? "active" : ""} title={`frame ${i}`} />)}</div>
      {p.error && <span className="m3d-tag err" style={{ whiteSpace: "normal", height: "auto", padding: "4px 8px" }}>{p.error.code}: {p.error.message}</span>}
      {p.status === "rendering" && onCancel && <div><button className="m3d-btn ghost" onClick={onCancel}>Cancel render</button></div>}
    </div>
  );
}

export type PreviewMode = "live" | "exact" | "cached" | "proxy" | "unavailable";

const PREVIEW: Record<PreviewMode, { kicker: string; tone: string; title: string; body: string }> = {
  live: { kicker: "Live 3D", tone: "var(--status-success)", title: "Interactive preview", body: "The Three.js scene runs in the browser: scrub, pick objects and inspect. Pixels can differ slightly from the exact render." },
  exact: { kicker: "Exact frame", tone: "var(--accent-blue-text)", title: "Exact Chromium frame", body: "Rendered by Mosio's pinned Chromium from frame 0 of this scene: identical to export." },
  cached: { kicker: "Cached render", tone: "var(--accent-amber)", title: "Blender frames, not a live scene", body: "These frames come from a Blender render artifact. Objects can be inspected from the render snapshot but not moved here." },
  proxy: { kicker: "Proxy", tone: "var(--accent-amber)", title: "Low-resolution proxy", body: "Quarter-resolution, low-sample frames for timing. Materials and lighting may differ from the final render; export never uses proxies." },
  unavailable: { kicker: "Preview unavailable", tone: "var(--status-error)", title: "No frames for this range yet", body: "The Blender render has not produced these frames. Render the selected frames or the proxy to preview them." },
};

/** Same shell as Penguin's Player/StatusOverlay component; tone sets the status colour. */
export function PreviewAvailability({ mode, onPrimary, primaryLabel, secondaryLabel, onSecondary }: { mode: PreviewMode; onPrimary?: () => void; primaryLabel?: string; secondaryLabel?: string; onSecondary?: () => void }) {
  const s = PREVIEW[mode];
  return (
    <div className="m3d m3d-overlay" role="status">
      <div className="kick" style={{ color: s.tone }}><span className="m3d-dot" />{s.kicker}</div>
      <span className="ttl">{s.title}</span>
      <span className="bd">{s.body}</span>
      {(primaryLabel || secondaryLabel) && (
        <div className="m3d-row" style={{ paddingTop: 4 }}>
          {primaryLabel && <button className="m3d-btn" onClick={onPrimary}>{primaryLabel}</button>}
          {secondaryLabel && <button className="m3d-btn ghost" onClick={onSecondary}>{secondaryLabel}</button>}
        </div>
      )}
    </div>
  );
}
