/**
 * Studio host API (`/__studio/api/*`): project lifecycle that a browser cannot do itself (open a directory, copy a
 * template, remember recents) and the per-project bridge it starts. Shared by the Rust host (crates/mosio/src/studio_host/api.rs) and the
 * browser client (host-client.ts). Requests carry `x-mosio-studio-token`; the host also checks Host and Origin.
 */
export interface TemplateInfo {
  id: string;
  name: string;
  description: string;
  width: number;
  height: number;
  fps: number;
  scenes: number;
  frames: number;
}

export interface RecentProject {
  projectId: string;
  name: string;
  openedAt: string;
}

/** a project the host serves through its own local bridge (SDK `local` runtime → Core CLI) */
export interface OpenedProject {
  projectId: string;
  name: string;
  /** `name` is the project's title on the host (Mosio Cloud: the name the Video list shows): it stays when the
   *  project's own `mosio.json` name differs (a CLI project shared from folder `p1` is titled with `--title`) */
  titled?: boolean;
  /** the recipe the project started from, as the host names it (Mosio Cloud), else absent */
  recipe?: string | null;
  ws: string;
  token: string;
  bridgeUrl: string;
}

/** a project folder in the Studio workspace, listed on the home screen */
export interface WorkspaceProject {
  projectId: string;
  /** the project's own name (mosio.json), else its folder name */
  name: string;
  folder: string;
  width: number | null;
  height: number | null;
  /** last change to the project (its manifest or its newest version), ISO time */
  updatedAt: string;
}

export interface HostInfo {
  templates: TemplateInfo[];
  recents: RecentProject[];
  /** every project in the workspace, newest first (older hosts: absent) */
  projects?: WorkspaceProject[];
  /** error reporting for the Studio page (Sentry), when this deployment turns it on; absent or null = off */
  telemetry?: { dsn: string; environment: string; release?: string | null } | null;
  open: { projectId: string; name: string }[];
  /** what this host's UI may offer; absent = a local folder host (everything) */
  ui?: { openFolder: boolean; /** "back to videos" target; null = none */ homeUrl: string | null; /** the project this page is for: opened without a picker */ startProject: string | null };
  workspaceDir: string;
  coreCommit: string | null;
}

export interface HostErrorBody {
  ok: false;
  code: string;
  message: string;
}

export const HOST_TOKEN_HEADER = "x-mosio-studio-token";
export const HOST_TOKEN_META = "mosio-studio-token";
/** template/project names: also the directory name under the workspace */
export const PROJECT_NAME_RE = /^[A-Za-z0-9][A-Za-z0-9 _.-]{0,63}$/;

// ---------- new video, add scene, settings (host API additions) ----------

export type Ratio = "16:9" | "9:16" | "1:1";
export const RATIOS: readonly Ratio[] = ["16:9", "9:16", "1:1"];
export const BLANK_SIZES: Record<Ratio, { width: number; height: number }> = { "16:9": { width: 1920, height: 1080 }, "9:16": { width: 1080, height: 1920 }, "1:1": { width: 1080, height: 1080 } };
export const BLANK_FPS: readonly number[] = [24, 25, 30, 60];
export const BLANK_DURATION = { min: 2, default: 10, max: 120 } as const;

export type CreateVideoRequest = { kind: "blank"; name: string; ratio: Ratio; fps: number; duration_s: number };

export interface PrimitiveInfo {
  id: string;
  title: string;
  kind: string;
  summary: string;
  frames: number;
}

export interface AddSceneResult {
  sceneId: string;
  primitive: string;
  frames: number;
}

export type Theme = "dark" | "light";
export interface StudioSettings {
  theme: Theme;
  /** output preset name passed to render.start (the project's `output` key; "default" always exists) */
  renderPreset: string;
  /** Agent host URL (empty = none); read by the Agent panel */
  agentHostUrl: string;
  /** Core binary override (absolute path); null = the host's own (`MOSIO_BIN` / target/release/mosio) */
  coreBin: string | null;
}
export const DEFAULT_SETTINGS: StudioSettings = { theme: "dark", renderPreset: "default", agentHostUrl: "", coreBin: null };
export const PRESET_RE = /^[A-Za-z0-9][A-Za-z0-9_-]{0,31}$/;

export interface CoreStatus {
  /** the binary the host uses for the next project it opens */
  path: string;
  source: "settings" | "host";
  status: "ok" | "missing" | "not-executable" | "error";
  version: string | null;
  message: string | null;
}

export interface SettingsView {
  settings: StudioSettings;
  core: CoreStatus;
  /** the host was started with --allow-core-override: a Core binary override may be saved */
  coreOverrideAllowed: boolean;
  /** the web Studio: no Core, host settings file or agent host; only the theme applies (kept in this browser) */
  browserOnly?: boolean;
}

/** result of the static (nothing is executed) check of a Core override the user is about to confirm */
export interface CoreCheckView {
  safe: boolean;
  realpath: string | null;
  problem: string | null;
}

/** validate an agent host URL: empty, or an absolute http(s)/ws(s) URL without credentials */
export function validAgentHostUrl(v: string): string | null {
  if (v === "") return null;
  try {
    const u = new URL(v);
    if (!/^(https?|wss?):$/.test(u.protocol)) return "use an http(s) or ws(s) URL";
    if (u.username || u.password) return "no credentials in the URL";
    return null;
  } catch {
    return "not a valid URL";
  }
}
