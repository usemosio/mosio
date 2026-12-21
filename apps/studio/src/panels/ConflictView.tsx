/**
 * Conflict view for `mosio merge`: one block per conflict with three panes (base, ours, theirs), an answer per conflict
 * (Ours, Theirs or a value typed here) and one Apply that submits every key. The Core does the merging and is all or
 * nothing, so this only collects answers: no file is written here and no conflict markers exist anywhere.
 * Clean changes the Core merged by itself sit in a collapsed list. Everything is a native control (radio, textarea,
 * details), so it works from the keyboard; nothing animates.
 */
import { useMemo, useState } from "react";
import { Button, Callout, Dialog, Tag, cn } from "@mosio/ui";
import { userMessage } from "../state/errors.ts";
import { stillUrl } from "../state/stills.ts";
import { useStudio, useStudioContext } from "../state/react.ts";
import {
  buildResolutions,
  conflictLabel,
  editChoice,
  editable,
  editStart,
  KIND_LABEL,
  showValue,
  type Conflict,
  type ConflictValue,
  type MergeDoc,
  type ResolutionInput,
} from "../state/merge.ts";

type Answer = { mode: "ours" | "theirs" } | { mode: "edit"; text: string; remove: boolean };

/** the answer for the host: a side, or a validated typed value (null while the typed value is not usable) */
function toChoice(c: Conflict, a: Answer | undefined): { choice: ResolutionInput["choice"] } | { error: string } | null {
  if (!a) return null;
  if (a.mode !== "edit") return { choice: a.mode };
  const r = editChoice(c.field, a.text, a.remove);
  return "error" in r ? { error: r.error } : { choice: r };
}

const isObj = (v: unknown): v is Record<string, unknown> => !!v && typeof v === "object" && !Array.isArray(v);

/** one value, in the shape its field has: text, element, file, list of ids or JSON */
function Value({ field, value }: { field: string; value: ConflictValue | undefined }) {
  if (value === undefined || value === null) return <span className="text-text-secondary italic">(absent)</span>;
  if (isObj(value) && typeof value.digest === "string") {
    return (
      <dl className="grid grid-cols-[auto_1fr] gap-x-2 gap-y-0.5 text-xs">
        <dt className="text-text-secondary">Digest</dt>
        <dd className="font-mono break-all">{value.digest}</dd>
        <dt className="text-text-secondary">Size</dt>
        <dd className="tabular-nums">{String(value.bytes)} bytes</dd>
      </dl>
    );
  }
  if (isObj(value) && ("tag" in value || "attrs" in value)) {
    const attrs = isObj(value.attrs) ? Object.entries(value.attrs) : [];
    return (
      <div className="flex flex-col gap-1 text-xs">
        <span className="font-mono text-text-primary">&lt;{String(value.tag ?? "?")}&gt;</span>
        {attrs.length > 0 && (
          <ul className="flex flex-col gap-0.5 text-text-secondary">
            {attrs.map(([k, v]) => (
              <li key={k} className="break-all">
                <span className="font-mono">{k}</span>={JSON.stringify(v)}
              </li>
            ))}
          </ul>
        )}
        {typeof value.text === "string" && value.text !== "" && <span className="whitespace-pre-wrap break-words">{value.text}</span>}
        {value.parent !== undefined && <span className="text-text-secondary">in {value.parent === null ? "the root" : String(value.parent)}</span>}
      </div>
    );
  }
  if (Array.isArray(value) && field === "order") {
    return value.length ? (
      <ol className="flex list-decimal flex-col pl-4 text-xs">
        {value.map((id, i) => (
          <li key={`${i}-${String(id)}`} className="font-mono break-all">
            {String(id)}
          </li>
        ))}
      </ol>
    ) : (
      <span className="text-text-secondary italic">(no siblings)</span>
    );
  }
  const text = showValue(value);
  return <pre className="m-0 font-mono text-xs leading-(--line-height-snug) break-words whitespace-pre-wrap">{text}</pre>;
}

