/**
 * The scene program as an editable timeline: the TypeScript model of the Core's `scene-move` / `scene-retime`
 * (crates/mosio/src/scene_edit.rs, docs/PROJECT-FORMAT.md "Scene order and duration").
 *
 * A scene has no absolute start: scenes play in array order, each starting where the previous one ends minus the
 * transition between them. Moving a block on a timeline is therefore a reorder, resizing it is a duration change,
 * and everything after it ripples. A transition belongs to the scene it leads into and travels with it.
 *
 * Runtimes that edit a manifest themselves (the mock) use `moveScene` / `retimeScene`, so they cannot drift from the
 * Core; a UI uses `sceneBlocks` for what to draw and `sceneDropIndex` for what `index` a drop means. The real Core
 * stays the authority: its result carries the resulting `scenes` layout (`mosio media clips`).
 */
import { withCode } from "./errors.ts";
import type { FrameRate } from "./time.ts";

export type SceneEditScene = {
  readonly id: string;
  readonly frames: number;
};
export type SceneEditTransition = {
  readonly from: string;
  readonly to: string;
  readonly kind: string;
  readonly frames: number;
};

/** One block of the scene program, as `mosio media clips` reports it (`scenes[]`). */
export type SceneBlock = {
  readonly id: string;
  /** label and role when set (the Core reports null when not) */
  readonly title?: string | null;
  readonly role?: string | null;
  readonly index: number;
  /** derived: first frame on the program timeline (transitions overlap, so this is earlier than the previous end) */
  readonly start: number;
  readonly frames: number;
  /** `start + frames` */
  readonly end: number;
  readonly transition_in: SceneEditTransition | null;
  readonly transition_out: SceneEditTransition | null;
  /** shortest the scene can be made: its transitions plus one frame */
  readonly min_frames: number;
  /** false when there is nothing to reorder against (a single scene) */
  readonly movable: boolean;
  readonly retimable: boolean;
};

/** The blocks of a scene program; same numbers as the Core's `scenes` array. */
export function sceneBlocks(scenes: readonly (SceneEditScene & { src?: string })[], transitions: readonly SceneEditTransition[] = []): SceneBlock[] {
  const find = (a: number, b: number) => transitions.find((t) => t.from === scenes[a]!.id && t.to === scenes[b]!.id) ?? null;
  let at = 0;
  return scenes.map((s, i) => {
    const tin = i > 0 ? find(i - 1, i) : null;
    const tout = i + 1 < scenes.length ? find(i, i + 1) : null;
    const b: SceneBlock = {
      id: s.id, index: i, start: at, frames: s.frames, end: at + s.frames, transition_in: tin, transition_out: tout,
      min_frames: (tin?.frames ?? 0) + (tout?.frames ?? 0) + 1, movable: scenes.length > 1, retimable: true,
    };
    at += s.frames - (tout?.frames ?? 0);
    return b;
  });
}

/**
 * The `index` a drop means: where the dragged block lands among the OTHER blocks when its centre is at `centreFrame`
 * (a block goes after every other block whose own centre is before it). Always within `0..scenes.length - 1`.
 */
export function sceneDropIndex(blocks: readonly SceneBlock[], id: string, centreFrame: number): number {
  let n = 0;
  for (const b of blocks) if (b.id !== id && (b.start + b.end) / 2 < centreFrame) n++;
  return n;
}

export class SceneEditError extends Error {
  constructor(
    readonly code: string,
    message: string,
  ) {
    super(withCode(code, message));
  }
}

/** `90`, `90f` (frames) or `3s`, `1.5s`, `3/2s` (seconds) → whole frames; seconds round as `floor(s * num / den + 1/2)`. */
export function parseSceneDuration(d: number | string, rate: FrameRate): number {
  let frames: bigint;
  if (typeof d === "number") {
    if (!Number.isSafeInteger(d)) throw new SceneEditError("E_DURATION", `${d} is not a whole number of frames`);
    frames = BigInt(d);
  } else {
    const t = d;
    const sec = /^([0-9]+(?:\.[0-9]{1,9})?|[0-9]+\/[0-9]+)s$/.exec(t);
    const fr = /^([0-9]+)f?$/.exec(t);
    if (sec) {
      const v = sec[1]!;
      let a: string;
      let b = "1";
      if (v.includes("/")) [a, b] = v.split("/") as [string, string];
      else if (v.includes(".")) {
        const [ip, fp] = v.split(".") as [string, string];
        a = ip + fp;
        b = "1" + "0".repeat(fp.length);
      } else a = v;
      if (BigInt(b) === 0n) throw new SceneEditError("E_DURATION", `'${d}' has a zero denominator`);
      const num = BigInt(a) * BigInt(rate.num);
      const den = BigInt(b) * BigInt(rate.den);
      frames = (2n * num + den) / (2n * den);
    } else if (fr) frames = BigInt(fr[1]!);
    else throw new SceneEditError("E_DURATION", `'${d}' is not a duration (use frames such as 90 or 90f, or seconds such as 3s, 1.5s, 3/2s)`);
  }
  if (frames < 1n) throw new SceneEditError("E_DURATION", `'${d}' is less than one frame`);
  if (frames > 1_000_000n) throw new SceneEditError("E_DURATION", `'${d}' is more than 1000000 frames`);
  return Number(frames);
}

