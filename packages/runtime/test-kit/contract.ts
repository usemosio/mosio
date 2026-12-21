/**
 * Host contract kit: one test suite for "where the project lives". It drives a host only through `connect()` →
 * `RuntimeAdapter` (the protocol envelope: reads, mutations with base_revision / idempotency, error codes, events)
 * and the host lifecycle (`info`, `open`), never through Node or Rust internals. LocalHost runs it in this repo
 * (mock and real Core); the cloud repo runs the same file against CloudHost (see ./README.md).
 *
 * The suite is capability driven: a method the host declares unsupported must answer `E_UNSUPPORTED`, and a section
 * for an unsupported feature is skipped, so a host passes by being honest, not by being complete.
 */
import { afterAll, beforeAll, describe, expect, it } from "vitest";
import { METHODS, MosioError, ProjectSnapshot, featureOf, type EngineEventData, type MethodName } from "@mosio/protocol";
import type { RuntimeAdapter } from "../src/adapter.ts";

/** what the kit needs of a Studio host (`StudioHost` from apps/studio satisfies it structurally) */
export interface ContractHost {
  readonly kind: string;
  readonly lifecycle: {
    info(): Promise<unknown>;
    open(dir: string, confirmOutside?: boolean): Promise<ContractProject>;
  };
  connect(p: ContractProject): RuntimeAdapter;
}

/** an opened project (`OpenedProject` structurally): `projectId` is the id every RPC carries */
export interface ContractProject {
  projectId: string;
  name: string;
}

/** facts about the fixture project the suite edits (the same tree on every host) */
export interface ContractFixture {
  /** an element with plain editable text, and its text in the fixture */
  text: { element_id: string; original: string };
  /** an element id that does not exist */
  missing_element_id: string;
  /** a project id the host does not know */
  unknown_project_id: string;
  /** a path outside the project: lifecycle `open` must refuse it with a code (omit when the host has no folders) */
  bad_open_dir?: string;
}

export interface ContractEnv {
  host: ContractHost;
  project: ContractProject;
  fixture: ContractFixture;
  /** put the fixture back to its first state (called once after the suite) */
  reset?(): Promise<void>;
  /** stop everything the factory started */
  close?(): Promise<void>;
}

export type MakeHostEnv = () => Promise<ContractEnv>;

export interface ContractOptions {
  /** per-test timeout, ms (real Core and a network host are slower than the mock) */
  timeoutMs?: number;
  /** strings that must never appear in an error message or fix (host directories, internal URLs) */
  hostPaths?: string[];
}

/** the rejection of a call as {code, message, fix}: protocol errors and host lifecycle errors both carry a `code` */
const reject = async (p: Promise<unknown>) => {
  try {
    await p;
  } catch (e) {
    const code = (e as { code?: unknown })?.code;
    if (typeof code === "string") return { code, message: String((e as Error).message), fix: (e as { fix?: string }).fix };
    return MosioError.from(e);
  }
  throw new Error("expected the call to be rejected");
};