/** a rendered still of the scene as one revision has it, on request (the Core renders from a copy of that revision) */
function Still({ file, revision, label }: { file: string; revision: string | undefined; label: string }) {
  const { controller } = useStudioContext();
  const scene = useStudio((s) => s.project?.snapshot?.scenes.find((x) => x.src === file) ?? null);
  const rate = useStudio((s) => s.project?.snapshot?.composition.rate ?? { num: 30, den: 1 });
  const [st, setSt] = useState<{ url?: string; error?: string; busy?: boolean }>({});
  if (!scene || !revision) return null;
  const run = async () => {
    setSt({ busy: true });
    try {
      const frame = Math.min(Math.floor(scene.frames / 2), Math.round((2 * rate.num) / rate.den));
      const f = await controller.handle!.preview.frame({ scene_id: scene.id, frame, revision_id: revision });
      setSt({ url: stillUrl(f) });
    } catch (e) {
      setSt({ error: userMessage(e) });
    }
  };
  return (
    <div className="mt-2 flex flex-col gap-1">
      {st.url ? (
        <img src={st.url} alt={`Scene ${scene.id}, ${label}`} className="w-full rounded-md border border-border-default" />
      ) : (
        <Button size="xs" variant="outline" disabled={st.busy} onClick={() => void run()} aria-label={`Show a still of scene ${scene.id}, ${label}`}>
          {st.busy ? "Rendering…" : "Show still"}
        </Button>
      )}
      {st.error && <span className="text-[11px] text-status-error">{st.error}</span>}
    </div>
  );
}

function Pane({ title, field, file, value, revision, tone }: { title: string; field: string; file: string; value: ConflictValue | undefined; revision?: string; tone?: "ours" | "theirs" }) {
  return (
    <section aria-label={title} className={cn("flex min-w-0 flex-col gap-1.5 rounded-lg border bg-surface-raised p-2", tone ? "border-border-strong" : "border-border-default")} data-testid={`pane-${title.toLowerCase()}`}>
      <h4 className="m-0 text-[11px] font-medium tracking-(--tracking-label) text-text-secondary uppercase">{title}</h4>
      <Value field={field} value={value} />
      {(field === "text" || field === "exists" || field === "element" || field.startsWith("style:") || field.startsWith("attr:") || field === "order" || field === "parent") && <Still file={file} revision={revision} label={title.toLowerCase()} />}
    </section>
  );
}

