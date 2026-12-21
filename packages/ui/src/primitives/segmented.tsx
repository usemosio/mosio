/**
 * Segmented control (Wonder `Input/Segmented` + `SegmentedItem`) on Base UI ToggleGroup. `surface`: "ground" is the
 * Wonder timeline view switch, "raised" the Player toolbar look, "none" the layout toggles. `tone="blue"` items are
 * the Player markup tools.
 */
import { ToggleGroup as BaseToggleGroup } from "@base-ui/react/toggle-group";
import { Toggle as BaseToggle } from "@base-ui/react/toggle";
import type { ComponentProps } from "react";
import { cn } from "../cn.ts";

const SURFACE = { ground: "bg-surface-ground", raised: "bg-surface-raised", none: "" } as const;

export function SegmentedGroup({ className, strong, surface = "raised", ...props }: ComponentProps<typeof BaseToggleGroup> & { strong?: boolean; surface?: keyof typeof SURFACE }) {
  return (
    <BaseToggleGroup
      data-slot="segmented"
      className={cn("flex h-(--control-sm) gap-0.5 rounded-lg border p-0.5", SURFACE[surface], strong ? "border-border-strong" : "border-border-default", className)}
      {...props}
    />
  );
}

export function SegmentedItem({ className, tone = "neutral", ...props }: ComponentProps<typeof BaseToggle> & { tone?: "neutral" | "blue" }) {
  return (
    <BaseToggle
      data-slot="segmented-item"
      className={cn(
        "flex h-full items-center justify-center gap-1.5 rounded-md px-2 font-sans text-xs text-text-secondary outline-none hover:text-text-primary focus-visible:ring-2 focus-visible:ring-accent-blue-edge disabled:opacity-(--opacity-disabled)",
        tone === "blue"
          ? "data-[pressed]:bg-accent-blue-glow data-[pressed]:text-accent-blue-text"
          : "data-[pressed]:bg-surface-hover data-[pressed]:text-text-primary",
        className,
      )}
      {...props}
    />
  );
}
