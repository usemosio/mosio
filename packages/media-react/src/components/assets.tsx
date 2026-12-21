// Asset library on the Wonder "Studio Asset Library" artboard: section header with count and add, filter field,
// 28 px thumbs, name + 11 px detail, selected row with a 2 px blue inset edge; detail card with preview, facts
// table and actions. Media additions: duration/resolution/codec detail, import progress, unsupported state,
// proxy availability.
import { type AssetEntry, type MediaInfo, formatDuration, formatRate } from "@mosio/media";
import { type ReactNode, useMemo, useState } from "react";
import { cn } from "../lib/cn.ts";
import { Button } from "../ui/button.tsx";
import { FactTable } from "../ui/fields.tsx";
import { AlertIcon, ChevronDownIcon, CubeIcon, FilmIcon, ImageIcon, MusicIcon, PlusIcon, SearchIcon, TypeIcon } from "./icons.tsx";

export interface ImportingAsset {
  name: string;
  /** 0..1, or null while probing */
  progress: number | null;
  stage: string;
}

export function assetDetail(info: MediaInfo | null): string {
  if (!info) return "";
  const v = info.video;
  if (info.kind === "image" && v) return `Image · ${v.width}×${v.height}`;
  if (info.kind === "audio") return `${formatDuration(info.duration_us)} · ${info.audio?.codec ?? ""}`;
  if (v) return `${formatDuration(info.duration_us)} · ${v.width}×${v.height} · ${v.codec}${v.vfr ? " · VFR" : ` · ${formatRate(v.avg_frame_rate)}`}`;
  return formatDuration(info.duration_us);
}

function Thumb({ entry, thumb }: { entry: AssetEntry; thumb?: string }) {
  const k = entry.info?.kind;
  const Icon = entry.error ? AlertIcon : k === "audio" ? MusicIcon : k === "image" ? ImageIcon : entry.path.endsWith(".json") ? CubeIcon : entry.path.match(/\.(srt|vtt|ass)$/) ? TypeIcon : FilmIcon;
  return (
    <div className={cn("relative flex size-7 shrink-0 items-center justify-center overflow-clip rounded-sm bg-surface-hover text-text-secondary", entry.error && "bg-status-error-glow text-status-error")}>
      {thumb ? <div className="absolute inset-0 bg-cover bg-center" style={{ backgroundImage: `url("${thumb}")` }} /> : <Icon />}
    </div>
  );
}

export interface AssetLibraryProps {
  assets: AssetEntry[];
  thumbs?: Record<string, string>;
  selected?: string | null;
  importing?: ImportingAsset[];
  onSelect?: (path: string) => void;
  onImport?: () => void;
  title?: string;
}