function ConflictBlock({ c, doc, answer, onAnswer, index }: { c: Conflict; doc: MergeDoc; answer: Answer | undefined; onAnswer: (a: Answer) => void; index: number }) {
  const name = `conflict-${index}`;
  const edit = editable(c.field);
  const checked = answer?.mode;
  const problem = answer?.mode === "edit" ? (toChoice(c, answer) as { error?: string } | null)?.error : undefined;
  return (
    <fieldset className="m-0 flex min-w-0 flex-col gap-2 rounded-xl border border-border-default bg-surface-card p-3" data-testid={`conflict-${c.key}`}>
      <legend className="flex max-w-full items-center gap-2 px-1 text-[13px] font-medium text-text-primary">
        <span className="min-w-0 truncate font-mono text-xs" title={conflictLabel(c)}>
          {conflictLabel(c)}
        </span>
        <Tag tone="neutral">{KIND_LABEL[c.kind] ?? c.kind}</Tag>
      </legend>
      {c.why && <p className="m-0 text-xs text-text-secondary">{c.why}</p>}
      <div className="grid grid-cols-1 gap-2 md:grid-cols-3">
        <Pane title="Base" field={c.field} file={c.file} value={c.base} revision={doc.base[0]} />
        <Pane title="Ours" field={c.field} file={c.file} value={c.ours} revision={doc.ours} tone="ours" />
        <Pane title="Theirs" field={c.field} file={c.file} value={c.theirs} revision={doc.theirs} tone="theirs" />
      </div>
      <div role="radiogroup" aria-label={`Your answer for ${conflictLabel(c)}`} className="flex flex-wrap items-center gap-x-4 gap-y-1 text-[13px]">
        {(["ours", "theirs"] as const).map((side) => (
          <label key={side} className="flex cursor-pointer items-center gap-1.5">
            <input type="radio" name={name} value={side} checked={checked === side} onChange={() => onAnswer({ mode: side })} className="accent-accent-blue" data-testid={`choose-${side}-${c.key}`} />
            {side === "ours" ? "Keep ours" : "Take theirs"}
          </label>
        ))}
        {edit && (
          <label className="flex cursor-pointer items-center gap-1.5">
            <input
              type="radio"
              name={name}
              value="edit"
              checked={checked === "edit"}
              onChange={() => onAnswer({ mode: "edit", text: answer?.mode === "edit" ? answer.text : editStart(c, "ours"), remove: false })}
              className="accent-accent-blue"
              data-testid={`choose-edit-${c.key}`}
            />
            Edit
          </label>
        )}
      </div>
      {answer?.mode === "edit" && edit && (
        <div className="flex flex-col gap-1">
          <label className="flex flex-col gap-1 text-xs text-text-secondary">
            {edit === "json" ? "Your value (JSON)" : "Your value"}
            <textarea
              rows={edit === "json" ? 3 : 2}
              value={answer.text}
              disabled={answer.remove}
              onChange={(e) => onAnswer({ ...answer, text: e.target.value })}
              aria-invalid={!!problem}
              className="w-full rounded-lg border border-border-default bg-surface-raised px-2.5 py-2 font-mono text-xs text-text-primary outline-none focus:border-accent-blue-edge disabled:opacity-(--opacity-disabled)"
              data-testid={`edit-value-${c.key}`}
            />
          </label>
          {edit === "string" && c.field !== "text" && (
            <label className="flex items-center gap-1.5 text-xs text-text-secondary">
              <input type="checkbox" checked={answer.remove} onChange={(e) => onAnswer({ ...answer, remove: e.target.checked })} className="accent-accent-blue" />
              Remove it instead
            </label>
          )}
          {problem && (
            <span role="alert" className="text-xs text-status-error">
              {problem}
            </span>
          )}
        </div>
      )}
    </fieldset>
  );
}

export interface ConflictViewProps {
  open: boolean;
  onClose: () => void;
  /** the take being merged into the current one */
  target: string;
  /** null while the first dry run is running */
  doc: MergeDoc | null;
  /** an error to show inline (a failed dry run, a refused merge) */
  error: string | null;
  /** submit every answer; resolves with the Core's document (conflict: still open), rejects with the error to show */
  onApply: (resolutions: ResolutionInput[]) => Promise<MergeDoc>;
}

