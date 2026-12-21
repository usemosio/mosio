/**
 * Menu (Wonder `Overlay/Menu` + `MenuItem`) on Base UI Menu: 12 px rows, optional 11 px hint, highlighted /
 * selected (accent text) / danger (status-error) / disabled states, separators. `SelectMenu` is the value picker
 * the Player transport uses (speed).
 */
import { Menu as BaseMenu } from "@base-ui/react/menu";
import type { ReactElement, ReactNode } from "react";
import { cn } from "../cn.ts";

const POPUP = "mosio-pop z-50 min-w-40 rounded-lg border border-border-strong bg-surface-card p-1 font-sans text-xs text-text-primary shadow-(--shadow-overlay) outline-none";
const ITEM = "flex cursor-default items-center gap-2 rounded-md px-2 py-1.5 outline-none data-[highlighted]:bg-surface-hover data-[disabled]:opacity-(--opacity-disabled)";

export type MenuEntry =
  | { kind?: "item"; id: string; label: ReactNode; hint?: string; icon?: ReactElement; selected?: boolean; danger?: boolean; disabled?: boolean; onSelect: () => void; testId?: string }
  | { kind: "separator"; id: string }
  | { kind: "label"; id: string; label: ReactNode };

export function Menu({ trigger, items, side = "bottom", align = "start" }: { trigger: ReactElement; items: MenuEntry[]; side?: "top" | "bottom" | "left" | "right"; align?: "start" | "center" | "end" }) {
  return (
    <BaseMenu.Root>
      <BaseMenu.Trigger render={trigger} />
      <BaseMenu.Portal>
        <BaseMenu.Positioner side={side} align={align} sideOffset={6} className="z-50">
          <BaseMenu.Popup className={POPUP}>
            {items.map((it) =>
              it.kind === "separator" ? (
                <BaseMenu.Separator key={it.id} className="m-1 h-px bg-border-default" />
              ) : it.kind === "label" ? (
                <div key={it.id} className="px-2 pb-1 pt-1.5 text-[11px] font-medium uppercase tracking-(--tracking-label) text-text-secondary">
                  {it.label}
                </div>
              ) : (
                <BaseMenu.Item key={it.id} data-testid={it.testId} disabled={it.disabled} onClick={it.onSelect} className={cn(ITEM, it.selected && "text-accent-blue-text", it.danger && "text-status-error")}>
                  {it.icon}
                  <span className="flex-1 truncate">{it.label}</span>
                  {it.hint && <span className={cn("text-[11px]", it.selected ? "text-accent-blue-text" : "text-text-secondary")}>{it.hint}</span>}
                </BaseMenu.Item>
              ),
            )}
          </BaseMenu.Popup>
        </BaseMenu.Positioner>
      </BaseMenu.Portal>
    </BaseMenu.Root>
  );
}

export function SelectMenu<T extends string | number>({ trigger, items, value, onSelect, side = "top" }: { trigger: ReactElement; items: { value: T; label: string }[]; value: T; onSelect: (v: T) => void; side?: "top" | "bottom" }) {
  return (
    <Menu
      trigger={trigger}
      side={side}
      items={items.map((it) => ({ id: String(it.value), label: it.label, selected: it.value === value, onSelect: () => onSelect(it.value) }))}
    />
  );
}
