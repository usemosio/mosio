/**
 * The Review timeline: a label column (Catatan / Visual / Audio), a ruler you scrub, the notes lane (drag for a range
 * note, click a pin to pick its note), the scenes as clips with a diamond at every cut (a note on that transition) and the
 * audio lane (a click selects a sound; notes ranges stay in the Catatan lane). Zoom with the slider, Pas, Ctrl+wheel or +/-. The playhead and its time
 * bubble are moved straight in the DOM from the player's frame signal (a transform, never React state), so playback
 * re-renders nothing here; React only changes when the scene, the notes or the zoom change.
 */
import { focusComposer } from "../notes/focus.ts";
import { memo, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { deriveTimeline } from "@mosio/protocol";
import type { NoteData } from "@mosio/protocol";
import { Tip, cn } from "@mosio/ui";
import { useStudio, useStudioContext } from "../state/react.ts";
import { reviewPair } from "../state/model.ts";
import { clock, kindOf, kindVars } from "../notes/draw.ts";
import { useFocusNote } from "../notes/focus.ts";
import { deleteNoteWithUndo } from "../notes/delete.ts";
import { useNotes, useNotesStore } from "../notes/use-notes.ts";
import { sceneName, useActiveSceneIndex } from "./ScenesRail.tsx";
import { AgentClipGlow, AgentStatus } from "./AgentActivity.tsx";
import { clampRange, frameFromX, moveEdge, stepFor } from "../notes/range.ts";
import { audioClips, useAudioSeconds, type AudioClip } from "./audio-lengths.ts";

const MIN_Z = 1;
const MAX_Z = 8;
const DRAG_MIN_S = 0.3;
const AUDIO_NOTE_S = 4;
const clampZ = (z: number) => Math.min(MAX_Z, Math.max(MIN_Z, z));

type Scene = { id: string; start_frame: number; frames: number; title?: string | null };

/** the scenes the compared versions differ in (Compare mode), from the engine's diff */
export function useCompareChanged(): ReadonlySet<string> {
  const { controller } = useStudioContext();
  const comparing = useStudio((s) => s.mode === "review" && !!s.project);
  const revisions = useStudio((s) => s.project?.revisions ?? []);
  const compareWith = useStudio((s) => s.compareWith);
  const [ids, setIds] = useState<ReadonlySet<string>>(new Set());
  const pair = comparing ? reviewPair(revisions, compareWith) : null;
  const key = pair ? `${pair.a.id}:${pair.b.id}` : "";
  useEffect(() => {
    const h = controller.handle;
    if (!pair || !h) return setIds(new Set());
    let alive = true;
    h.revisions.diff(pair.a.id, pair.b.id).then(
      (d) => alive && setIds(new Set(d.affected_scenes)),
      () => alive && setIds(new Set()),
    );
    return () => {
      alive = false;
    };
  }, [controller, key]); // eslint-disable-line react-hooks/exhaustive-deps -- `pair` is derived from key
  return ids;
}

export function ReviewTimeline() {
  const { player } = useStudioContext();
  const snap = useStudio((s) => s.project?.snapshot ?? null);
  const [z, setZ] = useState(1);
  const scroll = useRef<HTMLDivElement>(null);
  const inner = useRef<HTMLDivElement>(null);
  const root = useRef<HTMLDivElement>(null);
  const width = useRef(0);
  const total = Math.max(1, snap?.composition.total_frames ?? 1);
  const rate = snap?.composition.rate ?? { num: 30, den: 1 };
  const fps = rate.num / rate.den;
  const secs = total / fps;

  // the width of the zoomed track, for the playhead's transform and the ruler's tick spacing
  const [px, setPx] = useState(0);
  useEffect(() => {
    const el = inner.current;
    if (!el) return;
    const ro = new ResizeObserver(() => {
      width.current = el.clientWidth;
      setPx(el.clientWidth);
    });
    ro.observe(el);
    return () => ro.disconnect();
  }, [snap?.project_id]);

  const zoom = useCallback(
    (next: number) => {
      const nz = clampZ(next);
      setZ(nz);
      // keep the playhead in the middle of what is shown
      requestAnimationFrame(() => {
        const sc = scroll.current;
        if (sc) sc.scrollLeft = (player.frame.get() / total) * sc.scrollWidth - sc.clientWidth / 2;
      });
    },
    [player, total],
  );
  // Ctrl+wheel zooms; + and - keys zoom (not while typing)
  useEffect(() => {
    const sc = scroll.current;
    if (!sc) return;
    const wheel = (e: WheelEvent) => {
      if (!e.ctrlKey && !e.metaKey) return;
      e.preventDefault();
      zoom(z * (e.deltaY < 0 ? 1.15 : 1 / 1.15));
    };
    sc.addEventListener("wheel", wheel, { passive: false });
    const key = (e: KeyboardEvent) => {
      const t = e.target as HTMLElement | null;
      if (t && (t.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/.test(t.tagName))) return;
      if (e.altKey || e.ctrlKey || e.metaKey) return;
      if (e.key === "=" || e.key === "+") zoom(z * 1.5);
      else if (e.key === "-") zoom(z / 1.5);
    };
    window.addEventListener("keydown", key);
    return () => {
      sc.removeEventListener("wheel", wheel);
      window.removeEventListener("keydown", key);
    };
  }, [zoom, z]);

  if (!snap) return <div className="p-4 text-xs text-text-secondary">Belum ada proyek.</div>;
  return (
    <div ref={root} className="rv-tl" data-testid="panel-timeline">
      <div className="rv-tlh">
        <AgentStatus />
        <div className="rv-zoom">
          <Tip label="Perkecil" shortcut="-">
            <button type="button" className="rv-ib sm" aria-label="Perkecil" onClick={() => zoom(z / 1.5)} data-testid="tl-zoom-out">
              −
            </button>
          </Tip>
          <input type="range" min={MIN_Z} max={MAX_Z} step={0.1} value={z} aria-label="Zoom timeline" onChange={(e) => zoom(+e.target.value)} data-testid="tl-zoom" />
          <Tip label="Perbesar" shortcut="+">
            <button type="button" className="rv-ib sm" aria-label="Perbesar" onClick={() => zoom(z * 1.5)} data-testid="tl-zoom-in">
              +
            </button>
          </Tip>
          <Tip label="Pas di layar">
            <button type="button" className="rv-ib sm txt" aria-label="Pas di layar" onClick={() => zoom(1)} data-testid="tl-zoom-fit">
              Pas
            </button>
          </Tip>
        </div>
      </div>
      <div className="rv-tlwrap">
        <div className="rv-lnames" aria-hidden>
          <div style={{ height: 19 }} />
          <div className="rv-lname" style={{ height: 30 }}>
            Catatan
          </div>
          <div className="rv-lname" style={{ height: 32 }}>
            Visual
          </div>
          <div className="rv-lname" style={{ height: 37 }}>
            Audio
          </div>
        </div>
        <div className="rv-tlscroll" ref={scroll}>
          <div className="rv-tlinner" ref={inner} style={{ ["--z" as string]: z }}>
            <Ruler total={total} fps={fps} secs={secs} px={px} root={root} />
            <NotesLane total={total} fps={fps} />
            <Clips total={total} fps={fps} />
            <AudioLane total={total} fps={fps} />
            <Playhead total={total} fps={fps} width={width} scroll={scroll} z={z} />
          </div>
        </div>
      </div>
    </div>
  );
}

/** the playhead and its bubble: transform and text written from the frame signal, no React per frame */
const Playhead = memo(function Playhead({ total, fps, width, scroll, z }: { total: number; fps: number; width: { current: number }; scroll: { current: HTMLDivElement | null }; z: number }) {
  const { player } = useStudioContext();
  const ph = useRef<HTMLDivElement>(null);
  const bubble = useRef<HTMLSpanElement>(null);
  useEffect(() => {
    let lastText = "";
    const draw = (f: number) => {
      const w = width.current;
      if (ph.current) ph.current.style.transform = `translateX(${(f / total) * w}px)`;
      const t = clock(f / fps);
      if (bubble.current && t !== lastText) ((lastText = t), (bubble.current.textContent = t));
      const sc = scroll.current;
      if (z > 1 && sc && player.store.get().playing) {
        const x = (f / total) * w;
        if (x > sc.scrollLeft + sc.clientWidth - 40 || x < sc.scrollLeft) sc.scrollLeft = x - 40;
      }
    };
    draw(player.frame.get());
    return player.frame.subscribe(draw);
  }, [player, total, fps, width, scroll, z]);
  // the bubble is placed again when the track is resized
  useEffect(() => {
    if (ph.current) ph.current.style.transform = `translateX(${(player.frame.get() / total) * width.current}px)`;
  });
  return (
    <div ref={ph} className="rv-ph" style={{ left: 0 }} data-testid="timeline-playhead">
      <span ref={bubble} className="rv-phtime" />
    </div>
  );
});

/** seconds between ruler ticks so that labels stay about 64 px apart */
function tickStep(secs: number, px: number) {
  const want = (secs * 64) / Math.max(1, px);
  return [1, 2, 5, 10, 15, 30, 60, 120, 300].find((s) => s >= want) ?? 600;
}

const Ruler = memo(function Ruler({ total, fps, secs, px, root }: { total: number; fps: number; secs: number; px: number; root: { current: HTMLDivElement | null } }) {
  const { player } = useStudioContext();
  const ref = useRef<HTMLDivElement>(null);
  const step = tickStep(secs, px);
  const ticks: number[] = [];
  for (let s = 0; s <= secs; s += step) ticks.push(s);
  const down = (e: React.PointerEvent<HTMLDivElement>) => {
    const el = ref.current;
    if (!el || e.button !== 0) return;
    el.setPointerCapture(e.pointerId);
    player.pause();
    root.current?.classList.add("rv-scrubbing");
    const go = (ev: { clientX: number }) => {
      const r = el.getBoundingClientRect();
      player.seek(Math.max(0, Math.min(total - 1, Math.round(((ev.clientX - r.left) / r.width) * total))));
    };
    go(e);
    const up = () => {
      el.removeEventListener("pointermove", go);
      el.removeEventListener("pointerup", up);
      el.removeEventListener("pointercancel", up);
      root.current?.classList.remove("rv-scrubbing");
    };
    el.addEventListener("pointermove", go);
    el.addEventListener("pointerup", up);
    el.addEventListener("pointercancel", up);
  };
  return (
    <div className="rv-track">
      <div ref={ref} className="rv-ruler" onPointerDown={down} data-testid="timeline-ruler" aria-label="Garis waktu: seret untuk menggeser">
        {ticks.map((s) => (
          <span key={s} style={{ left: `${((s * fps) / total) * 100}%` }}>
            {clock(s)}
          </span>
        ))}
      </div>
    </div>
  );
});

/** the notes lane: a pin per note, a drag makes a range note (live label while dragging) */
export const NotesLane = memo(function NotesLane({ total, fps }: { total: number; fps: number }) {
  const { player, toasts } = useStudioContext();
  const { store, support } = useNotesStore();
  const notes = useNotes((s) => s.notes);
  const selected = useNotes((s) => s.selected);
  const peek = useNotes((s) => s.peek);
  const viewing = useStudio((s) => !!s.viewing);
  const focus = useFocusNote();
  const lane = useRef<HTMLDivElement>(null);
  const [born, setBorn] = useState<string | null>(null);
  const seen = useRef<Set<string> | null>(null);
  useEffect(() => {
    const ids = new Set(notes.map((n) => n.id));
    if (seen.current) {
      const add = notes.find((n) => !seen.current!.has(n.id));
      if (add) {
        setBorn(add.id);
        setTimeout(() => setBorn(null), 400);
      }
    }
    seen.current = ids;
  }, [notes]);
  // Delete or Backspace deletes the note whose pin is focused, or the selected note while nothing else holds the keys. It
  // leaves text fields alone, and a picked drawing (DrawToolbar takes that key first, in the capture phase).
  const canDelete = support.write && !viewing;
  useEffect(() => {
    if (!canDelete) return;
    const h = (e: KeyboardEvent) => {
      if (e.key !== "Delete" && e.key !== "Backspace") return;
      if (e.defaultPrevented || e.altKey || e.ctrlKey || e.metaKey || e.shiftKey) return;
      const t = e.target as HTMLElement | null;
      if (t && (t.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/.test(t.tagName))) return;
      const s = store.get();
      if (s.compose.picked !== null) return;
      const pin = t?.closest<HTMLElement>(".rv-npin")?.dataset.testid?.replace("note-marker-", "");
      const sel = s.selected;
      // keys that are not for a note: body, the lane itself, or the selected note's own marker or card button
      const own = !t || t === document.body || !!t.closest('[data-testid="notes-lane"]') || (!!sel && !!t.closest(`[data-testid="note-jump-${sel}"]`));
      const id = pin ?? (own ? sel : null);
      if (!id) return;
      e.preventDefault();
      void deleteNoteWithUndo(store, toasts, id, pin || t?.closest('[data-testid="notes-lane"]') ? "lane" : "card");
    };
    window.addEventListener("keydown", h);
    return () => window.removeEventListener("keydown", h);
  }, [store, toasts, canDelete]);
  const frameAt = (clientX: number) => {
    const r = lane.current!.getBoundingClientRect();
    return Math.max(0, Math.min(total - 1, Math.round(((clientX - r.left) / r.width) * total)));
  };
  const canWrite = support.write && !viewing;
  const down = (e: React.PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0 || (e.target as HTMLElement).closest(".rv-npin")) return;
    const start = frameAt(e.clientX);
    player.pause();
    player.seek(start);
    if (!canWrite) return;
    const mv = (ev: PointerEvent) => {
      const f = frameAt(ev.clientX);
      if (Math.abs(f - start) / fps <= DRAG_MIN_S) return;
      if (store.get().compose.kind !== "range") store.startNote("range", { frame: Math.min(start, f), endFrame: Math.max(start, f) });
      else store.setComposeRange(Math.min(start, f), Math.max(start, f));
    };
    const up = () => {
      removeEventListener("pointermove", mv);
      if (store.get().compose.kind === "range" && store.get().compose.endFrame !== null) focusComposer();
    };
    addEventListener("pointermove", mv);
    addEventListener("pointerup", up, { once: true });
  };
  return (
    <div className="rv-track rv-lane" ref={lane} tabIndex={-1} onPointerDown={down} data-testid="notes-lane">
      {notes.map((n) => (
        <Pin key={n.id} note={n} total={total} sel={n.id === selected} hl={n.id === peek} born={n.id === born} onPick={focus} onPeek={(id) => store.setPeek(id)} />
      ))}
      <DraftRange lane={lane} total={total} fps={fps} kind="range" />
    </div>
  );
});


