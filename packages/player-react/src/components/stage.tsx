/** Stage + overlays (design: "Stage" dot grid, "Program Frame", selection outline, markup, pins, safe zone). */
import { useEffect, useRef, useState, type ReactNode } from "react";
import { SAFE_AREA_PRESETS, denorm, formatShort, intersectsUnsafe } from "@mosio/protocol";
import { rectToStage, toStage, type Annotation, type Player } from "@mosio/player";
import { useMosioPlayer } from "../context.tsx";
import { useElementSelection, usePlayerState, usePresentedFrame, useRenderCount, useViewport } from "../hooks.ts";
import { Button, cn } from "@mosio/ui";
import { LayoutMaximize2, StatusAlertTriangle } from "@mosio/ui/icons";
import { CameraOverlay } from "./camera.tsx";

export function PlayerStage({ className, children, showFrameLabel = true, showExpand = true, revisionLabel, sceneLabel, lang = "en" }: { className?: string; children?: ReactNode; showFrameLabel?: boolean; showExpand?: boolean; revisionLabel?: string; /** a scene's display name (default: its id) */ sceneLabel?: (sceneId: string) => string; /** the language of the status chips ("id": the Indonesian Review) */ lang?: StageLang }) {
  useRenderCount("PlayerStage");
  const p = useMosioPlayer();
  const host = useRef<HTMLDivElement>(null);
  useEffect(() => {
    host.current!.appendChild(p.root);
    // a frame asked for while this stage was away (Compare open) is drawn now
    p.unpark();
    return () => (p.root.remove(), p.park());
  }, [p]);
  return (
    <div className={cn("mosio-stage-grid relative min-h-0 flex-1 overflow-hidden", className)} data-testid="player-stage">
      <FrameChrome />
      <div ref={host} className="absolute inset-0" />
      <StageOverlays />
      <CameraOverlay />
      {showFrameLabel && <StageFrameLabel revisionLabel={revisionLabel} />}
      {showExpand && (
        <Button variant="ghost" size="icon-sm" aria-label="Fullscreen" className="absolute right-3 top-2.5" onClick={() => void p.requestFullscreen().catch(() => {})}>
          <LayoutMaximize2 size={14} />
        </Button>
      )}
      <StatusChips sceneLabel={sceneLabel} lang={lang} />
      {children}
    </div>
  );
}

/** rounded program frame with the design's ring + drop shadow, drawn under the composition */
function FrameChrome() {
  const p = useMosioPlayer();
  const vp = useViewport();
  useEffect(() => {
    p.composition.style.borderRadius = `${8 / vp.scale}px`;
  }, [p, vp.scale]);
  return (
    <div
      className="pointer-events-none absolute rounded-lg shadow-[0_0_0_1px_var(--border-strong),0_20px_40px_var(--effect-drop-shadow)]"
      style={{ left: vp.offsetX, top: vp.offsetY, width: vp.compW * vp.scale, height: vp.compH * vp.scale }}
    />
  );
}

export function StageFrameLabel({ revisionLabel }: { revisionLabel?: string }) {
  useRenderCount("StageFrameLabel");
  const frame = usePresentedFrame();
  const rev = usePlayerState((s) => s.revisionId);
  const kind = usePlayerState((s) => s.provider);
  const exact = usePlayerState((s) => !!s.capabilities?.exact);
  const q = kind === "exact-frame" ? (exact ? "exact" : "exact (mock)") : kind === "final-export" ? "export" : kind === "media-proxy" ? "proxy" : "live";
  return (
    <div className="pointer-events-none absolute left-4 top-3 flex items-center gap-1.5">
      <span data-testid="frame-label" className="font-sans text-xs text-text-secondary">
        {revisionLabel ?? rev ?? "working"} · frame {frame} · {q}
      </span>
    </div>
  );
}

