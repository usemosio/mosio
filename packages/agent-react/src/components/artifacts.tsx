/**
 * Artifact cards. Artifacts are validated data (schema `mosio.artifact.<kind>/1`); each kind is rendered by a
 * trusted component, never by agent-supplied markup. Media are project paths resolved by the host (`mediaUrl`).
 * - scene_alternatives → "Refinement Panel" / "Asset Selection Panel" (Direct, Storyboard artboards)
 * - storyboard → "Opened Panel Row" + frame grid; `StoryboardBoard` is the editable workspace view
 * - other kinds → generic card with the kind's fields
 */
import type { ArtifactSummary, BriefData, SceneAlternativesData, StoryboardData } from "@mosio/agent-protocol";
import { useState } from "react";
import { cn } from "../cn.ts";
import { LayoutIcon } from "../icons.tsx";
import { Button, Card, CardActions, CardHeader } from "./primitives.tsx";

export interface ArtifactActions {
  onApproveArtifact(id: string, version: number): void;
  onRejectArtifact(id: string): void;
  onSelectOption(id: string, option: string): void;
  onEditArtifact?: (artifact: ArtifactSummary, data: Record<string, unknown>) => void;
  onOpenArtifact?: (artifact: ArtifactSummary) => void;
  onPreviewOption?: (artifact: ArtifactSummary, option: string) => void;
}

const kindLabel: Record<string, string> = {
  brief: "Brief",
  creative_direction: "Direction",
  script: "Script",
  storyboard: "Storyboard",
  reference_analysis: "Reference",
  styleframes: "Styleframes",
  asset_plan: "Assets",
  scene_alternatives: "Refinement",
  revision_proposal: "Proposal",
  render_report: "Render",
};

function StatusTag({ a }: { a: ArtifactSummary }) {
  if (a.status === "approved") return <span className="font-sans text-xs text-accent-blue-text">Approved v{a.approved_version}</span>;
  if (a.status === "rejected") return <span className="font-sans text-xs text-text-secondary">Rejected</span>;
  return <span className="font-sans text-xs text-accent-blue-text">{kindLabel[a.kind] ?? a.kind}</span>;
}

function Frame({ src, alt, selected, height, letter, onClick }: { src: string; alt: string; selected: boolean; height: string; letter?: string; onClick?: () => void }) {
  return (
    <button
      type="button"
      onClick={onClick}
      aria-pressed={selected}
      aria-label={alt}
      className={cn("relative block w-full min-w-0 overflow-clip rounded-md bg-scene-ground", height, selected ? "shadow-[0px_0px_0px_2px_var(--color-accent-blue)]" : "shadow-[0px_0px_0px_1px_var(--color-border-strong)]")}
    >
      {src ? <img src={src} alt="" className="absolute inset-0 size-full object-cover" loading="lazy" draggable={false} /> : <span className="mosio-agent-hatch absolute inset-0 block" />}
      {letter && (
        <span className={cn("absolute top-[5px] left-[5px] flex size-4 items-center justify-center rounded-full", selected ? "bg-accent-blue" : "bg-surface-card")}>
          <span className="font-sans text-[10px] leading-normal font-semibold text-text-on-accent">{letter}</span>
        </span>
      )}
    </button>
  );
}

