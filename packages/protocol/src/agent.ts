/**
 * Agent presence (`mosio.agent/1`): whether an external agent CLI (Claude Code, Codex, ...) is connected to a project
 * through `mosio mcp`. Each running server keeps `<project>/.mosio/agents/<pid>.json` fresh (every ~10 s and on each
 * tool call) and removes it on a clean exit; the Studio host reads those files (`GET /__studio/api/agent?project=...`)
 * and `mosio agent status` prints the same answer. A crashed server leaves its file behind, so an entry counts as
 * connected only while its `last_seen` is younger than `AGENT_STALE_AFTER_S`.
 *
 * `.mosio/` is the Core's state directory: never part of a revision tree or a cache key.
 */
import { z } from "zod";

export const AGENT_SCHEMA = "mosio.agent/1";
/** readers treat an older `last_seen` as not connected */
export const AGENT_STALE_AFTER_S = 30;
/** the Studio page may poll the presence endpoint about this often */
export const AGENT_POLL_MS = 5000;

/** what `.mosio/agents/<pid>.json` holds (written by `mosio mcp`) */
export const AgentHeartbeat = z.object({
  schema: z.literal(AGENT_SCHEMA),
  client: z.string().max(64).describe("MCP initialize clientInfo.name"),
  client_version: z.string().max(64).optional(),
  pid: z.int().positive(),
  started: z.int().nonnegative().describe("unix seconds"),
  last_seen: z.int().nonnegative().describe("unix seconds"),
  last_tool: z.string().max(64).optional(),
});
export type AgentHeartbeatData = z.infer<typeof AgentHeartbeat>;

export interface AgentPresenceEntry {
  client: string;
  client_version?: string;
  pid: number;
  started: number;
  last_seen: number;
  age_s: number;
  last_tool?: string;
  connected: boolean;
}

/** the presence answer; `client`, `last_seen` and `last_tool` are those of the most recently seen connected agent */
export interface AgentPresence {
  ok: true;
  schema: typeof AGENT_SCHEMA;
  connected: boolean;
  count: number;
  stale_after_s: number;
  client: string | null;
  last_seen: number | null;
  last_tool: string | null;
  agents: AgentPresenceEntry[];
}

/** pure decision over the parsed files, a clock (unix seconds) and the stale limit; anything that is not a heartbeat is ignored */
export function evaluateAgents(docs: unknown[], nowS: number, staleAfterS = AGENT_STALE_AFTER_S): AgentPresence {
  const agents: AgentPresenceEntry[] = [];
  for (const d of docs) {
    const r = AgentHeartbeat.safeParse(d);
    if (!r.success) continue;
    const age = Math.max(0, nowS - r.data.last_seen);
    const { schema: _s, ...rest } = r.data;
    agents.push({ ...rest, age_s: age, connected: age <= staleAfterS });
  }
  agents.sort((a, b) => b.last_seen - a.last_seen || a.pid - b.pid);
  const live = agents.filter((a) => a.connected);
  const top = live[0];
  return {
    ok: true,
    schema: AGENT_SCHEMA,
    connected: live.length > 0,
    count: live.length,
    stale_after_s: staleAfterS,
    client: top?.client ?? null,
    last_seen: top?.last_seen ?? null,
    last_tool: top?.last_tool ?? null,
    agents,
  };
}
