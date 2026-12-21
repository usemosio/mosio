/** Review notes in the Studio: the pure shape/time logic and the store (with a fake SDK handle). */
import { describe, expect, it } from "vitest";
import type { NoteData } from "@mosio/protocol";
import { authorLabel, noteFixTag, noteVisibleAt, notesSupport, pinOf, rangeEnd, shapeFromDrag, sortNotes, statusLabel, timeLabel } from "../src/notes/logic.ts";
import { NotesStore, type NotesBackend } from "../src/notes/store.ts";
import { PRESETS, validatePreset } from "../src/state/layouts.ts";

const COMP = { w: 1920, h: 1080 };
const note = (id: string, over: Partial<NoteData> = {}): NoteData => ({
  id, created: "2026-01-01T00:00:00Z", updated: "2026-01-01T00:00:00Z", author: { kind: "human", id: "studio" },
  revision: { id: "r0", tree: "t0" }, time: { fps: { num: 30, den: 1 }, frame: 60, time_s: 2 }, text: `note ${id}`, replies: [], status: "open", ...over,
});

describe("shapes from a drag", () => {
  it("makes a point, a normalised box, an arrow and a thinned stroke in composition px", () => {
    expect(shapeFromDrag("point", [{ x: 10.123, y: 20 }], COMP)).toEqual({ kind: "point", at: { x: 10.12, y: 20 } });
    expect(shapeFromDrag("box", [{ x: 300, y: 200 }, { x: 100, y: 50 }], COMP)).toEqual({ kind: "box", rect: { x: 100, y: 50, width: 200, height: 150 } });
    expect(shapeFromDrag("arrow", [{ x: 0, y: 0 }, { x: 30, y: 40 }], COMP)).toEqual({ kind: "arrow", from: { x: 0, y: 0 }, to: { x: 30, y: 40 } });
    const path = Array.from({ length: 200 }, (_, i) => ({ x: i, y: i * 0.1 }));
    const s = shapeFromDrag("stroke", path, COMP);
    expect(s?.kind === "stroke" && s.points.length).toBeLessThan(80);
    expect(s?.kind === "stroke" && s.points[s.points.length - 1]).toEqual({ x: 199, y: 19.9 });
  });
  it("refuses a drag that is too small and clamps to the composition", () => {
    expect(shapeFromDrag("box", [{ x: 10, y: 10 }, { x: 12, y: 300 }], COMP)).toBeNull();
    expect(shapeFromDrag("arrow", [{ x: 5, y: 5 }, { x: 6, y: 6 }], COMP)).toBeNull();
    expect(shapeFromDrag("stroke", [{ x: 5, y: 5 }, { x: 5.5, y: 5 }], COMP)).toBeNull();
    expect(shapeFromDrag("point", [{ x: -50, y: 5000 }], COMP)).toEqual({ kind: "point", at: { x: 0, y: 1080 } });
    expect(shapeFromDrag("point", [], COMP)).toBeNull();
  });
  it("caps a stroke at 2048 points", () => {
    const path = Array.from({ length: 6000 }, (_, i) => ({ x: (i % 1900) + (i % 7), y: Math.floor(i / 1900) * 100 + (i % 2) * 50 }));
    const s = shapeFromDrag("stroke", path, COMP);
    expect(s?.kind === "stroke" && s.points.length).toBeLessThanOrEqual(2048);
  });
  it("pins notes at the start of their region", () => {
    expect(pinOf({ kind: "box", rect: { x: 5, y: 6, width: 1, height: 1 } })).toEqual({ x: 5, y: 6 });
    expect(pinOf({ kind: "arrow", from: { x: 1, y: 2 }, to: { x: 3, y: 4 } })).toEqual({ x: 1, y: 2 });
    expect(pinOf(undefined)).toBeNull();
  });
});

