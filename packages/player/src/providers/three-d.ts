/**
 * Host-side validation for the preview agent's 3D read ops (`pick3d`, `inspect3d`). The replies come from the
 * composition's realm (mosio-three's `window.__mosio3d`, which composition code can replace), so they are untrusted
 * data: every stage is rebuilt field by field into the documented shape (docs/3d/INSPECTION.md, typed by
 * @mosio/ui-3d `StageInspection`) with defaults, bounded sizes, finite and range-limited numbers and length-capped
 * strings. A consumer can rely on every field being present with its type. Nothing here is executed or used as markup.
 */

/** semantic object id, same rule as the Core's data-mosio3d-overrides validation */
const OBJECT_ID = /^[A-Za-z0-9][A-Za-z0-9._:/-]{0,127}$/;
/** numbers beyond this are treated as invalid (finite but meaningless for a scene; the Core rejects them on edit) */
const MAX_ABS = 1e9;

export interface Pick3dResult {
  scene_id: string;
  /** semantic object id (mosio-three `ctx.id` / glTF extras), not scene-prefixed */
  id: string;
  object: string | null;
  distance: number;
  point: [number, number, number];
}

type V3 = [number, number, number];
type Q4 = [number, number, number, number];
type Rec = Record<string, unknown>;

const isObj = (v: unknown): v is Rec => typeof v === "object" && v !== null && !Array.isArray(v);
const fin = (v: unknown): number | null => (typeof v === "number" && Number.isFinite(v) && Math.abs(v) <= MAX_ABS ? v : null);
const numOr = (v: unknown, d: number) => fin(v) ?? d;
const strOr = <D extends string | null>(v: unknown, d: D, max = 256): string | D => (typeof v === "string" ? v.slice(0, max) : d);
const bool = (v: unknown) => v === true;
const arr = (v: unknown, max: number): unknown[] => (Array.isArray(v) ? v.slice(0, max) : []);
const tuple = (v: unknown, n: number): number[] | null => {
  if (!Array.isArray(v) || v.length !== n) return null;
  const out = v.map(fin);
  return out.some((x) => x === null) ? null : (out as number[]);
};
const v3 = (v: unknown) => tuple(v, 3) as V3 | null;
const q4 = (v: unknown) => tuple(v, 4) as Q4 | null;

export function validObjectId(v: unknown): string | null {
  return typeof v === "string" && OBJECT_ID.test(v) ? v : null;
}

/** `pick3d` reply → hit or null (no hit, no stage, or a malformed reply). */
export function sanitizePick3d(sceneId: string, r: unknown): Pick3dResult | null {
  if (!isObj(r)) return null;
  const id = validObjectId(r.id);
  const point = v3(r.point);
  const distance = fin(r.distance);
  if (!id || distance === null || !point) return null;
  return { scene_id: sceneId, id, object: strOr(r.object, null, 128), distance, point };
}

/**
 * Budgets for one `inspect3d` reply (~1000 objects at ~50 nodes each; ≤ 1 M string characters, about 2 MB). The
 * preview agent enforces the size cap before posting (honest code), the host re-checks everything (authoritative).
 */
export const INSPECT3D_LIMITS = { stages: 4, objects: 5000, lights: 64, materials: 1000, clips: 256, labels: 512, totalNodes: 50_000, totalChars: 1_000_000 } as const;

const transform = (v: unknown) => {
  if (!isObj(v)) return null;
  const position = v3(v.position), quaternion = q4(v.quaternion), scale = v3(v.scale);
  return position && quaternion && scale ? { position, quaternion, scale } : null;
};

