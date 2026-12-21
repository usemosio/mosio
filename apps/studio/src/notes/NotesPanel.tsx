/**
 * Notes panel (Review): every review note of the project, open first. Jump to the time, see the capture (the frame with
 * the region drawn on it), the element and its source line, the replies of the agent, the status and the revision that
 * resolved it; reply, mark resolved or won't fix. Notes are the runtime's (the Core's `review/notes.json`); the panel
 * only shows them and sends writes through the SDK.
 */
import { useEffect, useState } from "react";
import { Button, Callout, Card, CardActions, CardBody, CardHeader, CountBadge, PanelHeader, SegmentedGroup, SegmentedItem, Tag, Tip } from "@mosio/ui";
import { ActionsCheck, LayoutMessageSquare, MediaPlay } from "@mosio/ui/icons";
import type { NoteData } from "@mosio/protocol";
import { useStudioContext } from "../state/react.ts";
import { shortRev } from "../state/model.ts";
import { authorLabel, noteNumber, shapeLabel, statusLabel, statusTone, timeLabel } from "./logic.ts";
import { useNotes, useNotesStore } from "./use-notes.ts";

export function NotesPanel() {
  const { store, support } = useNotesStore();
  const notes = useNotes((s) => s.notes);
  const counts = useNotes((s) => s.counts);
  const loaded = useNotes((s) => s.loaded);
  const error = useNotes((s) => s.error);
  // the work list first: open notes; "All" shows the closed ones too
  const [filter, setFilter] = useState<"open" | "all">("open");
  const shown = notes.filter((n) => filter === "all" || n.status === "open");
  return (
    <div className="flex h-full min-h-0 flex-col border-l border-border-default bg-surface-raised font-sans" data-testid="panel-notes">
      <PanelHeader
        icon={<LayoutMessageSquare size={14} className="text-text-secondary" />}
        title="Notes"
        meta={
          <span className="flex items-center gap-1.5">
            <CountBadge count={counts.open} tone={counts.open > 0 ? "warning" : "neutral"} />
            <span data-testid="notes-counts">{counts.open} open · {counts.resolved + counts["wont-fix"]} closed</span>
          </span>
        }
      />
      <div className="flex shrink-0 items-center gap-2 border-b border-border-default px-3 py-2">
        <SegmentedGroup aria-label="Filter notes" value={[filter]} onValueChange={(v) => v[0] && setFilter(v[0] as "open" | "all")}>
          <SegmentedItem value="open" className="px-2.5" data-testid="notes-filter-open">
            Open
          </SegmentedItem>
          <SegmentedItem value="all" className="px-2.5" data-testid="notes-filter-all">
            All
          </SegmentedItem>
        </SegmentedGroup>
      </div>
      <div className="flex min-h-0 flex-1 flex-col gap-2.5 overflow-y-auto p-3" data-testid="notes-list">
        {!support.read ? (
          <Callout tone="info" testId="notes-unsupported">
            This runtime does not keep review notes. Open the project with the local Core to leave notes on frames.
          </Callout>
        ) : error ? (
          <Callout tone="error">{error}</Callout>
        ) : !loaded ? (
          <span className="text-xs text-text-secondary">Reading notes…</span>
        ) : shown.length === 0 ? (
          <span className="text-xs text-text-secondary" data-testid="notes-empty">
            {notes.length === 0
              ? "No notes yet. Pick a note tool at the top left of the preview (spot, box, arrow, drawing), mark the frame, type what should change and press Enter."
              : "Nothing open. Every note is done or closed (see All)."}
          </span>
        ) : (
          shown.map((n) => <NoteCard key={n.id} note={n} canWrite={support.write} onJump={() => store.seek(n.time.frame)} />)
        )}
      </div>
    </div>
  );
}

/** a ready-to-paste request to fix one note, for an agent CLI */
/** one note as lines of a request: what, where (frame or range), on which element, how it was marked */
const noteLines = (note: NoteData) => [
  `#${noteNumber(note.id)} (${note.id}): "${note.text}"`,
  `  at frame ${note.time.frame}${note.time.end_frame != null ? `–${note.time.end_frame}` : ""}${note.element ? `, on element "${note.element.id}"` : ""}${note.shape ? ` (${shapeLabel(note.shape).toLowerCase()} marked on the frame)` : ""}`,
];

