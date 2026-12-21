// Render panel on the Wonder "Studio Render Queue" artboard: header (+ provenance tag), active render card with a
// 4 px progress track, meta line and Cancel, job rows with status icons (done / waiting / failed + retry), preset
// row. Media additions: per-window cache status strip, cancellation state, failed-job recovery hint, media
// compatibility warnings.
import { type RenderJob, formatTimecode } from "@mosio/media";
import { cn } from "../lib/cn.ts";
import { Button } from "../ui/button.tsx";
import { AlertIcon, CheckCircleIcon, ClockIcon, PlayIcon, RetryIcon, XCircleIcon } from "./icons.tsx";
import type { CacheUnit } from "./timeline.tsx";

export interface CompatibilityWarning {
  asset: string;
  code: string;
  message: string;
}

export interface RenderPanelProps {
  jobs: RenderJob[];
  cache?: CacheUnit[];
  totalFrames?: number;
  fps?: number;
  provenance?: "live" | "mock";
  presetLabel?: string;
  warnings?: CompatibilityWarning[];
  onRender?: () => void;
  onCancel?: (jobId: string) => void;
  onRetry?: (jobId: string) => void;
  onOpen?: (job: RenderJob) => void;
}

function ActiveCard({ job, cache, totalFrames, onCancel }: { job: RenderJob; cache?: CacheUnit[]; totalFrames?: number; onCancel?: () => void }) {
  const p = job.progress;
  const pct = p && p.frames_total ? Math.round((100 * p.frames_done) / p.frames_total) : 0;
  const reused = cache?.filter((u) => u.status === "hit" || u.status === "dedup").length ?? 0;
  const eta = p && p.frames_done > 0 ? Math.round(((p.elapsed_ms / p.frames_done) * (p.frames_total - p.frames_done)) / 1000) : null;
  return (
    <div className="flex flex-col gap-2 rounded-lg border border-accent-blue-edge bg-surface-card p-3" data-testid={`job-active-${job.id}`}>
      <div className="flex items-center gap-2">
        <span className="flex-1 text-[13px] font-medium text-text-primary">{job.id} · MP4</span>
        <span className="text-xs text-accent-blue-text tabular-nums" data-testid="job-percent">{pct}%</span>
      </div>
      <div className="relative h-1 rounded-full bg-surface-hover">
        <div className="absolute inset-0 origin-left rounded-full bg-accent-blue transition-transform duration-200 ease-out" style={{ transform: `scaleX(${pct / 100})` }} />
      </div>
      <span className="text-xs text-text-secondary">
        {p ? `${p.stage === "scene_run" ? "HTML scenes" : p.stage === "composite" || p.stage === "window" ? "Compositing" : p.stage} · frame ${p.frames_done} / ${p.frames_total}` : "Planning"}
        {cache ? ` · ${reused} of ${cache.length} windows cached` : ""}
        {eta !== null ? ` · ~${eta} s left` : ""}
        {totalFrames ? ` · ${(totalFrames / 30).toFixed(0)} s video` : ""}
      </span>
      <button type="button" onClick={onCancel} className="w-fit text-xs text-text-secondary hover:text-text-primary" data-testid="job-cancel">
        Cancel
      </button>
    </div>
  );
}

function JobRow({ job, onRetry, onOpen }: { job: RenderJob; onRetry?: () => void; onOpen?: () => void }) {
  const r = job.result;
  const icon =
    job.state === "done" ? <CheckCircleIcon className="text-status-success" /> : job.state === "failed" ? <XCircleIcon className="text-status-error" /> : job.state === "cancelled" ? <XCircleIcon className="text-text-secondary" /> : <ClockIcon className="text-text-secondary" />;
  const meta =
    job.state === "done" && r
      ? `${r.windows_reused}/${r.windows_total} windows reused · ${r.windows_stream_copied} copied · ${((r.profile.wall_ms ?? 0) / 1000).toFixed(1)} s`
      : job.state === "failed"
        ? `${job.error?.code}: ${job.error?.error.split(":").slice(1).join(":").trim() || job.error?.error}`
        : job.state === "cancelled"
          ? "Cancelled · finished windows stay cached"
          : "waiting";
  return (
    <div className="flex items-center gap-2 border-b border-border-default px-2.5 py-[9px]" data-testid={`job-${job.id}`} data-state={job.state}>
      <span className="shrink-0">{icon}</span>
      <div className="flex min-w-0 flex-1 flex-col gap-0.5">
        <span className="text-xs text-text-primary">{job.id} · MP4</span>
        <span className={cn("truncate text-xs", job.state === "failed" ? "text-status-error" : "text-text-secondary")}>{meta}</span>
      </div>
      {job.state === "done" && (
        <button type="button" aria-label="Open output" onClick={onOpen} className="text-text-secondary hover:text-text-primary">
          <PlayIcon />
        </button>
      )}
      {(job.state === "failed" || job.state === "cancelled") && (
        <button type="button" aria-label="Retry render" onClick={onRetry} className="text-text-secondary hover:text-text-primary" data-testid={`job-retry-${job.id}`}>
          <RetryIcon />
        </button>
      )}
    </div>
  );
}

