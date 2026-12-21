/**
 * Typed slots for production components the shell does not host yet. The Studio renders a clearly labelled
 * placeholder while a slot is empty; the owning package fills it by registering its component (see
 * slots/registry.ts) without touching the shell. Everything passed in is real runtime data.
 */
import type { ComponentType } from "react";
import type { AgentContextSelectionData, ProjectSnapshotData } from "@mosio/protocol";
import type { Player } from "@mosio/player";
import type { RuntimeAdapter } from "@mosio/runtime";
import type { MosioClient } from "@mosio/sdk";
import type { MediaSession } from "../state/media.ts";

/** Agent panel (owner: Agent Runtime, `@mosio/agent-react` AgentPanel). */
export interface AgentPanelSlotProps {
  runtime: RuntimeAdapter;
  sdk: MosioClient;
  projectId: string;
  /** current Player selection as `mosio.selection/1` (null when nothing is selected) */
  selection: AgentContextSelectionData | null;
  /** build the selection payload for an instruction (Player `interaction.context`) */
  context(instruction: string): AgentContextSelectionData;
  /** sampled frames for "Looked at N frames" (Player contact sheet) */
  contactSheet(count: number): Promise<{ sheet: Blob; frames: number[] }>;
  /** ask the shell to show a revision (opens Review on it) */
  openRevision(revisionId: string): void;
}

/** Media timeline (owner: Native Media, `@mosio/media-react` MediaTimeline). */
export interface TimelineSlotProps {
  player: Player;
  runtime: RuntimeAdapter;
  /** the Studio's SDK client: media.* calls share its HEAD/tree tracking and write lock */
  sdk: MosioClient;
  projectId: string;
  snapshot: ProjectSnapshotData;
  /** selection and edits shared with the inspector */
  media: MediaSession;
  seek(frame: number): void;
  /** an edit was applied: refresh the Studio's projection (snapshot + revisions) */
  onEdited(): void;
  /** extra lanes between the ruler and the tracks (the simple Studio's review lanes) */
  extraLanes?: { id: string; label: string; height: number; node: React.ReactNode; after?: boolean }[];
  /** a node over one track's row (the review transition diamonds sit on the scene clips) */
  trackOverlays?: Record<string, React.ReactNode>;
}

/** 3D inspector (owner: 3D, `@mosio/ui-3d` Inspector3DPanel). */
export interface Inspector3DSlotProps {
  runtime: RuntimeAdapter;
  projectId: string;
  snapshot: ProjectSnapshotData;
  selection: AgentContextSelectionData | null;
  /** the ONE Player: live 3D reads (`pick3d`, `inspect3d`), its selection point and current frame */
  player: Player;
  /** whether the runtime supports `edit.transform3d` */
  canEdit: boolean;
  /** pin a local transform property through the SDK (`edit.transform3d`), then commit it as a revision */
  editTransform(sceneId: string, objectId: string, prop: "position" | "rotation" | "scale", value: [number, number, number] | null): Promise<void>;
}

export interface SlotRegistry {
  agent?: ComponentType<AgentPanelSlotProps>;
  timeline?: ComponentType<TimelineSlotProps>;
  inspector3d?: ComponentType<Inspector3DSlotProps>;
}

/** who fills each slot and why it is still a placeholder in phase 1 (shown on the placeholder) */
export const SLOT_OWNERS: Record<keyof SlotRegistry, { pkg: string; component: string; area: string; reason: string }> = {
  agent: {
    pkg: "@mosio/agent-react",
    component: "AgentPanel",
    area: "Agent Runtime",
    reason: "is in this repository but not hosted yet: it needs the agent host (crates/mosio-agent) reachable through the Studio's runtime, which phase 1 does not wire",
  },
  timeline: {
    pkg: "@mosio/media-react",
    component: "MediaTimeline",
    area: "Native Media",
    reason: "needs the runtime's native media methods (media.*), which this runtime does not provide; the panel shows the Core's read-only layout instead",
  },
  inspector3d: { pkg: "@mosio/ui-3d", component: "Inspector3DPanel", area: "3D", reason: "needs an open project and a runtime" },
};
