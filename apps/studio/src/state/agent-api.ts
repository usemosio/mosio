/**
 * Agent host access (`/__studio/agent/*`): the Studio host reverse-proxies the browser to a running `mosio-agent
 * serve` on loopback, so the page stays same-origin (the agent host has no CORS) and never sees the agent host's
 * own token. Shared by the server (server/agent-proxy.ts) and the browser (slots/agent-panel.tsx).
 */
export const AGENT_PREFIX = "/__studio/agent";
export const DEFAULT_AGENT_URL = "http://127.0.0.1:7421";
/** file the Studio host reads the agent host token from, unless told otherwise (`mosio-agent serve --token-file`) */
export const AGENT_TOKEN_FILE_NAME = "agent-token";

export type AgentStatus =
  | { running: true; project: string; version: string }
  | { running: false; code: "E_AGENT_NOT_RUNNING" | "E_AGENT_WRONG_PROJECT" | "E_AGENT_AUTH" | "E_AGENT_STATUS"; message: string; command: string };

/** the command that starts a host Studio can find */
export function startCommand(project: string, tokenFile: string, url: string = DEFAULT_AGENT_URL): string {
  const q = (s: string) => (/^[A-Za-z0-9_./:@=+-]+$/.test(s) ? s : `"${s.replace(/(["\\$`])/g, "\\$1")}"`);
  const port = Number(new URL(url).port || 80);
  return `mosio-agent serve ${q(project)} --port ${port} --token-file ${q(tokenFile)}`;
}
