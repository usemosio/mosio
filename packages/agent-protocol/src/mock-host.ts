/**
 * Deterministic in-browser Agent Host (same `AgentHost` contract as the real host). Used by the production
 * showcase when no host is running, and by component/browser tests. It emits the same event kinds the Rust host
 * emits for the corresponding real flows; it does not render anything or touch a project.
 *
 * Scenario by prompt keyword: `caption|safe zone|direct` → scene alternatives (Direct artboard);
 * `review|pakai opsi|apply` → revision proposal (Review); `storyboard|hero` → storyboard + asset choice
 * (Storyboard); `export|render` → permission request; `crash|error` → recoverable provider failure;
 * anything else → a short streamed answer with a plan.
 */

import type { AgentHost, ConnectionState, Subscription } from "./client.ts";
import { AgentHostError } from "./client.ts";
import { type AgentEvent, type ArtifactSummary, EVENT_SCHEMA, contextChips, type ProviderInfo, type Proposal, type SessionMeta, type VisualContext } from "./types.ts";

export interface MockHostOptions {
  /** Milliseconds between scripted steps (0 = as fast as possible, for tests). */
  stepMs?: number;
  /** Map project-relative media paths to URLs the page can load (bundled images). */
  media?: Record<string, string>;
  now?: () => number;
}

interface MockSession {
  meta: SessionMeta;
  events: AgentEvent[];
  listeners: Set<(e: AgentEvent) => void>;
  turn: string | null;
  cancelled: boolean;
  permission: Map<string, (opt: string | null) => void>;
}

