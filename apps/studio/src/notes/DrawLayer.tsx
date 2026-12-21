/**
 * Drawing on the frame (simple Review). Over the Player's frame: the drawings of the notes that are on now (the selected
 * one stands out, the others dim; the one the pointer is over in the list or on the timeline is previewed), the drawing
 * being made (it renders live while you drag) and, with a tool on, the surface that takes the drag. Drawings live in a
 * 1600x900 space on the note; here they are scaled to the frame on screen, so a pen stroke keeps an even width.
 */
import { focusComposer } from "./focus.ts";
import { memo, useEffect, useRef, useState, useSyncExternalStore, type PointerEvent as ReactPointerEvent } from "react";
import type { Player } from "@mosio/player";
import type { NoteData } from "@mosio/protocol";
import { useStudio, useStudioContext } from "../state/react.ts";
import { SPACE, drawingAt, drawingBounds, drawingFromDrag, drawingName, drawingSvgCached, drawingsOf, freehandStore, kindOf, loadFreehand, type Drawing, type DrawTool, type Pt } from "./draw.ts";
import { removeDrawingWithUndo } from "./DrawToolbar.tsx";
import { useStageGeometry } from "./NotesLayer.tsx";
import { useNotes, useNotesStore } from "./use-notes.ts";

/** a note is on screen from just before its time until its end (a point note stays 1.6 s) */
export const noteActiveAt = (n: NoteData, sec: number) => sec >= n.time.time_s - 0.05 && sec <= (n.time.end_time_s ?? n.time.time_s + 1.6);

/** what is under the pointer while dragging: not yet checked for size, so it shows from the first move */
function liveOf(tool: DrawTool, path: readonly Pt[], color: string): Drawing | null {
  const a = path[0];
  const b = path[path.length - 1];
  if (!a || !b) return null;
  if (tool === "pen") return { type: "pen", color, points: path.length > 1 ? [...path] : [a, { x: a.x + 0.01, y: a.y }] };
  if (tool === "rect") return { type: "rect", color, x: Math.min(a.x, b.x), y: Math.min(a.y, b.y), width: Math.abs(b.x - a.x), height: Math.abs(b.y - a.y) };
  return { type: "arrow", color, from: a, to: b };
}

export const Shape = memo(function Shape({ d, w, h, className = "", emphasis = false }: { d: Drawing; w: number; h: number; className?: string; emphasis?: boolean }) {
  const s = drawingSvgCached(d, w, h, emphasis);
  const cls = `shape ${className}`;
  if (s.t === "pen") return <path className={cls} d={s.d} style={{ fill: s.color, stroke: "none" }} />;
  if (s.t === "line") return <path className={cls} d={s.d} style={{ fill: "none", stroke: s.color, strokeWidth: s.sw }} strokeLinecap="round" strokeLinejoin="round" />;
  if (s.t === "rect") return <rect className={cls} x={s.x} y={s.y} width={s.w} height={s.h} rx={s.rx} style={{ fill: "none", stroke: s.color, strokeWidth: s.sw }} />;
  return (
    <g className={cls}>
      <path d={s.curve} style={{ fill: "none", stroke: s.color, strokeWidth: s.sw }} strokeLinecap="round" />
      <path d={s.head} style={{ fill: s.color, stroke: s.color, strokeWidth: 6 }} strokeLinejoin="round" />
    </g>
  );
});

