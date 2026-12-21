import {
  deriveTimeline,
  MosioError,
  normalizeManifest,
  snapshotFromManifest,
  type CoreManifest,
  type CoreManifestFile,
} from "@mosio/protocol";
import {
  CloudRuntime,
  sceneSeed,
  type CloudRuntimeOptions,
  type RuntimeAdapter,
} from "@mosio/runtime";
import type { AgentPresenceView, HostApi } from "../state/controller.ts";
import {
  DEFAULT_SETTINGS,
  type HostInfo,
  type Theme,
  type OpenedProject,
  type SettingsView,
} from "../state/host-api.ts";
import { HostError } from "../state/host-client.ts";
import { PreviewLabels, Signals, watchRuntime } from "./cloud-lifecycle.ts";
import {
  withBrowserChecks,
  type BrowserCheckDriver,
} from "./browser-checks.ts";
import { iframeCheckDriver } from "./browser-check-driver.ts";
import type { HostConfig, StudioHost } from "./types.ts";

/** what a cloud host needs from its page: tests inject fetch / WebSocket / a base URL */
export interface CloudHostDeps {
  fetch?: typeof fetch;
  WebSocketImpl?: CloudRuntimeOptions["WebSocketImpl"];
  EventSourceImpl?: CloudRuntimeOptions["EventSourceImpl"];
  /** how the host's event stream is read (default `sse`, what the Cloud API serves) */
  eventsTransport?: CloudRuntimeOptions["eventsTransport"];
  /** absolute base the relative `api` is resolved against (default: the page's origin) */
  origin?: string;
  /** opens a scene's live document for the in-page checks (default: a hidden iframe on the project's preview origin) */
  checkDriver?: BrowserCheckDriver;
  runtime?: Pick<
    CloudRuntimeOptions,
    "reconnect" | "retry" | "defaultTimeoutMs" | "browser" | "headers"
  >;
}

interface OpenReply {
  projectId: string;
  name: string;
  /** the recipe the project started from (`{id, name}`), or null; older servers leave it out */
  recipe?: { id: string; name: string } | null;
  rpcUrl: string;
  /** websocket URL of the event stream, or null while the host sends none */
  events: string | null;
  /** `https://s<token>-{n}.<preview domain>` for the project's current version; null while no preview origin is on */
  previewBase?: string | null;
  previewTtlSecs?: number | null;
}

/** `GET projects/{id}/source`: what the page derives `project.snapshot` from (the Cloud API has no manifest read of its own) */
export interface SourceReply {
  manifest: CoreManifestFile & { videos?: unknown };
  head: string | null;
  tree: string;
  seq: number;
  /** with `?revision=`: where that revision's read-only view is served (`https://s<token>-{n}.<domain>`) */
  previewBase?: string | null;
  /** `mosio videos resolve` (list, video, manifest) when the manifest has a `videos` block, else null */
  videos: {
    videos: unknown[];
    active?: string | null;
    video: { id: string };
    manifest: CoreManifestFile;
  } | null;
}

/** the manifest the runtime derives from: a `videos` block makes the top level the primary video, pool scenes are left out */
function baseManifest(raw: SourceReply["manifest"]): CoreManifest {
  return normalizeManifest(
    raw.videos
      ? {
          ...raw,
          scenes: raw.scenes.filter(
            (s) => (s as { primary?: boolean }).primary !== false,
          ),
        }
      : raw,
  );
}

const NOT_YET = (what: string) =>
  new HostError(
    "E_UNSUPPORTED",
    `${what} is not available in the cloud Studio yet`,
  );

/** the dashboard's theme (next-themes, same origin): the cloud Studio shares it, so both follow one choice per browser */
const DASHBOARD_THEME_KEY = "theme";
export function cloudTheme(): Theme {
  try {
    const v = localStorage.getItem(DASHBOARD_THEME_KEY);
    if (v === "light" || v === "dark") return v;
    if (v === "system")
      return matchMedia("(prefers-color-scheme: light)").matches
        ? "light"
        : "dark";
  } catch {
    /* no storage: the default */
  }
  return DEFAULT_SETTINGS.theme;
}
function saveCloudTheme(t: Theme | undefined) {
  if (t !== "light" && t !== "dark") return;
  try {
    localStorage.setItem(DASHBOARD_THEME_KEY, t);
  } catch {
    /* a convenience only */
  }
}