export function CacheStrip({ cache, totalFrames, fps }: { cache: CacheUnit[]; totalFrames: number; fps: number }) {
  return (
    <div className="flex flex-col gap-1.5" data-testid="cache-strip">
      <div className="flex h-3 gap-px overflow-hidden rounded-sm">
        {cache.map((u) => (
          <div
            key={u.id}
            title={`${formatTimecode(u.start, fps)} · ${u.path} · ${u.reason}`}
            className={cn(
              "h-full",
              u.status === "hit" || u.status === "dedup" || u.status === "done" ? "bg-status-success/60" : u.status === "rendering" ? "motion-safe:animate-pulse bg-accent-blue" : u.path === "stream_copy" ? "bg-accent-blue-text/60" : "bg-accent-amber/70",
            )}
            style={{ width: `${((u.end - u.start) / totalFrames) * 100}%` }}
          />
        ))}
      </div>
      <div className="flex gap-3 text-[11px] text-text-secondary">
        <span className="flex items-center gap-1"><i className="size-2 rounded-[2px] bg-status-success/60" />Reused</span>
        <span className="flex items-center gap-1"><i className="size-2 rounded-[2px] bg-accent-blue-text/60" />Stream copy</span>
        <span className="flex items-center gap-1"><i className="size-2 rounded-[2px] bg-accent-amber/70" />Re-render</span>
      </div>
    </div>
  );
}

export function RenderPanel({ jobs, cache, totalFrames, fps = 30, provenance = "live", presetLabel = "Default preset", warnings = [], onRender, onCancel, onRetry, onOpen }: RenderPanelProps) {
  const active = jobs.filter((j) => j.state === "running" || j.state === "queued");
  const rest = jobs.filter((j) => j.state !== "running" && j.state !== "queued").reverse();
  return (
    <div className="flex h-full min-h-0 flex-col gap-3 p-4 font-sans" data-testid="render-panel">
      <div className="flex items-center">
        <span className="flex-1 text-[13px] font-medium text-text-primary">Render queue</span>
        <span className="h-5 content-center rounded-sm border border-border-strong px-1.5 text-[11px] text-text-secondary" data-testid="provenance">
          {provenance === "live" ? "Live Core" : "Mock data"}
        </span>
      </div>
      {cache && totalFrames ? <CacheStrip cache={cache} totalFrames={totalFrames} fps={fps} /> : null}
      {active.map((j) => (
        <ActiveCard key={j.id} job={j} cache={cache} onCancel={() => onCancel?.(j.id)} />
      ))}
      {rest.length > 0 && (
        <div className="flex flex-col rounded-lg border border-border-default">
          {rest.map((j) => (
            <JobRow key={j.id} job={j} onRetry={() => onRetry?.(j.id)} onOpen={() => onOpen?.(j)} />
          ))}
        </div>
      )}
      {warnings.length > 0 && (
        <div className="flex flex-col gap-1.5" data-testid="compat-warnings">
          <span className="text-xs text-text-secondary">Media compatibility</span>
          {warnings.map((w) => (
            <div key={w.asset + w.code} className="flex items-start gap-2 rounded-lg border border-accent-amber-edge bg-accent-amber-glow px-2.5 py-2 text-xs text-text-primary">
              <AlertIcon className="mt-px shrink-0 text-accent-amber" />
              <div className="min-w-0">
                <div className="truncate">{w.asset.split("/").pop()} · {w.code}</div>
                <div className="text-text-secondary">{w.message}</div>
              </div>
            </div>
          ))}
        </div>
      )}
      <div className="flex-1" />
      <div className="flex items-center gap-2">
        <div className="flex h-[34px] flex-1 items-center rounded-lg border border-border-default px-3 text-[13px] text-text-primary">{presetLabel}</div>
        <Button variant="primary" size="md" onClick={onRender} disabled={active.length > 0} data-testid="render-button">
          Render
        </Button>
      </div>
    </div>
  );
}
