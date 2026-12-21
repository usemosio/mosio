/**
 * The drawing toolbar above the frame: Coret, Kotak, Panah (D, R, A), four colours (1–4), undo of the last drawing step (Ctrl+Z: a new drawing, a removal or a clear) and clear (which can be
 * undone from its toast, "Urungkan"). A picked drawing (a click on it, or the ✎ count) goes with Delete, ← → move the pick; Esc drops the pick,
 * then puts the tool down. Dimmed while an older version is shown (read-only).
 */
import { useEffect, type ReactElement, type ReactNode } from "react";
import { Tip, type ToastQueue } from "@mosio/ui";
import { useStudio, useStudioContext } from "../state/react.ts";
import { DRAW_COLORS, DRAW_TOOLS, drawingName, type DrawTool } from "./draw.ts";
import type { NotesStore } from "./store.ts";
import { useNotes, useNotesStore } from "./use-notes.ts";

const ICON: Record<DrawTool, ReactElement> = {
  pen: <path d="M11 2.5 13.5 5 6 12.5H3.5V10z" />,
  rect: <rect x="2.5" y="3.5" width="11" height="9" rx="2" />,
  arrow: <path d="M3 13 13 3M7 3h6v6" />,
};
const Svg = ({ children }: { children: ReactNode }) => (
  <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" aria-hidden>
    {children}
  </svg>
);

/** remove one drawing of the note being written, with "Urungkan" in the toast */
export function removeDrawingWithUndo(store: NotesStore, toasts: ToastQueue, i: number) {
  const d = store.removeDrawing(i);
  // the × that was pressed is gone: the focus goes to the drawing count, or to the words when no drawing is left
  requestAnimationFrame(() => (document.querySelector<HTMLElement>('[data-testid="note-composer-drawings"]') ?? document.querySelector<HTMLElement>('[data-testid="note-composer-input"]'))?.focus());
  if (d) toasts.show({ tone: "info", message: `${drawingName(d)} dihapus`, action: { label: "Urungkan", run: () => store.insertDrawing(i, d) } });
}

/** set while a drawing toolbar is on screen: Ctrl+Z takes back a drawing step first, before the project's own undo */
let drawUndo: (() => boolean) | null = null;
/** for the global Ctrl+Z: true when it took back a drawing step (then the project's undo must not run) */
export const takeDrawUndo = () => drawUndo?.() ?? false;

const typing = (t: EventTarget | null) => {
  const el = t as HTMLElement | null;
  return !!el && (el.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/.test(el.tagName));
};

export function DrawToolbar() {
  const { toasts } = useStudioContext();
  const { store, support } = useNotesStore();
  const compose = useNotes((s) => s.compose);
  const viewing = useStudio((s) => !!s.viewing);
  const disabled = viewing || !support.write;

  useEffect(() => {
    if (disabled) return;
    const h = (e: KeyboardEvent) => {
      if (typing(e.target)) return;
      const k = e.key.toLowerCase();
      if (e.altKey || e.ctrlKey || e.metaKey) return;
      const picked = store.get().compose.picked;
      if (k === "d") store.setComposeTool("pen");
      else if (k === "r") store.setComposeTool("rect");
      else if (k === "a") store.setComposeTool("arrow");
      else if (/^[1-4]$/.test(k)) store.setColor(DRAW_COLORS[Number(k) - 1]!.hex);
      else if (k === "escape") {
        if (picked !== null) return store.pickDrawing(null);
        store.setComposeTool(null);
        store.select(null);
      }
    };
    // with a drawing picked, Delete removes it and ← → move the pick (before the Player takes the arrows to step frames)
    const picking = (e: KeyboardEvent) => {
      const c = store.get().compose;
      if (c.picked === null || typing(e.target) || e.altKey || e.ctrlKey || e.metaKey) return;
      if (e.key === "Delete" || e.key === "Backspace") removeDrawingWithUndo(store, toasts, c.picked);
      else if (e.key === "ArrowLeft" || e.key === "ArrowRight") store.pickDrawing((c.picked + (e.key === "ArrowLeft" ? -1 : 1) + c.drawings.length) % c.drawings.length);
      else return;
      e.preventDefault();
      e.stopImmediatePropagation();
    };
    // Ctrl+Z is the project's undo (Palette); while the note being written has drawing steps, it takes those back first
    drawUndo = () => {
      if (!store.get().compose.undos) return false;
      store.undoDrawing();
      return true;
    };
    window.addEventListener("keydown", h);
    window.addEventListener("keydown", picking, true);
    return () => {
      drawUndo = null;
      window.removeEventListener("keydown", h);
      window.removeEventListener("keydown", picking, true);
    };
  }, [store, toasts, disabled]);

  const clear = () => {
    const prev = store.clearDrawings();
    if (prev.length) toasts.show({ tone: "info", message: "Coretan dihapus", action: { label: "Urungkan", run: () => store.restoreDrawings(prev) } });
  };
  return (
    <div className="rv-toolbar" data-testid="draw-toolbar" data-disabled={disabled || undefined} role="toolbar" aria-label="Alat coret">
      {DRAW_TOOLS.map((t) => (
        <Tip key={t.id} label={t.label} shortcut={t.key}>
          <button type="button" className="rv-tool" aria-label={t.label} aria-keyshortcuts={t.key.toUpperCase()} aria-pressed={compose.tool === t.id} onClick={() => store.setComposeTool(t.id)} data-testid={`draw-tool-${t.id}`}>
            <Svg>{ICON[t.id]}</Svg>
          </button>
        </Tip>
      ))}
      <div className="rv-tsep" />
      {DRAW_COLORS.map((c, i) => (
        <Tip key={c.hex} label={c.label} shortcut={String(i + 1)}>
          <button type="button" className="rv-sw" style={{ background: c.hex }} aria-label={`Warna ${c.label.toLowerCase()}`} aria-keyshortcuts={String(i + 1)} aria-pressed={compose.color === c.hex} onClick={() => store.setColor(c.hex)} data-testid={`draw-color-${c.label.toLowerCase()}`} />
        </Tip>
      ))}
      <div className="rv-tsep" />
      <Tip label="Batalkan langkah coretan" shortcut="Ctrl+Z">
        <button type="button" className="rv-tool" aria-label="Batalkan langkah coretan" aria-keyshortcuts="Control+Z" disabled={compose.undos === 0} onClick={() => store.undoDrawing()} data-testid="draw-undo">
          <Svg>
            <path d="M5 4 2 7l3 3M2 7h7a4 4 0 0 1 0 8H7" />
          </Svg>
        </button>
      </Tip>
      <Tip label="Hapus semua coretan">
        <button type="button" className="rv-tool" aria-label="Hapus semua coretan" disabled={compose.drawings.length === 0} onClick={clear} data-testid="draw-clear">
          <Svg>
            <path d="M3 4h10M6 4V2.5h4V4M4.5 4l.7 9.5h5.6L11.5 4" />
          </Svg>
        </button>
      </Tip>
    </div>
  );
}
