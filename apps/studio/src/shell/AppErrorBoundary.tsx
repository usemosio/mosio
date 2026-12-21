/**
 * Last line of defence: an error that escapes every panel would leave a blank page. Show what broke instead, with Copy
 * (to send it) and Reload (to keep working).
 */
import { Component, type ErrorInfo, type ReactNode } from "react";
import { openFeedback, reportError, telemetryOn } from "../telemetry.ts";

export class AppErrorBoundary extends Component<{ children: ReactNode }, { error: Error | null; info: string }> {
  state = { error: null as Error | null, info: "" };
  static getDerivedStateFromError(error: Error) {
    return { error };
  }
  componentDidCatch(error: Error, info: ErrorInfo) {
    this.setState({ info: info.componentStack ?? "" });
    console.error("[studio] unhandled UI error", error, info.componentStack);
    reportError(error, { where: "crash", detail: info.componentStack ?? "" });
  }
  render() {
    const { error, info } = this.state;
    if (!error) return this.props.children;
    const text = `${error.name}: ${error.message}\n${error.stack ?? ""}\n${info}`;
    return (
      <div className="flex h-screen items-center justify-center bg-surface-ground p-8 font-sans" data-testid="app-error">
        <div className="flex w-full max-w-[640px] flex-col gap-3 rounded-xl border border-status-error bg-surface-card p-5">
          <span className="text-sm font-semibold text-text-primary">The Studio hit an error and stopped drawing this page.</span>
          <span className="text-xs text-text-secondary">Your project is safe (every edit is a revision). Reload to keep working; tell us what you were doing if you can.</span>
          <pre className="max-h-64 overflow-auto rounded-md bg-surface-ground p-2.5 font-mono text-[11px] leading-snug whitespace-pre-wrap text-text-primary select-text">{text}</pre>
          <div className="flex gap-2">
            <button type="button" className="h-8 rounded-md bg-accent-blue px-3 text-xs font-medium text-text-on-accent outline-none focus-visible:ring-2 focus-visible:ring-accent-blue-edge" onClick={() => location.reload()}>
              Reload
            </button>
            <button type="button" className="h-8 rounded-md border border-border-strong px-3 text-xs text-text-primary outline-none focus-visible:ring-2 focus-visible:ring-accent-blue-edge" onClick={() => void navigator.clipboard?.writeText(text).catch(() => {})}>
              Copy details
            </button>
            {telemetryOn() && (
              <button type="button" data-testid="app-error-feedback" className="h-8 rounded-md border border-border-strong px-3 text-xs text-text-primary outline-none focus-visible:ring-2 focus-visible:ring-accent-blue-edge" onClick={() => void openFeedback()}>
                Send feedback
              </button>
            )}
          </div>
        </div>
      </div>
    );
  }
}
