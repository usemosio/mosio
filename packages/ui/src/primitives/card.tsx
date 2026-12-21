/** Card (Wonder `Surface/Card` + `CardHeader`): surface-card, radius xl, tone edge (blue / amber / strong), 38 px header. */
import type { ReactNode } from "react";
import { cn } from "../cn.ts";
import { Dot, type Tone } from "./feedback.tsx";

const EDGE = { blue: "border-accent-blue-edge", amber: "border-accent-amber-edge", strong: "border-border-strong", default: "border-border-default" } as const;

export function Card({ tone = "strong", children, className, testId }: { tone?: keyof typeof EDGE; children: ReactNode; className?: string; testId?: string }) {
  return (
    <div data-slot="card" data-testid={testId} className={cn("flex flex-col overflow-clip rounded-xl border bg-surface-card", EDGE[tone], className)}>
      {children}
    </div>
  );
}

export function CardHeader({ title, kind, dot, actions, className }: { title: ReactNode; kind?: ReactNode; dot?: Tone | "muted"; actions?: ReactNode; className?: string }) {
  return (
    <div className={cn("flex h-(--layout-card-header) shrink-0 items-center gap-2 border-b border-border-default px-3", className)}>
      {dot && <Dot tone={dot} />}
      <span className="min-w-0 flex-1 truncate font-sans text-[13px] font-medium text-text-primary">{title}</span>
      {kind && <span className="whitespace-nowrap font-sans text-xs text-accent-blue-text">{kind}</span>}
      {actions}
    </div>
  );
}

export function CardBody({ children, className }: { children: ReactNode; className?: string }) {
  return <div className={cn("px-3 py-2.5 font-sans text-xs leading-(--line-height-snug) text-text-secondary", className)}>{children}</div>;
}

export function CardActions({ children, className }: { children: ReactNode; className?: string }) {
  return <div className={cn("flex items-center gap-2 px-3 pb-3", className)}>{children}</div>;
}
