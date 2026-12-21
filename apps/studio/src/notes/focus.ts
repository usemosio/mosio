/** Picking a note (in the list, on the timeline pins): select it, put the playhead on it and stop playback. Picking it again lets go. */
import { useStudioContext } from "../state/react.ts";
import type { NoteData } from "@mosio/protocol";
import { kindOf } from "./draw.ts";
import { useNotesStore } from "./use-notes.ts";

/** a transition note opens a few frames before its clip, so the change itself is on screen */
const LEAD_FRAMES = 12;

export function useFocusNote() {
  const { store } = useNotesStore();
  const { player } = useStudioContext();
  return (n: NoteData) => {
    if (store.get().selected === n.id) return store.select(null);
    store.select(n.id);
    store.seek(kindOf(n) === "transition" ? Math.max(0, n.time.frame - LEAD_FRAMES) : n.time.frame);
    player.pause();
  };
}

/**
 * Hand the keyboard to the composer. Where the notes are a sheet (narrow Studio) it is closed: ask the workspace to open
 * it (it focuses the composer once it is open); otherwise focus the textarea at once.
 */
export function focusComposer() {
  const area = document.querySelector<HTMLTextAreaElement>('[data-testid="note-composer-input"]');
  if (area && !area.closest("[inert]")) return area.focus();
  window.dispatchEvent(new Event("rv:open-notes"));
}
