/**
 * IconButton (Wonder `Action/IconButton`, `IconButtonPrimary`, `IconButtonOutline`): square, icon-only, with a
 * REQUIRED accessible label (also used as the tooltip). ghost 32 / icon 16 · primary 28 / icon 14 · outline 28 / icon 12.
 */
import type { ReactElement } from "react";
import { Button, type ButtonProps } from "./button.tsx";
import { Tip } from "./tooltip.tsx";
import { cn } from "../cn.ts";

export interface IconButtonProps extends Omit<ButtonProps, "children" | "size" | "variant"> {
  "aria-label": string;
  icon: ReactElement;
  tone?: "ghost" | "primary" | "outline" | "active";
  size?: "lg" | "md" | "sm";
  /** show the label as a tooltip (default true); `shortcut` is shown next to it */
  tooltip?: boolean;
  shortcut?: string;
}

const SIZE = { lg: "size-(--control-lg) rounded-lg", md: "size-(--control-md) rounded-md", sm: "size-(--control-sm) rounded-lg" } as const;

export function IconButton({ icon, tone = "ghost", size, tooltip = true, shortcut, className, ...props }: IconButtonProps) {
  const s = size ?? (tone === "ghost" || tone === "active" ? "lg" : "sm");
  const variant = tone === "outline" ? "outline" : tone;
  const btn = (
    <Button data-slot="icon-button" variant={variant} className={cn(SIZE[s], "px-0", className)} {...props}>
      {icon}
    </Button>
  );
  return tooltip ? <Tip label={props["aria-label"]} shortcut={shortcut}>{btn}</Tip> : btn;
}
