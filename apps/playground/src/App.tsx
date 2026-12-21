/**
 * Mosio browser playground: a plain static app. Two routes, hash-based so a static host needs no rewrites:
 *   #/play/<example>   editor + live preview
 *   #/gallery          one card per example
 */
import { useEffect, useMemo, useState } from "react";
import { cn } from "@mosio/player-react";
import { Gallery } from "./Gallery.tsx";
import { Playground } from "./Playground.tsx";
import { examples, makeRuntime } from "./runtime.ts";

const DEFAULT_EXAMPLE = examples.find((e) => e.previewable)?.id ?? examples[0]!.id;

export type Route = { page: "play"; example: string } | { page: "gallery" };

export function parseHash(hash: string): Route {
  const parts = hash.replace(/^#\/?/, "").split("/").filter(Boolean);
  if (parts[0] === "gallery") return { page: "gallery" };
  const id = parts[0] === "play" ? parts[1] : undefined;
  return { page: "play", example: examples.some((e) => e.id === id && e.previewable) ? id! : DEFAULT_EXAMPLE };
}

export const hrefFor = (r: Route) => (r.page === "gallery" ? "#/gallery" : `#/play/${r.example}`);

function useRoute(): Route {
  const [route, setRoute] = useState(() => parseHash(location.hash));
  useEffect(() => {
    const on = () => setRoute(parseHash(location.hash));
    window.addEventListener("hashchange", on);
    return () => window.removeEventListener("hashchange", on);
  }, []);
  return route;
}

export function App() {
  const route = useRoute();
  // one runtime per page kind: the gallery always shows the examples as shipped, never what was edited in the playground
  const playRt = useMemo(() => makeRuntime(), []);
  const galleryRt = useMemo(() => makeRuntime(), []);
  const last = route.page === "play" ? route.example : DEFAULT_EXAMPLE;
  return (
    <div className="flex h-full flex-col bg-surface-ground font-sans text-text-primary">
      <header className="flex h-12 shrink-0 items-center gap-6 border-b border-border-default bg-surface-raised px-4">
        <span className="flex items-baseline gap-2 text-[15px] font-semibold">
          mosio <span className="text-xs font-normal text-text-secondary">play</span>
        </span>
        <nav className="flex h-full items-stretch gap-4 text-[13px]" aria-label="Pages">
          <NavLink href={hrefFor({ page: "play", example: last })} active={route.page === "play"} testId="nav-playground">Playground</NavLink>
          <NavLink href={hrefFor({ page: "gallery" })} active={route.page === "gallery"} testId="nav-gallery">Gallery</NavLink>
        </nav>
        <span className="ml-auto text-xs text-text-secondary">Runs in your browser. Nothing is uploaded.</span>
      </header>
      <main className="min-h-0 flex-1">
        {route.page === "play" ? <Playground key={route.example} rt={playRt} exampleId={route.example} /> : <Gallery rt={galleryRt} />}
      </main>
    </div>
  );
}

function NavLink({ href, active, testId, children }: { href: string; active: boolean; testId: string; children: string }) {
  return (
    <a href={href} data-testid={testId} aria-current={active ? "page" : undefined} className={cn("flex items-center border-b-2", active ? "border-accent-blue text-text-primary" : "border-transparent text-text-secondary hover:text-text-primary")}>
      {children}
    </a>
  );
}
