/**
 * Takes (named lines of work in the project) with a "Merge take" action on each take that is not the current one.
 * A clean merge is applied at once and the project refreshes; conflicts open the conflict view, which collects one
 * answer per conflict and applies them together. Hidden while the project has a single take (or the host cannot list
 * takes), so a project that never branched sees nothing new. The Core does all the merging.
 */
import { useEffect, useState } from "react";
import { Tag } from "@mosio/ui";
import { ArrowsChevronDown, ArrowsChevronRight } from "@mosio/ui/icons";
import { userMessage } from "../state/errors.ts";
import { useStudio, useStudioContext } from "../state/react.ts";
import type { MergeDoc, ResolutionInput, TakesView } from "../state/merge.ts";
import { ConflictView } from "./ConflictView.tsx";

interface Flow {
  target: string;
  doc: MergeDoc | null;
  error: string | null;
}

export function TakesSection() {
  const { controller } = useStudioContext();
  const head = useStudio((s) => s.project?.snapshot?.revision_id ?? null);
  const kind = useStudio((s) => s.connection.kind);
  const [view, setView] = useState<TakesView | null>(null);
  const [open, setOpen] = useState(true);
  const [flow, setFlow] = useState<Flow | null>(null);
  const [busy, setBusy] = useState<string | null>(null);

  useEffect(() => {
    if (kind === "mock" || !head) return setView(null);
    let alive = true;
    controller.takes().then(
      (v) => alive && setView(v),
      () => alive && setView(null), // a project with no revision store yet, or a host without takes: nothing to list
    );
    return () => {
      alive = false;
    };
  }, [controller, head, kind]);

  if (!view || view.takes.length < 2) return flow ? <ConflictHost flow={flow} onClose={() => setFlow(null)} /> : null;

  const start = async (target: string) => {
    setBusy(target);
    try {
      const doc = await controller.mergePreview(target);
      if (doc.merge === "conflict") return setFlow({ target, doc, error: null });
      // nothing to decide: merge it
      await controller.mergeTake(target);
    } catch (e) {
      // a dirty tree, an unrelated take...: shown in the dialog next to what to do about it
      setFlow({ target, doc: null, error: userMessage(e) });
    } finally {
      setBusy(null);
    }
  };

  return (
    <>
      <div className="flex flex-col pb-1.5" data-testid="nav-takes">
        <div className="group flex h-8 items-center gap-2 px-2 text-text-secondary">
          <button type="button" onClick={() => setOpen((o) => !o)} aria-expanded={open} className="flex h-full min-w-0 flex-1 items-center gap-1.5 rounded-sm text-left text-[11px] font-medium tracking-(--tracking-label) uppercase outline-none hover:text-text-primary focus-visible:ring-2 focus-visible:ring-accent-blue-edge">
            {open ? <ArrowsChevronDown size={12} /> : <ArrowsChevronRight size={12} />}
            <span className="truncate">Takes</span>
          </button>
          <span className="text-xs tabular-nums">{view.takes.length}</span>
        </div>
        {open && (
          <ul aria-label="Takes" className="m-0 flex list-none flex-col p-0 px-1.5">
            {view.takes.map((t) => (
              <li key={t.name} className="flex h-8 items-center gap-2 rounded-md px-2" data-testid={`take-${t.name}`} aria-current={t.current || undefined}>
                <span className="min-w-0 flex-1 truncate text-[13px] text-text-primary" title={t.title ?? t.name}>
                  {t.name}
                </span>
                {t.current ? (
                  <Tag tone="neutral">current</Tag>
                ) : (
                  <button
                    type="button"
                    disabled={busy !== null}
                    onClick={() => void start(t.name)}
                    aria-label={`Merge take ${t.name} into ${view.current ?? "the current take"}`}
                    className="h-6 rounded-md border border-border-strong px-2 text-[11px] text-text-primary outline-none hover:bg-surface-hover focus-visible:ring-2 focus-visible:ring-accent-blue-edge disabled:opacity-(--opacity-disabled)"
                    data-testid={`merge-take-${t.name}`}
                  >
                    {busy === t.name ? "Checking…" : "Merge take"}
                  </button>
                )}
              </li>
            ))}
          </ul>
        )}
      </div>
      {flow && <ConflictHost flow={flow} onClose={() => setFlow(null)} />}
    </>
  );
}

/** the dialog around one merge: submits the answers through the controller and closes when the project merged */
function ConflictHost({ flow, onClose }: { flow: Flow; onClose: () => void }) {
  const { controller } = useStudioContext();
  const apply = async (resolutions: ResolutionInput[]) => {
    const doc = await controller.mergeTake(flow.target, resolutions);
    if (doc.merge !== "conflict") onClose();
    return doc;
  };
  return <ConflictView open onClose={onClose} target={flow.target} doc={flow.doc} error={flow.error} onApply={apply} />;
}
