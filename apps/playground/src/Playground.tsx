import { useCallback, useEffect, useMemo, useRef, useState, type KeyboardEvent } from "react";
import {
  Button, MosioPlayerProvider, PlayerStage, TimecodeReadout, TooltipProvider, TransportControls, cn, useKeyboard, usePlaybackState,
  useCurrentFrame, useMosioPlayer,
} from "@mosio/player-react";
import { downloadBlob, projectZip } from "./lib/download.ts";
import { projectId, type PlaygroundRuntime } from "./lib/engine.ts";
import { examples, fontsEmbedded } from "./runtime.ts";

/** typing pauses this long before the preview hot-reloads */
const DEBOUNCE_MS = 300;

const READ_ONLY = new Set(["mosio.json"]);
const label = (path: string) => path;

export function Playground({ rt, exampleId }: { rt: PlaygroundRuntime; exampleId: string }) {
  const example = examples.find((e) => e.id === exampleId)!;
  const paths = useMemo(() => Object.keys(example.files), [example]);
  const firstScene = paths.find((p) => p.startsWith("scenes/")) ?? paths[0]!;
  const [path, setPath] = useState(firstScene);
  const [files, setFiles] = useState<Record<string, string>>(() => ({ ...example.files }));
  const [warnings, setWarnings] = useState<string[]>([]);

  // the page is keyed by example (App.tsx), so this starts from the shipped files: also reset them in the runtime
  useEffect(() => rt.reset(exampleId), [rt, exampleId]);

  // debounced hot reload of the file being edited
  const text = files[path] ?? "";
  useEffect(() => {
    if (READ_ONLY.has(path)) return;
    const t = setTimeout(() => {
      rt.edit(exampleId, path, text);
      setTimeout(() => setWarnings(rt.warnings(exampleId)), 150);
    }, DEBOUNCE_MS);
    return () => clearTimeout(t);
  }, [rt, exampleId, path, text]);

  const dirty = useMemo(() => paths.some((p) => files[p] !== example.files[p]), [paths, files, example]);

  const pickExample = (id: string) => {
    if (dirty && !window.confirm("Switch example? Your edits to this one are discarded (download the project first to keep them).")) return;
    location.hash = `#/play/${id}`;
  };
  const reset = () => {
    rt.reset(exampleId);
    setFiles({ ...example.files });
  };
  const download = () => downloadBlob(`${example.id}.zip`, projectZip(example, files, fontsEmbedded));

  return (
    <div className="flex h-full min-h-0 flex-col">
      <div className="flex shrink-0 flex-wrap items-center gap-3 border-b border-border-default px-4 py-2 text-[13px]">
        <label className="flex items-center gap-2">
          <span className="text-text-secondary">Example</span>
          <select data-testid="example-select" className="h-8 rounded-lg border border-border-default bg-surface-card px-2" value={exampleId} onChange={(e) => pickExample(e.target.value)}>
            {examples.filter((e) => e.previewable).map((e) => <option key={e.id} value={e.id}>{e.title}</option>)}
          </select>
        </label>
        <label className="flex items-center gap-2">
          <span className="text-text-secondary">File</span>
          <select data-testid="file-select" className="h-8 rounded-lg border border-border-default bg-surface-card px-2 font-mono text-xs" value={path} onChange={(e) => setPath(e.target.value)}>
            {paths.map((p) => <option key={p} value={p}>{label(p)}{READ_ONLY.has(p) ? " (read only)" : ""}</option>)}
          </select>
        </label>
        <span className="text-xs text-text-secondary">{example.width}×{example.height} · {example.fps} fps · {(example.frames / example.fps).toFixed(1)} s</span>
        <div className="ml-auto flex items-center gap-2">
          <Button variant="outline" size="lg" data-testid="reset" disabled={!dirty} onClick={reset}>Reset</Button>
          <Button variant="primary" size="lg" data-testid="download" onClick={download}>Download project (.zip)</Button>
        </div>
      </div>
      <div className="flex min-h-0 flex-1 flex-col md:flex-row">
        <section className="flex min-h-[220px] min-w-0 flex-1 flex-col border-b border-border-default md:border-b-0 md:border-r" aria-label="Editor">
          <Editor path={path} value={text} readOnly={READ_ONLY.has(path)} onChange={(v) => setFiles((f) => ({ ...f, [path]: v }))} />
          <Notes warnings={warnings} />
        </section>
        <section className="flex min-h-[260px] min-w-0 flex-1 flex-col" aria-label="Preview">
          <TooltipProvider delay={400}>
            <MosioPlayerProvider options={{ provider: "live-html", overlay: false, padding: 16, loop: true, audio: false }}>
              <Preview rt={rt} exampleId={exampleId} />
            </MosioPlayerProvider>
          </TooltipProvider>
        </section>
      </div>
    </div>
  );
}

