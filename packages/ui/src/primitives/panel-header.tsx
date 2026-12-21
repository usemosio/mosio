/** PanelHeader (Wonder `Navigation/PanelHeader`) and Toolbar rows: 44 px / 40 px bars with a bottom border. */
import type { ReactNode } from "react";
import { cn } from "../cn.ts";

export function PanelHeader({ title, meta, icon, actions, className, testId }: { title: ReactNode; meta?: ReactNode; icon?: ReactNode; actions?: ReactNode; className?: string; testId?: string }) {
  return (
    <div data-slot="panel-header" data-testid={testId} className={cn("flex h-(--layout-panel-header) shrink-0 items-center gap-2 border-b border-border-default bg-surface-raised px-3", className)}>
      {icon}
      <span className="font-sans text-sm font-semibold text-text-primary">{title}</span>
      <span className="min-w-0 flex-1 truncate font-sans text-xs text-text-secondary">{meta}</span>
      {actions}
    </div>
  );
}

export function Toolbar({ children, className, height = "panel" }: { children: ReactNode; className?: string; height?: "panel" | "toolbar" }) {
  return (
    <div data-slot="toolbar" className={cn("flex shrink-0 items-center gap-2 border-b border-border-default px-3", height === "panel" ? "h-(--layout-panel-header)" : "h-(--layout-toolbar)", className)}>
      {children}
    </div>
  );
}

export const ToolbarSpacer = () => <div className="flex-1" />;
export const ToolbarDivider = () => <div className="mx-1 h-5 w-px shrink-0 bg-border-default" />;