const cloudSettings = (): SettingsView => ({
  settings: { ...DEFAULT_SETTINGS, theme: cloudTheme() },
  core: {
    path: "",
    source: "host",
    status: "ok",
    version: null,
    message: null,
  },
  coreOverrideAllowed: false,
  browserOnly: true,
});

/** same-origin paths only: a config value never sends the person to another site */
const localPath = (v: string | undefined, fallback: string) =>
  v && /^\/(?!\/)/.test(v) ? v : fallback;

/** `http(s)` → `ws(s)`, relative → absolute; `since` is the resume point, the only thing in the query */
export function eventsSocketUrl(
  events: string,
  since: number,
  origin: string,
): string {
  const u = new URL(events, origin);
  u.protocol =
    u.protocol === "https:"
      ? "wss:"
      : u.protocol === "http:"
        ? "ws:"
        : u.protocol;
  u.searchParams.set("since", String(since));
  return u.toString();
}

/** the event stream's URL as the server sent it (http or relative), with the resume point */
export function eventsStreamUrl(
  events: string,
  since: number,
  origin: string,
): string {
  const u = new URL(events, origin);
  u.searchParams.set("since", String(since));
  return u.toString();
}

/**
 * The web Studio's host: projects live in the Cloud API (docs/STUDIO-CLOUD-HOST.md). Same origin as the page, so the
 * dashboard session cookie authenticates every call; no token in the page or in any URL.
 * The page is one video (`cfg.project`): it opens that project at once, "back" goes to the dashboard, and there is no
 * folder to open. Creating videos and adding scenes stay in the dashboard / the person's own Claude (NOT_YET below).
 */
