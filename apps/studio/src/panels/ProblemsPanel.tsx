/** Problems: every `mosio check` finding of the project (errors first) with file:line and the computed fix; a click jumps to the line. */
import { Button, Callout, CountBadge, Dot, PanelHeader } from "@mosio/ui";
import { StatusAlertTriangle } from "@mosio/ui/icons";
import { useCodeSession, useCodeState } from "../code/useCode.ts";
import { useStudio } from "../state/react.ts";

export function ProblemsPanel() {
  const s = useCodeSession();
  const st = useCodeState(s);
  const hasProject = useStudio((x) => !!x.project?.snapshot);
  return (
    <div className="flex h-full min-h-0 flex-col border-l border-t border-border-default bg-surface-raised font-sans" data-testid="panel-problems">
      <PanelHeader
        icon={<StatusAlertTriangle size={14} className="text-text-secondary" />}
        title="Problems"
        meta={st.problems.length > 0 ? <CountBadge count={st.problems.length} /> : undefined}
        actions={
          <Button variant="outline" size="md" disabled={!hasProject || st.checking} data-testid="problems-check" onClick={() => void s.check()}>
            {st.checking ? "Checking…" : "Run check"}
          </Button>
        }
      />
      <div className="flex min-h-0 flex-1 flex-col gap-1 overflow-y-auto p-2" data-testid="problems-list">
        {st.checkError && <Callout tone="error">{st.checkError}</Callout>}
        {!st.checkError && st.problems.length === 0 && <p className="p-1.5 text-xs text-text-secondary">{st.checking ? "Checking…" : "No problems. The check runs after every save."}</p>}
        {st.problems.map((p, i) => (
          <button
            key={`${p.code}:${p.file}:${p.line}:${i}`}
            type="button"
            data-testid="problem-row"
            data-code={p.code}
            data-file={p.file ?? ""}
            data-line={p.line ?? ""}
            data-severity={p.severity}
            disabled={!p.file}
            onClick={() => void s.goto(p)}
            className="flex flex-col gap-0.5 rounded-md border border-border-default px-2.5 py-2 text-left outline-none hover:bg-surface-hover focus-visible:ring-2 focus-visible:ring-accent-blue-edge disabled:cursor-default"
          >
            <span className="flex items-center gap-2 text-xs">
              <Dot tone={p.severity === "error" ? "error" : p.severity === "warning" ? "warning" : "info"} />
              <span className="font-medium text-text-primary">{p.code}</span>
              {p.file && <span className="ml-auto truncate text-text-secondary">{p.line !== null ? `${p.file}:${p.line}` : p.file}</span>}
            </span>
            <span className="text-xs text-text-primary">{p.message}</span>
            {p.fix && <span className="text-xs text-text-secondary">Fix: {p.fix}</span>}
          </button>
        ))}
      </div>
    </div>
  );
}