/** Option picker: Refinement Panel (frames 150 px, letters) or Asset Selection Panel (frames 96 px). */
export function SceneAlternativesArtifact({ artifact, actions, mediaUrl }: { artifact: ArtifactSummary; actions: ArtifactActions; mediaUrl: (p: string) => string }) {
  const data = artifact.data as unknown as SceneAlternativesData;
  const options = Array.isArray(data.options) ? data.options : [];
  const [local, setLocal] = useState<string | null>(null);
  const selected = local ?? artifact.selected ?? options[0]?.id ?? null;
  const asset = !/caption|placement|refine/i.test(artifact.title) && options.every((o) => o.label.length < 18);
  const letters = !asset;
  const sel = options.find((o) => o.id === selected);
  const decided = artifact.status === "approved";
  return (
    <Card tone={asset ? "strong" : "blue"} data-testid="artifact-scene-alternatives" data-status={artifact.status}>
      <CardHeader title={artifact.title} kind={decided ? <StatusTag a={artifact} /> : asset ? "Asset" : "Refinement"} />
      <div className="grid grid-cols-3 gap-2 p-2.5">
        {options.map((o, i) => {
          const isSel = o.id === selected;
          return (
            <div key={o.id} className="flex min-w-0 flex-col gap-1.5">
              <Frame
                src={o.image ? mediaUrl(o.image.uri) : ""}
                alt={o.label}
                selected={isSel}
                height={asset ? "h-24" : "h-[150px]"}
                letter={letters ? (String.fromCharCode(65 + i) as string) : undefined}
                onClick={
                  decided
                    ? undefined
                    : () => {
                        setLocal(o.id);
                        actions.onSelectOption(artifact.id, o.id);
                      }
                }
              />
              <span className={cn("block font-sans text-xs leading-[1.3]", isSel ? "font-medium text-text-primary" : "text-text-secondary")}>{o.label}</span>
            </div>
          );
        })}
      </div>
      {!decided && sel && (
        <CardActions>
          <Button variant="primary" onClick={() => actions.onApproveArtifact(artifact.id, artifact.version)}>
            {letters ? `Apply ${String.fromCharCode(65 + options.indexOf(sel))}` : `Use ${sel.label.toLowerCase()}`}
          </Button>
          {actions.onPreviewOption && (
            <Button variant="ghost" onClick={() => actions.onPreviewOption!(artifact, sel.id)}>
              Preview in player
            </Button>
          )}
        </CardActions>
      )}
    </Card>
  );
}

/** "Opened Panel Row": link to an artifact that lives in the workspace. */
export function OpenedPanelRow({ title, meta, onOpen }: { title: string; meta: string; onOpen?: () => void }) {
  return (
    <button type="button" onClick={onOpen} className="flex h-11 w-full items-center gap-2.5 rounded-xl border border-accent-blue-edge bg-accent-blue-glow px-3 text-left hover:brightness-125">
      <span className="block size-[15px] shrink-0 text-accent-blue-text">
        <LayoutIcon />
      </span>
      <span className="flex min-w-0 flex-1 flex-col">
        <span className="block truncate font-sans text-[13px] leading-normal font-medium text-text-primary">{title}</span>
        <span className="block truncate font-sans text-xs leading-normal text-text-secondary">{meta}</span>
      </span>
    </button>
  );
}

export function StoryboardArtifact({ artifact, actions, mediaUrl }: { artifact: ArtifactSummary; actions: ArtifactActions; mediaUrl: (p: string) => string }) {
  const frames = (artifact.data as unknown as StoryboardData).frames ?? [];
  const total = frames.reduce((s, f) => s + (f.duration_s ?? 0), 0);
  const decided = artifact.status !== "proposed" && artifact.status !== "draft";
  if (actions.onOpenArtifact) {
    // In Studio the board lives in the workspace (Storyboard artboard): the panel only links to it.
    return (
      <div data-testid="artifact-storyboard" data-status={artifact.status}>
        <OpenedPanelRow
          title={artifact.title}
          meta={`Open in workspace · ${frames.length} frames${total ? ` · ${total.toFixed(1)} s` : ""}${artifact.status === "approved" ? " · approved" : artifact.status === "rejected" ? " · changes requested" : ` · v${artifact.version}`}`}
          onOpen={() => actions.onOpenArtifact!(artifact)}
        />
      </div>
    );
  }
  return (
    <div className="flex flex-col gap-2" data-testid="artifact-storyboard" data-status={artifact.status}>
      <OpenedPanelRow title={artifact.title} meta={`${frames.length} frames${total ? ` · ${total.toFixed(1)} s` : ""} · v${artifact.version}${artifact.status === "approved" ? " · approved" : ""}`} />
      <Card tone="strong">
        <div className="grid grid-cols-3 gap-2 p-2.5">
          {frames.map((f, i) => (
            <div key={f.id} className="flex min-w-0 flex-col gap-1.5">
              <Frame src={f.image ? mediaUrl(f.image.uri) : ""} alt={f.title} selected={artifact.selected === f.id} height="h-24" onClick={() => actions.onSelectOption(artifact.id, f.id)} />
              <span className="block truncate font-sans text-xs leading-normal font-medium text-text-primary">
                {i + 1}. {f.title}
              </span>
            </div>
          ))}
        </div>
        {!decided && (
          <CardActions>
            <Button variant="primary" onClick={() => actions.onApproveArtifact(artifact.id, artifact.version)}>
              Approve storyboard
            </Button>
            <Button variant="ghost" onClick={() => actions.onRejectArtifact(artifact.id)}>
              Request changes
            </Button>
          </CardActions>
        )}
      </Card>
    </div>
  );
}