export type StageLang = "en" | "id";
/** plain words for preview errors people meet; the code and message stay next to them */
const FRIENDLY_EN: Record<string, string> = {
  E_PREVIEW_TIMEOUT: "This scene took too long to load in the preview.",
  E_BARRIER_TIMEOUT: "This scene's fonts, images or video did not load in time.",
  E_PREVIEW_UNAVAILABLE: "The preview of this scene is still starting.",
  E_PREVIEW_RELOADED: "The preview of this scene was reloaded.",
  E_PREVIEW_HUNG: "This scene stopped responding (a script may loop forever).",
  E_SCENE_SCRIPT_ERROR: "This scene's code threw an error.",
  E_BRIDGE_CLOSED: "The preview lost its connection to the Studio host.",
  E_REVISION_UNAVAILABLE: "This version could not be loaded to compare.",
};
/** the same in plain Indonesian: what happened, then what to do */
const FRIENDLY_ID: Record<string, string> = {
  E_PREVIEW_TIMEOUT: "Adegan ini terlalu lama dimuat di pratinjau. Klik Coba lagi; kalau tetap lambat, periksa koneksi internet.",
  E_BARRIER_TIMEOUT: "Font, gambar atau video adegan ini belum termuat tepat waktu. Klik Coba lagi; kalau tetap gagal, minta agen memeriksa berkas adegan ini.",
  E_PREVIEW_UNAVAILABLE: "Pratinjau adegan ini masih disiapkan. Tunggu sebentar, lalu klik Coba lagi.",
  E_PREVIEW_RELOADED: "Pratinjau adegan ini dimuat ulang. Klik Coba lagi kalau gambarnya belum muncul.",
  E_PREVIEW_HUNG: "Adegan ini berhenti merespons di pratinjau, mungkin karena kodenya berputar tanpa henti atau terlalu berat. Klik Coba lagi; kalau terulang, minta agen memperbaiki adegan ini.",
  E_SCENE_SCRIPT_ERROR: "Kode adegan ini mengalami error. Minta agen memperbaiki adegan ini, lalu klik Coba lagi.",
  E_BRIDGE_CLOSED: "Pratinjau terputus dari Studio. Muat ulang halaman ini.",
  E_REVISION_UNAVAILABLE: "Versi ini tidak bisa dimuat untuk dibandingkan. Klik Selesai lalu buka perbandingan lagi; kalau tetap gagal, versi ini mungkin sudah tidak tersimpan.",
};
/** plain words for a preview error (null when there are none for its code) */
export function friendlyPreviewError(code: string, lang: StageLang = "en"): string | null {
  return (lang === "id" ? FRIENDLY_ID : FRIENDLY_EN)[code] ?? null;
}
const WORDS = {
  en: { friendly: FRIENDLY_EN, lastGood: "showing last good frame", retry: "Retry", details: "Details", hide: "Hide", copy: "Copy", copied: "Copied", loadingPreview: "Loading preview…", loadingScene: "Loading scene", rendering: "Rendering frame…", webglOff: "3D preview unavailable in this browser (WebGL is off). The render shows it." },
  id: { friendly: FRIENDLY_ID, lastGood: "menampilkan frame terakhir yang berhasil:", retry: "Coba lagi", details: "Detail", hide: "Sembunyikan", copy: "Salin", copied: "Tersalin", loadingPreview: "Memuat pratinjau…", loadingScene: "Memuat adegan", rendering: "Menggambar frame…", webglOff: "Pratinjau 3D tidak tersedia di browser ini (WebGL mati). Hasil render tetap menampilkannya." },
} as const;
/** the message without the code it may already start with (a code repeated in front of the sentence reads like a crash) */
const bare = (m: string) => m.replace(/^(?:[EW]_[A-Z0-9_]+:\s*)+/, "");
/** the chip's one line: the message's first line, the scene id in front of it dropped (the scene name goes there instead),
 * and any URL cut to its file name (a stack trace full of long scene URLs stays behind Details and Copy) */
