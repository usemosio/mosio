/**
 * The Studio host seam: everything the Studio needs from "where the project lives".
 * `LocalHost` (a folder on this machine, served by `server/`) is the only implementation today.
 * Which one a page uses is decided at runtime by `createHost()`, never at build time.
 */
import type { RuntimeAdapter } from "@mosio/runtime";
import type { PreviewLabels } from "./cloud-lifecycle.ts";
import type { HostApi } from "../state/controller.ts";
import type { OpenedProject } from "../state/host-api.ts";
import type { FocusPost } from "../state/host-client.ts";

export type HostKind = "local" | "cloud";

/** what the UI may offer for this host */
export interface HostCaps {
  openFolder: boolean;
  /** the host's runtime answers `inspection.run` / `times.list` itself (a Core process); false = the page measures in the browser */
  serverInspection: boolean;
  /** the host's runtime renders `preview.frame` stills itself; false = the page captures thumbnails from a live preview */
  serverStills: boolean;
}

export interface StudioHost {
  readonly kind: HostKind;
  readonly caps: HostCaps;
  /** project lifecycle: info, open, create, settings, takes, merge */
  readonly lifecycle: HostApi;
  /** runtime for a project this host opened */
  connect(p: OpenedProject): RuntimeAdapter;
  /** things the page should tell the person (session ended, edited elsewhere, connection lost); cloud only */
  onSignal?(fn: (s: HostSignal) => void): () => void;
  /** cloud: the current preview label per project, renewed before it expires and on new versions */
  readonly previews?: PreviewLabels;
  /** cloud: count a preview error the page met (PostHog `preview_error`, origin studio); fire and forget */
  reportPreviewError?(projectId: string, e: { code: string; scene: string | null; message: string; view: string }): void;
  /** tell external agent CLIs what is selected (`mosio.focus/1`) */
  focus?(u: FocusPost): Promise<unknown>;
}

export type HostSignal =
  | { kind: "session_expired"; loginUrl: string }
  /** a write lost to another edit (MCP, another tab): the page reloads the project */
  | { kind: "conflict" }
  | { kind: "reconnecting" }
  | { kind: "reconnected" }
  /** the connection is gone and the retries are used up */
  | { kind: "offline" };

/**
 * Runtime host config, read from the page: `<meta name="mosio-studio-host" content='{"kind":"local"}'>`.
 * The page that serves the Studio chooses the host; absent or unreadable means local.
 */
export interface HostConfig {
  kind: HostKind;
  /** base URL of the host API (cloud) */
  api?: string;
  /** cloud: the project this page is for (`app.mosio.me/videos/<id>`); opened directly, no picker */
  project?: string;
  /** cloud: where "back to videos" goes (default `/videos`) */
  home?: string;
  /** cloud: where to sign in again (default: this page, which the app sends to sign-in and back) */
  login?: string;
}
