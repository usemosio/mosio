/**
 * Top bar: left panel toggle, logo, project (menu: open another, recent); in the centre the view switch (Review /
 * Storyboard); on the right the version menu, Export and the right panel toggle. While comparing a version, a chip
 * says so and leaves with one click.
 */
import { openFeedback, telemetryOn } from "../telemetry.ts";
import { useEffect, useRef, useState } from "react";
import { Button, Menu, Popover, Tag, Tip, cn, MosioLogo } from "@mosio/ui";
import { HugeArrowDown as ArrowsChevronDown, HugeDownload, HugeSidebarLeft as LayoutSidebar } from "@mosio/ui/icons";
import type { RevisionInfoData } from "@mosio/protocol";
import { humanError } from "../state/errors.ts";
import { useStudio, useStudioContext } from "../state/react.ts";
import { useAppTier } from "../state/app-width.tsx";
import { useNotes } from "../notes/use-notes.ts";
import { agoId, isTerminal, renderFraction, versionNumber, versionsOf, type RenderJobView } from "../state/model.ts";
import { SHORTCUTS } from "../state/shortcuts.ts";
import { CLASSIC_LAYOUT, STUDIO_CREATE } from "../state/features.ts";
import { VersionList, authorName } from "../panels/VersionList.tsx";
import { ChangesTab } from "../panels/ChangesTab.tsx";
import { Seg } from "../panels/Seg.tsx";
import { runtimeName } from "../host/index.ts";

const FOCUS = "outline-none focus-visible:ring-2 focus-visible:ring-accent-blue-edge";