/** the range being composed, with a draggable handle at each end (arrows move 1 frame, Shift+arrows 1 second) */
function DraftRange({ lane, total, fps, kind }: { lane: { current: HTMLElement | null }; total: number; fps: number; kind: "range" | "audio" }) {
  const { store } = useNotesStore();
  const compose = useNotes((s) => s.compose);
  if (compose.kind !== kind || compose.frame === null || compose.endFrame === null) return null;
  const { frame, endFrame } = compose;
  const pct = (f: number) => `${(f / total) * 100}%`;
  const set = (edge: "start" | "end", to: number) => {
    const c = store.get().compose;
    if (c.frame === null || c.endFrame === null) return;
    const r = moveEdge({ frame: c.frame, endFrame: c.endFrame }, edge, to, total);
    store.setComposeRange(r.frame, r.endFrame);
  };
  const down = (edge: "start" | "end") => (e: React.PointerEvent<HTMLElement>) => {
    if (e.button !== 0) return;
    e.stopPropagation();
    e.preventDefault();
    const el = e.currentTarget;
    el.setPointerCapture(e.pointerId);
    const mv = (ev: PointerEvent) => {
      const r = lane.current?.getBoundingClientRect();
      if (r) set(edge, edge === "end" ? Math.round(((ev.clientX - r.left) / Math.max(1, r.width)) * total) : frameFromX(ev.clientX, r.left, r.width, total));
    };
    const up = () => {
      el.removeEventListener("pointermove", mv);
      el.removeEventListener("pointerup", up);
      el.removeEventListener("pointercancel", up);
    };
    el.addEventListener("pointermove", mv);
    el.addEventListener("pointerup", up);
    el.addEventListener("pointercancel", up);
  };
  const key = (edge: "start" | "end") => (e: React.KeyboardEvent) => {
    const d = stepFor(e.key, e.shiftKey, fps);
    if (d === null) return;
    e.preventDefault();
    e.stopPropagation();
    set(edge, (edge === "start" ? frame : endFrame) + d);
  };
  const handle = (edge: "start" | "end") => (
    <i
      className={cn("rv-dh", edge)}
      role="slider"
      tabIndex={0}
      aria-label={edge === "start" ? "Awal rentang" : "Akhir rentang"}
      aria-valuemin={0}
      aria-valuemax={total}
      aria-valuenow={edge === "start" ? frame : endFrame}
      aria-valuetext={clock((edge === "start" ? frame : endFrame) / fps)}
      onPointerDown={down(edge)}
      onClick={(e) => e.stopPropagation()}
      onKeyDown={key(edge)}
      data-testid={`range-handle-${edge}`}
    />
  );
  return (
    <div className="rv-draft" style={{ left: pct(frame), width: pct(endFrame - frame) }} data-testid="range-draft">
      <span>
        {clock(frame / fps)}–{clock(endFrame / fps)}
      </span>
      {handle("start")}
      {handle("end")}
    </div>
  );
}

