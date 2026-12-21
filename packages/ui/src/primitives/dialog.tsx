/** Dialog (Wonder `Overlay/Dialog`): 440 px card, 14 px/600 title, 13 px body, footer actions, scrim. Base UI Dialog. */
import { Dialog as BaseDialog } from "@base-ui/react/dialog";
import type { ReactNode } from "react";
import { cn } from "../cn.ts";
import { ActionsX } from "../generated/icons.tsx";

export function Dialog({ open, onOpenChange, title, description, children, footer, className, testId }: { open: boolean; onOpenChange: (open: boolean) => void; title: ReactNode; description?: ReactNode; children?: ReactNode; footer?: ReactNode; className?: string; testId?: string }) {
  return (
    <BaseDialog.Root open={open} onOpenChange={(o) => onOpenChange(o)}>
      <BaseDialog.Portal>
        <BaseDialog.Backdrop className="mosio-scrim fixed inset-0 z-40 bg-black/50" />
        <BaseDialog.Popup data-testid={testId} className={cn("mosio-modal fixed left-1/2 top-[18%] z-50 flex w-[440px] max-h-[84vh] max-w-[calc(100vw-32px)] -translate-x-1/2 flex-col overflow-clip rounded-xl border border-border-strong bg-surface-card font-sans shadow-(--shadow-overlay) outline-none", className)}>
          <div className="flex shrink-0 items-start gap-3 px-4 pb-2 pt-4">
            <BaseDialog.Title className="flex-1 text-sm font-semibold text-text-primary">{title}</BaseDialog.Title>
            <BaseDialog.Close aria-label="Close" className="rounded-md text-text-secondary outline-none hover:text-text-primary focus-visible:ring-2 focus-visible:ring-accent-blue-edge">
              <ActionsX size={14} />
            </BaseDialog.Close>
          </div>
          {description && <BaseDialog.Description className="shrink-0 px-4 pb-4 text-[13px] leading-(--line-height-body) text-text-secondary">{description}</BaseDialog.Description>}
          {/* the body scrolls; title and footer stay put */}
          {children && <div className="min-h-0 flex-1 overflow-y-auto px-4 pb-4">{children}</div>}
          {footer && <div className="flex shrink-0 items-center justify-end gap-2 border-t border-border-default px-4 py-3">{footer}</div>}
        </BaseDialog.Popup>
      </BaseDialog.Portal>
    </BaseDialog.Root>
  );
}
