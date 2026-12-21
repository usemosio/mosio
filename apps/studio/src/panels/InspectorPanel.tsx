/**
 * Inspector (Wonder "Inspector Panel"): Props (the Player selection, `mosio.selection/1`), History (revision log and
 * diff from the runtime), Diagnostics (`project.check` + Player diagnostics), Renders (render queue: `render.start`
 * with progress events, cancel, retry, history). Narrower than 120 px it renders as the Storyboard master's rail.
 */
import { useEffect, useState, useSyncExternalStore, type ReactNode } from "react";
import { formatShort, type MethodResult, type RevisionInfoData } from "@mosio/protocol";
import {
  Button, Callout, Card, CardActions, CardBody, CardHeader, CountBadge, Dialog, Dot, FactRow, FactTable, IconButton, LockedField, Menu, Progress, Section, Tabs, TabPanel, Tag,
  TextField, XYField, cn, type Tone,
} from "@mosio/ui";
import { ActionsCheck, ActionsRotateCcw, ArrowsChevronDown, ArrowsExternalLink, LayoutSliders, LayoutSquare, MediaFilm, MediaType, StatusAlertTriangle, StatusClock } from "@mosio/ui/icons";
import { MediaInspector } from "@mosio/media-react";
import { copyForAgent, useStudio, useStudioContext } from "../state/react.ts";
import { humanError } from "../state/errors.ts";
import type { TextRunsView } from "../state/controller.ts";
import { useMediaSession, type MediaSessionState } from "../state/media.ts";
import { isTerminal, renderFraction, restoredFrom, reviewPair, shortRev, type InspectorTab, type RenderJobView } from "../state/model.ts";
import { RAIL_BREAKPOINT, useWidth } from "./useWidth.ts";
import { runtimeName } from "../host/index.ts";

export function InspectorPanel() {
  const [ref, width] = useWidth<HTMLDivElement>();
  return (
    <div ref={ref} className="flex h-full flex-col border-l border-border-default bg-surface-raised font-sans" data-testid="panel-inspector">
      {width > 0 && width < RAIL_BREAKPOINT ? <InspectorRail /> : <InspectorTabs />}
    </div>
  );
}

const TAB_ICONS: { tab: InspectorTab; label: string; Icon: typeof LayoutSliders }[] = [
  { tab: "props", label: "Props", Icon: LayoutSliders },
  { tab: "history", label: "History", Icon: StatusClock },
  { tab: "diagnostics", label: "Checks", Icon: StatusAlertTriangle },
  { tab: "renders", label: "Renders", Icon: MediaFilm },
];

function InspectorRail() {
  const { controller, workspace } = useStudioContext();
  return (
    <div className="flex h-full flex-col items-center gap-1 py-2" data-testid="inspector-rail">
      {TAB_ICONS.map(({ tab, label, Icon }) => (
        <IconButton
          key={tab}
          aria-label={`Show ${label}`}
          icon={<Icon size={16} />}
          onClick={() => {
            // expand in place at the preset width; never switch mode (that shifted the whole layout)
            controller.setInspectorTab(tab);
            const ws = workspace.current;
            if (ws?.isOpen("inspector")) ws.toggle("inspector");
            ws?.toggle("inspector");
          }}
        />
      ))}
    </div>
  );
}

function InspectorTabs() {
  const { controller } = useStudioContext();
  const tab = useStudio((s) => s.inspectorTab);
  const check = useStudio((s) => s.project?.check ?? null);
  const issues = check ? check.findings.filter((f) => f.severity !== "info").length : 0;
  return (
    <Tabs
      value={tab}
      onValueChange={(v) => controller.setInspectorTab(v as InspectorTab)}
      className="h-full"
      items={[
        { value: "props", label: "Props" },
        { value: "history", label: "History" },
        { value: "diagnostics", label: "Checks", badge: issues ? <CountBadge count={issues} tone={check?.ok ? "warning" : "error"} /> : undefined },
        { value: "renders", label: "Renders" },
      ]}
    >
      <TabPanel value="props">
        <PropsOrClip />
      </TabPanel>
      <TabPanel value="history" className="flex flex-col">
        <HistoryTab />
      </TabPanel>
      <TabPanel value="diagnostics">
        <DiagnosticsTab />
      </TabPanel>
      <TabPanel value="renders" className="flex flex-col">
        <RendersTab />
      </TabPanel>
    </Tabs>
  );
}