const Pin = memo(function Pin({ note: n, total, sel, hl, born, onPick, onPeek }: { note: NoteData; total: number; sel: boolean; hl: boolean; born: boolean; onPick: (n: NoteData) => void; onPeek: (id: string | null) => void }) {
  const kind = kindOf(n);
  const v = kindVars(kind);
  const isRange = n.time.end_frame !== undefined;
  const done = n.status !== "open";
  const when = isRange ? `${clock(n.time.time_s)}–${clock(n.time.end_time_s ?? n.time.time_s)}` : clock(n.time.time_s);
  const icon = kind === "transition" ? "◆" : kind === "audio" ? "♪" : "";
  return (
    <button
      type="button"
      className={cn("rv-npin", !isRange && "point", done && "done", sel && "sel", hl && "hl", born && "born")}
      style={{
        left: `${(n.time.frame / total) * 100}%`,
        ...(isRange ? { width: `${((n.time.end_frame! - n.time.frame) / total) * 100}%` } : {}),
        background: done ? "color-mix(in srgb, var(--status-success) 32%, var(--surface-card))" : v.fill,
        color: done ? "var(--text-primary)" : v.ink,
      }}
      aria-label={`Catatan ${when}: ${n.text}`}
      aria-pressed={sel}
      title={`${when} · ${n.text}`}
      onPointerDown={(e) => e.stopPropagation()}
      onClick={() => onPick(n)}
      onPointerEnter={() => onPeek(n.id)}
      onPointerLeave={() => onPeek(null)}
      data-testid={`note-marker-${n.id}`}
      data-status={n.status}
    >
      {isRange ? `${icon} ${n.author.kind === "agent" ? "Agen" : "Kamu"}`.trim() : icon}
    </button>
  );
});

