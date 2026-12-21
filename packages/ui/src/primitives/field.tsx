/**
 * Inspector fields (Wonder Input group): Section, FieldLabel, TextField (label over a 13 px value box, optionally
 * editable), XYField, SelectField row, FactTable / FactRow, LockedField (dashed, "computed in code").
 */
import type { ReactNode } from "react";
import { cn } from "../cn.ts";
import { MediaLock } from "../generated/icons.tsx";

export function Section({ title, children, className, actions }: { title?: ReactNode; children: ReactNode; className?: string; actions?: ReactNode }) {
  return (
    <section data-slot="section" className={cn("flex flex-col gap-4 p-3.5", className)}>
      {title && (
        <div className="flex items-center gap-2">
          <span className="flex-1 font-sans text-[11px] font-medium uppercase tracking-(--tracking-label) text-text-secondary">{title}</span>
          {actions}
        </div>
      )}
      {children}
    </section>
  );
}

export const FieldLabel = ({ children, className }: { children: ReactNode; className?: string }) => <span className={cn("font-sans text-xs text-text-secondary", className)}>{children}</span>;

export function TextField({ label, value, onChange, readOnly, testId, placeholder, multiline }: { label: ReactNode; value: string; onChange?: (v: string) => void; readOnly?: boolean; testId?: string; placeholder?: string; multiline?: boolean }) {
  const box = "w-full rounded-lg border border-border-default bg-surface-card px-2.5 py-2 font-sans text-[13px] leading-(--line-height-body) text-text-primary outline-none focus:border-accent-blue-edge read-only:text-text-secondary";
  return (
    <label className="flex flex-col gap-1.5">
      <FieldLabel>{label}</FieldLabel>
      {multiline ? (
        <textarea data-testid={testId} className={cn(box, "resize-none")} rows={2} value={value} readOnly={readOnly ?? !onChange} placeholder={placeholder} onChange={(e) => onChange?.(e.target.value)} />
      ) : (
        <input data-testid={testId} className={box} value={value} readOnly={readOnly ?? !onChange} placeholder={placeholder} onChange={(e) => onChange?.(e.target.value)} />
      )}
    </label>
  );
}

export function XYField({ label, x, y, xLabel = "X", yLabel = "Y", testId }: { label: ReactNode; x: ReactNode; y: ReactNode; xLabel?: string; yLabel?: string; testId?: string }) {
  const cell = (k: string, v: ReactNode) => (
    <div className="flex h-(--control-lg) flex-1 items-center gap-2 rounded-lg border border-border-default bg-surface-card px-2.5 font-sans text-[13px] text-text-primary">
      <span className="text-xs text-text-secondary">{k}</span>
      <span className="tabular-nums">{v}</span>
    </div>
  );
  return (
    <div className="flex flex-col gap-1.5" data-testid={testId}>
      <FieldLabel>{label}</FieldLabel>
      <div className="flex gap-2">
        {cell(xLabel, x)}
        {cell(yLabel, y)}
      </div>
    </div>
  );
}

export function SelectField({ label, children }: { label: ReactNode; children: ReactNode }) {
  return (
    <div className="flex items-center gap-2">
      <FieldLabel className="flex-1">{label}</FieldLabel>
      {children}
    </div>
  );
}

export function FactTable({ children, className }: { children: ReactNode; className?: string }) {
  return <div className={cn("flex flex-col rounded-lg border border-border-default bg-surface-card py-1", className)}>{children}</div>;
}

export function FactRow({ label, value, testId }: { label: ReactNode; value: ReactNode; testId?: string }) {
  return (
    <div className="flex min-h-(--control-sm) items-center gap-3 px-2.5 font-sans text-xs" data-testid={testId}>
      <span className="flex-1 text-text-secondary">{label}</span>
      <span className="min-w-0 truncate text-right text-text-primary">{value}</span>
    </div>
  );
}

export function LockedField({ title, note, link }: { title: ReactNode; note: ReactNode; link?: ReactNode }) {
  return (
    <div className="flex items-start gap-2 rounded-lg border border-dashed border-border-strong p-2.5">
      <MediaLock size={13} className="mt-0.5 shrink-0 text-text-secondary" />
      <div className="flex flex-1 flex-col gap-0.5 font-sans text-xs leading-(--line-height-snug)">
        <span className="font-medium text-text-primary">{title}</span>
        <span className="text-text-secondary">{note}</span>
        {link && <span className="text-accent-blue-text">{link}</span>}
      </div>
    </div>
  );
}