/** every open note in one request, for an agent CLI (it can also read them with `mosio notes`) */
export async function copyNotesForAgent(notes: NoteData[], toasts: { show(t: { tone: "success" | "error"; message: string }): unknown }) {
  const lines = [`Fix these ${notes.length} review notes in this Mosio project, one at a time:`, ...notes.flatMap(noteLines), "Resolve each note with the revision that fixes it."];
  if (typeof location !== "undefined" && /[?&]project=/.test(location.search)) lines.push(`Open in Studio: ${location.href}`);
  try {
    await navigator.clipboard.writeText(lines.join("\n"));
    toasts.show({ tone: "success", message: `Copied a fix request for ${notes.length} notes. Paste it into Claude Code or Codex.` });
  } catch {
    toasts.show({ tone: "error", message: "Could not copy to the clipboard (the browser refused)." });
  }
}

export async function copyNoteForAgent(note: NoteData, toasts: { show(t: { tone: "success" | "error"; message: string }): unknown }) {
  const lines = [
    `Fix review note #${noteNumber(note.id)} (${note.id}) in this Mosio project:`,
    `"${note.text}"`,
    `At frame ${note.time.frame}${note.time.end_frame != null ? `–${note.time.end_frame}` : ""}${note.element ? `, on element "${note.element.id}"` : ""}${note.shape ? ` (${shapeLabel(note.shape).toLowerCase()} marked on the frame)` : ""}.`,
    "When it's done, resolve the note with your fix's revision.",
  ];
  if (typeof location !== "undefined" && /[?&]project=/.test(location.search)) lines.push(`Open in Studio: ${location.href}`);
  try {
    await navigator.clipboard.writeText(lines.join("\n"));
    toasts.show({ tone: "success", message: `Copied a fix request for note #${noteNumber(note.id)}. Paste it into Claude Code or Codex.` });
  } catch {
    toasts.show({ tone: "error", message: "Could not copy to the clipboard (the browser refused)." });
  }
}