describe("notes in time", () => {
  const rate = { num: 30, den: 1 };
  it("shows a point-in-time note within half a second and a range note inside its range", () => {
    expect(noteVisibleAt(note("n1"), 60, rate) && noteVisibleAt(note("n1"), 75, rate) && noteVisibleAt(note("n1"), 45, rate)).toBe(true);
    expect(noteVisibleAt(note("n1"), 76, rate)).toBe(false);
    const range = note("n2", { time: { fps: rate, frame: 100, time_s: 3.33, end_frame: 130, end_time_s: 4.33 } });
    expect([noteVisibleAt(range, 99, rate), noteVisibleAt(range, 100, rate), noteVisibleAt(range, 129, rate), noteVisibleAt(range, 130, rate)]).toEqual([false, true, true, false]);
  });
  it("labels time, authors and statuses; a range end must follow the frame", () => {
    expect(timeLabel(note("n1"))).toBe("2.00 s");
    expect(timeLabel(note("n2", { time: { fps: rate, frame: 60, time_s: 2, end_frame: 90, end_time_s: 3 } }))).toBe("2.00 s – 3.00 s");
    expect([authorLabel({ kind: "human", id: "studio" }), authorLabel({ kind: "agent", id: "sess_1" }), authorLabel({ kind: "human", id: "ana" })]).toEqual(["You", "Agent", "ana"]);
    expect(statusLabel("wont-fix")).toBe("Won't fix");
    expect([rangeEnd(60, 60), rangeEnd(60, 61), rangeEnd(60, 10)]).toEqual([null, 61, null]);
  });
  it("sorts open notes first, then by time", () => {
    const sorted = sortNotes([note("n3", { status: "resolved", time: { fps: rate, frame: 1, time_s: 0 } }), note("n2", { time: { fps: rate, frame: 90, time_s: 3 } }), note("n1")]);
    expect(sorted.map((n) => n.id)).toEqual(["n1", "n2", "n3"]);
  });
  it("reads support from the capabilities", () => {
    const caps = (read: boolean, write: boolean) => ({ features: { "notes.read": { supported: read }, "notes.write": { supported: write } } }) as never;
    expect([notesSupport(caps(true, true)), notesSupport(caps(true, false)), notesSupport(null)]).toEqual([{ read: true, write: true }, { read: true, write: false }, { read: false, write: false }]);
  });
  it("puts the Notes panel in the Review preset below the inspector, after it", () => {
    expect(validatePreset(PRESETS.review)).toEqual([]);
    expect(PRESETS.review.find((p) => p.id === "notes")?.position).toEqual({ ref: "inspector", direction: "below" });
  });
});

function fakeBackend(initial: NoteData[] = []) {
  const state = { notes: [...initial], calls: [] as string[], conflictOnce: false, failDelete: false };
  const counts = () => ({ open: state.notes.filter((n) => n.status === "open").length, resolved: state.notes.filter((n) => n.status === "resolved").length, "wont-fix": 0 });
  const backend: NotesBackend = {
    notes: {
      list: async () => ({ counts: counts(), notes: structuredClone(state.notes) }),
      get: async (id) => ({ capture_url: `http://x/${id}.png`, source: { at: "scenes/a.html:3" }, changed_since_note: false }),
      add: async (p) => {
        state.calls.push(`add:${p.frame}:${p.end_frame ?? "-"}:${p.shape?.kind ?? "-"}:${p.text}`);
        if (state.conflictOnce) {
          state.conflictOnce = false;
          throw Object.assign(new Error("conflict"), { code: "E_REVISION_CONFLICT" });
        }
        state.notes.push(note(`n${state.notes.length + 1}`, { text: p.text, time: { fps: { num: 30, den: 1 }, frame: p.frame, time_s: p.frame / 30 } }));
      },
      reply: async (id, text) => {
        state.calls.push(`reply:${id}:${text}`);
        const n = state.notes.find((x) => x.id === id)!;
        n.replies.push({ id: "r1", created: "", author: { kind: "human", id: "studio" }, text });
        n.updated = "later";
      },
      delete: async (id) => {
        state.calls.push(`delete:${id}`);
        if (state.failDelete) throw new Error("E_NOTE_DELETE: note was answered by an agent");
        state.notes = state.notes.filter((x) => x.id !== id);
      },
      restore: async (n) => {
        state.calls.push(`restore:${n.id}`);
        state.notes.push(structuredClone(n));
      },
      resolve: async (id, rev, o) => {
        state.calls.push(`resolve:${id}:${rev}:${o?.status}`);
        state.notes.find((x) => x.id === id)!.status = o?.status ?? "resolved";
      },
    },
    snapshot: async () => void state.calls.push("snapshot"),
  };
  return { state, backend };
}

