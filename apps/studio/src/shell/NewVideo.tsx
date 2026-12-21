/**
 * "New video" wizard (dialog): a name, a place and a size; frame rate and duration under "More options". It makes a
 * blank video through the Studio host (prim tooling), then the project opens in the editor; your agent builds the scenes.
 */
import { userMessage } from "../state/errors.ts";
import { useEffect, useMemo, useState } from "react";
import { Button, Callout, Dialog, FieldLabel, SelectMenu, TextField, cn } from "@mosio/ui";
import { ArrowsChevronDown } from "@mosio/ui/icons";
import { useStudio, useStudioContext } from "../state/react.ts";
import { BLANK_DURATION, BLANK_FPS } from "../state/host-api.ts";
import { buildRequest, initialWizard, setDuration, setFps, setName, setRatio, type WizardState } from "../state/new-video.ts";

function NumberInput({ label, value, onChange, testId, integer }: { label: string; value: number | undefined; onChange: (v: number | undefined) => void; testId?: string; integer?: boolean }) {
  const [draft, setDraft] = useState(value === undefined ? "" : String(value));
  useEffect(() => setDraft((d) => (Number(d) === value ? d : value === undefined ? "" : String(value))), [value]);
  return (
    <TextField
      label={label}
      testId={testId}
      value={draft}
      onChange={(t) => {
        setDraft(t);
        const n = t.trim() === "" ? undefined : Number(t);
        onChange(n === undefined || Number.isFinite(n) ? (n !== undefined && integer ? Math.round(n) : n) : value);
      }}
    />
  );
}

function Choice({ label, value, options, onChange, testId }: { label: string; value: string; options: { value: string; label: string }[]; onChange: (v: string) => void; testId?: string }) {
  const cur = options.find((o) => o.value === value);
  return (
    <div className="flex flex-col gap-1.5">
      <FieldLabel>{label}</FieldLabel>
      <SelectMenu
        side="bottom"
        value={value}
        items={options}
        onSelect={onChange}
        trigger={
          <button type="button" data-testid={testId} className="flex h-(--control-lg) w-full items-center justify-between rounded-lg border border-border-default bg-surface-card px-2.5 text-left font-sans text-[13px] text-text-primary outline-none hover:border-border-strong focus-visible:ring-2 focus-visible:ring-accent-blue-edge">
            <span className="truncate">{cur?.label ?? value}</span>
            <ArrowsChevronDown size={13} className="text-text-secondary" />
          </button>
        }
      />
    </div>
  );
}