export function TopBar() {
  const { controller, workspace } = useStudioContext();
  const project = useStudio((s) => s.project);
  const mode = useStudio((s) => s.mode);
  const recents = useStudio((s) => s.host.info?.recents ?? []);
  const ui = useStudio((s) => s.host.info?.ui);
  const listed = useStudio((s) => (s.host.info?.ui?.homeUrl ? undefined : s.host.info?.projects));
  const others = ui?.homeUrl ? [] : listed ? recents.filter((r) => !listed.some((p) => p.projectId === r.projectId)) : recents;
  const conn = useStudio((s) => s.connection);
  const tier = useAppTier();
  const [, bump] = useState(0);
  // panels open and close outside React state (the workspace owns them): re-read after a mode change
  useEffect(() => controller.store.select((s) => s.mode, () => setTimeout(() => bump((x) => x + 1), 0)), [controller]);
  const snap = project?.snapshot;
  const toggle = (id: "navigator" | "inspector") => {
    workspace.current?.toggle(id);
    bump((x) => x + 1);
  };
  const isOpen = (id: string) => workspace.current?.isOpen(id) ?? false;
  const view = mode === "storyboard" ? "storyboard" : "review";
  return (
    <header className="rv-header relative flex h-(--layout-top-bar) min-w-0 shrink-0 items-center gap-2 border-b border-border-default bg-surface-raised px-3 font-sans @min-[768px]:px-5" data-testid="top-bar">
      {/* the Mosio logo; the wordmark takes the text colour, so it reads on both themes */}
      {/* a phone keeps the bar for the controls: the logo and its divider show from 640 px */}
      <MosioLogo markOnly={tier === "phone"} className="rv-logo h-6 w-auto shrink-0 text-text-primary" testId="brand-logo" />
      <div className="rv-logo-div h-5 w-px shrink-0 bg-border-strong" />
      <Menu
        trigger={
          <button type="button" data-testid="project-switcher" className={cn("rv-proj flex h-8 min-w-9 max-w-[300px] shrink items-center gap-2 rounded-lg px-2.5 hover:bg-surface-hover", FOCUS)}>
            <span className="truncate text-[15px] font-semibold tracking-[-0.01em] text-text-primary">{project?.name ?? "Pilih video"}</span>
            <ArrowsChevronDown size={14} className="text-text-secondary" />
          </button>
        }
        items={[
          // the web Studio is one video: "back" is the dashboard, and there is no folder to open
          ...(ui?.homeUrl ? [{ id: "back", testId: "menu-back", label: "Kembali ke video", onSelect: () => location.assign(ui.homeUrl!) }] : []),
          // where the video came from (the host names the recipe it started from): the video page shows the same line
          ...(project?.recipe ? [{ id: "recipe", testId: "menu-recipe", label: `Dibuat dari recipe ${project.recipe}`, disabled: true, onSelect: () => {} }] : []),
          ...(ui?.openFolder === false ? [] : [{ id: "open", label: "Open another folder…", hint: SHORTCUTS.openProject, onSelect: () => controller.setDialog("open-project") }]),
          ...(STUDIO_CREATE
            ? [
                { id: "new-video", testId: "menu-new-video", label: "New video…", onSelect: () => controller.setDialog("new-video") },
                { id: "new", label: "New from template…", hint: SHORTCUTS.newProject, onSelect: () => controller.setDialog("new-project") },
              ]
            : []),
          { id: "settings", testId: "menu-settings", label: "Settings…", onSelect: () => controller.setDialog("settings") },
          ...(telemetryOn() ? [{ id: "feedback", testId: "menu-feedback", label: "Send feedback…", onSelect: () => void openFeedback() }] : []),
          { kind: "separator", id: "s1" },
          // the workspace's videos (newest change first), then folders opened from elsewhere; nobody types a path
          ...(listed
            ? [
                { kind: "label" as const, id: "l0", label: "Your videos" },
                ...listed.slice(0, 12).map((p) => ({ id: `video-${p.projectId}`, testId: "switcher-video", label: p.name, hint: p.projectId === project?.id ? "open" : undefined, selected: p.projectId === project?.id, onSelect: () => void controller.openProject(p.projectId).catch(() => {}) })),
                ...(listed.length ? [] : [{ id: "none-v", label: "No videos yet", disabled: true, onSelect: () => {} }]),
              ]
            : []),
          ...(others.length ? [{ kind: "label" as const, id: "l1", label: listed ? "Other folders" : "Recent" }] : []),
          ...others.slice(0, 8).map((r) => ({ id: `recent-${r.projectId}`, label: r.name, hint: r.projectId === project?.id ? "open" : undefined, selected: r.projectId === project?.id, onSelect: () => void controller.openProject(r.projectId).catch(() => {}) })),
          ...(ui?.homeUrl || listed || others.length ? [] : [{ id: "none", label: "No recent projects", disabled: true, onSelect: () => {} }]),
        ]}
      />
      {conn.kind === "mock" ? <Tag tone="warning" testId="runtime-tag">Mock runtime</Tag> : conn.kind === "local" && <span className="sr-only" data-testid="runtime-tag">{runtimeName(conn.kind)}</span>}

      {/* the view switch sits in the middle of the bar: two places, not modes */}
      {snap && (
        <div className="rv-modes shrink-0">
          <Seg
            label="View"
            value={view}
            onChange={(next) => (next === "storyboard" ? controller.setMode("storyboard") : controller.compare(null))}
            items={[
              { value: "review", label: "Review", testId: "view-review" },
              { value: "storyboard", label: "Storyboard", testId: "view-storyboard" },
            ]}
          />
        </div>
      )}
      <div className="rv-break" aria-hidden />
      {view === "review" && snap && <NotesButton onClick={() => toggle("inspector")} />}
      <div className="rv-spacer flex-1" />

      {snap && <VersionMenu />}
      {!CLASSIC_LAYOUT && reviewLink() && <ShareButton />}
      {project && (
        <div className="rv-export flex">
          <ExportButton disabled={!snap} />
        </div>
      )}
      {/* the panel workspace keeps its icon buttons; the review layout has none (theme is a tile of the player menu, notes open from "Catatan") */}
      {CLASSIC_LAYOUT && <ThemeToggle />}
      {CLASSIC_LAYOUT && view === "review" && <PanelToggle id="navigator" label="scenes" shortcut={SHORTCUTS.toggleNavigator} open={isOpen("navigator")} onToggle={() => toggle("navigator")} />}
      {CLASSIC_LAYOUT && view === "review" && <PanelToggle id="inspector" label="feedback" shortcut={SHORTCUTS.toggleInspector} open={isOpen("inspector")} onToggle={() => toggle("inspector")} />}
    </header>
  );
}

/** "Catatan N": opens the notes sheet when the Studio is too narrow for the column (shown by CSS below 1024 px) */
function NotesButton({ onClick }: { onClick: () => void }) {
  const open = useNotes((n) => n.notes.filter((x) => x.status === "open").length);
  return (
    <button type="button" onClick={onClick} className={cn("rv-notesbtn h-8 items-center gap-1.5 rounded-lg border border-border-default px-2.5 text-xs text-text-primary hover:bg-surface-hover", FOCUS)} data-testid="notes-button">
      Catatan <span className="tabular-nums">{open}</span>
    </button>
  );
}

/** the link people review this video at, when the host gives one (`?review=<url>`); without it there is nothing to share */
const reviewLink = (): string | null => {
  try {
    const v = new URLSearchParams(location.search).get("review");
    return v && /^https?:\/\//.test(v) ? v : null;
  } catch {
    return null;
  }
};

