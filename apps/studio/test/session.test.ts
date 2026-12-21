// The code session against a fake project handle: save order (write → refresh → Player reload → check), conflicts,
// and clean buffers following an external change.
import { describe, expect, it, vi } from "vitest";
import { MosioError } from "@mosio/protocol";
import { CodeSession, type CodeHost, type FilesApi } from "../src/code/session.ts";

function setup(over: { write?: FilesApi["files"]["write"] } = {}) {
  const disk: Record<string, string> = { "scenes/a.html": "<h1>a</h1>", "shared/x.css": "a{}" };
  const log: string[] = [];
  let tree = "t1";
  const handle: FilesApi = {
    files: {
      list: async () => ({ files: Object.keys(disk).map((path) => ({ path, size: 1, role: path.startsWith("scenes") ? ("scene" as const) : ("style" as const) })), tree }),
      read: async (p) => {
        if (!(p in disk)) throw new MosioError("E_NOT_FOUND", p);
        return { content: disk[p]!, tree };
      },
      write:
        over.write ??
        (async (p, c, o) => {
          log.push(`write ${p} (${o?.message})`);
          disk[p] = c;
          tree = "t2";
          return { changed: true, revision: { id: "abcdef123456" } };
        }),
    },
    snapshot: async () => ({}),
  };
  const host: CodeHost = {
    handle: () => handle,
    projectId: () => "/p",
    treeToken: () => tree,
    refresh: async () => void log.push("refresh"),
    check: async () => (log.push("check"), { ok: true, findings: [{ code: "W_GSAP_REPEAT_INFINITE", severity: "warning" as const, detail: "scene 's' scenes/a.html:1: forever", fix: "set repeat: 1" }] }),
    reloadPlayer: async () => void log.push("player.reload"),
    notify: (_t, m) => void log.push(`notify ${m}`),
  };
  const s = new CodeSession(host);
  return { s, disk, log, setTree: (t: string) => (tree = t) };
}