/** the scenes as clips; a diamond at every cut starts a note on that transition */
const Clips = memo(function Clips({ total, fps }: { total: number; fps: number }) {
  const { player } = useStudioContext();
  const { store, support } = useNotesStore();
  const snap = useStudio((s) => s.project?.snapshot ?? null)!;
  const marks = useStudio((s) => s.delta?.marks);
  const viewing = useStudio((s) => !!s.viewing);
  const notes = useNotes((s) => s.notes);
  const scenes = snap.scenes as Scene[];
  const active = useActiveSceneIndex(scenes);
  const changed = useCompareChanged();
  const el = useRef<HTMLDivElement>(null);
  const hasTransitionNote = useMemo(() => new Set(notes.filter((n) => kindOf(n) === "transition").map((n) => n.time.frame)), [notes]);
  const seekAt = (clientX: number) => {
    const r = el.current!.getBoundingClientRect();
    player.seek(Math.max(0, Math.min(total - 1, Math.round(((clientX - r.left) / r.width) * total))));
  };
  const diamond = (s: Scene) => {
    player.pause();
    if (!support.write || viewing) return player.seek(s.start_frame);
    store.startNote("transition", { frame: s.start_frame });
    store.setComposeTool(null);
    player.seek(Math.max(0, s.start_frame - 12));
    focusComposer();
  };
  return (
    <div className="rv-track">
      <div ref={el} className="rv-clips" onPointerDown={(e) => !(e.target as HTMLElement).closest(".rv-tdiam") && seekAt(e.clientX)} data-testid="clips">
        {scenes.map((s, i) => (
          <div
            key={s.id}
            className={cn("rv-clip", i === active && "on", changed.has(s.id) && "xc", marks?.[s.id] === "changed" && "changed", marks?.[s.id] === "new" && "fresh")}
            style={{ flex: s.frames }}
            title={`${sceneName(s)} · ${(s.frames / fps).toFixed(1)} s`}
            data-testid={`clip-scene:${s.id}`}
          >
            {sceneName(s)}
            <AgentClipGlow sceneId={s.id} />
          </div>
        ))}
        {scenes.slice(1).map((s, i) => (
          <Tip key={s.id} label={`Transisi ${sceneName(scenes[i]!)} → ${sceneName(s)}`}>
            <button
              type="button"
              className={cn("rv-tdiam", hasTransitionNote.has(s.start_frame) && "has")}
              style={{ left: `${(s.start_frame / total) * 100}%` }}
              aria-label={`Catatan transisi ${sceneName(scenes[i]!)} ke ${sceneName(s)}`}
              onClick={() => diamond(s)}
              data-testid={`transition-${s.id}`}
            />
          </Tip>
        ))}
      </div>
    </div>
  );
});


