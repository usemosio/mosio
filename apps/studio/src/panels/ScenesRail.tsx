/**
 * Review's left rail: the scenes in order (number, name, length; click = jump, the one under the playhead is marked)
 * and, at the bottom, what your agent sees right now (the same focus `mosio focus` and the studio_focus MCP tool read).
 */
import { useEffect, useRef, useState, useSyncExternalStore } from "react";
import { formatShort, type FrameRate } from "@mosio/protocol";
import { cn } from "@mosio/ui";
import { useStudio, useStudioContext } from "../state/react.ts";
import { agoId, sceneIndexAt } from "../state/model.ts";
import { useNotes } from "../notes/use-notes.ts";
import { clientName, connectedOf, useAgentPresence } from "../notes/agent.ts";

/** a scene's display name: its title when the project gives one, else its id */
export const sceneName = (s: { id: string; title?: string | null }) => s.title?.trim() || s.id;
/** a scene's role as the project gives it (a free lowercase token: hook, intro, explain, price, ...), shown as is */
export const sceneRole = (s: { role?: string | null }) => s.role?.trim() || null;
/** a length in seconds, one decimal ("3.2 s") */
export const seconds = (frames: number, r: FrameRate) => `${((frames * r.den) / r.num).toFixed(1)} s`;

/**
 * The index of the scene under the playhead. It re-renders its user only when the scene changes, not on every frame
 * (playback moves the frame 30-60 times a second).
 */
export function useActiveSceneIndex(scenes: readonly { start_frame: number; frames: number }[]) {
  const { player } = useStudioContext();
  return useSyncExternalStore(player.frame.subscribe.bind(player.frame), () => {
    return sceneIndexAt(scenes, player.frame.get());
  });
}

/** the playhead, at most every 250 ms (a readout needs no more; playback moves it 30-60 times a second) */
export function usePlayheadFrame() {
  const { player } = useStudioContext();
  const [f, setF] = useState(() => player.frame.get());
  useEffect(() => {
    let t: ReturnType<typeof setTimeout> | null = null;
    const off = player.frame.subscribe(() => {
      t ??= setTimeout(() => ((t = null), setF(player.frame.get())), 250);
    });
    return () => {
      off();
      if (t) clearTimeout(t);
    };
  }, [player]);
  return f;
}