export function runHostContract(name: string, make: MakeHostEnv, o: ContractOptions = {}) {
  const T = o.timeoutMs ?? 120_000;
  describe(`host contract: ${name}`, () => {
    let env: ContractEnv;
    let rt: RuntimeAdapter;
    let pid: string;
    const events: { e: EngineEventData; seq: number }[] = [];
    const text = () => env.fixture.text;
    const textNow = async () => (await rt.call("edit.text_runs", { project_id: pid, element_id: text().element_id })).text;

    beforeAll(async () => {
      env = await make();
      pid = env.project.projectId;
      rt = env.host.connect(env.project);
      rt.subscribe((e, seq) => events.push({ e, seq }));
      await rt.connect();
    }, T);
    afterAll(async () => {
      await env?.reset?.();
      await rt?.close();
      await env?.close?.();
    }, T);

    describe("session and capabilities", () => {
      it("negotiates a session and declares capabilities", () => {
        const c = rt.capabilities!;
        expect(c.protocol_version).toBeGreaterThan(0);
        expect(c.runtime.kind).toBeTruthy();
        expect(rt.state).toBe("open");
        expect(rt.supports("project.snapshot")).toBe(true);
      });
      it("answers E_UNSUPPORTED for every method whose feature is declared unsupported", async () => {
        let n = 0;
        for (const m of Object.keys(METHODS) as MethodName[]) {
          const feature = featureOf(m, { project_id: pid });
          if (!feature || rt.supports(feature)) continue;
          n++;
          const err = await reject(rt.call(m, { project_id: pid } as never));
          expect(err.code, `${m} (${feature})`).toBe("E_UNSUPPORTED");
        }
        expect(n).toBeGreaterThanOrEqual(0);
      }, T);
    });

    describe("reads", () => {
      it("project.snapshot is a valid snapshot of the fixture", async () => {
        const s = await rt.call("project.snapshot", { project_id: pid });
        expect(ProjectSnapshot.safeParse(s).success).toBe(true);
        expect(s.scenes.length).toBeGreaterThan(0);
        expect(s.composition.total_frames).toBeGreaterThan(0);
        expect(s.seq).toBeGreaterThanOrEqual(0);
      }, T);
      it("timeline.get and assets.list agree with the snapshot", async () => {
        const s = await rt.call("project.snapshot", { project_id: pid });
        const t = await rt.call("timeline.get", { project_id: pid });
        expect(t.total_frames).toBe(s.composition.total_frames);
        const a = await rt.call("assets.list", { project_id: pid });
        expect(a.map((x) => x.path).sort()).toEqual(s.assets.map((x) => x.path).sort());
      }, T);
      it("revisions.log has at most one head", async () => {
        const log = await rt.call("revisions.log", { project_id: pid });
        expect(log.filter((r) => r.head).length).toBeLessThanOrEqual(1);
      }, T);
      it("project.check returns structured findings", async () => {
        const r = await rt.call("project.check", { project_id: pid });
        expect(typeof r.ok).toBe("boolean");
        expect(Array.isArray(r.findings)).toBe(true);
      }, T);
      it("edit.text_runs reads the fixture text", async () => {
        expect(await textNow()).toBe(text().original);
      }, T);
    });

    describe("errors", () => {
      it("an unknown project answers E_NOT_FOUND", async () => {
        const err = await reject(rt.call("project.snapshot", { project_id: env.fixture.unknown_project_id }));
        expect(err.code).toBe("E_NOT_FOUND");
      }, T);
      it("malformed params answer E_BAD_REQUEST before anything runs", async () => {
        const err = await reject(rt.call("project.snapshot", {} as never));
        expect(err.code).toBe("E_BAD_REQUEST");
      }, T);
      it("an unknown element is refused with a stable code and no write", async () => {
        const before = await rt.call("project.snapshot", { project_id: pid });
        const err = await reject(rt.call("edit.text", { project_id: pid, element_id: env.fixture.missing_element_id, text: "x" }));
        expect(err.code).toMatch(/^E_[A-Z0-9_]+$/);
        const after = await rt.call("project.snapshot", { project_id: pid });
        expect(after.tree ?? null).toBe(before.tree ?? null);
        expect(after.revision_id).toBe(before.revision_id);
      }, T);
      it("messages carry a code and leak no host paths", async () => {
        const err = await reject(rt.call("edit.text", { project_id: pid, element_id: env.fixture.missing_element_id, text: "x" }));
        expect(err.code).toBeTruthy();
        for (const p of o.hostPaths ?? []) {
          expect(err.message).not.toContain(p);
          expect(err.fix ?? "").not.toContain(p);
        }
      }, T);
    });

    describe("mutations: base_revision, base_tree, idempotency", () => {
      const rev: Record<string, string> = {};
      it("commit creates a revision that becomes head", async () => {
        const a = await rt.call("revisions.commit", { project_id: pid, message: "contract: base" });
        rev.base = a.id;
        const log = await rt.call("revisions.log", { project_id: pid });
        expect(log.find((r) => r.head)?.id).toBe(a.id);
      }, T);

      it("an edit on the current base succeeds and moves the tree", async () => {
        const s0 = await rt.call("project.snapshot", { project_id: pid });
        const r = await rt.call("edit.text", { project_id: pid, element_id: text().element_id, text: "Contract one" }, { baseRevision: s0.revision_id, baseTree: s0.tree ?? null });
        expect(r.affected_scenes.length).toBeGreaterThan(0);
        expect(r.files.length).toBeGreaterThan(0);
        expect(await textNow()).toBe("Contract one");
        const s1 = await rt.call("project.snapshot", { project_id: pid });
        if (s0.tree && s1.tree) expect(s1.tree).not.toBe(s0.tree);
        const c = await rt.call("revisions.commit", { project_id: pid, message: "contract: one" });
        expect(c.parent).toBe(rev.base);
        rev.one = c.id;
      }, T);

      it("a stale base_revision answers E_REVISION_CONFLICT and writes nothing", async () => {
        const err = await reject(rt.call("edit.text", { project_id: pid, element_id: text().element_id, text: "Contract stale" }, { baseRevision: rev.base }));
        expect(err.code).toBe("E_REVISION_CONFLICT");
        expect(await textNow()).toBe("Contract one");
      }, T);

      it("a stale base_tree answers E_REVISION_CONFLICT (hosts with conflict detection)", async (ctx) => {
        if (!rt.supports("mutations.conflict_detection")) return ctx.skip();
        const err = await reject(rt.call("edit.text", { project_id: pid, element_id: text().element_id, text: "Contract stale tree" }, { baseTree: "t1:stale-token-0000" }));
        expect(err.code).toBe("E_REVISION_CONFLICT");
        expect(await textNow()).toBe("Contract one");
      }, T);

      it("the same idempotency key replays the first outcome instead of applying twice", async () => {
        const key = `contract-edit-${Date.now()}`;
        const p = { project_id: pid, element_id: text().element_id, text: "Contract two" };
        const a = await rt.call("edit.text", p, { idempotencyKey: key });
        const b = await rt.call("edit.text", p, { idempotencyKey: key });
        expect(b).toEqual(a);
        // the key is bound to its mutation: another payload under it is refused
        const err = await reject(rt.call("edit.text", { ...p, text: "Contract other" }, { idempotencyKey: key }));
        expect(err.code).toBe("E_BAD_REQUEST");
        expect(await textNow()).toBe("Contract two");
        const ck = `contract-commit-${Date.now()}`;
        const before = (await rt.call("revisions.log", { project_id: pid })).length;
        const c1 = await rt.call("revisions.commit", { project_id: pid, message: "contract: two" }, { idempotencyKey: ck });
        const c2 = await rt.call("revisions.commit", { project_id: pid, message: "contract: two" }, { idempotencyKey: ck });
        expect(c2.id).toBe(c1.id);
        expect((await rt.call("revisions.log", { project_id: pid })).length).toBe(before + 1);
        rev.two = c1.id;
      }, T);

      it("revisions.diff names the edited scene", async () => {
        const d = await rt.call("revisions.diff", { project_id: pid, from: rev.base!, to: rev.two! });
        expect(d.affected_scenes.length).toBeGreaterThan(0);
      }, T);

      it("rollback is a new head revision holding the old content", async () => {
        const back = await rt.call("revisions.rollback", { project_id: pid, revision_id: rev.base! });
        expect(back.id).not.toBe(rev.base);
        expect(back.head).toBe(true);
        expect(await textNow()).toBe(text().original);
      }, T);

      it("a stale base_revision on rollback is refused too", async () => {
        const err = await reject(rt.call("revisions.rollback", { project_id: pid, revision_id: rev.base! }, { baseRevision: rev.one }));
        expect(err.code).toBe("E_REVISION_CONFLICT");
      }, T);
    });

    describe("files", () => {
      it("files.list / files.read / files.write honour base_revision", async (ctx) => {
        if (!rt.supports("files.write")) return ctx.skip();
        const list = await rt.call("files.list", { project_id: pid });
        const f = list.files.find((x) => x.path.startsWith("scenes/") && x.path.endsWith(".html"));
        expect(f, "a scene file").toBeTruthy();
        const read = await rt.call("files.read", { project_id: pid, path: f!.path });
        expect(read.content.length).toBeGreaterThan(0);
        const log = await rt.call("revisions.log", { project_id: pid });
        const stale = log.find((r) => !r.head)!.id;
        const err = await reject(rt.call("files.write", { project_id: pid, path: f!.path, content: read.content + "\n<!-- stale -->\n" }, { baseRevision: stale, baseTree: read.tree }));
        expect(err.code).toBe("E_REVISION_CONFLICT");
        expect((await rt.call("files.read", { project_id: pid, path: f!.path })).content).toBe(read.content);
        const w = await rt.call("files.write", { project_id: pid, path: f!.path, content: read.content + "\n<!-- contract -->\n", message: "contract: file" }, { baseTree: read.tree });
        expect(w.changed).toBe(true);
        await rt.call("files.write", { project_id: pid, path: f!.path, content: read.content, message: "contract: file back" }, { baseTree: w.tree });
      }, T);
    });

    describe("events", () => {
      it("delivers project.changed and revision.created, with increasing seq", async () => {
        // a file change reaches subscribers as project.changed (hosts may debounce it)
        await rt.call("edit.text", { project_id: pid, element_id: text().element_id, text: "Contract events" });
        for (let i = 0; i < 100 && !events.some((x) => x.e.type === "project.changed"); i++) await new Promise((r) => setTimeout(r, 100));
        await rt.call("edit.text", { project_id: pid, element_id: text().element_id, text: text().original });
        const types = events.map((x) => x.e.type);
        expect(types).toContain("project.changed");
        expect(types).toContain("revision.created");
        const seqs = events.map((x) => x.seq);
        expect(seqs).toEqual([...seqs].sort((a, b) => a - b));
        expect(new Set(seqs).size).toBe(seqs.length);
      });
    });

    describe("host lifecycle", () => {
      it("info answers the host's templates, recents and open projects", async () => {
        const info = (await env.host.lifecycle.info()) as { templates?: unknown; recents?: unknown; open?: { projectId: string }[] };
        expect(Array.isArray(info.templates)).toBe(true);
        expect(Array.isArray(info.recents)).toBe(true);
        expect(info.open?.some((p) => p.projectId === pid)).toBe(true);
      }, T);
      it("open refuses a bad directory with a code", async (ctx) => {
        if (!env.fixture.bad_open_dir) return ctx.skip();
        const err = await reject(env.host.lifecycle.open(env.fixture.bad_open_dir));
        expect(err.code).toMatch(/^E_[A-Z0-9_]+$/);
      }, T);
      it("open of the same project returns the same project id", async () => {
        const again = await env.host.lifecycle.open(env.project.projectId);
        expect(again.projectId).toBe(pid);
      }, T);
    });
  });
}
