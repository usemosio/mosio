/** A segmented control whose indicator slides to the chosen button (a transform and a width, on the ease-in-out token). */
import { useLayoutEffect, useRef, useState } from "react";
import { cn } from "@mosio/ui";

export function Seg<T extends string>({ value, onChange, items, label, small, testId }: { value: T; onChange: (v: T) => void; items: readonly { value: T; label: string; testId?: string }[]; label: string; small?: boolean; testId?: string }) {
  const box = useRef<HTMLDivElement>(null);
  const [ind, setInd] = useState<{ x: number; w: number; anim: boolean } | null>(null);
  const placed = useRef(false);
  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return;
    const measure = (anim: boolean) => {
      const b = el.querySelector<HTMLElement>('button[aria-pressed="true"]');
      if (b && b.offsetWidth) setInd({ x: b.offsetLeft, w: b.offsetWidth, anim });
    };
    measure(placed.current);
    placed.current = true;
    const ro = new ResizeObserver(() => measure(false));
    ro.observe(el);
    return () => ro.disconnect();
  }, [value, items.length]);
  return (
    <div ref={box} className={cn("rv-seg", small && "sm")} role="group" aria-label={label} data-testid={testId}>
      {ind && <i className={cn("rv-segind", !ind.anim && "noanim")} style={{ width: ind.w, translate: `${ind.x}px 0` }} aria-hidden />}
      {items.map((i) => (
        <button key={i.value} type="button" aria-pressed={i.value === value} onClick={() => onChange(i.value)} data-testid={i.testId}>
          {i.label}
        </button>
      ))}
    </div>
  );
}
