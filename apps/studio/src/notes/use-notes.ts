/** React bindings of the notes store: one store per controller, bound to the open project while something uses it. */
import { useEffect, useRef, useSyncExternalStore } from "react";
import type { NoteData } from "@mosio/protocol";
import type { StudioController } from "../state/controller.ts";
import { useStudio, useStudioContext } from "../state/react.ts";
import { hostConfigFromPage } from "../host/index.ts";
import { notesSupport } from "./logic.ts";
import { NotesStore, type NotesBackend, type NotesState } from "./store.ts";

const stores = new WeakMap<StudioController, NotesStore>();

export function notesStoreOf(controller: StudioController): NotesStore {
  let s = stores.get(controller);
  if (!s) stores.set(controller, (s = new NotesStore()));
  return s;
}

/**
 * The store for the open project. Calling it (from the panel, the overlay, the timeline markers) keeps it bound: it
 * reads the notes when the project, the runtime or the project files change, and when the runtime reports changes.
 */
export function useNotesStore(): { store: NotesStore; support: { read: boolean; write: boolean } } {
  const { controller } = useStudioContext();
  const store = notesStoreOf(controller);
  const caps = useStudio((s) => s.connection.capabilities);
  const status = useStudio((s) => s.connection.status);
  const projectId = useStudio((s) => s.project?.id ?? null);
  const tree = useStudio((s) => s.project?.snapshot?.tree ?? null);
  const support = notesSupport(caps);
  const { player } = useStudioContext();
  useEffect(() => {
    store.setDefaultSeek((f) => player.seek(f));
    return () => store.setDefaultSeek(null);
  }, [store, player]);
  useEffect(() => {
    const handle = controller.handle;
    const runtime = controller.runtime;
    if (!support.read || status !== "open" || !handle || !runtime || !projectId) return;
    return store.retain({
      backend: handle as unknown as NotesBackend,
      subscribe: (fn) =>
        runtime.subscribe((e) => {
          // a note's frame capture arrives after the note (notes.add returns at once): re-read that note's detail
          if ((e.type as string) === "notes.capture") {
            const id = (e as unknown as { note_id?: string }).note_id;
            if (id) store.dropDetail(id);
            return fn();
          }
          if (e.type === "project.changed" || e.type === "revision.created" || e.type === "revision.head_moved" || e.type === "session.resynced") fn();
        }),
      onWritten: () => controller.refresh(),
      // the cloud host stores notes without a browser: the person's own browser makes the element and the frame image
      ...(hostConfigFromPage().kind === "cloud"
        ? {
            capture: async (frame: number, shape: unknown) => {
              const r = await player.noteCapture(frame, shape);
              return r ? { ...(r.element ? { element: r.element } : {}), ...(r.png ? { capture: r.png } : {}) } : null;
            },
          }
        : {}),
      scenes: () => controller.state.project?.snapshot?.scenes ?? [],
      // the video you marked is the working tree: save its pending changes as their own version, then the note
      saveChanges: async () => {
        controller.markOwnWrite();
        await (handle as unknown as { revisions: { commit(m: string): Promise<unknown> } }).revisions.commit("Save the project before a note");
      },
    });
  }, [controller, store, player, support.read, status, projectId]);
  // any project file change (an agent's `mosio notes resolve`, an edit) moves the tree: read the notes again
  const first = useRef(true);
  useEffect(() => {
    if (first.current) {
      first.current = false;
      return;
    }
    void store.refresh();
  }, [store, tree]);
  return { store, support };
}

export function useNotes<T>(selector: (s: NotesState) => T): T {
  const { controller } = useStudioContext();
  const store = notesStoreOf(controller);
  const cache = useRef<{ s: NotesState; v: T } | null>(null);
  const get = () => {
    const s = store.get();
    if (cache.current && cache.current.s === s) return cache.current.v;
    const v = selector(s);
    if (cache.current && shallow(cache.current.v, v)) {
      cache.current = { s, v: cache.current.v };
      return cache.current.v;
    }
    cache.current = { s, v };
    return v;
  };
  return useSyncExternalStore(store.subscribe, get, get);
}

function shallow(a: unknown, b: unknown) {
  if (Object.is(a, b)) return true;
  if (!a || !b || typeof a !== "object" || typeof b !== "object") return false;
  const ka = Object.keys(a);
  return ka.length === Object.keys(b).length && ka.every((k) => Object.is((a as Record<string, unknown>)[k], (b as Record<string, unknown>)[k]));
}

export type { NoteData };
