/**
 * Checks and thumbnails measured in the browser, for hosts without a Core process (docs/STUDIO-CLOUD-HOST.md, 4):
 * `inspection.run` and `times.list` through the preview agent's `inspect` / `declared` ops, `preview.frame` thumbnails through
 * `capture`. Chosen by the host's capabilities (`serverInspection`, `serverStills`), never by the host kind.
 * `withBrowserChecks` returns the runtime unchanged when the host provides both itself (LocalHost).
 */
import { MosioError, type CapabilitiesData, type FeatureName, type MethodName, type MethodParams, type MethodResult } from "@mosio/protocol";
import { captureFrame, inspectScene, inspectionReport, sceneTimes, type BrowserScene, type PreviewOps, type RuntimeAdapter, type SceneInspection, type CallOptions } from "@mosio/runtime";
import type { HostCaps } from "./types.ts";

/** a ready-to-ask live preview document of one scene; the host serves it (cloud: from its isolated preview origin) */
export interface PreviewSession extends PreviewOps {
  close(): void;
}

export interface BrowserCheckDriver {
  /** open the scene's live document (working tree, or a revision) at the project's size and attach its preview agent */
  open(projectId: string, scene: BrowserScene, revisionId: string | null): Promise<PreviewSession>;
}

/** which methods the page answers itself for these host caps */
export function browserChecksFor(caps: HostCaps): { inspection: boolean; stills: boolean } {
  return { inspection: !caps.serverInspection, stills: !caps.serverStills };
}

const BROWSER_NOTE = "measured in your browser (no deep check: motion, camera, pixel and font-fallback checks need a Cloud render)";

async function withScene<T>(driver: BrowserCheckDriver, projectId: string, scene: BrowserScene, revisionId: string | null, fn: (ops: PreviewSession) => Promise<T>): Promise<T> {
  const ops = await driver.open(projectId, scene, revisionId);
  try {
    await ops.call("ready", {}, 60_000);
    return await fn(ops);
  } finally {
    ops.close();
  }
}

export function withBrowserChecks(inner: RuntimeAdapter, caps: HostCaps, driver: BrowserCheckDriver): RuntimeAdapter {
  const want = browserChecksFor(caps);
  if (!want.inspection && !want.stills) return inner;
  const features: Partial<Record<FeatureName, string>> = {
    ...(want.inspection ? { "inspection.run": BROWSER_NOTE, "times.read": "declared time points read in your browser" } : {}),
    ...(want.stills ? { "preview.frame": "thumbnail drawn in your browser (not an exact render)" } : {}),
  };
  const scenesOf = async (projectId: string, only?: string) => {
    const snap = await inner.call("project.snapshot", { project_id: projectId });
    const scenes = snap.scenes.filter((s) => !only || s.id === only).map((s) => ({ id: s.id, frames: s.frames }));
    if (only && !scenes.length) throw new MosioError("E_UNKNOWN_SCENE", `no scene '${only}'`);
    return { snap, scenes };
  };

  async function inspect(p: MethodParams<"inspection.run">): Promise<MethodResult<"inspection.run">> {
    const { scenes } = await scenesOf(p.project_id, p.scene_id);
    const results: SceneInspection[] = [];
    for (const scene of scenes) {
      try {
        results.push(
          await withScene(driver, p.project_id, scene, null, async (ops) => {
            const cam = await ops.call("camera", { until: 0, step: 0 }).catch(() => null);
            return inspectScene(ops, scene, { hasCamera: cam != null });
          }),
        );
      } catch (e) {
        const code = e instanceof MosioError && /^E_/.test(e.code) ? e.code : "E_SCENE_SCRIPT_ERROR";
        results.push({ findings: [{ code, severity: "error", scene: scene.id, detail: `${scene.id}: ${(e as Error).message.replace(/^E_[A-Z_]+: /, "")}` }], stills: [], notes: [] });
      }
    }
    return inspectionReport(results);
  }

  async function times(p: MethodParams<"times.list">): Promise<MethodResult<"times.list">> {
    const { snap, scenes } = await scenesOf(p.project_id, p.scene_id);
    const fps = snap.composition.rate.num / snap.composition.rate.den;
    const out = [];
    for (const scene of scenes) out.push(sceneTimes(scene, fps, await withScene(driver, p.project_id, scene, null, (ops) => ops.call("declared"))));
    return { scenes: out, tree: snap.tree ?? "", complete: true };
  }

  async function frame(p: MethodParams<"preview.frame">): Promise<MethodResult<"preview.frame">> {
    const t0 = Date.now();
    const { scenes } = await scenesOf(p.project_id, p.scene_id);
    const cap = await withScene(driver, p.project_id, scenes[0]!, p.revision_id ?? null, (ops) => captureFrame(ops, p.frame));
    if (!cap.ok) {
      // the caller shows a placeholder; the exact still (Cloud) comes later
      throw new MosioError("E_UNSUPPORTED", `this scene cannot be drawn as a thumbnail in the browser (${cap.reason})`, { fix: "open the scene in the Player, or request an exact still from Cloud" });
    }
    return { scene_id: p.scene_id, frame: p.frame, revision_id: p.revision_id ?? null, image_url: cap.png, width: cap.width, height: cap.height, boxes: [], exact: false, renderer_fingerprint: null, elapsed_ms: Date.now() - t0 };
  }

  return {
    get kind() {
      return inner.kind;
    },
    get state() {
      return inner.state;
    },
    get capabilities(): CapabilitiesData | null {
      const c = inner.capabilities;
      if (!c) return c;
      const patched = { ...c.features };
      for (const [name, note] of Object.entries(features)) patched[name] = { supported: true, level: "limited", note, provisional: false };
      return { ...c, features: patched };
    },
    connect: () => inner.connect(),
    call<M extends MethodName>(method: M, params: MethodParams<M>, opts?: CallOptions): Promise<MethodResult<M>> {
      if (want.inspection && method === "inspection.run") return inspect(params as never) as never;
      if (want.inspection && method === "times.list") return times(params as never) as never;
      if (want.stills && method === "preview.frame") return frame(params as never) as never;
      return inner.call(method, params, opts);
    },
    supports: (f) => f in features || inner.supports(f),
    subscribe: (fn) => inner.subscribe(fn),
    onState: (fn) => inner.onState(fn),
    close: () => inner.close(),
  };
}
