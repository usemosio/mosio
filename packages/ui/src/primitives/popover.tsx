/**
 * Popover on Base UI Popover: a panel of its own content anchored to a trigger (a Menu holds only items). Same surface
 * and motion as the menus (`mosio-pop`: a short scale + fade from the trigger).
 */
import { Popover as BasePopover } from "@base-ui/react/popover";
import type { ReactElement, ReactNode } from "react";
import { cn } from "../cn.ts";

const POPUP = "mosio-pop rounded-lg border border-border-strong bg-surface-card font-sans text-xs text-text-primary shadow-(--shadow-overlay) outline-none";

export function Popover({
  trigger,
  children,
  side = "bottom",
  align = "end",
  open,
  onOpenChange,
  className,
  testId,
  "aria-label": ariaLabel,
}: {
  trigger: ReactElement;
  children: ReactNode;
  side?: "top" | "bottom" | "left" | "right";
  align?: "start" | "center" | "end";
  open?: boolean;
  onOpenChange?: (open: boolean) => void;
  className?: string;
  testId?: string;
  "aria-label"?: string;
}) {
  return (
    <BasePopover.Root open={open} onOpenChange={onOpenChange ? (o) => onOpenChange(o) : undefined}>
      <BasePopover.Trigger render={trigger} />
      <BasePopover.Portal>
        <BasePopover.Positioner side={side} align={align} sideOffset={6} className="z-50">
          <BasePopover.Popup className={cn(POPUP, className)} data-testid={testId} aria-label={ariaLabel}>
            {children}
          </BasePopover.Popup>
        </BasePopover.Positioner>
      </BasePopover.Portal>
    </BasePopover.Root>
  );
}
