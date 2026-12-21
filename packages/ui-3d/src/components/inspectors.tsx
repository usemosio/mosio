import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { LockedField } from "@mosio/ui";
import { LayoutSliders, MediaBox, MediaImage, LayoutGrid } from "@mosio/ui/icons";
import type { Camera3D, ClipState, Light3D, Material3D, Object3D, Quat, Transform } from "../types";

const fmt = (v: number | null | undefined, d = 3) => (v === null || v === undefined || Number.isNaN(v) ? "—" : Math.abs(v) < 1e-9 ? "0" : v.toFixed(d).replace(/\.?0+$/, ""));

/** Quaternion -> intrinsic XYZ Euler in degrees (three.js default order). */
export function quatToEulerDeg([x, y, z, w]: Quat): [number, number, number] {
  const m11 = 1 - 2 * (y * y + z * z), m12 = 2 * (x * y - z * w), m13 = 2 * (x * z + y * w);
  const m22 = 1 - 2 * (x * x + z * z), m23 = 2 * (y * z - x * w), m32 = 2 * (y * z + x * w), m33 = 1 - 2 * (x * x + y * y);
  const ey = Math.asin(Math.max(-1, Math.min(1, m13)));
  const [ex, ez] = Math.abs(m13) < 0.9999999 ? [Math.atan2(-m23, m33), Math.atan2(-m12, m11)] : [Math.atan2(m32, m22), 0];
  return [ex, ey, ez].map((r) => (r * 180) / Math.PI) as [number, number, number];
}

export function Field({ label, children, value }: { label: string; children?: ReactNode; value?: ReactNode }) {
  return (
    <div className="m3d-field">
      <div className="m3d-row"><span className="m3d-label">{label}</span>{value !== undefined && <span className="m3d-value">{value}</span>}</div>
      {children}
    </div>
  );
}

function Vec({ v, unit = "", digits = 3 }: { v: number[]; unit?: string; digits?: number }) {
  return (
    <div className="m3d-grid3">
      {["x", "y", "z"].map((a, i) => (
        <div key={a} className={`m3d-num axis-${a}`}><span>{a.toUpperCase()}</span><span>{fmt(v[i], digits)}{unit}</span></div>
      ))}
    </div>
  );
}

type Prop = "position" | "rotation" | "scale";
export type TransformEdit = (prop: Prop, value: [number, number, number]) => void | Promise<void>;

/** One numeric axis input: commit on Enter or blur when finite and changed, Escape reverts. */
function AxisInput({ prop, axis, value, label, disabled, onCommit }: { prop: Prop; axis: "x" | "y" | "z"; value: number; label: string; disabled: boolean; onCommit: (n: number) => void }) {
  const shown = fmt(value, 3);
  const [draft, setDraft] = useState(shown);
  const skip = useRef(false);
  useEffect(() => setDraft(shown), [shown]);
  const commit = () => {
    if (skip.current) { skip.current = false; return; }
    const n = draft.trim() === "" ? NaN : Number(draft);
    if (!Number.isFinite(n) || fmt(n, 3) === shown) { setDraft(shown); return; }
    onCommit(n);
  };
  return (
    <div className={`m3d-num axis-${axis}`}>
      <span>{axis.toUpperCase()}</span>
      <input data-testid={`m3d-edit-${prop}-${axis}`} aria-label={label} inputMode="decimal" value={draft} disabled={disabled}
        onChange={(e) => setDraft(e.target.value)} onBlur={commit}
        onKeyDown={(e) => {
          if (e.key === "Enter") e.currentTarget.blur();
          else if (e.key === "Escape") { skip.current = true; setDraft(shown); e.currentTarget.blur(); }
        }} />
    </div>
  );
}

function EditableVec({ prop, title, v, disabled, onEdit }: { prop: Prop; title: string; v: number[]; disabled: boolean; onEdit: (value: [number, number, number]) => void }) {
  return (
    <div className="m3d-grid3">
      {(["x", "y", "z"] as const).map((a, i) => (
        <AxisInput key={a} prop={prop} axis={a} value={v[i] ?? 0} label={`${title} ${a.toUpperCase()}`} disabled={disabled}
          onCommit={(n) => { const next: [number, number, number] = [v[0] ?? 0, v[1] ?? 0, v[2] ?? 0]; next[i] = n; onEdit(next); }} />
      ))}
    </div>
  );
}

export function ObjectHeader({ obj, source }: { obj: { id: string | null; name: string | null; type: string }; source?: string }) {
  return (
    <div className="m3d-header">
      <div className="m3d-typebadge">{obj.type.includes("Light") ? <LayoutSliders size={13} /> : obj.type.includes("Camera") ? <MediaImage size={13} /> : obj.type === "Mesh" ? <MediaBox size={13} /> : <LayoutGrid size={13} />}</div>
      <div className="m3d-header-text">
        <span className="m3d-name" data-testid="m3d-object-id">{obj.id ?? obj.name ?? "unnamed"}</span>
        <span className="m3d-sub">{obj.type}{source ? ` · ${source}` : ""}</span>
      </div>
    </div>
  );
}

