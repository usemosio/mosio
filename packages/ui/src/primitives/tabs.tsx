/** Tabs (Wonder `Navigation/Tabs` + `Tab`): 44 px row on surface-raised, 13 px labels, 2 px accent underline, badges. */
import { Tabs as BaseTabs } from "@base-ui/react/tabs";
import type { ReactNode } from "react";
import { cn } from "../cn.ts";

export interface TabItem {
  value: string;
  label: ReactNode;
  badge?: ReactNode;
  disabled?: boolean;
}

export function Tabs({ value, onValueChange, items, children, className, listClassName, end }: { value: string; onValueChange: (v: string) => void; items: TabItem[]; children?: ReactNode; className?: string; listClassName?: string; end?: ReactNode }) {
  return (
    <BaseTabs.Root value={value} onValueChange={(v) => onValueChange(String(v))} className={cn("flex min-h-0 flex-col", className)}>
      <BaseTabs.List className={cn("flex h-(--layout-panel-header) shrink-0 items-end border-b border-border-default bg-surface-raised px-1.5", listClassName)}>
        {items.map((t) => (
          <BaseTabs.Tab
            key={t.value}
            value={t.value}
            disabled={t.disabled}
            data-testid={`tab-${t.value}`}
            className="flex h-full items-center gap-1.5 border-b-2 border-transparent px-2 font-sans text-[13px] text-text-secondary outline-none hover:text-text-primary focus-visible:ring-2 focus-visible:ring-accent-blue-edge data-[active]:border-accent-blue data-[active]:text-text-primary data-[selected]:border-accent-blue data-[selected]:text-text-primary"
          >
            {t.label}
            {t.badge}
          </BaseTabs.Tab>
        ))}
        {end && <div className="ml-auto flex h-full items-center">{end}</div>}
      </BaseTabs.List>
      {children}
    </BaseTabs.Root>
  );
}

export function TabPanel({ value, children, className }: { value: string; children: ReactNode; className?: string }) {
  return (
    <BaseTabs.Panel value={value} className={cn("min-h-0 flex-1 overflow-y-auto outline-none", className)}>
      {children}
    </BaseTabs.Panel>
  );
}