describe("NotesStore", () => {
  it("reads notes when retained and again on a runtime event, and drops the binding with the last user", async () => {
    const { state, backend } = fakeBackend([note("n1")]);
    const store = new NotesStore();
    let fire = () => {};
    const release = store.retain({ backend, subscribe: (fn) => ((fire = fn), () => (fire = () => {})) });
    await store.refresh();
    expect(store.get().notes.map((n) => n.id)).toEqual(["n1"]);
    state.notes.push(note("n2", { text: "from an agent's CLI call" }));
    fire(); // project.changed
    await new Promise((r) => setTimeout(r, 10));
    expect(store.get().notes.map((n) => n.id)).toEqual(["n1", "n2"]);
    release();
    state.notes.push(note("n3"));
    await store.refresh();
    expect(store.get().notes.length).toBe(2); // unbound: no longer reading
  });

  it("saves a draft as a note, refreshes and tells the shell", async () => {
    const { state, backend } = fakeBackend();
    const store = new NotesStore();
    let written = 0;
    store.retain({ backend, onWritten: () => void written++ });
    await store.refresh();
    store.setDraft({ shape: { kind: "box", rect: { x: 1, y: 2, width: 3, height: 4 } }, frame: 60, endFrame: 90 });
    expect(store.get().tool).toBe("off");
    expect(await store.add("tighten")).toBe(true);
    expect(state.calls).toEqual(["add:60:90:box:tighten"]);
    expect(store.get()).toMatchObject({ draft: null, selected: "n1", busy: null, writeError: null });
    expect(written).toBe(1);
  });

  it("sends the element and the frame image the page made (cloud host); a failing capture still saves the note", async () => {
    const { backend } = fakeBackend();
    const sent: unknown[] = [];
    const add = backend.notes.add;
    backend.notes.add = async (p) => (sent.push({ element: p.element, capture: p.capture }), add(p));
    const store = new NotesStore();
    let fail = false;
    store.retain({
      backend,
      capture: async (frame) => {
        if (fail) throw new Error("agent gone");
        return { element: { id: "a/title", rect: { x: 1, y: 2, width: 3, height: 4 } }, capture: `data:image/png;base64,AAAA${frame}` };
      },
    });
    await store.refresh();
    store.setDraft({ shape: { kind: "point", at: { x: 5, y: 6 } }, frame: 12, endFrame: null });
    expect(await store.add("here")).toBe(true);
    fail = true;
    store.setDraft({ shape: null, frame: 13, endFrame: null });
    expect(await store.add("and here")).toBe(true);
    expect(sent).toEqual([{ element: { id: "a/title", rect: { x: 1, y: 2, width: 3, height: 4 } }, capture: "data:image/png;base64,AAAA12" }, { element: undefined, capture: undefined }]);
  });

  it("does not retry an add after a revision conflict: it re-reads the base and asks the person", async () => {
    const { state, backend } = fakeBackend();
    state.conflictOnce = true;
    const store = new NotesStore();
    store.retain({ backend });
    store.setDraft({ shape: null, frame: 5, endFrame: null });
    expect(await store.add("time only")).toBe(false);
    expect(state.calls).toEqual(["add:5:-:-:time only", "snapshot"]);
    expect(store.get().draft).not.toBeNull();
    expect(store.get().writeError).toContain("video changed");
    expect(store.get().busy).toBeNull();
  });
  it("retries a reply once after a revision conflict, with a fresh base", async () => {
    const { state, backend } = fakeBackend([note("n1")]);
    const store = new NotesStore();
    store.retain({ backend });
    await store.refresh();
    let first = true;
    const reply = backend.notes.reply;
    backend.notes.reply = async (id, text) => {
      if (first) {
        first = false;
        throw Object.assign(new Error("conflict"), { code: "E_REVISION_CONFLICT" });
      }
      return reply(id, text);
    };
    expect(await store.reply("n1", "hi")).toBe(true);
    expect(state.calls).toEqual(["snapshot", "reply:n1:hi"]);
  });

  it("keeps the draft and shows the error when a write fails; replies and resolves go through the SDK", async () => {
    const { state, backend } = fakeBackend([note("n1")]);
    const store = new NotesStore();
    store.retain({ backend });
    await store.refresh();
    backend.notes.add = async () => {
      throw new Error("E_NOTE_TIME: frame 9999 is outside the video");
    };
    store.setDraft({ shape: null, frame: 9999, endFrame: null });
    expect(await store.add("late")).toBe(false);
    expect(store.get().draft?.frame).toBe(9999);
    // a sentence for the person, without the code in front
    expect(store.get().writeError).toBe("Frame 9999 is outside the video");
    expect(await store.reply("n1", "on it")).toBe(true);
    expect(store.get().notes[0]!.replies[0]!.text).toBe("on it");
    expect(await store.resolve("n1", "wont-fix")).toBe(true);
    expect(state.calls.slice(-1)).toEqual(["resolve:n1:HEAD:wont-fix"]);
    expect(store.get().notes[0]!.status).toBe("wont-fix");
  });

  it("deletes a note at once, undoes it with the same note, and puts it back when the write fails", async () => {
    const { state, backend } = fakeBackend([note("n1"), note("n2", { time: { fps: { num: 30, den: 1 }, frame: 90, time_s: 3 } })]);
    const store = new NotesStore();
    store.retain({ backend });
    await store.refresh();
    store.select("n1");
    const p = store.remove("n1");
    expect(store.get().notes.map((n) => n.id)).toEqual(["n2"]); // optimistic
    expect(store.get().selected).toBeNull();
    const gone = await p;
    expect(gone?.id).toBe("n1");
    expect(state.calls).toEqual(["delete:n1"]);
    expect(store.get().notes.map((n) => n.id)).toEqual(["n2"]);
    // Urungkan
    expect(await store.restore(gone!)).toBe(true);
    expect(state.calls.slice(-1)).toEqual(["restore:n1"]);
    expect(store.get().notes.map((n) => n.id).sort()).toEqual(["n1", "n2"]);
    // a failed delete: the note is back and the reason is kept
    state.failDelete = true;
    expect(await store.remove("n2")).toBeNull();
    expect(store.get().notes.map((n) => n.id).sort()).toEqual(["n1", "n2"]);
    expect(store.get().writeError).toBeTruthy();
    // an agent's note, or one an agent answered, is not deletable and no call is made
    const { state: s2, backend: b2 } = fakeBackend([note("n3", { author: { kind: "agent", id: "claude" } }), note("n4", { replies: [{ id: "r1", created: "", author: { kind: "agent", id: "claude" }, text: "ok" }] })]);
    const st2 = new NotesStore();
    st2.retain({ backend: b2 });
    await st2.refresh();
    expect([await st2.remove("n3"), await st2.remove("n4")]).toEqual([null, null]);
    expect(s2.calls).toEqual([]);
  });

  it("saves a first version, then adds the note, when the project has none yet (E_NOTES_NO_REVISION)", async () => {
    const { state, backend } = fakeBackend([]);
    const store = new NotesStore();
    const saved: string[] = [];
    store.retain({ backend, saveChanges: async () => void saved.push("commit") });
    await store.refresh();
    const add = backend.notes.add;
    let first = true;
    backend.notes.add = async (req) => {
      if (first) {
        first = false;
        throw new Error("E_NOTES_NO_REVISION: the project has no revision yet; make a first commit (mosio commit) before adding notes");
      }
      return add(req);
    };
    store.setDraft({ shape: null, frame: 10, endFrame: null });
    expect(await store.add("first note")).toBe(true);
    expect(saved).toEqual(["commit"]);
    expect(store.get().writeError).toBeNull();
    expect(state.calls).toContain("snapshot");
  });

  it("reads a note's capture URL and source once, and again after the note changed", async () => {
    const { backend } = fakeBackend([note("n1")]);
    let t = 0;
    const store = new NotesStore(() => t);
    store.retain({ backend });
    await store.refresh();
    await store.ensureDetail("n1");
    expect(store.get().details["n1"]).toMatchObject({ capture_url: "http://x/n1.png", source: { at: "scenes/a.html:3" } });
    await store.reply("n1", "hi"); // updated changes: the detail is read again on demand
    expect(store.get().details["n1"]).toBeUndefined();
    t = 9 * 60_000;
    await store.ensureDetail("n1");
    expect(store.get().details["n1"]).toBeDefined();
  });

  it("seeks through the registered viewer, else the default", () => {
    const store = new NotesStore();
    const seen: string[] = [];
    store.setDefaultSeek((f) => seen.push(`default:${f}`));
    store.seek(1);
    store.setSeek((f) => seen.push(`viewer:${f}`));
    store.seek(2);
    store.setSeek(null);
    store.seek(3);
    expect(seen).toEqual(["default:1", "viewer:2", "default:3"]);
  });
});