// ---------- Props ----------
/** a clip selected on the media timeline shows the media inspector; otherwise the Player element selection */
function PropsOrClip() {
  const { media } = useStudioContext();
  const ms = useMediaSession(media);
  return ms.selected && ms.project && ms.edit ? <MediaClipProps ms={ms} /> : <PropsTab />;
}

function MediaClipProps({ ms }: { ms: MediaSessionState }) {
  const { selected, project, assets, busy, lastEdit, edit } = ms;
  return (
    <div className="flex flex-col" data-testid="inspector-media-clip" data-clip={selected!.clip.id}>
      <MediaInspector
        clip={selected!.clip}
        trackKind={selected!.trackKind}
        info={assets.find((a) => a.path === selected!.clip.src)?.info ?? null}
        fps={project!.fps}
        canvas={{ width: project!.width, height: project!.height }}
        busy={busy}
        onEdit={(e) => void edit!(e)}
        footer={
          lastEdit?.revision ? (
            <span className="text-xs text-text-secondary" data-testid="inspector-media-revision">
              Applied as revision {lastEdit.revision.id.slice(0, 8)}
            </span>
          ) : null
        }
      />
    </div>
  );
}

function PropsTab() {
  const { controller, toasts, player } = useStudioContext();
  const sel = useStudio((s) => s.selection);
  const projectId = useStudio((s) => s.project?.id ?? null);
  const rate = useStudio((s) => s.project?.snapshot?.composition.rate ?? { num: 30, den: 1 });
  const canEdit = useStudio((s) => s.connection.capabilities?.features["edit.text"]?.supported === true);
  const [text, setText] = useState("");
  const [saving, setSaving] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  // text with inline children (a highlighted word) shows as parts A, B, C ... from the Core's edit.text_runs
  const [runs, setRuns] = useState<TextRunsView | null>(null);
  const [runDraft, setRunDraft] = useState<string[]>([]);
  useEffect(() => {
    setText(sel?.text ?? "");
    setErr(null);
    setRuns(null);
    if (!canEdit || !sel?.elementId || sel.text === null) return;
    let live = true;
    controller.textRuns(sel.elementId).then(
      (r) => live && r?.has_children && (setRuns(r), setRunDraft(r.runs.map((x) => x.text))),
      () => {},
    );
    return () => void (live = false);
  }, [sel?.elementId, sel?.text, canEdit, controller]);
  if (!sel) {
    return (
      <Section>
        <p className="text-xs leading-(--line-height-snug) text-text-secondary" data-testid="inspector-empty">
          Click an element in the Player (select tool, V) to see and edit it. Double-click text to change it in place.
        </p>
        <p className="text-xs leading-(--line-height-snug) text-text-secondary">
          To point your agent at something, select it and copy, or leave a note on it in Review (pin, box, arrow, drawing):
        </p>
        <Button variant="outline" size="sm" className="self-start" data-testid="inspector-copy-mark" onClick={() => void copyForAgent(projectId, null, toasts, player)}>
          Copy for your agent
        </Button>
      </Section>
    );
  }
  const name = sel.elementId?.split("/").pop() ?? "Region";
  const textLike = sel.text !== null;
  const r = sel.rect;
  return (
    <Section className="gap-4" >
      <div className="flex items-start gap-3" data-testid="inspector-props">
        <span className="flex size-8 shrink-0 items-center justify-center rounded-lg border border-border-default text-text-primary">{textLike ? <MediaType size={14} /> : <LayoutSquare size={14} />}</span>
        <div className="flex min-w-0 flex-1 flex-col">
          <span className="truncate text-sm text-text-primary" data-testid="inspector-element-id" title={sel.elementId ?? undefined}>
            {sel.elementId ?? name}
          </span>
          <span className="truncate text-xs text-text-secondary" data-testid="inspector-source-file">
            {sel.tag ?? "element"} · {sel.sourceFile ?? "no source mapping"}
          </span>
        </div>
        <Tag tone={sel.mapping === "element" ? "info" : "warning"}>{sel.mapping}</Tag>
      </div>
      {textLike && (
        <div className="flex flex-col gap-2">
          {runs ? (
            <div className="flex flex-col gap-1.5" data-testid="inspector-text-runs">
              <span className="text-xs text-text-secondary">Text · {runs.runs.length} parts{runs.editable ? "" : " (read-only)"}</span>
              {runs.runs.map((run, i) => (
                <TextField
                  key={i}
                  label={`${String.fromCharCode(65 + (i % 26))} · ${run.kind === "text" ? "plain" : `styled ${run.tag ?? "span"}${run.class ? `.${run.class}` : ""}`}`}
                  value={runDraft[i] ?? ""}
                  onChange={runs.editable ? (v) => setRunDraft((d) => d.map((t, j) => (j === i ? v : t))) : undefined}
                  testId={`inspector-text-run-${i}`}
                />
              ))}
              {!runs.editable && runs.reason && <span className="text-[11px] text-text-secondary">{runs.reason}</span>}
            </div>
          ) : (
            <TextField label="Text" value={text} onChange={canEdit && sel.elementId ? setText : undefined} testId="inspector-text" multiline />
          )}
          {/* say why the field is read-only instead of leaving a field that silently ignores typing */}
          {!canEdit && <span className="text-[11px] text-text-secondary" data-testid="inspector-text-readonly">Read-only: this runtime cannot edit text (no edit.text). Change it in Code or ask the agent.</span>}
          {canEdit && !sel.elementId && <span className="text-[11px] text-text-secondary" data-testid="inspector-text-readonly">Read-only: this text has no element id, so the Core cannot find it in the source. Give it an id in Code, or ask the agent.</span>}
          {canEdit && sel.elementId && (runs ? runDraft.some((t, i) => t !== runs.runs[i]?.text) : text !== (sel.text ?? "")) && (
            <div className="flex gap-2">
              <Button
                variant="primary"
                size="md"
                disabled={saving}
                data-testid="inspector-apply-text"
                onClick={async () => {
                  setSaving(true);
                  setErr(null);
                  try {
                    await controller.editText(sel.elementId!, runs ? { runs: runDraft } : text);
                  } catch (e) {
                    const h = humanError((e as { code?: string }).code ?? null, e instanceof Error ? e.message : String(e));
                    setErr(h.fix ? `${h.title}\n${h.fix}\n\nDetails: ${h.raw}` : h.raw);
                  }
                  setSaving(false);
                }}
              >
                {saving ? "Applying…" : "Apply (Core edit)"}
              </Button>
              <Button variant="ghost" size="md" onClick={() => (setText(sel.text ?? ""), runs && setRunDraft(runs.runs.map((x) => x.text)))}>
                Reset
              </Button>
            </div>
          )}
          {err && <Callout tone="error">{err}</Callout>}
        </div>
      )}
      {r && <XYField label="Position" x={Math.round(r.x)} y={Math.round(r.y)} testId="inspector-position" />}
      {r && <XYField label="Size" xLabel="W" yLabel="H" x={Math.round(r.width)} y={Math.round(r.height)} />}
      <FactTable>
        <FactRow label="Scene" value={sel.sceneId ?? "—"} testId="inspector-scene" />
        <FactRow label="Frame" value={`${sel.frame} · ${formatShort(sel.frame, rate)}`} />
        <FactRow label="Revision" value={shortRev(sel.payload?.revision_id ?? null) === "—" ? "working tree" : shortRev(sel.payload?.revision_id ?? null)} />
        <FactRow label="Preview" value={sel.payload ? `${sel.payload.preview.provider}${sel.payload.preview.exact ? " · exact" : ""}` : "—"} />
      </FactTable>
      <LockedField title="Styles and timing" note="Computed in the composition's code; change them in Code or ask your agent (Claude Code, Codex, ...)." link={<button type="button" className="rounded-sm outline-none hover:underline focus-visible:ring-2 focus-visible:ring-accent-blue-edge" onClick={() => void copyForAgent(projectId, sel, toasts, player)} data-testid="inspector-copy-for-agent">Copy for your agent</button>} />
      {/* the raw selection JSON is for debugging, not for reading in the panel: copy it instead */}
      {sel.payload && (
        <Button variant="ghost" size="xs" className="self-start text-text-secondary" data-testid="selection-payload" onClick={() => void navigator.clipboard?.writeText(JSON.stringify(sel.payload, null, 2)).catch(() => {})}>
          Copy selection context (JSON)
        </Button>
      )}
    </Section>
  );
}