/** `onEdit` makes the local position / rotation (XYZ Euler, degrees) / scale rows editable; without it they are read-only. */
export function TransformInspector({ object, onAskAgent, onEdit }: { object: Object3D; onAskAgent?: (id: string) => void; onEdit?: TransformEdit }) {
  const [space, setSpace] = useState<"local" | "world">("local");
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);
  const editable = !!onEdit && space === "local";
  const edit = (prop: Prop) => async (value: [number, number, number]) => {
    setBusy(true); setFailed(false);
    try { await onEdit?.(prop, value); } catch { setFailed(true); } finally { setBusy(false); }
  };
  const pinned = (prop: Prop) => object.pinned?.[prop] ? <span className="m3d-sub" data-testid={`m3d-pinned-${prop}`}>Pinned by Studio</span> : null;
  const t: Transform = object[space];
  const euler = useMemo(() => quatToEulerDeg(t.quaternion), [t.quaternion]);
  return (
    <div className="m3d" style={{ display: "flex", flexDirection: "column", gap: 16 }}>
      <ObjectHeader obj={object} source={object.parent ? `child of ${object.parent}` : "root"} />
      <div className="m3d-seg" role="group" aria-label="Transform space">
        {(["local", "world"] as const).map((s) => <button key={s} aria-pressed={space === s} onClick={() => setSpace(s)}>{s === "local" ? "Local" : "World"}</button>)}
      </div>
      {editable ? (
        <>
          <Field label="Position" value="m"><EditableVec key={failed ? "pf" : "p"} prop="position" title="Position" v={t.position} disabled={busy} onEdit={edit("position")} />{pinned("position")}</Field>
          <Field label="Rotation" value="deg, XYZ"><EditableVec key={failed ? "rf" : "r"} prop="rotation" title="Rotation" v={euler} disabled={busy} onEdit={edit("rotation")} />{pinned("rotation")}</Field>
          <Field label="Scale"><EditableVec key={failed ? "sf" : "s"} prop="scale" title="Scale" v={t.scale} disabled={busy} onEdit={edit("scale")} />{pinned("scale")}</Field>
          {failed && <span className="m3d-tag err" role="alert">Edit failed</span>}
        </>
      ) : (
        <>
          <Field label="Position" value="m"><Vec v={t.position} /></Field>
          <Field label="Rotation" value="deg, XYZ"><Vec v={euler} digits={1} unit="°" /></Field>
          <Field label="Scale"><Vec v={t.scale} /></Field>
        </>
      )}
      {object.bbox && (
        <Field label="Bounds (world)" value={`${fmt((object.bbox.max[0] - object.bbox.min[0]) * 100, 1)} × ${fmt((object.bbox.max[1] - object.bbox.min[1]) * 100, 1)} × ${fmt((object.bbox.max[2] - object.bbox.min[2]) * 100, 1)} cm`} />
      )}
      {object.screen && "x" in object.screen && (
        <Field label="On screen" value={object.screen.onscreen ? `${Math.round(object.screen.w)}×${Math.round(object.screen.h)} px at ${Math.round(object.screen.x)}, ${Math.round(object.screen.y)}` : "off screen"} />
      )}
      <div className="m3d-row">
        <span className="m3d-label">Visibility</span>
        <span className={`m3d-tag ${object.visible ? "ok" : ""}`}><span className="m3d-dot" />{object.visible ? "Visible" : "Hidden"}</span>
      </div>
      <LockedField title="Animated transform" note="Values are computed from the frame by the scene code." link={onAskAgent ? <button className="m3d-link" onClick={() => object.id && onAskAgent(object.id)}>Ask the agent</button> : undefined} />
    </div>
  );
}

export function CameraInspector({ camera, frame }: { camera: Camera3D; frame?: number }) {
  const euler = quatToEulerDeg(camera.quaternion);
  const lens = camera.fov ? 18 / Math.tan(((camera.fov / 2) * Math.PI) / 180) : null; // 36 x 24 mm full frame, vertical FOV
  return (
    <div className="m3d" style={{ display: "flex", flexDirection: "column", gap: 16 }}>
      <ObjectHeader obj={{ id: "camera", name: "camera", type: camera.type }} source={frame !== undefined ? `frame ${frame}` : undefined} />
      <div className="m3d-grid2">
        <div className="m3d-num"><span>FOV</span><span>{fmt(camera.fov, 1)}°</span></div>
        <div className="m3d-num"><span>Lens</span><span>{lens ? `${fmt(lens, 1)} mm` : "—"}</span></div>
        <div className="m3d-num"><span>Near</span><span>{fmt(camera.near)}</span></div>
        <div className="m3d-num"><span>Far</span><span>{fmt(camera.far, 1)}</span></div>
      </div>
      <Field label="Position" value="m"><Vec v={camera.position} /></Field>
      <Field label="Rotation" value="deg"><Vec v={euler} digits={1} unit="°" /></Field>
      <Field label="Looking along"><Vec v={camera.direction} /></Field>
      <Field label="Aspect" value={fmt(camera.aspect, 4)} />
    </div>
  );
}

