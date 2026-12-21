/**
 * The right column of Review: just the notes. "Catatan" (serif) with the copy/send pill and the hide-done button, the
 * notes (avatar, name, a coloured timecode, a pen when the note has drawings; done and copy/send on hover, focus,
 * selection and always on touch) and the composer at the bottom: a time chip coloured by what the note is on, a textarea
 * that grows, Enter sends (Shift+Enter breaks the line, IME-safe). Notes record the version they were made on and, when
 * closed, the one that closed them. What a version changed and the version list live in the version pill of the top bar.
 */
import { useEffect, useRef, useState } from "react";
import type { NoteData } from "@mosio/protocol";
import { Callout, Menu, Tip, cn } from "@mosio/ui";
import { HugeMoreHorizontal } from "@mosio/ui/icons";
import { useStudio, useStudioContext } from "../state/react.ts";
import { versionNumber, versionsOf } from "../state/model.ts";
import { usePlayheadFrame } from "../panels/ScenesRail.tsx";
import { canDeleteNote, noteFixTag, noteNumber, whoName } from "./logic.ts";
import { deleteNoteWithUndo } from "./delete.ts";
import { clock, drawingName, drawingsOf, kindOf, kindVars, type NoteKind } from "./draw.ts";
import { removeDrawingWithUndo } from "./DrawToolbar.tsx";
import { useNotes, useNotesStore } from "./use-notes.ts";
import { useSendNotes } from "./agent.ts";
import { useFocusNote } from "./focus.ts";
import { elementName } from "./range.ts";

export function FeedbackPanel() {
  const { support } = useNotesStore();
  const viewing = useStudio((s) => s.viewing);
  return (
    <aside aria-label="Catatan" className="flex h-full min-h-0 flex-col border-l border-border-default bg-surface-raised font-sans" data-testid="panel-notes">
      {!support.read ? (
        <>
          <div className="rv-rh rv-serif">Catatan</div>
          <Callout tone="info" testId="notes-unsupported" className="m-3">Runtime ini tidak menyimpan catatan. Buka proyek dengan Core lokal untuk menulis catatan di video.</Callout>
        </>
      ) : (
        <CommentsTab readOnly={!!viewing} />
      )}
    </aside>
  );
}

const COPY_ICON = (
  <svg width="13" height="13" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" aria-hidden>
    <rect x="5.5" y="5.5" width="8" height="8" rx="1.5" />
    <path d="M10.5 3.5V3A1.5 1.5 0 0 0 9 1.5H4A1.5 1.5 0 0 0 2.5 3v5A1.5 1.5 0 0 0 4 9.5h.5" />
  </svg>
);
const SEND_ICON = (
  <svg width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" aria-hidden>
    <path d="M2.5 8h9M8 4l4 4-4 4" />
  </svg>
);
const CHECK_ICON = (size: number) => (
  <svg width={size} height={size} viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" aria-hidden>
    <path d="M3 8.5 6.5 12 13 4.5" />
  </svg>
);
const PEN_ICON = (
  <svg width="12" height="12" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" aria-hidden>
    <path d="M10.5 2.5 13.5 5.5 6 13H3v-3z" />
  </svg>
);

