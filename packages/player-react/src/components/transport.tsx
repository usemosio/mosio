/** Transport bar (design: "Transport Bar" h-[60px]): timecode, frame controls, speed/volume/fullscreen. */
import { useEffect, useRef, useState, type PointerEvent as RPointerEvent } from "react";
import { formatShort, formatTimecode, parseTimecode, secondsToFrame } from "@mosio/protocol";
import { useMosioPlayer } from "../context.tsx";
import { useCurrentFrame, usePlaybackState, useRenderCount } from "../hooks.ts";
import { Button, SelectMenu, Tip, cn } from "@mosio/ui";
import { HugeArrowDown, HugePause, HugePlay, HugePrevious, HugeRepeat, LayoutMaximize2, MediaVolume2, MediaVolumeX } from "@mosio/ui/icons";

export function TransportBar({ className, showRange = true }: { className?: string; showRange?: boolean }) {
  useRenderCount("TransportBar");
  return (
    <div className={cn("flex h-[60px] shrink-0 items-center gap-4 border-t border-border-default bg-surface-raised px-4", className)}>
      <TimecodeReadout />
      <div className="flex-1" />
      <TransportControls />
      <div className="flex-1" />
      <TransportOptions showRange={showRange} />
    </div>
  );
}

/** typed position → frame: `HH:MM:SS:FF`, `MM:SS:FF`, `SS:FF`, a bare frame number, or seconds (`1.5s`) */
function parsePosition(text: string, rate: Parameters<typeof parseTimecode>[1]): number | null {
  const t = text.trim();
  try {
    if (/^\d+(\.\d+)?s$/.test(t)) return secondsToFrame(Number(t.slice(0, -1)), rate);
    return parseTimecode(t.replace(/f$/, ""), rate);
  } catch {
    return null;
  }
}

/** The ONLY transport part that re-renders per frame. Click the timecode to type a position (Enter seeks, Escape cancels). */
export function TimecodeReadout() {
  useRenderCount("TimecodeReadout");
  const p = useMosioPlayer();
  const frame = useCurrentFrame();
  const { totalFrames, rate, status } = usePlaybackState();
  const [draft, setDraft] = useState<string | null>(null);
  const [bad, setBad] = useState(false);
  const commit = () => {
    if (draft === null) return;
    const f = parsePosition(draft, rate);
    if (f === null) return setBad(true);
    p.seek(Math.max(0, Math.min(totalFrames - 1, f)));
    setDraft(null);
  };
  return (
    <div className="flex w-fit items-baseline gap-1.5" aria-live="off">
      {draft === null ? (
        <button
          type="button"
          data-testid="timecode"
          title="Go to a time: type HH:MM:SS:FF, SS:FF, a frame number or 1.5s"
          disabled={status !== "ready"}
          onClick={() => (setBad(false), setDraft(formatTimecode(frame, rate)))}
          className="rounded-sm font-sans text-xl font-medium tracking-[0.4px] text-text-primary tabular-nums outline-none hover:bg-surface-hover focus-visible:ring-2 focus-visible:ring-accent-blue-edge"
        >
          {formatTimecode(frame, rate)}
        </button>
      ) : (
        <input
          autoFocus
          aria-label="Go to time"
          aria-invalid={bad || undefined}
          data-testid="timecode-input"
          value={draft}
          spellCheck={false}
          onFocus={(e) => e.currentTarget.select()}
          onChange={(e) => (setBad(false), setDraft(e.target.value))}
          onKeyDown={(e) => {
            if (e.nativeEvent.isComposing) return;
            if (e.key === "Enter") commit();
            if (e.key === "Escape") setDraft(null);
          }}
          onBlur={() => setDraft(null)}
          className={cn("w-[8.5ch] rounded-sm bg-surface-card px-0.5 font-sans text-xl font-medium tracking-[0.4px] text-text-primary tabular-nums outline-none ring-2", bad ? "ring-status-error" : "ring-accent-blue-edge")}
        />
      )}
      <span className="whitespace-nowrap font-sans text-xs text-text-secondary">/ {formatShort(totalFrames, rate)}</span>
    </div>
  );
}

