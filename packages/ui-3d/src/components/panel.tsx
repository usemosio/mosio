import { useState } from "react";
import type { RenderSnapshot, StageInspection } from "../types";
import { LockedField } from "@mosio/ui";
import { CameraInspector, ClipList, LightingInspector, MaterialInspector, ObjectHeader, TransformInspector } from "./inspectors";

type Tab = "object" | "camera" | "lights" | "material" | "clips";

/**
 * The 3D section of Studio's Inspector Panel (Penguin "Inspector Panel": 296 px, tabs, 14 px body). It is a panel
 * body for the Studio shell, not a separate editor: selection comes from the Player or the object tree.
 */
export function Inspector3DPanel({ stage, selected, onAskAgent, onEdit }: { stage: StageInspection; selected: string | null; onAskAgent?: (id: string) => void; onEdit?: (objectId: string, prop: "position" | "rotation" | "scale", value: [number, number, number]) => void | Promise<void> }) {
  const [tab, setTab] = useState<Tab>("object");
  const obj = stage.objects.find((o) => o.id === selected) ?? null;
  const mat = obj ? stage.materials.find((m) => obj.materials.includes(m.name ?? "")) ?? null : null;
  const tabs: [Tab, string, number?][] = [["object", "Object"], ["material", "Material"], ["camera", "Camera"], ["lights", "Lights", stage.lights.length], ["clips", "Clips", stage.clips.length]];
  return (
    <div className="m3d m3d-panel" style={{ height: "100%" }}>
      <div className="m3d-tabs" role="tablist">
        {tabs.map(([k, label, n]) => (
          <button key={k} role="tab" className="m3d-tab" data-testid={`m3d-tab-${k}`} aria-selected={tab === k} onClick={() => setTab(k)}>{label}{n ? <span className="m3d-sub">{n}</span> : null}</button>
        ))}
      </div>
      <div className="m3d-body">
        {tab === "object" && (obj ? <TransformInspector object={obj} onAskAgent={onAskAgent} onEdit={onEdit && obj.id ? (prop, value) => onEdit(obj.id as string, prop, value) : undefined} /> : <LockedField title="Nothing selected" note="Pick an object in the viewer or the object tree." />)}
        {tab === "material" && (mat ? <MaterialInspector material={mat} /> : <LockedField title="No material" note={obj ? "This object has no material of its own." : "Select a mesh to see its material."} />)}
        {tab === "camera" && <CameraInspector camera={stage.camera} frame={stage.frame} />}
        {tab === "lights" && <LightingInspector lights={stage.lights} environment={stage.environment} />}
        {tab === "clips" && (stage.clips.length ? <ClipList clips={stage.clips} /> : <LockedField title="No animation clips" note="This scene animates in code only." />)}
      </div>
    </div>
  );
}

/** Inspector for a Blender render: cached snapshot data, explicitly not a live scene. */
export function RenderSnapshotPanel({ snap, selected, onSelect }: { snap: RenderSnapshot; selected: string | null; onSelect?: (name: string) => void }) {
  const obj = snap.snapshot.objects.find((o) => o.name === selected);
  return (
    <div className="m3d m3d-panel" style={{ height: "100%" }}>
      <div className="m3d-tabs"><button className="m3d-tab" aria-selected>Render</button></div>
      <div className="m3d-body">
        <ObjectHeader obj={{ id: snap.render, name: snap.render, type: `Blender ${snap.renderer.engine}` }} source={`${snap.size[0]}×${snap.size[1]}`} />
        <dl className="m3d-kv">
          <dt>Blender</dt><dd>{snap.renderer.version}</dd>
          <dt>Device</dt><dd>{snap.renderer.device}{snap.renderer.gpu_backend ? ` · ${snap.renderer.gpu_backend}` : ""}</dd>
          <dt>Samples</dt><dd>{snap.renderer.samples ?? "default"}</dd>
          <dt>Alpha</dt><dd>{snap.alpha}</dd>
          <dt>Colour</dt><dd>{snap.color.view_transform} → {snap.color.display}</dd>
          <dt>Frames</dt><dd>{snap.frames_rendered}{snap.complete ? "" : " (partial)"}</dd>
        </dl>
        <LockedField title="Cached render inspection" note={`Object states exist only at snapshot frames ${snap.snapshot.frames_available.join(", ")}. Moving objects needs a new Blender render.`} />
        <div className="m3d-field">
          <span className="m3d-label">Objects in the render ({snap.snapshot.objects.length})</span>
          <div className="m3d-tree">
            {snap.snapshot.objects.filter((o) => o.type !== "EMPTY" || o.id).slice(0, 60).map((o) => (
              <button key={o.name} className="m3d-node" aria-selected={o.name === selected} style={{ paddingLeft: 6 + (o.parent ? 14 : 0) }} onClick={() => onSelect?.(o.name)}>
                <span className="nm">{o.id ?? o.name}</span><span className="meta">{o.type.toLowerCase()}</span>
              </button>
            ))}
          </div>
        </div>
        {obj && obj.materials[0] && (
          <div className="m3d-row"><span className="m3d-label">{obj.materials[0].name}</span>
            {obj.materials[0].base_color && <span className="m3d-swatch" style={{ background: `rgb(${obj.materials[0].base_color.slice(0, 3).map((c) => Math.round(Math.pow(c, 1 / 2.2) * 255)).join(",")})` }} />}
            <span className="m3d-value">metal {obj.materials[0].metallic ?? "—"} · rough {obj.materials[0].roughness ?? "—"}</span></div>
        )}
      </div>
    </div>
  );
}
