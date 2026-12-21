// Media timeline on the Wonder "Studio Master Direct" timeline (Track Stack): 168 px headers, 42 px lanes, footage
// clips with frame stripes / filmstrip and a white trim state, waveform clips (1.5 px bars on a 3 px pitch),
// 1.5 px blue ring for the selected clip, ruler, range selection, playhead. Additions for native media, in the
// same visual language: a cache lane (per-window reuse / stream copy / composite status), drag and resize
// feedback, and a clip context menu.
import { type PointerEvent as RPointerEvent, type ReactNode, Fragment, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { formatTimecode, type Peaks, type PlanUnit } from "@mosio/media";
import { cn } from "../lib/cn.ts";
import { ContextMenu, type MenuAction } from "../ui/menu.tsx";
import { CodeIcon, CubeIcon, EyeIcon, FilmIcon, ImageIcon, LayersIcon, LockIcon, MicIcon, MusicIcon, MuteIcon, ScissorsIcon, SnowflakeIcon, TypeIcon, VolumeIcon } from "./icons.tsx";

export type Attribution = "agent" | "pending" | "you";

export interface FilmstripRef {
  url: string;
  tileWidth: number;
  tileHeight: number;
  count: number;
  /** media duration covered by the strip (tiles are evenly spaced over it) */
  durationUs: number;
}

export interface TimelineClip {
  /** a small picture of the clip (an HTML scene's still), drawn at its start instead of the HTML tag */
  thumb?: string;
  id: string;
  name: string;
  kind: "video" | "image" | "sequence" | "audio" | "html" | "caption";
  start: number;
  frames: number;
  /** source seconds at the clip's first and last frame (for filmstrip and waveform mapping) */
  sourceIn?: number;
  sourceOut?: number;
  filmstrip?: FilmstripRef;
  peaks?: Peaks;
  note?: string;
  attribution?: Attribution;
  muted?: boolean;
  speed?: number;
  /** entry transition length in frames (drawn as a ramp) */
  transitionFrames?: number;
  fadeIn?: number;
  fadeOut?: number;
  gainDb?: number;
}

/** a draggable point in time drawn on a track (e.g. a scene's named time point) */
export interface TimelineMarker {
  id: string;
  label: string;
  frame: number;
  /** the marker can only move inside [min, max] */
  min: number;
  max: number;
  /** moved away from its default (drawn amber; double-click resets) */
  overridden?: boolean;
}

export interface TimelineTrack {
  id: string;
  markers?: TimelineMarker[];
  name: string;
  kind: "captions" | "motion" | "video" | "audio" | "render" | "camera";
  icon?: "captions" | "motion" | "footage" | "voice" | "music" | "render" | "camera";
  muted?: boolean;
  solo?: boolean;
  locked?: boolean;
  compact?: boolean;
  clips: TimelineClip[];
}

export interface CacheUnit {
  id: string;
  start: number;
  end: number;
  status: "hit" | "miss" | "dedup" | "rendering" | "done";
  path: PlanUnit["path"];
  reason: string;
}

export type ClipAction = "split" | "freeze" | "trim-to-playhead" | "mute" | "unmute" | "reveal" | "crossfade" | "remove-transition";

export interface MediaTimelineProps {
  fps: number;
  totalFrames: number;
  tracks: TimelineTrack[];
  pxPerFrame: number;
  playhead: number;
  selectedClip?: string | null;
  range?: { start: number; end: number } | null;
  cache?: CacheUnit[];
  onSeek?: (frame: number) => void;
  onSelect?: (clipId: string | null) => void;
  /** edge drag finished: delta in frames (positive = head moves right / tail moves right) */
  onTrim?: (clipId: string, edge: "head" | "tail", delta: number) => void;
  onMove?: (clipId: string, delta: number) => void;
  /** an HTML scene block was dropped with its centre at `centreFrame` (the host turns it into a scene index) */
  onSceneMove?: (clipId: string, centreFrame: number) => void;
  /** an HTML scene block's end was dragged: its new length in frames (later scenes ripple) */
  onSceneRetime?: (clipId: string, frames: number) => void;
  onAction?: (clipId: string, action: ClipAction) => void;
  onTrackToggle?: (trackId: string, what: "mute" | "solo") => void;
  /** Ctrl/⌘ + wheel or a trackpad pinch over the lanes asks for a new zoom (px per frame); the frame under the cursor stays put */
  onZoom?: (pxPerFrame: number) => void;
  /** a marker was dropped at `frame`, or reset to its default (`null`, on double-click) */
  onMarkerMove?: (trackId: string, markerId: string, frame: number | null) => void;
  header?: ReactNode;
  /** the 168 px track header column (name, mute, solo); off for a shallow timeline that is only lanes */
  trackHeaders?: boolean;
  /**
   * Extra lanes between the ruler and the tracks (the Studio's review lanes: notes, transitions, audio notes). Each has a
   * fixed height and a node laid over the zoomed track width, so it follows the zoom and the scroll like the clips do.
   */
  extraLanes?: { id: string; label: string; height: number; node: ReactNode; /** below the tracks instead of above them */ after?: boolean }[];
  /** a node laid over one track's row (the review UI puts its transition diamonds on the scene clips) */
  trackOverlays?: Record<string, ReactNode>;
  /** a slim label column (names only, `--tl-label-w` wide, 70 px by default) instead of the 168 px track headers */
  slimHeaders?: boolean;
}

const HEADER = 168;
const LANE = 42;
const NICE_STEPS = [1, 2, 5, 10, 15, 30, 60, 120, 300];

const TRACK_ICONS = { captions: TypeIcon, motion: CodeIcon, footage: FilmIcon, voice: MicIcon, music: MusicIcon, render: CubeIcon, camera: EyeIcon };

function Waveform({ clip, width, compact }: { clip: TimelineClip; width: number; compact?: boolean }) {
  const d = useMemo(() => {
    const p = clip.peaks;
    if (!p || width < 3) return "";
    const spp = p.samples_per_pixel;
    const sIn = Math.max(0, (clip.sourceIn ?? 0) * p.sample_rate);
    const sOut = (clip.sourceOut ?? p.duration_us / 1e6) * p.sample_rate;
    const out: string[] = [];
    for (let x = 0; x < width; x += 3) {
      const s = sIn + (x / width) * (sOut - sIn);
      const b = Math.floor(s / spp);
      let a = 0;
      if (b < p.length) {
        const i = b * 4;
        a = Math.max(Math.abs(p.data[i]!), p.data[i + 1]!, Math.abs(p.data[i + 2]!), p.data[i + 3]!) / 32767;
      }
      const h = Math.max(0.6, Math.min(11.2, Math.sqrt(a) * 11.2));
      out.push(`M${x} ${(12 - h).toFixed(1)}V${(12 + h).toFixed(1)}`);
    }
    return out.join("");
  }, [clip.peaks, clip.sourceIn, clip.sourceOut, width]);
  if (compact) {
    return <div className="absolute top-[19px] right-2 left-2 h-[7px] bg-[repeating-linear-gradient(90deg,var(--color-border-strong)_0px,var(--color-border-strong)_2px,#0000_2px,#0000_4px)]" />;
  }
  return (
    <svg className="absolute top-1 left-0 h-6 text-(--clip,var(--color-text-secondary))" width={width} height={24} viewBox={`0 0 ${width} 24`} data-testid={`waveform-${clip.id}`}>
      <path d={d} stroke="currentColor" strokeWidth={1.5} strokeLinecap="round" fill="none" />
    </svg>
  );
}

function Filmstrip({ clip, width }: { clip: TimelineClip; width: number }) {
  const f = clip.filmstrip;
  if (!f) return <div className="mosio-film-stripes absolute inset-0" />;
  const h = 32;
  const tw = (f.tileWidth * h) / f.tileHeight;
  const n = Math.max(1, Math.ceil(width / tw));
  const span = (clip.sourceOut ?? 0) - (clip.sourceIn ?? 0);
  return (
    <div className="absolute inset-0 flex overflow-hidden" data-testid={`filmstrip-${clip.id}`}>
      {Array.from({ length: n }, (_, k) => {
        // source time at the middle of this tile, then the nearest filmstrip tile
        const t = (clip.sourceIn ?? 0) + (((k + 0.5) * tw) / width) * span;
        const tile = Math.min(f.count - 1, Math.max(0, Math.floor((t * 1e6 * f.count) / f.durationUs)));
        return (
          <div
            key={k}
            className="h-full shrink-0 border-r-2 border-surface-card"
            style={{ width: tw, backgroundImage: `url("${f.url}")`, backgroundSize: `${tw * f.count}px ${h}px`, backgroundPosition: `-${tile * tw}px 0`, opacity: 0.85 }}
          />
        );
      })}
    </div>
  );
}

interface Drag {
  clip: string;
  mode: "head" | "tail" | "move";
  /** frame the dragged edge snapped to (draws a guide) */
  snap?: number | null;
  /** dropped, waiting for the edit to come back */
  pending?: boolean;
  x0: number;
  delta: number;
}

/** a clip's hue: a CSS variable a host can set (--clip-scene, --clip-video, ...), with a default */
const TONES = {
  scene: ["--clip-scene", "#7b93f0"],
  video: ["--clip-video", "#5ec2c8"],
  voice: ["--clip-voice", "#d590d0"],
  music: ["--clip-music", "#7fcf9a"],
  sfx: ["--clip-sfx", "#f0a35e"],
  caption: ["--clip-caption", "#b9a2ec"],
  camera: ["--clip-camera", "#f0bd66"],
} as const;
type Tone = keyof typeof TONES;
function clipTone(clip: TimelineClip, track: TimelineTrack): Tone {
  if (track.kind === "camera") return "camera";
  if (clip.kind === "html") return "scene";
  if (clip.kind === "caption") return "caption";
  if (clip.kind !== "audio") return "video";
  if (/sfx|fx|effect|sound/i.test(track.id)) return "sfx";
  return track.icon === "music" ? "music" : "voice";
}
function toneVars(tone: Tone) {
  const [v, d] = TONES[tone];
  const c = `var(${v}, ${d})`;
  return {
    ["--clip" as string]: c,
    ["--clip-fill" as string]: `color-mix(in oklab, ${c} 20%, var(--color-surface-card))`,
    ["--clip-edge" as string]: `color-mix(in oklab, ${c} 55%, transparent)`,
  };
}

function ClipView({ clip, track, ppf, selected, drag, fps, sceneEdit, slim, onPointerDown, onSelect }: {
  clip: TimelineClip; track: TimelineTrack; ppf: number; selected: boolean; drag: Drag | null; fps: number; sceneEdit: boolean; slim?: boolean;
  onPointerDown: (e: RPointerEvent, mode: Drag["mode"]) => void; onSelect: () => void;
}) {
  let start = clip.start, frames = clip.frames;
  if (drag?.clip === clip.id) {
    if (drag.mode === "move") start += drag.delta;
    if (drag.mode === "head") (start += drag.delta), (frames -= drag.delta);
    if (drag.mode === "tail") frames += drag.delta;
  }
  // the slim (review) timeline draws a scene as a name-only block with a 1 px gap to its neighbours
  const left = start * ppf + (slim && clip.kind === "html" ? 1 : 0), width = Math.max(4, frames * ppf - (slim && clip.kind === "html" ? 2 : 0));
  const plain = slim && clip.kind === "html";
  const footage = clip.kind === "video" || clip.kind === "image" || clip.kind === "sequence";
  const audio = clip.kind === "audio";
  const trimState = selected && footage;
  // HTML scenes and captions take their timing from the composition; only footage and audio clips move here
  const tone = clipTone(clip, track);
  const fixed = (clip.kind === "html" && !sceneEdit) || clip.kind === "caption" || track.locked;
  return (
    <div
      role="button"
      tabIndex={0}
      aria-pressed={selected}
      title={fixed ? (clip.kind === "html" ? `${clip.name}: this runtime cannot move or retime scenes yet (needs media.scene_edit). Change timing in Code or ask the agent.` : `${clip.name}: fixed on this track`) : clip.kind === "html" ? `${clip.name}: drag to reorder, drag its end to change its length` : undefined}
      data-testid={`clip-${clip.id}`}
      data-selected={selected || undefined}
      onClick={(e) => (e.stopPropagation(), onSelect())}
      onPointerDown={(e) => onPointerDown(e, "move")}
      className={cn(
        plain ? "absolute top-0 bottom-0 flex min-w-0 items-center overflow-clip rounded-md outline-none" : "absolute top-[5px] bottom-[5px] flex min-w-0 items-center overflow-clip rounded-md outline-none",
        fixed ? "cursor-default" : drag?.clip === clip.id ? "cursor-grabbing" : "cursor-grab",
        // each kind of clip has its own hue (scene, footage, voice, music, sound effect, caption): tinted fill and edge
        footage && "border border-(--clip-edge) bg-surface-hover",
        trimState && "border-text-primary",
        audio && "block border border-(--clip-edge) bg-(--clip-fill)",
        (clip.kind === "caption" || clip.kind === "html") && "border border-(--clip-edge) bg-(--clip-fill) px-2",
        plain && "pr-2 pl-[18px]",
        selected && !footage && (plain ? "shadow-[inset_0_0_0_2px_var(--color-accent-blue)]" : "border-transparent bg-surface-hover shadow-[0_0_0_1.5px_var(--color-accent-blue)]"),
        clip.muted && "opacity-50",
        drag?.clip === clip.id && (drag.pending ? "opacity-70" : "shadow-[0_0_0_1.5px_var(--color-accent-blue-edge)]"),
      )}
      style={{ left, width, ...toneVars(tone), ...(plain ? { ["--clip-edge" as string]: "#2e3a66", ["--clip-fill" as string]: "#141a2e" } : null) }}
    >
      {footage && <Filmstrip clip={clip} width={width} />}
      {audio && <Waveform clip={clip} width={width} compact={track.compact} />}
      {clip.transitionFrames ? (
        <div className="absolute top-0 bottom-0 left-0 bg-[linear-gradient(90deg,var(--color-surface-ground),transparent)]" style={{ width: clip.transitionFrames * ppf }} />
      ) : null}
      {footage && (
        <>
          <span className="relative z-[1] min-w-0 flex-1 truncate px-2 font-sans text-xs text-text-primary [text-shadow:0_1px_2px_#000c]">{clip.name}</span>
          {(clip.note || clip.speed !== undefined) && (
            <span className="relative z-[1] mr-1.5 flex items-center gap-1 rounded-[3px] bg-surface-raised/80 px-1 font-sans text-[11px] text-text-secondary">
              {clip.speed === 0 && <SnowflakeIcon size={10} />}
              {clip.note ?? (clip.speed === 0 ? "freeze" : `${clip.speed}×`)}
            </span>
          )}
        </>
      )}
      {audio && (
        <span className={cn("absolute top-1 left-1.5 z-[1] rounded-[3px] bg-surface-raised px-1 font-sans text-[11px] text-text-primary", track.compact && "top-0.5 left-5")}>
          {clip.name}
          {clip.note ? <span className="text-text-secondary"> · {clip.note}</span> : null}
        </span>
      )}
      {!footage && !audio && (
        <>
          {clip.kind === "html" && !plain &&
            (clip.thumb ? (
              <img src={clip.thumb} alt="" draggable={false} className="-ml-1 mr-2 h-[calc(100%-6px)] max-h-7 shrink-0 rounded-[3px] object-cover" />
            ) : (
              <span className="mr-2 rounded-[3px] border border-border-strong px-1 font-sans text-[10px] text-text-secondary">HTML</span>
            ))}
          <span className={cn("min-w-0 flex-1 truncate font-sans text-text-primary", plain ? "text-[13px] font-medium" : "text-xs")}>{clip.name}</span>
          {selected && !plain && clip.note && <span className="ml-2 font-sans text-[11px] text-text-secondary">{clip.note}</span>}
        </>
      )}
      {/* HTML scene: drag the end to change its length */}
      {clip.kind === "html" && sceneEdit && !track.locked && (
        <div data-testid={`retime-${clip.id}`} title="Drag to change the scene length" onPointerDown={(e) => (e.stopPropagation(), onPointerDown(e, "tail"))} className={cn("absolute top-0 right-0 bottom-0 z-[2] w-1.5 cursor-ew-resize hover:bg-border-strong", selected && "bg-text-primary")} />
      )}
      {/* trim handles: always hit-testable, drawn white in the trim state (design: 4 px Footage Trim Handle) */}
      {(footage || audio) && (
        <>
          <div data-testid={`trim-head-${clip.id}`} onPointerDown={(e) => (e.stopPropagation(), onPointerDown(e, "head"))} className={cn("absolute top-0 bottom-0 left-0 z-[2] w-1.5 cursor-ew-resize", selected && "bg-text-primary")} />
          <div data-testid={`trim-tail-${clip.id}`} onPointerDown={(e) => (e.stopPropagation(), onPointerDown(e, "tail"))} className={cn("absolute top-0 right-0 bottom-0 z-[2] w-1.5 cursor-ew-resize", selected && "bg-text-primary")} />
        </>
      )}
      {drag?.clip === clip.id && !drag.pending && (
        <span data-testid="drag-feedback" className="absolute -top-0 left-1/2 z-[3] -translate-x-1/2 rounded-[3px] bg-accent-blue px-1 font-sans text-[10px] whitespace-nowrap text-text-on-accent">
          {drag.mode === "move" ? "move" : `trim ${drag.mode}`} {drag.delta > 0 ? "+" : ""}
          {drag.delta} f · {formatTimecode(drag.mode === "tail" ? start + frames : start, fps)}
        </span>
      )}
    </div>
  );
}

/** a named time point: drag it along its scene (snaps to the playhead), double-click to reset it to its default */
function MarkerHandle({ m, ppf, fps, playheadNow, editable, onDrop }: { m: TimelineMarker; ppf: number; fps: number; playheadNow: () => number; editable: boolean; onDrop: (frame: number | null) => void }) {
  const [at, setAt] = useState<number | null>(null);
  const frame = at ?? m.frame;
  const down = (e: RPointerEvent) => {
    if (!editable || e.button !== 0) return;
    e.stopPropagation();
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
    const x0 = e.clientX;
    let f = m.frame;
    let moved = false;
    const move = (ev: PointerEvent) => {
      if (!moved && Math.abs(ev.clientX - x0) < 3) return;
      moved = true;
      f = Math.round(m.frame + (ev.clientX - x0) / ppf);
      const playhead = playheadNow();
      if (!ev.altKey && Math.abs(f - playhead) * ppf < 6) f = playhead;
      f = Math.max(m.min, Math.min(m.max, f));
      setAt(f);
    };
    const up = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
      if (moved && f !== m.frame) onDrop(f);
      else setAt(null);
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
  };
  // the stored frame arrives after the edit: drop the local position then
  useEffect(() => setAt(null), [m.frame]);
  return (
    <div
      className={cn("group absolute top-0 bottom-0 z-[3] flex w-3 -translate-x-1/2 justify-center", editable ? "cursor-ew-resize" : "pointer-events-none")}
      style={{ left: frame * ppf }}
      onPointerDown={down}
      onClick={(e) => e.stopPropagation()}
      onDoubleClick={(e) => (e.stopPropagation(), m.overridden && onDrop(null))}
      title={`${m.label} · ${formatTimecode(frame, fps)}${m.overridden ? " (moved; double-click to reset)" : ""}`}
      data-testid={`marker-${m.id}`}
    >
      <div className={cn("h-full w-px", m.overridden ? "bg-accent-amber" : "bg-text-secondary group-hover:bg-text-primary")} />
      <span className={cn("absolute top-0.5 left-1.5 rounded-[3px] px-1 font-sans text-[10px] whitespace-nowrap", m.overridden ? "bg-accent-amber text-surface-ground" : "bg-surface-raised text-text-secondary group-hover:text-text-primary")}>
        {m.label}
      </span>
    </div>
  );
}

const CACHE_STYLE: Record<string, string> = {
  hit: "bg-status-success-glow border-status-success/40",
  dedup: "bg-status-success-glow border-status-success/40",
  done: "bg-status-success-glow border-status-success/40",
  miss: "bg-accent-amber-glow border-accent-amber-edge",
  rendering: "bg-accent-blue-glow border-accent-blue-edge motion-safe:animate-pulse",
};

export function MediaTimeline(p: MediaTimelineProps) {
  const lanesRef = useRef<HTMLDivElement>(null);
  // the playhead moves many times a second while playing: the clip lanes below are memoised without it, and what
  // needs it (snapping, the clip menu) reads it from here when used
  const live = useRef(p);
  live.current = p;
  const [drag, setDrag] = useState<Drag | null>(null);
  // after a drop the clip stays where it was dropped until the edited tracks arrive (no snap back, then jump)
  const [held, setHeld] = useState<Drag | null>(null);
  useEffect(() => setHeld(null), [p.tracks]);
  useEffect(() => {
    if (!held) return;
    const t = setTimeout(() => setHeld(null), 4000); // the edit failed or changed nothing: let go
    return () => clearTimeout(t);
  }, [held]);
  const frame = useRef(0);
  // zoom around the cursor: remember which frame was under it, then restore its screen position after the re-layout
  const anchor = useRef<{ frame: number; x: number } | null>(null);
  const zoomRef = useRef({ ppf: p.pxPerFrame, onZoom: p.onZoom });
  zoomRef.current = { ppf: p.pxPerFrame, onZoom: p.onZoom };
  useEffect(() => {
    const el = lanesRef.current;
    if (!el) return;
    const wheel = (e: WheelEvent) => {
      const { ppf, onZoom } = zoomRef.current;
      if (!e.ctrlKey && !e.metaKey) {
        // the lanes only scroll sideways: a mouse wheel (vertical) moves the timeline left/right; a trackpad's
        // horizontal swipe and Shift+wheel already do, so leave those to the browser
        if (Math.abs(e.deltaY) > Math.abs(e.deltaX) && !e.shiftKey) {
          e.preventDefault();
          el.scrollLeft += e.deltaMode === 1 ? e.deltaY * 16 : e.deltaY;
        }
        return;
      }
      if (!onZoom) return;
      e.preventDefault();
      const r = el.getBoundingClientRect();
      const x = e.clientX - r.left;
      anchor.current = { frame: (x + el.scrollLeft) / ppf, x };
      const dy = e.deltaMode === 1 ? e.deltaY * 16 : e.deltaY;
      onZoom(ppf * Math.exp(-Math.max(-10, Math.min(10, dy)) * 0.01));
      requestAnimationFrame(() => (anchor.current = null)); // a zoom clamped at its limit re-lays nothing out
    };
    el.addEventListener("wheel", wheel, { passive: false });
    return () => el.removeEventListener("wheel", wheel);
  }, []);
  useLayoutEffect(() => {
    const el = lanesRef.current, a = anchor.current;
    if (!el || !a) return;
    el.scrollLeft = a.frame * p.pxPerFrame - a.x;
    anchor.current = null;
  }, [p.pxPerFrame]);
  const width = Math.max(1, p.totalFrames * p.pxPerFrame);
  const secPx = p.fps * p.pxPerFrame;
  const slim = !!p.slimHeaders && p.trackHeaders === false;
  const laneH = slim ? 32 : LANE;
  const rulerH = slim ? 19 : 24;
  // the review ruler labels m:ss at a round step (1, 2, 5, 10, 15, 30 s...) wide enough to read at any width
  const tickEvery = slim ? (NICE_STEPS.find((n) => n * secPx >= 64) ?? 600) : secPx < 40 ? Math.ceil(40 / secPx) : 1;
  const ticks = Array.from({ length: Math.floor(p.totalFrames / p.fps / tickEvery) + 1 }, (_, i) => i * tickEvery);
  // the labels only change with the zoom or the length, not with the playhead
  const rulerTicks = useMemo(
    () =>
      ticks.map((s) => (
        slim ? (
          <span key={s} className="absolute top-0 font-mono text-[11px] whitespace-nowrap text-text-secondary tabular-nums" style={{ left: s * secPx }}>
            {Math.floor(s / 60)}:{String(s % 60).padStart(2, "0")}
          </span>
        ) : (
        <div key={s} className="absolute top-0 flex h-full flex-col justify-between" style={{ left: s * secPx }}>
          <span className="pt-[3px] pl-1 text-[11px] text-text-secondary">{formatTimecode(s * p.fps, p.fps, true)}</span>
          <div className="h-2 w-px bg-text-secondary" />
        </div>
        )
      )),
    // eslint-disable-next-line react-hooks/exhaustive-deps -- `ticks` is derived from these
    [p.totalFrames, p.fps, secPx, tickEvery, slim],
  );
  const frameAtX = (clientX: number) => {
    const r = lanesRef.current!.getBoundingClientRect();
    return Math.max(0, Math.min(p.totalFrames - 1, Math.round((clientX - r.left + lanesRef.current!.scrollLeft) / p.pxPerFrame)));
  };
  // scrub: press on the ruler or grab the playhead head, then drag; the Player follows (one seek per frame)
  const scrub = (e: RPointerEvent) => {
    if (e.button !== 0) return;
    e.preventDefault();
    e.stopPropagation();
    p.onSeek?.(frameAtX(e.clientX));
    const el = e.currentTarget as HTMLElement;
    el.setPointerCapture(e.pointerId);
    let x = e.clientX, raf = 0;
    const move = (ev: PointerEvent) => {
      x = ev.clientX;
      if (!raf) raf = requestAnimationFrame(() => ((raf = 0), p.onSeek?.(frameAtX(x))));
    };
    const up = () => {
      cancelAnimationFrame(raf);
      p.onSeek?.(frameAtX(x));
      el.removeEventListener("pointermove", move);
      el.removeEventListener("pointerup", up);
      el.removeEventListener("pointercancel", up);
    };
    el.addEventListener("pointermove", move);
    el.addEventListener("pointerup", up);
    el.addEventListener("pointercancel", up);
  };
  const sceneEdit = Boolean(p.onSceneMove || p.onSceneRetime);
  const startDrag = (clip: TimelineClip, track: TimelineTrack) => (e: RPointerEvent, mode: Drag["mode"]) => {
    const scene = clip.kind === "html";
    if (track.locked || e.button !== 0 || clip.kind === "caption" || (scene && (!sceneEdit || mode === "head"))) return;
    (e.target as HTMLElement).setPointerCapture(e.pointerId);
    let d: Drag = { clip: clip.id, mode, x0: e.clientX, delta: 0 };
    let moved = false;
    // edges a dragged edge snaps to: the start, the playhead and every other clip's edges (not scenes: they ripple)
    const targets = scene ? [] : [0, live.current.playhead, ...p.tracks.flatMap((t) => t.clips.filter((c) => c.id !== clip.id).flatMap((c) => [c.start, c.start + c.frames]))];
    const move = (ev: PointerEvent) => {
      // a drag starts after 3 px, so a wobbly click never nudges a clip at low zoom
      if (!moved && Math.abs(ev.clientX - d.x0) < 3) return;
      let delta = Math.round((ev.clientX - d.x0) / p.pxPerFrame);
      let snap: number | null = null;
      if (!ev.altKey && targets.length) {
        const edges = mode === "move" ? [clip.start, clip.start + clip.frames] : mode === "head" ? [clip.start] : [clip.start + clip.frames];
        let best = 6 / p.pxPerFrame; // within 6 px, in frames; hold Alt to place freely
        let shift = 0;
        for (const edge of edges)
          for (const t of targets) {
            const diff = t - (edge + delta);
            if (Math.abs(diff) < best) {
              best = Math.abs(diff);
              shift = diff;
              snap = t;
            }
          }
        delta += shift;
      }
      if (mode === "head") delta = Math.min(delta, clip.frames - 1);
      if (mode === "tail") delta = Math.max(delta, 1 - clip.frames);
      if (mode !== "tail") delta = Math.max(delta, -clip.start);
      moved = true;
      d = { ...d, delta, snap };
      // one render per animation frame, however many pointer events arrive
      if (!frame.current) frame.current = requestAnimationFrame(() => ((frame.current = 0), setDrag(d)));
    };
    const up = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
      cancelAnimationFrame(frame.current);
      frame.current = 0;
      setDrag(null);
      if (!moved || d.delta === 0) return;
      setHeld({ ...d, snap: null, pending: true });
      if (scene) {
        if (mode === "move") live.current.onSceneMove?.(clip.id, clip.start + d.delta + clip.frames / 2);
        else live.current.onSceneRetime?.(clip.id, clip.frames + d.delta);
      } else if (mode === "move") live.current.onMove?.(clip.id, d.delta);
      else live.current.onTrim?.(clip.id, mode, d.delta);
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
  };
  const actions = (clip: TimelineClip): MenuAction[] => {
    const ph = live.current.playhead;
    const inside = ph > clip.start && ph < clip.start + clip.frames;
    const footage = clip.kind !== "audio";
    return [
      { id: "split", label: "Split at playhead", hint: "S", icon: <ScissorsIcon size={12} />, disabled: !inside },
      ...(footage ? [{ id: "freeze", label: "Freeze frame at playhead", icon: <SnowflakeIcon size={12} />, disabled: !(ph >= clip.start && ph < clip.start + clip.frames) }] : []),
      { id: "trim-to-playhead", label: "Trim end to playhead", disabled: !inside },
      ...(footage ? [{ id: clip.transitionFrames ? "remove-transition" : "crossfade", label: clip.transitionFrames ? "Remove transition" : "Crossfade in (15 f)", icon: <LayersIcon size={12} /> }] : []),
      { id: clip.muted ? "unmute" : "mute", label: clip.muted ? "Unmute clip" : "Mute clip", icon: clip.muted ? <VolumeIcon size={12} /> : <MuteIcon size={12} /> },
      { id: "reveal", label: "Reveal in assets" },
    ];
  };
  const laneBody = useMemo(
    () =>
      p.tracks.map((t) => (
              <Fragment key={t.id}>
                {t.markers?.map((m) => <MarkerHandle key={m.id} m={m} ppf={p.pxPerFrame} fps={p.fps} playheadNow={() => live.current.playhead} onDrop={(f) => live.current.onMarkerMove?.(t.id, m.id, f)} editable={!!p.onMarkerMove && !t.locked} />)}
                {t.clips.map((c) => {
                  const view = (
                    <ClipView
                      clip={c}
                      track={t}
                      ppf={p.pxPerFrame}
                      fps={p.fps}
                      selected={p.selectedClip === c.id}
                      drag={drag ?? (held?.clip === c.id ? held : null)}
                      sceneEdit={sceneEdit}
                      slim={slim}
                      onSelect={() => live.current.onSelect?.(c.id)}
                      onPointerDown={startDrag(c, t)}
                    />
                  );
                  return c.kind === "html" || c.kind === "caption" ? (
                    <div key={c.id}>{view}</div>
                  ) : (
                    <ContextMenu key={c.id} actions={() => actions(c)} onAction={(a) => live.current.onAction?.(c.id, a as ClipAction)}>
                      {/* Base UI's trigger clones this element and passes props + ref: it must be a DOM element */}
                      <div className="contents" data-testid={`clip-trigger-${c.id}`}>
                        {view}
                      </div>
                    </ContextMenu>
                  );
                })}
              </Fragment>
      )),
    // eslint-disable-next-line react-hooks/exhaustive-deps -- handlers read `live`; the playhead is left out on purpose
    [p.tracks, p.pxPerFrame, p.fps, p.selectedClip, drag, held, sceneEdit, slim, !!p.onMarkerMove, !!p.onAction],
  );
  const lanes = p.tracks.map((t, i) => (
    <div key={t.id} className={cn("relative", !slim && "border-b border-border-default")} style={{ height: laneH }}>
      {laneBody[i]}
      {p.trackOverlays?.[t.id]}
    </div>
  ));
  const before = p.extraLanes?.filter((l) => !l.after) ?? [];
  const after = p.extraLanes?.filter((l) => l.after) ?? [];
  return (
    <div className="flex min-h-0 flex-col bg-surface-ground font-sans" data-testid="media-timeline">
      {p.header}
      <div className="relative flex min-h-0 flex-1 overflow-hidden">
        {slim && (
          <div className="z-10 flex w-[var(--tl-label-w,70px)] shrink-0 flex-col bg-surface-raised" data-testid="timeline-labels">
            <div className="shrink-0" style={{ height: rulerH }} />
            {before.map((l) => (
              <div key={l.id} className="flex shrink-0 items-center truncate pl-[var(--tl-label-pl,18px)] text-[11px] text-text-secondary" style={{ height: l.height }}>
                {l.label}
              </div>
            ))}
            {p.tracks.map((t) => (
              <div key={t.id} className="flex shrink-0 items-center truncate pl-[var(--tl-label-pl,18px)] text-[11px] text-text-secondary" style={{ height: laneH }} title={t.name}>
                <span className="truncate">{t.name}</span>
              </div>
            ))}
            {after.map((l) => (
              <div key={l.id} className="flex shrink-0 items-center truncate pl-[var(--tl-label-pl,18px)] text-[11px] text-text-secondary" style={{ height: l.height }}>
                {l.label}
              </div>
            ))}
          </div>
        )}
        {p.trackHeaders !== false && <div className="z-10 flex w-[168px] shrink-0 flex-col bg-surface-raised">
          <div className="flex h-6 shrink-0 items-center border-r border-b border-border-default px-3">
            <span className="text-xs text-text-primary" data-testid="timeline-timecode">{formatTimecode(p.playhead, p.fps).slice(3)}</span>
          </div>
          {p.cache && (
            <div className="flex h-[18px] shrink-0 items-center border-r border-b border-border-default px-3">
              <span className="text-[10px] tracking-[0.08em] text-text-secondary uppercase">Cache</span>
            </div>
          )}
          {before.map((l) => (
            <div key={l.id} className="flex shrink-0 items-center border-r border-b border-border-default px-3 text-xs text-text-secondary" style={{ height: l.height }}>
              {l.label}
            </div>
          ))}
          {p.tracks.map((t) => {
            const Icon = TRACK_ICONS[t.icon ?? (t.kind === "audio" ? "voice" : t.kind === "video" ? "footage" : t.kind === "captions" ? "captions" : "motion")] ?? FilmIcon;
            return (
              <div key={t.id} className="flex shrink-0 items-center gap-2 border-r border-b border-border-default px-3" style={{ height: LANE }} data-testid={`track-${t.id}`}>
                <Icon className="text-text-secondary" />
                <span className="flex-1 truncate text-xs font-medium text-text-primary">{t.name}</span>
                {t.kind === "audio" ? (
                  <button type="button" aria-label={`${t.muted ? "Unmute" : "Mute"} ${t.name}`} onClick={() => p.onTrackToggle?.(t.id, "mute")} className={cn("text-text-secondary hover:text-text-primary", t.muted && "text-status-error")}>
                    {t.muted ? <MuteIcon /> : <VolumeIcon />}
                  </button>
                ) : (
                  <EyeIcon className="text-text-secondary" />
                )}
                {t.kind === "audio" && (
                  <button type="button" aria-label={`Solo ${t.name}`} onClick={() => p.onTrackToggle?.(t.id, "solo")} className={cn("rounded-[3px] px-0.5 text-[10px] font-bold", t.solo ? "bg-accent-amber text-surface-ground" : "text-text-secondary hover:text-text-primary")}>
                    S
                  </button>
                )}
                <LockIcon className="text-text-secondary" />
              </div>
            );
          })}
        </div>}
        <div
          ref={lanesRef}
          className="relative min-w-0 flex-1 overflow-x-auto overflow-y-hidden"
          onClick={() => p.onSelect?.(null)}
          onPointerDown={(e) => {
            // middle-button drag pans the timeline
            if (e.button !== 1) return;
            e.preventDefault();
            const el = e.currentTarget, x0 = e.clientX, s0 = el.scrollLeft;
            el.setPointerCapture(e.pointerId);
            const move = (ev: PointerEvent) => (el.scrollLeft = s0 - (ev.clientX - x0));
            const up = () => (el.removeEventListener("pointermove", move), el.removeEventListener("pointerup", up));
            el.addEventListener("pointermove", move);
            el.addEventListener("pointerup", up);
          }}
        >
          <div className="relative" style={{ width }}>
            <div
              className={cn("relative cursor-ew-resize border-b", slim ? "border-dashed border-border-strong" : "mosio-ruler border-border-default")}
              style={{ height: rulerH, ...(slim ? null : { ["--mosio-tick" as string]: `${secPx / 4}px` }) }}
              onPointerDown={scrub}
              data-testid="timeline-ruler"
            >
              {rulerTicks}
            </div>
            {p.cache && (
              <div className="relative h-[18px] border-b border-border-default" data-testid="cache-lane">
                {p.cache.map((u) => (
                  <div
                    key={u.id}
                    title={`${u.id} · ${u.path} · ${u.reason}`}
                    data-testid={`cache-${u.id}`}
                    data-status={u.status}
                    data-path={u.path}
                    className={cn("absolute top-[3px] bottom-[3px] rounded-[3px] border", CACHE_STYLE[u.status])}
                    style={{ left: u.start * p.pxPerFrame + 1, width: Math.max(2, (u.end - u.start) * p.pxPerFrame - 2) }}
                  >
                    {u.path === "stream_copy" && <span className="absolute inset-0 rounded-[2px] bg-[repeating-linear-gradient(90deg,var(--color-accent-blue-edge)_0px,var(--color-accent-blue-edge)_2px,#0000_2px,#0000_6px)]" />}
                  </div>
                ))}
              </div>
            )}
            {before.map((l) => (
              <div key={l.id} className={cn("relative", !slim && "border-b border-border-default")} style={{ height: l.height }} data-testid={`lane-${l.id}`}>
                {l.node}
              </div>
            ))}
            {lanes}
            {after.map((l) => (
              <div key={l.id} className="relative" style={{ height: l.height }} data-testid={`lane-${l.id}`}>
                {l.node}
              </div>
            ))}
            {p.range && (
              <div
                data-testid="range-selection"
                className="pointer-events-none absolute bottom-0 border-x border-accent-blue bg-accent-blue-glow/60"
                style={{ top: rulerH, left: p.range.start * p.pxPerFrame, width: (p.range.end - p.range.start) * p.pxPerFrame }}
              >
                <div className="absolute top-0 -left-[3px] h-4 w-[5px] rounded-sm bg-accent-blue" />
                <div className="absolute top-0 -right-[3px] h-4 w-[5px] rounded-sm bg-accent-blue" />
              </div>
            )}
            {drag?.snap != null && <div className="pointer-events-none absolute top-0 bottom-0 z-[4] w-px bg-accent-amber" style={{ left: drag.snap * p.pxPerFrame }} data-testid="snap-guide" />}
            <div className={cn("pointer-events-none absolute bottom-0 z-[5] flex flex-col items-center bg-text-primary", slim ? "w-0.5 -translate-x-px" : "w-px")} style={{ top: rulerH - 2, left: p.playhead * p.pxPerFrame }} data-testid="playhead">
              {/* the head is the handle: grab it and drag to scrub (wider hit area than the marker) */}
              <div className={cn("pointer-events-auto flex w-5 cursor-grab touch-none justify-center active:cursor-grabbing", slim ? "-mt-[10px] h-5 items-start" : "-mt-[22px] h-[36px] items-end")} onPointerDown={scrub} data-testid="playhead-handle" title="Drag to scrub">
                <div className={slim ? "size-2.5 rounded-[3px] bg-text-primary" : "h-3.5 w-[11px] rounded-b-[3px] bg-text-primary"} />
              </div>
            </div>
          </div>
        </div>
      </div>
    </div>
  );
}

export { HEADER as TIMELINE_HEADER_WIDTH, LANE as TIMELINE_LANE_HEIGHT };
export { ImageIcon };
