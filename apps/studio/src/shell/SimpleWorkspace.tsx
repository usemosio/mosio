/**
 * The simple Studio: two views and no panel juggling. Review = scenes on the left, the preview over the timeline in the
 * centre, feedback on the right. Storyboard = the story, scene by scene. The preview is always the largest thing on
 * screen; below 1360 px the feedback column starts hidden (the top bar's right toggle brings it back).
 * The Dockview workspace (shell/Workspace.tsx) stays available with `?layout=classic`.
 */
import { useEffect, useRef, useState } from "react";
import { cn } from "@mosio/ui";
import { useStudio, useStudioContext, type WorkspaceApi } from "../state/react.ts";
import { ViewerPanel } from "../panels/ViewerPanel.tsx";
import { TimelinePanel } from "../panels/TimelinePanel.tsx";
import { StoryPanel } from "../panels/StoryPanel.tsx";
import { ScenesRail } from "../panels/ScenesRail.tsx";
import { FeedbackPanel } from "../notes/FeedbackPanel.tsx";
import { useAppTier } from "../state/app-width.tsx";

/** the slim scenes rail and the notes column of the narrow tier */
const RAIL_SLIM = 60;
const FEEDBACK_NARROW = 320;

export function SimpleWorkspace() {
  const { workspace } = useStudioContext();
  const mode = useStudio((s) => s.mode);
  const tier = useAppTier();
  const { sizes, setSize } = useSizes();
  const [rail, setRail] = useState(true);
  const [theater, setTheater] = useState(false);
  const [feedback, setFeedback] = useState(true);
  /** the notes sheet of the sheet and phone tiers */
  const [sheet, setSheet] = useState(false);
  const sheetTier = tier === "sheet" || tier === "phone";
  // the top bar asks isOpen right after a toggle, before React re-renders: keep the answer in refs too
  const open = useRef({ rail, feedback, sheet, sheetTier });
  open.current.sheetTier = sheetTier;
  useEffect(() => {
    const set = (k: "rail" | "feedback" | "sheet", v: boolean) => {
      open.current = { ...open.current, [k]: v };
      (k === "rail" ? setRail : k === "sheet" ? setSheet : setFeedback)(v);
    };
    const ws: WorkspaceApi = {
      toggle(id) {
        if (id === "navigator") set("rail", !open.current.rail);
        else if (id === "inspector" || id === "notes") open.current.sheetTier ? set("sheet", !open.current.sheet) : set("feedback", !open.current.feedback);
      },
      isOpen: (id) => (id === "navigator" ? open.current.rail : id === "inspector" || id === "notes" ? (open.current.sheetTier ? open.current.sheet : open.current.feedback) : false),
      reset: () => (set("rail", true), set("feedback", true), set("sheet", false)),
      saveNamed: () => {},
      restoreNamed: () => {},
      current: () => null,
      theater: setTheater,
    };
    workspace.current = ws;
    return () => {
      if (workspace.current === ws) workspace.current = null;
    };
  }, [workspace]);
  // a range, transition or audio note asks for the composer: where the notes are a sheet, open it
  useEffect(() => {
    const open_ = () => {
      if (!open.current.sheetTier) return;
      open.current = { ...open.current, sheet: true };
      setSheet(true);
    };
    window.addEventListener("rv:open-notes", open_);
    return () => window.removeEventListener("rv:open-notes", open_);
  }, []);
  // opening Compare ("Cek" on a note) closes the sheet: the comparison is what the person asked to see, and the sheet
  // covers the whole viewer on a phone
  const comparing = useStudio((s) => s.compareWith != null);
  useEffect(() => {
    if (comparing && open.current.sheet) (open.current = { ...open.current, sheet: false }, setSheet(false));
  }, [comparing]);
  // leaving the sheet tier (the window grew) closes the sheet, so it never comes back open on its own
  useEffect(() => {
    if (!sheetTier) (open.current = { ...open.current, sheet: false }, setSheet(false));
  }, [sheetTier]);

  if (mode === "storyboard") {
    return (
      <div className="min-h-0 min-w-0 flex-1" data-testid="workspace" data-layout="simple" data-tier={tier}>
        <StoryPanel />
      </div>
    );
  }
  const slim = tier === "narrow" || tier === "sheet";
  const railW = tier === "wide" ? sizes.rail : RAIL_SLIM;
  const showRail = tier !== "phone" && (slim || rail);
  const feedbackW = tier === "wide" ? sizes.feedback : FEEDBACK_NARROW;
  const closeSheet = () => {
    open.current = { ...open.current, sheet: false };
    setSheet(false);
  };
  return (
    // clip, not hidden: a hidden box still scrolls from script, and "Cek" in the notes sheet (a note card scrolled into view
    // while the sheet slides out to the right) scrolled the whole workspace sideways on a phone: Compare off screen, black
    <div className="relative flex min-h-0 min-w-0 flex-1 overflow-clip" data-testid="workspace" data-layout="simple" data-tier={tier}>
      {showRail && (
        <>
          <div className="rv-workspace shrink-0 overflow-hidden" style={{ width: theater ? 0 : railW }} inert={theater || undefined}>
            <div style={{ width: railW }} className="h-full">
              <ScenesRail compact={slim} />
            </div>
          </div>
          {tier === "wide" && !theater && <Splitter axis="x" label="Scenes width" value={sizes.rail} min={160} max={380} onChange={(v) => setSize("rail", v)} onReset={() => setSize("rail", DEFAULTS.rail)} />}
        </>
      )}
      <div className="flex min-w-0 flex-1 flex-col">
        {/* a phone: the frame as tall as it needs (no empty band above and below it); the timeline takes the rest */}
        <div className={tier === "phone" ? "rv-phone-viewer min-w-0 flex-none" : "min-h-[200px] min-w-0 flex-1"}>
          <ViewerPanel />
        </div>
        {tier === "phone" ? (
          <div className="min-h-[180px] flex-1 border-t border-border-default">
            <TimelinePanel />
          </div>
        ) : (
          <>
            <Splitter axis="y" label="Timeline height" value={sizes.timeline} min={120} max={520} invert onChange={(v) => setSize("timeline", v)} onReset={() => setSize("timeline", DEFAULTS.timeline)} />
            <div className="shrink-0" style={{ height: sizes.timeline }}>
              <TimelinePanel />
            </div>
          </>
        )}
      </div>
      {!sheetTier && feedback && (
        <>
          {tier === "wide" && !theater && <Splitter axis="x" label="Feedback width" value={sizes.feedback} min={260} max={520} invert onChange={(v) => setSize("feedback", v)} onReset={() => setSize("feedback", DEFAULTS.feedback)} />}
          <div className="rv-workspace shrink-0 overflow-hidden" style={{ width: theater ? 0 : feedbackW }} inert={theater || undefined}>
            <div style={{ width: feedbackW }} className="h-full">
              <FeedbackPanel />
            </div>
          </div>
        </>
      )}
      {sheetTier && <NotesSheet open={sheet} onClose={closeSheet} />}
    </div>
  );
}

