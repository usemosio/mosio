import { hostTokenFromPage } from "../state/host-client.ts";
import { createCloudHost } from "./cloud.ts";
import { createLocalHost } from "./local.ts";
import type { HostConfig, StudioHost } from "./types.ts";

export const HOST_CONFIG_META = "mosio-studio-host";

/** the page's host config; anything missing or malformed falls back to local */
export function hostConfigFromPage(doc: Document = document): HostConfig {
  const raw = doc.querySelector(`meta[name="${HOST_CONFIG_META}"]`)?.getAttribute("content");
  if (raw && !raw.startsWith("%")) {
    try {
      const v = JSON.parse(raw) as Partial<HostConfig>;
      if (v && (v.kind === "local" || v.kind === "cloud")) {
        const str = (k: "api" | "project" | "home" | "login") => (typeof v[k] === "string" && v[k] ? { [k]: v[k] } : {});
        return { kind: v.kind, ...str("api"), ...str("project"), ...str("home"), ...str("login") };
      }
    } catch {
      /* malformed: local */
    }
  }
  return { kind: "local" };
}

/** the single place that picks the host; null = the page was served without one (mock runtime only) */
export function createHost(doc: Document = document): StudioHost | null {
  const cfg = hostConfigFromPage(doc);
  if (cfg.kind === "cloud") return createCloudHost(cfg);
  const token = hostTokenFromPage(doc);
  return token ? createLocalHost(token) : null;
}

/** what the Studio calls the runtime it talks to */
export function runtimeName(kind: string | null): string {
  if (kind === "mock") return "Simulated";
  return hostConfigFromPage().kind === "cloud" ? "Mosio Cloud" : "Local Core";
}