// ---------- History ----------
function HistoryTab() {
  const { controller } = useStudioContext();
  const revisions = useStudio((s) => s.project?.revisions ?? []);
  const canStatus = useStudio((s) => s.connection.capabilities?.features["revisions.status"]?.supported === true);
  const canRollback = useStudio((s) => s.connection.capabilities?.features["revisions.rollback"]?.supported === true);
  const pair = reviewPair(revisions);
  const [diff, setDiff] = useState<MethodResult<"revisions.diff"> | null>(null);
  const [diffErr, setDiffErr] = useState<string | null>(null);
  const [confirm, setConfirm] = useState<RevisionInfoData | null>(null);
  useEffect(() => {
    setDiff(null);
    setDiffErr(null);
    if (!pair || !controller.handle) return;
    let live = true;
    controller.handle.revisions.diff(pair.a.id, pair.b.id).then(
      (d) => live && setDiff(d),
      (e: unknown) => live && setDiffErr(e instanceof Error ? e.message : String(e)),
    );
    return () => {
      live = false;
    };
  }, [controller, pair?.a.id, pair?.b.id]);
  return (
    <>
      <div className="flex min-h-0 flex-1 flex-col gap-2 overflow-y-auto p-3" data-testid="history-list">
        {revisions.length === 0 && <p className="text-xs text-text-secondary">No revisions yet. Rendering commits one; so does a commit through the SDK.</p>}
        {revisions.map((r) => (
          <div key={r.id} data-testid={`revision-${r.id.slice(0, 7)}`} className={cn("flex flex-col gap-1 rounded-lg border px-3 py-2.5", r.head ? "border-border-strong bg-surface-card" : "border-border-default")}>
            <div className="flex items-center gap-2">
              <span className="font-mono text-[13px] font-medium text-text-primary">{shortRev(r.id)}</span>
              {r.head && <Tag tone="neutral">HEAD</Tag>}
              {restoredFrom(r.message) && <Tag tone="neutral">restores {shortRev(restoredFrom(r.message))}</Tag>}
              <span className="ml-auto text-xs text-text-secondary">{r.status === "unknown" ? "—" : r.status}</span>
            </div>
            <span className="truncate text-[13px] text-text-primary">{r.message}</span>
            <span className="text-xs text-text-secondary">
              {r.author.kind === "unknown" ? "author unknown" : r.author.name ?? r.author.kind} · {r.parent ? `from ${shortRev(r.parent)}` : "root"} · {new Date(r.created_unix * 1000).toLocaleString()}
            </span>
          </div>
        ))}
        {pair && (
          <div className="mt-1 flex flex-col gap-1.5">
            <span className="text-[11px] font-medium uppercase tracking-(--tracking-label) text-text-secondary">
              Diff {shortRev(pair.a.id)} → {shortRev(pair.b.id)}
            </span>
            {diffErr && <Callout tone="error">{diffErr}</Callout>}
            {diff && (
              <FactTable>
                {diff.changes.length === 0 && <FactRow label="No content changes" value="" />}
                {diff.changes.slice(0, 40).map((c, i) => (
                  <FactRow key={i} label={c.id ?? c.file} value={c.pointer ? `${c.pointer} ${String(c.before)} → ${String(c.after)}` : c.kind} />
                ))}
                <FactRow label="Scenes affected" value={diff.whole_project ? "whole project" : diff.affected_scenes.join(", ") || "—"} />
              </FactTable>
            )}
          </div>
        )}
      </div>
      <div className="flex shrink-0 flex-col gap-2 border-t border-border-default p-3" data-testid="approval-footer">
        <div className="flex gap-2">
          <Button variant="outline" size="xl" className="flex-1" disabled={!pair || !canRollback} data-testid="history-restore" onClick={() => pair && setConfirm(pair.a)}>
            <ActionsRotateCcw size={13} />
            Restore
          </Button>
          <Button variant="primary" size="xl" className="flex-1" disabled={!canStatus || !pair}>
            <ActionsCheck size={13} />
            Approve
          </Button>
        </div>
        {pair && (
          <span className="text-xs text-text-secondary">
            Restore {shortRev(pair.a.id)} · approve {shortRev(pair.b.id)}
          </span>
        )}
        {!canStatus && <span className="text-xs leading-(--line-height-snug) text-text-secondary">Approval lives in the workflow service; this runtime reports `revisions.status` unsupported.</span>}
      </div>
      <Dialog
        open={!!confirm}
        onOpenChange={(o) => !o && setConfirm(null)}
        title={`Restore ${shortRev(confirm?.id)}?`}
        description="The Core records a new revision with that revision's files (mosio rollback) and makes it HEAD. Later revisions stay in the log."
        testId="confirm-rollback"
        footer={
          <>
            <Button variant="ghost" size="md" onClick={() => setConfirm(null)}>
              Keep
            </Button>
            <Button
              variant="primary"
              size="md"
              data-testid="confirm-rollback-submit"
              onClick={() => {
                const id = confirm?.id;
                setConfirm(null);
                if (id) void controller.rollback(id).catch(() => {});
              }}
            >
              Restore
            </Button>
          </>
        }
      />
    </>
  );
}

