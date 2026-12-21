/**
 * Media session: what the media timeline (slot) shares with the rest of the Studio — the selected clip, the media
 * project it belongs to, and the one edit path (`media.edit` through the SDK: write lock, base revision/tree,
 * idempotency key). The timeline publishes; the inspector reads. Nothing here is simulated: every field is the last
 * result the runtime returned.
 */
import { useSyncExternalStore } from "react";
import type { AssetEntry, Clip, EditResult, MediaEdit, Project } from "@mosio/media";

export interface MediaSelection {
  clip: Clip;
  trackId: string;
  trackKind: "video" | "audio";
}

export interface MediaSessionState {
  project: Project | null;
  assets: AssetEntry[];
  selected: MediaSelection | null;
  busy: boolean;
  lastEdit: EditResult | null;
  /** set by the timeline while it is mounted; null otherwise */
  edit: ((e: MediaEdit) => Promise<EditResult | null>) | null;
}

const EMPTY: MediaSessionState = { project: null, assets: [], selected: null, busy: false, lastEdit: null, edit: null };

export class MediaSession {
  private s: MediaSessionState = EMPTY;
  private listeners = new Set<() => void>();
  get = () => this.s;
  subscribe = (fn: () => void) => {
    this.listeners.add(fn);
    return () => void this.listeners.delete(fn);
  };
  set(patch: Partial<MediaSessionState>) {
    const next = { ...this.s, ...patch };
    if (Object.keys(patch).every((k) => Object.is(next[k as keyof MediaSessionState], this.s[k as keyof MediaSessionState]))) return;
    this.s = next;
    for (const l of this.listeners) l();
  }
  reset() {
    this.s = EMPTY;
    for (const l of this.listeners) l();
  }
}

export function useMediaSession(session: MediaSession): MediaSessionState {
  return useSyncExternalStore(session.subscribe, session.get, session.get);
}
