/**
 * The Studio media timeline: @mosio/media-react MediaTimeline over the SDK `media.*` methods (createSdkMediaClient on
 * the Studio's own MosioClient, so edits share its HEAD/tree tracking). Tracks and clips with filmstrips and
 * waveforms, captions, trim/move/split and clip actions through `media.edit` (runtime write lock, post-write tree),
 * track mute/solo, the per-window cache lane, the Player playhead, and proxy playback of the selected footage clip in
 * the Player. The selection and the edit path are shared with the inspector through the media session.
 */
import { useCallback, useEffect, useMemo, useRef, useState, useSyncExternalStore } from "react";
import { CLASSIC_LAYOUT } from "../state/features.ts";
import { useSceneStills } from "../state/stills.ts";
import { createSdkMediaClient, type Clip, type MediaEdit, type SdkLike } from "@mosio/media";
import { MediaTimeline, useMediaProject, type ClipAction, type TimelineTrack } from "@mosio/media-react";
import { MediaProvider, OVERLAY_SHOTS } from "@mosio/player";
import { deriveTimeline, sceneBlocks, sceneDropIndex } from "@mosio/protocol";
import { Button, Callout, Tag, Toolbar, ToolbarDivider, ToolbarSpacer } from "@mosio/ui";
import { ActionsMinus, ActionsPlus, MediaFilm, MediaPlay } from "@mosio/ui/icons";
import { useStudio, useStudioContext } from "../state/react.ts";
import type { TimelineSlotProps } from "./types.ts";

type SceneTimes = { scene: string; points: { label: string; default: number; value: number; overridden: boolean }[] };
type TimesApi = { list(): Promise<{ scenes: SceneTimes[] }>; set(scene: string, label: string, seconds: number | null): Promise<unknown> };

const ZOOM_MIN = 0.05;
const ZOOM_MAX = 8;

function useThrottledFrame(player: TimelineSlotProps["player"]) {
  const [f, setF] = useState(() => player.frame.get());
  useEffect(() => {
    let last = 0;
    let t: ReturnType<typeof setTimeout> | null = null;
    const off = player.frame.subscribe((frame) => {
      const playing = player.store.get().playing;
      const now = performance.now();
      if (!playing || now - last >= 80) {
        last = now;
        if (t) (clearTimeout(t), (t = null));
        setF(frame);
      } else if (!t) {
        t = setTimeout(() => ((t = null), (last = performance.now()), setF(player.frame.get())), 80 - (now - last));
      }
    });
    return () => {
      off();
      if (t) clearTimeout(t);
    };
  }, [player]);
  return f;
}