/** Bagikan: copies the review link */
function ShareButton() {
  const { toasts } = useStudioContext();
  return (
    <button
      type="button"
      className={cn("rv-pill rv-share", FOCUS)}
      onClick={() =>
        void navigator.clipboard.writeText(reviewLink() ?? "").then(
          () => toasts.show({ tone: "success", message: "Tautan disalin." }),
          () => toasts.show({ tone: "error", message: "Tautan tidak bisa disalin dari sini." }),
        )
      }
      data-testid="topbar-share"
    >
      <svg width="15" height="15" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" aria-hidden>
        <path d="M8 10V2M5 5l3-3 3 3M3 9v4.5h10V9" />
      </svg>
      <span className="rv-share-lbl">Bagikan</span>
    </button>
  );
}

function PanelToggle({ id, label, shortcut, open, onToggle }: { id: "navigator" | "inspector"; label: string; shortcut: string; open: boolean; onToggle: () => void }) {
  return (
    <Tip label={`${open ? "Hide" : "Show"} ${label}`} shortcut={shortcut}>
      <button
        type="button"
        aria-pressed={open}
        aria-label={`${label[0]!.toUpperCase()}${label.slice(1)} panel`}
        data-testid={`toggle-${id}`}
        onClick={onToggle}
        className={cn("flex size-8 shrink-0 items-center justify-center rounded-md text-text-secondary hover:bg-surface-hover hover:text-text-primary", FOCUS, open && "text-text-primary")}
      >
        <LayoutSidebar size={15} className={id === "inspector" ? "-scale-x-100" : undefined} />
      </button>
    </Tip>
  );
}

/**
 * The version chip: "v3 · Agen". It opens the version list (newest first); picking an older one shows it read-only in
 * the preview, with a chip to go back to the latest. The latest version is the one you edit.
 */
function VersionMenu() {
  const { controller } = useStudioContext();
  const revisions = useStudio((s) => s.project?.revisions ?? []);
  const head = useStudio((s) => s.project?.snapshot?.revision_id ?? null);
  const viewing = useStudio((s) => s.viewing);
  const comparing = useStudio((s) => (s.mode === "review" ? (s.compareWith ?? "prev") : null));
  const [open, setOpen] = useState(false);
  const versions = versionsOf(revisions);
  // a note's revision is not a version of the video: the chip names the newest real version
  const headRev = versions.find((r) => r.id === head) ?? versions[0] ?? null;
  const n = versionNumber(revisions, headRev?.id) ?? versions.length;
  const label = (r: RevisionInfoData) => `v${versionNumber(revisions, r.id) ?? "?"}`;
  const compared = comparing === "prev" ? versions[1] : versions.find((r) => r.id === comparing);
  const shown = viewing?.rev ?? headRev;
  return (
    <div className="rv-version flex items-center gap-2">
      {comparing && (
        <button type="button" onClick={() => controller.compare(null)} className={cn("flex h-8 items-center gap-2 rounded-lg border border-accent-blue-edge bg-accent-blue-glow px-2.5 text-xs text-text-primary hover:bg-surface-hover", FOCUS)} data-testid="compare-exit">
          Membandingkan {compared ? label(compared) : "versi lama"} dengan sekarang · <span className="text-accent-blue-text">Selesai</span>
        </button>
      )}
      {viewing && (
        <button type="button" onClick={() => void controller.viewVersion(null).catch(() => {})} className={cn("flex h-8 items-center gap-2 rounded-lg border border-accent-blue-edge bg-accent-blue-glow px-2.5 text-xs text-text-primary hover:bg-surface-hover", FOCUS)} data-testid="view-exit">
          Melihat {viewing.label} (hanya baca) · <span className="text-accent-blue-text">Kembali ke terbaru</span>
        </button>
      )}
      <Popover
        open={open}
        onOpenChange={setOpen}
        className="rv-vmenu w-[min(340px,calc(100vw-24px))] p-1.5"
        testId="version-menu"
        aria-label="Versi"
        trigger={
          <button type="button" data-testid="revision-chip" className={cn("rv-vpill", FOCUS)}>
            <b className="font-semibold tabular-nums">{viewing?.label ?? `v${n || 1}`}</b>
            {shown && <span className="rv-vmeta text-text-secondary">{[authorName(shown.author), agoId(shown.created_unix)].filter(Boolean).join(" · ")}</span>}
            <ArrowsChevronDown size={13} className="text-text-secondary" />
          </button>
        }
      >
        <div className="px-2 pt-1.5 pb-1 text-xs text-text-secondary">Versi</div>
        <div className="max-h-[min(520px,calc(100vh-120px))] overflow-y-auto p-1">
          <VersionList onPicked={() => setOpen(false)} />
          {/* what the shown version changed against the one before (nothing to say for the first version) */}
          <ChangesTab />
        </div>
      </Popover>
    </div>
  );
}

