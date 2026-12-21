/** SDK notes.* over the mock runtime: typed messages end to end through the public client (no Core needed). */
import { beforeEach, describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";
import { MosioClient } from "@mosio/sdk";
import { createMockRuntime, type MockRuntime } from "@mosio/runtime/mock";
import { NoteWriteResult, type EngineEventData } from "@mosio/protocol";

const runtimeJs = readFileSync(new URL("../../crates/mosio/src/runtime.js", import.meta.url), "utf8");
const P = "mock:ac-16c";
let rt: MockRuntime;
let mosio: MosioClient;
beforeEach(async () => {
  rt = createMockRuntime({ runtimeJs });
  mosio = new MosioClient(rt);
  await mosio.connect();
});

describe("notes through the public SDK (mock runtime)", () => {
  it("declares the notes features, honestly noting what the mock lacks", () => {
    const c = mosio.capabilities.get()!;
    expect([c.features["notes.read"]!.supported, c.features["notes.write"]!.supported]).toEqual([true, true]);
    expect(c.features["notes.write"]!.note).toContain("in memory");
  });

  it("adds, lists, replies and resolves; every write records a revision and advances the base", async () => {
    const p = mosio.project(P);
    await p.snapshot();
    const events: EngineEventData[] = [];
    mosio.events.subscribe((e) => events.push(e));
    const r = await p.notes.add({ frame: 60, shape: { kind: "box", rect: { x: 10, y: 20, width: 100, height: 50 } }, text: "Tighten the headline" });
    expect(NoteWriteResult.safeParse(r).success).toBe(true);
    expect(r.note).toMatchObject({ id: "n1", status: "open", text: "Tighten the headline", author: { kind: "human", id: "studio" }, time: { frame: 60, time_s: 2 } });
    expect(r.revision.message).toBe("notes: add n1");
    expect(p.last!.revision_id).toBe(r.revision.id); // the SDK's next base is the revision the write made
    expect(events.map((e) => e.type)).toContain("revision.created");

    // a second write from the advanced base does not conflict
    const e2 = await p.notes.add({ frame: 120, end_frame: 150, text: "Hold the logo" });
    expect(e2.note).toMatchObject({ id: "n2", time: { frame: 120, end_frame: 150, end_time_s: 5 } });
    const l = await p.notes.list();
    expect(l.counts).toEqual({ open: 2, resolved: 0, "wont-fix": 0 });
    expect(l.notes.map((n) => n.id)).toEqual(["n1", "n2"]);

    const rp = await p.notes.reply("n1", "Shortening it now");
    expect(rp.note.replies).toHaveLength(1);
    const head = (await p.revisions.log())[0]!.id;
    const done = await p.notes.resolve("n1", head, { text: "Done" });
    expect(done.note).toMatchObject({ status: "resolved", resolution: { revision: head } });
    expect(done.note.replies.map((x) => x.text)).toEqual(["Shortening it now", "Done"]);
    expect((await p.notes.list("open")).notes.map((n) => n.id)).toEqual(["n2"]);
    expect((await p.notes.get("n1")).note.status).toBe("resolved");
    expect((await p.revisions.log()).slice(0, 3).map((r) => r.message)).toEqual(["notes: resolved n1", "notes: reply n1", "notes: add n2"]);
  });

  it("deletes a note and restores it from what the delete returned", async () => {
    const p = mosio.project(P);
    await p.snapshot();
    await p.notes.add({ frame: 60, text: "Cut this" });
    const d = await p.notes.delete("n1");
    expect(d.revision.message).toBe("notes: delete n1");
    expect((await p.notes.list()).notes).toEqual([]);
    const back = await p.notes.restore(d.note);
    expect(back.note).toMatchObject({ id: "n1", text: "Cut this" });
    expect((await p.notes.list()).notes.map((n) => n.id)).toEqual(["n1"]);
    await expect(p.notes.restore(d.note)).rejects.toMatchObject({ code: "E_NOTE_EXISTS" });
    await expect(p.notes.delete("n9")).rejects.toMatchObject({ code: "E_NOTE_NOT_FOUND" });
  });

  it("refuses bad input before the runtime sees it, and unknown time, notes and revisions with typed errors", async () => {
    const p = mosio.project(P);
    await p.snapshot();
    await expect(p.notes.add({ frame: 60, text: "x", author: "agent:x" } as never)).rejects.toMatchObject({ code: "E_BAD_REQUEST" });
    await expect(p.notes.add({ frame: 60, text: " " })).rejects.toMatchObject({ code: "E_BAD_REQUEST" });
    await expect(p.notes.add({ frame: 60, end_frame: 30, text: "x" })).rejects.toMatchObject({ code: "E_BAD_REQUEST" });
    await expect(p.notes.add({ frame: 99999, text: "x" })).rejects.toMatchObject({ code: "E_NOTE_TIME" });
    await expect(p.notes.get("n9")).rejects.toMatchObject({ code: "E_NOTE_NOT_FOUND" });
    await expect(p.notes.reply("n9", "hi")).rejects.toMatchObject({ code: "E_NOTE_NOT_FOUND" });
    await p.notes.add({ frame: 5, text: "ok" });
    await expect(p.notes.resolve("n1", "nope")).rejects.toMatchObject({ code: "E_NOTE_REVISION" });
    await p.notes.resolve("n1", "HEAD");
    await expect(p.notes.resolve("n1", "HEAD")).rejects.toMatchObject({ code: "E_NOTE_CLOSED" });
  });

  it("a stale base is a conflict: nothing is written", async () => {
    const p = mosio.project(P);
    await p.snapshot();
    await expect(p.notes.add({ frame: 5, text: "stale" }, { baseTree: "t1:not-the-tree" })).rejects.toMatchObject({ code: "E_REVISION_CONFLICT" });
    expect((await p.notes.list()).notes).toEqual([]);
  });

  it("retrying a write with the same idempotency key does not duplicate the note", async () => {
    const p = mosio.project(P);
    await p.snapshot();
    const key = "idk-notes-retry-0001";
    const a = await p.notes.add({ frame: 5, text: "once" }, { idempotencyKey: key });
    const b = await p.notes.add({ frame: 5, text: "once" }, { idempotencyKey: key });
    expect(b.note.id).toBe(a.note.id);
    expect((await p.notes.list()).notes).toHaveLength(1);
  });
});