function object3d(o: unknown) {
  if (!isObj(o)) return null;
  const local = transform(o.local), world = transform(o.world);
  if (!local || !world) return null;
  const id = o.id === null ? null : validObjectId(o.id);
  if (id === null && o.id !== null) return null;
  let bbox: { min: V3; max: V3 } | null = null;
  if (isObj(o.bbox)) {
    const min = v3(o.bbox.min), max = v3(o.bbox.max);
    if (min && max) bbox = { min, max };
  }
  let screen: { x: number; y: number; w: number; h: number; onscreen: boolean } | { offscreen: true; behind: true } | null = null;
  if (isObj(o.screen)) {
    if (o.screen.offscreen === true) screen = { offscreen: true, behind: true };
    else {
      const x = fin(o.screen.x), y = fin(o.screen.y), w = fin(o.screen.w), h = fin(o.screen.h);
      if (x !== null && y !== null && w !== null && h !== null) screen = { x, y, w, h, onscreen: bool(o.screen.onscreen) };
    }
  }
  const out: Rec = {
    id, name: strOr(o.name, null, 128), type: strOr(o.type, "Object3D", 64), parent: strOr(o.parent, null, 128),
    visible: bool(o.visible), local, world, bbox, screen,
    materials: arr(o.materials, 16).filter((m): m is string => typeof m === "string").map((m) => m.slice(0, 128)),
  };
  const tri = fin(o.triangles);
  if (tri !== null) out.triangles = tri;
  if (isObj(o.pinned)) {
    const pinned: Rec = {};
    for (const k of ["position", "rotation", "scale"] as const) {
      const t = v3(o.pinned[k]);
      if (t) pinned[k] = t;
    }
    if (Object.keys(pinned).length) out.pinned = pinned;
  }
  return out;
}

const light = (l: unknown) =>
  isObj(l)
    ? { id: strOr(l.id, null, 128), name: strOr(l.name, null, 128), type: strOr(l.type, "Light", 64), color: strOr(l.color, "#ffffff", 16), intensity: numOr(l.intensity, 0), position: v3(l.position) ?? [0, 0, 0], castShadow: bool(l.castShadow), visible: bool(l.visible) }
    : null;

function material(m: unknown) {
  if (!isObj(m)) return null;
  const textures: Record<string, string> = {};
  if (isObj(m.textures)) for (const k of Object.keys(m.textures).slice(0, 32)) if (typeof m.textures[k] === "string" && k.length <= 64) textures[k] = (m.textures[k] as string).slice(0, 256);
  return {
    name: strOr(m.name, null, 128), type: strOr(m.type, "Material", 64), color: strOr(m.color, null, 16), emissive: strOr(m.emissive, null, 16),
    metalness: fin(m.metalness), roughness: fin(m.roughness), opacity: numOr(m.opacity, 1), transparent: bool(m.transparent),
    transmission: fin(m.transmission), side: numOr(m.side, 0), textures,
  };
}

function clip(c: unknown) {
  if (!isObj(c) || typeof c.clip !== "string") return null;
  const out: Rec = { clip: c.clip.slice(0, 128), duration: numOr(c.duration, 0), tracks: numOr(c.tracks, 0) };
  for (const k of ["start", "end"] as const) if (fin(c[k]) !== null) out[k] = fin(c[k]);
  if (typeof c.loop === "string") out.loop = c.loop.slice(0, 32);
  out.state = isObj(c.state) && typeof c.state.clip === "string" ? { clip: c.state.clip.slice(0, 128), time: numOr(c.state.time, 0), weight: numOr(c.state.weight, 0) } : null;
  return out;
}