export function DrawLayer({ player: given }: { player?: Player }) {
  const ctx = useStudioContext();
  const { toasts } = ctx;
  const player = given ?? ctx.player;
  const { store, support } = useNotesStore();
  const rate = useStudio((s) => s.project?.snapshot?.composition.rate ?? null);
  const notes = useNotes((s) => s.notes);
  const compose = useNotes((s) => s.compose);
  const selected = useNotes((s) => s.selected);
  const peek = useNotes((s) => s.peek);
  const layer = useRef<HTMLDivElement>(null);
  const geo = useStageGeometry(player, layer);
  const fps = rate ? rate.num / rate.den : 30;
  // re-render when the set of notes on screen changes, not on every frame drawn
  const shownKey = useSyncExternalStore(player.presented.subscribe.bind(player.presented), () => {
    const sec = player.presented.get() / fps;
    return notes.filter((n) => (drawingsOf(n).length || (kindOf(n) === "transition" && n.status === "open")) && noteActiveAt(n, sec)).map((n) => n.id).join(",");
  });
  const ids = new Set(shownKey ? shownKey.split(",") : []);
  const [live, setLive] = useState<Drawing | null>(null);
  const path = useRef<Pt[]>([]);
  const raf = useRef(0);
  // only the stroke under the pointer is redone, once per animation frame
  const showLive = (d: Drawing | null) => {
    cancelAnimationFrame(raf.current);
    if (d === null) return setLive(null);
    raf.current = requestAnimationFrame(() => setLive(d));
  };
  useSyncExternalStore(freehandStore.subscribe, freehandStore.version, freehandStore.version);
  useEffect(() => {
    // the tool turns off with the Esc of a drag in progress
    if (!compose.tool) {
      path.current = [];
      setLive(null);
    }
  }, [compose.tool]);
  const penOn = compose.tool === "pen";
  const hasPen = penOn || compose.drawings.some((d) => d.type === "pen") || notes.some((n) => ids.has(n.id) && drawingsOf(n).some((d) => d.type === "pen"));
  useEffect(() => {
    if (hasPen) void loadFreehand();
  }, [hasPen]);
  if (!support.read) return null;

  const toSpace = (e: ReactPointerEvent<HTMLElement>): Pt => {
    const r = e.currentTarget.getBoundingClientRect();
    return { x: ((e.clientX - r.left) / r.width) * SPACE.w, y: ((e.clientY - r.top) / r.height) * SPACE.h };
  };
  const down = (e: ReactPointerEvent<HTMLDivElement>) => {
    if (!compose.tool || e.button !== 0) return;
    if (player.store.get().playing) player.pause();
    e.currentTarget.setPointerCapture(e.pointerId);
    path.current = [toSpace(e)];
    showLive(liveOf(compose.tool, path.current, compose.color));
  };
  const move = (e: ReactPointerEvent<HTMLDivElement>) => {
    if (!compose.tool || !path.current.length) return;
    const p = toSpace(e);
    path.current = compose.tool === "pen" ? [...path.current, p] : [path.current[0]!, p];
    showLive(liveOf(compose.tool, path.current, compose.color));
  };
  const up = (e: ReactPointerEvent<HTMLDivElement>) => {
    if (!compose.tool || !path.current.length) return;
    const p = toSpace(e);
    const pts = compose.tool === "pen" ? [...path.current, p] : [path.current[0]!, p];
    path.current = [];
    showLive(null);
    const d = drawingFromDrag(compose.tool, pts, compose.color);
    if (!d) {
      // a tap, not a drag: it picks the drawing under it (to remove it), or drops the pick
      store.pickDrawing(drawingAt(compose.drawings, p) >= 0 ? drawingAt(compose.drawings, p) : null);
      return;
    }
    store.addDrawing(d, player.frame.get());
    // the next step is the words
    focusComposer();
  };

  const frameSec = player.presented.get() / fps;
  const badge = notes.find((n) => kindOf(n) === "transition" && n.status === "open" && ids.has(n.id) && Math.abs(n.time.time_s - frameSec) < 0.6);
  // a selected note shows only while it is on: once the playhead leaves its time the box goes, as for any note
  const showing = notes.filter((n) => drawingsOf(n).length && (ids.has(n.id) || n.id === peek));
  return (
    <div ref={layer} className="pointer-events-none absolute inset-0 z-20 font-sans" data-testid="draw-layer" data-draw-tool={compose.tool ?? "none"}>
      {geo && (
        <>
          <svg className={`rv-ov${compose.tool ? " draw" : ""}`} style={{ left: geo.left, top: geo.top, width: geo.width, height: geo.height }} viewBox={`0 0 ${geo.width} ${geo.height}`} data-testid="draw-svg" aria-hidden>
            <defs>
              <filter id="rv-shadow" x="-20%" y="-20%" width="140%" height="140%">
                <feDropShadow dx="0" dy="3" stdDeviation="4" floodColor="#000" floodOpacity=".55" />
              </filter>
            </defs>
            <g filter="url(#rv-shadow)">
              {showing.map((n) =>
                drawingsOf(n).map((d, i) => <Shape key={`${n.id}:${i}`} d={d} w={geo.width} h={geo.height} className={selected && n.id !== selected ? "dim" : ""} emphasis={n.id === selected} />),
              )}
            </g>
            <g filter="url(#rv-shadow)" data-testid="draw-draft">
              {compose.drawings.map((d, i) => (
                <Shape key={i} d={d} w={geo.width} h={geo.height} className={compose.picked !== null && compose.picked !== i ? "dim" : ""} emphasis={compose.picked === i} />
              ))}
              {live && <Shape d={live} w={geo.width} h={geo.height} />}
            </g>
          </svg>
          {badge && (
            <div className="rv-trans-badge" style={{ left: geo.left + geo.width / 2, top: geo.top + 10, translate: "-50% 0" }} data-testid="transition-badge">
              ◆ {badge.text.slice(0, 48)}
            </div>
          )}
          {support.write && !compose.tool &&
            // without a tool, each drawing being written is a target: a click picks it
            compose.drawings.map((d, i) => {
              const b = drawingBounds(d);
              const pad = 10;
              return (
                <div
                  key={i}
                  className="pointer-events-auto absolute cursor-pointer"
                  style={{ left: geo.left + (b.x / SPACE.w) * geo.width - pad, top: geo.top + (b.y / SPACE.h) * geo.height - pad, width: (b.w / SPACE.w) * geo.width + pad * 2, height: (b.h / SPACE.h) * geo.height + pad * 2 }}
                  onPointerDown={(e) => (e.stopPropagation(), store.pickDrawing(compose.picked === i ? null : i))}
                  data-testid={`draw-hit-${i}`}
                />
              );
            })}
          {support.write && compose.picked !== null && compose.drawings[compose.picked] && (() => {
            const i = compose.picked;
            const d = compose.drawings[i]!;
            const b = drawingBounds(d);
            return (
              <button
                type="button"
                className="rv-shape-x pointer-events-auto absolute"
                style={{ left: geo.left + ((b.x + b.w) / SPACE.w) * geo.width, top: geo.top + (b.y / SPACE.h) * geo.height }}
                aria-label={`Hapus ${drawingName(d).toLowerCase()}`}
                onPointerDown={(e) => e.stopPropagation()}
                onClick={() => removeDrawingWithUndo(store, toasts, i)}
                data-testid="draw-remove"
              >
                ×
              </button>
            );
          })()}
          {compose.tool && support.write && (
            <div
              className="pointer-events-auto absolute cursor-crosshair touch-none"
              style={{ left: geo.left, top: geo.top, width: geo.width, height: geo.height }}
              onPointerDown={down}
              onPointerMove={move}
              onPointerUp={up}
              onPointerCancel={() => {
                path.current = [];
                showLive(null);
              }}
              data-testid="draw-surface"
            />
          )}
        </>
      )}
    </div>
  );
}