function Editor({ path, value, readOnly, onChange }: { path: string; value: string; readOnly: boolean; onChange: (v: string) => void }) {
  const ref = useRef<HTMLTextAreaElement>(null);
  // Tab inserts two spaces (the page stays reachable by keyboard with Escape, then Tab)
  const onKeyDown = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    if (e.key !== "Tab" || e.shiftKey || readOnly) return;
    e.preventDefault();
    const t = e.currentTarget;
    const { selectionStart: a, selectionEnd: b } = t;
    onChange(t.value.slice(0, a) + "  " + t.value.slice(b));
    requestAnimationFrame(() => ref.current?.setSelectionRange(a + 2, a + 2));
  };
  return (
    <textarea
      ref={ref}
      data-testid="editor"
      aria-label={`Source of ${path}`}
      className="min-h-0 w-full flex-1 resize-none bg-surface-card p-4 font-mono text-xs leading-relaxed text-text-primary outline-none [tab-size:2]"
      spellCheck={false}
      autoCapitalize="off"
      autoCorrect="off"
      wrap="off"
      readOnly={readOnly}
      value={value}
      onChange={(e) => onChange(e.target.value)}
      onKeyDown={onKeyDown}
    />
  );
}

function Notes({ warnings }: { warnings: string[] }) {
  const fontNote = !fontsEmbedded;
  if (!warnings.length && !fontNote) return null;
  return (
    <ul data-testid="notes" className="max-h-24 shrink-0 space-y-1 overflow-y-auto border-t border-border-default bg-surface-raised px-4 py-2 text-xs text-text-secondary">
      {fontNote && <li>Inter is not bundled: the preview uses your browser&apos;s sans-serif, so text widths differ slightly from <code>mosio render</code>.</li>}
      {warnings.filter((w) => !fontNote || !/^font /.test(w)).map((w) => <li key={w} className="text-status-error">{w}</li>)}
    </ul>
  );
}

function Preview({ rt, exampleId }: { rt: PlaygroundRuntime; exampleId: string }) {
  const p = useMosioPlayer();
  useEffect(() => {
    void p.load({ runtime: rt.runtime, projectId: projectId(exampleId) });
  }, [p, rt, exampleId]);
  useEffect(() => {
    (window as unknown as { __playground: unknown }).__playground = { player: p, rt };
  }, [p, rt]);
  useKeyboard(true, { markup: false });
  return (
    <>
      <PlayerStage showExpand={false} />
      <Scrubber />
      <div className="flex h-[60px] shrink-0 items-center gap-4 border-t border-border-default bg-surface-raised px-4">
        <TimecodeReadout />
        <div className="flex-1" />
        <TransportControls />
        <div className="flex-1" />
        <span className="w-[120px]" />
      </div>
    </>
  );
}

/** timeline scrubber: dragging seeks, playback moves it */
export function Scrubber({ className }: { className?: string }) {
  const p = useMosioPlayer();
  const frame = useCurrentFrame();
  const { totalFrames, status } = usePlaybackState();
  const seek = useCallback((v: string) => p.seek(Number(v)), [p]);
  return (
    <input
      type="range"
      data-testid="scrubber"
      aria-label="Timeline"
      min={0}
      max={Math.max(0, totalFrames - 1)}
      step={1}
      value={Math.min(frame, Math.max(0, totalFrames - 1))}
      disabled={status !== "ready"}
      onChange={(e) => seek(e.target.value)}
      className={cn("h-5 w-full shrink-0 cursor-pointer accent-accent-blue disabled:cursor-default", className)}
      style={{ accentColor: "var(--accent-blue)" }}
    />
  );
}
