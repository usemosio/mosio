/**
 * Global timeline layout derived from a project's scenes and transitions.
 *
 * This is a pure, read-only projection of the Core's layout (crates/mosio/src/export.rs `plan`):
 *   - scenes are placed in array order;
 *   - a transition A→B overlaps the last `t` frames of A with the first `t` frames of B;
 *   - total = Σ scene frames − Σ transition frames (project.rs `total_frames`);
 *   - during transition frame k (0-based of n) A shows local frame `A.frames − n + k`, B shows local `k`,
 *     and the blend progress is (k+1)/(n+1) (export.rs `blend`).
 * It never stores or mutates state: the Rust Core stays the authority. Contract tests compare it with Core output.
 */
import type { FrameRange } from "./time.ts";

export const TRANSITION_KINDS = ["crossfade", "wipe-left", "push-left"] as const;
export type TransitionKind = (typeof TRANSITION_KINDS)[number];

export interface LayoutSceneInput {
  readonly id: string;
  readonly frames: number;
}
export interface LayoutTransitionInput {
  readonly from: string;
  readonly to: string;
  readonly kind: string;
  readonly frames: number;
}

export interface SceneSpan {
  readonly id: string;
  readonly index: number;
  /** global frames covered by the scene, including transition overlaps */
  readonly range: FrameRange;
  readonly frames: number;
}

export interface TransitionSpan {
  readonly from: string;
  readonly to: string;
  readonly kind: string;
  readonly frames: number;
  readonly range: FrameRange;
}

export interface TimelineLayout {
  readonly totalFrames: number;
  readonly scenes: readonly SceneSpan[];
  readonly transitions: readonly TransitionSpan[];
}

/** One layer visible at a global frame. `opacity`/`progress` describe how the Core composites it. */
export interface FrameLayer {
  readonly sceneId: string;
  readonly sceneIndex: number;
  readonly localFrame: number;
  readonly role: "solo" | "outgoing" | "incoming";
}

export interface FrameResolution {
  readonly frame: number;
  readonly layers: readonly FrameLayer[];
  readonly transition: (TransitionSpan & { readonly k: number; readonly progress: { num: number; den: number } }) | null;
}

export function layoutTimeline(scenes: readonly LayoutSceneInput[], transitions: readonly LayoutTransitionInput[]): TimelineLayout {
  const find = (a: string, b: string) => transitions.find((t) => t.from === a && t.to === b);
  const spans: SceneSpan[] = [];
  const tspans: TransitionSpan[] = [];
  let cursor = 0;
  scenes.forEach((s, i) => {
    const start = cursor;
    spans.push({ id: s.id, index: i, frames: s.frames, range: { start, end: start + s.frames } });
    const next = scenes[i + 1];
    const t = next ? find(s.id, next.id) : undefined;
    const overlap = t ? t.frames : 0;
    if (t) tspans.push({ from: t.from, to: t.to, kind: t.kind, frames: t.frames, range: { start: start + s.frames - overlap, end: start + s.frames } });
    cursor = start + s.frames - overlap;
  });
  const sum = scenes.reduce((a, s) => a + s.frames, 0) - transitions.reduce((a, t) => a + t.frames, 0);
  return { totalFrames: Math.max(0, sum), scenes: spans, transitions: tspans };
}

/** Which scene(s) and scene-local frame(s) make up global `frame`. Out-of-range frames clamp to the ends. */
export function resolveFrame(layout: TimelineLayout, frame: number): FrameResolution {
  const f = Math.max(0, Math.min(layout.totalFrames - 1, frame));
  for (const t of layout.transitions) {
    if (f >= t.range.start && f < t.range.end) {
      const a = layout.scenes.find((s) => s.id === t.from)!;
      const b = layout.scenes.find((s) => s.id === t.to)!;
      const k = f - t.range.start;
      return {
        frame: f,
        layers: [
          { sceneId: a.id, sceneIndex: a.index, localFrame: a.frames - t.frames + k, role: "outgoing" },
          { sceneId: b.id, sceneIndex: b.index, localFrame: k, role: "incoming" },
        ],
        transition: { ...t, k, progress: { num: k + 1, den: t.frames + 1 } },
      };
    }
  }
  const s = layout.scenes.find((x) => f >= x.range.start && f < x.range.end) ?? layout.scenes[layout.scenes.length - 1];
  if (!s) return { frame: f, layers: [], transition: null };
  return { frame: f, layers: [{ sceneId: s.id, sceneIndex: s.index, localFrame: f - s.range.start, role: "solo" }], transition: null };
}

/** Global frame of a scene-local frame. */
export function sceneToGlobal(layout: TimelineLayout, sceneId: string, localFrame: number): number {
  const s = layout.scenes.find((x) => x.id === sceneId);
  if (!s) throw new RangeError(`E_UNKNOWN_SCENE: ${sceneId}`);
  return s.range.start + localFrame;
}

/** Global frame ranges a set of changed scenes covers (used for changed-range visualisation in comparisons). */
export function rangesForScenes(layout: TimelineLayout, sceneIds: Iterable<string>): FrameRange[] {
  const ids = new Set(sceneIds);
  const ranges = layout.scenes.filter((s) => ids.has(s.id)).map((s) => ({ ...s.range }));
  ranges.sort((a, b) => a.start - b.start);
  const merged: FrameRange[] = [];
  for (const r of ranges) {
    const last = merged[merged.length - 1];
    if (last && r.start <= last.end) merged[merged.length - 1] = { start: last.start, end: Math.max(last.end, r.end) };
    else merged.push(r);
  }
  return merged;
}
