/**
 * Review notes overlay on a Player (Review mode). Tools (point, box, arrow, stroke) draw a region in composition pixels
 * on the paused frame; a comment box saves it as a note (`notes.add`, which the Core stores with the frame, the element
 * under the region and a capture). Notes near the playhead are drawn on the frame with a numbered pin. Everything is
 * positioned from the Player's viewport transform, so it follows zoom, pan and resize.
 */
import { useEffect, useMemo, useRef, useState, useSyncExternalStore, type PointerEvent as ReactPointerEvent, type RefObject } from "react";
import type { Player } from "@mosio/player";
import { formatShort, type NoteData, type NoteShapeData } from "@mosio/protocol";
import { Callout, SegmentedGroup, SegmentedItem, Tag, Tip, cn } from "@mosio/ui";
import { ActionsEdit3, LayoutMapPin, LayoutSquare } from "@mosio/ui/icons";
import { useStudio, useStudioContext } from "../state/react.ts";
import { NOTE_TOOLS, noteNumber, noteVisibleAt, pinOf, rangeEnd, shapeFromDrag, shapeLabel, type NoteTool, type Pt } from "./logic.ts";
import { useNotes, useNotesStore } from "./use-notes.ts";

export interface Geo {
  left: number;
  top: number;
  width: number;
  height: number;
  scale: number;
  compW: number;
  compH: number;
}

/** the composition rectangle on screen, relative to the layer, from the Player's own viewport transform */
export function useStageGeometry(player: Player, layer: RefObject<HTMLDivElement | null>): Geo | null {
  const [geo, setGeo] = useState<Geo | null>(null);
  useEffect(() => {
    let last = "";
    const read = () => {
      const el = layer.current;
      if (!el || !player.root.isConnected) return;
      const lr = el.getBoundingClientRect();
      const rr = player.root.getBoundingClientRect();
      const vp = player.viewport;
      if (rr.width <= 0 || rr.height <= 0 || !(vp.scale > 0)) {
        if (last !== "") {
          last = "";
          setGeo(null);
        }
        return;
      }
      const g: Geo = { left: rr.left - lr.left + vp.offsetX, top: rr.top - lr.top + vp.offsetY, width: vp.compW * vp.scale, height: vp.compH * vp.scale, scale: vp.scale, compW: vp.compW, compH: vp.compH };
      const key = [g.left, g.top, g.width, g.height].map((n) => n.toFixed(1)).join(",");
      if (key !== last) {
        last = key;
        setGeo(g);
      }
    };
    read();
    const t = setInterval(read, 100);
    const off = player.store.subscribe(read);
    return () => {
      clearInterval(t);
      off();
    };
  }, [player, layer]);
  return geo;
}

/** a plain diagonal arrow (the icon set has none that reads as "point with an arrow") */
function ArrowNoteIcon({ size = 13, className }: { size?: number; className?: string }) {
  return (
    <svg width={size} height={size} viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth={1.6} strokeLinecap="round" strokeLinejoin="round" className={className} aria-hidden="true">
      <path d="M3 13 L13 3" />
      <path d="M6.5 3 H13 V9.5" />
    </svg>
  );
}
const TOOL_ICON = { point: LayoutMapPin, box: LayoutSquare, arrow: ArrowNoteIcon, stroke: ActionsEdit3 } as const;
const TOOL_LABEL = { point: "Point", box: "Box", arrow: "Arrow", stroke: "Stroke" } as const;
/** what each note tool does (tooltips): every note is saved with its timecode in the Notes panel */
const TOOL_HINT = {
  point: "Note on a spot: click where",
  box: "Note on an area: drag a box",
  arrow: "Note with an arrow: drag from tail to tip",
  stroke: "Note with a drawing: sketch on the frame",
} as const;

const STROKE = { open: "stroke-accent-amber", resolved: "stroke-status-success", "wont-fix": "stroke-text-secondary", unknown: "stroke-text-secondary", draft: "stroke-accent-blue" } as const;

/** the marked shape's box in composition units */
function boxOf(shape: NoteShapeData | null | undefined): { x: number; y: number; w: number; h: number } | null {
  if (!shape) return null;
  const pts = shape.kind === "point" ? [shape.at] : shape.kind === "box" ? [{ x: shape.rect.x, y: shape.rect.y }, { x: shape.rect.x + shape.rect.width, y: shape.rect.y + shape.rect.height }] : shape.kind === "arrow" ? [shape.from, shape.to] : shape.points;
  if (!pts.length) return null;
  const xs = pts.map((p) => p.x), ys = pts.map((p) => p.y);
  const x = Math.min(...xs), y = Math.min(...ys);
  return { x, y, w: Math.max(...xs) - x, h: Math.max(...ys) - y };
}

