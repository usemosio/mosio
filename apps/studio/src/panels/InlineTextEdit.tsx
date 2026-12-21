/**
 * Edit a text element in place, on the Player: double-click it (or "Edit text" above the selection), type, Enter
 * saves through the Core's text edit, Escape cancels, Shift+Enter is a new line. Only for elements the Core can find
 * (an element id) on a runtime that edits text; anything else keeps the inspector's explanation.
 */
import { useEffect, useRef, useState } from "react";
import { cn } from "@mosio/ui";
import type { TextRunsView } from "../state/controller.ts";
import { rectToStage } from "@mosio/player";
import { useMosioPlayer, useViewport } from "@mosio/player-react";
import { useStudio, useStudioContext } from "../state/react.ts";
import { humanError } from "../state/errors.ts";

export function InlineTextEdit() {
  const { controller, toasts } = useStudioContext();
  const p = useMosioPlayer();
  const vp = useViewport();
  const sel = useStudio((s) => s.selection);
  const canEdit = useStudio((s) => s.connection.capabilities?.features["edit.text"]?.supported === true);
  const editable = canEdit && !!sel?.elementId && sel.text !== null && !!sel.rect;
  const [draft, setDraft] = useState<string | null>(null);
  // text with inline children (a highlighted word): one field per run, the children kept; null = plain text
  const [runs, setRuns] = useState<TextRunsView | null>(null);
  const [runDraft, setRunDraft] = useState<string[]>([]);
  const [saving, setSaving] = useState(false);
  const box = useRef<HTMLTextAreaElement>(null);
  // one save per edit: Enter saves, and disabling the field then blurs it, which would save the same text again
  // against the old revision (a false "changed elsewhere" conflict)
  const busy = useRef(false);

  // a new selection ends any edit in progress
  useEffect(() => {
    setDraft(null);
    setRuns(null);
  }, [sel?.elementId]);
  // starting an edit asks the Core how the text splits (preflight); a runtime without it keeps the plain field
  const begin = async () => {
    p.pause();
    busy.current = false;
    const r = await controller.textRuns(sel!.elementId!).catch(() => null);
    if (r?.has_children) {
      if (!r.editable) {
        toasts.show({ tone: "warning", message: `This text can't be edited here${r.reason ? `: ${r.reason}` : ""}. Use Copy for your agent and ask it to change the text.` });
        return;
      }
      setRuns(r);
      setRunDraft(r.runs.map((x) => x.text));
      setDraft(r.text);
      return;
    }
    setRuns(null);
    setDraft(sel!.text ?? "");
  };
  // double-click on the stage opens the editor for the selected text element
  useEffect(() => {
    if (!editable) return;
    const open = () => void begin();
    p.root.addEventListener("dblclick", open);
    return () => p.root.removeEventListener("dblclick", open);
  }, [p, editable, sel]);
  useEffect(() => {
    if (draft !== null) requestAnimationFrame(() => box.current?.select());
  }, [draft === null]); // eslint-disable-line react-hooks/exhaustive-deps

  if (!editable || !sel?.rect) return null;
  const r = rectToStage(vp, sel.rect);
  const close = () => {
    setDraft(null);
    setRuns(null);
  };
  const save = async () => {
    const changed = runs ? runDraft.some((t, i) => t !== runs.runs[i]?.text) : draft !== null && draft !== sel.text;
    if (busy.current) return;
    if (draft === null || !changed) return close();
    busy.current = true;
    setSaving(true);
    try {
      await controller.editText(sel.elementId!, runs ? { runs: runDraft } : draft);
      close();
    } catch (e) {
      const h = humanError((e as { code?: string }).code ?? null, e instanceof Error ? e.message : String(e));
      toasts.show({ tone: "error", message: h.fix ? `${h.title} ${h.fix}` : h.title });
      close();
    }
    // busy stays set until the next edit begins, so a late blur from the closing field can't save again
    setSaving(false);
  };

  if (draft === null)
    return (
      <button
        type="button"
        className="pointer-events-auto absolute flex h-5 items-center rounded-sm border border-accent-blue bg-surface-card px-1.5 font-sans text-[11px] text-text-primary outline-none hover:bg-surface-hover focus-visible:ring-2 focus-visible:ring-accent-blue-edge"
        style={{ left: r.x + r.width - 64, top: r.y - 24 }}
        onClick={() => void begin()}
        data-testid="inline-edit-open"
        title="Edit this text in place (or double-click it)"
      >
        Edit text
      </button>
    );
  if (runs)
    return (
      <div
        className="pointer-events-auto absolute flex flex-wrap items-center gap-1 rounded-sm border-[1.5px] border-accent-blue bg-surface-card/95 p-1"
        style={{ left: r.x, top: r.y, minWidth: Math.max(200, r.width) }}
        data-testid="inline-edit-runs"
        onBlur={(e) => !e.currentTarget.contains(e.relatedTarget as Node | null) && void save()}
      >
        {runs.runs.map((run, i) => (
          <input
            key={i}
            autoFocus={i === 0}
            aria-label={run.kind === "text" ? `Text part ${i + 1}` : `Styled part ${i + 1}${run.class ? ` (${run.class})` : ""}`}
            title={run.kind === "text" ? "plain text" : `styled: <${run.tag ?? "span"}${run.class ? ` class="${run.class}"` : ""}>, kept as it is`}
            value={runDraft[i] ?? ""}
            disabled={saving}
            spellCheck={false}
            size={Math.max(2, (runDraft[i] ?? "").length)}
            onChange={(e) => setRunDraft((d) => d.map((t, j) => (j === i ? e.target.value : t)))}
            onKeyDown={(e) => {
              if (e.nativeEvent.isComposing) return;
              if (e.key === "Escape") (e.preventDefault(), close());
              if (e.key === "Enter") (e.preventDefault(), void save());
            }}
            className={cn("rounded-sm px-1 font-sans text-[13px] text-text-primary outline-none focus:ring-2 focus:ring-accent-blue-edge", run.kind === "text" ? "bg-transparent" : "bg-accent-amber-glow ring-1 ring-accent-amber-edge")}
            data-testid={`inline-edit-run-${i}`}
          />
        ))}
      </div>
    );
  return (
    <textarea
      ref={box}
      aria-label="Edit text"
      data-testid="inline-edit"
      value={draft}
      disabled={saving}
      spellCheck={false}
      onChange={(e) => setDraft(e.target.value)}
      onKeyDown={(e) => {
        if (e.nativeEvent.isComposing) return;
        if (e.key === "Escape") (e.preventDefault(), close());
        if (e.key === "Enter" && !e.shiftKey) (e.preventDefault(), void save());
      }}
      onBlur={() => void save()}
      className="pointer-events-auto absolute resize-none rounded-sm border-[1.5px] border-accent-blue bg-surface-card/95 p-1 font-sans text-[13px] leading-snug text-text-primary outline-none"
      style={{ left: r.x, top: r.y, width: Math.max(160, r.width), height: Math.max(36, r.height) }}
    />
  );
}