function CommentsTab({ readOnly }: { readOnly: boolean }) {
  const notes = useNotes((s) => s.notes);
  const loaded = useNotes((s) => s.loaded);
  const error = useNotes((s) => s.error);
  const selected = useNotes((s) => s.selected);
  const [hideDone, setHideDone] = useState(false);
  const [leaving, setLeaving] = useState<string | null>(null);
  const [fresh, setFresh] = useState<string | null>(null);
  const known = useRef<Set<string> | null>(null);
  const { send, open, connected, done } = useSendNotes();
  const shown = [...notes].filter((n) => !hideDone || n.status === "open" || n.id === leaving).sort((a, b) => a.time.frame - b.time.frame || Number(noteNumber(a.id)) - Number(noteNumber(b.id)));
  // a note that appears after the first read slides in once
  useEffect(() => {
    if (!loaded) return;
    const ids = new Set(notes.map((n) => n.id));
    if (known.current) {
      const add = notes.find((n) => !known.current!.has(n.id));
      if (add) setFresh(add.id);
    }
    known.current = ids;
  }, [notes, loaded]);
  // the selected note scrolls into view
  useEffect(() => {
    if (selected) document.querySelector(`[data-testid="note-card-${selected}"]`)?.scrollIntoView({ block: "nearest", behavior: "smooth" });
  }, [selected]);
  return (
    <div className="flex min-h-0 flex-1 flex-col" data-testid="notes-list">
      <div className="rv-rh">
        <span className="rv-serif">Catatan</span>
        {open.length > 0 ? (
          <button type="button" className={cn("rv-agentbtn", done === "all" && "copied")} onClick={() => void send(open, "all")} data-testid="notes-copy-all">
            {done === "all" ? (
              connected ? "✓ Terkirim" : "✓ Tersalin"
            ) : connected ? (
              <>
                <i />
                Kirim {open.length} ke Claude
              </>
            ) : (
              <>
                {COPY_ICON}
                Salin {open.length} untuk agent
              </>
            )}
          </button>
        ) : (
          <span className="ml-auto text-xs text-text-secondary">{notes.length ? "Semua selesai" : ""}</span>
        )}
        <Tip label="Sembunyikan yang selesai">
          <button type="button" className="rv-ib" style={{ color: hideDone ? "var(--status-success)" : undefined }} aria-label="Sembunyikan yang selesai" aria-pressed={hideDone} onClick={() => setHideDone(!hideDone)} data-testid="notes-hide-done">
            {CHECK_ICON(16)}
          </button>
        </Tip>
      </div>
      <div className="min-h-0 flex-1 overflow-y-auto px-3.5 pb-3.5">
        {error ? (
          <Callout tone="error">{error}</Callout>
        ) : !loaded ? (
          <span className="text-xs text-text-secondary">Membaca catatan…</span>
        ) : shown.length === 0 ? (
          <p className="m-0 px-1 py-2 text-xs leading-relaxed text-text-secondary" data-testid="notes-empty">
            {notes.length === 0 ? "Belum ada catatan. Tulis di bawah, atau coret dulu di frame lalu tulis catatannya." : "Semua catatan sudah selesai."}
          </p>
        ) : (
          shown.map((n) => <NoteRow key={n.id} note={n} expanded={n.id === selected} fresh={n.id === fresh} leaving={n.id === leaving} hideDone={hideDone} onLeave={(id) => (setLeaving(id), setTimeout(() => setLeaving(null), 160))} />)
        )}
      </div>
      {readOnly ? (
        <p className="m-3 rounded-lg border border-border-default bg-surface-ground px-3 py-2 text-xs leading-relaxed text-text-secondary" data-testid="notes-readonly">
          Kamu sedang melihat versi lama. Kembali ke versi terbaru untuk menulis catatan.
        </p>
      ) : (
        <Composer />
      )}
    </div>
  );
}

/** what the × beside the time chip takes off */
const UNMARK: Record<NoteKind, string> = { frame: "", range: "Hapus rentang", audio: "Hapus tanda audio", transition: "Hapus tanda transisi" };