/** one region as SVG in composition units (strokes keep their screen width) */
function ShapeView({ shape, tone, scale, selected }: { shape: NoteShapeData; tone: keyof typeof STROKE; scale: number; selected?: boolean }) {
  const cls = cn("fill-none", STROKE[tone]);
  const w = selected ? 4 : 2.5;
  const common = { className: cls, strokeWidth: w, vectorEffect: "non-scaling-stroke" as const, strokeLinecap: "round" as const, strokeLinejoin: "round" as const };
  switch (shape.kind) {
    case "point":
      return <circle cx={shape.at.x} cy={shape.at.y} r={12 / scale} {...common} />;
    case "box":
      return <rect x={shape.rect.x} y={shape.rect.y} width={shape.rect.width} height={shape.rect.height} {...common} />;
    case "arrow": {
      const ang = Math.atan2(shape.from.y - shape.to.y, shape.from.x - shape.to.x);
      const head = 20 / scale;
      const p = (side: number) => `${shape.to.x + head * Math.cos(ang + side)},${shape.to.y + head * Math.sin(ang + side)}`;
      return (
        <g>
          <line x1={shape.from.x} y1={shape.from.y} x2={shape.to.x} y2={shape.to.y} {...common} />
          <polyline points={`${p(-0.45)} ${shape.to.x},${shape.to.y} ${p(0.45)}`} {...common} />
        </g>
      );
    }
    case "stroke":
      return <polyline points={shape.points.map((q) => `${q.x},${q.y}`).join(" ")} {...common} />;
    default:
      return null;
  }
}

/**
 * `tools`: which note tools the layer offers (Direct keeps two: a pen and a box; Review has all four).
 * `toolbar={false}`: the host shows its own Note button (the simple Review). There the box tool is the one Note tool:
 * click marks a spot, drag marks an area, Shift+drag draws.
 */