export function AssetLibrary({ assets, thumbs = {}, selected, importing = [], onSelect, onImport, title = "Assets" }: AssetLibraryProps) {
  const [filter, setFilter] = useState("");
  const rows = useMemo(() => assets.filter((a) => a.path.toLowerCase().includes(filter.toLowerCase())), [assets, filter]);
  return (
    <div className="flex min-h-0 flex-col font-sans" data-testid="asset-library">
      <div className="flex h-10 items-center gap-1.5 px-3">
        <ChevronDownIcon className="text-text-secondary" />
        <span className="flex-1 text-[13px] font-medium text-text-primary">{title}</span>
        <span className="text-xs text-text-secondary">{assets.length}</span>
        <button type="button" aria-label="Import media" onClick={onImport} className="text-text-secondary hover:text-text-primary">
          <PlusIcon />
        </button>
      </div>
      <label className="mx-2.5 mb-1.5 flex h-7 items-center gap-1.5 rounded-md border border-border-default bg-surface-card px-2">
        <SearchIcon size={12} className="text-text-secondary" />
        <input value={filter} onChange={(e) => setFilter(e.target.value)} placeholder="Filter assets" className="w-full bg-transparent text-xs text-text-primary outline-none placeholder:text-text-secondary" />
      </label>
      <div className="flex min-h-0 flex-col gap-0.5 overflow-y-auto px-1.5 pb-2">
        {importing.map((imp) => (
          <div key={imp.name} className="flex items-center gap-2 rounded-md p-1.5" data-testid={`importing-${imp.name}`}>
            <div className="flex size-7 shrink-0 items-center justify-center rounded-sm bg-surface-hover text-accent-blue-text">
              <FilmIcon />
            </div>
            <div className="flex min-w-0 flex-1 flex-col gap-1">
              <span className="truncate text-xs leading-[1.3] text-text-primary">{imp.name}</span>
              <div className="relative h-1 rounded-full bg-surface-hover">
                <div className={cn("absolute inset-y-0 left-0 rounded-full bg-accent-blue", imp.progress === null && "w-1/3 motion-safe:animate-pulse")} style={imp.progress !== null ? { width: `${imp.progress * 100}%` } : undefined} />
              </div>
              <span className="text-[11px] text-text-secondary">{imp.stage}</span>
            </div>
          </div>
        ))}
        {rows.map((a) => {
          const name = a.path.split("/").pop()!;
          return (
            <button
              type="button"
              key={a.path}
              onClick={() => onSelect?.(a.path)}
              data-testid={`asset-${name}`}
              className={cn("flex items-center gap-2 rounded-md p-1.5 text-left", selected === a.path ? "bg-surface-card shadow-[inset_2px_0_0_var(--color-accent-blue)]" : "hover:bg-surface-hover/60")}
            >
              <Thumb entry={a} thumb={thumbs[a.path]} />
              <div className="flex min-w-0 flex-1 flex-col">
                <span className="truncate text-xs leading-[1.3] text-text-primary">{name}</span>
                {a.error ? (
                  <span className="truncate text-[11px] text-status-error">Unsupported · {a.error.code}</span>
                ) : (
                  <span className="truncate text-[11px] text-text-secondary">{assetDetail(a.info)}</span>
                )}
              </div>
              {a.info?.video && a.info.kind === "video" && (
                <span className={cn("rounded-sm border px-1 text-[10px]", a.proxy ? "border-status-success/40 text-status-success" : "border-border-strong text-text-secondary")} title={a.proxy ? "Editing proxy available" : "No proxy yet"}>
                  {a.proxy ? "Proxy" : "Full"}
                </span>
              )}
            </button>
          );
        })}
      </div>
    </div>
  );
}

export function AssetDetail({ entry, preview, usedIn, actions }: { entry: AssetEntry; preview?: string; usedIn?: string; actions?: ReactNode }) {
  const i = entry.info;
  const name = entry.path.split("/").pop()!;
  return (
    <div className="flex flex-col gap-3 p-4 font-sans" data-testid="asset-detail">
      <div className="flex items-start gap-3">
        <div className="flex size-7 shrink-0 items-center justify-center rounded-md border border-border-default text-text-primary">
          {i?.kind === "audio" ? <MusicIcon /> : i?.kind === "image" ? <ImageIcon /> : <FilmIcon />}
        </div>
        <div className="min-w-0">
          <div className="truncate text-[13px] font-medium text-text-primary">{name}</div>
          <div className="text-xs text-text-secondary">{i ? `${i.kind[0]!.toUpperCase()}${i.kind.slice(1)} · ${i.container.split(",")[0]}` : "Unsupported"}</div>
        </div>
      </div>
      {preview && <div className="aspect-video w-full rounded-lg border border-border-default bg-cover bg-center" style={{ backgroundImage: `url("${preview}")` }} />}
      {entry.error ? (
        <div className="flex items-start gap-2 rounded-lg border border-status-error/40 bg-status-error-glow p-3 text-xs text-text-primary" data-testid="asset-unsupported">
          <XIcon />
          <div className="flex flex-col gap-1">
            <span className="font-medium">{entry.error.code}</span>
            <span className="text-text-secondary">{entry.error.message}</span>
          </div>
        </div>
      ) : i ? (
        <FactTable
          rows={[
            ["Size", i.video ? `${i.video.width} × ${i.video.height}` : "—"],
            ["Duration", formatDuration(i.duration_us)],
            ["File", `${(i.size_bytes / 1e6).toFixed(1)} MB · ${(i.video?.codec ?? i.audio?.codec ?? "").toUpperCase()}`],
            ["Proxy", entry.proxy ? "available (540p)" : "none"],
            ...(usedIn ? ([["Used in", usedIn]] as [string, string][]) : []),
          ]}
        />
      ) : null}
      {actions}
    </div>
  );
}

const XIcon = () => <AlertIcon className="mt-px shrink-0 text-status-error" />;

export { Button };
