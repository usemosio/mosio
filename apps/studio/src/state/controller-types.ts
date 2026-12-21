/**
 * Types the StudioController shares with the panels and hosts (re-exported from controller.ts): the Player surface it
 * drives, the agent presence a host reports, and the text runs of `edit.text_runs`.
 */
import type { AgentContextSelectionData } from "@mosio/protocol";
import type { RuntimeAdapter } from "@mosio/runtime";
import type { selectionView } from "./model.ts";

/** the part of @mosio/player's Player the controller uses (a fake in unit tests) */
export interface PlayerLike {
  load(source: { runtime: RuntimeAdapter; projectId: string; revisionId?: string | null }): Promise<void>;
  store: {
    get(): { selection: Parameters<typeof selectionView>[0]; status: string };
    select<T>(sel: (s: { selection: Parameters<typeof selectionView>[0] }) => T, fn: (v: T) => void): () => void;
  };
  interaction: { context(instruction: string): AgentContextSelectionData };
  seek(frame: number): void;
}

export interface AgentPresenceView {
  connected: boolean;
  count: number;
  client: string | null;
  last_seen: number | null;
  last_tool: string | null;
  /** what an agent CLI runs to reach this project (`mosio mcp` locally, an ssh command on a remote Studio) */
  connect?: string;
}

/** `edit.text_runs`: how a text element splits into plain text and inline children */
export interface TextRunsView {
  has_children: boolean;
  editable: boolean;
  runs: { kind: string; text: string; tag?: string; id?: string; class?: string }[];
  text: string;
  reason?: string;
}
