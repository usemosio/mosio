/**
 * Markers of the review notes on the timeline ruler. The timeline (media timeline or the derived layout) owns its ruler;
 * this renders into it with a portal, positioned by fraction of the ruler's width, so it follows any zoom without the
 * timeline knowing about notes. Clicking a marker selects the note and moves the playhead to it (it never seeks by
 * itself: the pointer-down is kept from the ruler's own click-to-seek).
 */
import { Fragment, useEffect, useState } from "react";
import { createPortal } from "react-dom";
import { Tip, cn } from "@mosio/ui";
import { useStudio } from "../state/react.ts";
import { noteNumber, timeLabel, whoName } from "./logic.ts";
import { initialOf } from "./FeedbackPanel.tsx";
import { usePlayheadFrame } from "../panels/ScenesRail.tsx";
import { useNotes, useNotesStore } from "./use-notes.ts";

const RULER = '[data-testid="timeline-ruler"], [data-testid="derived-ruler"]';

export function NoteMarkers() {
  const { store, support } = useNotesStore();
  const notes = useNotes((s) => s.notes);
  const selected = useNotes((s) => s.selected);
  const total = useStudio((s) => s.project?.snapshot?.composition.total_frames ?? 0);
  const frame = usePlayheadFrame();
  const rate = useStudio((s) => s.project?.snapshot?.composition.rate ?? { num: 30, den: 1 });
  const fps = rate.num / rate.den;
  const [ruler, setRuler] = useState<Element | null>(null);
  // the ruler comes and goes with the timeline (a slot, a mode switch): look for it while mounted
  useEffect(() => {
    const find = () => setRuler((cur) => {
      const el = document.querySelector(RULER);
      return el === cur ? cur : el;
    });
    find();
    const t = setInterval(find, 400);
    return () => clearInterval(t);
  }, []);
  if (!support.read || !ruler || total <= 0 || notes.length === 0) return null;
  const near = (f: number) => Math.abs(f - frame) <= fps;
  return createPortal(
    <>
      {notes.map((n) => {
        const left = `${(n.time.frame / total) * 100}%`;
        const width = n.time.end_frame !== undefined ? `${((n.time.end_frame - n.time.frame) / total) * 100}%` : null;
        const done = n.status !== "open";
        const close = near(n.time.frame) || selected === n.id;
        return (
          <Fragment key={n.id}>
            {width && <span className={cn("pointer-events-none absolute bottom-0 h-[3px] opacity-70", done ? "bg-status-success" : "bg-accent-blue")} style={{ left, width }} />}
            <Tip label={`${timeLabel(n)} · ${whoName(n.author)}: ${n.text.length > 60 ? `${n.text.slice(0, 60)}…` : n.text}`}>
              <button
                type="button"
                aria-label={`Catatan ${noteNumber(n.id)} di ${timeLabel(n)}${done ? " (selesai)" : ""}`}
                data-testid={`note-marker-${n.id}`}
                data-status={n.status}
                data-near={close || undefined}
                className={cn(
                  "absolute top-1 z-10 flex size-4 -translate-x-1/2 cursor-pointer items-center justify-center rounded-full text-[9px] font-semibold text-text-on-accent outline-none transition-transform duration-150 ease-out focus-visible:ring-2 focus-visible:ring-accent-blue-edge motion-reduce:transition-none",
                  done ? "bg-status-success" : "bg-accent-blue",
                  close && "scale-125",
                  selected === n.id && "ring-2 ring-text-primary",
                )}
                style={{ left }}
                onPointerDown={(e) => e.stopPropagation()}
                onClick={(e) => {
                  e.stopPropagation();
                  store.select(n.id);
                  store.seek(n.time.frame);
                }}
              >
                {initialOf(n.author)}
              </button>
            </Tip>
          </Fragment>
        );
      })}
    </>,
    ruler,
  );
}
