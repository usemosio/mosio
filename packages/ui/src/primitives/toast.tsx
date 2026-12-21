/**
 * Toasts (Wonder `Overlay/Toast`): a tiny framework-free queue + a viewport. Kept local instead of Base UI Toast
 * because the Studio raises toasts from non-React code (the state controller).
 */
import { useEffect, useSyncExternalStore, type ReactNode } from "react";
import { cn } from "../cn.ts";
import { ActionsX, StatusAlertTriangle, StatusCheckCircle, StatusInfo, StatusXCircle } from "../generated/icons.tsx";
import type { Tone } from "./feedback.tsx";

export interface ToastItem {
  id: string;
  tone: Exclude<Tone, "neutral">;
  message: ReactNode;
  action?: { label: string; run: () => void };
  /** what Copy puts on the clipboard for an error (the full technical detail behind a short human message) */
  copyText?: string;
  timeoutMs: number;
}

/**
 * Timing: info/success/warning stay 4 s (6 s with an action); errors stay until dismissed, so a failure is never
 * missed. Timers pause while the stack is hovered or focused and while the tab is hidden, then resume with what was left.
 */
export class ToastQueue {
  private items: ToastItem[] = [];
  private timers = new Map<string, { left: number; started: number; handle: ReturnType<typeof setTimeout> | null }>();
  private holds = new Set<string>();
  private subs = new Set<() => void>();
  private seq = 0;
  get = () => this.items;
  subscribe = (fn: () => void) => {
    this.subs.add(fn);
    return () => void this.subs.delete(fn);
  };
  private emit() {
    this.subs.forEach((f) => f());
  }
  show(t: Omit<ToastItem, "id" | "timeoutMs"> & { timeoutMs?: number }): string {
    const id = `t${++this.seq}`;
    const timeoutMs = t.timeoutMs ?? (t.tone === "error" ? 0 : t.action ? 6000 : 4000);
    const item: ToastItem = { ...t, timeoutMs, id };
    const dropped = this.items.slice(0, -3);
    this.items = [...this.items.slice(-3), item];
    for (const d of dropped) this.clear(d.id);
    if (timeoutMs > 0) {
      this.timers.set(id, { left: timeoutMs, started: Date.now(), handle: null });
      if (this.holds.size === 0) this.run(id);
    }
    this.emit();
    return id;
  }
  dismiss(id: string) {
    const next = this.items.filter((t) => t.id !== id);
    if (next.length === this.items.length) return;
    this.items = next;
    this.clear(id);
    this.emit();
  }
  /** pause every timer for a reason (hover, focus, hidden tab); timers resume when no reason is left */
  hold(reason: string) {
    if (this.holds.has(reason)) return;
    this.holds.add(reason);
    if (this.holds.size > 1) return;
    for (const [, t] of this.timers) {
      if (t.handle === null) continue;
      clearTimeout(t.handle);
      t.handle = null;
      t.left -= Date.now() - t.started;
    }
  }
  release(reason: string) {
    if (!this.holds.delete(reason) || this.holds.size > 0) return;
    for (const id of this.timers.keys()) this.run(id);
  }
  private run(id: string) {
    const t = this.timers.get(id);
    if (!t || t.handle !== null) return;
    t.started = Date.now();
    t.handle = setTimeout(() => this.dismiss(id), Math.max(0, t.left));
  }
  private clear(id: string) {
    const t = this.timers.get(id);
    if (t?.handle) clearTimeout(t.handle);
    this.timers.delete(id);
  }
}

const ICON = { success: StatusCheckCircle, error: StatusXCircle, warning: StatusAlertTriangle, info: StatusInfo } as const;
const COLOR = { success: "text-status-success", error: "text-status-error", warning: "text-status-warning", info: "text-status-info" } as const;

export function ToastViewport({ queue, className, label = "Notifications", dismissLabel = "Dismiss" }: { queue: ToastQueue; className?: string; label?: string; dismissLabel?: string }) {
  const items = useSyncExternalStore(queue.subscribe, queue.get, queue.get);
  useEffect(() => {
    const vis = () => (document.hidden ? queue.hold("hidden") : queue.release("hidden"));
    vis();
    document.addEventListener("visibilitychange", vis);
    return () => document.removeEventListener("visibilitychange", vis);
  }, [queue]);
  return (
    <div
      role="region"
      aria-label={label}
      onPointerEnter={(e) => e.pointerType === "mouse" && queue.hold("hover")}
      onPointerLeave={() => queue.release("hover")}
      onFocus={() => queue.hold("focus")}
      onBlur={(e) => !e.currentTarget.contains(e.relatedTarget as Node | null) && queue.release("focus")}
      className={cn("pointer-events-none fixed bottom-4 right-4 z-50 flex w-[340px] flex-col gap-2", className)}
    >
      {items.map((t) => {
        const I = ICON[t.tone];
        return (
          <div key={t.id} role={t.tone === "error" ? "alert" : "status"} data-testid="toast" data-tone={t.tone} className="pointer-events-auto flex items-center gap-2.5 rounded-lg border border-border-strong bg-surface-card px-3 py-2.5 font-sans shadow-(--shadow-overlay)">
            <I size={14} className={cn("shrink-0", COLOR[t.tone])} />
            <span className="min-w-0 flex-1 text-[13px] break-words text-text-primary select-text">{t.message}</span>
            {t.tone === "error" && (typeof t.message === "string" || t.copyText) && (
              <button type="button" className="whitespace-nowrap rounded-sm text-xs text-text-secondary outline-none hover:text-text-primary focus-visible:ring-2 focus-visible:ring-accent-blue-edge" onClick={() => void navigator.clipboard?.writeText(t.copyText ?? (t.message as string)).catch(() => {})}>
                Copy
              </button>
            )}
            {t.action && (
              <button type="button" className="whitespace-nowrap rounded-sm text-xs font-medium text-accent-blue-text outline-none hover:underline focus-visible:ring-2 focus-visible:ring-accent-blue-edge" onClick={() => { t.action!.run(); queue.dismiss(t.id); }}>
                {t.action.label}
              </button>
            )}
            <button type="button" aria-label={dismissLabel} className="shrink-0 rounded-sm text-text-secondary outline-none hover:text-text-primary focus-visible:ring-2 focus-visible:ring-accent-blue-edge" onClick={() => queue.dismiss(t.id)}>
              <ActionsX size={12} />
            </button>
          </div>
        );
      })}
    </div>
  );
}