export function ConflictView({ open, onClose, target, doc: first, error: firstError, onApply }: ConflictViewProps) {
  const [doc, setDoc] = useState<MergeDoc | null>(first);
  const [seen, setSeen] = useState(first);
  const [answers, setAnswers] = useState<Record<string, Answer | undefined>>({});
  const [error, setError] = useState<string | null>(firstError);
  const [busy, setBusy] = useState(false);
  // a new first document (another merge opened in the same dialog) starts over
  if (first !== seen) {
    setSeen(first);
    setDoc(first);
    setAnswers({});
    setError(firstError);
  }
  const conflicts = doc?.conflicts ?? [];
  const choices = useMemo(() => {
    const map: Record<string, ResolutionInput["choice"] | undefined> = {};
    let bad = 0;
    for (const c of conflicts) {
      const r = toChoice(c, answers[c.key]);
      if (r && "choice" in r) map[c.key] = r.choice;
      else if (r) bad++;
    }
    return { map, bad };
  }, [conflicts, answers]);
  const resolutions = buildResolutions(conflicts, choices.map);
  const answered = conflicts.filter((c) => choices.map[c.key]).length;
  const all = (side: "ours" | "theirs") => setAnswers(Object.fromEntries(conflicts.map((c) => [c.key, { mode: side } as Answer])));
  const apply = async () => {
    if (!resolutions) return;
    setBusy(true);
    setError(null);
    try {
      const next = await onApply(resolutions);
      if (next.merge === "conflict") {
        // answers that no longer apply are dropped; the new conflicts need theirs
        const keys = new Set(next.conflicts.map((c) => c.key));
        setAnswers((a) => Object.fromEntries(Object.entries(a).filter(([k]) => keys.has(k))));
        setDoc(next);
        setError(`${next.conflicts.length} conflict${next.conflicts.length === 1 ? " is" : "s are"} still open. Nothing was merged.`);
      }
    } catch (e) {
      setError(userMessage(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <Dialog
      open={open}
      onOpenChange={(o) => !o && !busy && onClose()}
      testId="conflict-view"
      title={`Merge “${target}” into this take`}
      className="top-[5%] w-[min(1120px,calc(100vw-32px))]"
      description={doc ? (conflicts.length ? `${conflicts.length} change${conflicts.length === 1 ? "" : "s"} conflict. Choose what to keep for each; nothing is merged until you apply.` : "Nothing conflicts.") : error ? "The merge could not start." : "Checking the merge…"}
      footer={
        <>
          <span className="mr-auto text-xs text-text-secondary tabular-nums" data-testid="conflict-progress" aria-live="polite">
            {conflicts.length ? `${answered} of ${conflicts.length} answered` : ""}
          </span>
          <Button size="md" variant="ghost" onClick={onClose} disabled={busy} data-testid="conflict-cancel">
            Cancel
          </Button>
          <Button size="md" variant="primary" onClick={() => void apply()} disabled={!resolutions || busy || choices.bad > 0} data-testid="conflict-apply">
            {busy ? "Merging…" : "Apply merge"}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-3">
        {error && (
          <Callout tone="error" testId="conflict-error">
            {error}
          </Callout>
        )}
        {doc && conflicts.length > 0 && (
          <div className="flex flex-wrap items-center gap-2" role="group" aria-label="Answer every conflict at once">
            <Button size="sm" variant="outline" onClick={() => all("ours")} data-testid="resolve-all-ours">
              Resolve all: keep ours
            </Button>
            <Button size="sm" variant="outline" onClick={() => all("theirs")} data-testid="resolve-all-theirs">
              Resolve all: take theirs
            </Button>
            <span className="text-xs text-text-secondary">You can still change any one below.</span>
          </div>
        )}
        {doc?.fallback.length ? (
          <Callout tone="info" testId="conflict-fallback">
            Merged line by line (no element ids to compare): {doc.fallback.join(", ")}
          </Callout>
        ) : null}
        {doc && conflicts.map((c, i) => <ConflictBlock key={c.key} c={c} doc={doc} index={i} answer={answers[c.key]} onAnswer={(a) => setAnswers((m) => ({ ...m, [c.key]: a }))} />)}
        {doc && doc.clean.length > 0 && (
          <details className="rounded-xl border border-border-default bg-surface-card px-3 py-2" data-testid="clean-merges">
            <summary className="cursor-pointer text-[13px] text-text-primary outline-none focus-visible:ring-2 focus-visible:ring-accent-blue-edge">
              {doc.clean.length} change{doc.clean.length === 1 ? "" : "s"} merged without conflict
            </summary>
            <ul className="mt-2 flex flex-col gap-1 text-xs">
              {doc.clean.map((m) => (
                <li key={`${m.file}#${m.id}.${m.field}`} className="flex items-center gap-2">
                  <span className="min-w-0 flex-1 truncate font-mono" title={`${m.file} ${m.id} ${m.field}`}>
                    {m.id ? `${m.file} · ${m.id}` : m.file} · {m.field}
                  </span>
                  <Tag tone="neutral">{m.from === "both" ? "same on both sides" : `from ${m.from}`}</Tag>
                </li>
              ))}
            </ul>
          </details>
        )}
      </div>
    </Dialog>
  );
}