// ---------- Diagnostics ----------
const SEV: Record<string, Tone> = { error: "error", warning: "warning", info: "info" };

function DiagnosticsTab() {
  const { controller, player } = useStudioContext();
  const check = useStudio((s) => s.project?.check ?? null);
  const [running, setRunning] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const ps = useSyncExternalStore(player.store.subscribe, player.store.get, player.store.get);
  return (
    <Section>
      <p className="text-xs leading-(--line-height-snug) text-text-secondary">
        Looks for problems before you render: missing files, text that overflows its box, scenes that break the rules. Problems in the live preview show here too.
      </p>
      <div className="flex items-center gap-2">
        <span className="flex-1 text-xs text-text-primary">{check ? (check.findings.length === 0 ? "No problems found" : `${check.findings.length} problem${check.findings.length === 1 ? "" : "s"} · ${check.ok ? "nothing blocks a render" : "fix before rendering"}`) : "Not checked yet"}</span>
        <Button
          variant="outline"
          size="sm"
          disabled={running}
          data-testid="run-check"
          onClick={async () => {
            setRunning(true);
            setErr(null);
            try {
              await controller.runCheck();
            } catch (e) {
              setErr(e instanceof Error ? e.message : String(e));
            }
            setRunning(false);
          }}
        >
          {running ? "Checking…" : "Check now"}
        </Button>
      </div>
      {err && <Callout tone="error">{err}</Callout>}
      <div className="flex flex-col gap-1.5" data-testid="check-findings">
        {check?.findings.map((f, i) => (
          <div key={i} className="flex items-start gap-2 rounded-lg border border-border-default px-2.5 py-2 text-xs">
            <Dot tone={SEV[f.severity] ?? "neutral"} className="mt-1" />
            <div className="flex min-w-0 flex-col gap-0.5">
              <span className="font-mono text-text-primary">{f.code}</span>
              <span className="text-text-secondary">{f.detail}</span>
              {f.scene_id && <span className="text-text-secondary">scene {f.scene_id}</span>}
            </div>
          </div>
        ))}
      </div>
      <div className="flex flex-col gap-1.5">
        <span className="text-[11px] font-medium uppercase tracking-(--tracking-label) text-text-secondary">Player</span>
        {ps.error ? <Callout tone="error">{ps.error.code}: {ps.error.message}</Callout> : <span className="text-xs text-text-secondary">No preview error · provider {ps.provider}</span>}
        {ps.diagnostics.map((d, i) => (
          <span key={i} className="text-xs text-text-secondary">
            {d.code} {d.sceneId ?? ""}: {d.message}
          </span>
        ))}
      </div>
    </Section>
  );
}