const clock = (ms: number) => {
  const t = Math.max(0, Math.round(ms / 1000));
  return `${Math.floor(t / 60)}:${String(t % 60).padStart(2, "0")}`;
};

/**
 * Export: one button. While a render runs it shows how far it is and the time left (from the frames done so far),
 * with Cancel beside it. When it ends, a toast says so: Download when it succeeded, the reason and Retry when it failed.
 * The newest finished file keeps a Download button beside Export.
 */
/** English in the panel workspace, Indonesian in the simple layout */
const T = (en: string, id: string) => (CLASSIC_LAYOUT ? en : id);

function ExportButton({ disabled }: { disabled: boolean }) {
  const { controller, toasts } = useStudioContext();
  const job = useStudio((s) => s.renders.find((j) => !isTerminal(j.job.state)) ?? null);
  // the newest finished file stays one click away after its toast has gone
  const doneUrl = useStudio((s) => s.renders.find((j) => j.job.state === "succeeded" && !!j.job.output)?.job.output ?? null);
  const fileName = useStudio((s) => `${(s.project?.name ?? "video").replace(/[^\w.\- ]+/g, "-")}-v${versionNumber(s.project?.revisions ?? [], versionsOf(s.project?.revisions ?? [])[0]?.id) ?? ""}.mp4`);
  // saved as a file named after the project and version (hosts that do not know ?download open it in a tab instead)
  const done = doneUrl ? `${doneUrl}${doneUrl.includes("?") ? "&" : "?"}download=${encodeURIComponent(fileName)}` : null;
  const [, tick] = useState(0);
  const fileNameRef = useRef(fileName);
  fileNameRef.current = fileName;
  // the elapsed time moves once a second while a job runs
  useEffect(() => {
    if (!job) return;
    const t = setInterval(() => tick((x) => x + 1), 1000);
    return () => clearInterval(t);
  }, [job]);
  // say once when a job ends (the panel workspace says it from its Renders tab)
  useEffect(() => {
    if (CLASSIC_LAYOUT) return;
    const seen = new Map<string, string>();
    for (const j of controller.state.renders) seen.set(j.job.job_id, j.job.state);
    return controller.store.select(
      (s) => s.renders,
      (renders: RenderJobView[]) => {
        for (const j of renders) {
          const before = seen.get(j.job.job_id);
          seen.set(j.job.job_id, j.job.state);
          if (before === j.job.state || !isTerminal(j.job.state) || (before !== undefined && isTerminal(before as RenderJobView["job"]["state"]))) continue;
          if (j.job.state === "succeeded") {
            const out = j.job.output && `${j.job.output}${j.job.output.includes("?") ? "&" : "?"}download=${encodeURIComponent(fileNameRef.current)}`;
            toasts.show({ tone: "success", message: T("Export ready.", "Ekspor selesai."), ...(out ? { action: { label: T("Download", "Unduh"), run: () => window.open(out, "_blank", "noopener") } } : {}) });
          } else if (j.job.state === "failed") {
            // a short human sentence (what happened, what to do); Copy keeps the full technical detail (e.g. Chromium's stderr)
            const h = humanError(j.job.error?.code, j.job.error?.message ?? "the render stopped");
            const failed = T("Export failed", "Ekspor gagal");
            const message = h.fix ? `${failed}. ${h.title} ${h.fix}` : `${failed}: ${h.title.length > 240 ? `${h.title.slice(0, 240)}…` : h.title}`;
            toasts.show({ tone: "error", message, copyText: h.raw, action: { label: T("Retry", "Coba lagi"), run: () => void controller.retryRender(j.job.job_id).catch(() => {}) } });
          } else if (j.job.state === "cancelled") {
            toasts.show({ tone: "info", message: T("Export cancelled.", "Ekspor dibatalkan.") });
          }
        }
      },
    );
  }, [controller, toasts]);

  if (!job) {
    return (
      <div className="flex items-center gap-1">
        {done && (
          <Tip label={T("Download the last export", "Unduh ekspor terakhir")}>
            <Button variant="ghost" size="lg" className={CLASSIC_LAYOUT ? "hidden sm:inline-flex" : "hidden @min-[768px]:inline-flex"} onClick={() => window.open(done, "_blank", "noopener")} data-testid="topbar-download">
              {T("Download", "Unduh")}
            </Button>
          </Tip>
        )}
      <Tip label="Render the video to an MP4 file (exact frames)">
        <Button variant="primary" size="lg" className="@min-[768px]:min-w-[88px]" aria-label="Export" data-testid="topbar-render" disabled={disabled} onClick={() => void controller.startRender().catch(() => {})}>
          {CLASSIC_LAYOUT && <HugeDownload size={16} />}
          <span>Export</span>
        </Button>
      </Tip>
      </div>
    );
  }
  const f = renderFraction(job.job);
  const elapsed = Date.now() - job.startedAt;
  const left = f && f > 0.02 ? (elapsed / f) * (1 - f) : null;
  const finishing = f !== null && f >= 0.995;
  return (
    <div className="flex items-center gap-1" data-testid="topbar-export" data-state={job.job.state}>
      <span
        role="progressbar"
        aria-label="Export"
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={f !== null ? Math.round(f * 100) : undefined}
        className="relative flex h-8 w-[210px] items-center overflow-hidden rounded-lg border border-accent-blue-edge px-3 text-xs text-text-primary tabular-nums"
        data-testid="topbar-export-status"
      >
        {/* progress grows with transform, never width; linear because it stands for elapsed work */}
        <span className="absolute inset-0 origin-left bg-accent-blue-glow transition-transform duration-300 ease-linear motion-reduce:transition-none" style={{ transform: `scaleX(${f ?? 0})` }} aria-hidden />
        <span className="relative truncate">
          {/* every frame is drawn at 100%, but the sound and the file are still being put together (up to a minute) */}
          {job.job.state === "queued" ? T("Starting export…", "Memulai ekspor…") : finishing ? T("Finishing the file…", "Menyelesaikan file…") : f !== null ? `${T("Exporting", "Mengekspor")} ${Math.round(f * 100)}%` : T("Exporting…", "Mengekspor…")}
          <span className="text-text-secondary">{left !== null && !finishing ? ` · ${clock(left)} left` : ` · ${clock(elapsed)}`}</span>
        </span>
      </span>
      <Tip label="Stop this export">
        <Button variant="ghost" size="lg" onClick={() => void controller.cancelRender(job.job.job_id).catch(() => {})} data-testid="topbar-export-cancel">
          Cancel
        </Button>
      </Tip>
    </div>
  );
}