export function NotesLayer({ player: given, seek, tools = NOTE_TOOLS, toolbar = true }: { player?: Player; seek?: (frame: number) => void; tools?: readonly Exclude<NoteTool, "off">[]; toolbar?: boolean }) {
  const ctx = useStudioContext();
  const player = given ?? ctx.player;
  const { store, support } = useNotesStore();
  const rate = useStudio((s) => s.project?.snapshot?.composition.rate ?? null);
  const notes = useNotes((s) => s.notes);
  const tool = useNotes((s) => s.tool);
  const draft = useNotes((s) => s.draft);
  const selected = useNotes((s) => s.selected);
  const busy = useNotes((s) => s.busy);
  const writeError = useNotes((s) => s.writeError);
  // re-render when the set of notes on screen changes, not on every frame drawn (playback draws 30-60 a second);
  // only a note being written follows the frame (its "+ range" needs it)
  const shownKey = useSyncExternalStore(player.presented.subscribe.bind(player.presented), () => {
    const f = player.presented.get();
    if (draft) return `f${f}`;
    return rate ? notes.filter((n) => n.shape && noteVisibleAt(n, f, rate)).map((n) => n.id).join(",") : "";
  });
  const frame = player.presented.get();
  const layer = useRef<HTMLDivElement>(null);
  const geo = useStageGeometry(player, layer);
  const [live, setLive] = useState<NoteShapeData | null>(null);
  const path = useRef<Pt[]>([]);
  const pointer = useRef<string>("mouse");
  // the tool of the gesture in progress (the Note tool draws when Shift is held at the start)
  const gesture = useRef<Exclude<NoteTool, "off">>("box");
  const [text, setText] = useState("");

  useEffect(() => {
    store.setSeek(seek ?? ((f) => player.seek(f)));
    return () => store.setSeek(null);
  }, [store, player, seek]);
  useEffect(() => {
    if (!draft) setText("");
  }, [draft]);

  // a note shows on the frames it was left on (half a second either side, or its range), selected or not: playing on
  // or scrubbing away leaves it behind. Picking a note in Feedback seeks to its frame, so it shows there.
  const visible = useMemo(() => (rate ? notes.filter((n) => n.shape && noteVisibleAt(n, frame, rate)) : []), [notes, shownKey, rate]); // eslint-disable-line react-hooks/exhaustive-deps -- `frame` is read through shownKey
  // playing on from a note that was never typed drops it (one with text stays until Enter or Esc)
  useEffect(
    () =>
      player.store.select(
        (st) => st.playing,
        (playing) => {
          if (playing && store.get().draft && !text.trim()) store.setDraft(null);
        },
      ),
    [player, store, text],
  );
  if (!support.read || !support.write) return null;

  const toComp = (e: ReactPointerEvent<HTMLElement>): Pt => {
    const r = e.currentTarget.getBoundingClientRect();
    return { x: ((e.clientX - r.left) / r.width) * (geo?.compW ?? 1), y: ((e.clientY - r.top) / r.height) * (geo?.compH ?? 1) };
  };
  const down = (e: ReactPointerEvent<HTMLDivElement>) => {
    if (tool === "off" || e.button !== 0 || !geo) return;
    if (player.store.get().playing) player.pause();
    e.currentTarget.setPointerCapture(e.pointerId);
    gesture.current = !toolbar && tool === "box" && e.shiftKey ? "stroke" : tool;
    pointer.current = e.pointerType;
    path.current = [toComp(e)];
    setLive(shapeFromDrag(gesture.current, path.current, { w: geo.compW, h: geo.compH }));
  };
  const move = (e: ReactPointerEvent<HTMLDivElement>) => {
    if (tool === "off" || !geo || path.current.length === 0) return;
    // arrows and boxes only need the ends; strokes keep the path
    const g = gesture.current;
    if (g === "stroke") path.current.push(toComp(e));
    else path.current = [path.current[0]!, toComp(e)];
    setLive(shapeFromDrag(g, path.current, { w: geo.compW, h: geo.compH }));
  };
  const up = (e: ReactPointerEvent<HTMLDivElement>) => {
    if (tool === "off" || !geo || path.current.length === 0) return;
    const g = gesture.current;
    const pts = g === "stroke" ? [...path.current, toComp(e)] : [path.current[0]!, toComp(e)];
    path.current = [];
    setLive(null);
    const comp = { w: geo.compW, h: geo.compH };
    // the one Note tool: a click marks a spot. Click or drag is decided on screen (the pointer moved under 4 px, 10 px
    // on touch), not in composition pixels, so hand jitter on a scaled-down frame never makes a tiny box
    const moved = Math.hypot(pts[pts.length - 1]!.x - pts[0]!.x, pts[pts.length - 1]!.y - pts[0]!.y) * geo.scale;
    const click = !toolbar && g === "box" && moved < (pointer.current === "touch" ? 10 : 4);
    const shape = click ? shapeFromDrag("point", pts.slice(0, 1), comp) : (shapeFromDrag(g, pts, comp) ?? (!toolbar && g === "box" ? shapeFromDrag("point", pts.slice(0, 1), comp) : null));
    // the playhead, not the last frame drawn: right after a jump the new frame can take a second to appear, and a note
    // made then must not land on the frame you just left
    if (shape) store.setDraft({ shape, frame: player.frame.get(), endFrame: null });
  };

  // the note box sits beside what was marked (right of it, or left when there is no room), never on top of it
  const bb = boxOf(draft?.shape);
  const POP_W = 280;
  const pop = geo && draft && bb
    ? (() => {
        const right = geo.left + (bb.x + bb.w) * geo.scale + 12;
        const left = right + POP_W <= geo.left + geo.width + 40 ? right : Math.max(8, geo.left + bb.x * geo.scale - 12 - POP_W);
        return { left, top: Math.max(8, Math.min(geo.top + bb.y * geo.scale, geo.top + geo.height - 160)) };
      })()
    : null;

  return (
    <div ref={layer} className="pointer-events-none absolute inset-0 z-20 font-sans" data-testid="notes-layer" data-note-tool={tool}>
      {geo && (
        <>
          <svg className="absolute overflow-visible" style={{ left: geo.left, top: geo.top, width: geo.width, height: geo.height }} viewBox={`0 0 ${geo.compW} ${geo.compH}`} data-testid="notes-svg">
            {visible.map((n) => (
              <g key={n.id} data-testid={`note-shape-${n.id}`}>
                <ShapeView shape={n.shape!} tone={n.status} scale={geo.scale} selected={n.id === selected} />
              </g>
            ))}
            {draft?.shape && <ShapeView shape={draft.shape} tone="draft" scale={geo.scale} selected />}
            {live && <ShapeView shape={live} tone="draft" scale={geo.scale} />}
          </svg>
          {visible.map((n) => {
            const p = pinOf(n.shape);
            return p ? <Pin key={n.id} note={n} geo={geo} at={p} selected={n.id === selected} onSelect={() => store.select(n.id)} /> : null;
          })}
          {tool !== "off" && (
            <div
              className="pointer-events-auto absolute cursor-crosshair touch-none"
              style={{ left: geo.left, top: geo.top, width: geo.width, height: geo.height }}
              onPointerDown={down}
              onPointerMove={move}
              onPointerUp={up}
              onPointerCancel={() => {
                path.current = [];
                setLive(null);
              }}
              data-testid="notes-surface"
            />
          )}
          {toolbar && <div className="pointer-events-auto absolute flex items-center gap-2" style={{ left: geo.left + 8, top: geo.top + 8 }} data-testid="notes-toolbar">
            <SegmentedGroup aria-label="Note tools" value={tool === "off" ? [] : [tool]} onValueChange={(v) => store.setTool((v[0] as NoteTool | undefined) ?? "off")}>
              {tools.map((t) => {
                const Icon = TOOL_ICON[t];
                return (
                  <Tip key={t} label={`${TOOL_HINT[t]} (saved in Notes)`}>
                    <SegmentedItem value={t} tone="blue" aria-label={`${TOOL_LABEL[t]} note`} data-testid={`notes-tool-${t}`} className="w-[30px] px-0">
                      <Icon size={13} />
                    </SegmentedItem>
                  </Tip>
                );
              })}
            </SegmentedGroup>
            {tool !== "off" && <Tag tone="info" testId="notes-tool-hint">Draw on the frame ({TOOL_LABEL[tool]})</Tag>}
          </div>}
        </>
      )}
      {pop && draft && busy === "add" && (
        <div className="pointer-events-none absolute flex h-7 items-center rounded-md border border-border-strong bg-surface-card px-2.5 text-xs text-text-secondary shadow-(--shadow-overlay)" style={pop} data-testid="note-saving">
          Saving note…
        </div>
      )}
      {pop && draft && busy !== "add" && (
        <div className="mosio-pop pointer-events-auto absolute flex flex-col gap-2 rounded-lg border border-accent-blue-edge bg-surface-card p-2.5 shadow-(--shadow-overlay)" style={{ ...pop, width: POP_W }} data-testid="note-draft">
          <textarea
            autoFocus
            value={text}
            onChange={(e) => setText(e.target.value)}
            onKeyDown={(e) => {
              if (e.nativeEvent.isComposing) return;
              if (e.key === "Escape") (e.preventDefault(), store.setDraft(null));
              if (e.key === "Enter" && !e.shiftKey && text.trim()) (e.preventDefault(), void store.add(text.trim()));
            }}
            rows={2}
            placeholder="What should change here?"
            aria-label="Note"
            className="w-full resize-none rounded-md border border-border-default bg-surface-ground px-2 py-1.5 font-sans text-[13px] leading-snug text-text-primary outline-none focus:border-accent-blue-edge"
            data-testid="note-text"
          />
          {writeError && <Callout tone="error">{writeError}</Callout>}
          <div className="flex items-center gap-2 text-[11px] text-text-secondary">
            <span className="tabular-nums">{shapeLabel(draft.shape ?? undefined)} · {rate ? formatShort(draft.frame, rate) : `frame ${draft.frame}`}{draft.endFrame !== null ? `–${rate ? formatShort(draft.endFrame, rate) : draft.endFrame}` : ""}</span>
            <button
              type="button"
              disabled={rangeEnd(draft.frame, frame) === null && draft.endFrame === null}
              onClick={() => store.setDraftEnd(draft.endFrame === null ? rangeEnd(draft.frame, frame) : null)}
              title={draft.endFrame === null ? "Move the playhead past this frame, then click to make the note cover a range" : "Back to a single frame"}
              className="rounded-sm underline-offset-2 outline-none hover:text-text-primary hover:underline focus-visible:ring-2 focus-visible:ring-accent-blue-edge disabled:no-underline disabled:opacity-50"
              data-testid="note-range"
            >
              {draft.endFrame === null ? "+ range" : "single frame"}
            </button>
            <span className="flex-1" />
            <span>↵ add · Esc cancel</span>
          </div>
        </div>
      )}
    </div>
  );
}

function Pin({ note, geo, at, selected, onSelect }: { note: NoteData; geo: Geo; at: Pt; selected: boolean; onSelect: () => void }) {
  return (
    <button
      type="button"
      className={cn(
        "pointer-events-auto absolute flex size-5 -translate-x-1/2 -translate-y-full cursor-pointer items-center justify-center rounded-full text-[10px] font-bold outline-none focus-visible:ring-2 focus-visible:ring-accent-blue-edge",
        note.status === "open" ? "bg-accent-amber text-surface-ground" : "bg-surface-hover text-text-primary",
        selected && "ring-2 ring-text-primary",
      )}
      style={{ left: geo.left + at.x * geo.scale, top: geo.top + at.y * geo.scale }}
      onClick={onSelect}
      aria-label={`Note ${noteNumber(note.id)}`}
      data-testid={`note-pin-${note.id}`}
    >
      {noteNumber(note.id)}
    </button>
  );
}
