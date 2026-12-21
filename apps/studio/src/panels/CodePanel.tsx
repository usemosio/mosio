/**
 * Code panel: the human editing surface for scene source. Opens scenes/*.html and shared CSS/JS in tabs
 * (CodeMirror 6), saves through the Core as a revision (never a browser file write), reloads the Player at the current
 * frame and shows `mosio check` findings inline. Studio edits code and params only; there is no visual animation editor.
 */
import { useEffect } from "react";
import { Button, Callout, IconButton, PanelHeader, Tabs, Tag, cn } from "@mosio/ui";
import { ActionsX, MediaCode } from "@mosio/ui/icons";
import type { FileEntryData } from "@mosio/protocol";
import { CodeEditor } from "../code/CodeEditor.tsx";
import { countsByFile } from "../code/diagnostics.ts";
import { useCodeSession, useCodeState } from "../code/useCode.ts";
import { useStudio } from "../state/react.ts";

const GROUPS: { role: FileEntryData["role"][]; title: string }[] = [
  { role: ["scene"], title: "Scenes" },
  { role: ["shared", "style", "script"], title: "Shared" },
];
const base = (p: string) => p.split("/").pop() ?? p;

export function CodePanel() {
  const s = useCodeSession();
  const st = useCodeState(s);
  const hasProject = useStudio((x) => !!x.project?.snapshot);
  const active = st.active ? st.buffers[st.active] : null;
  const dirty = st.active ? s.isDirty(st.active) : false;
  const counts = countsByFile(st.problems);
  const failure = st.failure && st.failure.path === st.active ? st.failure : null;

  // first open: show the first scene so the panel is never an empty box
  useEffect(() => {
    if (st.files && st.files.length > 0 && st.tabs.length === 0) void s.open(st.files.find((f) => f.role === "scene")?.path ?? st.files[0]!.path);
  }, [st.files, st.tabs.length, s]);

  return (
    <div className="flex h-full min-h-0 flex-col border-l border-border-default bg-surface-raised font-sans" data-testid="panel-code">
      <PanelHeader
        icon={<MediaCode size={14} className="text-text-secondary" />}
        title="Code"
        meta={active ? <Tag tone={dirty ? "warning" : "success"} testId="code-status">{st.saving === st.active ? "Saving…" : dirty ? "Unsaved" : "Saved"}</Tag> : undefined}
        actions={
          <Button variant="primary" size="md" disabled={!dirty || st.saving !== null} data-testid="code-save" onClick={() => st.active && void s.save(st.active)}>
            Save
          </Button>
        }
      />
      {!hasProject ? (
        <p className="p-3.5 text-xs text-text-secondary">Open a project to edit its scenes.</p>
      ) : (
        <div className="flex min-h-0 flex-1">
          <nav className="flex w-44 shrink-0 flex-col gap-3 overflow-y-auto border-r border-border-default p-2" aria-label="Project files" data-testid="code-files">
            {st.listError && <Callout tone="error">{st.listError}</Callout>}
            {st.files?.length === 0 && !st.listError && <p className="px-1 text-xs text-text-secondary">No editable files</p>}
            {GROUPS.map((g) => {
              const files = (st.files ?? []).filter((f) => g.role.includes(f.role));
              return files.length === 0 ? null : (
                <div key={g.title} className="flex flex-col gap-0.5">
                  <span className="px-1 pb-1 text-[11px] font-medium uppercase tracking-(--tracking-label) text-text-secondary">{g.title}</span>
                  {files.map((f) => {
                    const c = counts.get(f.path);
                    return (
                      <button
                        key={f.path}
                        type="button"
                        title={f.path}
                        data-testid={`file-${f.path}`}
                        onClick={() => void s.open(f.path)}
                        className={cn("flex items-center gap-1.5 rounded-md px-1.5 py-1 text-left text-xs text-text-secondary outline-none hover:bg-surface-hover hover:text-text-primary focus-visible:ring-2 focus-visible:ring-accent-blue-edge", st.active === f.path && "bg-surface-hover text-text-primary")}
                      >
                        <span className="min-w-0 flex-1 truncate">{base(f.path)}</span>
                        {c && c.errors + c.warnings > 0 && <span className={c.errors ? "text-status-error" : "text-status-warning"}>{c.errors + c.warnings}</span>}
                      </button>
                    );
                  })}
                </div>
              );
            })}
          </nav>
          <div className="flex min-h-0 min-w-0 flex-1 flex-col">
            {st.tabs.length > 0 && (
              <Tabs
                value={st.active ?? st.tabs[0]!}
                onValueChange={(v) => s.activate(v)}
                items={st.tabs.map((p) => ({ value: p, label: <span title={p}>{base(p)}{s.isDirty(p) ? " •" : ""}</span> }))}
                end={st.active ? <IconButton aria-label="Close tab" icon={<ActionsX size={13} />} onClick={() => void s.close(st.active!)} /> : undefined}
              />
            )}
            {failure && (
              <Callout tone="error" className="m-2" testId="code-failure">
                <span className="flex flex-col gap-2">
                  <span>
                    {failure.conflict
                      ? `${failure.path} was not saved: the project changed since you opened it (another edit or an agent revision). Your text is still here.`
                      : `Save failed (${failure.code}): ${failure.message}`}
                  </span>
                  {failure.conflict && (
                    <Button variant="outline" size="sm" data-testid="code-reload" onClick={() => void s.reload(failure.path)}>
                      Reload from project (discards my edit)
                    </Button>
                  )}
                </span>
              </Callout>
            )}
            <div className="min-h-0 flex-1" data-testid="code-area">
              {st.active && active?.state === "ready" ? (
                <CodeEditor key="editor" path={st.active} text={active.text} problems={st.problems} reveal={st.reveal} onChange={(p, t) => s.edit(p, t)} onSave={(p) => void s.save(p)} />
              ) : st.active && active?.state === "error" ? (
                <Callout tone="error" className="m-2">{active.error}</Callout>
              ) : (
                <p className="p-3.5 text-xs text-text-secondary">{st.active ? "Loading…" : "Choose a file to edit."}</p>
              )}
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