/** pointer handling for an audio lane: a click starts a 4 s audio note, a drag makes one from drag start to end */
function useAudioPointer(total: number, fps: number) {
  const { player } = useStudioContext();
  const { store, support } = useNotesStore();
  const viewing = useStudio((s) => !!s.viewing);
  return (e: React.PointerEvent<HTMLElement>) => {
    if (e.button !== 0 || (e.target as HTMLElement).closest(".rv-dh")) return;
    e.stopPropagation();
    const el = e.currentTarget;
    const r = el.getBoundingClientRect();
    const start = frameFromX(e.clientX, r.left, r.width, total);
    const x0 = e.clientX;
    player.pause();
    player.seek(start);
    if (!support.write || viewing) return;
    let dragged = false;
    const mv = (ev: PointerEvent) => {
      if (!dragged && Math.abs(ev.clientX - x0) < 4) return;
      dragged = true;
      const end = Math.round(((ev.clientX - r.left) / Math.max(1, r.width)) * total);
      const c = clampRange(start, end, total);
      if (store.get().compose.kind !== "audio") store.startNote("audio", { frame: c.frame, endFrame: c.endFrame });
      else store.setComposeRange(c.frame, c.endFrame);
    };
    const up = () => {
      removeEventListener("pointermove", mv);
      removeEventListener("pointerup", up);
      removeEventListener("pointercancel", up);
      if (dragged) return focusComposer();
      store.startNote("audio", { frame: start, endFrame: Math.min(total, start + Math.round(AUDIO_NOTE_S * fps)) });
      focusComposer();
    };
    addEventListener("pointermove", mv);
    addEventListener("pointerup", up);
    addEventListener("pointercancel", up);
  };
}

