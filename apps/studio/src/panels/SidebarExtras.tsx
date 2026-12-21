/**
 * The simple sidebar's lower parts: the project's review notes (click to go to one) and a footer that says what your
 * agent sees right now (the same focus `mosio focus` and the studio_focus MCP tool read).
 */
import { sceneIndexAt } from "../state/model.ts";
import { useSyncExternalStore } from "react";
import { formatShort } from "@mosio/protocol";
import { cn } from "@mosio/ui";
import { useNotes, useNotesStore } from "../notes/use-notes.ts";
import { noteNumber } from "../notes/logic.ts";
import { useStudio, useStudioContext } from "../state/react.ts";

export function NotesList() {
  const { store, support } = useNotesStore();
  const notes = useNotes((s) => s.notes);
  const selected = useNotes((s) => s.selected);
  const scenes = useStudio((s) => s.project?.snapshot?.scenes ?? []);
  const rate = useStudio((s) => s.project?.snapshot?.composition.rate ?? { num: 30, den: 1 });
  if (!support.read) return null;
  const open = notes.filter((n) => n.status === "open");
  return (
    <div className="flex flex-col pb-1.5" data-testid="nav-notes">
      <div className="flex h-8 items-center gap-2 px-3 text-text-secondary">
        <span className="flex-1 text-[11px] font-medium tracking-(--tracking-label) uppercase">Notes</span>
        <span className="text-xs tabular-nums">{open.length}</span>
      </div>
      {open.length === 0 ? (
        <span className="px-3 pb-1 text-[11px] text-text-secondary">No open notes. Use the pen under the preview to leave one.</span>
      ) : (
        <div role="list" aria-label="Notes" className="flex flex-col px-1.5">
          {open.map((n) => {
            const scene = scenes[sceneIndexAt(scenes, n.time.frame)];
            return (
              <button
                key={n.id}
                type="button"
                role="listitem"
                onClick={() => (store.select(n.id), store.seek(n.time.frame))}
                className={cn("flex items-center gap-2 rounded-md px-2 py-1.5 text-left outline-none hover:bg-surface-hover focus-visible:ring-2 focus-visible:ring-accent-blue-edge", selected === n.id && "bg-surface-card ring-1 ring-border-default")}
                data-testid={`nav-note-${n.id}`}
              >
                <span className="flex size-5 shrink-0 items-center justify-center rounded-full bg-accent-amber text-[10px] font-bold text-surface-ground">{noteNumber(n.id)}</span>
                <span className="flex min-w-0 flex-1 flex-col">
                  <span className="truncate text-[13px] text-text-primary">{n.text || "Empty note"}</span>
                  <span className="text-[11px] text-text-secondary tabular-nums">
                    {scene ? `${scene.id} · ` : ""}
                    {formatShort(n.time.frame, rate)}
                  </span>
                </span>
              </button>
            );
          })}
        </div>
      )}
    </div>
  );
}

/** "what your agent sees": the scene under the playhead, the time, and the selection if any */
export function FocusFooter() {
  const { player } = useStudioContext();
  const snap = useStudio((s) => s.project?.snapshot ?? null);
  const sel = useStudio((s) => s.selection?.elementId ?? null);
  const hasHost = useStudio((s) => s.host.available);
  const frame = useSyncExternalStore(player.frame.subscribe.bind(player.frame), () => player.frame.get());
  if (!snap) return null;
  const i = sceneIndexAt(snap.scenes, frame);
  const scene = i >= 0 ? snap.scenes[i]! : null;
  return (
    <div className="flex shrink-0 flex-col gap-0.5 border-t border-border-default px-3 py-2 text-[11px] text-text-secondary" data-testid="focus-footer">
      <span className="truncate text-xs text-text-primary">
        {scene ? `Scene ${i + 1}: ${scene.id}` : "—"}
        {sel ? ` · ${sel.split("/").pop()}` : ""}
      </span>
      <span className="tabular-nums">at {formatShort(frame, snap.composition.rate)}</span>
      {hasHost && <span title="Claude Code / Codex read this with `mosio focus` or the studio_focus MCP tool">Your agent sees this</span>}
    </div>
  );
}
