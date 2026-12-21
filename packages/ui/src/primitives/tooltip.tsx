/** Tooltip (Wonder `Overlay/Tooltip`): 11 px label, optional shortcut, surface-card, border-strong, overlay shadow. */
import { Tooltip as BaseTooltip } from "@base-ui/react/tooltip";
import type { ReactElement, ReactNode } from "react";

export const TooltipProvider = BaseTooltip.Provider;

/** Tooltip with the trigger rendered as the given element (Base UI `render` prop, shadcn "asChild" equivalent). */
export function Tip({ label, shortcut, children, side = "top" }: { label: ReactNode; shortcut?: string | undefined; children: ReactElement; side?: "top" | "bottom" | "left" | "right" }) {
  return (
    <BaseTooltip.Root>
      <BaseTooltip.Trigger render={children} />
      <BaseTooltip.Portal>
        <BaseTooltip.Positioner side={side} sideOffset={6} className="z-50">
          <BaseTooltip.Popup className="mosio-pop flex items-center gap-1.5 rounded-md border border-border-strong bg-surface-card px-2 py-1 font-sans text-[11px] text-text-primary shadow-(--shadow-overlay)">
            {label}
            {shortcut && <span className="text-text-secondary">{shortcut}</span>}
          </BaseTooltip.Popup>
        </BaseTooltip.Positioner>
      </BaseTooltip.Portal>
    </BaseTooltip.Root>
  );
}
