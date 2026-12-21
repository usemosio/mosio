import { useEffect, useRef, useState } from "react";
import { Player } from "@mosio/player";
import { Button } from "@mosio/player-react";
import { projectId, type Example, type PlaygroundRuntime } from "./lib/engine.ts";
import { examples } from "./runtime.ts";

// Each card's source command is `git clone` + a path (showcase) or `mosio init` + the primitive installer.

export function Gallery({ rt }: { rt: PlaygroundRuntime }) {
  return (
    <div className="h-full overflow-y-auto">
      <div className="mx-auto max-w-6xl px-4 py-6">
        <h1 className="text-lg font-semibold">Gallery</h1>
        <p className="mt-1 max-w-2xl text-[13px] text-text-secondary">
          Each card is a real Mosio project played by the same runtime as <code>mosio render</code>. Hover a card to play it, open it in the playground to edit it, or use the commands to get the source.
        </p>
        <ul className="mt-6 grid gap-5 sm:grid-cols-2 lg:grid-cols-3" data-testid="gallery">
          {examples.map((e) => (
            <li key={e.id} data-testid={`card-${e.id}`}>
              <ExampleCard example={e} rt={rt} />
            </li>
          ))}
        </ul>
      </div>
    </div>
  );
}

function ExampleCard({ example, rt }: { example: Example; rt: PlaygroundRuntime }) {
  return (
    <article className="flex h-full flex-col overflow-hidden rounded-xl border border-border-default bg-surface-card">
      {example.previewable ? <Still example={example} rt={rt} /> : <NoPreview example={example} />}
      <div className="flex flex-1 flex-col gap-3 p-4">
        <div>
          <h2 className="text-[15px] font-semibold">{example.title}</h2>
          <ul className="mt-1 flex flex-wrap gap-1.5 text-[11px] text-text-secondary">
            {example.tags.map((t) => <li key={t} className="rounded-md border border-border-default px-1.5 py-0.5">{t}</li>)}
          </ul>
        </div>
        <p className="text-[13px] leading-relaxed text-text-secondary">{example.description}</p>
        <div className="mt-auto flex flex-col gap-3">
          <Source example={example} />
          {example.previewable && (
            <a href={`#/play/${example.id}`} data-testid={`open-${example.id}`}>
              <Button variant="primary" size="lg" className="w-full" tabIndex={-1}>Open in playground</Button>
            </a>
          )}
        </div>
      </div>
    </article>
  );
}

function NoPreview({ example }: { example: Example }) {
  return (
    <div className="mosio-hatch flex aspect-video items-center justify-center p-4 text-center text-xs text-text-secondary" data-testid={`nopreview-${example.id}`}>
      <span className="rounded-md bg-surface-card px-2 py-1">{example.note}</span>
    </div>
  );
}

function Source({ example }: { example: Example }) {
  const [copied, setCopied] = useState(false);
  const text = example.cli.join("\n");
  return (
    <div>
      <div className="mb-1 flex items-center justify-between text-[11px] text-text-secondary">
        <span>Get the source</span>
        <button
          type="button"
          className="rounded px-1 hover:text-text-primary"
          onClick={() => {
            void navigator.clipboard?.writeText(text).then(() => { setCopied(true); setTimeout(() => setCopied(false), 1200); }, () => {});
          }}
        >
          {copied ? "Copied" : "Copy"}
        </button>
      </div>
      <pre className="overflow-x-auto rounded-lg border border-border-default bg-surface-raised p-2 font-mono text-[11px] leading-relaxed" data-testid={`cli-${example.id}`}>{text}</pre>
    </div>
  );
}

/**
 * A still of the example (a poster frame) from the in-browser Player; hovering or focusing plays it as a loop.
 * The Player is created when the card scrolls near the viewport and disposed when it leaves, so a long gallery
 * never keeps more than a few scene documents alive.
 */
function Still({ example, rt }: { example: Example; rt: PlaygroundRuntime }) {
  const box = useRef<HTMLDivElement>(null);
  const player = useRef<Player | null>(null);
  const [live, setLive] = useState(false);
  const [state, setState] = useState<"idle" | "loading" | "ready" | "error">("idle");

  useEffect(() => {
    const el = box.current!;
    const io = new IntersectionObserver((entries) => setLive(entries.some((e) => e.isIntersecting)), { rootMargin: "150px" });
    io.observe(el);
    return () => io.disconnect();
  }, []);

  useEffect(() => {
    if (!live) return;
    const host = document.createElement("div");
    host.className = "absolute inset-0";
    box.current!.appendChild(host);
    const p = new Player(host, { provider: "live-html", overlay: false, padding: 0, loop: true, audio: false });
    player.current = p;
    setState("loading");
    let off = false;
    void p.load({ runtime: rt.runtime, projectId: projectId(example.id) }).then(() => {
      if (off) return;
      p.seek(example.poster);
    });
    const unsub = p.store.subscribe(() => {
      const s = p.store.get();
      if (s.status === "error") setState("error");
      else if (s.status === "ready") setState("ready");
    });
    (window as unknown as { __gallery?: Record<string, Player> }).__gallery = { ...(window as unknown as { __gallery?: Record<string, Player> }).__gallery, [example.id]: p };
    return () => {
      off = true;
      unsub();
      p.dispose();
      host.remove();
      if (player.current === p) player.current = null;
      setState("idle");
    };
  }, [live, rt, example]);

  const play = () => { const p = player.current; if (p && p.store.get().status === "ready") void p.play(); };
  const stop = () => { const p = player.current; if (p) { p.pause(); p.seek(example.poster); } };

  return (
    <div
      ref={box}
      className="relative aspect-video bg-surface-ground"
      data-testid={`still-${example.id}`}
      data-state={state}
      tabIndex={0}
      aria-label={`${example.title} preview: hover or focus to play`}
      onPointerEnter={play}
      onPointerLeave={stop}
      onFocus={play}
      onBlur={stop}
    >
      {state !== "ready" && (
        <div className="absolute inset-0 flex items-center justify-center text-xs text-text-secondary">{state === "error" ? "Preview failed" : "Loading preview…"}</div>
      )}
    </div>
  );
}