/** the notes as a sheet from the right (scrim behind, Esc closes, the composer takes the focus when it opens) */
function NotesSheet({ open, onClose }: { open: boolean; onClose: () => void }) {
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!open) return;
    const t = setTimeout(() => box.current?.querySelector<HTMLTextAreaElement>('[data-testid="note-composer-input"]')?.focus(), 60);
    const key = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      onClose();
      e.stopImmediatePropagation();
    };
    window.addEventListener("keydown", key, true);
    return () => {
      clearTimeout(t);
      window.removeEventListener("keydown", key, true);
    };
  }, [open, onClose]);
  return (
    <>
      <button type="button" tabIndex={-1} aria-label="Tutup catatan" className="rv-scrim" data-open={open || undefined} onClick={onClose} data-testid="sheet-backdrop" />
      <div ref={box} className="rv-sheet" data-open={open || undefined} inert={!open || undefined} data-testid="notes-sheet">
        <FeedbackPanel />
      </div>
    </>
  );
}

/** the design's sizes; the person's own are kept in this browser */
const DEFAULTS = { rail: 220, feedback: 340, timeline: 180 };
type Sizes = typeof DEFAULTS;
const SIZES_KEY = "mosio.studio.simple.sizes";
function readSizes(): Sizes {
  try {
    const v = JSON.parse(localStorage.getItem(SIZES_KEY) ?? "null") as Partial<Sizes> | null;
    return { ...DEFAULTS, ...(v && typeof v === "object" ? v : {}) };
  } catch {
    return DEFAULTS;
  }
}
function useSizes() {
  const [sizes, setSizes] = useState<Sizes>(readSizes);
  const setSize = (k: keyof Sizes, v: number) =>
    setSizes((cur) => {
      const next = { ...cur, [k]: Math.round(v) };
      try {
        localStorage.setItem(SIZES_KEY, JSON.stringify(next));
      } catch {
        /* a convenience only */
      }
      return next;
    });
  return { sizes, setSize };
}