/**
 * The audio the project mixes, each sound as long as its file. A click on a sound selects that sound and moves the
 * playhead to its start; a click on the empty lane seeks there and clears the selection. Neither touches the note
 * range: that belongs to the Catatan lane (and the ruler).
 */
const AudioLane = memo(function AudioLane({ total, fps }: { total: number; fps: number }) {
  const { player } = useStudioContext();
  const snap = useStudio((s) => s.project?.snapshot ?? null)!;
  const secs = useAudioSeconds(snap);
  const clips = useMemo(() => audioClips(deriveTimeline(snap, secs)), [snap, secs]);
  const [picked, setPicked] = useState<string | null>(null);
  const down = (e: React.PointerEvent<HTMLElement>) => {
    if (e.button !== 0) return;
    e.stopPropagation();
    const r = e.currentTarget.getBoundingClientRect();
    setPicked(null);
    player.pause();
    player.seek(frameFromX(e.clientX, r.left, r.width, total));
  };
  const pick = (c: AudioClip) => {
    setPicked(c.id);
    player.pause();
    player.seek(c.start);
  };
  return (
    <div className="rv-track rv-audio" onPointerDown={down} data-testid="audio-lane" aria-label="Jalur audio: klik suara untuk memilihnya">
      {clips.map((c) => {
        const on = picked === c.id;
        return (
          <button
            type="button"
            key={c.id}
            className={cn("rv-aclip", on && "sel")}
            style={{ left: `${(c.start / total) * 100}%`, width: `${((c.end - c.start) / total) * 100}%` }}
            title={`${c.label} · ${clock(c.start / fps)}–${clock(c.end / fps)}`}
            aria-label={`Suara ${c.label}, ${clock(c.start / fps)} sampai ${clock(c.end / fps)}`}
            aria-pressed={on}
            onPointerDown={(e) => e.stopPropagation()}
            onClick={() => pick(c)}
            data-testid={`audio-clip-${c.id}`}
          >
            {c.label}
          </button>
        );
      })}
    </div>
  );
});