/** press: one step now, then after 400 ms one every 60 ms while held (stepper behaviour) */
function useHoldRepeat(step: () => void) {
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const stop = () => {
    if (timer.current) clearTimeout(timer.current);
    timer.current = null;
  };
  useEffect(() => stop, []);
  const onPointerDown = (e: RPointerEvent) => {
    if (e.button !== 0) return;
    step();
    const again = () => {
      step();
      timer.current = setTimeout(again, 60);
    };
    timer.current = setTimeout(again, 400);
    window.addEventListener("pointerup", stop, { once: true });
    window.addEventListener("pointercancel", stop, { once: true });
  };
  // the pointer already stepped; a click with detail 0 comes from the keyboard and still steps once
  return { onPointerDown, onClick: (e: { detail: number }) => e.detail === 0 && step() };
}

export function TransportControls() {
  useRenderCount("TransportControls");
  const p = useMosioPlayer();
  const { playing, loop, status, range } = usePlaybackState();
  const disabled = status !== "ready";
  const back = useHoldRepeat(() => p.step(-1));
  const fwd = useHoldRepeat(() => p.step(1));
  return (
    <div className="flex items-center gap-1">
      <Tip label="Jump to start" shortcut="Home">
        <Button variant="ghost" size="icon" aria-label="Jump to start" disabled={disabled} onClick={() => p.seek(range?.start ?? 0)}>
          <HugePrevious size={17} />
        </Button>
      </Tip>
      <Tip label="Previous frame" shortcut="← · Shift ← 10">
        <Button variant="ghost" size="icon" aria-label="Previous frame" disabled={disabled} {...back}>
          <HugeArrowDown size={18} className="rotate-90" />
        </Button>
      </Tip>
      <Tip label={playing ? "Pause" : "Play"} shortcut="Space · J K L">
      <Button variant="play" size="play" aria-label={playing ? "Pause" : "Play"} data-testid="play" disabled={disabled} onClick={() => void p.toggle()}>
        {playing ? <HugePause size={18} /> : <HugePlay size={18} className="ml-0.5" />}
      </Button>
      </Tip>
      <Tip label="Next frame" shortcut="→ · Shift → 10">
        <Button variant="ghost" size="icon" aria-label="Next frame" disabled={disabled} {...fwd}>
          <HugeArrowDown size={18} className="-rotate-90" />
        </Button>
      </Tip>
      <Tip label="Loop" shortcut="Shift L">
        <Button variant={loop ? "active" : "ghost"} size="icon" aria-label="Loop" aria-pressed={loop} onClick={() => p.setLoop(!loop)}>
          <HugeRepeat size={17} />
        </Button>
      </Tip>
    </div>
  );
}

const SPEEDS = [0.25, 0.5, 1, 1.5, 2];

export function TransportOptions({ showRange = true }: { showRange?: boolean }) {
  useRenderCount("TransportOptions");
  const p = useMosioPlayer();
  const { speed, muted, range, rate } = usePlaybackState();
  return (
    <div className="flex w-fit items-center justify-end gap-1">
      {showRange && range && (
        <span className="mr-2 font-sans text-xs text-text-secondary">
          {formatShort(range.start, rate)} → {formatShort(range.end, rate)}
        </span>
      )}
      <SelectMenu
        value={speed}
        items={SPEEDS.map((s) => ({ value: s, label: `${s}×` }))}
        onSelect={(s) => p.setSpeed(s)}
        trigger={
          <Button variant="ghost" size="md" className="text-text-primary" aria-label="Playback speed">
            {speed}×
          </Button>
        }
      />
      <Button variant="ghost" size="icon-sm" aria-label={muted ? "Unmute" : "Mute"} onClick={() => p.setMuted(!muted)}>
        {muted ? <MediaVolumeX size={15} /> : <MediaVolume2 size={15} />}
      </Button>
      <Button variant="ghost" size="icon-sm" aria-label="Fullscreen" onClick={() => void p.requestFullscreen().catch(() => {})}>
        <LayoutMaximize2 size={14} />
      </Button>
    </div>
  );
}