/** Editable storyboard for the Studio workspace (outside the narrow panel). Saves a new version per edit. */
export function StoryboardBoard({ artifact, actions, mediaUrl }: { artifact: ArtifactSummary; actions: ArtifactActions; mediaUrl: (p: string) => string }) {
  const data = artifact.data as unknown as StoryboardData;
  const [draft, setDraft] = useState<StoryboardData>(data);
  const [dirty, setDirty] = useState(false);
  const upd = (i: number, k: "title" | "description" | "on_screen", v: string) => {
    setDraft({ frames: draft.frames.map((f, j) => (j === i ? { ...f, [k]: v } : f)) });
    setDirty(true);
  };
  return (
    <section className="flex flex-col gap-3" data-testid="storyboard-board" aria-label={artifact.title}>
      <header className="flex items-center gap-2">
        <h2 className="flex-1 font-sans text-sm font-semibold text-text-primary">{artifact.title}</h2>
        <span className="font-sans text-xs text-text-secondary">
          v{artifact.version} · {artifact.author === "user" ? "edited by you" : "by the agent"}
        </span>
        {dirty && actions.onEditArtifact && (
          <Button
            variant="outline"
            onClick={() => {
              actions.onEditArtifact!(artifact, draft as unknown as Record<string, unknown>);
              setDirty(false);
            }}
          >
            Save version
          </Button>
        )}
        {artifact.status !== "approved" && (
          <Button variant="primary" disabled={dirty} onClick={() => actions.onApproveArtifact(artifact.id, artifact.version)}>
            Approve
          </Button>
        )}
      </header>
      <div className="grid grid-cols-[repeat(auto-fill,minmax(180px,1fr))] gap-3">
        {draft.frames.map((f, i) => (
          <article key={f.id} className="flex flex-col gap-2 rounded-xl border border-border-strong bg-surface-card p-2.5">
            <div className="relative aspect-[9/16] max-h-64 overflow-clip rounded-md bg-scene-ground">
              {f.image ? <img src={mediaUrl(f.image.uri)} alt="" className="absolute inset-0 size-full object-cover" /> : <span className="mosio-agent-hatch absolute inset-0 block" />}
              <span className="absolute top-1.5 left-1.5 rounded-full bg-surface-card px-1.5 font-sans text-[10px] font-semibold text-text-on-accent">{i + 1}</span>
              {f.duration_s != null && <span className="absolute right-1.5 bottom-1.5 rounded bg-surface-card/80 px-1 font-mono text-[10px] text-text-primary">{f.duration_s}s</span>}
            </div>
            <input aria-label={`Frame ${i + 1} title`} value={f.title} onChange={(e) => upd(i, "title", e.target.value)} className="rounded-md bg-transparent px-1 font-sans text-[13px] font-medium text-text-primary outline-none focus:bg-surface-hover" />
            <textarea aria-label={`Frame ${i + 1} description`} value={f.description} rows={3} onChange={(e) => upd(i, "description", e.target.value)} className="resize-none rounded-md bg-transparent px-1 font-sans text-xs leading-[1.4] text-text-secondary outline-none focus:bg-surface-hover" />
            <input aria-label={`Frame ${i + 1} on-screen text`} placeholder="On-screen text" value={f.on_screen ?? ""} onChange={(e) => upd(i, "on_screen", e.target.value)} className="rounded-md bg-transparent px-1 font-sans text-xs text-accent-blue-text outline-none placeholder:text-text-secondary/60 focus:bg-surface-hover" />
          </article>
        ))}
      </div>
    </section>
  );
}

function Field({ k, v }: { k: string; v: unknown }) {
  if (v == null || v === "" || (Array.isArray(v) && v.length === 0)) return null;
  return (
    <div className="flex flex-col gap-0.5 px-3">
      <span className="font-sans text-[11px] text-text-secondary">{k}</span>
      <span className="font-sans text-xs leading-[1.4] break-words whitespace-pre-wrap text-text-primary">{Array.isArray(v) ? v.join(" · ") : typeof v === "object" ? JSON.stringify(v) : String(v)}</span>
    </div>
  );
}