export function MaterialInspector({ material }: { material: Material3D }) {
  const pct = (v: number | null) => (v === null ? 0 : Math.round(v * 100));
  const slider = (label: string, v: number | null) => (
    <Field label={label} value={fmt(v, 2)}>
      <div className="m3d-slider"><i style={{ width: `${pct(v)}%` }} /><b style={{ left: `calc(${pct(v)}% - 6px)` }} /></div>
    </Field>
  );
  return (
    <div className="m3d" style={{ display: "flex", flexDirection: "column", gap: 16 }}>
      <ObjectHeader obj={{ id: material.name, name: material.name, type: material.type }} />
      <div className="m3d-row"><span className="m3d-label">Base colour</span><span className="m3d-swatch" style={{ background: material.color ?? "transparent" }} /><span className="m3d-value m3d-mono">{material.color ?? "—"}</span></div>
      {material.emissive && material.emissive !== "#000000" && (
        <div className="m3d-row"><span className="m3d-label">Emissive</span><span className="m3d-swatch" style={{ background: material.emissive }} /><span className="m3d-value m3d-mono">{material.emissive}</span></div>
      )}
      {slider("Metalness", material.metalness)}
      {slider("Roughness", material.roughness)}
      {slider("Opacity", material.opacity)}
      <div className="m3d-row" style={{ flexWrap: "wrap", gap: 6 }}>
        {material.transparent && <span className="m3d-tag info">transparent</span>}
        {material.transmission ? <span className="m3d-tag info">transmission {fmt(material.transmission, 2)}</span> : null}
        {Object.entries(material.textures).map(([k, v]) => <span key={k} className="m3d-tag" title={v}>{k}</span>)}
        {Object.keys(material.textures).length === 0 && <span className="m3d-tag">no textures</span>}
      </div>
    </div>
  );
}

export function LightingInspector({ lights, environment }: { lights: Light3D[]; environment?: { background: string | null; environment: boolean } }) {
  return (
    <div className="m3d" style={{ display: "flex", flexDirection: "column", gap: 12 }}>
      {environment && (
        <div className="m3d-row">
          <span className="m3d-label">Environment</span>
          <span className={`m3d-tag ${environment.environment ? "ok" : ""}`}>{environment.environment ? "image-based light" : "none"}</span>
          {environment.background && <span className="m3d-swatch" title={environment.background} style={{ background: environment.background }} />}
        </div>
      )}
      {lights.map((l, i) => (
        <div key={l.id ?? i} className="m3d-card" style={{ padding: 10, gap: 8 }}>
          <div className="m3d-row">
            <LayoutSliders size={13} />
            <span className="m3d-name" style={{ flex: 1 }}>{l.id ?? l.name ?? l.type}</span>
            <span className="m3d-sub">{l.type.replace("Light", "")}</span>
          </div>
          <div className="m3d-row">
            <span className="m3d-swatch" style={{ background: l.color }} />
            <span className="m3d-value m3d-mono" style={{ flex: 1 }}>{l.color}</span>
            <span className="m3d-value">{fmt(l.intensity, 2)}</span>
            {l.castShadow && <span className="m3d-tag info">shadow</span>}
            {!l.visible && <span className="m3d-tag">off</span>}
          </div>
        </div>
      ))}
    </div>
  );
}

export function ClipList({ clips }: { clips: ClipState[] }) {
  return (
    <div className="m3d" style={{ display: "flex", flexDirection: "column", gap: 8 }}>
      {clips.map((c) => (
        <div key={c.clip} className="m3d-field">
          <div className="m3d-row">
            <span className="m3d-name" style={{ flex: 1 }}>{c.clip}</span>
            <span className="m3d-sub">{c.loop ?? "unscheduled"} · {fmt(c.duration, 2)} s</span>
          </div>
          <div className="m3d-slider"><i style={{ width: `${c.state ? (c.state.time / c.duration) * 100 : 0}%`, opacity: c.state ? 0.4 + 0.6 * c.state.weight : 0.25 }} /></div>
          {c.state && <span className="m3d-sub">t = {fmt(c.state.time, 2)} s · weight {fmt(c.state.weight, 2)}</span>}
        </div>
      ))}
    </div>
  );
}
