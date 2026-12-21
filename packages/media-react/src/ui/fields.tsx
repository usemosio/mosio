// Inspector field primitives transcribed from the Master Direct Props panel (Size slider, Position inputs,
// Animation select): 12 px labels in text-secondary, 32 px card inputs with an axis prefix, 4 px slider track.
import { Slider } from "@base-ui/react/slider";
import { type ReactNode, useEffect, useState } from "react";
import { cn } from "../lib/cn.ts";

export function FieldLabel({ children, value }: { children: ReactNode; value?: ReactNode }) {
  return (
    <div className="flex items-center">
      <span className="flex-1 font-sans text-xs text-text-secondary">{children}</span>
      {value !== undefined && <span className="font-sans text-xs text-text-primary">{value}</span>}
    </div>
  );
}

export function SliderField({ label, value, min, max, step = 1, format, onCommit, disabled }: {
  label: string; value: number; min: number; max: number; step?: number; format: (v: number) => string; onCommit: (v: number) => void; disabled?: boolean;
}) {
  const [v, setV] = useState(value);
  useEffect(() => setV(value), [value]);
  return (
    <div className="flex flex-col gap-2" data-testid={`field-${label.toLowerCase().replace(/\s+/g, "-")}`}>
      <FieldLabel value={format(v)}>{label}</FieldLabel>
      <Slider.Root value={v} min={min} max={max} step={step} disabled={disabled} onValueChange={(x) => setV(x as number)} onValueCommitted={(x) => onCommit(x as number)}>
        <Slider.Control className="flex h-3 items-center">
          <Slider.Track className="relative h-1 w-full rounded-full bg-surface-hover">
            <Slider.Indicator className="rounded-full bg-accent-blue" />
            <Slider.Thumb aria-label={label} className="size-3 rounded-full bg-text-primary outline-none focus-visible:ring-2 focus-visible:ring-accent-blue-edge" />
          </Slider.Track>
        </Slider.Control>
      </Slider.Root>
    </div>
  );
}

export function NumberInput({ axis, value, onCommit, step = 1, suffix, testId }: { axis: string; value: number; onCommit: (v: number) => void; step?: number; suffix?: string; testId?: string }) {
  const [text, setText] = useState(String(value));
  useEffect(() => setText(String(value)), [value]);
  const commit = () => {
    const n = Number(text);
    if (Number.isFinite(n) && n !== value) onCommit(n);
    else setText(String(value));
  };
  return (
    <label className="flex h-8 items-center gap-2 rounded-lg border border-border-default bg-surface-card px-2.5 focus-within:border-accent-blue-edge">
      <span className="font-sans text-xs text-text-secondary">{axis}</span>
      <input
        data-testid={testId}
        className="w-full min-w-0 bg-transparent font-sans text-[13px] text-text-primary outline-none"
        value={text}
        inputMode="decimal"
        step={step}
        onChange={(e) => setText(e.target.value)}
        onBlur={commit}
        onKeyDown={(e) => {
          if (e.key === "Enter") (e.target as HTMLInputElement).blur();
          if (e.key === "ArrowUp" || e.key === "ArrowDown") {
            e.preventDefault();
            const n = Number(text) + (e.key === "ArrowUp" ? step : -step) * (e.shiftKey ? 10 : 1);
            setText(String(n));
            onCommit(n);
          }
        }}
      />
      {suffix && <span className="font-sans text-xs text-text-secondary">{suffix}</span>}
    </label>
  );
}

export function Segmented<T extends string>({ value, options, onChange, testId }: { value: T; options: { value: T; label: string }[]; onChange: (v: T) => void; testId?: string }) {
  return (
    <div className="flex h-7 items-center rounded-lg border border-border-default p-0.5" data-testid={testId}>
      {options.map((o) => (
        <button
          key={o.value}
          type="button"
          onClick={() => onChange(o.value)}
          className={cn("h-full flex-1 rounded-md px-2 font-sans text-xs transition-colors", o.value === value ? "bg-surface-hover text-text-primary" : "text-text-secondary hover:text-text-primary")}
        >
          {o.label}
        </button>
      ))}
    </div>
  );
}

export function Section({ title, children, aside }: { title: string; children: ReactNode; aside?: ReactNode }) {
  return (
    <section className="flex flex-col gap-3 border-b border-border-default px-4 py-4 last:border-b-0">
      <div className="flex items-center">
        <h3 className="flex-1 font-sans text-[13px] font-medium text-text-primary">{title}</h3>
        {aside}
      </div>
      {children}
    </section>
  );
}

export function FactTable({ rows }: { rows: [string, ReactNode][] }) {
  return (
    <dl className="flex flex-col rounded-lg border border-border-default bg-surface-card px-3 py-1.5">
      {rows.map(([k, v]) => (
        <div key={k} className="flex items-center gap-3 py-[5px]">
          <dt className="flex-1 font-sans text-xs text-text-secondary">{k}</dt>
          <dd className="min-w-0 truncate text-right font-sans text-xs text-text-primary">{v}</dd>
        </div>
      ))}
    </dl>
  );
}
