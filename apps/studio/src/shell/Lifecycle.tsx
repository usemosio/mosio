/** Project lifecycle MVP: dashboard (no project open), open-directory and new-from-template dialogs, recents. */
import { userMessage } from "../state/errors.ts";
import { useEffect, useState } from "react";
import { Button, Callout, Card, CardBody, CardHeader, Dialog, FieldLabel, TextField, cn } from "@mosio/ui";
import { ActionsSettings, HugeCopy, MediaFolderPlus, MediaCode } from "@mosio/ui/icons";
import { useStudio, useStudioContext } from "../state/react.ts";
import { CLASSIC_LAYOUT, STUDIO_CREATE } from "../state/features.ts";
import { agoId } from "../state/model.ts";
import { PROJECT_NAME_RE, type TemplateInfo } from "../state/host-api.ts";

function OpenForm({ onDone }: { onDone?: () => void }) {
  const { controller } = useStudioContext();
  const [dir, setDir] = useState(() => controller.state.openDraft ?? "");
  const [err, setErr] = useState<string | null>(null);
  const busy = useStudio((s) => s.busy);
  const submit = async () => {
    setErr(null);
    try {
      await controller.openProject(dir.trim(), true);
      controller.store.set({ openDraft: null });
      onDone?.();
    } catch (e) {
      setErr(userMessage(e));
    }
  };
  return (
    <form className="flex flex-col gap-2" onSubmit={(e) => (e.preventDefault(), void submit())}>
      <TextField label="Folder of a video (the folder with its mosio.json)" value={dir} onChange={setDir} placeholder="/home/you/videos/promo" testId="open-dir-input" />
      <div className="flex gap-2">
        <Button type="submit" variant="primary" size="md" disabled={!dir.trim() || !!busy} data-testid="open-dir-submit">
          {busy ?? "Open"}
        </Button>
      </div>
      {err && <Callout tone="error" testId="open-error">{err}</Callout>}
    </form>
  );
}

function NewForm({ templates, onDone }: { templates: TemplateInfo[]; onDone?: () => void }) {
  const { controller } = useStudioContext();
  const [tpl, setTpl] = useState<string>(templates[0]?.id ?? "");
  const [name, setName] = useState("");
  const [err, setErr] = useState<string | null>(null);
  const busy = useStudio((s) => s.busy);
  useEffect(() => setName((n) => n || `${tpl}-${new Date().toISOString().slice(5, 16).replace(/[-:T]/g, "")}`), [tpl]);
  const valid = PROJECT_NAME_RE.test(name);
  return (
    <form
      className="flex flex-col gap-3"
      onSubmit={(e) => {
        e.preventDefault();
        setErr(null);
        controller.createProject(tpl, name).then(() => onDone?.(), (x: unknown) => setErr(x instanceof Error ? x.message : String(x)));
      }}
    >
      <div className="flex flex-col gap-1.5">
        <FieldLabel>Template (repository fixtures)</FieldLabel>
        <div className="grid max-h-56 grid-cols-1 gap-1 overflow-y-auto" role="radiogroup" aria-label="Template">
          {templates.map((t) => (
            <button
              type="button"
              role="radio"
              aria-checked={tpl === t.id}
              key={t.id}
              data-testid={`template-${t.id}`}
              onClick={() => {
                setTpl(t.id);
                setName("");
              }}
              className={cn("flex flex-col gap-0.5 rounded-lg border px-2.5 py-2 text-left outline-none focus-visible:ring-2 focus-visible:ring-accent-blue-edge", tpl === t.id ? "border-accent-blue-edge bg-accent-blue-glow" : "border-border-default hover:bg-surface-hover")}
            >
              <span className="text-[13px] text-text-primary">{t.name}</span>
              <span className="text-xs text-text-secondary">
                {t.width}×{t.height} · {t.fps} fps · {t.scenes} scenes · {Math.round(t.frames / t.fps)} s
              </span>
            </button>
          ))}
          {templates.length === 0 && <span className="text-xs text-text-secondary">The host found no templates.</span>}
        </div>
      </div>
      <TextField label="Name (folder in the Studio workspace)" value={name} onChange={setName} testId="new-name-input" />
      <Button type="submit" variant="primary" size="md" disabled={!tpl || !valid || !!busy} data-testid="new-submit" className="self-start">
        {busy ?? "Create and open"}
      </Button>
      {!valid && name && <Callout tone="warning">Letters, digits, space, dot, dash and underscore; at most 64 characters.</Callout>}
      {err && <Callout tone="error" testId="new-error">{err}</Callout>}
    </form>
  );
}

