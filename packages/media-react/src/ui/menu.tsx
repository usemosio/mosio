// Base UI menus styled like the Studio popovers (same classes as @mosio/player-react's SelectMenu).
import { ContextMenu as BaseContextMenu } from "@base-ui/react/context-menu";
import { Menu as BaseMenu } from "@base-ui/react/menu";
import type { ReactElement, ReactNode } from "react";
import { cn } from "../lib/cn.ts";

const popup = "mosio-pop min-w-40 rounded-lg border border-border-strong bg-surface-card p-1 font-sans text-xs text-text-primary shadow-[0_10px_15px_var(--color-effect-drop-shadow)] outline-none";
const item = "flex cursor-default items-center gap-2 rounded-md px-2 py-1.5 outline-none data-[highlighted]:bg-surface-hover data-[disabled]:opacity-40";

export interface MenuAction {
  id: string;
  label: string;
  hint?: string;
  icon?: ReactNode;
  disabled?: boolean;
  danger?: boolean;
}

/** `actions` may be a function: it is called when the menu opens, so the items reflect that moment (the playhead) */
export function ContextMenu({ children, actions, onAction }: { children: ReactElement; actions: MenuAction[] | (() => MenuAction[]); onAction: (id: string) => void }) {
  return (
    <BaseContextMenu.Root>
      <BaseContextMenu.Trigger render={children} />
      <BaseContextMenu.Portal>
        <BaseContextMenu.Positioner>
          <BaseContextMenu.Popup className={popup} data-testid="clip-context-menu">
            <MenuItems actions={actions} onAction={onAction} />
          </BaseContextMenu.Popup>
        </BaseContextMenu.Positioner>
      </BaseContextMenu.Portal>
    </BaseContextMenu.Root>
  );
}

/** rendered only while the popup is open */
function MenuItems({ actions, onAction }: { actions: MenuAction[] | (() => MenuAction[]); onAction: (id: string) => void }) {
  const list = typeof actions === "function" ? actions() : actions;
  return (
    <>
            {list.map((a) => (
              <BaseContextMenu.Item key={a.id} disabled={a.disabled} onClick={() => onAction(a.id)} className={cn(item, a.danger && "text-status-error")}>
                <span className="text-text-secondary">{a.icon}</span>
                <span className="flex-1">{a.label}</span>
                {a.hint && <span className="text-[11px] text-text-secondary">{a.hint}</span>}
              </BaseContextMenu.Item>
            ))}
    </>
  );
}

export function SelectMenu<T extends string | number>({ trigger, items, value, onSelect, side = "bottom" }: { trigger: ReactElement; items: { value: T; label: string }[]; value: T; onSelect: (v: T) => void; side?: "top" | "bottom" }) {
  return (
    <BaseMenu.Root>
      <BaseMenu.Trigger render={trigger} />
      <BaseMenu.Portal>
        <BaseMenu.Positioner side={side} sideOffset={6}>
          <BaseMenu.Popup className={cn(popup, "min-w-24")}>
            {items.map((it) => (
              <BaseMenu.Item key={String(it.value)} onClick={() => onSelect(it.value)} className={cn(item, it.value === value && "text-accent-blue-text")}>
                {it.label}
              </BaseMenu.Item>
            ))}
          </BaseMenu.Popup>
        </BaseMenu.Positioner>
      </BaseMenu.Portal>
    </BaseMenu.Root>
  );
}