// ---------- Renders ----------
const STATE_TONE: Record<string, Tone> = { queued: "neutral", running: "info", succeeded: "success", failed: "error", cancelled: "warning", unknown: "neutral" };

function useTick(active: boolean) {
  const [, set] = useState(0);
  useEffect(() => {
    if (!active) return;
    const t = setInterval(() => set((x) => x + 1), 1000);
    return () => clearInterval(t);
  }, [active]);
}

const secs = (ms: number) => {
  const s = Math.max(0, Math.round(ms / 1000));
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
};

function RendersTab() {
  const { controller } = useStudioContext();
  const renders = useStudio((s) => s.renders);
  const kind = useStudio((s) => s.connection.kind);
  const canRender = useStudio((s) => s.connection.capabilities?.features["render.start"]?.supported === true);
  const progressFeature = useStudio((s) => s.connection.capabilities?.features["render.progress"] ?? null);
  const [preset, setPreset] = useState("default");
  const [plan, setPlan] = useState<MethodResult<"render.plan"> | string | null>(null);
  const active = renders.find((j) => !isTerminal(j.job.state)) ?? null;
  const latest = active ?? renders[0] ?? null;
  useTick(!!active);
  return (
    <>
      <div className="flex h-11 shrink-0 items-center gap-2 border-b border-border-default px-3.5">
        <span className="flex-1 text-[13px] font-medium text-text-primary">Render queue</span>
        <Tag tone={kind === "mock" ? "warning" : "info"} testId="render-runtime-tag">
          {runtimeName(kind)}
        </Tag>
      </div>
      <div className="flex min-h-0 flex-1 flex-col gap-3 overflow-y-auto p-3.5">
        {latest && <JobCard j={latest} noFrameProgress={!progressFeature?.supported} />}
        {renders.length > 1 && (
          <div className="flex flex-col gap-1" data-testid="render-history">
            <span className="text-[11px] font-medium uppercase tracking-(--tracking-label) text-text-secondary">History</span>
            {renders.map((j) => (
              <div key={j.job.job_id} data-testid={`render-row-${j.job.job_id}`} data-state={j.job.state} className="flex items-center gap-2 rounded-md px-1 py-1 text-xs">
                <Dot tone={STATE_TONE[j.job.state] ?? "neutral"} />
                <span className="font-mono text-text-primary">{j.job.job_id}</span>
                <span className="text-text-secondary">{j.job.state}</span>
                {j.retryOf && <span className="text-text-secondary">· retry of {j.retryOf}</span>}
                <span className="ml-auto text-text-secondary tabular-nums">{secs((j.finishedAt ?? Date.now()) - j.startedAt)}</span>
              </div>
            ))}
          </div>
        )}
        {!latest && <p className="text-xs text-text-secondary">No renders in this session. Render MP4 commits a revision and exports it through the Core.</p>}
        {plan && (
          <FactTable>
            {typeof plan === "string" ? (
              <FactRow label="Plan failed" value={plan} />
            ) : (
              <>
                <FactRow label="Frames to render" value={`${plan.frames_to_render} / ${plan.total_frames}`} testId="render-plan-frames" />
                <FactRow label="Units cached" value={`${plan.units.filter((u) => u.status === "hit").length} / ${plan.units.length}`} />
              </>
            )}
          </FactTable>
        )}
      </div>
      <div className="flex shrink-0 items-center gap-2 border-t border-border-default p-3.5">
        <Menu
          trigger={
            <Button variant="outline" size="xl" data-testid="render-preset">
              {preset}
              <ArrowsChevronDown size={11} className="text-text-secondary" />
            </Button>
          }
          side="top"
          items={[{ id: "default", label: "default (mosio.json output.default)", selected: preset === "default", onSelect: () => setPreset("default") }]}
        />
        <Button
          variant="ghost"
          size="xl"
          disabled={!controller.handle}
          onClick={() =>
            controller.handle?.render.plan(preset).then(
              (p) => setPlan(p),
              (e: unknown) => setPlan(e instanceof Error ? e.message : String(e)),
            )
          }
        >
          Plan
        </Button>
        <Button variant="primary" size="xl" className="flex-1" disabled={!canRender || !!active} data-testid="render-start" onClick={() => void controller.startRender(preset).catch(() => {})}>
          {active ? "Rendering…" : "Render MP4"}
        </Button>
      </div>
    </>
  );
}