export function ProjectDialogs() {
  const { controller } = useStudioContext();
  const dialog = useStudio((s) => s.dialog);
  const templates = useStudio((s) => s.host.info?.templates ?? []);
  const close = (o: boolean) => {
    if (o) return;
    controller.setDialog(null);
    controller.store.set({ openDraft: null });
  };
  return (
    <>
      <Dialog open={dialog === "open-project"} onOpenChange={close} title="Open a folder" testId="dialog-open">
        <OpenForm onDone={() => controller.setDialog(null)} />
      </Dialog>
      <Dialog open={dialog === "new-project"} onOpenChange={close} title="New project from a template" testId="dialog-new">
        <NewForm templates={templates} onDone={() => controller.setDialog(null)} />
      </Dialog>
    </>
  );
}

export function Dashboard() {
  const { controller, toasts } = useStudioContext();
  const host = useStudio((s) => s.host);
  const conn = useStudio((s) => s.connection);
  const projectError = useStudio((s) => s.project?.error ?? null);
  const recents = host.info?.recents ?? [];
  const ui = host.info?.ui;
  const canOpenFolder = ui?.openFolder ?? true;
  const listed = host.info?.projects;
  // the workspace's videos and the folders opened from elsewhere share one grid (deduped by projectId)
  const cards: VideoCard[] = [
    ...(listed ?? []).map((p) => ({ id: p.projectId, name: p.name, ratio: aspect(p.width, p.height), unix: Date.parse(p.updatedAt) / 1000, outside: false })),
    ...recents.filter((r) => !listed?.some((p) => p.projectId === r.projectId)).map((r) => ({ id: r.projectId, name: r.name, ratio: null, unix: Date.parse(r.openedAt) / 1000, outside: !!listed })),
  ];
  const open = (id: string) => void controller.openProject(id).catch(() => {});
  const copy = () =>
    void navigator.clipboard.writeText("mosio init ./video-baru && mosio studio ./video-baru").then(
      () => toasts.show({ tone: "success", message: "Disalin" }),
      () => toasts.show({ tone: "error", message: "Tidak bisa disalin dari sini." }),
    );
  return (
    <div className="mosio-stage-grid flex min-h-0 flex-1 items-start justify-center overflow-y-auto px-4 py-6 font-sans @min-[768px]:p-10" data-testid="dashboard">
      <div className="flex w-full max-w-[1040px] flex-col gap-4" data-testid="your-videos">
        <div className="flex items-center gap-2">
          <span className="rv-serif flex-1 text-[22px] text-text-primary">Video kamu</span>
          {canOpenFolder ? (
            <button type="button" className="rv-pill" data-testid="home-open-folder" disabled={!host.available} onClick={() => controller.setDialog("open-project")}>
              Buka folder…
            </button>
          ) : (
            ui?.homeUrl && (
              <a className="rv-pill" data-testid="home-back" href={ui.homeUrl}>
                Kembali ke video
              </a>
            )
          )}
          <button type="button" aria-label="Pengaturan" title="Pengaturan" data-testid="home-settings" onClick={() => controller.setDialog("settings")} className="flex h-8 w-8 items-center justify-center rounded-lg text-text-secondary outline-none hover:bg-surface-hover hover:text-text-primary focus-visible:ring-2 focus-visible:ring-accent-blue-edge">
            <ActionsSettings size={16} />
          </button>
        </div>
        {!host.available && (
          <Callout tone="warning">
            Halaman ini dibuka tanpa Studio host, jadi tidak bisa membuka folder proyek atau menghubungi Core. Jalankan dengan `npm run start -w @mosio/studio`.
            {host.error ? ` (${host.error})` : ""}
          </Callout>
        )}
        {(conn.error || projectError) && <Callout tone="error">{conn.error ?? projectError}</Callout>}
        {cards.length === 0 ? (
          <p className="py-6 text-[13px] text-text-secondary">{host.available && listed === undefined && canOpenFolder ? "Host ini tidak menampilkan workspace; pakai Buka folder…." : "Belum ada video."}</p>
        ) : (
          <div className="grid grid-cols-1 gap-3 @min-[768px]:grid-cols-2 @min-[1024px]:grid-cols-3">
            {cards.map((c) => (
              <button
                key={c.id}
                type="button"
                data-testid={c.outside || !listed ? "recent-item" : "project-item"}
                title={c.id}
                onClick={() => open(c.id)}
                className="flex min-w-0 flex-col gap-1 rounded-xl border border-border-default bg-surface-card p-4 text-left outline-none transition-colors duration-150 hover:bg-surface-hover focus-visible:ring-2 focus-visible:ring-accent-blue-edge"
              >
                <span className="truncate text-[14px] font-medium text-text-primary">{c.name}</span>
                <span className="flex items-center gap-2 text-[12px] text-text-secondary tabular-nums">
                  {c.ratio && <span>{c.ratio}</span>}
                  <span>{agoId(c.unix)}</span>
                </span>
                {c.outside && <span className="truncate text-[11px] text-text-secondary">di luar workspace · {folderOf(c.id)}</span>}
              </button>
            ))}
          </div>
        )}
        {!STUDIO_CREATE && (
          <div className="flex items-center gap-2 rounded-xl border border-border-default px-3 py-2.5 text-[13px] text-text-secondary" data-testid="agent-start-card">
            <span className="min-w-0 flex-1">Minta agent kamu: “Bikin video Mosio di folder baru”</span>
            <button type="button" aria-label="Salin perintah terminal" title="Salin perintah terminal" data-testid="agent-start-command" onClick={copy} className="flex h-8 w-8 shrink-0 items-center justify-center rounded-lg outline-none hover:bg-surface-hover hover:text-text-primary focus-visible:ring-2 focus-visible:ring-accent-blue-edge">
              <HugeCopy size={15} />
            </button>
          </div>
        )}
        {STUDIO_CREATE && (
          <>
            <Card tone="blue" testId="new-video-card">
              <CardHeader title={CLASSIC_LAYOUT ? "New video" : "Video baru"} kind={<MediaFolderPlus size={13} />} />
              <CardBody className="flex items-center gap-3">
                <span className="flex-1">{CLASSIC_LAYOUT ? "Start from a blank video on your format (16:9, 9:16 or 1:1); the project opens in the editor, and scenes come from primitives." : "Mulai dari video kosong dengan format pilihanmu (16:9, 9:16 atau 1:1); proyek terbuka di editor."}</span>
                <Button variant="primary" size="md" data-testid="home-new-video" disabled={!host.available} onClick={() => controller.setDialog("new-video")}>
                  {CLASSIC_LAYOUT ? "New video" : "Video baru"}
                </Button>
              </CardBody>
            </Card>
            <Card tone="blue">
              <CardHeader title={CLASSIC_LAYOUT ? "New from a template" : "Baru dari template"} kind={<MediaFolderPlus size={13} />} />
              <CardBody>{host.available ? <NewForm templates={host.info?.templates ?? []} /> : CLASSIC_LAYOUT ? "Needs the Studio host." : "Butuh Studio host."}</CardBody>
            </Card>
            {/* the simulated runtime is a UI-development tool: only in the full (?create) Studio */}
            <Card tone="amber">
              <CardHeader title="Mock runtime" kind={<MediaCode size={13} />} dot="warning" />
              <CardBody className="flex items-center gap-3">
                <span className="flex-1">Simulated projects in the browser, for UI work without a Core. Everything it shows is labelled “Mock runtime”.</span>
                <Button variant="amber" size="md" data-testid="open-mock" onClick={() => void controller.openMock().catch(() => {})}>
                  Open mock project
                </Button>
              </CardBody>
            </Card>
          </>
        )}
      </div>
    </div>
  );
}

interface VideoCard {
  id: string;
  name: string;
  ratio: string | null;
  unix: number;
  outside: boolean;
}

/** the last part of a path: what a person calls the folder */
const folderOf = (p: string) => p.replace(/[\\/]+$/, "").split(/[\\/]/).pop() ?? p;

/** the aspect a project renders at, as people say it ("9:16") */
function aspect(w: number | null, h: number | null) {
  if (!w || !h) return null;
  const g = (a: number, b: number): number => (b ? g(b, a % b) : a);
  const d = g(w, h);
  const r = `${w / d}:${h / d}`;
  return r.length <= 5 ? r : w > h ? "landscape" : w < h ? "portrait" : "square";
}
