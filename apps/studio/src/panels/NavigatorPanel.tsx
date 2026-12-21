/**
 * Navigator (Wonder "Navigator Sidebar" / "Navigator Rail"): the composition navigator (scenes, assets, audio and
 * the project's details) from the runtime snapshot. Other projects are in the top bar's project switcher.
 * Narrower than 120 px it renders as the 44 px rail of the Review and Storyboard masters.
 */
import { useEffect, useState, type ReactNode } from "react";
import { formatShort } from "@mosio/protocol";
import { Button, IconButton, Tag, cn } from "@mosio/ui";
import { ActionsSettings, ArrowsChevronDown, ArrowsChevronRight, ArrowsChevronsLeft, MediaFilm, MediaFolder, MediaMusic } from "@mosio/ui/icons";
import { useStudio, useStudioContext } from "../state/react.ts";
import { RAIL_BREAKPOINT, useWidth } from "./useWidth.ts";
import { shortRev } from "../state/model.ts";
import { AddSceneMenu } from "../shell/AddScene.tsx";
import { VideosSection } from "./VideosSection.tsx";
import { TakesSection } from "./TakesSection.tsx";
import { FocusFooter, NotesList } from "./SidebarExtras.tsx";
import { runtimeName } from "../host/index.ts";

function useActiveScene() {
  const { player } = useStudioContext();
  const scenes = useStudio((s) => s.project?.snapshot?.scenes ?? null);
  const [active, setActive] = useState<string | null>(null);
  useEffect(() => {
    if (!scenes) return;
    const pick = (f: number) => {
      let id: string | null = null;
      for (const s of scenes) if (f >= s.start_frame && f < s.start_frame + s.frames) id = s.id;
      setActive((cur) => (cur === id ? cur : id));
    };
    pick(player.frame.get());
    return player.frame.subscribe(pick);
  }, [player, scenes]);
  return active;
}

function SectionHeader({ open, onToggle, icon, label, meta, action, testId }: { open: boolean; onToggle: () => void; icon?: ReactNode; label: string; meta?: ReactNode; action?: ReactNode; testId?: string }) {
  return (
    // section headers read as labels (small caps, muted), not as rows: the rows under them are the content
    <div className="group flex h-8 shrink-0 items-center gap-2 px-2 text-text-secondary hover:bg-surface-hover" data-testid={testId}>
      <button type="button" onClick={onToggle} aria-expanded={open} className="flex h-full min-w-0 flex-1 items-center gap-1.5 rounded-sm text-left text-[11px] font-medium tracking-(--tracking-label) uppercase outline-none group-hover:text-text-primary focus-visible:ring-2 focus-visible:ring-accent-blue-edge">
        {open ? <ArrowsChevronDown size={12} /> : <ArrowsChevronRight size={12} />}
        {icon}
        <span className="truncate">{label}</span>
      </button>
      {meta !== undefined && <span className="text-xs text-text-secondary tabular-nums">{meta}</span>}
      {action}
    </div>
  );
}

export function NavigatorPanel() {
  const [ref, width] = useWidth<HTMLDivElement>();
  return (
    <div ref={ref} className="flex h-full flex-col overflow-hidden border-r border-border-default bg-surface-raised font-sans" data-testid="panel-navigator">
      {width > 0 && width < RAIL_BREAKPOINT ? <Rail /> : <FullNavigator />}
    </div>
  );
}

/** re-open the navigator at its preset width, in place (never switches mode) */
function useExpandNavigator() {
  const { workspace } = useStudioContext();
  return () => {
    const ws = workspace.current;
    if (!ws) return;
    if (ws.isOpen("navigator")) ws.toggle("navigator");
    ws.toggle("navigator");
  };
}

function Rail() {
  const expand = useExpandNavigator();
  const items = [
    { label: "Scenes", Icon: MediaFilm },
    { label: "Assets", Icon: MediaFolder },
    { label: "Video details", Icon: ActionsSettings },
  ];
  return (
    <div className="flex h-full flex-col items-center gap-1 py-2" data-testid="navigator-rail">
      {items.map(({ label, Icon }, i) => (
        <IconButton key={label} aria-label={`Show ${label}`} tone={i === 0 ? "active" : "ghost"} icon={<Icon size={16} />} onClick={expand} />
      ))}
      <div className="flex-1" />
      <IconButton aria-label="Expand navigator" icon={<ArrowsChevronsLeft size={14} className="rotate-180" />} onClick={expand} />
    </div>
  );
}