/** " · about 40 s left", once a few frames have measured the pace */
function eta(done: number, total: number, elapsedMs: number): string {
  if (done < 5 || done >= total || elapsedMs < 2000) return "";
  const left = Math.round(((total - done) * (elapsedMs / done)) / 1000);
  return left >= 60 ? ` · about ${Math.round(left / 60)} min left` : ` · about ${Math.max(1, left)} s left`;
}

function JobCard({ j, noFrameProgress }: { j: RenderJobView; noFrameProgress: boolean }) {
  const { controller, player } = useStudioContext();
  const s = j.job.state;
  const frac = renderFraction(j.job);
  const p = j.job.progress;
  const elapsed = secs((j.finishedAt ?? Date.now()) - j.startedAt);
  const tone: "info" | "success" | "warning" | "error" = s === "succeeded" ? "success" : s === "failed" ? "error" : s === "cancelled" ? "warning" : "info";
  let line: ReactNode;
  if (s === "queued") line = "Queued: waiting for the project's write lock";
  else if (s === "running") line = p ? `Frame ${p.frames_done} / ${p.frames_total} · ${elapsed} elapsed${eta(p.frames_done, p.frames_total, Date.now() - j.startedAt)}` : `Running · ${elapsed} elapsed${noFrameProgress ? " · this runtime reports no frame progress (the Core does not report it yet)" : ""}`;
  else if (s === "succeeded") line = `Done in ${elapsed} · revision ${shortRev(j.job.revision_id)}`;
  else if (s === "cancelled") line = `Cancelled after ${elapsed}`;
  else {
    const h = humanError(j.job.error?.code ?? "failed", j.job.error?.message);
    line = (
      <Callout tone="error" testId="render-error">
        <span className="font-medium">{h.title}</span>
        {h.fix ? `\n${h.fix}` : ""}
        {h.raw !== h.title ? `\n\nDetails: ${h.raw}` : ""}
      </Callout>
    );
  }
  return (
    <Card tone={tone === "info" ? "blue" : tone === "warning" ? "amber" : "strong"} testId="render-active" >
      <CardHeader title={`Render MP4 · ${j.job.preset}`} kind={<span data-testid="render-active-state" data-state={s}>{s}</span>} dot={tone} />
      <CardBody className="flex flex-col gap-2">
        <Progress value={frac} tone={tone} label="Render progress" />
        <div data-testid="render-status-line">{line}</div>
        {j.retryOf && <span>Retry of {j.retryOf}</span>}
      </CardBody>
      <CardActions>
        {!isTerminal(s) && (
          <Button variant="outline" size="md" data-testid="render-cancel" onClick={() => void controller.cancelRender(j.job.job_id).catch(() => {})}>
            Cancel
          </Button>
        )}
        {(s === "failed" || s === "cancelled") && (
          <Button variant="primary" size="md" data-testid="render-retry" onClick={() => void controller.retryRender(j.job.job_id).catch(() => {})}>
            <ActionsRotateCcw size={12} />
            Retry
          </Button>
        )}
        {s === "succeeded" && j.job.output && (
          <>
            <Button variant="outline" size="md" data-testid="render-play-export" onClick={() => void player.setProvider("final-export").catch(() => {})}>
              Play export
            </Button>
            <a href={j.job.output} target="_blank" rel="noreferrer" className="inline-flex items-center gap-1 rounded-sm text-xs text-accent-blue-text outline-none hover:underline focus-visible:ring-2 focus-visible:ring-accent-blue-edge" data-testid="render-output">
              Open MP4 <ArrowsExternalLink size={11} />
            </a>
            <a href={j.job.output} download className="inline-flex items-center gap-1 rounded-sm text-xs text-accent-blue-text outline-none hover:underline focus-visible:ring-2 focus-visible:ring-accent-blue-edge" data-testid="render-download">
              Download
            </a>
          </>
        )}
      </CardActions>
    </Card>
  );
}