export interface SceneProgram<S extends SceneEditScene, T extends SceneEditTransition> {
  scenes: S[];
  transitions: T[];
}

/** what the format refuses about a scene program (the Core's `check`: E_TRANSITION_*, E_SCENE_FRAMES) */
export function sceneProgramError(scenes: readonly SceneEditScene[], transitions: readonly SceneEditTransition[]): string | null {
  const pos = (id: string) => scenes.findIndex((s) => s.id === id);
  for (const t of transitions) {
    const a = pos(t.from);
    const b = pos(t.to);
    if (a < 0 || b < 0) return `E_TRANSITION_SCENE: transition ${t.from}>${t.to} names an unknown scene`;
    if (b !== a + 1) return `E_TRANSITION_ORDER: transition ${t.from}>${t.to} joins scenes that are not adjacent`;
    const min = Math.min(scenes[a]!.frames, scenes[b]!.frames);
    if (t.frames < 1 || t.frames > min) return `E_TRANSITION_FRAMES: transition ${t.from}>${t.to} has ${t.frames} frames (allowed 1..=${min})`;
  }
  for (const b of sceneBlocks(scenes, transitions)) {
    if (b.min_frames - 1 >= b.frames) return `E_SCENE_FRAMES: scene '${b.id}' has ${b.frames} frames but its transitions take ${b.min_frames - 1}`;
  }
  return null;
}

export type SceneRetargeted = { from: [string, string]; to: string; kind: string; frames: number };
export type SceneDropped = { from: string; to: string; kind: string; frames: number };

export interface SceneMoveResult<S extends SceneEditScene, T extends SceneEditTransition> extends SceneProgram<S, T> {
  changed: boolean;
  /** entry transitions re-attached to a new predecessor; same shape as the Core's `retargeted_transitions` */
  retargeted_transitions: SceneRetargeted[];
  /** entry transitions of a scene that became the first: nothing to lead in from; same shape as the Core's `dropped_transitions` */
  dropped_transitions: SceneDropped[];
}

/** `scene-move`: put scene `id` at zero-based position `index`; its entry transition travels with it. Pure. */
export function moveScene<S extends SceneEditScene, T extends SceneEditTransition>(
  scenes: readonly S[],
  transitions: readonly T[],
  id: string,
  index: number,
): SceneMoveResult<S, T> {
  const from = scenes.findIndex((s) => s.id === id);
  if (from < 0) throw new SceneEditError("E_UNKNOWN_SCENE", `no scene '${id}' (scenes: ${scenes.map((s) => s.id).join(", ")})`);
  if (!Number.isSafeInteger(index) || index < 0 || index >= scenes.length) throw new SceneEditError("E_SCENE_INDEX", `index ${index} is outside 0..${scenes.length} (the project has ${scenes.length} scenes)`);
  if (from === index) return { scenes: [...scenes], transitions: [...transitions], changed: false, retargeted_transitions: [], dropped_transitions: [] };
  const next = [...scenes];
  next.splice(index, 0, next.splice(from, 1)[0]!);
  const kept = new Set<number>();
  const retargeted: SceneMoveResult<S, T>["retargeted_transitions"] = [];
  const out: T[] = [];
  for (let i = 1; i < next.length; i++) {
    const k = transitions.findIndex((t) => t.to === next[i]!.id);
    if (k < 0) continue;
    kept.add(k);
    const t = transitions[k]!;
    if (t.from !== next[i - 1]!.id) retargeted.push({ from: [t.from, next[i - 1]!.id], to: t.to, kind: t.kind, frames: t.frames });
    out.push({ ...t, from: next[i - 1]!.id });
  }
  return { scenes: next, transitions: out, changed: true, retargeted_transitions: retargeted, dropped_transitions: transitions.filter((_, k) => !kept.has(k)).map((t) => ({ from: t.from, to: t.to, kind: t.kind, frames: t.frames })) };
}

/** `scene-retime`: set the length of scene `id`; later scenes ripple. Pure; the result is not validated (see `sceneProgramError`). */
export function retimeScene<S extends SceneEditScene>(scenes: readonly S[], id: string, duration: number | string, rate: FrameRate): { scenes: S[]; changed: boolean } {
  const i = scenes.findIndex((s) => s.id === id);
  if (i < 0) throw new SceneEditError("E_UNKNOWN_SCENE", `no scene '${id}' (scenes: ${scenes.map((s) => s.id).join(", ")})`);
  const frames = parseSceneDuration(duration, rate);
  return { scenes: scenes.map((s, k) => (k === i ? { ...s, frames } : s)), changed: scenes[i]!.frames !== frames };
}

/** The `edited` summary of a scene op, in the Core's shape (`mosio edit scene-move|scene-retime`). */
export function sceneEditSummary(op: "scene-move" | "scene-retime", scene: string, r: { changed: boolean; index?: [number, number]; frames?: [number, number]; retargeted_transitions?: SceneRetargeted[]; dropped_transitions?: SceneDropped[] }) {
  return { op, scene, changed: r.changed, ...(r.index ? { index: r.index } : {}), ...(r.frames ? { frames: r.frames } : {}), ...(r.retargeted_transitions ? { retargeted_transitions: r.retargeted_transitions, dropped_transitions: r.dropped_transitions ?? [] } : {}) };
}
