/**
 * The connected agent on the timeline: a status line in the timeline header ("Codex · Mengedit proof", with "Lihat scene"
 * and "Ikuti Codex"), a glow on the clip of the scene it is changing (blue while it works, amber when a check refused the
 * change, a green flash when it is saved), and after a save what changed with "Bandingkan" (the version the person was
 * looking at next to the new one). Fed by the host's `agent.activity` events (state/agent-activity.ts); nothing shows
 * when the host sends none.
 */
import { useEffect, useRef, useState } from "react";
import { useStudio, useStudioContext } from "../state/react.ts";
import { IDLE_AFTER_MS, type AgentActivityView, type AgentPhase } from "../state/agent-activity.ts";
import { sceneIndexAt } from "../state/model.ts";
import { sceneName } from "./ScenesRail.tsx";

/** how long the clip flashes green after a save */
const SAVED_FLASH_MS = 1000;
const FOLLOW_KEY = "mosio.studio.followAgent";

/** the phase as shown: a call that went quiet for long enough is idle */
export function shownPhase(a: AgentActivityView | null, now: number): AgentPhase {
  if (!a) return "idle";
  const after = IDLE_AFTER_MS[a.phase];
  return after > 0 && now - a.seenAt > after ? "idle" : a.phase;
}

/** re-render every `ms` while `on` (the idle timeout and the save's flash depend on the clock) */
function useNow(on: boolean, ms: number) {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (!on) return;
    setNow(Date.now());
    const t = setInterval(() => setNow(Date.now()), ms);
    return () => clearInterval(t);
  }, [on, ms]);
  return now;
}

function readFollow() {
  try {
    return localStorage.getItem(FOLLOW_KEY) === "1";
  } catch {
    return false;
  }
}

type Scene = { id: string; title?: string; start_frame: number; frames: number };

/** a frame worth looking at in a scene: where the playhead is when it is in that scene, else its middle */
function frameIn(s: Scene, at: number) {
  return at >= s.start_frame && at < s.start_frame + s.frames ? at : s.start_frame + Math.floor(s.frames / 2);
}