function NoteCard({ note, canWrite, onJump }: { note: NoteData; canWrite: boolean; onJump: () => void }) {
  const { controller, toasts } = useStudioContext();
  const { store } = useNotesStore();
  const selected = useNotes((s) => s.selected === note.id);
  const detail = useNotes((s) => s.details[note.id] ?? null);
  const busy = useNotes((s) => s.busy);
  const writeError = useNotes((s) => (s.selected === note.id ? s.writeError : null));
  const [reply, setReply] = useState("");
  const [replying, setReplying] = useState(false);
  // capture_status: "pending" while the frame still is being taken in the background, "failed" if it could not be
  const capture = (note as NoteData & { capture_status?: string; capture_error?: string }).capture_status ?? null;
  const captureError = (note as NoteData & { capture_error?: string }).capture_error ?? null;
  useEffect(() => {
    void store.ensureDetail(note.id, capture === null);
  }, [store, note.id, note.updated, capture]);
  const open = note.status === "open";
  return (
    <Card tone={selected ? "blue" : "default"} testId={`note-card-${note.id}`}>
      <CardHeader
        title={
          <button type="button" className="cursor-pointer text-left outline-none hover:underline focus-visible:underline" onClick={() => (store.select(note.id), onJump())} data-testid={`note-jump-${note.id}`}>
            #{noteNumber(note.id)} · {timeLabel(note)}
          </button>
        }
        dot={open ? "warning" : "success"}
        actions={
          <Tag tone={statusTone(note.status)} testId={`note-status-${note.id}`}>
            {statusLabel(note.status)}
          </Tag>
        }
      />
      <CardBody className="flex flex-col gap-2">
        {capture === "pending" && !detail?.capture_url && (
          <div className="flex h-20 items-center justify-center rounded-md border border-dashed border-border-default text-[11px] text-text-secondary motion-safe:animate-pulse" data-testid={`note-capture-pending-${note.id}`}>
            Capturing the frame…
          </div>
        )}
        {capture === "failed" && <span className="text-[11px] text-text-secondary" data-testid={`note-capture-failed-${note.id}`}>No frame picture{captureError ? `: ${captureError}` : ""}. The note is saved.</span>}
        {detail?.capture_url && (
          <button type="button" className="cursor-pointer overflow-hidden rounded-md border border-border-default" onClick={() => (store.select(note.id), onJump())} aria-label={`Jump to note ${noteNumber(note.id)}`}>
            <img src={detail.capture_url} alt={`Capture of note ${noteNumber(note.id)}`} className="block w-full" data-testid={`note-capture-${note.id}`} />
          </button>
        )}
        <p className="text-[13px] leading-snug whitespace-pre-wrap text-text-primary" data-testid={`note-text-${note.id}`}>
          {note.text}
        </p>
        <div className="flex flex-wrap items-center gap-1.5">
          <Tag>{shapeLabel(note.shape)}</Tag>
          {note.element && (
            <Tag tone="info" testId={`note-element-${note.id}`}>
              {note.element.id}
            </Tag>
          )}
          {(detail?.source?.at ?? note.element?.at) && <span className="font-mono text-[11px] text-text-secondary">{detail?.source?.at ?? note.element?.at}</span>}
          <span className="text-[11px] text-text-secondary">{authorLabel(note.author)}</span>
          {detail?.changed_since_note && <Tag tone="warning">video changed since</Tag>}
        </div>
        {note.replies.length > 0 && (
          <div className="flex flex-col gap-1.5 border-l-2 border-border-default pl-2.5" data-testid={`note-replies-${note.id}`}>
            {note.replies.map((r) => (
              <div key={r.id} className="text-xs text-text-secondary" data-testid={`note-reply-${note.id}-${r.id}`} data-author={r.author.kind}>
                <span className="font-medium text-text-primary">{authorLabel(r.author)}</span> · {r.text}
              </div>
            ))}
          </div>
        )}
        {note.resolution && (
          <div className="flex items-center gap-1.5 text-xs text-text-secondary" data-testid={`note-resolution-${note.id}`}>
            <ActionsCheck size={12} className="text-status-success" />
            {statusLabel(note.status)} by {authorLabel(note.resolution.by)} in revision{" "}
            <button type="button" className="cursor-pointer rounded-sm font-mono text-accent-blue-text outline-none hover:underline focus-visible:ring-2 focus-visible:ring-accent-blue-edge" onClick={() => controller.setMode("review")}>
              {shortRev(note.resolution.revision)}
            </button>
          </div>
        )}
        {writeError && <Callout tone="error">{writeError}</Callout>}
      </CardBody>
      {canWrite && (
        <>
          {open && replying && (
            <div className="px-3 pb-2">
              <input
                autoFocus
                value={reply}
                onChange={(e) => setReply(e.target.value)}
                onKeyDown={(e) => {
                  if (e.nativeEvent.isComposing) return;
                  if (e.key === "Escape") (setReplying(false), setReply(""));
                  if (e.key === "Enter" && reply.trim()) void store.reply(note.id, reply.trim()).then((ok) => ok && (setReply(""), setReplying(false)));
                }}
                placeholder="Reply, then Enter"
                aria-label={`Reply to note ${noteNumber(note.id)}`}
                className="h-8 w-full rounded-md border border-border-default bg-surface-ground px-2 font-sans text-[13px] text-text-primary outline-none focus:border-accent-blue-edge"
                data-testid={`note-reply-input-${note.id}`}
              />
            </div>
          )}
          <CardActions className="flex-wrap">
            {/* what each action does is in its label; the tooltips say the consequence */}
            <Tip label="Show this moment in the preview">
              <Button variant="ghost" size="xs" onClick={() => (store.select(note.id), onJump())} data-testid={`note-goto-${note.id}`}>
                <MediaPlay size={11} /> Go to frame
              </Button>
            </Tip>
            {open && (
              <Tip label="Copy a request for Claude Code / Codex to fix this note (it can also read it with mosio focus)">
                <Button variant="primary" size="xs" onClick={() => void copyNoteForAgent(note, toasts)} data-testid={`note-agent-${note.id}`}>
                  Fix with agent
                </Button>
              </Tip>
            )}
            {open && (
              <Tip label="It's fixed: close the note (recorded with the current revision)">
                <Button variant="outline" size="xs" disabled={busy !== null} onClick={() => void store.resolve(note.id, "resolved")} data-testid={`note-resolve-${note.id}`}>
                  <ActionsCheck size={11} /> Done
                </Button>
              </Tip>
            )}
            {open && (
              <Tip label="Close without changing anything">
                <Button variant="ghost" size="xs" disabled={busy !== null} onClick={() => void store.resolve(note.id, "wont-fix")} data-testid={`note-wontfix-${note.id}`}>
                  Won&apos;t fix
                </Button>
              </Tip>
            )}
            {open && !replying && (
              <Button variant="ghost" size="xs" onClick={() => setReplying(true)} data-testid={`note-reply-${note.id}`}>
                Reply
              </Button>
            )}
          </CardActions>
        </>
      )}
    </Card>
  );
}