/** the composer: what the note is on decides the chip (the playhead, a range, a transition, the audio) */
function Composer() {
  const { store, support } = useNotesStore();
  const { player, toasts } = useStudioContext();
  const compose = useNotes((s) => s.compose);
  const busy = useNotes((s) => s.busy);
  const writeError = useNotes((s) => s.writeError);
  const snap = useStudio((s) => s.project?.snapshot ?? null);
  const playhead = usePlayheadFrame();
  const rate = snap?.composition.rate ?? { num: 30, den: 1 };
  const fps = rate.num / rate.den;
  const [text, setText] = useState("");
  const area = useRef<HTMLTextAreaElement>(null);
  const sending = useRef(false);
  const grow = () => {
    const x = area.current;
    if (!x) return;
    x.style.height = "auto";
    x.style.height = `${Math.min(x.scrollHeight, 160)}px`;
  };
  useEffect(grow, [text]);
  const sec = (f: number) => f / fps;
  const at = compose.frame ?? playhead;
  const chip =
    compose.kind === "transition"
      ? `◆ ${clock(sec(at))}`
      : compose.kind === "range" || compose.kind === "audio"
        ? `${clock(sec(at))}–${clock(sec(compose.endFrame ?? at))}`
        : clock(sec(at));
  // seek to where the note starts; a range is shown once (the player has no play-range-once call, so it only seeks)
  const jump = () => {
    player.pause();
    player.seek(at);
  };
  const n = compose.drawings.length;
  const empty = !text.trim() && n === 0;
  const send = async () => {
    if (empty || sending.current || busy !== null || !snap) return;
    sending.current = true;
    const typed = text;
    // clear at once: saving records a version and can take a moment on a slow disk; the text comes back if it fails
    setText("");
    try {
      const body = typed.trim() || "(lihat coretan)";
      if (!(await store.addCompose(body, player.frame.get(), { w: snap.composition.width, h: snap.composition.height }))) setText((t) => t || typed);
    } catch (e) {
      setText((t) => t || typed);
      throw e;
    } finally {
      sending.current = false;
    }
  };
  return (
    <div className="shrink-0">
      {writeError && <Callout tone="error" className="mx-3.5 mb-2">{writeError}</Callout>}
      <div className={cn("rv-composer", (n > 0 || text.length > 0 || compose.kind !== "frame") && "active")} data-testid="note-composer" data-kind={compose.kind}>
        <div className="rv-when">
          <Tip label="Lompat ke awal catatan">
            <button type="button" className="rv-tchip btn" style={{ color: kindVars(compose.kind).tc }} aria-label={`Lompat ke ${chip}`} onClick={jump} data-testid="note-composer-time">
              {chip}
            </button>
          </Tip>
          {compose.kind !== "frame" && (
            <Tip label={`${UNMARK[compose.kind]}: kembali ke detik sekarang`}>
              <button type="button" className="rv-ib sm" aria-label={UNMARK[compose.kind]} onClick={() => store.startNote("frame")} data-testid="note-composer-reset">
                ×
              </button>
            </Tip>
          )}
          {n > 0 && (
            <Tip label={compose.picked === null ? "Pilih coretan untuk dihapus (← → untuk pindah)" : "Lepas pilihan"}>
              <button type="button" className="rv-dcount" aria-label={`${n} coretan. ${compose.picked === null ? "Pilih yang terakhir untuk dihapus" : "Lepas pilihan"}`} aria-pressed={compose.picked !== null} onClick={() => store.pickDrawing(compose.picked === null ? n - 1 : null)} data-testid="note-composer-drawings">
                ✎ {n}
              </button>
            </Tip>
          )}
          <span className="sr-only" aria-live="polite" data-testid="draw-announce">
            {compose.picked !== null && compose.drawings[compose.picked] ? `${drawingName(compose.drawings[compose.picked]!)} ${compose.picked + 1} dari ${n} dipilih. Delete untuk menghapus, panah kiri kanan untuk pindah, Esc untuk batal.` : ""}
          </span>
          {compose.picked !== null && compose.drawings[compose.picked] && (() => {
            const i = compose.picked;
            const d = compose.drawings[i]!;
            const same = compose.drawings.filter((x) => x.type === d.type).length > 1;
            const name = `${drawingName(d)}${same ? ` ${compose.drawings.slice(0, i + 1).filter((x) => x.type === d.type).length}` : ""}`;
            return (
              <span className="rv-dchip" data-picked data-testid="draw-picked">
                <span className="rv-dchip-name">
                  <i style={{ background: d.color }} aria-hidden />
                  {name}
                </span>
                <button type="button" className="rv-dchip-x" aria-label={`Hapus ${name.toLowerCase()}`} onClick={() => removeDrawingWithUndo(store, toasts, i)} data-testid="draw-picked-remove">
                  ×
                </button>
              </span>
            );
          })()}
        </div>
        <textarea
          ref={area}
          rows={1}
          value={text}
          disabled={!support.write}
          placeholder="Tulis catatan…"
          aria-label="Catatan"
          onChange={(e) => setText(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) (e.preventDefault(), void send());
            e.stopPropagation();
          }}
          data-testid="note-composer-input"
        />
        <div className="rv-cfoot">
          <Tip label="Kirim" shortcut="Enter">
            <button type="button" className="rv-send" disabled={empty || busy !== null || !support.write} aria-label="Kirim catatan" onClick={() => void send()} data-testid="note-composer-send">
              ↑
            </button>
          </Tip>
        </div>
      </div>
    </div>
  );
}


/** the first letter of who wrote a note: Kamu, Agen, or a name */
export const initialOf = (a: { kind: string; id: string }) => whoName(a).slice(0, 1).toUpperCase();

const AVATARS = ["#7aa2ff", "#f2a65a", "#5fd6b0", "#c79bff", "#ff8fb3"];
/** an author's colour: an agent is violet, people take a colour from their name */
function avatarColor(a: { kind: string; id: string }) {
  if (a.kind === "agent") return "#9b7bff";
  let h = 0;
  for (const c of whoName(a)) h = (h * 31 + c.charCodeAt(0)) >>> 0;
  return AVATARS[h % AVATARS.length]!;
}

