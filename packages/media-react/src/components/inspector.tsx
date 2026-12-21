// Media inspector: the Master Direct "Props" panel (header with type icon + name + source file, labelled fields,
// 4 px sliders, X/Y card inputs) applied to a media clip. Every control commits one Core edit (`MediaEdit`);
// the panel never keeps its own copy of project state.
import { type Clip, type MediaEdit, type MediaInfo, formatDuration, formatRate, Q } from "@mosio/media";
import type { ReactNode } from "react";
import { cn } from "../lib/cn.ts";
import { FactTable, FieldLabel, NumberInput, Section, Segmented, SliderField } from "../ui/fields.tsx";
import { SelectMenu } from "../ui/menu.tsx";
import { AlertIcon, ChevronDownIcon, FilmIcon, ImageIcon, MusicIcon } from "./icons.tsx";

export interface MediaInspectorProps {
  clip: Clip;
  trackKind: "video" | "audio";
  info: MediaInfo | null;
  fps: number;
  canvas: { width: number; height: number };
  busy?: boolean;
  onEdit: (e: MediaEdit) => void;
  footer?: ReactNode;
}

const SPEEDS = [
  { value: "0", label: "Freeze" },
  { value: "1/4", label: "0.25×" },
  { value: "1/2", label: "0.5×" },
  { value: "1", label: "1×" },
  { value: "3/2", label: "1.5×" },
  { value: "2", label: "2×" },
  { value: "4", label: "4×" },
];