export function MediaTimelineSlot({ player, sdk, projectId, snapshot, media, seek, onEdited, extraLanes, trackOverlays }: TimelineSlotProps) {
  const client = useMemo(() => createSdkMediaClient(sdk as unknown as SdkLike), [sdk]);
  const m = useMediaProject(client, projectId);
  // while the video plays the playhead moves 30-60 times a second; the whole timeline (clips, waveforms) re-renders with
  // it, so during playback it follows at ~12 fps. Paused, scrubbing and seeking stay frame-exact.
  const playhead = useThrottledFrame(player);
  const provider = useSyncExternalStore(player.store.subscribe.bind(player.store), () => player.store.get().provider);
  // the Player's in/out range (I / O, X clears) shades the lanes
  const range = useSyncExternalStore(player.store.subscribe.bind(player.store), () => player.store.get().range);
  // the camera view adds a lane: one chip per shot of the scene under the playhead (its plan comes from the preview)
  const camera = useSyncExternalStore(player.store.subscribe.bind(player.store), () => player.store.get().camera);
  const [selected, setSelected] = useState<string | null>(null);
  const [zoom, setZoom] = useState(1.5);
  const wrap = useRef<HTMLDivElement>(null);
  const p = m.project;
  // selecting an element in the Player hands the inspector back to it
  const elementSelected = useStudio((s) => s.selection !== null);
  const canSceneEdit = useStudio((s) => s.connection.capabilities?.features["media.scene_edit"]?.supported === true);
  const { toasts, controller } = useStudioContext();
  const notifyError = (message: string) => void toasts.show({ tone: "error", message });
  const canTimesRead = useStudio((s) => s.connection.capabilities?.features["times.read"]?.supported === true);
  const canTimesWrite = useStudio((s) => s.connection.capabilities?.features["times.write"]?.supported === true);
  const still = useSceneStills(controller, snapshot.scenes, snapshot.revision_id);
  useEffect(() => {
    if (elementSelected) setSelected(null);
  }, [elementSelected]);

  // the project's clips by id, with their track (selection, actions and the inspector need the raw Core clip)
  const clips = useMemo(() => {
    const out = new Map<string, { clip: Clip; trackId: string; trackKind: "video" | "audio" }>();
    for (const t of p?.tracks ?? []) for (const c of t.clips) out.set(c.id, { clip: c, trackId: t.id, trackKind: t.kind });
    return out;
  }, [p]);
  const sel = selected ? (clips.get(selected) ?? null) : null;

  // one stable edit function (the inspector holds it); it always uses the latest hook state
  const latest = useRef({ edit: m.edit, onEdited, markOwnWrite: () => controller.markOwnWrite() });
  latest.current = { edit: m.edit, onEdited, markOwnWrite: () => controller.markOwnWrite() };
  const edit = useCallback(async (e: MediaEdit) => {
    latest.current.markOwnWrite();
    const r = await latest.current.edit(e);
    if (r) latest.current.onEdited();
    return r;
  }, []);

  // publish to the inspector (only when something it shows changed); the edit path exists while the timeline is mounted
  useEffect(() => {
    media.set({ project: p, assets: m.assets, busy: m.busy, lastEdit: m.lastEdit, selected: sel, edit });
  }, [media, p, m.assets, m.busy, m.lastEdit, sel, edit]);
  useEffect(() => () => media.reset(), [media]);
  // an external edit (agent, CLI) changes the snapshot: read the media project again
  useEffect(() => {
    void m.refresh();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [snapshot]);

  // scene edits are based on the project as this timeline shows it; when it changed meanwhile (E_REVISION_CONFLICT,
  // e.g. an agent edit), re-read so the next drag starts from the current scene order
  const sceneEdit = async (e: MediaEdit) => {
    if (await edit(e)) return;
    await (sdk as unknown as { project(id: string): { snapshot?: () => Promise<unknown> } }).project(projectId).snapshot?.().catch(() => {});
    void m.refresh();
  };

  // named time points (`__mosio.at(label, seconds)` in scene code): one draggable marker each, on the Motion track
  const timesApi = canTimesRead ? (sdk as unknown as { project(id: string): { times?: TimesApi } }).project(projectId).times ?? null : null;
  const [times, setTimes] = useState<SceneTimes[]>([]);
  const loadTimes = useCallback(() => {
    if (!timesApi) return setTimes([]);
    timesApi.list().then((r) => setTimes(r.scenes), () => setTimes([]));
  }, [timesApi]);
  useEffect(loadTimes, [loadTimes, snapshot]);
  const tracks = useMemo<TimelineTrack[]>(() => {
    if (!p || !times.length) return m.tracks;
    const blocks = sceneBlocks(p.scenes, p.transitions ?? []);
    return m.tracks.map((t) => {
      if (t.kind !== "motion") return t;
      const markers = times.flatMap((st) => {
        const b = blocks.find((x) => x.id === st.scene);
        if (!b) return [];
        return st.points.map((pt) => ({ id: `${st.scene}:${pt.label}`, label: pt.label, frame: b.start + Math.round(pt.value * p.fps), min: b.start, max: b.end - 1, overridden: pt.overridden }));
      });
      return { ...t, markers };
    });
  }, [m.tracks, times, p]);
  const moveMarker = async (markerId: string, frame: number | null) => {
    if (!timesApi || !p) return;
    const [scene, label] = [markerId.slice(0, markerId.indexOf(":")), markerId.slice(markerId.indexOf(":") + 1)];
    const b = sceneBlocks(p.scenes, p.transitions ?? []).find((x) => x.id === scene);
    if (!b) return;
    try {
      controller.markOwnWrite();
      await timesApi.set(scene, label, frame === null ? null : Math.max(0, (frame - b.start) / p.fps));
      onEdited();
    } catch (e) {
      notifyError(`Moving "${label}" failed: ${e instanceof Error ? e.message : String(e)}`);
    }
    loadTimes();
  };

  const onAction = (clipId: string, a: ClipAction) => {
    const c = clips.get(clipId)?.clip;
    if (!c) return;
    if (a === "split") void edit({ op: "split", clip: clipId, at: playhead });
    if (a === "freeze") void edit({ op: "freeze", clip: clipId, at: playhead, frames: 15 });
    if (a === "trim-to-playhead") void edit({ op: "trim", clip: clipId, tail: c.start + c.frames - playhead });
    if (a === "mute" || a === "unmute") void edit({ op: a, clip: clipId });
    if (a === "crossfade") void edit({ op: "transition", clip: clipId, kind: "crossfade", frames: 15 });
    if (a === "remove-transition") void edit({ op: "transition", clip: clipId, kind: "none" });
    if (a === "reveal") setSelected(clipId);
  };

  const footage = sel && sel.trackKind === "video" && m.assets.find((a) => a.path === sel.clip.src)?.info?.kind === "video" ? sel.clip.src : null;
  const proxyOn = provider === "media-proxy";
  const toggleProxy = () => void player.setProvider(proxyOn || !footage ? "live-html" : new MediaProvider("proxy", { path: footage })).catch(() => {});

  // scene blocks read as the story: the scene's name (its title, else its file) and a still at the start. Memoised:
  // the timeline re-renders with the playhead, and fresh track objects would redraw every clip and waveform.
  const thumbKey = snapshot.scenes.map((x) => still(x) ?? "").join("|");
  const shown = useMemo(
    () =>
      tracks.map((t) =>
        t.kind !== "motion"
          ? t
          : {
              ...t,
              // the review UI names the scene track "Visual"
              ...(CLASSIC_LAYOUT ? null : { name: "Visual" }),
              clips: t.clips.map((c) => {
                const sc = snapshot.scenes.find((x) => `scene:${x.id}` === c.id) as ((typeof snapshot.scenes)[number] & { title?: string }) | undefined;
                if (!sc) return c;
                const thumb = CLASSIC_LAYOUT ? still(sc) : null;
                return { ...c, name: sc.title?.trim() || c.name, ...(thumb ? { thumb } : {}) };
              }),
            },
      ),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [tracks, snapshot.scenes, thumbKey],
  );

  const withCamera = useMemo<TimelineTrack[]>(() => {
    if (!camera.on || !camera.plan) return shown;
    const r = snapshot.composition.rate, fps = r.num / r.den;
    // parallax is a layer effect for the whole scene, not a shot: as a chip it would cover the shots on the lane.
    // Shake and handheld ride on a shot, so they go first and the main shots draw over them.
    const shots = camera.plan.shots.filter((sh) => sh.kind !== "parallax").sort((a, b) => Number(!OVERLAY_SHOTS.has(a.kind)) - Number(!OVERLAY_SHOTS.has(b.kind)));
    const clips = shots.map((sh) => ({
      id: `camera:${camera.sceneId}:${sh.index}`,
      name: sh.stops.length > 1 ? `${sh.kind} · ${sh.stops.length} stops` : sh.kind,
      kind: "caption" as const,
      start: camera.sceneStart + Math.round(sh.at * fps),
      frames: Math.max(1, Math.round((sh.dur > 0 ? sh.dur : Math.max(camera.plan!.end, 0.5)) * fps)),
      note: `shot #${sh.index}`,
    }));
    return [...shown, { id: "camera", name: "Camera", kind: "camera", icon: "camera", locked: true, compact: true, clips }];
  }, [shown, camera, snapshot.composition.rate]);

  const fitTotal = m.plan?.total_frames ?? deriveTimeline(snapshot).total_frames;
  // Fit: the whole video across the lanes (the track header column takes 168 px in the panel workspace)
  const fit = useCallback(() => {
    const w = (wrap.current?.clientWidth ?? 0) - (CLASSIC_LAYOUT ? 168 : 0) - 24;
    if (w > 0 && fitTotal > 0) setZoom(Math.min(ZOOM_MAX, Math.max(ZOOM_MIN, w / fitTotal)));
  }, [fitTotal]);
  // a timeline narrower than 480 px opens at 2.5x the fit, so a clip is still a thing you can hit with a finger
  const openZoom = useCallback(() => {
    const w = (wrap.current?.clientWidth ?? 0) - 24;
    if (!CLASSIC_LAYOUT && w > 0 && w + 24 < 480 && fitTotal > 0) setZoom(Math.min(ZOOM_MAX, Math.max(ZOOM_MIN, (w / fitTotal) * 2.5)));
    else fit();
  }, [fit, fitTotal]);
  // a project opens fitted, once
  const fitted = useRef<string | null>(null);
  useEffect(() => {
    if (!p || fitted.current === projectId) return;
    fitted.current = projectId;
    requestAnimationFrame(openZoom);
  }, [p, projectId, openZoom]);

  if (!p) {
    return (
      <div className="flex flex-col gap-2 p-4 text-xs text-text-secondary" data-testid="media-timeline-loading">
        {m.error ? <Callout tone="error">{m.error}</Callout> : "Loading media timeline…"}
      </div>
    );
  }
  const total = m.plan?.total_frames ?? deriveTimeline(snapshot).total_frames;
  return (
    <div ref={wrap} className="flex min-h-0 flex-1 flex-col" data-testid="studio-media-timeline">
      <MediaTimeline
        fps={p.fps}
        totalFrames={total}
        tracks={withCamera}
        pxPerFrame={zoom}
        playhead={playhead}
        range={range}
        selectedClip={selected}
        cache={CLASSIC_LAYOUT ? m.cache : undefined}
        trackHeaders={CLASSIC_LAYOUT}
        slimHeaders={!CLASSIC_LAYOUT}
        extraLanes={extraLanes}
        trackOverlays={trackOverlays}
        onSeek={seek}
        onSelect={setSelected}
        onTrim={(id, edge, d) => void edit(edge === "head" ? { op: "trim", clip: id, head: d } : { op: "trim", clip: id, tail: -d })}
        onMove={(id, d) => {
          const c = clips.get(id)?.clip;
          if (c) void edit({ op: "move", clip: id, to: Math.max(0, c.start + d) });
        }}
        onSceneMove={!canSceneEdit ? undefined : (id, centre) => {
          const scene = id.replace(/^scene:/, "");
          const blocks = sceneBlocks(p.scenes, p.transitions ?? []);
          const from = blocks.find((b) => b.id === scene)?.index;
          const to = sceneDropIndex(blocks, scene, centre);
          if (from !== undefined && to !== from) void sceneEdit({ op: "scene-move", scene, index: to });
        }}
        onSceneRetime={!canSceneEdit ? undefined : (id, frames) => void sceneEdit({ op: "scene-retime", scene: id.replace(/^scene:/, ""), duration: Math.max(1, frames) })}
        onMarkerMove={canTimesWrite ? (_track, id, frame) => void moveMarker(id, frame) : undefined}
        onZoom={(z) => setZoom(Math.min(ZOOM_MAX, Math.max(ZOOM_MIN, z)))}
        onAction={onAction}
        onTrackToggle={(t, what) => {
          const tr = p.tracks?.find((x) => x.id === t);
          if (tr) void edit(what === "mute" ? { op: "track", track: t, mute: !tr.mute } : { op: "track", track: t, solo: !tr.solo });
        }}
        header={
          !CLASSIC_LAYOUT ? (
            <div className="rv-tlh">
              {m.busy && <Tag tone="info">Applying edit…</Tag>}
              {m.error && (
                <button type="button" className="min-w-0 cursor-copy rounded-sm outline-none" title={`${m.error}\n(click to copy the full error)`} onClick={() => void navigator.clipboard?.writeText(m.error ?? "").catch(() => {})}>
                  <Tag tone="error" testId="timeline-error" className="max-w-[420px]">
                    <span className="min-w-0 truncate">{m.error}</span>
                  </Tag>
                </button>
              )}
              <div className="rv-zoom">
                <button type="button" className="rv-ib sm" aria-label="Perkecil" title="Perkecil (Ctrl/⌘ + scroll atau cubit di lajur)" onClick={() => setZoom((z) => Math.max(ZOOM_MIN, z / 1.25))}>
                  −
                </button>
                {/* a log scale: each step of the slider is the same visual change at any zoom */}
                <input
                  type="range"
                  min={0}
                  max={1000}
                  value={Math.round((Math.log(zoom / ZOOM_MIN) / Math.log(ZOOM_MAX / ZOOM_MIN)) * 1000)}
                  onChange={(e) => setZoom(ZOOM_MIN * Math.pow(ZOOM_MAX / ZOOM_MIN, Number(e.target.value) / 1000))}
                  aria-label="Zoom timeline"
                  data-testid="timeline-zoom"
                />
                <button type="button" className="rv-ib sm" aria-label="Perbesar" title="Perbesar (Ctrl/⌘ + scroll atau cubit di lajur)" onClick={() => setZoom((z) => Math.min(ZOOM_MAX, z * 1.25))}>
                  +
                </button>
                <button type="button" className="rv-ib sm txt" style={{ padding: "0 8px", fontSize: 11.5 }} onClick={fit} title="Tampilkan seluruh video" data-testid="timeline-fit">
                  Pas
                </button>
              </div>
            </div>
          ) : (
          <Toolbar height="toolbar" className="bg-surface-raised">
            {CLASSIC_LAYOUT && (
            <span className="text-xs text-text-secondary tabular-nums" data-testid="plan-summary" title="What the next render will do: frames it can reuse from the cache, copy from footage as is, or has to render again">
              {/* a hybrid plan counts reuse / stream copy / composite; a scene-only plan has only its total */}
              {m.plan && typeof m.plan.frames_to_composite === "number"
                ? `Next render: ${m.plan.frames_to_composite} frames to render · ${m.plan.frames_reused + m.plan.frames_to_stream_copy} reused`
                : m.plan
                  ? `${m.plan.total_frames} frames`
                  : ""}
            </span>
            )}
            {CLASSIC_LAYOUT && m.lastEdit?.revision && (
              <Tag tone="info" testId="timeline-last-revision">
                Revision {m.lastEdit.revision.id.slice(0, 8)}
              </Tag>
            )}
            {m.busy && <Tag tone="info">Applying edit…</Tag>}
            {m.error && (
              <button type="button" className="min-w-0 cursor-copy rounded-sm outline-none focus-visible:ring-2 focus-visible:ring-accent-blue-edge" title={`${m.error}\n(click to copy the full error)`} onClick={() => void navigator.clipboard?.writeText(m.error ?? "").catch(() => {})}>
                <Tag tone="error" testId="timeline-error" className="max-w-[420px]">
                  <span className="min-w-0 truncate">{m.error}</span>
                </Tag>
              </button>
            )}
            <ToolbarSpacer />
            {CLASSIC_LAYOUT && <><Button variant={proxyOn ? "active" : "ghost"} size="xs" disabled={!proxyOn && !footage} onClick={toggleProxy} data-testid="timeline-proxy" title={footage ? `Play ${footage} as a light 540p copy in the preview (smooth playback for heavy footage)` : "Select a footage clip first: plays it as a light copy for smooth preview"}>
              {proxyOn ? <MediaPlay size={13} /> : <MediaFilm size={13} />}
              {proxyOn ? "Back to live preview" : "Smooth footage preview"}
            </Button>
            <ToolbarDivider /></>}
            <Button variant="ghost" size="icon-sm" aria-label="Zoom out" title="Zoom out (Ctrl/⌘ + scroll or pinch over the tracks)" onClick={() => setZoom((z) => Math.max(ZOOM_MIN, z / 1.25))}>
              <ActionsMinus size={13} />
            </Button>
            {/* a log scale: each step of the slider is the same visual change at any zoom */}
            <input
              type="range"
              min={0}
              max={1000}
              value={Math.round((Math.log(zoom / ZOOM_MIN) / Math.log(ZOOM_MAX / ZOOM_MIN)) * 1000)}
              onChange={(e) => setZoom(ZOOM_MIN * Math.pow(ZOOM_MAX / ZOOM_MIN, Number(e.target.value) / 1000))}
              aria-label="Timeline zoom"
              title="Zoom (Ctrl/⌘ + scroll or pinch over the tracks)"
              className="h-1 w-24 cursor-pointer accent-(--accent-blue)"
              data-testid="timeline-zoom"
            />
            <Button variant="ghost" size="icon-sm" aria-label="Zoom in" title="Zoom in (Ctrl/⌘ + scroll or pinch over the tracks)" onClick={() => setZoom((z) => Math.min(ZOOM_MAX, z * 1.25))}>
              <ActionsPlus size={13} />
            </Button>
            <Button variant="ghost" size="xs" onClick={fit} title="Show the whole video" data-testid="timeline-fit">
              Fit
            </Button>
          </Toolbar>
          )
        }
      />
    </div>
  );
}