export function ScenesRail({ compact = false }: { compact?: boolean }) {
  const { controller } = useStudioContext();
  const snap = useStudio((s) => s.project?.snapshot ?? null);
  const loading = useStudio((s) => s.project?.loading ?? false);
  const rate = snap?.composition.rate ?? { num: 30, den: 1 };
  const scenes = (snap?.scenes ?? []) as (NonNullable<typeof snap>["scenes"][number] & { title?: string | null; role?: string | null })[];
  const activeIndex = useActiveSceneIndex(scenes);
  const marks = useStudio((s) => s.delta?.marks);
  const notes = useNotes((s) => s.notes);
  const openIn = (id: string) => notes.filter((n) => n.status === "open" && n.scene?.id === id).length;
  return (
    <aside aria-label="Scenes" className="flex h-full w-full flex-col border-r border-border-default bg-surface-raised font-sans" data-testid="scenes-rail">
      <div className={cn("flex shrink-0 items-center", compact ? "justify-center px-0 pt-4 pb-2.5" : "px-5 pt-5 pb-2.5")}>
        {compact ? <span className="rv-mono text-xs text-text-secondary">#</span> : <span className="rv-serif flex-1 text-[17px] text-text-primary">Scenes</span>}
      </div>
      <ul className={cn("flex min-h-0 flex-1 flex-col overflow-y-auto", compact ? "px-1.5" : "px-2.5")} aria-label="Scenes">
        {scenes.map((s, i) => {
          const active = i === activeIndex;
          return (
            <li key={s.id} className="flex">
            <button
              type="button"
              data-testid={`scene-${s.id}`}
              data-active={active ? "" : undefined}
              aria-current={active ? "true" : undefined}
              onClick={() => controller.seekScene(s.id)}
              title={compact ? `${sceneName(s)}${openIn(s.id) ? ` · ${openIn(s.id)} catatan` : ""}` : undefined}
              className={cn("relative flex h-[39px] w-full shrink-0 items-center gap-1 rounded-lg px-2 text-left outline-none hover:bg-surface-hover focus-visible:ring-2 focus-visible:ring-accent-blue-edge", active && "bg-surface-hover", compact && "justify-center px-0")}
            >
              <span className={cn("rv-mono shrink-0 text-xs text-text-secondary", !compact && "w-6")}>{String(i + 1).padStart(2, "0")}</span>
              {compact && openIn(s.id) > 0 && <span className="absolute top-2 right-2 size-1.5 rounded-full bg-accent-blue" role="img" aria-label={`${openIn(s.id)} catatan terbuka`} data-testid={`scene-dot-${s.id}`} />}
              {!compact && <><span className="flex min-w-0 flex-1 items-center gap-1.5" title={sceneRole(s) ? `${sceneName(s)} · ${sceneRole(s)}` : sceneName(s)}>
                <span className="min-w-0 truncate text-[13px] text-text-primary">{sceneName(s)}</span>
                {marks?.[s.id] && (
                  <span className={cn("shrink-0 rounded-md px-1 py-px text-[10px] font-medium", marks[s.id] === "new" ? "bg-status-success/15 text-status-success" : "bg-accent-amber/15 text-accent-amber")} data-testid={`scene-mark-${s.id}`} data-mark={marks[s.id]}>
                    {marks[s.id] === "new" ? "baru" : "berubah"}
                  </span>
                )}
                {openIn(s.id) > 0 && <span className="rv-nb shrink-0" data-testid={`scene-notes-${s.id}`} title={`${openIn(s.id)} catatan terbuka`}>{openIn(s.id)}</span>}
              </span>
              <span className="shrink-0 text-xs text-text-secondary tabular-nums">{seconds(s.frames, rate)}</span></>}
            </button>
            </li>
          );
        })}
        {!snap && <li className="px-2 py-1 text-xs text-text-secondary">{loading ? "Loading…" : "No project"}</li>}
      </ul>
      <AgentConn compact={compact} />
    </aside>
  );
}

/**
 * The agent connection, at the bottom of the rail: a status button (the `mosio.agent/1` heartbeat of `mosio mcp`, polled
 * every 5 s) and a small popover with what it means and what your agent sees right now (scene, time, element: the same
 * focus `mosio focus` and the studio_focus tool read). Not connected: how to connect one.
 */
function AgentConn({ compact }: { compact: boolean }) {
  const { toasts } = useStudioContext();
  const snap = useStudio((s) => s.project?.snapshot ?? null);
  const sel = useStudio((s) => s.selection?.elementId ?? null);
  const last = useStudio((s) => s.project?.revisions.find((r) => r.author.kind === "agent") ?? null);
  const presence = useAgentPresence();
  const connected = connectedOf(presence);
  const [open, setOpen] = useState(false);
  const wrap = useRef<HTMLDivElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const frame = usePlayheadFrame();
  useEffect(() => {
    if (!open) return;
    const down = (e: PointerEvent) => !wrap.current?.contains(e.target as Node) && setOpen(false);
    const key = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      setOpen(false);
      trigger.current?.focus();
      e.stopImmediatePropagation();
    };
    document.addEventListener("pointerdown", down);
    window.addEventListener("keydown", key, true);
    return () => {
      document.removeEventListener("pointerdown", down);
      window.removeEventListener("keydown", key, true);
    };
  }, [open]);
  if (!snap) return null;
  const i = sceneIndexAt(snap.scenes, frame);
  const scene = i >= 0 ? (snap.scenes[i] as (typeof snap.scenes)[number] & { title?: string | null }) : null;
  const rows: [string, string][] = [
    ["Scene", scene ? `${String(i + 1).padStart(2, "0")} · ${sceneName(scene)}` : "—"],
    ["Time", formatShort(frame, snap.composition.rate)],
    ["Element", sel ? (sel.split("/").pop() ?? sel) : "Tidak ada"],
  ];
  const hint = `claude mcp add mosio -- ${presence?.connect ?? "mosio mcp"}`;
  const remote = !!presence?.connect && presence.connect !== "mosio mcp";
  const name = clientName(presence?.client);
  return (
    <div ref={wrap} className="rv-lfoot" data-testid="focus-footer">
      <button ref={trigger} type="button" className={cn("rv-conn", connected && "on")} aria-haspopup="dialog" aria-expanded={open} aria-label={connected ? `${name} terhubung` : "Agent offline"} title={compact ? (connected ? `${name} terhubung` : "Agent offline") : undefined} onClick={() => setOpen(!open)} data-testid="agent-presence" data-connected={connected || undefined}>
        <i />
        {!compact && (connected ? `${name} terhubung` : "Agent offline")}
      </button>
      <div className={cn("rv-connpop rv-popover", compact && "rv-connpop-c")} hidden={!open} role="dialog" aria-label="Koneksi agent">
        {connected ? (
          <>
            <b>{name} terhubung lewat MCP</b>
            <p>
              Catatan bisa dibaca sesi {name} kamu langsung.
              {presence?.count && presence.count > 1 ? ` (+${presence.count - 1} lainnya)` : ""}
              {presence?.last_tool ? ` Terakhir: ${presence.last_tool}${presence.last_seen ? ` · ${agoId(presence.last_seen)}` : ""}.` : ""}
            </p>
          </>
        ) : (
          <>
            <b>Belum ada agent</b>
            <p>Catatan disalin ke clipboard, tinggal tempel ke agent mana saja. {last ? `Edit agent terakhir ${agoId(last.created_unix)}.` : "Belum ada edit dari agent."}</p>
            <button
              type="button"
              className="rv-pill blue"
              onClick={() =>
                void navigator.clipboard.writeText(hint).then(
                  () => toasts.show({ tone: "success", message: remote ? "Disalin. Jalankan di komputermu (proyeknya ada di server ini), lalu buka Claude Code." : "Disalin. Jalankan di folder proyekmu, lalu buka Claude Code." }),
                  () => {},
                )
              }
              title={`Salin perintah yang menghubungkan Claude Code ke Studio ini (Codex: codex mcp add mosio -- ${presence?.connect ?? "mosio mcp"})`}
              data-testid="agent-connect-hint"
            >
              Hubungkan Claude
            </button>
          </>
        )}
        <dl className="mt-3 grid grid-cols-[auto_1fr] gap-x-3 gap-y-1.5 text-xs">
          <dt className="col-span-2 mb-0.5 text-text-secondary">Yang dilihat agent sekarang</dt>
          {rows.map(([k, v]) => (
            <div key={k} className="contents">
              <dt className="text-text-secondary">{k}</dt>
              <dd className="m-0 truncate text-right text-text-primary tabular-nums">{v}</dd>
            </div>
          ))}
        </dl>
      </div>
    </div>
  );
}
