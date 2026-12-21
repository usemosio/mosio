/**
 * Scene stills: one Core-rendered frame from each scene (its middle, at most 2 s in) (`preview.frame`, exact), per version. Kept for
 * the page's life and shared by the Storyboard cards and the timeline's scene blocks, so a still is rendered once.
 */
import { useEffect, useState } from "react";
import type { StudioController } from "./controller.ts";

type Scene = { id: string; frames: number };

const cache = new Map<string, string | null>();
/** the newest still each scene had, shown while a new version's still is coming (no flash back to a placeholder) */
const lastGood = new Map<string, string>();
const pending = new Map<string, Promise<void>>();
const listeners = new Set<() => void>();

/**
 * Which frame stands for a scene: the middle, but no later than 2 s in. The Core plays a scene from its start up to
 * the frame it renders, so a frame deep into a long scene costs many seconds (48 s measured for a footage scene).
 */
function stillFrame(s: Scene, controller: StudioController) {
  const r = controller.state.project?.snapshot?.composition.rate ?? { num: 30, den: 1 };
  return Math.min(Math.floor(s.frames / 2), Math.round((2 * r.num) / r.den));
}

/**
 * The picture to show for a still: the Core's small JPEG (`thumbnail`, ~960 px, cached by the browser) when it sends
 * one, else the full lossless PNG. Export and Compare keep `image_url`.
 */
export const stillUrl = (f: { image_url: string; thumbnail?: { url: string } | null }) => f.thumbnail?.url ?? f.image_url;

const keyOf = (revision: string, s: Scene) => `${revision}:${s.id}:${s.frames}`;

function load(controller: StudioController, revision: string, s: Scene): Promise<void> {
  const key = keyOf(revision, s);
  if (cache.has(key)) return Promise.resolve();
  let p = pending.get(key);
  if (!p) {
    const h = controller.handle;
    if (!h) return Promise.resolve();
    // stills come one after another: one that never answers must not hold the rest back
    const timeout = new Promise<never>((_, reject) => setTimeout(() => reject(new Error("still timed out")), 90_000));
    p = Promise.race([h.preview.frame({ scene_id: s.id, frame: stillFrame(s, controller), revision_id: null }), timeout])
      .then(
        (f) => {
          cache.set(key, stillUrl(f));
          lastGood.set(s.id, stillUrl(f));
        },
        // a failed still is not remembered: the next view of this version tries again
        () => undefined,
      )
      .finally(() => {
        pending.delete(key);
        for (const fn of listeners) fn();
      });
    pending.set(key, p);
  }
  return p;
}

type BoardStill = { scene_id: string; frame: number; image_url: string; thumbnail?: { url: string } | null };
type BoardApi = { board?: (p: { shots: { scene_id: string; frames: number[] }[]; revision_id?: string | null }) => Promise<{ stills: BoardStill[] }> };
const boardPending = new Map<string, Promise<boolean>>();

/** every missing still of a version in one `preview.board` call; false when the Core has no board (or it failed) */
function loadBoard(controller: StudioController, revision: string, scenes: readonly Scene[]): Promise<boolean> {
  const h = controller.handle;
  const board = (h?.preview as BoardApi | undefined)?.board;
  const supported = controller.state.connection.capabilities?.features["preview.board"]?.supported === true;
  const missing = scenes.filter((s) => !cache.has(keyOf(revision, s)));
  if (!h || !board || !supported) return Promise.resolve(false);
  if (!missing.length) return Promise.resolve(true);
  const key = `${revision}:${missing.map((s) => keyOf(revision, s)).join("|")}`;
  let p = boardPending.get(key);
  if (!p) {
    const shots = missing.slice(0, 32).map((s) => ({ scene_id: s.id, frames: [stillFrame(s, controller)] }));
    p = board
      .call(h.preview, { shots, revision_id: null })
      .then(
        (r) => {
          for (const st of r.stills) {
            const s = missing.find((x) => x.id === st.scene_id);
            if (!s) continue;
            cache.set(keyOf(revision, s), stillUrl(st));
            lastGood.set(s.id, stillUrl(st));
          }
          return true;
        },
        () => false,
      )
      .finally(() => {
        boardPending.delete(key);
        for (const fn of listeners) fn();
      });
    boardPending.set(key, p);
  }
  return p;
}

/** a getter: the still's URL, null when it could not be rendered, undefined while it is coming */
export function useSceneStills(controller: StudioController, scenes: readonly Scene[], revision: string | null) {
  const [, bump] = useState(0);
  useEffect(() => {
    const fn = () => bump((x) => x + 1);
    listeners.add(fn);
    return () => void listeners.delete(fn);
  }, []);
  useEffect(() => {
    if (!revision) return;
    let alive = true;
    void (async () => {
      // a Core with preview.board renders every scene's still in one renderer session (seconds, not a minute)
      await loadBoard(controller, revision, scenes);
      // then one at a time for whatever is still missing (no board, a failed board, more than 32 scenes): the Core
      // renders stills in order, the first scenes come first; a still already in the cache is skipped at once
      for (const s of scenes) {
        if (!alive) return;
        await load(controller, revision, s);
      }
    })();
    return () => {
      alive = false;
    };
  }, [controller, controller.handle, scenes, revision]);
  return (s: Scene) => (revision ? (cache.get(keyOf(revision, s)) ?? lastGood.get(s.id)) : undefined);
}
