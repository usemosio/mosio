// 3D inspection contract (docs/3d/INSPECTION.md). These types mirror, field for field, what the Rust CLI prints:
// `mosio inspect3d` (live mosio-three stage), `mosio inspect3d --render` (cached Blender snapshot),
// `mosio caps`, `mosio assets3d` and the render artifact (mosio.render-artifact/2).
export type Vec3 = [number, number, number];
export type Quat = [number, number, number, number];

export interface Transform { position: Vec3; quaternion: Quat; scale: Vec3 }

export interface ScreenRect { x: number; y: number; w: number; h: number; onscreen: boolean }

export interface Object3D {
  id: string | null;
  name: string | null;
  type: string;
  parent: string | null;
  visible: boolean;
  local: Transform;
  world: Transform;
  bbox: { min: Vec3; max: Vec3 } | null;
  screen: ScreenRect | { offscreen: true; behind: true } | null;
  materials: string[];
  triangles?: number;
  /** Values Studio holds fixed (a pin): the transform inspector flags these props. */
  pinned?: Partial<Record<"position" | "rotation" | "scale", Vec3>>;
}

export interface Light3D { id: string | null; name: string | null; type: string; color: string; intensity: number; position: Vec3; castShadow: boolean; visible: boolean }

export interface Camera3D { type: string; fov: number | null; zoom: number; near: number; far: number; aspect: number; position: Vec3; quaternion: Quat; direction: Vec3 }

export interface Material3D {
  name: string | null; type: string; color: string | null; emissive: string | null; metalness: number | null; roughness: number | null;
  opacity: number; transparent: boolean; transmission: number | null; side: number; textures: Record<string, string>;
}

export interface ClipState { clip: string; duration: number; tracks: number; start?: number; end?: number | null; loop?: string; scheduled?: false; state?: { clip: string; time: number; weight: number } | null }

export interface RendererCaps {
  backend: "webgl" | "webgpu" | "webgl2-node"; live: boolean; three: string; api?: string; renderer?: string; vendor?: string;
  maxTextureSize?: number; maxSamples?: number | null; antialias?: boolean; drawingBuffer?: [number, number];
  adapter?: { vendor?: string; architecture?: string; device?: string; description?: string } | null;
  shadows: boolean; toneMapping: number; pixelRatio: number;
}

export interface FrameDiagnostics { calls: number | null; triangles: number | null; points: number | null; lines: number | null; geometries: number | null; textures: number | null; programs: number | null }

export interface StageInspection {
  adapter: string; frame: number; time: number; size: [number, number];
  capabilities: RendererCaps; camera: Camera3D; objects: Object3D[]; lights: Light3D[]; materials: Material3D[];
  clips: ClipState[]; labels: { id: string | null; target: string | null; screen: { x: number; y: number; behind: boolean } | null }[];
  simulations: { hz: number; steps: number; snapshots: number }[];
  environment: { background: string | null; environment: boolean; fog: string | null };
  diagnostics: FrameDiagnostics | null;
  assets: { url: string; animations: string[]; extensions: string[] }[];
}

export interface Inspect3dResult {
  ok: boolean; live: true; scene: string; renderer_fingerprint: string; renderer_flags: string[];
  frames: { frame: number; time: number; render_ms: number; frame_rgba_blake3: string | null; mode: "canonical" | "direct-seek"; stages: StageInspection[]; picks: { x: number; y: number; hit: { id: string; object: string | null; distance: number; point: Vec3 } | null }[] }[];
}

export interface RenderSnapshot {
  ok: boolean; live: false; note: string; render: string;
  renderer: { kind: "blender"; version: string; engine: string; device: string; gpu_backend: string | null; samples: number | null; sandbox: boolean };
  alpha: "opaque" | "straight" | "premultiplied"; color: { primaries: string; transfer: string; view_transform: string; display: string };
  size: [number, number]; complete: boolean; frames_rendered: number;
  snapshot: { objects: { name: string; id: string | null; type: string; parent: string | null; visible_render: boolean; materials: { name: string; base_color?: number[]; metallic?: number; roughness?: number }[]; light?: { type: string; color: number[]; energy: number }; camera?: { type: string; lens_mm: number; sensor_mm: number; clip: [number, number] } }[]; frames_available: string[] };
  glb_proxy: string | null;
}

export interface CapsReport {
  host: { os: string | null; cpu: string | null; logical_cpus: number | null; memory_gib: number | null; dev_dri: string[]; nvidia_smi: string | null; gpu_present: boolean };
  chromium: Record<string, { error?: string; flags: string[]; browser: string; webgl: { available: boolean; renderer?: string; max_texture_size?: number }; webgl2: { available: boolean; renderer?: string; max_samples?: number | null }; webgpu: { available: boolean; adapter?: { vendor?: string; architecture?: string; is_fallback?: boolean | null } } }>;
  blender: { available: boolean; error?: string; info?: { version: string; path: string }; probe?: { engines: string[]; cycles_devices: Record<string, string[] | string>; gpu_context?: { backend?: string; renderer?: string; device_type?: string; error?: string }; render_BLENDER_EEVEE?: { ok: boolean; ms?: number }; render_CYCLES?: { ok: boolean; ms?: number } } };
}

export interface Asset3dReport {
  file: string; container: "glb" | "gltf"; bytes: number; generator: string | null; asset_hash: string; dependencies: string[];
  extensions_used: string[]; extensions_required: string[]; meshes: number; triangles: number; materials: unknown[]; textures: unknown[];
  clips: { name: string; duration_s: number; channels: number; targets: string[] }[]; bbox: [Vec3, Vec3] | null; semantic_ids: string[];
  errors: { code: string; message: string }[]; warnings: { code: string; message: string }[];
}

export interface RenderProgress {
  id: string; engine: "eevee" | "cycles"; quality: "final" | "proxy"; total: number;
  done: number[]; reused: number[]; active?: number | null; frameMs?: number[];
  status: "queued" | "rendering" | "complete" | "failed" | "cancelled"; error?: { code: string; message: string } | null; sandbox?: boolean;
}

export type RendererKind = "three-webgl" | "three-webgpu" | "blender-eevee" | "blender-cycles";
