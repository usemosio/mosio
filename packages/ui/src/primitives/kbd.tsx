import type { ReactNode } from "react";
import { cn } from "../cn.ts";

/** Keyboard shortcut chip (top bar "Ctrl K"): 11 px, border-strong, radius sm. */
export const Kbd = ({ children, className }: { children: ReactNode; className?: string }) => (
  <kbd className={cn("rounded-sm border border-border-strong px-[5px] font-sans text-[11px] text-text-secondary", className)}>{children}</kbd>
);