function Wizard({ onDone }: { onDone: () => void }) {
  const { controller } = useStudioContext();
  const taken = useStudio((s) => (s.host.info?.recents ?? []).map((r) => r.projectId.split("/").pop() ?? ""));
  const busy = useStudio((s) => s.busy);
  const workspaceDir = useStudio((s) => s.host.info?.workspaceDir ?? null);
  const [st, setSt] = useState<WizardState>(() => initialWizard(taken));
  const [submitErr, setSubmitErr] = useState<string | null>(null);
  const [showErrors, setShowErrors] = useState(false);
  const [showMore, setShowMore] = useState(false);
  const built = useMemo(() => buildRequest(st), [st]);
  const errors = useMemo(() => new Map((built.ok ? [] : built.problems).map((p) => [p.path, p.message])), [built]);
  const owned = (k: string) => (showErrors ? errors.get(k) : undefined);
  // frame rate and duration open by themselves when one of them is the problem
  const moreOpen = showMore || !!owned("/format/duration_s") || !!owned("/fps");
  const create = () => {
    setShowErrors(true);
    setSubmitErr(null);
    if (!built.ok) return;
    controller.createVideo(built.request).then(onDone, (e: unknown) => setSubmitErr(userMessage(e)));
  };
  return (
    <div className="flex flex-col gap-4" data-testid="new-video">
      {/* agentic first: a name, a place and a size are all a new video needs; your agent builds the scenes */}
      <div className="grid grid-cols-[1fr_1.3fr] gap-3">
        <div className="flex flex-col gap-1">
          <TextField label="Name" testId="video-name" value={st.name} onChange={(t) => setSt((s) => setName(s, t))} />
          {owned("/name") && <span className="text-[11px] text-status-error">{owned("/name")}</span>}
        </div>
        <div className="flex min-w-0 flex-col gap-1.5">
          <FieldLabel>Location</FieldLabel>
          <div className="flex h-(--control-lg) min-w-0 items-center rounded-lg border border-border-default bg-surface-ground px-2.5 font-mono text-xs text-text-secondary" title={workspaceDir ? `${workspaceDir}/${st.name}` : undefined} data-testid="video-location">
            <span className="truncate">{workspaceDir ? `${workspaceDir}/` : "Studio workspace/"}</span>
            <span className="shrink-0 text-text-primary">{st.name || "…"}</span>
          </div>
        </div>
      </div>

      <div className="flex flex-col gap-1.5">
        <FieldLabel>Size</FieldLabel>
        <div className="grid grid-cols-3 gap-2" role="radiogroup" aria-label="Size">
          {SIZES.map((z) => {
            const on = st.ratio === z.ratio;
            return (
              <button
                key={z.ratio}
                type="button"
                role="radio"
                aria-checked={on}
                data-testid={`ratio-${z.ratio}`}
                onClick={() => setSt((s) => setRatio(s, z.ratio))}
                className={cn(
                  "flex flex-col items-center gap-1.5 rounded-lg border px-2 py-3 outline-none focus-visible:ring-2 focus-visible:ring-accent-blue-edge disabled:opacity-(--opacity-disabled)",
                  on ? "border-accent-blue-edge bg-accent-blue-glow" : "border-border-default hover:bg-surface-hover",
                )}
              >
                <span className="flex h-10 items-center"><span className={cn("rounded-[3px] border-[1.5px]", on ? "border-accent-blue" : "border-text-secondary")} style={{ width: z.w, height: z.h }} /></span>
                <span className="text-[13px] font-medium text-text-primary">{z.ratio}</span>
                <span className="font-mono text-[11px] text-text-secondary tabular-nums">{z.px}</span>
                <span className="text-[11px] text-text-secondary">{z.use}</span>
              </button>
            );
          })}
        </div>
        {owned("/format/ratio") && <span className="text-[11px] text-status-error">{owned("/format/ratio")}</span>}
      </div>

      <div className="flex flex-wrap gap-x-4 gap-y-1 border-t border-border-default pt-3 text-xs">
        <button type="button" aria-expanded={moreOpen} onClick={() => setShowMore((v) => !v)} className="flex items-center gap-1 rounded-sm text-text-secondary outline-none hover:text-text-primary focus-visible:ring-2 focus-visible:ring-accent-blue-edge" data-testid="new-video-more">
          <ArrowsChevronDown size={12} className={cn(!moreOpen && "-rotate-90")} />
          More options <span className="tabular-nums">· {st.fps} fps · {st.duration_s} s</span>
        </button>
      </div>

      {moreOpen && (
        <div className="grid grid-cols-2 gap-3">
          <div className="flex flex-col gap-1">
            <Choice label="Frame rate" testId="fps" value={String(st.fps)} options={BLANK_FPS.map((f) => ({ value: String(f), label: `${f} fps` }))} onChange={(v) => setSt((s) => setFps(s, Number(v)))} />
            {owned("/fps") && <span className="text-[11px] text-status-error">{owned("/fps")}</span>}
          </div>
          <div className="flex flex-col gap-1">
            <NumberInput label={`Duration (seconds, ${BLANK_DURATION.min} to ${BLANK_DURATION.max})`} testId="duration" value={st.duration_s} onChange={(n) => setSt((s) => setDuration(s, n ?? 0))} />
            {owned("/format/duration_s") && <span className="text-[11px] text-status-error">{owned("/format/duration_s")}</span>}
          </div>
        </div>
      )}

      {showErrors && !built.ok && <Callout tone="warning" testId="new-video-problems">{built.problems.length} problem{built.problems.length === 1 ? "" : "s"} to fix before creating.</Callout>}
      {submitErr && (
        <Callout tone="error" testId="new-video-error">
          {submitErr}
        </Callout>
      )}
      {/* pinned to the bottom of the dialog's scroll area: Create is always in view */}
      <div className="sticky -bottom-4 -mx-4 -mb-4 flex justify-end gap-2 border-t border-border-default bg-surface-card px-4 py-3">
        <Button variant="primary" size="md" onClick={create} disabled={!!busy} data-testid="new-video-create">
          {busy ?? "Create video"}
        </Button>
      </div>
    </div>
  );
}

/** the three sizes: a drawn frame at the ratio, its pixels and where it is used */
const SIZES = [
  { ratio: "16:9", px: "1920×1080", use: "YouTube, web", w: 36, h: 20 },
  { ratio: "9:16", px: "1080×1920", use: "Reels, TikTok, Shorts", w: 20, h: 36 },
  { ratio: "1:1", px: "1080×1080", use: "Feed posts", w: 28, h: 28 },
] as const satisfies readonly { ratio: WizardState["ratio"]; px: string; use: string; w: number; h: number }[];

export function NewVideoDialog() {
  const { controller } = useStudioContext();
  const open = useStudio((s) => s.dialog === "new-video");
  return (
    <Dialog open={open} onOpenChange={(o) => !o && controller.setDialog(null)} title="New video" description="Name it and pick a size. It starts as one title scene; your agent (Claude Code, Codex, ...) builds the rest." className="w-[620px] top-[10%]" testId="dialog-new-video">
      {open && <Wizard onDone={() => controller.setDialog(null)} />}
    </Dialog>
  );
}