/** a note's time in the list: a range as m:ss–m:ss, a transition with its diamond */
export function whenOf(n: NoteData, kind: NoteKind): string {
  return kind === "transition" ? `◆ ${clock(n.time.time_s)}` : n.time.end_time_s !== undefined ? `${clock(n.time.time_s)}–${clock(n.time.end_time_s)}` : clock(n.time.time_s);
}

function NoteRow({ note, expanded, fresh, leaving, hideDone, onLeave }: { note: NoteData; expanded: boolean; fresh: boolean; leaving: boolean; hideDone: boolean; onLeave: (id: string) => void }) {
  const { store, support } = useNotesStore();
  const { toasts } = useStudioContext();
  const { send, connected, done: sent } = useSendNotes();
  const { controller } = useStudioContext();
  const focus = useFocusNote();
  const busy = useNotes((s) => s.busy);
  const peek = useNotes((s) => s.peek);
  const writeError = useNotes((s) => (s.selected === note.id ? s.writeError : null));
  const revisions = useStudio((s) => s.project?.revisions ?? []);
  const [replying, setReplying] = useState(false);
  const [reply, setReply] = useState("");
  // Enter twice before the first reply is saved must not post it twice
  const sending = useRef(false);
  const postReply = async () => {
    const text = reply.trim();
    if (!text || sending.current) return;
    sending.current = true;
    try {
      if (await store.reply(note.id, text)) (setReply(""), setReplying(false));
    } finally {
      sending.current = false;
    }
  };
  const isDone = note.status !== "open";
  const kind = kindOf(note);
  const when = whenOf(note, kind);
  const who = whoName(note.author);
  const color = avatarColor(note.author);
  const label = (note as NoteData & { label?: string }).label;
  const madeIn = note.revision.id ? versionNumber(revisions, note.revision.id) : null;
  const doneIn = note.resolution ? versionNumber(revisions, note.resolution.revision) : null;
  const hasDrawings = drawingsOf(note).length > 0;
  const fix = noteFixTag(note, revisions);
  const go = () => focus(note);
  // "Cek": the note's frame, and Compare from the version before the fix
  const check = () => {
    if (fix?.kind !== "fixed" || !fix.before) return;
    if (store.get().selected !== note.id) focus(note);
    controller.compare(fix.before);
  };
  const toggleDone = () => {
    if (isDone) return void store.reopen(note.id);
    if (hideDone) {
      onLeave(note.id);
      setTimeout(() => void store.resolve(note.id, "resolved"), 150);
    } else void store.resolve(note.id, "resolved");
  };
  return (
    <div
      className={cn("rv-noterow", isDone && "done", note.id === peek && "hl", expanded && "sel")}
      onPointerEnter={() => store.setPeek(note.id)}
      onPointerLeave={() => store.setPeek(null)}
      data-testid={`note-card-${note.id}`}
      data-status={note.status}
      data-kind={kind}
    >
      <button
        type="button"
        onClick={go}
        aria-expanded={expanded}
        aria-label={`Catatan ${who} ${when}: ${note.text.replace(/"/g, "")}`}
        className={cn("rv-note", isDone && "done", expanded && "sel", fresh && "new", leaving && "leaving", note.id === peek && !expanded && "hl")}
        data-testid={`note-jump-${note.id}`}
      >
        <span className="rv-av" style={{ background: `${color}22`, color }} aria-hidden>
          {initialOf(note.author)}
        </span>
        <span className="min-w-0">
          <span className="rv-nh">
            <b className="font-semibold">{who}</b>
            <span className="rv-mono text-xs" style={{ color: kindVars(kind).tc }} data-testid={`note-time-${note.id}`}>
              {when}
            </span>
            {note.element && (
              <span className="truncate text-xs text-text-secondary" title={note.element.id} data-testid={`note-element-${note.id}`}>
                {elementName(note.element.id)}
              </span>
            )}
            {hasDrawings && (
              <span className="flex text-text-secondary" title="ada coretan" data-testid={`note-drawn-${note.id}`}>
                {PEN_ICON}
              </span>
            )}
          </span>
          <span className={cn("mt-1 block text-[13px] leading-snug whitespace-pre-wrap", isDone ? "text-text-secondary" : "text-text-primary", !expanded && "line-clamp-3")} data-testid={`note-text-${note.id}`}>
            {note.text || "Catatan kosong"}
            {label && <span className="ml-1.5 rounded-md border border-border-default px-1.5 py-px align-middle text-[11px] text-text-secondary">{label}</span>}
          </span>
          {fix && (
            <span className="mt-1.5 flex items-center gap-1.5 text-xs" data-testid={`note-fix-${note.id}`} data-fix={fix.kind}>
              {fix.kind === "fixed" ? (
                <>
                  <span className="text-status-success">Diperbaiki di v{fix.n}</span>
                  {fix.before && (
                    <span role="button" tabIndex={0} className="cursor-pointer font-semibold text-text-primary underline underline-offset-2" onClick={(e) => (e.stopPropagation(), check())} onKeyDown={(e) => (e.key === "Enter" || e.key === " ") && (e.preventDefault(), e.stopPropagation(), check())} data-testid={`note-check-${note.id}`}>
                      · Cek
                    </span>
                  )}
                </>
              ) : (
                <span className="text-text-secondary">Belum berubah</span>
              )}
            </span>
          )}
          {expanded && (
            <span className="mt-1.5 flex items-end gap-2">
              <span className="flex-1 text-xs text-text-secondary">
                {madeIn ? `dibuat di v${madeIn}` : ""}
                {isDone ? `${madeIn ? " · " : ""}selesai${doneIn ? ` di v${doneIn}` : ""}` : ""}
              </span>
            </span>
          )}
        </span>
      </button>
      <span className="rv-acts">
        {support.write && (
          <Tip label={isDone ? "Buka lagi" : "Selesai"}>
            <button type="button" className={cn("rv-ib sm", isDone && "ok")} aria-label={isDone ? "Buka lagi" : "Selesai"} disabled={busy !== null} onClick={toggleDone} data-testid={isDone ? `note-reopen-${note.id}` : `note-resolve-${note.id}`}>
              {CHECK_ICON(14)}
            </button>
          </Tip>
        )}
        <Tip label={connected ? "Kirim ke Claude" : "Salin untuk agent"}>
          <button type="button" className={cn("rv-ib sm", sent === note.id && "copied pop")} aria-label={connected ? "Kirim ke Claude" : "Salin untuk agent"} onClick={() => void send([note], note.id)} data-testid={`note-agent-${note.id}`}>
            {sent === note.id ? "✓" : connected ? SEND_ICON : COPY_ICON}
          </button>
        </Tip>
        {support.write && (!isDone || canDeleteNote(note)) && (
          <Menu
            align="end"
            trigger={
              <button type="button" aria-label={`Aksi lain untuk catatan ${noteNumber(note.id)}`} className="rv-ib sm" data-testid={`note-more-${note.id}`}>
                <HugeMoreHorizontal size={14} />
              </button>
            }
            items={[
              ...(isDone
                ? []
                : [
                    { id: "reply", label: "Balas", testId: `note-reply-${note.id}`, onSelect: () => (store.select(note.id), setReplying(true)) },
                    { id: "wont", label: "Tidak diperbaiki (tutup tanpa perubahan)", testId: `note-wontfix-${note.id}`, disabled: busy !== null, onSelect: () => void store.resolve(note.id, "wont-fix") },
                  ]),
              ...(canDeleteNote(note) ? [{ id: "delete", label: "Hapus catatan", testId: `note-delete-${note.id}`, disabled: busy !== null, onSelect: () => void deleteNoteWithUndo(store, toasts, note.id, "card") }] : []),
            ]}
          />
        )}
      </span>
      {expanded && note.replies.length > 0 && (
        <div className="mb-2 ml-[38px] flex flex-col gap-1 border-l-2 border-border-default pl-2.5" data-testid={`note-replies-${note.id}`}>
          {note.replies.map((r) => (
            <span key={r.id} className="text-xs text-text-secondary" data-author={r.author.kind}>
              <span className="text-text-primary">{whoName(r.author)}</span> · {r.text}
            </span>
          ))}
        </div>
      )}
      {expanded && replying && (
        <div className="mb-2 ml-[38px]">
          <input
            autoFocus
            value={reply}
            onChange={(e) => setReply(e.target.value)}
            onKeyDown={(e) => {
              if (e.nativeEvent.isComposing) return;
              if (e.key === "Escape") (setReplying(false), setReply(""));
              if (e.key === "Enter") void postReply();
              e.stopPropagation();
            }}
            placeholder="Balas, lalu Enter"
            aria-label={`Balas catatan ${noteNumber(note.id)}`}
            className="h-8 w-full rounded-md border border-border-default bg-surface-ground px-2 font-sans text-[13px] text-text-primary outline-none focus:border-accent-blue-edge"
            data-testid={`note-reply-input-${note.id}`}
          />
        </div>
      )}
      {expanded && writeError && <Callout tone="error" className="mb-2 ml-[38px]">{writeError}</Callout>}
    </div>
  );
}