describe("CodeSession", () => {
  it("opens files in tabs and tracks unsaved edits", async () => {
    const { s } = setup();
    s.sync();
    await vi.waitFor(() => expect(s.state.files).toHaveLength(2));
    await s.open("scenes/a.html");
    await s.open("shared/x.css");
    expect(s.state.tabs).toEqual(["scenes/a.html", "shared/x.css"]);
    expect(s.state.active).toBe("shared/x.css");
    s.edit("scenes/a.html", "<h1>b</h1>");
    expect(s.isDirty("scenes/a.html")).toBe(true);
    expect(s.isDirty("shared/x.css")).toBe(false);
    s.close("shared/x.css");
    expect(s.state.active).toBe("scenes/a.html");
  });

  it("save writes through the project, then refreshes, reloads the Player and runs check, in that order", async () => {
    const { s, log, disk } = setup();
    s.sync();
    await s.open("scenes/a.html");
    s.edit("scenes/a.html", "<h1>b</h1>");
    expect(await s.save("scenes/a.html")).toBe(true);
    expect(disk["scenes/a.html"]).toBe("<h1>b</h1>");
    expect(log).toEqual(["write scenes/a.html (Edit scenes/a.html)", "refresh", "notify Saved scenes/a.html as revision abcdef1", "player.reload", "check"]);
    expect(s.isDirty("scenes/a.html")).toBe(false);
    expect(s.state.problems).toHaveLength(1);
    expect(s.state.problems[0]).toMatchObject({ file: "scenes/a.html", line: 1, code: "W_GSAP_REPEAT_INFINITE", fix: "set repeat: 1" });
    expect(s.state.saves).toBe(1);
  });

  it("a conflict keeps the buffer, reports it, and Reload takes the project's text", async () => {
    let n = 0;
    const { s, disk } = setup({
      write: async () => {
        n++;
        throw new MosioError("E_REVISION_CONFLICT", "the working tree changed since the client's snapshot");
      },
    });
    s.sync();
    await s.open("scenes/a.html");
    s.edit("scenes/a.html", "<h1>mine</h1>");
    expect(await s.save("scenes/a.html")).toBe(false);
    expect(n).toBe(1);
    expect(s.state.failure).toMatchObject({ path: "scenes/a.html", code: "E_REVISION_CONFLICT", conflict: true });
    expect(s.state.buffers["scenes/a.html"]!.text).toBe("<h1>mine</h1>");
    disk["scenes/a.html"] = "<h1>theirs</h1>";
    await s.reload("scenes/a.html");
    expect(s.state.failure).toBeNull();
    expect(s.state.buffers["scenes/a.html"]!.text).toBe("<h1>theirs</h1>");
    expect(s.isDirty("scenes/a.html")).toBe(false);
  });

  it("a change to the same file outside the editor is a conflict found before writing", async () => {
    const { s, disk, log } = setup();
    s.sync();
    await s.open("scenes/a.html");
    s.edit("scenes/a.html", "<h1>mine</h1>");
    disk["scenes/a.html"] = "<h1>external</h1>";
    expect(await s.save("scenes/a.html")).toBe(false);
    expect(s.state.failure).toMatchObject({ code: "E_REVISION_CONFLICT", conflict: true });
    expect(log.some((l) => l.startsWith("write"))).toBe(false);
    expect(disk["scenes/a.html"]).toBe("<h1>external</h1>");
  });

  it("the write carries the tree token of the read it is based on", async () => {
    const seen: (string | null | undefined)[] = [];
    const { s } = setup({
      write: async (_p, _c, o) => {
        seen.push(o?.baseTree);
        return { changed: true, revision: { id: "abcdef123456" } };
      },
    });
    s.sync();
    await s.open("scenes/a.html");
    s.edit("scenes/a.html", "x");
    await s.save("scenes/a.html");
    expect(seen).toEqual(["t1"]);
  });

  it("never writes without a base: a failed read fails the save", async () => {
    const { s, disk, log } = setup();
    s.sync();
    await s.open("scenes/a.html");
    s.edit("scenes/a.html", "mine");
    delete disk["scenes/a.html"]; // removed from the project
    expect(await s.save("scenes/a.html")).toBe(false);
    expect(s.state.failure).toMatchObject({ code: "E_REVISION_CONFLICT", conflict: true });
    expect(log.some((l) => l.startsWith("write"))).toBe(false);
  });

  it("a non-conflict failure is reported with its code", async () => {
    const { s } = setup({ write: async () => Promise.reject(new MosioError("E_BAD_REQUEST", "nope")) });
    s.sync();
    await s.open("scenes/a.html");
    s.edit("scenes/a.html", "x");
    await s.save("scenes/a.html");
    expect(s.state.failure).toMatchObject({ code: "E_BAD_REQUEST", conflict: false });
    expect(s.isDirty("scenes/a.html")).toBe(true);
  });

  it("an external change updates clean buffers and leaves dirty ones alone", async () => {
    const { s, disk, setTree } = setup();
    s.sync();
    await s.open("scenes/a.html");
    await s.open("shared/x.css");
    s.edit("shared/x.css", "mine{}");
    disk["scenes/a.html"] = "<h1>agent</h1>";
    disk["shared/x.css"] = "agent{}";
    setTree("t9");
    await s.onProjectChanged();
    expect(s.state.buffers["scenes/a.html"]!.text).toBe("<h1>agent</h1>");
    expect(s.state.buffers["shared/x.css"]!.text).toBe("mine{}");
  });

  it("goto opens the problem's file and asks the editor to reveal the line", async () => {
    const { s } = setup();
    s.sync();
    await s.goto({ code: "W", severity: "warning", file: "shared/x.css", line: 1, scene: null, message: "m", fix: null });
    expect(s.state.active).toBe("shared/x.css");
    expect(s.state.reveal).toMatchObject({ file: "shared/x.css", line: 1 });
  });

  it("opening another project resets the session", async () => {
    let pid = "/p";
    const base = setup();
    const s = new CodeSession({ ...(base.s as unknown as { host: CodeHost }).host, projectId: () => pid });
    s.sync();
    await s.open("scenes/a.html");
    pid = "/q";
    s.sync();
    expect(s.state.tabs).toEqual([]);
    expect(s.state.projectId).toBe("/q");
  });
});