function stage(s: unknown) {
  if (!isObj(s) || !Array.isArray(s.objects) || !isObj(s.camera)) return null;
  const L = INSPECT3D_LIMITS;
  const cap = isObj(s.capabilities) ? s.capabilities : {};
  const backend = cap.backend === "webgpu" || cap.backend === "webgl2-node" ? cap.backend : "webgl";
  const cam = s.camera;
  const env = isObj(s.environment) ? s.environment : {};
  const diag = isObj(s.diagnostics) ? s.diagnostics : null;
  const size = tuple(s.size, 2);
  return {
    adapter: strOr(s.adapter, "unknown", 64), frame: numOr(s.frame, 0), time: numOr(s.time, 0), size: size ?? [0, 0],
    capabilities: {
      backend, live: bool(cap.live), three: strOr(cap.three, "?", 16), api: strOr(cap.api, null, 32) ?? undefined,
      renderer: strOr(cap.renderer, null, 256) ?? undefined, vendor: strOr(cap.vendor, null, 256) ?? undefined,
      maxTextureSize: fin(cap.maxTextureSize) ?? undefined, maxSamples: fin(cap.maxSamples),
      adapter: isObj(cap.adapter) ? { vendor: strOr(cap.adapter.vendor, null, 128) ?? undefined, architecture: strOr(cap.adapter.architecture, null, 128) ?? undefined, device: strOr(cap.adapter.device, null, 128) ?? undefined, description: strOr(cap.adapter.description, null, 256) ?? undefined } : null,
      shadows: bool(cap.shadows), toneMapping: numOr(cap.toneMapping, 0), pixelRatio: numOr(cap.pixelRatio, 1),
    },
    camera: {
      type: strOr(cam.type, "PerspectiveCamera", 64), fov: fin(cam.fov), zoom: numOr(cam.zoom, 1), near: numOr(cam.near, 0.1), far: numOr(cam.far, 1000),
      aspect: numOr(cam.aspect, 1), position: v3(cam.position) ?? [0, 0, 0], quaternion: q4(cam.quaternion) ?? [0, 0, 0, 1], direction: v3(cam.direction) ?? [0, 0, -1],
    },
    objects: arr(s.objects, L.objects).map(object3d).filter((o): o is Rec => o !== null),
    lights: arr(s.lights, L.lights).map(light).filter((l) => l !== null),
    materials: arr(s.materials, L.materials).map(material).filter((m) => m !== null),
    clips: arr(s.clips, L.clips).map(clip).filter((c) => c !== null),
    labels: arr(s.labels, L.labels).filter(isObj).map((l) => ({ id: strOr(l.id, null, 128), target: strOr(l.target, null, 128), screen: isObj(l.screen) && fin(l.screen.x) !== null && fin(l.screen.y) !== null ? { x: fin(l.screen.x)!, y: fin(l.screen.y)!, behind: bool(l.screen.behind) } : null })),
    simulations: arr(s.simulations, 16).filter(isObj).map((x) => ({ hz: numOr(x.hz, 0), steps: numOr(x.steps, 0), snapshots: numOr(x.snapshots, 0) })),
    environment: { background: strOr(env.background, null, 64), environment: bool(env.environment), fog: strOr(env.fog, null, 64) },
    diagnostics: diag ? Object.fromEntries(["calls", "triangles", "points", "lines", "geometries", "textures", "programs"].map((k) => [k, fin(diag[k])])) : null,
    assets: arr(s.assets, 64).filter(isObj).map((a) => ({ url: strOr(a.url, "", 512), animations: arr(a.animations, 64).filter((x): x is string => typeof x === "string").map((x) => x.slice(0, 128)), extensions: arr(a.extensions, 64).filter((x): x is string => typeof x === "string").map((x) => x.slice(0, 64)) })),
  };
}

/** total nodes / string characters of a value, stopping as soon as a budget is exceeded (bounded work) */
function withinBudget(v: unknown): boolean {
  const L = INSPECT3D_LIMITS;
  let nodes = 0, chars = 0;
  const stack: unknown[] = [v];
  while (stack.length) {
    const x = stack.pop();
    if (++nodes > L.totalNodes) return false;
    if (typeof x === "string") {
      if ((chars += x.length) > L.totalChars) return false;
    } else if (Array.isArray(x)) {
      if (x.length > L.objects * 2) return false;
      for (let i = 0; i < x.length; i++) stack.push(x[i]);
    } else if (isObj(x)) {
      const keys = Object.keys(x);
      if (keys.length > 256) return false;
      for (const k of keys) {
        chars += k.length;
        stack.push(x[k]);
      }
    }
  }
  return true;
}

/**
 * `inspect3d` reply → stage inspections in the full documented shape, or [] for a reply that is malformed or over
 * budget (INSPECT3D_LIMITS: nodes and string characters, checked before anything is rebuilt).
 */
export function sanitizeInspect3d(r: unknown): Record<string, unknown>[] {
  if (!Array.isArray(r) || r.length > 64 || !withinBudget(r)) return [];
  return r.slice(0, INSPECT3D_LIMITS.stages).map(stage).filter((s): s is NonNullable<ReturnType<typeof stage>> => s !== null);
}
