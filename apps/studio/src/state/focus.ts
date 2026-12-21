/**
 * Focus bridge: the agent works outside Studio (Claude Code, Codex, ... in the project folder), so Studio tells it
 * what the person is looking at. On every change of selection, playhead or scene the page posts a focus update to its
 * host (trailing 250 ms debounce, and once when the selection is cleared); agents read it with `mosio focus` or the
 * `studio_focus` MCP tool. A host without the endpoint answers 404: the bridge then stops for this page.
 */
import { sceneIndexAt } from "./model.ts";
import type { Player } from "@mosio/player";
import type { StudioController } from "./controller.ts";
import type { FocusPost } from "./host-client.ts";
import { notesStoreOf } from "../notes/use-notes.ts";
import { liveContext } from "./react.ts";

const DEBOUNCE_MS = 250;

export function startFocusBridge(controller: StudioController, player: Player, post: (u: FocusPost) => Promise<unknown>): () => void {
  const notes = notesStoreOf(controller);
  let timer: ReturnType<typeof setTimeout> | null = null;
  let stopped = false;
  let last = "";
  const send = () => {
    timer = null;
    if (stopped) return;
    const st = controller.state;
    const snap = st.project?.snapshot;
    if (!st.project?.id || !snap) return;
    const frame = player.frame.get();
    const rate = snap.composition.rate;
    const scene = snap.scenes[sceneIndexAt(snap.scenes, frame)]?.id ?? null;
    const update: FocusPost = {
      projectId: st.project.id,
      // the active mark (pin / box / drawing) or the selected element, as the Player describes it right now
      selection: liveContext(player) ?? st.selection?.payload ?? null,
      playhead: Number.isFinite(frame) ? { frame, time_s: (frame * rate.den) / rate.num } : null,
      scene_id: scene,
      // the review note open in the Studio, so an agent acts on the right comment
      note_id: notes.get().selected ?? null,
    };
    const key = JSON.stringify(update);
    if (key === last) return;
    last = key;
    post(update).catch((e: unknown) => {
      // an older host has no focus endpoint: stop instead of retrying every change
      if (String((e as { code?: string }).code ?? "").match(/E_HTTP_404|E_NOT_FOUND/)) stopped = true;
      last = "";
    });
  };
  const schedule = () => {
    if (stopped) return;
    if (timer) clearTimeout(timer);
    timer = setTimeout(send, DEBOUNCE_MS);
  };
  const offs = [notes.subscribe(schedule), player.store.select((s) => [s.activeAnnotation, s.annotations.length] as const, schedule, (a, b) => a[0] === b[0] && a[1] === b[1]), controller.store.select((s) => s.selection, schedule), controller.store.select((s) => s.project?.id ?? null, schedule), player.frame.subscribe(schedule)];
  return () => {
    stopped = true;
    if (timer) clearTimeout(timer);
    offs.forEach((off) => off());
  };
}
