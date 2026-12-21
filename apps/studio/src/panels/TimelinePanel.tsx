/**
 * Timeline (Wonder "Timeline"). With a runtime that serves the native media methods (`media.*`: the local Core) the
 * panel hosts the media timeline slot (@mosio/media-react over the SDK). Otherwise (the mock runtime, or an older
 * runtime) it draws the read-only layout the Core already defines (`deriveTimeline` of the runtime snapshot: scenes,
 * transitions, audio), with a playhead and click-to-seek, and says why. Nothing here is invented.
 */
import { useEffect, useMemo, useRef } from "react";
import { deriveTimeline, formatShort } from "@mosio/protocol";
import { Tag, Toolbar, ToolbarSpacer, cn } from "@mosio/ui";
import { LayoutLayout, MediaCode, MediaMusic, StatusClock } from "@mosio/ui/icons";
import { useStudio, useStudioContext } from "../state/react.ts";
import { SLOT_OWNERS } from "../slots/types.ts";
import { NoteMarkers } from "../notes/NoteMarkers.tsx";
import { CLASSIC_LAYOUT } from "../state/features.ts";
import { useAudioSeconds } from "./audio-lengths.ts";
import { REVIEW_LANES, REVIEW_OVERLAYS, ReviewTimeline, useCompareChanged } from "./ReviewTimeline.tsx";

const LABEL_W = 168;

export function TimelinePanel() {
  // the simple Studio keeps the media timeline (editing, zoom, scrubbing) and lays the review lanes into it; without
  // native media (the mock runtime) it reviews on its own lanes
  const hasMedia = useStudio((s) => s.connection.capabilities?.features["media.probe"]?.supported === true);
  if (!CLASSIC_LAYOUT && !hasMedia) return <ReviewTimeline />;
  return <MediaOrDerived />;
}

function MediaOrDerived() {
  const { slots, controller, player, media } = useStudioContext();
  const snap = useStudio((s) => s.project?.snapshot ?? null);
  const kind = useStudio((s) => s.connection.kind);
  const hasMedia = useStudio((s) => s.connection.capabilities?.features["media.probe"]?.supported === true);
  const Slot = hasMedia ? slots.timeline : undefined;
  return (
    <div className={cn("flex h-full flex-col border-t border-border-default bg-surface-raised font-sans", !CLASSIC_LAYOUT && "rv-tlpanel")} data-testid="panel-timeline">
      {CLASSIC_LAYOUT && <NoteMarkers />}
      <ClipMarks />
      <ChangeLegend />
      {(CLASSIC_LAYOUT || !Slot) && <Toolbar height="toolbar">
        {/* the mode switch (Direct / Review / Storyboard) lives in the top bar only: one place to change what you see */}
        <span className="px-1 text-[13px] font-medium text-text-primary">Timeline</span>
        <ToolbarSpacer />
        {!Slot && snap && (
          <span className="flex items-center gap-2 text-xs text-text-secondary">
            <Tag tone="warning" testId="slot-placeholder-timeline">
              {kind === "mock" ? "Mock runtime" : "Read-only layout"}
            </Tag>
            {kind === "mock" ? "native media is not simulated" : `${SLOT_OWNERS.timeline.pkg} needs media.*`} · showing the Core layout (read-only)
          </span>
        )}
      </Toolbar>}
      {Slot && snap && controller.runtime && controller.sdk ? (
        <Slot
          player={player}
          runtime={controller.runtime}
          sdk={controller.sdk}
          projectId={snap.project_id}
          snapshot={snap}
          media={media}
          seek={(f) => player.seek(f)}
          onEdited={() => void controller.refresh()}
          extraLanes={CLASSIC_LAYOUT ? undefined : REVIEW_LANES}
          trackOverlays={CLASSIC_LAYOUT ? undefined : REVIEW_OVERLAYS}
        />
      ) : snap ? (
        <DerivedTimeline />
      ) : (
        <div className="p-4 text-xs text-text-secondary">No project loaded.</div>
      )}
    </div>
  );
}