/** the review lanes laid into the media timeline (it keeps its editing, zoom and scrubbing): notes, transitions, audio notes */
function useTotals() {
  const c = useStudio((s) => s.project?.snapshot?.composition ?? null);
  const total = Math.max(1, c?.total_frames ?? 1);
  return { total, fps: (c?.rate.num ?? 30) / (c?.rate.den ?? 1) };
}
const NotesLaneNode = memo(function NotesLaneNode() {
  const { total, fps } = useTotals();
  return <NotesLane total={total} fps={fps} />;
});
const TransitionsLane = memo(function TransitionsLane() {
  const { player } = useStudioContext();
  const { store, support } = useNotesStore();
  const { total } = useTotals();
  const scenes = useStudio((s) => (s.project?.snapshot?.scenes ?? []) as Scene[]);
  const viewing = useStudio((s) => !!s.viewing);
  const notes = useNotes((s) => s.notes);
  const has = useMemo(() => new Set(notes.filter((n) => kindOf(n) === "transition").map((n) => n.time.frame)), [notes]);
  const pick = (s: Scene) => {
    player.pause();
    if (!support.write || viewing) return player.seek(s.start_frame);
    store.startNote("transition", { frame: s.start_frame });
    store.setComposeTool(null);
    player.seek(Math.max(0, s.start_frame - 12));
    focusComposer();
  };
  return (
    <div className="rv-track" style={{ position: "absolute", inset: 0, pointerEvents: "none" }}>
      {scenes.slice(1).map((s, i) => (
        <Tip key={s.id} label={`Transisi ${sceneName(scenes[i]!)} → ${sceneName(s)}`}>
          <button type="button" className={cn("rv-tdiam", has.has(s.start_frame) && "has")} style={{ left: `${(s.start_frame / total) * 100}%`, pointerEvents: "auto" }} aria-label={`Catatan transisi ${sceneName(scenes[i]!)} ke ${sceneName(s)}`} onClick={(e) => (e.stopPropagation(), pick(s))} onPointerDown={(e) => e.stopPropagation()} data-testid={`transition-${s.id}`} />
        </Tip>
      ))}
    </div>
  );
});
const AudioNoteLane = memo(function AudioNoteLane() {
  const { total, fps } = useTotals();
  const lane = useRef<HTMLDivElement>(null);
  const down = useAudioPointer(total, fps);
  return (
    <div ref={lane} className="rv-track" style={{ height: "100%", cursor: "copy", position: "relative" }} onPointerDown={down} data-testid="audio-note-lane" aria-label="Klik atau seret untuk catatan suara">
      <DraftRange lane={lane} total={total} fps={fps} kind="audio" />
    </div>
  );
});
/** Catatan above, Visual (the scene track, with the transition diamonds on its clip edges), Audio below */
export const REVIEW_LANES = [
  { id: "notes", label: "Catatan", height: 30, node: <NotesLaneNode /> },
  { id: "sound", label: "Audio", height: 37, after: true, node: <AudioNoteLane /> },
];
export const REVIEW_OVERLAYS = { html: <TransitionsLane /> };
