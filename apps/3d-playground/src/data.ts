// Real Mosio output copied into /data by scripts/build-3d-ui.sh (no mocks): inspect3d, caps, assets3d,
// the Blender render snapshot and artifact manifests, and exact frames rendered by Mosio's pinned Chromium.
import type { Asset3dReport, CapsReport, Inspect3dResult, RenderProgress, RenderSnapshot } from "@mosio/ui-3d";

export interface Index {
  scene: string; fps: number; frames: number; size: [number, number];
  exactFrames: { frame: number; src: string }[];
  blenderFrames: { render: string; frame: number; src: string }[];
  live: string | null;
  progress: RenderProgress[];
  generated: string;
}

async function j<T>(path: string): Promise<T | null> {
  try { const r = await fetch(path); return r.ok ? ((await r.json()) as T) : null; } catch { return null; }
}

export async function loadAll() {
  const [index, inspect, caps, assets, snapshot] = await Promise.all([
    j<Index>("data/index.json"), j<Inspect3dResult>("data/inspect3d.json"), j<CapsReport>("data/caps.json"),
    j<{ reports: Asset3dReport[] }>("data/assets3d.json"), j<RenderSnapshot>("data/render-snapshot.json"),
  ]);
  return { index, inspect, caps, assets: assets?.reports ?? [], snapshot };
}
export type Data = Awaited<ReturnType<typeof loadAll>>;
