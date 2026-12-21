/**
 * The camera view: the stage filmed without the scene's camera, with what the camera does drawn over it. The frame it
 * films at the playhead (solid), the path of the frame centre over the scene (dashed), and its stops as numbered marks.
 */
import { useState, type PointerEvent as RPointerEvent } from "react";
import { OVERLAY_SHOTS, cameraAt, elementAt, frameRect, rectToStage, toComposition, toStage, type CameraPlan } from "@mosio/player";
import { Button, Tip } from "@mosio/ui";
import { LayoutCrosshair } from "@mosio/ui/icons";
import { useMosioPlayer } from "../context.tsx";
import { usePlayerState, usePresentedFrame, useViewport } from "../hooks.ts";

export function CameraToggle() {
  const p = useMosioPlayer();
  const on = usePlayerState((s) => s.camera.on);
  return (
    <Tip label="Camera view: the whole stage without the camera, with the frame it films, its path and its stops">
      <Button variant={on ? "strong" : "outline"} size="lg" aria-pressed={on} onClick={() => p.setCameraView(!on)} data-testid="camera-view-toggle">
        <LayoutCrosshair size={13} />
        <span>Camera</span>
      </Button>
    </Tip>
  );
}

/** the stops of the main shots, numbered in order; `k` is the stop's place in its own shot */
function stopsOf(plan: CameraPlan) {
  return plan.shots.filter((s) => !OVERLAY_SHOTS.has(s.kind)).flatMap((s) => s.stops.map((st, k) => ({ shot: s, stop: st, k })));
}
/** the zoom a stop is filmed at: when its tour stop lands, else at the end of its shot */
function zoomAt(plan: CameraPlan, shot: CameraPlan["shots"][number], stop: CameraPlan["shots"][number]["stops"][number]) {
  const t = shot.at + (stop.start !== undefined ? stop.start + (stop.move ?? 0) : shot.dur);
  return cameraAt(plan, t)?.z ?? 1;
}

export function CameraOverlay() {
  const p = useMosioPlayer();
  const [drag, setDrag] = useState<{ i: number; x: number; y: number; x0: number; y0: number } | null>(null);
  const cam = usePlayerState((s) => s.camera);
  const rate = usePlayerState((s) => s.rate);
  const frame = usePresentedFrame();
  const vp = useViewport();
  if (!cam.on) return null;
  const plan = cam.plan;
  const note = cam.error ?? (plan ? plan.error?.message ?? null : cam.sceneId ? "No camera in this scene" : null);
  if (!plan) return note ? <CameraNote text={note} /> : null;
  const fps = rate.num / rate.den;
  const t = (frame - cam.sceneStart) / fps;
  const now = cameraAt(plan, t);
  const r = now ? rectToStage(vp, toRect(frameRect(plan, now))) : null;
  const pts = plan.path.map((q) => toStage(vp, q.cx, q.cy));
  const stops = stopsOf(plan);
  return (
    <div className="pointer-events-none absolute inset-0" data-testid="camera-overlay">
      <svg className="absolute inset-0 h-full w-full overflow-visible">
        {pts.length > 1 && <polyline points={pts.map((q) => `${q.x},${q.y}`).join(" ")} fill="none" stroke="var(--accent-blue-text)" strokeWidth={1.5} strokeDasharray="4 4" opacity={0.8} data-testid="camera-path" />}
        {stops.map(({ stop }, i) => {
          const b = rectToStage(vp, toRect(stop.box));
          return <rect key={`b${i}`} x={b.x} y={b.y} width={b.width} height={b.height} rx={3} fill="none" stroke="var(--accent-amber)" strokeWidth={1} strokeDasharray="2 3" />;
        })}
        {r && (
          <g data-testid="camera-frame">
            <rect x={r.x} y={r.y} width={r.width} height={r.height} fill="none" stroke="var(--accent-blue)" strokeWidth={2} />
            <circle cx={r.x + r.width / 2} cy={r.y + r.height / 2} r={3} fill="var(--accent-blue)" />
          </g>
        )}
      </svg>
      {stops.map(({ shot, stop, k }, i) => {
        const home = toStage(vp, stop.box.x + stop.box.w / 2, stop.box.y + stop.box.h / 2);
        const c = drag?.i === i ? { x: drag.x, y: drag.y } : home;
        const label = `${i + 1}${stop.ids.length ? ` · ${stop.ids.join(", ")}` : ""}${stop.hold !== undefined ? ` · hold ${stop.hold.toFixed(1)} s` : ""} · drag onto another element to aim there, or off it to shift the framing`;
        const local = (e: RPointerEvent) => {
          const r = (e.currentTarget.parentElement as HTMLElement).getBoundingClientRect();
          return { x: e.clientX - r.left, y: e.clientY - r.top };
        };
        return (
          <div
            key={`s${i}`}
            title={label}
            data-testid="camera-stop"
            role="button"
            aria-label={`Camera stop ${i + 1}${stop.ids.length ? `: ${stop.ids.join(", ")}` : ""}`}
            className="pointer-events-auto absolute flex size-5 -translate-x-1/2 -translate-y-1/2 cursor-grab touch-none items-center justify-center rounded-full border border-surface-ground bg-accent-amber font-sans text-[11px] font-bold text-surface-ground tabular-nums active:cursor-grabbing"
            style={{ left: c.x, top: c.y }}
            onPointerDown={(e) => {
              e.currentTarget.setPointerCapture(e.pointerId);
              const q = local(e);
              setDrag({ i, x: home.x, y: home.y, x0: q.x, y0: q.y });
            }}
            onPointerMove={(e) => {
              if (drag?.i !== i) return;
              const q = local(e);
              setDrag({ ...drag, x: home.x + q.x - drag.x0, y: home.y + q.y - drag.y0 });
            }}
            onPointerUp={() => {
              if (drag?.i !== i) return;
              setDrag(null);
              // a click is not a drag: 3 px of slack
              if (Math.hypot(drag.x - home.x, drag.y - home.y) < 3 || !cam.sceneId) return;
              const to = toComposition(vp, drag.x, drag.y), from = toComposition(vp, home.x, home.y);
              p.events.emit("camerastop", { sceneId: cam.sceneId, shot: shot.index, stop: k, ids: stop.ids, target: elementAt(plan, to.x, to.y, stop.ids), to, delta: { x: to.x - from.x, y: to.y - from.y }, zoom: zoomAt(plan, shot, stop) });
            }}
            onPointerCancel={() => setDrag(null)}
          >
            {i + 1}
          </div>
        );
      })}
      {r && now && (
        <div className="absolute flex h-5 items-center rounded-sm bg-accent-blue px-1.5 font-sans text-[11px] font-semibold text-text-on-accent tabular-nums" style={{ left: r.x, top: Math.min(vp.stageH - 22, r.y + r.height + 4) }}>
          camera {now.z.toFixed(2)}×
        </div>
      )}
      {note && <CameraNote text={note} />}
    </div>
  );
}

const toRect = (b: { x: number; y: number; w: number; h: number }) => ({ x: b.x, y: b.y, width: b.w, height: b.h });

function CameraNote({ text }: { text: string }) {
  return (
    <div className="pointer-events-none absolute left-3 top-10 max-w-[60%] rounded-md border border-border-strong bg-surface-card px-2 py-1 font-sans text-[11px] text-text-secondary" data-testid="camera-note">
      {text}
    </div>
  );
}