function GenericBody({ a }: { a: ArtifactSummary }) {
  const d = a.data as Record<string, unknown>;
  switch (a.kind) {
    case "brief": {
      const b = d as unknown as BriefData;
      const f = b.format;
      return (
        <>
          <Field k="Goal" v={b.goal} />
          <Field k="Audience" v={b.audience} />
          <Field k="Message" v={b.message} />
          <Field k="Call to action" v={b.call_to_action} />
          <Field k="Tone" v={b.tone} />
          <Field k="Format" v={f ? [f.width && f.height ? `${f.width}×${f.height}` : null, f.fps ? `${f.fps} fps` : null, f.duration_s ? `${f.duration_s} s` : null].filter(Boolean) : null} />
        </>
      );
    }
    case "creative_direction":
      return (
        <>
          <Field k="Direction" v={d.summary} />
          {Array.isArray(d.palette) && (
            <div className="flex gap-1 px-3">
              {(d.palette as string[]).map((c) => (
                <span key={c} title={c} className="block size-5 rounded-md border border-border-strong" style={{ background: /^#[0-9a-fA-F]{3,8}$/.test(c) ? c : "transparent" }} />
              ))}
            </div>
          )}
          <Field k="Motion" v={d.motion} />
        </>
      );
    case "script":
      return (
        <ol className="flex flex-col gap-1 px-3">
          {((d.beats as { id: string; on_screen: string; voiceover?: string; duration_s?: number }[]) ?? []).map((b, i) => (
            <li key={b.id} className="font-sans text-xs leading-[1.4] text-text-primary">
              <span className="text-text-secondary">{i + 1}.</span> {b.on_screen}
              {b.voiceover && <span className="block text-text-secondary">VO: {b.voiceover}</span>}
            </li>
          ))}
        </ol>
      );
    case "asset_plan":
      return (
        <div className="flex flex-col">
          {((d.assets as { id: string; kind: string; description: string; status: string }[]) ?? []).map((x) => (
            <div key={x.id} className="flex min-h-[26px] items-center gap-2 px-3">
              <span className="flex-1 truncate font-sans text-xs text-text-primary">{x.description}</span>
              <span className="font-sans text-xs text-text-secondary">{x.status}</span>
            </div>
          ))}
        </div>
      );
    default:
      return (
        <>
          {Object.entries(d)
            .slice(0, 8)
            .map(([k, v]) => (
              <Field key={k} k={k.replace(/_/g, " ")} v={v} />
            ))}
        </>
      );
  }
}

export function GenericArtifact({ artifact, actions }: { artifact: ArtifactSummary; actions: ArtifactActions }) {
  const pending = artifact.status === "proposed" || artifact.status === "draft";
  return (
    <Card tone={pending ? "blue" : "strong"} data-testid={`artifact-${artifact.kind}`} data-status={artifact.status}>
      <CardHeader title={artifact.title} kind={<StatusTag a={artifact} />} />
      <div className="flex flex-col gap-2 py-2.5">
        <GenericBody a={artifact} />
      </div>
      {pending && (
        <CardActions>
          <Button variant="primary" onClick={() => actions.onApproveArtifact(artifact.id, artifact.version)}>
            Approve
          </Button>
          {actions.onOpenArtifact && (
            <Button variant="outline" onClick={() => actions.onOpenArtifact!(artifact)}>
              Edit
            </Button>
          )}
          <Button variant="ghost" onClick={() => actions.onRejectArtifact(artifact.id)}>
            Reject
          </Button>
        </CardActions>
      )}
    </Card>
  );
}

export function ArtifactCard({ artifact, actions, mediaUrl }: { artifact: ArtifactSummary; actions: ArtifactActions; mediaUrl: (p: string) => string }) {
  switch (artifact.kind) {
    case "scene_alternatives":
    case "styleframes":
      if (artifact.kind === "styleframes") {
        const frames = ((artifact.data as { frames?: { id: string; title: string; image?: { uri: string } }[] }).frames ?? []).map((f) => ({ id: f.id, label: f.title, image: f.image }));
        return <SceneAlternativesArtifact artifact={{ ...artifact, data: { question: artifact.title, options: frames } }} actions={actions} mediaUrl={mediaUrl} />;
      }
      return <SceneAlternativesArtifact artifact={artifact} actions={actions} mediaUrl={mediaUrl} />;
    case "storyboard":
      return <StoryboardArtifact artifact={artifact} actions={actions} mediaUrl={mediaUrl} />;
    default:
      return <GenericArtifact artifact={artifact} actions={actions} />;
  }
}
