/**
 * Feedback primitives from the Wonder Feedback group: Dot (6 px), Tag (20 px, 11 px), CountBadge (16 px, 10 px bold),
 * Progress (4 px track; indeterminate when value is null) and Callout (warning / error / info / success).
 */
import { useRef, useState, type ReactNode } from "react";
import { cn } from "../cn.ts";
import { StatusAlertTriangle, StatusCheckCircle, StatusClock, StatusXCircle } from "../generated/icons.tsx";

export type Tone = "neutral" | "info" | "success" | "warning" | "error";

const DOT: Record<Tone | "muted", string> = {
  neutral: "bg-text-secondary",
  muted: "bg-text-secondary",
  info: "bg-accent-blue",
  success: "bg-status-success",
  warning: "bg-status-warning",
  error: "bg-status-error",
};

export function Dot({ tone = "info", className }: { tone?: Tone | "muted"; className?: string }) {
  return <span data-slot="dot" data-tone={tone} className={cn("inline-block size-1.5 shrink-0 rounded-full", DOT[tone], className)} />;
}

const TAG: Record<Tone, string> = {
  neutral: "border-border-strong text-text-secondary",
  info: "border-accent-blue-edge bg-status-info-glow text-status-info",
  success: "border-status-success-glow bg-status-success-glow text-status-success",
  warning: "border-accent-amber-edge bg-status-warning-glow text-status-warning",
  error: "border-status-error-glow bg-status-error-glow text-status-error",
};

export function Tag({ tone = "neutral", children, className, testId }: { tone?: Tone; children: ReactNode; className?: string; testId?: string }) {
  return (
    <span data-slot="tag" data-tone={tone} data-testid={testId} className={cn("inline-flex h-5 shrink-0 items-center gap-1 whitespace-nowrap rounded-sm border px-1.5 font-sans text-[11px]", TAG[tone], className)}>
      {children}
    </span>
  );
}

const BADGE: Record<Exclude<Tone, "success">, string> = {
  warning: "bg-accent-amber font-bold text-surface-ground",
  info: "bg-accent-blue text-text-on-accent",
  error: "bg-status-error text-surface-ground",
  neutral: "bg-surface-hover text-text-primary",
};

export function CountBadge({ count, tone = "warning", className }: { count: number | string; tone?: Exclude<Tone, "success">; className?: string }) {
  return (
    <span data-slot="count-badge" className={cn("inline-flex h-(--control-badge) min-w-4 items-center justify-center rounded-full px-1 font-sans text-[10px]", BADGE[tone], className)}>
      {count}
    </span>
  );
}

const FILL: Record<Exclude<Tone, "neutral">, string> = { info: "bg-accent-blue", success: "bg-status-success", warning: "bg-status-warning", error: "bg-status-error" };

/** value in [0, 1]; null = indeterminate (the runtime reports no fraction) */
export function Progress({ value, tone = "info", className, label }: { value: number | null; tone?: Exclude<Tone, "neutral">; className?: string; label?: string }) {
  const pct = value === null ? null : Math.max(0, Math.min(1, value)) * 100;
  return (
    <div
      role="progressbar"
      aria-label={label}
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={pct === null ? undefined : Math.round(pct)}
      data-indeterminate={pct === null ? "" : undefined}
      className={cn("relative h-1 w-full overflow-hidden rounded-full bg-surface-hover", className)}
    >
      <div className={cn("absolute inset-y-0 left-0 rounded-full", FILL[tone], pct === null && "mosio-progress-indeterminate w-1/3")} style={pct === null ? undefined : { width: `${pct}%` }} />
    </div>
  );
}

const CALLOUT: Record<Exclude<Tone, "neutral">, { box: string; icon: string; Icon: typeof StatusAlertTriangle }> = {
  warning: { box: "bg-status-warning-glow", icon: "text-status-warning", Icon: StatusAlertTriangle },
  error: { box: "bg-status-error-glow", icon: "text-status-error", Icon: StatusXCircle },
  info: { box: "bg-status-info-glow", icon: "text-status-info", Icon: StatusClock },
  success: { box: "bg-status-success-glow", icon: "text-status-success", Icon: StatusCheckCircle },
};

/** an error Callout shows its full text (wrapped, never truncated) and offers Copy, so the exact message can be pasted */
export function Callout({ tone = "warning", children, className, icon, testId, copyable = tone === "error" }: { tone?: Exclude<Tone, "neutral">; children: ReactNode; className?: string; icon?: ReactNode; testId?: string; copyable?: boolean }) {
  const c = CALLOUT[tone];
  const body = useRef<HTMLDivElement>(null);
  const [copied, setCopied] = useState(false);
  const copy = () => {
    const text = body.current?.innerText ?? "";
    void navigator.clipboard?.writeText(text).then(() => {
      setCopied(true);
      setTimeout(() => setCopied(false), 1500);
    }, () => {});
  };
  return (
    <div data-slot="callout" data-tone={tone} data-testid={testId} className={cn("flex items-start gap-2 rounded-lg px-2.5 py-2", c.box, className)}>
      <span className={cn("mt-0.5 shrink-0", c.icon)}>{icon ?? <c.Icon size={13} />}</span>
      <div ref={body} className="min-w-0 flex-1 font-sans text-xs leading-(--line-height-snug) break-words whitespace-pre-wrap text-text-primary select-text">{children}</div>
      {copyable && (
        <button type="button" onClick={copy} className="shrink-0 rounded-sm px-1 font-sans text-[11px] text-text-secondary outline-none hover:text-text-primary focus-visible:ring-2 focus-visible:ring-accent-blue-edge" data-testid={testId ? `${testId}-copy` : undefined}>
          {copied ? "Copied" : "Copy"}
        </button>
      )}
    </div>
  );
}
