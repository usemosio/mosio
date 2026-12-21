/**
 * Workspace layouts. Each mode has a preset (Direct = sidebar 280 · viewer over a 308 px timeline, the inspector on
 * demand; Review and Storyboard = navigator 208 · centre · inspector 296 over the timeline; the centre is the Player (Direct), the comparison (Review, with
 * notes under the inspector) or the storyboard). The user's arrangement per mode and named layouts are
 * kept in browser storage (UI state, never project data). The Dockview application lives in shell/Workspace.tsx.
 */
import type { Mode } from "./model.ts";

export type PanelId = "navigator" | "agent" | "viewer" | "storyboard" | "inspector" | "timeline" | "inspector3d" | "code" | "problems" | "notes";

export const PANEL_TITLES: Record<PanelId, string> = {
  navigator: "Navigator",
  agent: "Agent",
  viewer: "Viewer",
  storyboard: "Storyboard",
  inspector: "Inspector",
  timeline: "Timeline",
  inspector3d: "3D inspector",
  code: "Code",
  problems: "Problems",
  notes: "Notes",
};

export interface PanelSpec {
  id: PanelId;
  /** placement relative to an already added panel, or at the root edge */
  position?: { ref: PanelId; direction: "left" | "right" | "above" | "below" | "within" } | { direction: "left" | "right" | "above" | "below" };
  width?: number;
  height?: number;
  minWidth?: number;
  /** Player hosts stay mounted while hidden (Dockview renderer "always"); see README "re-parenting" */
  keepAlive?: boolean;
}

/** layout widths from the Wonder layout tokens (layout/navigator-width 208, agent 336, inspector 296, timeline 308) */
export const RAIL = 44;
const NAV = 208;
/** Direct's sidebar holds scenes, audio and notes: a little wider */
const NAV_WIDE = 280;
const AGENT = 336;
const INSPECTOR = 296;
const TIMELINE = 308;

export const PRESETS: Record<Mode, PanelSpec[]> = {
  // Direct keeps it simple: scenes on the left, the preview, the timeline. The inspector opens on its own when an
  // element is selected (and from the right edge of the top bar).
  direct: [
    { id: "viewer", keepAlive: true },
    { id: "navigator", position: { ref: "viewer", direction: "left" }, width: NAV_WIDE, minWidth: RAIL },
    { id: "timeline", position: { direction: "below" }, height: TIMELINE },
  ],
  // every mode keeps the same frame: navigator left, inspector right, timeline below; only the centre changes
  review: [
    { id: "viewer", keepAlive: true },
    { id: "navigator", position: { ref: "viewer", direction: "left" }, width: NAV, minWidth: RAIL },
    { id: "inspector", position: { ref: "viewer", direction: "right" }, width: INSPECTOR, minWidth: RAIL },
    { id: "notes", position: { ref: "inspector", direction: "below" }, height: 380 },
    { id: "timeline", position: { direction: "below" }, height: TIMELINE },
  ],
  storyboard: [
    { id: "storyboard" },
    { id: "navigator", position: { ref: "storyboard", direction: "left" }, width: NAV, minWidth: RAIL },
    { id: "inspector", position: { ref: "storyboard", direction: "right" }, width: INSPECTOR, minWidth: RAIL },
    { id: "timeline", position: { direction: "below" }, height: TIMELINE },
  ],
};

/** code editor panels: not in a preset, opened on demand (palette). Code sits beside the Player, Problems under it. */
const OPT_IN: Partial<Record<PanelId, PanelSpec>> = {
  inspector: { id: "inspector", position: { ref: "viewer", direction: "right" }, width: INSPECTOR, minWidth: RAIL },
  // the agent works from outside (Claude Code, Codex, ... in the project folder); its panel is opt-in
  agent: { id: "agent", position: { ref: "viewer", direction: "left" }, width: AGENT },
  code: { id: "code", position: { ref: "viewer", direction: "right" }, width: 480, minWidth: 320 },
  problems: { id: "problems", position: { ref: "code", direction: "below" }, height: 200 },
  notes: { id: "notes", position: { ref: "viewer", direction: "right" }, width: 320, minWidth: 240 },
};

/** where a toggled-on panel goes back to in a mode (its preset spec) */
export function presetSpec(mode: Mode, id: PanelId): PanelSpec {
  return PRESETS[mode].find((p) => p.id === id) ?? OPT_IN[id] ?? { id, position: { ref: PRESETS[mode][0]!.id, direction: "right" }, width: INSPECTOR };
}

/** a preset is valid when every relative reference points at a panel added before it */
export function validatePreset(specs: PanelSpec[]): string[] {
  const seen = new Set<PanelId>();
  const errors: string[] = [];
  specs.forEach((s, i) => {
    if (i === 0 && s.position) errors.push(`${s.id}: the first panel must not have a position`);
    if (s.position && "ref" in s.position && !seen.has(s.position.ref)) errors.push(`${s.id}: reference ${s.position.ref} is not added yet`);
    if (seen.has(s.id)) errors.push(`${s.id}: duplicate`);
    seen.add(s.id);
  });
  return errors;
}

// ---------- persistence ----------
export interface KeyValueStorage {
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
  removeItem(key: string): void;
}

export interface NamedLayout {
  name: string;
  mode: Mode;
  savedAt: string;
  layout: unknown;
}

const VERSION = "v6";
const modeKey = (m: Mode) => `mosio.studio.layout.${VERSION}.${m}`;
const NAMED_KEY = `mosio.studio.layouts.${VERSION}`;

/** Dockview JSON per mode + named layouts. Corrupt or foreign entries read as absent (never throw into the UI). */
export class LayoutStore {
  private s: KeyValueStorage | null;
  constructor(storage: KeyValueStorage | null) {
    this.s = storage;
  }
  private read<T>(key: string): T | null {
    try {
      const raw = this.s?.getItem(key);
      return raw ? (JSON.parse(raw) as T) : null;
    } catch {
      return null;
    }
  }
  private write(key: string, v: unknown) {
    try {
      this.s?.setItem(key, JSON.stringify(v));
    } catch {
      /* storage full or unavailable: layouts are a convenience */
    }
  }
  forMode(mode: Mode): unknown | null {
    const v = this.read<{ layout?: unknown }>(modeKey(mode));
    return v && typeof v === "object" && "layout" in v ? (v.layout ?? null) : null;
  }
  saveMode(mode: Mode, layout: unknown) {
    this.write(modeKey(mode), { layout });
  }
  clearMode(mode: Mode) {
    try {
      this.s?.removeItem(modeKey(mode));
    } catch {
      /* ignore */
    }
  }
  named(): NamedLayout[] {
    const v = this.read<NamedLayout[]>(NAMED_KEY);
    return Array.isArray(v) ? v.filter((x) => x && typeof x.name === "string" && typeof x.mode === "string") : [];
  }
  saveNamed(name: string, mode: Mode, layout: unknown, now = new Date()) {
    const rest = this.named().filter((x) => x.name !== name);
    this.write(NAMED_KEY, [{ name, mode, savedAt: now.toISOString(), layout }, ...rest].slice(0, 20));
  }
  deleteNamed(name: string) {
    this.write(NAMED_KEY, this.named().filter((x) => x.name !== name));
  }
}
