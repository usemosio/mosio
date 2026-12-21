import { Component, type ErrorInfo, type ReactNode } from "react";
import { Button, Callout } from "@mosio/ui";

/**
 * Error boundary for a production slot. Slot content is fed by data from untrusted compositions (e.g. the 3D
 * inspector reads the live stage); a render error must stay inside the slot instead of unmounting the Studio tree.
 */
export class SlotBoundary extends Component<{ name: string; resetKey?: unknown; children: ReactNode }, { error: Error | null }> {
  state: { error: Error | null } = { error: null };
  static getDerivedStateFromError(error: Error) {
    return { error };
  }
  componentDidCatch(error: Error, info: ErrorInfo) {
    console.warn(`[studio] ${this.props.name} slot failed`, error, info.componentStack);
  }
  componentDidUpdate(prev: { resetKey?: unknown }) {
    if (this.state.error && prev.resetKey !== this.props.resetKey) this.setState({ error: null });
  }
  render() {
    if (!this.state.error) return this.props.children;
    return (
      <div className="flex flex-col gap-3 p-3.5" data-testid={`slot-error-${this.props.name}`}>
        <Callout tone="error">
          The {this.props.name} panel stopped: {String(this.state.error.message).slice(0, 200)}
        </Callout>
        <Button variant="outline" size="sm" onClick={() => this.setState({ error: null })}>
          Retry
        </Button>
      </div>
    );
  }
}
