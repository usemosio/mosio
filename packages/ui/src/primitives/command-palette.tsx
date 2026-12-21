/**
 * CommandPalette (Wonder `Overlay/CommandPalette` + `CommandItem`): 560 px, search row, grouped 32 px rows with icon,
 * label and hint, key-hint footer. Filtering and keyboard navigation: cmdk; modal shell: Base UI Dialog.
 */
import { Dialog as BaseDialog } from "@base-ui/react/dialog";
import { Command } from "cmdk";
import type { ReactNode } from "react";
import { ActionsSearch } from "../generated/icons.tsx";

export interface CommandEntry {
  id: string;
  label: string;
  hint?: string;
  shortcut?: string;
  icon?: ReactNode;
  keywords?: string[];
  disabled?: boolean;
  run: () => void;
}

export interface CommandGroup {
  heading: string;
  items: CommandEntry[];
}

export function CommandPalette({ open, onOpenChange, groups, placeholder = "Search or run a command" }: { open: boolean; onOpenChange: (open: boolean) => void; groups: CommandGroup[]; placeholder?: string }) {
  const run = (c: CommandEntry) => {
    if (c.disabled) return;
    onOpenChange(false);
    // after the dialog closed and returned focus, so commands that open another dialog keep it
    setTimeout(c.run, 0);
  };
  return (
    <BaseDialog.Root open={open} onOpenChange={(o) => onOpenChange(o)}>
      <BaseDialog.Portal>
        <BaseDialog.Backdrop className="fixed inset-0 z-40 bg-black/40" />
        <BaseDialog.Popup data-testid="command-palette" aria-label="Command palette" className="fixed left-1/2 top-[14%] z-50 w-[560px] max-w-[calc(100vw-32px)] -translate-x-1/2 overflow-clip rounded-xl border border-border-strong bg-surface-card font-sans shadow-(--shadow-overlay) outline-none">
          <Command label="Command palette" loop className="flex flex-col">
            <div className="flex h-(--layout-panel-header) items-center gap-2 border-b border-border-default px-3">
              <ActionsSearch size={14} className="shrink-0 text-text-secondary" />
              <Command.Input autoFocus data-testid="command-input" placeholder={placeholder} className="h-full flex-1 bg-transparent text-[13px] text-text-primary outline-none placeholder:text-text-secondary" />
              <kbd className="rounded-sm border border-border-default px-1.5 text-[11px] text-text-secondary">Esc</kbd>
            </div>
            <Command.List className="max-h-[360px] overflow-y-auto p-1.5">
              <Command.Empty className="px-2 py-3 text-xs text-text-secondary">No matching command</Command.Empty>
              {groups.filter((g) => g.items.length).map((g) => (
                <Command.Group key={g.heading} heading={g.heading} className="[&_[cmdk-group-heading]]:px-2 [&_[cmdk-group-heading]]:pb-1 [&_[cmdk-group-heading]]:pt-2 [&_[cmdk-group-heading]]:text-[11px] [&_[cmdk-group-heading]]:font-medium [&_[cmdk-group-heading]]:uppercase [&_[cmdk-group-heading]]:tracking-(--tracking-label) [&_[cmdk-group-heading]]:text-text-secondary">
                  {g.items.map((c) => (
                    <Command.Item
                      key={c.id}
                      value={`${g.heading} ${c.label} ${c.id}`}
                      keywords={c.keywords}
                      disabled={c.disabled}
                      onSelect={() => run(c)}
                      data-testid={`command-${c.id}`}
                      className="flex h-(--control-lg) cursor-default items-center gap-2.5 rounded-md px-2 text-[13px] text-text-primary outline-none data-[selected=true]:bg-surface-hover data-[disabled=true]:opacity-(--opacity-disabled)"
                    >
                      <span className="flex size-[13px] shrink-0 items-center justify-center text-text-secondary">{c.icon}</span>
                      <span className="flex-1 truncate">{c.label}</span>
                      {c.hint && <span className="whitespace-nowrap text-[11px] text-text-secondary">{c.hint}</span>}
                      {c.shortcut && <kbd className="rounded-sm border border-border-default px-1.5 text-[11px] text-text-secondary">{c.shortcut}</kbd>}
                    </Command.Item>
                  ))}
                </Command.Group>
              ))}
            </Command.List>
            <div className="flex h-(--control-lg) items-center gap-3 border-t border-border-default px-3 text-[11px] text-text-secondary">
              <span>↑↓ to move</span>
              <span>Enter to run</span>
              <span>Esc to close</span>
            </div>
          </Command>
        </BaseDialog.Popup>
      </BaseDialog.Portal>
    </BaseDialog.Root>
  );
}