export function createMockHost(opts: MockHostOptions = {}): AgentHost & { emitFor(sessionId: string, kind: string, data: Record<string, unknown>): void } {
  const stepMs = opts.stepMs ?? 140;
  const now = opts.now ?? (() => Date.now());
  const sessions = new Map<string, MockSession>();
  const proposals = new Map<string, Proposal>();
  const artifacts = new Map<string, ArtifactSummary>();
  let counter = 0;
  const nid = (p: string) => `${p}_${(++counter).toString(36).padStart(6, "0")}`;
  const sleep = (ms = stepMs) => new Promise<void>((r) => setTimeout(r, ms));

  const get = (id: string) => {
    const s = sessions.get(id);
    if (!s) throw new AgentHostError({ code: "E_UNKNOWN_SESSION", message: `no session ${id}`, retryable: false }, 404);
    return s;
  };

  function emit(s: MockSession, kind: string, data: Record<string, unknown>, turn: string | null = s.turn): AgentEvent {
    const e: AgentEvent = { schema: EVENT_SCHEMA, seq: s.events.length + 1, id: nid("ev"), session_id: s.meta.id, ts_ms: now(), turn_id: turn ?? undefined, kind, data };
    s.events.push(e);
    s.meta.last_seq = e.seq;
    s.meta.updated_ms = e.ts_ms;
    if (kind === "session.state") s.meta.state = data.state as SessionMeta["state"];
    s.listeners.forEach((l) => l(e));
    return e;
  }

  async function say(s: MockSession, text: string) {
    for (const w of text.match(/\S+\s*/g) ?? []) {
      if (s.cancelled) return false;
      emit(s, "message.chunk", { role: "agent", text: w });
      await sleep(Math.max(0, stepMs / 6));
    }
    return true;
  }

  async function tool(s: MockSession, name: string, kind: string, result: string) {
    const id = nid("call");
    emit(s, "tool.call", { toolCallId: id, title: `mosio · ${name}`, kind, status: "pending" });
    emit(s, "mosio.tool.started", { call_id: id + "_m", tool: name });
    await sleep();
    emit(s, "mosio.tool.finished", { call_id: id + "_m", tool: name, ok: true });
    emit(s, "tool.update", { toolCallId: id, status: "completed", content: [{ type: "content", content: { type: "text", text: result } }] });
  }

  function plan(s: MockSession, steps: string[], done: number) {
    emit(s, "plan", { entries: steps.map((c, i) => ({ content: c, priority: "medium", status: i < done ? "completed" : i === done ? "in_progress" : "pending" })) });
  }

  async function ask(s: MockSession, cls: string, key: string, details: Record<string, unknown>): Promise<string | null> {
    const rid = nid("perm");
    const options = [
      { optionId: "allow_once", name: "Allow once", kind: "allow_once" },
      ...(cls === "write_project" ? [] : [{ optionId: "allow_always", name: "Always allow in this session", kind: "allow_always" }]),
      { optionId: "reject_once", name: "Deny", kind: "reject_once" },
    ];
    emit(s, "session.state", { state: "awaiting_permission" });
    const requested = now();
    emit(s, "permission.requested", { request_id: rid, source: "mosio", class: cls, key, details, options, requested_at_ms: requested, expires_at_ms: requested + 45_000 });
    const choice = await new Promise<string | null>((resolve) => s.permission.set(rid, resolve));
    s.permission.delete(rid);
    emit(s, "session.state", { state: "running" });
    emit(s, "permission.resolved", { request_id: rid, outcome: choice?.startsWith("allow") ? "allowed" : choice ? "denied" : "cancelled", option_id: choice, by: "user" });
    return choice;
  }

  function artifact(s: MockSession, kind: ArtifactSummary["kind"], title: string, data: Record<string, unknown>): ArtifactSummary {
    const a: ArtifactSummary = { id: nid("art"), kind, schema: `mosio.artifact.${kind}/1`, title, session_id: s.meta.id, status: "proposed", approved_version: null, selected: null, version: 1, author: "agent", data, updated_ms: now() };
    artifacts.set(a.id, a);
    emit(s, "artifact.created", a as unknown as Record<string, unknown>);
    return a;
  }

  async function run(s: MockSession, text: string, ctx?: VisualContext) {
    const t = text.toLowerCase();
    const steps = ["Read the context", "Look at the frames", "Prepare options"];
    if (/crash|error/.test(t)) {
      await say(s, "Starting… ");
      emit(s, "provider.exited", { reason: "agent connection closed: stream closed", exit_code: 3, stderr_tail: [] });
      emit(s, "session.state", { state: "interrupted", reason: "the agent process exited during the turn" });
      emit(s, "error", { code: "E_PROVIDER_EXITED", message: "the agent process stopped during the turn", retryable: true, fix: "send the message again; the session resumes" });
      return "error";
    }
    if (/caption|safe zone|direct/.test(t)) {
      plan(s, steps, 0);
      await tool(s, "get_context", "read", JSON.stringify(ctx?.selection ?? {}).slice(0, 200));
      plan(s, steps, 1);
      await tool(s, "render_preview", "read", "8 stills · contact sheet");
      plan(s, steps, 2);
      if (!(await say(s, "Ada tiga cara yang aman. Pilih satu, nanti aku terapkan ke ketiga caption."))) return "cancelled";
      artifact(s, "scene_alternatives", "Caption placement", {
        question: "Where should the captions go?",
        options: [
          { id: "A", label: "Raise + 52 px", image: { uri: "previews/option-a.png" }, description: "Move all three captions up by 52 px" },
          { id: "B", label: "Above graphic", image: { uri: "previews/option-b.png" } },
          { id: "C", label: "Shrink graphic", image: { uri: "previews/option-c.png" } },
        ],
      });
      plan(s, steps, 3);
      return "end_turn";
    }
    if (/review|pakai opsi|apply/.test(t)) {
      const st = ["Apply option A", "Check frames", "Ask for review"];
      plan(s, st, 0);
      await tool(s, "propose_project_patch", "edit", "3 style changes");
      plan(s, st, 1);
      await tool(s, "inspect_frame", "read", "1 warning: caption-02 near graphic");
      if (!(await say(s, "Opsi A sudah aku siapkan sebagai usulan. Satu caption masih mepet grafik kompresor, cek dulu sebelum disetujui."))) return "cancelled";
      const p: Proposal = {
        id: nid("prop"),
        session_id: s.meta.id,
        title: "Raise captions into the safe zone",
        rationale: "Reels UI covers the bottom 320 px",
        status: "pending",
        base_revision: "a1b2c3d4e5f60718",
        digest: "b2c3d4e5f607182930a1b2c3d4e5f607182930a1b2c3d4e5f607182930a1b2",
        revision: "b2c3d4e5f6071829",
        changes: [
          { path: "scenes/kompresor.html", kind: "modified", base_digest: "x", new_digest: "y", code_changed: true, flags: [], residual: ["- top: 1480px", "+ top: 1400px"] },
          { path: "shared/brand.css", kind: "modified", base_digest: "c", new_digest: "d", code_changed: true, flags: ["remote URL"], residual: ["+ @font-face { src: url(https://fonts.example/x.woff2) }"] },
        ],
        diff: {
          changes: [1, 2, 3].map((n) => ({ file: "scenes/kompresor.html", kind: "element_changed", id: `caption-0${n}`, before: "top: 1480px", after: "top: 1400px" })),
        },
        scenes: ["kompresor"],
        conflicts: [],
        pre_apply_revision: null,
        applied_revision: null,
        created_ms: now(),
        updated_ms: now(),
      };
      proposals.set(p.id, p);
      emit(s, "proposal.created", p as unknown as Record<string, unknown>);
      plan(s, st, 3);
      return "end_turn";
    }
    if (/storyboard|hero/.test(t)) {
      const st = ["Read script and references", "Draft frames", "Pick hero shot"];
      plan(s, st, 0);
      await tool(s, "list_assets", "read", "12 assets");
      await tool(s, "get_project", "read", "6 beats · 1080×1920");
      plan(s, st, 1);
      if (!(await say(s, "Storyboard sudah siap untuk disetujui. Untuk beat 03 ada tiga pilihan hero shot."))) return "cancelled";
      artifact(s, "storyboard", "Storyboard approval", {
        frames: [
          { id: "b1", title: "Hook", description: "Close-up of the compressor, bold claim", duration_s: 2.5, on_screen: "AC rusak?", image: { uri: "previews/beat-1.png" } },
          { id: "b2", title: "Problem", description: "Sweaty living room, handheld", duration_s: 3, image: { uri: "previews/beat-2.png" } },
          { id: "b3", title: "Hero shot", description: "Technician arrives — pick a shot below", duration_s: 3, image: { uri: "previews/beat-3.png" } },
          { id: "b4", title: "Call to action", description: "Price, WhatsApp number, logo", duration_s: 2.5, on_screen: "Servis hari ini", image: { uri: "previews/beat-4.png" } },
        ],
      });
      plan(s, st, 2);
      artifact(s, "scene_alternatives", "Hero shot for beat 03", {
        question: "Which shot opens beat 03?",
        options: [
          { id: "cutaway", label: "Cutaway", image: { uri: "previews/hero-cutaway.png" } },
          { id: "close-up", label: "Close-up", image: { uri: "previews/hero-closeup.png" } },
          { id: "outdoor", label: "Outdoor unit", image: { uri: "previews/hero-outdoor.png" } },
        ],
      });
      plan(s, st, 3);
      return "end_turn";
    }
    if (/export|render/.test(t)) {
      await say(s, "The export needs your approval. ");
      const c = await ask(s, "render", "tool:render_export", { tool: "render_export", title: "Render export", summary: "Render and export (default) the project", args: { target: "project", preset: "default" } });
      if (c?.startsWith("allow")) {
        await tool(s, "render_export", "execute", '{"job_id":"job_mock","status":"running"}');
        await say(s, "Export started.");
      } else await say(s, "OK, I did not export.");
      return "end_turn";
    }
    plan(s, ["Understand the request", "Answer"], 0);
    await sleep();
    plan(s, ["Understand the request", "Answer"], 1);
    if (!(await say(s, "Sure — tell me which scene or element to change, or select it in the player and I will take it from there."))) return "cancelled";
    plan(s, ["Understand the request", "Answer"], 2);
    return "end_turn";
  }

  const host: AgentHost & { emitFor(sessionId: string, kind: string, data: Record<string, unknown>): void } = {
    kind: "mock",
    async providers(): Promise<ProviderInfo[]> {
      return [
        { id: "mock", name: "Mosio mock agent", license: "Mosio", auth: "none", notes: "In-browser deterministic host", test_only: true, available: true, credentials_present: [], credentials_required: false, unavailable_reason: null },
        { id: "claude", name: "Claude Agent (claude-agent-acp)", license: "Apache-2.0 adapter; proprietary SDK", auth: "ANTHROPIC_API_KEY", notes: "Needs the real host", test_only: false, available: false, credentials_present: [], credentials_required: true, unavailable_reason: "showcase runs without a host" },
        { id: "codex", name: "Codex (codex-acp)", license: "Apache-2.0", auth: "CODEX_API_KEY or OPENAI_API_KEY", notes: "Needs the real host", test_only: false, available: false, credentials_present: [], credentials_required: true, unavailable_reason: "showcase runs without a host" },
      ];
    },
    async listSessions() {
      return [...sessions.values()].map((s) => ({ ...s.meta })).sort((a, b) => b.updated_ms - a.updated_ms);
    },
    async createSession(provider: string, title?: string) {
      const id = nid("ses");
      const meta: SessionMeta = { id, project: "/demo/project", provider, title: title || "New session", created_ms: now(), updated_ms: now(), state: "idle", provider_session_id: null, base_revision: "a1b2c3d4e5f60718", forked_from: null, last_seq: 0 };
      const s: MockSession = { meta, events: [], listeners: new Set(), turn: null, cancelled: false, permission: new Map() };
      sessions.set(id, s);
      emit(s, "session.created", { provider, title: meta.title, base_revision: meta.base_revision });
      return { ...meta };
    },
    async getSession(id) {
      return { ...get(id).meta };
    },
    async forkSession(id, atSeq) {
      const src = get(id);
      const m = await host.createSession(src.meta.provider, `${src.meta.title} (fork)`);
      const dst = get(m.id);
      for (const e of src.events.filter((x) => x.seq <= (atSeq ?? src.meta.last_seq) && x.kind !== "session.created")) emit(dst, e.kind, e.data, e.turn_id ?? null);
      return { ...dst.meta };
    },
    async events(id, since = 0) {
      return get(id).events.filter((e) => e.seq > since);
    },
    subscribe(id, since, onEvent, onState?: (s: ConnectionState) => void): Subscription {
      const s = get(id);
      let last = since;
      const deliver = (e: AgentEvent) => {
        if (e.seq > last) {
          last = e.seq;
          onEvent(e);
        }
      };
      s.events.filter((e) => e.seq > since).forEach(deliver);
      s.listeners.add(deliver);
      onState?.("open");
      return {
        close() {
          s.listeners.delete(deliver);
          onState?.("closed");
        },
      };
    },
    async prompt(id, text, context) {
      const s = get(id);
      if (s.turn) throw new AgentHostError({ code: "E_TURN_ACTIVE", message: "a turn is already running", retryable: false }, 409);
      const turn = nid("turn");
      s.turn = turn;
      s.cancelled = false;
      emit(s, "turn.started", { text, context: contextChips(context) });
      emit(s, "session.state", { state: "running" });
      if (!s.meta.provider_session_id) {
        emit(s, "provider.ready", { provider: s.meta.provider, capabilities: { agent_name: "mosio-mock-agent", agent_title: "Mosio mock agent", agent_version: "0.0.0", load_session: true, resume: true } });
        s.meta.provider_session_id = `mock-${id}`;
        emit(s, "session.attached", { strategy: "new", agent_session: s.meta.provider_session_id });
      }
      void (async () => {
        await sleep();
        const stop = await run(s, text, context);
        const usage = stop === "end_turn" ? { used: 2400 + s.events.length * 10, size: 200000 } : null;
        if (usage) emit(s, "usage", usage);
        emit(s, "turn.ended", { stop_reason: s.cancelled ? "cancelled" : stop });
        s.turn = null;
        if (s.meta.state !== "interrupted") emit(s, "session.state", { state: "ready" }, turn);
      })();
      return { turn_id: turn };
    },
    async cancel(id) {
      const s = get(id);
      if (!s.turn) return false;
      s.cancelled = true;
      emit(s, "session.state", { state: "cancelling" });
      for (const [rid, resolve] of s.permission) {
        resolve(null);
        s.permission.delete(rid);
      }
      return true;
    },
    async setContext(id, context) {
      emit(get(id), "context.updated", { chips: contextChips(context) });
    },
    async answerPermission(id, rid, optionId) {
      const s = get(id);
      const r = s.permission.get(rid);
      if (!r) throw new AgentHostError({ code: "E_ALREADY_RESOLVED", message: "already answered", retryable: false }, 409);
      r(optionId);
    },
    async rebase(id) {
      const s = get(id);
      emit(s, "session.rebased", { base_revision: "c3d4e5f607182930" }, null);
      return "c3d4e5f607182930";
    },
    async decideProposal(pid, action, digest) {
      const p = proposals.get(pid);
      if (!p) throw new AgentHostError({ code: "E_NOT_FOUND", message: `no proposal ${pid}`, retryable: false }, 404);
      if (action === "approve" && digest !== p.digest) throw new AgentHostError({ code: "E_REVISION_CONFLICT", message: "not the content that was reviewed", retryable: false }, 409);
      const next: Proposal = { ...p, status: action === "approve" ? "applied" : action === "reject" ? "rejected" : "reverted", applied_revision: action === "approve" ? "d4e5f60718293a4b" : p.applied_revision, pre_apply_revision: action === "approve" ? p.base_revision : p.pre_apply_revision, updated_ms: now() };
      proposals.set(pid, next);
      emit(get(p.session_id), "proposal.updated", next as unknown as Record<string, unknown>, null);
      return next;
    },
    async editArtifact(aid, baseVersion, data) {
      const a = artifacts.get(aid);
      if (!a) throw new AgentHostError({ code: "E_NOT_FOUND", message: `no artifact ${aid}`, retryable: false }, 404);
      if (a.version !== baseVersion) throw new AgentHostError({ code: "E_STALE_VERSION", message: `artifact is at version ${a.version}`, retryable: false }, 409);
      const next: ArtifactSummary = { ...a, data, version: a.version + 1, author: "user", status: "proposed", updated_ms: now() };
      artifacts.set(aid, next);
      emit(get(a.session_id), "artifact.updated", next as unknown as Record<string, unknown>, null);
      return next;
    },
    async decideArtifact(aid, action, o = {}) {
      const a = artifacts.get(aid);
      if (!a) throw new AgentHostError({ code: "E_NOT_FOUND", message: `no artifact ${aid}`, retryable: false }, 404);
      const next: ArtifactSummary =
        action === "select" ? { ...a, selected: o.option ?? null, updated_ms: now() } : { ...a, status: action === "approve" ? "approved" : "rejected", approved_version: action === "approve" ? a.version : null, updated_ms: now() };
      artifacts.set(aid, next);
      emit(get(a.session_id), "artifact.updated", next as unknown as Record<string, unknown>, null);
      return next;
    },
    async protocol() {
      return [];
    },
    mediaUrl(path: string) {
      return opts.media?.[path] ?? "";
    },
    emitFor(sessionId, kind, data) {
      emit(get(sessionId), kind, data);
    },
  };
  return host;
}