function FullNavigator() {
  const { controller, workspace } = useStudioContext();
  const project = useStudio((s) => s.project);
  const kind = useStudio((s) => s.connection.kind);
  const active = useActiveScene();
  const [open, setOpen] = useState({ scenes: true, assets: false, audio: true, project: false });
  const toggle = (k: keyof typeof open) => setOpen((o) => ({ ...o, [k]: !o[k] }));
  const snap = project?.snapshot;
  const rate = snap?.composition.rate ?? { num: 30, den: 1 };
  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <div className="flex min-h-0 flex-1 flex-col overflow-y-auto">
        <VideosSection />
        <TakesSection />
        <SectionHeader
          testId="nav-scenes"
          open={open.scenes}
          onToggle={() => toggle("scenes")}
          label="Scenes"
          meta={snap?.scenes.length ?? "—"}
          action={<AddSceneMenu />}
        />
        {open.scenes && (
          <div className="flex flex-col px-1.5 pb-1.5" role="list" aria-label="Scenes">
            {snap?.scenes.map((s, i) => (
              <button
                key={s.id}
                type="button"
                role="listitem"
                data-testid={`scene-${s.id}`}
                data-active={active === s.id ? "" : undefined}
                onClick={() => controller.seekScene(s.id)}
                className={cn("flex h-7 items-center gap-2 rounded-md px-2 text-left outline-none hover:bg-surface-hover focus-visible:ring-2 focus-visible:ring-accent-blue-edge", active === s.id && "bg-surface-card ring-1 ring-border-default")}
              >
                <span className="w-5 shrink-0 font-mono text-[10px] text-text-secondary tabular-nums">{String(i + 1).padStart(2, "0")}</span>
                <span className="min-w-0 flex-1 truncate text-[13px] text-text-primary">{s.id}</span>
                <span className="shrink-0 text-[11px] text-text-secondary tabular-nums">{formatShort(s.start_frame, rate)}</span>
              </button>
            ))}
            {!snap && <span className="px-2 py-1 text-xs text-text-secondary">{project?.loading ? "Loading…" : "No project"}</span>}
          </div>
        )}
        <div className="border-t border-border-default" />
        <SectionHeader testId="nav-assets" open={open.assets} onToggle={() => toggle("assets")} icon={<MediaFolder size={13} className="text-text-secondary" />} label="Assets" meta={snap?.assets.length ?? "—"} />
        {open.assets && (
          <ul className="flex flex-col px-3 pb-2 text-xs">
            {snap?.assets.map((a) => (
              <li key={a.path} className="flex items-center gap-2 py-1">
                <Tag tone="neutral">{a.kind}</Tag>
                <span className="min-w-0 truncate text-text-primary" title={a.path}>
                  {a.path.split("/").pop()}
                </span>
              </li>
            ))}
          </ul>
        )}
        <div className="border-t border-border-default" />
        <SectionHeader open={open.audio} onToggle={() => toggle("audio")} icon={<MediaMusic size={13} className="text-text-secondary" />} label="Audio" meta={snap?.audio.length ?? "—"} />
        {open.audio && (
          <ul className="flex flex-col px-3 pb-2 text-xs text-text-secondary">
            {snap?.audio.map((a) => (
              <li key={a.id} className="py-1">
                <span className="text-text-primary">{a.id}</span> · {a.src.split("/").pop()} · {a.gain_db} dB
              </li>
            ))}
          </ul>
        )}
        <div className="border-t border-border-default" />
        <SectionHeader testId="nav-project" open={open.project} onToggle={() => toggle("project")} icon={<ActionsSettings size={13} className="text-text-secondary" />} label="Details" meta={snap ? `${snap.composition.width}×${snap.composition.height}` : "—"} />
        {open.project && snap && (
          <dl className="grid grid-cols-[auto_1fr] gap-x-3 gap-y-1 px-3 pb-2 text-xs">
            <dt className="text-text-secondary">HEAD</dt>
            <dd className="font-mono text-text-primary">{shortRev(snap.revision_id)}</dd>
            <dt className="text-text-secondary">Revisions</dt>
            <dd className="text-text-primary">{project?.revisions.length ?? 0}</dd>
            <dt className="text-text-secondary">Duration</dt>
            <dd className="text-text-primary">{formatShort(snap.composition.total_frames, rate)}</dd>
            <dt className="text-text-secondary">Runtime</dt>
            <dd className="text-text-primary">{runtimeName(kind)}</dd>
          </dl>
        )}
      </div>
      <NotesSlot />
      <FocusFooter />
      <div className="flex h-9 shrink-0 items-center border-t border-border-default px-2">
        {/* hides the navigator in place (the top bar's left-panel button brings it back); never switches mode */}
        <Button size="sm" variant="ghost" onClick={() => workspace.current?.toggle("navigator")} className="gap-2" data-testid="navigator-collapse">
          <ArrowsChevronsLeft size={12} />
          Hide
        </Button>
      </div>
    </div>
  );
}

/** notes sit below the scroll area, capped so the scenes stay in view */
function NotesSlot() {
  const hasProject = useStudio((s) => !!s.project?.snapshot);
  if (!hasProject) return null;
  return (
    <div className="max-h-[35%] shrink-0 overflow-y-auto border-t border-border-default">
      <NotesList />
    </div>
  );
}
