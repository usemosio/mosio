/**
 * Playground runtime: the functional mock runtime of @mosio/runtime (real protocol server and client over an in-process
 * channel) with `preview.live` replaced to serve the project's REAL scene HTML, so the Player runs the same page runtime
 * (`crates/mosio/src/runtime.js`, injected unchanged) and the same `__mosio` timeline contract as `mosio render`.
 * No server, no network: files live in memory and edits emit `project.changed`, which hot-reloads the Player.
 */
import { MosioError, normalizeManifest, type CoreManifestFile } from "@mosio/protocol";
import { SRCDOC_CSP, injectPreviewScripts, sceneSeed } from "@mosio/runtime";
import { createMockRuntime, type MockProject, type MockRuntime } from "@mosio/runtime/mock";
import { buildSceneDoc, type Libs } from "./srcdoc.ts";

export interface Example {
  id: string;
  title: string;
  description: string;
  kind: "showcase" | "primitive";
  tags: string[];
  source: string;
  width: number;
  height: number;
  fps: number;
  frames: number;
  /** frame shown as the gallery still */
  poster: number;
  /** how to get the source with the CLI, one line each */
  cli: string[];
  files: Record<string, string>;
  previewable: boolean;
  note?: string;
}

export const projectId = (exampleId: string) => `play:${exampleId}`;

export interface PlaygroundRuntime {
  runtime: MockRuntime;
  /** current files of an example */
  files(id: string): Record<string, string>;
  /** replace one file and hot-reload every Player showing the example */
  edit(id: string, path: string, text: string): void;
  /** back to the example as shipped */
  reset(id: string): void;
  /** warnings of the last built document of a scene (unresolved references) */
  warnings(id: string): string[];
}

export function createPlaygroundRuntime(o: { runtimeJs: string; examples: Example[]; libs: Libs }): PlaygroundRuntime {
  const playable = o.examples.filter((e) => e.previewable);
  const state = new Map(playable.map((e) => [e.id, { ...e.files }]));
  const warn = new Map<string, Map<string, string[]>>();

  const projects: MockProject[] = playable.map((e) => {
    const file = JSON.parse(e.files["mosio.json"]!) as CoreManifestFile;
    // the browser preview has no audio yet: the list is dropped, the rest of the manifest is used as written
    const manifest = normalizeManifest({ ...file, audio: [] });
    return {
      id: projectId(e.id),
      manifest,
      mode: {},
      revisions: [{ id: "r1", parent: null, message: "example", created_unix: 0, status: "working", author: { kind: "user" }, params: {} }],
      head: "r1",
      working: {},
    };
  });

  const runtime = createMockRuntime({ runtimeJs: o.runtimeJs, projects, barrierTimeoutMs: 8000 });
  const { engine } = runtime;

  const idOf = (pid: string) => {
    const id = pid.startsWith("play:") ? pid.slice(5) : pid;
    if (!state.has(id)) throw new MosioError("E_NOT_FOUND", `no project ${pid}`);
    return id;
  };

  Object.assign(engine.handlers, {
    "preview.live": ({ project_id, scene_id, revision_id }: { project_id: string; scene_id: string; revision_id: string | null }) => {
      const id = idOf(project_id);
      const p = engine.project(project_id);
      const scene = p.manifest.scenes.find((s) => s.id === scene_id);
      if (!scene) throw new MosioError("E_UNKNOWN_SCENE", `no scene ${scene_id}`);
      const { html, warnings } = buildSceneDoc(state.get(id)!, scene.src, o.libs);
      (warn.get(id) ?? warn.set(id, new Map()).get(id)!).set(scene_id, warnings);
      const nonce = `n${(counter++).toString(36)}${Math.floor(performance.now()).toString(36)}`.padEnd(10, "x");
      const seed = sceneSeed(p.manifest.seed ?? 0, scene_id);
      const timeout = 8000;
      const srcdoc = injectPreviewScripts(html, { runtimeJs: o.runtimeJs, fps: p.manifest.fps, seed, width: p.manifest.width, height: p.manifest.height, timeoutMs: timeout, nonce, csp: SRCDOC_CSP });
      return { scene_id, url: `about:srcdoc#mosio-nonce=${nonce}`, origin: "null", srcdoc, config: { fps: p.manifest.fps, seed, timeout_ms: timeout }, revision_id };
    },
    // real scenes are drawn live in the browser; exact frames are what `mosio render` produces
    "preview.frame": () => {
      throw new MosioError("E_UNSUPPORTED", "exact frames come from `mosio render`; the browser playground previews live");
    },
  });
  let counter = 0;

  const baseCaps = engine.capabilities.bind(engine);
  engine.capabilities = () => {
    const c = baseCaps();
    c.runtime = { ...c.runtime, name: "Mosio browser playground (live preview)" };
    c.features["preview.frame"] = { supported: false, note: "the browser playground previews live; exact frames come from `mosio render`", provisional: false };
    c.features["preview.stills"] = { supported: false, note: "see preview.frame", provisional: false };
    return c;
  };

  const changed = (id: string, files: string[]) => engine.emit({ type: "project.changed", project_id: projectId(id), files, revision_id: "r1" });

  return {
    runtime,
    files: (id) => state.get(id) ?? {},
    edit(id, path, text) {
      const f = state.get(id);
      if (!f || f[path] === text) return;
      f[path] = text;
      changed(id, [path]);
    },
    reset(id) {
      const ex = playable.find((e) => e.id === id);
      if (!ex) return;
      state.set(id, { ...ex.files });
      changed(id, Object.keys(ex.files));
    },
    warnings: (id) => [...new Set([...(warn.get(id)?.values() ?? [])].flat())],
  };
}
