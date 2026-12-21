/**
 * Camera rig data for the Studio's camera view: what a scene's `application/mosio-camera` block solves to, as reported by
 * the preview agent's `camera` op (docs/PROJECT-FORMAT.md "Camera"). The reply comes from composition-realm code, so it is
 * sanitized and bounded here before anything draws it. All boxes and points are in stage px, times in scene seconds.
 */
export interface CameraBox {
  x: number;
  y: number;
  w: number;
  h: number;
}
/** a place the camera aims at: one element or a group, with its box */
export interface CameraStop {
  ids: string[];
  box: CameraBox;
  /** tour stops: when the move to it starts, how long it moves and holds (s, from the shot's start) */
  start?: number;
  move?: number;
  hold?: number;
  holdAuto?: boolean;
}
export interface CameraShot {
  index: number;
  kind: string;
  at: number;
  dur: number;
  stops: CameraStop[];
}
export interface CameraSample {
  t: number;
  cx: number;
  cy: number;
  z: number;
}
export interface CameraPlan {
  /** the frame (viewport) and the stage it films, in px */
  W: number;
  H: number;
  SW: number;
  SH: number;
  /** when the last main shot ends (s) */
  end: number;
  shots: CameraShot[];
  /** the frame centre and zoom over the scene, in time order */
  path: CameraSample[];
  /** the elements a stop can be aimed at (data-mosio-id, unscoped as the camera block names them) */
  elements: { id: string; box: CameraBox }[];
  error: { code: string; message: string } | null;
}

const MAX_SHOTS = 64;
const MAX_STOPS = 64;
const MAX_SAMPLES = 20_000;
const isObj = (x: unknown): x is Record<string, unknown> => !!x && typeof x === "object" && !Array.isArray(x);
const fin = (x: unknown): x is number => typeof x === "number" && Number.isFinite(x);
const num = (x: unknown, d = 0) => (fin(x) ? x : d);
const str = (x: unknown, max = 200) => (typeof x === "string" ? x.slice(0, max) : "");
const box = (x: unknown): CameraBox | null => (isObj(x) && fin(x.x) && fin(x.y) && fin(x.w) && fin(x.h) && x.w >= 0 && x.h >= 0 ? { x: x.x, y: x.y, w: x.w, h: x.h } : null);

function stop(x: unknown): CameraStop | null {
  if (!isObj(x)) return null;
  const b = box(x.box);
  if (!b) return null;
  const ids = Array.isArray(x.ids) ? x.ids.slice(0, 16).map((i) => str(i, 128)).filter(Boolean) : [];
  const s: CameraStop = { ids, box: b };
  if (fin(x.start)) s.start = x.start;
  if (fin(x.move)) s.move = Math.max(0, x.move);
  if (fin(x.hold)) s.hold = Math.max(0, x.hold);
  if (typeof x.holdAuto === "boolean") s.holdAuto = x.holdAuto;
  return s;
}

/** the agent's `camera` reply as a plan, or null (no camera, or a reply that is not one) */
export function sanitizeCameraPlan(r: unknown): CameraPlan | null {
  if (!isObj(r)) return null;
  const W = num(r.W), H = num(r.H);
  if (!(W > 0 && H > 0)) return null;
  const shots: CameraShot[] = (Array.isArray(r.shots) ? r.shots.slice(0, MAX_SHOTS) : []).filter(isObj).map((s) => ({
    index: Math.max(0, Math.floor(num(s.index))),
    kind: str(s.kind, 32),
    at: Math.max(0, num(s.at)),
    dur: Math.max(0, num(s.dur, 0) === Infinity ? 0 : num(s.dur)),
    stops: (Array.isArray(s.stops) ? s.stops.slice(0, MAX_STOPS) : []).map(stop).filter((x): x is CameraStop => x !== null),
  }));
  const path: CameraSample[] = [];
  for (const p of Array.isArray(r.path) ? r.path.slice(0, MAX_SAMPLES) : []) {
    if (isObj(p) && fin(p.t) && fin(p.cx) && fin(p.cy) && fin(p.z) && p.z > 0 && (!path.length || p.t > path[path.length - 1]!.t)) path.push({ t: p.t, cx: p.cx, cy: p.cy, z: p.z });
  }
  const elements = (Array.isArray(r.elements) ? r.elements.slice(0, 500) : []).filter(isObj).map((x) => ({ id: str(x.id, 128), box: box(x.box) })).filter((x): x is { id: string; box: CameraBox } => !!x.id && x.box !== null);
  const e = isObj(r.error) ? { code: /^E_[A-Z0-9_]+$/.test(str(r.error.code, 64)) ? str(r.error.code, 64) : "E_CAMERA_BAD_SHOT", message: str(r.error.message, 400) } : null;
  return { W, H, SW: num(r.SW, W) > 0 ? num(r.SW, W) : W, SH: num(r.SH, H) > 0 ? num(r.SH, H) : H, end: Math.max(0, num(r.end)), shots, path, elements, error: e };
}

/** the frame centre and zoom at scene time t (linear between samples, held at the ends); null without samples */
export function cameraAt(plan: CameraPlan, t: number): CameraSample | null {
  const p = plan.path;
  if (!p.length) return null;
  if (t <= p[0]!.t) return p[0]!;
  if (t >= p[p.length - 1]!.t) return p[p.length - 1]!;
  let lo = 0, hi = p.length - 1;
  while (hi - lo > 1) {
    const mid = (lo + hi) >> 1;
    if (p[mid]!.t <= t) lo = mid;
    else hi = mid;
  }
  const a = p[lo]!, b = p[hi]!, k = (t - a.t) / (b.t - a.t);
  // zoom is interpolated in log space, like the solver mixes it
  return { t, cx: a.cx + (b.cx - a.cx) * k, cy: a.cy + (b.cy - a.cy) * k, z: Math.exp(Math.log(a.z) + (Math.log(b.z) - Math.log(a.z)) * k) };
}

/** the part of the stage the camera films for a sample, in stage px */
export function frameRect(plan: CameraPlan, s: CameraSample): CameraBox {
  const w = plan.W / s.z, h = plan.H / s.z;
  return { x: s.cx - w / 2, y: s.cy - h / 2, w, h };
}

/** the smallest element whose box holds the point, other than `except` (a stop's own targets) */
export function elementAt(plan: CameraPlan, x: number, y: number, except: readonly string[] = []): string | null {
  const skip = new Set(except.map((i) => i.replace(/^#/, "")));
  let best: { id: string; area: number } | null = null;
  for (const el of plan.elements) {
    const b = el.box;
    if (skip.has(el.id) || x < b.x || x > b.x + b.w || y < b.y || y > b.y + b.h) continue;
    const area = b.w * b.h;
    if (!best || area < best.area) best = { id: el.id, area };
  }
  return best?.id ?? null;
}

/** main shots only (shake, handheld and parallax ride on top of them) */
export const OVERLAY_SHOTS = new Set(["shake", "handheld", "parallax"]);
