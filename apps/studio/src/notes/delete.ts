/** Delete a note from the note card or the timeline lane, with "Urungkan" in the toast and the focus kept sane. */
import type { NoteData } from "@mosio/protocol";
import type { ToastQueue } from "@mosio/ui";
import { canDeleteNote } from "./logic.ts";
import type { NotesStore } from "./store.ts";

/** the focus after a delete: the next note (or the one before), in the place the delete came from; else the lane */
function focusAfter(next: string | null, from: "card" | "lane") {
  requestAnimationFrame(() => {
    const q = (s: string) => document.querySelector<HTMLElement>(s);
    const target = next ? (from === "lane" ? q(`[data-testid="note-marker-${next}"]`) : q(`[data-testid="note-jump-${next}"]`)) : null;
    (target ?? q('[data-testid="notes-lane"]') ?? q('[data-testid="note-composer-input"]'))?.focus();
  });
}

export async function deleteNoteWithUndo(store: NotesStore, toasts: ToastQueue, id: string, from: "card" | "lane"): Promise<void> {
  const s = store.get();
  const n = s.notes.find((x) => x.id === id);
  if (!n) return;
  if (!canDeleteNote(n)) {
    toasts.show({ tone: "info", message: n.author.kind === "human" ? "Catatan ini sudah dibalas agent, jadi tidak bisa dihapus. Tandai selesai saja." : "Catatan dari agent tidak bisa dihapus." });
    return;
  }
  // the neighbour in time order (the order of the cards and of the pins)
  const order: NoteData[] = [...s.notes].sort((a, b) => a.time.frame - b.time.frame || Number(a.id.slice(1)) - Number(b.id.slice(1)));
  const i = order.findIndex((x) => x.id === id);
  const next = order[i + 1]?.id ?? order[i - 1]?.id ?? null;
  const gone = await store.remove(id);
  if (!gone) {
    const why = store.get().writeError;
    toasts.show({ tone: "error", message: why ? `Catatan tidak jadi dihapus. ${why}` : "Catatan tidak jadi dihapus." });
    return;
  }
  focusAfter(next, from);
  toasts.show({
    tone: "info",
    message: "Catatan dihapus",
    action: {
      label: "Urungkan",
      run: () => {
        void store.restore(gone).then((ok) => {
          if (!ok) toasts.show({ tone: "error", message: "Catatan tidak bisa dikembalikan." });
        });
      },
    },
  });
}