export function createCloudHost(
  cfg: HostConfig,
  deps: CloudHostDeps = {},
): StudioHost {
  const origin =
    deps.origin ??
    (typeof location === "undefined" ? "http://localhost" : location.origin);
  const doFetch =
    deps.fetch ?? ((...a: Parameters<typeof fetch>) => globalThis.fetch(...a));
  const api = new URL(
    (cfg.api ?? "/api/studio/host").replace(/\/$/, ""),
    origin,
  )
    .toString()
    .replace(/\/$/, "");
  const opened = new Map<string, OpenReply>();
  const signals = new Signals();
  const homeUrl = localPath(cfg.home, "/videos");
  const loginUrl = () =>
    localPath(
      cfg.login,
      typeof location === "undefined"
        ? "/"
        : location.pathname + location.search,
    );
  const labels = new PreviewLabels(async (id) => {
    const r = await req<OpenReply>(
      `projects/${encodeURIComponent(id)}/open`,
      {},
    );
    opened.set(r.projectId, r);
    return {
      previewBase: r.previewBase ?? null,
      previewTtlSecs: r.previewTtlSecs ?? null,
    };
  });

  /**
   * The versions this page has shown, by revision: the host serves no older revision of its own, but the preview name of
   * a version it served stays valid for hours, so Compare can show "before" next to "now" for a version seen here (the
   * one the person was looking at when an agent changed it). Newest last, a few per project.
   */
  const seen = new Map<
    string,
    { key: string; src: SourceReply; base: string | null }[]
  >();
  const SEEN_MAX = 8;
  const remember = (
    projectId: string,
    videoId: string | undefined,
    src: SourceReply,
    base: string | null,
  ) => {
    if (!src.head || !base) return;
    const key = `${videoId ?? ""}@${src.head}`;
    const list = (seen.get(projectId) ?? []).filter((x) => x.key !== key);
    list.push({ key, src, base });
    seen.set(projectId, list.slice(-SEEN_MAX));
  };
  const derive = (src: SourceReply) => {
    const full = baseManifest(src.manifest);
    const vm: CoreManifest = src.videos
      ? { ...normalizeManifest(src.videos.manifest), videos: full.videos }
      : full;
    return vm;
  };
  /** one video's manifest from the host's `source`, the way the local engine reads it, plus the preview base */
  const videoOf = async (projectId: string, videoId?: string) => {
    const q = videoId ? `?video_id=${encodeURIComponent(videoId)}` : "";
    const src = await req<SourceReply>(
      `projects/${encodeURIComponent(projectId)}/source${q}`,
    );
    const vm = derive(src);
    const base = await labels.base(projectId).catch(() => null);
    remember(projectId, videoId, src, base);
    return { src, vm, base };
  };
  /** an older revision's video from the server's read-only view of it (Compare), with that view's preview name */
  const revisionOf = async (
    projectId: string,
    revisionId: string,
    videoId: string | undefined,
  ) => {
    const q = new URLSearchParams({ revision: revisionId });
    if (videoId) q.set("video_id", videoId);
    const src = await req<SourceReply>(
      `projects/${encodeURIComponent(projectId)}/source?${q}`,
    );
    // a host without the revision view answers with HEAD: never show that as the older version
    if (src.head !== revisionId || !src.previewBase)
      throw new HostError("E_REVISION_UNAVAILABLE", `the host did not serve revision ${revisionId}`);
    return { src, vm: derive(src), base: src.previewBase };
  };
  /** older revisions read from the server, by `video@revision` (a revision never changes; its name lasts hours) */
  const fetched = new Map<string, Promise<Awaited<ReturnType<typeof revisionOf>>>>();
  /** a revision's video: the current one when it is HEAD, else one this page has shown, else the server's view of it */
  const videoAt = async (
    projectId: string,
    revisionId: string | null | undefined,
    videoId: string | undefined,
    what: string,
  ) => {
    if (!revisionId) return videoOf(projectId, videoId);
    const old = seen
      .get(projectId)
      ?.find((x) => x.key === `${videoId ?? ""}@${revisionId}`);
    if (old && old.src.head === revisionId) {
      const cur = await videoOf(projectId, videoId);
      if (cur.src.head === revisionId) return cur;
      return { src: old.src, vm: derive(old.src), base: old.base };
    }
    const cur = await videoOf(projectId, videoId);
    if (cur.src.head === revisionId) return cur;
    const key = `${projectId}/${videoId ?? ""}@${revisionId}`;
    let got = fetched.get(key);
    if (!got) {
      got = revisionOf(projectId, revisionId, videoId);
      fetched.set(key, got);
      // a failure is not kept: the next try asks again; a view's name works for hours, so ask for a fresh one after 4 h
      got.catch(() => fetched.delete(key));
      setTimeout(() => fetched.get(key) === got && fetched.delete(key), 4 * 3600_000);
    }
    try {
      return await got;
    } catch (e) {
      const err = MosioError.from(e);
      throw new MosioError(
        "E_REVISION_UNAVAILABLE",
        `${what}: revision ${revisionId} could not be loaded (${err.message})`,
      );
    }
  };
  /** the snapshot of one video, built the way the local engine builds it */
  const snapshotOf = async (
    projectId: string,
    videoId?: string,
    revisionId?: string | null,
  ) => {
    const { src, vm, base } = await videoAt(
      projectId,
      revisionId,
      videoId,
      "project.snapshot",
    );
    // `{n}` is the number of the preview document that loads the file: the assets are documents of their own
    const assets = base?.replace("{n}", "0") ?? null;
    const snap = snapshotFromManifest(vm, {
      projectId,
      revisionId: src.head,
      dirty: null,
      seq: src.seq,
      assetUrl: assets ? (path) => `${assets}/${path}` : undefined,
    });
    return {
      ...snap,
      tree: src.tree,
      ...(src.videos
        ? {
            videos: src.videos.videos as never,
            active_video: src.videos.active ?? null,
            video_id: src.videos.video.id,
          }
        : {}),
    };
  };
  /** every scene document gets a site of its own (`{n}` 1..9999; 0 is the assets') */
  let docNo = 0;
  const nextDoc = () => (docNo = (docNo % 9999) + 1);
  /** what the Cloud API cannot answer itself (docs/STUDIO-CLOUD-HOST.md: derived in the browser from the manifest) */
  const browser: NonNullable<CloudRuntimeOptions["browser"]> = {
    features: {
      "project.snapshot": { note: "derived in your browser from the manifest" },
      "timeline.get": { note: "derived in your browser from the manifest" },
      "assets.list": { note: "derived in your browser from the manifest" },
      "preview.live": {
        note: "scene documents on the project's preview origin (s<token>-<n>), runtime and agent injected by the Cloud",
      },
    },
    handlers: {
      "project.snapshot": ({ project_id, video_id, revision_id }) =>
        snapshotOf(project_id, video_id, revision_id),
      "timeline.get": async ({ project_id, video_id }) =>
        deriveTimeline(await snapshotOf(project_id, video_id)),
      "assets.list": async ({ project_id }) =>
        (await snapshotOf(project_id)).assets,
      "preview.live": async ({
        project_id,
        scene_id,
        revision_id,
        video_id,
      }) => {
        const { vm, base, src } = await videoAt(
          project_id,
          revision_id,
          video_id,
          "preview.live",
        );
        if (!base)
          throw new MosioError(
            "E_PREVIEW_UNAVAILABLE",
            "this host has no preview origin",
          );
        const s = vm.scenes.find((x) => x.id === scene_id);
        if (!s) throw new MosioError("E_UNKNOWN_SCENE", scene_id);
        const origin = base.replace("{n}", String(nextDoc()));
        const nonce = crypto.randomUUID().replace(/-/g, "");
        // the origin serves one tree for every video; `mosio_video` gives the page this video's size and rate
        const vq = src.videos
          ? `&mosio_video=${encodeURIComponent(src.videos.video.id)}`
          : "";
        const url = `${origin}/${s.src}?mosio_nonce=${nonce}&mosio_scene=${encodeURIComponent(s.id)}${vq}`;
        return {
          scene_id,
          url,
          origin,
          config: {
            fps: vm.fps,
            seed: sceneSeed(vm.seed ?? 0, s.id),
            timeout_ms: 15000,
          },
          revision_id: revision_id ?? null,
        };
      },
    },
  };

  const req = async <T>(path: string, body?: unknown): Promise<T> => {
    const r = await doFetch(`${api}/${path}`, {
      method: body === undefined ? "GET" : "POST",
      headers: body === undefined ? {} : { "content-type": "application/json" },
      body: body === undefined ? undefined : JSON.stringify(body),
      credentials: "same-origin",
    });
    const json = (await r.json().catch(() => null)) as
      (T & { code?: string; message?: string }) | null;
    if (r.status === 401) {
      signals.emit({ kind: "session_expired", loginUrl: loginUrl() });
      throw new HostError(
        "E_UNAUTHORIZED",
        "Sesi kamu sudah berakhir. Masuk lagi untuk melanjutkan.",
      );
    }
    if (!r.ok || !json) {
      const code =
        r.status === 401
          ? "E_UNAUTHORIZED"
          : r.status === 404
            ? "E_NOT_FOUND"
            : (json?.code ?? `E_HTTP_${r.status}`);
      throw new HostError(code, json?.message ?? r.statusText);
    }
    return json;
  };

  const lifecycle: HostApi = {
    async info(): Promise<HostInfo> {
      const r = await req<{
        projects?: { id: string; name: string; updated_at: string }[];
        templates?: HostInfo["templates"];
      }>("info");
      const projects = (r.projects ?? []).map((p) => ({
        projectId: p.id,
        name: p.name,
        folder: p.id,
        width: null,
        height: null,
        updatedAt: p.updated_at,
      }));
      const start = cfg.project ?? null;
      const recents = start
        ? [
            {
              projectId: start,
              name: projects.find((p) => p.projectId === start)?.name ?? "",
              openedAt: new Date().toISOString(),
            },
          ]
        : [];
      return {
        templates: r.templates ?? [],
        recents,
        projects,
        open: projects.map((p) => ({ projectId: p.projectId, name: p.name })),
        workspaceDir: "",
        coreCommit: null,
        ui: { openFolder: false, homeUrl, startProject: start },
      };
    },
    async open(id): Promise<OpenedProject> {
      const r = await req<OpenReply>(
        `projects/${encodeURIComponent(id)}/open`,
        {},
      );
      opened.set(r.projectId, r);
      labels.set(r.projectId, {
        previewBase: r.previewBase ?? null,
        previewTtlSecs: r.previewTtlSecs ?? null,
      });
      // the runtime is addressed by `rpcUrl`/`events` (kept in `opened`); the local-only fields stay empty
      return {
        projectId: r.projectId,
        name: r.name,
        titled: r.name.trim() !== "",
        recipe: r.recipe?.name ?? null,
        ws: r.events ?? "",
        token: "",
        bridgeUrl: r.rpcUrl,
      };
    },
    create: () => Promise.reject(NOT_YET("creating a project")),
    createVideo: () => Promise.reject(NOT_YET("creating a video")),
    addScene: () => Promise.reject(NOT_YET("adding a scene")),
    /** who is working on the project over MCP (the host's view of its MCP calls: connected = a call in the last 10 min) */
    agent: (id) =>
      req<AgentPresenceView>(`agent?project=${encodeURIComponent(id)}`),
    primitives: async () => [],
    settings: async () => cloudSettings(),
    checkCore: () => Promise.reject(NOT_YET("a Core override")),
    updateSettings: async (patch) => (
      saveCloudTheme(patch.theme),
      cloudSettings()
    ),
  };

  const caps = {
    openFolder: false,
    serverInspection: false,
    serverStills: false,
  };
  return {
    kind: "cloud",
    caps,
    lifecycle,
    onSignal: signals.on,
    previews: labels,
    reportPreviewError(projectId, e) {
      void doFetch(`${api}/projects/${encodeURIComponent(projectId)}/preview-error`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify(e),
        credentials: "same-origin",
        keepalive: true,
      }).catch(() => {});
    },
    connect(p): RuntimeAdapter {
      const o = opened.get(p.projectId);
      const rpc = new URL(
        o?.rpcUrl ?? `${api}/projects/${encodeURIComponent(p.projectId)}/rpc`,
        origin,
      ).toString();
      const events = o?.events;
      const sse = (deps.eventsTransport ?? "sse") === "sse";
      const rt = new CloudRuntime({
        rpcUrl: rpc,
        eventsUrl: events
          ? (since) =>
              sse
                ? eventsStreamUrl(events, since, origin)
                : eventsSocketUrl(events, since, origin)
          : null,
        eventsTransport: sse ? "sse" : "websocket",
        EventSourceImpl: deps.EventSourceImpl,
        fetch: doFetch,
        WebSocketImpl: deps.WebSocketImpl,
        defaultTimeoutMs: 600_000,
        ...deps.runtime,
        browser: {
          features: { ...browser.features, ...deps.runtime?.browser?.features },
          handlers: { ...browser.handlers, ...deps.runtime?.browser?.handlers },
        },
      });
      const driver =
        deps.checkDriver ??
        iframeCheckDriver({
          live: async (project_id, scene_id, revision_id) =>
            await rt.call("preview.live", {
              project_id,
              scene_id,
              revision_id,
            }),
          size: async (id) => {
            const c = (await snapshotOf(id)).composition;
            return { w: c.width, h: c.height };
          },
        });
      // inspection, declared times and thumbnails are measured in the page: the Cloud API answers E_UNSUPPORTED for them
      const checked = withBrowserChecks(rt, caps, driver);
      return watchRuntime(checked, p.projectId, {
        signals,
        labels,
        loginUrl: loginUrl(),
      });
    },
  };
}