function DerivedTimeline() {
  const { player } = useStudioContext();
  const snap = useStudio((s) => s.project?.snapshot ?? null)!;
  const secs = useAudioSeconds(snap);
  const tl = useMemo(() => deriveTimeline(snap, secs), [snap, secs]);
  const total = Math.max(1, tl.total_frames);
  const head = useRef<HTMLDivElement>(null);
  const area = useRef<HTMLDivElement>(null);
  const time = useRef<HTMLSpanElement>(null);
  useEffect(() => {
    const draw = (f: number) => {
      if (head.current) head.current.style.left = `${(f / total) * 100}%`;
      if (time.current) time.current.textContent = formatShort(f, tl.rate);
    };
    draw(player.frame.get());
    return player.frame.subscribe(draw);
  }, [player, total, tl.rate]);
  const seekAt = (clientX: number) => {
    const r = area.current?.getBoundingClientRect();
    if (!r) return;
    player.seek(Math.max(0, Math.min(total - 1, Math.round(((clientX - r.left) / r.width) * total))));
  };
  const secondsStep = Math.max(1, Math.ceil(total / (tl.rate.num / tl.rate.den) / 12));
  const ticks: number[] = [];
  for (let s = 0; s * (tl.rate.num / tl.rate.den) < total; s += secondsStep) ticks.push(Math.round((s * tl.rate.num) / tl.rate.den));
  const icon = (kind: string) => (kind === "audio" ? <MediaMusic size={13} /> : kind === "transition" ? <LayoutLayout size={13} /> : <MediaCode size={13} />);
  return (
    <div className="flex min-h-0 flex-1 flex-col overflow-y-auto" data-testid="derived-timeline">
      <div className="flex h-7 shrink-0 border-b border-border-default">
        <div style={{ width: LABEL_W }} className="flex shrink-0 items-center gap-1.5 border-r border-border-default px-3 text-xs text-text-primary tabular-nums">
          <StatusClock size={12} className="text-text-secondary" />
          <span ref={time} data-testid="timeline-time" />
        </div>
        <div className="relative flex-1 cursor-pointer" onPointerDown={(e) => seekAt(e.clientX)} data-testid="derived-ruler">
          {ticks.map((t) => (
            <span key={t} className="absolute top-1 -translate-x-px border-l border-border-default pl-1 text-[11px] text-text-secondary tabular-nums" style={{ left: `${(t / total) * 100}%` }}>
              {formatShort(t, tl.rate)}
            </span>
          ))}
        </div>
      </div>
      <div className="relative flex flex-col">
        {tl.tracks.map((track) => (
          <div key={track.id} className="flex h-[42px] border-b border-border-default">
            <div style={{ width: LABEL_W }} className="flex shrink-0 items-center gap-2 border-r border-border-default px-3 text-[13px] text-text-primary">
              <span className="text-text-secondary">{icon(track.kind)}</span>
              <span className="truncate">{track.label}</span>
            </div>
            <div className="relative flex-1" ref={track === tl.tracks[0] ? area : undefined} onPointerDown={(e) => seekAt(e.clientX)}>
              {track.clips.map((c) => (
                <div
                  key={c.id}
                  data-testid={`clip-${c.id}`}
                  title={`${c.label} · ${formatShort(c.range.start, tl.rate)}–${formatShort(c.range.end, tl.rate)}`}
                  className={cn(
                    "absolute inset-y-1.5 flex items-center gap-1.5 overflow-hidden rounded-md border px-2 text-[13px] text-text-primary",
                    track.kind === "transition" ? "border-accent-blue-edge bg-accent-blue-glow" : track.kind === "audio" ? "border-border-default bg-surface-card" : "border-border-strong bg-surface-card",
                  )}
                  style={{ left: `${(c.range.start / total) * 100}%`, width: `${((c.range.end - c.range.start) / total) * 100}%` }}
                >
                  {track.kind === "scene" && <span className="rounded-sm border border-border-default px-1 text-[10px] text-text-secondary">HTML</span>}
                  <span className="truncate">{c.label}</span>
                </div>
              ))}
            </div>
          </div>
        ))}
        <div className="pointer-events-none absolute inset-y-0" style={{ left: LABEL_W, right: 0 }}>
          <div ref={head} className="absolute inset-y-0 w-px bg-text-primary" data-testid="timeline-playhead" />
        </div>
      </div>
    </div>
  );
}

/**
 * Colours the scene clips of the media timeline by what the shown version changed: amber changed, green new, the
 * usual colour for the rest. The timeline owns its clips, so this only adds a style for the clips' own test ids.
 */
function ClipMarks() {
  const delta = useStudio((s) => s.delta?.marks);
  const compared = useCompareChanged();
  // Compare also colours the clips the two versions differ in
  const marks = delta || compared.size ? { ...delta, ...Object.fromEntries([...compared].map((id) => [id, "changed" as const])) } : null;
  if (!marks) return null;
  const rules = Object.entries(marks)
    .filter(([id]) => /^[\w.-]+$/.test(id))
    .map(([id, m]) => {
      const c = m === "new" ? "var(--color-status-success)" : "var(--color-accent-amber)";
      return `[data-testid="clip-scene:${id}"]{--clip-edge:${c} !important;--clip-fill:color-mix(in srgb,${c} 18%,transparent) !important}`;
    })
    .join("");
  return <style data-testid="clip-marks">{rules}</style>;
}

/** the timeline header's key to those colours (shown only when the shown version has changes to mark) */
export function ChangeLegend() {
  const marks = useStudio((s) => s.delta?.marks);
  if (!marks || Object.keys(marks).length === 0) return null;
  const item = (cls: string, text: string) => (
    <span className="inline-flex items-center gap-1.5">
      <i className={`block size-2 rounded-[3px] ${cls}`} />
      {text}
    </span>
  );
  return (
    <div className="flex shrink-0 items-center gap-3 border-b border-border-default bg-surface-raised px-3 py-1 text-xs text-text-secondary" data-testid="change-legend">
      {item("bg-border-strong", "Sama")}
      {item("bg-accent-amber", "Berubah")}
      {item("bg-status-success", "Baru")}
      {item("bg-accent-blue rounded-full", "Catatan")}
    </div>
  );
}
