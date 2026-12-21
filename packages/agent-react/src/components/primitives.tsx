/** Shared primitives transcribed from the Wonder Agent panel (buttons, cards, chips). */
import { type VariantProps, cva } from "class-variance-authority";
import type { ButtonHTMLAttributes, HTMLAttributes, ReactNode } from "react";
import { cn } from "../cn.ts";

export const buttonVariants = cva(
  "inline-flex h-[30px] shrink-0 items-center justify-center rounded-lg font-sans text-xs leading-normal whitespace-nowrap transition-colors outline-none focus-visible:ring-2 focus-visible:ring-accent-blue-edge disabled:cursor-not-allowed disabled:opacity-50",
  {
    variants: {
      variant: {
        // "Apply Option Button" / "Use Asset Button"
        primary: "bg-accent-blue px-3 font-semibold text-text-on-accent hover:brightness-110",
        // "Review History Button"
        outline: "border border-border-strong px-3 font-medium text-text-primary hover:bg-surface-hover",
        // "Preview Option Button" / "Discard Button"
        ghost: "px-2.5 font-normal text-text-secondary hover:text-text-primary",
      },
    },
    defaultVariants: { variant: "primary" },
  },
);

export function Button({ variant, className, ...p }: ButtonHTMLAttributes<HTMLButtonElement> & VariantProps<typeof buttonVariants>) {
  return <button type="button" className={cn(buttonVariants({ variant }), className)} {...p} />;
}

export type CardTone = "blue" | "amber" | "strong";
const toneBorder: Record<CardTone, string> = { blue: "border-accent-blue-edge", amber: "border-accent-amber-edge", strong: "border-border-strong" };

/** "Refinement Panel" (blue edge), "Pending Changes Card" (amber edge), "Asset Selection Panel" (strong). */
export function Card({ tone = "strong", className, ...p }: HTMLAttributes<HTMLDivElement> & { tone?: CardTone }) {
  return <div className={cn("flex min-h-0 min-w-0 flex-col overflow-clip rounded-xl border bg-surface-card", toneBorder[tone], className)} {...p} />;
}

export function CardHeader({ title, kind, lead, className }: { title: ReactNode; kind?: ReactNode; lead?: ReactNode; className?: string }) {
  return (
    <div className={cn("flex h-[38px] shrink-0 items-center gap-2 border-b border-border-default px-3", className)}>
      {lead}
      <span className="block min-w-0 flex-1 truncate font-sans text-[13px] font-medium leading-normal text-text-primary">{title}</span>
      {kind != null && <span className="block font-sans text-xs leading-normal text-accent-blue-text">{kind}</span>}
    </div>
  );
}

export function CardActions({ className, ...p }: HTMLAttributes<HTMLDivElement>) {
  return <div className={cn("flex flex-wrap items-center gap-2 px-2.5 pt-0 pb-2.5", className)} {...p} />;
}

export function Dot({ tone }: { tone: "blue" | "amber" | "muted" | "red" }) {
  const c = { blue: "bg-accent-blue", amber: "bg-accent-amber", muted: "bg-text-secondary", red: "bg-accent-amber" }[tone];
  return <span aria-hidden className={cn("block size-1.5 shrink-0 rounded-full", c)} />;
}

/** "Composer Context Chip": accent glow, 22 px, 11 px text. */
export function ContextChip({ label, onRemove }: { label: string; onRemove?: () => void }) {
  return (
    <span className="flex h-[22px] max-w-full items-center gap-1 rounded-md bg-accent-blue-glow px-2">
      <span className="block truncate font-sans text-[11px] leading-normal text-accent-blue-text">{label}</span>
      {onRemove && (
        <button type="button" aria-label={`Remove ${label}`} onClick={onRemove} className="font-sans text-[11px] leading-none text-accent-blue-text/70 hover:text-accent-blue-text">
          ×
        </button>
      )}
    </span>
  );
}

/** "Suggestion Chip": outline pill, 28 px. */
export function SuggestionChip({ children, ...p }: ButtonHTMLAttributes<HTMLButtonElement>) {
  return (
    <button type="button" className="flex h-7 items-center rounded-full border border-border-strong px-2.5 font-sans text-xs leading-normal text-text-primary hover:bg-surface-hover" {...p}>
      {children}
    </button>
  );
}