export const errorHeadline = (message: string, sceneId?: string) => {
  let first = (message.split(/\r?\n/).find((l) => l.trim()) ?? "").trim();
  if (sceneId && first.startsWith(`${sceneId}: `)) first = first.slice(sceneId.length + 2);
  first = first.replace(/\b(?:https?|blob|file):\/\/[^\s)'"]+/g, (u) => (u.split(/[?#]/)[0] ?? u).split("/").filter(Boolean).pop() ?? u);
  return first.length > 200 ? `${first.slice(0, 199)}…` : first;
};

/** a pending flag that shows after 150 ms and, once shown, stays at least 300 ms: fast frames never flash a chip */
export function useDelayedFlag(on: boolean) {
  const [shown, setShown] = useState(false);
  const since = useRef(0);
  useEffect(() => {
    if (on) {
      const t = setTimeout(() => ((since.current = Date.now()), setShown(true)), 150);
      return () => clearTimeout(t);
    }
    if (!shown) return;
    const t = setTimeout(() => setShown(false), Math.max(0, 300 - (Date.now() - since.current)));
    return () => clearTimeout(t);
  }, [on, shown]);
  return shown;
}

function StatusChips({ sceneLabel, lang = "en" }: { sceneLabel?: (sceneId: string) => string; lang?: StageLang }) {
  const w = WORDS[lang];
  const FRIENDLY: Record<string, string> = w.friendly;
  const { status, buffering, error, loading, webglOff } = usePlayerState(
    (s) => ({ status: s.status, buffering: s.buffering, error: s.error, loading: s.loadingScenes.join("\n"), webglOff: s.provider === "live-html" && s.diagnostics.some((d) => d.code === "W_WEBGL_UNAVAILABLE") }),
    (a, b) => a.status === b.status && a.buffering === b.buffering && a.error === b.error && a.loading === b.loading && a.webglOff === b.webglOff,
  );
  const p = useMosioPlayer();
  const pending = useDelayedFlag(buffering && !error && status !== "loading");
  const [copied, setCopied] = useState(false);
  const [details, setDetails] = useState(false);
  if (status === "loading") return <Chip>{w.loadingPreview}</Chip>;
  if (error) {
    const message = bare(error.message);
    const text = `${error.code}: ${message}`;
    const scene = error.sceneId ? (sceneLabel?.(error.sceneId) ?? error.sceneId) : "";
    const headline = errorHeadline(message, error.sceneId);
    const more = message.trim() !== headline;
    return (
      <Chip tone="error" testId="player-error" interactive>
        <StatusAlertTriangle size={13} className="mt-px shrink-0 self-start text-status-error" />
        <span className="min-w-0 max-w-[520px] break-words select-text">
          {FRIENDLY[error.code] && <span className="font-medium">{FRIENDLY[error.code]} </span>}
          <span className={FRIENDLY[error.code] ? "text-text-secondary" : ""} data-testid="player-error-headline">
            <span className="font-medium">{error.code}</span> {scene && <span className="font-medium">{scene}: </span>}
            {headline}
          </span>
          {p.stats.lastGood && <span className="text-text-secondary"> · {w.lastGood} {p.stats.lastGood.frame}</span>}
          {details && (
            <pre data-testid="player-error-details" className="mt-1 max-h-40 overflow-auto whitespace-pre-wrap break-all font-mono text-[10px] text-text-secondary">
              {message}
            </pre>
          )}
        </span>
        <button
          type="button"
          className="shrink-0 self-start rounded-sm px-1 text-[11px] text-text-primary outline-none hover:underline focus-visible:ring-2 focus-visible:ring-accent-blue-edge"
          onClick={() => void p.reload().catch(() => {})}
          data-testid="player-error-retry"
        >
          {w.retry}
        </button>
        {more && (
          <button
            type="button"
            aria-expanded={details}
            className="shrink-0 self-start rounded-sm px-1 text-[11px] text-text-secondary outline-none hover:text-text-primary focus-visible:ring-2 focus-visible:ring-accent-blue-edge"
            onClick={() => setDetails((d) => !d)}
            data-testid="player-error-details-toggle"
          >
            {details ? w.hide : w.details}
          </button>
        )}
        <button
          type="button"
          className="shrink-0 self-start rounded-sm px-1 text-[11px] text-text-secondary outline-none hover:text-text-primary focus-visible:ring-2 focus-visible:ring-accent-blue-edge"
          onClick={() => void navigator.clipboard?.writeText(text).then(() => (setCopied(true), setTimeout(() => setCopied(false), 1500)), () => {})}
          data-testid="player-error-copy"
        >
          {copied ? w.copied : w.copy}
        </button>
      </Chip>
    );
  }
  // a scene's document is still loading its fonts, images and video (first visit, a slow link): say which
  const names = loading ? loading.split("\n").map((id) => sceneLabel?.(id) ?? id).join(", ") : "";
  if (pending) return <Chip testId="player-pending">{names ? `${w.loadingScene} ${names}…` : w.rendering}</Chip>;
  // no WebGL in this browser: the scenes run without their 3D, which the render draws (not an error in the video)
  if (webglOff) return <Chip testId="player-webgl-off">{w.webglOff}</Chip>;
  return null;
}

function Chip({ children, tone, testId, interactive }: { children: ReactNode; tone?: "error"; testId?: string; interactive?: boolean }) {
  return (
    <div
      data-testid={testId}
      className={cn(
        "absolute bottom-3 left-4 flex items-center gap-1.5 rounded-lg border px-2.5 py-1.5 font-sans text-xs text-text-primary shadow-[0_10px_15px_var(--effect-drop-shadow)]",
        // a long message (a stack trace) scrolls inside the chip: it never grows past the top of the stage and hides its first line
        interactive ? "pointer-events-auto max-h-[calc(100%-24px)] max-w-[calc(100%-32px)] items-start overflow-y-auto overscroll-contain" : "pointer-events-none",
        // opaque: a see-through tint let the video frame behind it wash the text out (8% red over the card keeps every line AA)
        tone === "error" ? "border-status-error bg-[color-mix(in_srgb,var(--status-error)_8%,var(--surface-card))]" : "border-border-strong bg-surface-card",
      )}
    >
      {children}
    </div>
  );
}

const shortId = (id: string) => id.split("/").pop() ?? id;

export function StageOverlays() {
  useRenderCount("StageOverlays");
  const vp = useViewport();
  const { tool, selection, hover, annotations, draft, activeAnnotation } = useElementSelection();
  const safe = usePlayerState((s) => s.safeArea);
  const rate = usePlayerState((s) => s.rate);
  const preset = SAFE_AREA_PRESETS.find((x) => x.id === safe);
  const sel = selection?.pick.rect ? rectToStage(vp, selection.pick.rect) : null;
  const hov = tool === "select" && hover?.rect && hover.element_id !== selection?.pick.element_id ? rectToStage(vp, hover.rect) : null;
  const pins = annotations.filter((a) => a.shape.kind === "point");
  return (
    <div className="pointer-events-none absolute inset-0" data-testid="stage-overlays">
      {preset?.unsafe.map((u, i) => {
        const r = rectToStage(vp, denorm(u, vp.compW, vp.compH));
        return <div key={i} className="mosio-hatch absolute" style={{ left: r.x, top: r.y, width: r.width, height: r.height }} />;
      })}
      {preset?.guides.map((g, i) => {
        const r = rectToStage(vp, denorm(g.rect, vp.compW, vp.compH));
        return <div key={`g${i}`} className="absolute border border-dashed border-border-strong" style={{ left: r.x, top: r.y, width: r.width, height: r.height }} />;
      })}
      {hov && <div className="absolute border border-dashed border-accent-blue-text" style={{ left: hov.x, top: hov.y, width: hov.width, height: hov.height }} />}
      {annotations.map((a) => (
        <AnnotationMark key={a.id} a={a} index={pins.indexOf(a)} vp={vp} />
      ))}
      {draft?.kind === "rect" && <BoxMark r={rectToStage(vp, draft.rect)} />}
      {draft?.kind === "freehand" && <Stroke points={draft.points.map((q) => toStage(vp, q.x, q.y))} />}
      {sel && selection && (
        <>
          <div data-testid="selection-outline" className="absolute border-[1.5px] border-accent-blue" style={{ left: sel.x, top: sel.y, width: sel.width, height: sel.height }}>
            {["-left-1 -top-1", "-right-1 -top-1", "-bottom-1 -left-1", "-bottom-1 -right-1"].map((c) => (
              <div key={c} className={cn("absolute size-[7px] border border-accent-blue bg-text-primary", c)} />
            ))}
          </div>
          {selection.pick.element_id && (
            <div className="absolute flex h-5 items-center rounded-sm bg-accent-blue px-1.5" style={{ left: sel.x, top: sel.y - 24 }}>
              <span className="font-sans text-[11px] font-semibold text-text-on-accent">{shortId(selection.pick.element_id)}</span>
            </div>
          )}
          {preset && selection.pick.rect && intersectsUnsafe(selection.pick.rect, preset, vp.compW, vp.compH) && <UnsafeTag x={sel.x + sel.width} y={sel.y - 24} />}
        </>
      )}
      {annotations
        .filter((a) => a.id === activeAnnotation && a.shape.kind !== "freehand")
        .map((a) => (
          <PinNote key={`n${a.id}`} a={a} vp={vp} label={`${a.author.kind === "agent" ? a.author.name ?? "Agent" : "You"} · ${formatShort(a.frame, rate)}`} />
        ))}
    </div>
  );
}

export function UnsafeTag({ x, y }: { x: number; y: number }) {
  return (
    <div className="absolute flex h-5 -translate-x-full items-center rounded-sm bg-text-primary px-1.5" style={{ left: x, top: y }}>
      <span className="font-sans text-[11px] font-semibold text-surface-ground">in unsafe zone</span>
    </div>
  );
}

function BoxMark({ r }: { r: { x: number; y: number; width: number; height: number } }) {
  return <div className="absolute rounded-sm border-2 border-dashed border-accent-blue-text bg-accent-blue-glow" style={{ left: r.x, top: r.y, width: r.width, height: r.height }} />;
}

function Stroke({ points }: { points: { x: number; y: number }[] }) {
  return (
    <svg className="absolute inset-0 h-full w-full overflow-visible">
      <polyline points={points.map((q) => `${q.x},${q.y}`).join(" ")} fill="none" stroke="var(--accent-blue-text)" strokeWidth={2.5} strokeLinecap="round" strokeLinejoin="round" />
    </svg>
  );
}

function AnnotationMark({ a, index, vp }: { a: Annotation; index: number; vp: ReturnType<typeof useViewport> }) {
  const p = useMosioPlayer();
  if (a.shape.kind === "rect") return <BoxMark r={rectToStage(vp, a.shape.rect)} />;
  if (a.shape.kind === "freehand") return <Stroke points={a.shape.points.map((q) => toStage(vp, q.x, q.y))} />;
  const c = toStage(vp, a.shape.at.x, a.shape.at.y);
  return (
    <button
      type="button"
      data-testid="pin-marker"
      onClick={() => p.store.set({ activeAnnotation: a.id })}
      className="pointer-events-auto absolute flex size-6 -translate-x-1/2 -translate-y-1/2 items-center justify-center rounded-full border-2 border-text-primary bg-accent-blue shadow-[0_2px_6px_var(--effect-drop-shadow)]"
      style={{ left: c.x, top: c.y }}
      aria-label={`Annotation ${index + 1}`}
    >
      <span className="font-sans text-xs font-bold text-text-on-accent">{index + 1}</span>
    </button>
  );
}

function PinNote({ a, vp, label }: { a: Annotation; vp: ReturnType<typeof useViewport>; label: string }) {
  const p = useMosioPlayer();
  const anchor = a.shape.kind === "point" ? toStage(vp, a.shape.at.x, a.shape.at.y) : a.shape.kind === "rect" ? toStage(vp, a.shape.rect.x, a.shape.rect.y + a.shape.rect.height) : { x: 0, y: 0 };
  const [draft, setDraft] = useState(a.note);
  return (
    <div
      data-testid="pin-note"
      className="pointer-events-auto absolute flex w-[180px] flex-col gap-1 rounded-lg border border-border-strong bg-surface-card p-2.5 shadow-[0_10px_15px_var(--effect-drop-shadow)]"
      style={{ left: Math.min(anchor.x + 14, vp.stageW - 190), top: Math.min(anchor.y + 14, vp.stageH - 110) }}
    >
      <span className="font-sans text-xs font-medium text-text-primary">{label}</span>
      <textarea
        aria-label="Annotation note"
        value={draft}
        placeholder="Describe the change…"
        onChange={(e) => setDraft(e.target.value)}
        onBlur={() => p.interaction.updateNote(a.id, draft)}
        rows={2}
        className="resize-none bg-transparent font-sans text-xs leading-[1.4] text-text-secondary outline-none placeholder:text-text-secondary/60"
      />
    </div>
  );
}

export type { Player };