const THEME_KEY = "mosio.studio.theme";
export function storedTheme(): "dark" | "light" | null {
  try {
    const v = localStorage.getItem(THEME_KEY);
    return v === "light" || v === "dark" ? v : null;
  } catch {
    return null;
  }
}

/** Light / dark in one click: applied at once, saved with the Studio settings (and in this browser) */
export function useThemeFlip() {
  const { controller } = useStudioContext();
  const saved = useStudio((s) => s.settings?.settings.theme ?? null);
  const hasHost = useStudio((s) => s.host.available);
  const [local, setLocal] = useState(() => storedTheme());
  const theme = saved ?? local ?? "dark";
  const next = theme === "dark" ? "light" : "dark";
  const flip = () => {
    document.documentElement.dataset.theme = next;
    setLocal(next);
    try {
      localStorage.setItem(THEME_KEY, next);
    } catch {
      /* a convenience only */
    }
    if (hasHost) void controller.saveSettings({ theme: next }).catch(() => {});
  };
  return { theme, next, flip };
}

function ThemeToggle() {
  const { theme, next, flip } = useThemeFlip();
  return (
    <Tip label={next === "light" ? "Light theme" : "Dark theme"}>
      <button type="button" aria-label={`Switch to the ${next} theme`} onClick={flip} data-testid="theme-toggle" className={cn("hidden size-8 shrink-0 items-center justify-center rounded-md text-text-secondary hover:bg-surface-hover hover:text-text-primary sm:flex", FOCUS)}>
        {theme === "dark" ? (
          // sun: what you get
          <svg width="15" height="15" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" aria-hidden>
            <circle cx="8" cy="8" r="3" />
            <path d="M8 1.5v1.5M8 13v1.5M1.5 8H3M13 8h1.5M3.4 3.4l1 1M11.6 11.6l1 1M3.4 12.6l1-1M11.6 4.4l1-1" />
          </svg>
        ) : (
          <svg width="15" height="15" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinejoin="round" aria-hidden>
            <path d="M13.5 9.5A5.5 5.5 0 0 1 6.5 2.5a5.5 5.5 0 1 0 7 7Z" />
          </svg>
        )}
      </button>
    </Tip>
  );
}