export function MediaInspector({ clip, trackKind, info, fps, canvas, busy, onEdit, footer }: MediaInspectorProps) {
  const t = clip.transform ?? { x: 0, y: 0, scale: 1, rotation: 0 };
  const crop = clip.crop ?? { left: 0, top: 0, right: 0, bottom: 0 };
  const speed = Q.of(clip.speed, new Q(1n));
  const speedKey = `${speed.n}${speed.d === 1n ? "" : `/${speed.d}`}`;
  const v = info?.video;
  const a = info?.audio;
  const Icon = trackKind === "audio" ? MusicIcon : info?.kind === "image" ? ImageIcon : FilmIcon;
  const setT = (patch: Partial<typeof t>) => onEdit({ op: "transform", clip: clip.id, transform: { ...t, ...patch } });
  const setCrop = (patch: Partial<typeof crop>) => onEdit({ op: "crop", clip: clip.id, crop: { ...crop, ...patch } });
  return (
    <div className={cn("flex min-h-0 flex-col overflow-y-auto font-sans", busy && "pointer-events-none opacity-70")} data-testid="media-inspector">
      <div className="flex items-start gap-3 px-4 pt-4 pb-3">
        <div className="flex size-7 shrink-0 items-center justify-center rounded-md border border-border-default text-text-primary">
          <Icon />
        </div>
        <div className="min-w-0 flex-1">
          <div className="truncate text-[13px] font-medium text-text-primary">{clip.id}</div>
          <div className="truncate text-xs text-text-secondary">
            {trackKind === "audio" ? "Audio" : info?.kind === "image" ? "Still" : "Video"} · {clip.src.split("/").pop()}
          </div>
        </div>
      </div>
      {info?.warnings.map((w) => (
        <div key={w.code} className="mx-4 mb-2 flex items-start gap-2 rounded-lg border border-accent-amber-edge bg-accent-amber-glow px-2.5 py-2 text-xs text-text-primary" data-testid={`warning-${w.code}`}>
          <AlertIcon className="mt-px shrink-0 text-accent-amber" />
          <span>{w.message}</span>
        </div>
      ))}
      {trackKind === "video" && (
        <>
          <Section title="Transform">
            <div className="flex flex-col gap-1.5">
              <FieldLabel>Position</FieldLabel>
              <div className="grid grid-cols-2 gap-2">
                <NumberInput axis="X" value={t.x} onCommit={(x) => setT({ x })} testId="input-x" />
                <NumberInput axis="Y" value={t.y} onCommit={(y) => setT({ y })} testId="input-y" />
              </div>
            </div>
            <SliderField label="Scale" value={Math.round(t.scale * 100)} min={10} max={300} format={(s) => `${s}%`} onCommit={(s) => setT({ scale: s / 100 })} />
            <div className="flex flex-col gap-1.5">
              <FieldLabel>Rotation</FieldLabel>
              <NumberInput axis="↻" value={t.rotation} suffix="°" onCommit={(rotation) => setT({ rotation })} testId="input-rotation" />
            </div>
          </Section>
          <Section title="Crop & fit">
            <Segmented
              testId="fit"
              value={clip.fit ?? "contain"}
              options={[{ value: "contain", label: "Contain" }, { value: "cover", label: "Cover" }, { value: "fill", label: "Fill" }, { value: "none", label: "1:1" }]}
              onChange={(fit) => onEdit({ op: "fit", clip: clip.id, fit })}
            />
            <div className="grid grid-cols-2 gap-2">
              <NumberInput axis="L" value={crop.left} suffix="px" onCommit={(left) => setCrop({ left })} testId="crop-left" />
              <NumberInput axis="R" value={crop.right} suffix="px" onCommit={(right) => setCrop({ right })} testId="crop-right" />
              <NumberInput axis="T" value={crop.top} suffix="px" onCommit={(top) => setCrop({ top })} testId="crop-top" />
              <NumberInput axis="B" value={crop.bottom} suffix="px" onCommit={(bottom) => setCrop({ bottom })} testId="crop-bottom" />
            </div>
            <span className="text-[11px] text-text-secondary">
              Source pixels removed per edge · canvas {canvas.width}×{canvas.height}
            </span>
          </Section>
          <Section title="Look">
            <SliderField label="Opacity" value={Math.round((clip.opacity ?? 1) * 100)} min={0} max={100} format={(o) => `${o}%`} onCommit={(o) => onEdit({ op: "opacity", clip: clip.id, opacity: o / 100 })} />
          </Section>
        </>
      )}
      <Section title="Timing">
        <div className="flex items-center gap-2">
          <span className="flex-1 text-xs text-text-secondary">Playback speed</span>
          <SelectMenu
            value={speedKey}
            items={SPEEDS}
            onSelect={(s) => onEdit({ op: "speed", clip: clip.id, speed: s })}
            trigger={
              <button type="button" data-testid="speed-select" className="flex h-7 items-center gap-1.5 rounded-lg border border-border-default px-2.5 text-xs text-text-primary">
                {SPEEDS.find((s) => s.value === speedKey)?.label ?? `${speed.toNumber()}×`}
                <ChevronDownIcon size={11} className="text-text-secondary" />
              </button>
            }
          />
        </div>
        <div className="grid grid-cols-2 gap-2">
          <NumberInput axis="In" value={clip.fade_in ?? 0} suffix="f" onCommit={(n) => onEdit({ op: "fade", clip: clip.id, fade_in: Math.max(0, Math.round(n)) })} testId="fade-in" />
          <NumberInput axis="Out" value={clip.fade_out ?? 0} suffix="f" onCommit={(n) => onEdit({ op: "fade", clip: clip.id, fade_out: Math.max(0, Math.round(n)) })} testId="fade-out" />
        </div>
        <span className="text-[11px] text-text-secondary">
          {clip.frames} f on the timeline ({(clip.frames / fps).toFixed(2)} s) · source from {Q.of(clip.source_in, new Q(0n)).toNumber().toFixed(3)} s
        </span>
      </Section>
      {(trackKind === "audio" || a) && (
        <Section title="Audio">
          <SliderField label="Gain" value={clip.gain_db ?? 0} min={-30} max={12} step={0.5} format={(g) => `${g > 0 ? "+" : ""}${g.toFixed(1)} dB`} onCommit={(db) => onEdit({ op: "gain", clip: clip.id, db })} />
          <Segmented
            testId="clip-mute"
            value={clip.mute ? "muted" : "on"}
            options={[{ value: "on", label: "Audible" }, { value: "muted", label: "Muted" }]}
            onChange={(m) => onEdit({ op: m === "muted" ? "mute" : "unmute", clip: clip.id })}
          />
        </Section>
      )}
      <Section title="Media">
        {info ? (
          <FactTable
            rows={[
              ...(v
                ? ([
                    ["Resolution", `${v.width}×${v.height}${v.rotation ? ` (rot ${v.rotation}°)` : ""}`],
                    ["Codec", `${v.codec}${v.profile ? ` · ${v.profile}` : ""} · ${v.pix_fmt}`],
                    ["Frame rate", v.vfr ? `VFR (${(1e6 / v.frame_duration_max_us).toFixed(1)}–${(1e6 / v.frame_duration_min_us).toFixed(1)})` : `${formatRate(v.avg_frame_rate)} fps`],
                    ["Frames", `${v.frames} · GOP ≤ ${v.max_gop_frames}`],
                    ["Colour", `${v.color.matrix}/${v.color.range}${v.color.assumed ? " (assumed)" : ""}`],
                    ["Alpha", v.alpha ? "yes" : "no"],
                  ] as [string, ReactNode][])
                : []),
              ...(a ? ([["Audio", `${a.codec} · ${a.sample_rate / 1000} kHz · ${a.channel_layout || `${a.channels} ch`}`]] as [string, ReactNode][]) : []),
              ["Duration", formatDuration(info.duration_us)],
              ["File", `${(info.size_bytes / 1e6).toFixed(1)} MB · ${info.container.split(",")[0]}`],
            ]}
          />
        ) : (
          <span className="text-xs text-text-secondary">Probing…</span>
        )}
      </Section>
      {footer}
    </div>
  );
}
