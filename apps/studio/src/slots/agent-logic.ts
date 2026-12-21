/** Pure logic of the Agent panel slot (no React, no DOM): unit-tested in test/agent-logic.test.ts. */
import type { AgentHost, Proposal, ProviderInfo, VisualContext } from "@mosio/agent-protocol";
import type { AgentContextSelectionData } from "@mosio/protocol";
import type { AgentStatus } from "../state/agent-api.ts";

/** the Player selection (`mosio.selection/1`) as the context the agent receives; empty when nothing is selected */
export function visualContextOf(selection: AgentContextSelectionData | null, fps: number | null): VisualContext {
  if (!selection || (selection as { schema?: string }).schema !== "mosio.selection/1") return {};
  return { selection: selection as unknown as VisualContext["selection"], fps: fps ?? undefined };
}

/** provider for a new session: the requested one when it can run, else the first real provider that can run */
export function pickProvider(providers: ProviderInfo[], preferred: string | null): string | undefined {
  const usable = providers.filter((p) => p.available);
  if (preferred) return usable.find((p) => p.id === preferred)?.id;
  return usable.find((p) => !p.test_only)?.id;
}

/** the revision a "Open in History" click on a proposal should show: the one it created, else the one it started from */
export function revisionOfProposal(p: Pick<Proposal, "applied_revision" | "base_revision">): string | null {
  return p.applied_revision ?? p.base_revision ?? null;
}

/** an AgentHost that reports every proposal decision (approve / reject / revert) so the Studio can refresh its history */
export function withDecisionHook(host: AgentHost, onDecided: (p: Proposal, action: "approve" | "reject" | "revert") => void): AgentHost {
  return new Proxy(host, {
    get(target, key, recv) {
      if (key === "decideProposal") {
        return async (...a: Parameters<AgentHost["decideProposal"]>) => {
          const p = await target.decideProposal(...a);
          try {
            onDecided(p, a[1]);
          } catch {
            /* a refresh failure must not hide the decision */
          }
          return p;
        };
      }
      const v = Reflect.get(target, key, recv) as unknown;
      return typeof v === "function" ? (v as (...x: unknown[]) => unknown).bind(target) : v;
    },
  });
}

export const framesLabel = (n: number) => `Looked at ${n} ${n === 1 ? "frame" : "frames"}`;

/** `/__studio/agent/status` answer → what the panel shows */
export type HostView = { kind: "checking" } | { kind: "running" } | { kind: "down"; title: string; message: string; command: string | null };

export function hostView(s: AgentStatus | null, err: string | null): HostView {
  if (err) return { kind: "down", title: "Agent host not reachable", message: err, command: null };
  if (!s) return { kind: "checking" };
  if (s.running) return { kind: "running" };
  const title = s.code === "E_AGENT_WRONG_PROJECT" ? "Agent host serves another project" : s.code === "E_AGENT_AUTH" ? "Agent host refused the token" : "Agent host not running";
  return { kind: "down", title, message: s.message, command: s.command };
}

/** one line describing the attached selection ("hook/title · hook · frame 12 · mapping element") */
export function contextLine(sel: AgentContextSelectionData): string {
  const s = sel as { element_id?: string | null; composition_id?: string | null; frame?: number | null; mapping?: string };
  return [s.element_id ?? "coordinates only", s.composition_id, typeof s.frame === "number" ? `frame ${s.frame}` : null, s.mapping ? `mapping ${s.mapping}` : null].filter(Boolean).join(" · ");
}