describe("what the agent's work did to a note", () => {
  const rev = (id: string, kind: "user" | "agent", message = "edit") => ({ id, parent: null, message, author: { kind, id: kind }, created: "", status: "draft" }) as never;
  // newest first: v3 (agent), notes write, v2 (user), v1 (user)
  const revs = [rev("r3", "agent"), rev("rn", "user", "notes: resolve n1"), rev("r2", "user"), rev("r1", "user")];
  const by = (kind: "agent" | "human") => ({ kind, id: kind });
  it("tags a note the agent resolved with the version and the one before it", () => {
    const n = note("n1", { status: "resolved", resolution: { revision: "r3", by: by("agent"), at: "" } });
    expect(noteFixTag(n, revs)).toEqual({ kind: "fixed", n: 3, before: "r2" });
  });
  it("maps a notes-write revision to the version it follows", () => {
    const n = note("n1", { status: "resolved", resolution: { revision: "rn", by: by("agent"), at: "" } });
    expect(noteFixTag(n, revs)).toEqual({ kind: "fixed", n: 2, before: "r1" });
  });
  it("does not tag a note a person resolved", () => {
    expect(noteFixTag(note("n1", { status: "resolved", resolution: { revision: "r3", by: by("human"), at: "" } }), revs)).toBeNull();
  });
  it("says Belum berubah for an open note older than an agent version", () => {
    expect(noteFixTag(note("n1", { revision: { id: "r2", tree: "t" } }), revs)).toEqual({ kind: "unchanged" });
    expect(noteFixTag(note("n1", { revision: { id: "r3", tree: "t" } }), revs)).toBeNull();
    expect(noteFixTag(note("n1", { revision: { id: "r1", tree: "t" } }), [rev("r2", "user"), rev("r1", "user")])).toBeNull();
  });
});