export function AgentStatus() {
  const { controller, player } = useStudioContext();
  const agent = useStudio((s) => s.agent);
  const scenes = useStudio((s) => (s.project?.snapshot?.scenes ?? []) as Scene[]);
  const comparing = useStudio((s) => s.mode === "review" && s.compareWith != null);
  const renders = useStudio((s) => s.renders);
  const now = useNow(!!agent, 1000);
  const phase = shownPhase(agent, now);
  const [follow, setFollow] = useState(readFollow);
  const [visible, setVisible] = useState(() => player.frame.get());
  useEffect(() => player.frame.subscribe(() => setVisible(player.frame.get())), [player]);
  const target = agent?.scenes.length ? scenes.find((s) => s.id === agent.scenes[0]) : undefined;

  const look = () => {
    if (!target || controller.state.compareWith) return;
    player.pause();
    player.seek(frameIn(target, player.frame.get()));
  };
  // following: each new edit brings the playhead to the scene being changed
  const lastSeen = useRef<number | null>(null);
  useEffect(() => {
    if (!agent || agent.phase !== "editing" || lastSeen.current === agent.seenAt) return;
    lastSeen.current = agent.seenAt;
    if (follow) look();
  }); // eslint-disable-line react-hooks/exhaustive-deps -- runs per event, keyed by seenAt
  const toggleFollow = () => {
    const next = !follow;
    setFollow(next);
    try {
      localStorage.setItem(FOLLOW_KEY, next ? "1" : "0");
    } catch {
      /* private mode: the choice lasts this page */
    }
    if (next) look();
  };

  if (!agent) return null;
  const name = agent.name;
  const label = (id: string | undefined) => {
    const s = id ? scenes.find((x) => x.id === id) : undefined;
    return s ? sceneName(s) : (id ?? "scene");
  };
  const job = agent.jobId ? renders.find((r) => r.job.job_id === agent.jobId)?.job : undefined;
  const renderState = job ? ({ queued: "antre", running: "berjalan", succeeded: "selesai", failed: "gagal", cancelled: "dibatalkan" } as Record<string, string>)[job.state] : undefined;
  const busy: Partial<Record<AgentPhase, string>> = {
    editing: `${name} · Mengedit ${agent.scenes.length ? agent.scenes.map(label).join(", ") : "video"}`,
    check_failed: `${name} · Cek gagal${agent.error?.message ? `: ${agent.error.message}` : agent.error?.code ? `: ${agent.error.code}` : ""}`,
    rendering: job && renderState === "selesai" ? `${name} · Render selesai` : `${name} · Rendering${renderState ? ` · ${renderState}` : ""}`,
  };
  const save = agent.save;
  const busyText = busy[phase];
  const savedText = save ? `${save.scenes.length ? save.scenes.map(label).join(", ") : "Video"} · ${save.changes.length ? save.changes.join(", ") : "selesai diubah"}` : "";
  const text = busyText ?? savedText;
  if (!text) return null;
  const tone = busyText ? (phase === "check_failed" ? "warn" : phase) : "saved";
  const editing = phase === "editing" && !comparing && !!target;
  const visibleScene = scenes[sceneIndexAt(scenes, visible)]?.id;
  const canCompare = !!save?.before && !!save.after && save.before !== save.after && !busyText && !comparing;
  const compare = () => {
    if (!save?.before) return;
    const s = save.scenes.length ? scenes.find((x) => x.id === save.scenes[0]) : undefined;
    player.pause();
    controller.compare(save.before, s ? { frame: frameIn(s, player.frame.get()) } : {});
  };
  return (
    <div className="ap-status" data-tone={tone} title={text} role="status" aria-live="polite" data-testid="agent-status">
      <span className="ap-status-text" data-testid="agent-status-text">
        {text}
      </span>
      {editing && visibleScene !== target!.id && (
        <button type="button" className="ap-act" onClick={look} data-testid="agent-view-scene">
          Lihat scene
        </button>
      )}
      {editing && (
        <button type="button" className="ap-act" aria-pressed={follow} onClick={toggleFollow} data-testid="agent-follow">
          Ikuti {name}
        </button>
      )}
      {canCompare && (
        <button type="button" className="ap-act" onClick={compare} data-testid="agent-compare">
          Bandingkan
        </button>
      )}
    </div>
  );
}

/** the glow on one scene's clip while the agent works on it (placed inside the clip) */
export function AgentClipGlow({ sceneId }: { sceneId: string }) {
  const agent = useStudio((s) => s.agent);
  const comparing = useStudio((s) => s.mode === "review" && s.compareWith != null);
  const now = useNow(!!agent && agent.scenes.includes(sceneId), 250);
  const phase = shownPhase(agent, now);
  const mine = !!agent && agent.scenes.includes(sceneId) && !comparing;
  const tone = !mine ? null : phase === "editing" ? "working" : phase === "check_failed" ? "warn" : phase === "saved" && now - agent!.seenAt < SAVED_FLASH_MS ? "saved" : null;
  // a glow that ends fades out first
  const [shown, setShown] = useState<{ tone: string; fading: boolean } | null>(null);
  useEffect(() => {
    if (tone) return void setShown({ tone, fading: false });
    if (!shown || shown.fading) return;
    setShown({ ...shown, fading: true });
    const t = setTimeout(() => setShown(null), 190);
    return () => clearTimeout(t);
  }, [tone]); // eslint-disable-line react-hooks/exhaustive-deps -- only the tone drives it
  if (!shown) return null;
  return <span className="ap-clip" data-tone={shown.tone} data-fading={shown.fading ? "" : undefined} aria-hidden data-testid={`agent-glow:${sceneId}`} />;
}