/**
 * A panel edge you can drag (or move with the arrow keys when focused); double-click puts it back to the design's size.
 * The hit area is 9 px, the visible line 1 px, highlighted while hovered or dragged.
 */
function Splitter({ axis, label, value, min, max, invert, onChange, onReset }: { axis: "x" | "y"; label: string; value: number; min: number; max: number; invert?: boolean; onChange: (v: number) => void; onReset: () => void }) {
  const [active, setActive] = useState(false);
  const clamp = (v: number) => Math.min(max, Math.max(min, v));
  const down = (e: React.PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0) return;
    e.preventDefault();
    const start = axis === "x" ? e.clientX : e.clientY;
    const from = value;
    const el = e.currentTarget;
    el.setPointerCapture(e.pointerId);
    setActive(true);
    const move = (ev: PointerEvent) => {
      const d = (axis === "x" ? ev.clientX : ev.clientY) - start;
      onChange(clamp(from + (invert ? -d : d)));
    };
    const up = () => {
      setActive(false);
      el.removeEventListener("pointermove", move);
      el.removeEventListener("pointerup", up);
      el.removeEventListener("pointercancel", up);
    };
    el.addEventListener("pointermove", move);
    el.addEventListener("pointerup", up);
    el.addEventListener("pointercancel", up);
  };
  const key = (e: React.KeyboardEvent<HTMLDivElement>) => {
    const step = e.shiftKey ? 40 : 10;
    const grow = axis === "x" ? (invert ? "ArrowLeft" : "ArrowRight") : invert ? "ArrowUp" : "ArrowDown";
    const shrink = axis === "x" ? (invert ? "ArrowRight" : "ArrowLeft") : invert ? "ArrowDown" : "ArrowUp";
    if (e.key === grow) (e.preventDefault(), onChange(clamp(value + step)));
    else if (e.key === shrink) (e.preventDefault(), onChange(clamp(value - step)));
  };
  return (
    <div
      role="separator"
      aria-orientation={axis === "x" ? "vertical" : "horizontal"}
      aria-label={label}
      aria-valuenow={value}
      aria-valuemin={min}
      aria-valuemax={max}
      tabIndex={0}
      title={`${label}: drag to resize, double-click to reset`}
      onPointerDown={down}
      onDoubleClick={onReset}
      onKeyDown={key}
      data-active={active || undefined}
      data-testid={`splitter-${label.split(" ")[0]!.toLowerCase()}`}
      className={cn(
        "group relative z-10 shrink-0 touch-none outline-none",
        axis === "x" ? "-mx-1 w-[9px] cursor-col-resize" : "-my-1 h-[9px] cursor-row-resize",
      )}
    >
      <div
        className={cn(
          "absolute bg-transparent transition-colors duration-150 group-hover:bg-accent-blue-edge group-focus-visible:bg-accent-blue group-data-[active]:bg-accent-blue",
          axis === "x" ? "inset-y-0 left-1 w-px" : "inset-x-0 top-1 h-px",
        )}
      />
    </div>
  );
}
