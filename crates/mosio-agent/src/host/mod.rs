//! Agent Host: owns sessions, provider processes and turns for one project.
//!
//! One Mosio session = one journal + one workspace + (while active) one provider process with one ACP session.
//! The journal is Mosio's own history; the provider's session is used for resume/load when it advertises them,
//! otherwise a new agent session is started with a bounded transcript of the Mosio history.

use crate::acp::{self, AgentCaps, Attach, McpServer};
use crate::context::{Budget, VisualContext};
use crate::core::{Cancel, Core};
use crate::error::*;
use crate::jsonrpc::{Incoming, Peer, RpcError, Traffic};
use crate::permission::{self, Class, Policy, Rule};
use crate::provider::{self, ProviderSpec};
use crate::store::{self, Event, Journal, SessionMeta, SessionState};
use crate::tools::{self, Jobs, ToolCtx};
use crate::{log, proposals, redact};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{broadcast, oneshot};

mod conn;
mod decide;
mod sessions;

#[derive(Clone)]
pub struct HostConfig {
    /// Containment for providers and Core runs over agent data.
    pub jail: crate::jail::Mode,
    /// Extra egress authorities allowed for every provider (operator setting).
    pub egress_extra: Vec<String>,
    /// SIGTERM → SIGKILL grace for provider process groups.
    pub kill_grace: Duration,
    /// Approval window for Mosio tool calls; shorter than common MCP client tool timeouts (Codex: 60 s).
    pub tool_approval_ttl: Duration,
    pub project: PathBuf,
    pub core: Core,
    pub policy: Policy,
    pub budget: Budget,
    pub providers: Vec<ProviderSpec>,
    /// Base URL agents use to reach the host's MCP endpoint, e.g. http://127.0.0.1:7421
    pub mcp_base_url: String,
    pub request_timeout: Duration,
    pub turn_timeout: Duration,
    pub cancel_grace: Duration,
}

struct Conn {
    peer: Peer,
    caps: AgentCaps,
    agent_session: Mutex<String>,
    process: tokio::sync::Mutex<provider::Process>,
    /// Updates received while `session/load` replays history are not journaled again.
    suppress: AtomicBool,
    /// Incoming messages the pump has handled, and a wake-up for [`Conn::caught_up`].
    handled: std::sync::atomic::AtomicU64,
    handled_tick: tokio::sync::Notify,
}

impl Conn {
    /// Wait (bounded) until the pump has handled every message the agent sent before now: its last
    /// `session/update`s are journaled before the turn ends, never after `turn.ended`.
    async fn caught_up(&self, max: Duration) {
        let target = self.peer.queued();
        if !wait_handled(target, &self.handled, &self.handled_tick, max).await {
            log::warn(
                "turn.ended_before_drain",
                json!({ "queued": target, "handled": self.handled.load(Ordering::SeqCst), "note": "late updates are journaled after turn.ended" }),
            );
        }
    }
    fn agent_session(&self) -> String {
        lock(&self.agent_session).clone()
    }
}

struct ActiveTurn {
    id: String,
    cancel: Cancel,
}

struct PendingPermission {
    options: Value,
    tx: oneshot::Sender<Option<String>>,
}

pub struct Session {
    pub id: String,
    meta: Mutex<SessionMeta>,
    journal: Mutex<Journal>,
    tx: broadcast::Sender<Event>,
    conn: tokio::sync::Mutex<Option<Arc<Conn>>>,
    turn: Mutex<Option<ActiveTurn>>,
    perms: Mutex<HashMap<String, PendingPermission>>,
    context: Mutex<VisualContext>,
    tool_kinds: Mutex<HashMap<String, String>>,
    mcp_token: String,
    /// The next agent session must be primed with the Mosio transcript (fork, or provider without resume/load).
    needs_history: AtomicBool,
    /// What the user asked in the turn that is running (or ran last); recorded with the revisions it leads to.
    turn_prompt: Mutex<Vec<String>>,
}

pub struct Host {
    pub cfg: HostConfig,
    sessions: Mutex<HashMap<String, Arc<Session>>>,
    pub jobs: Jobs,
    /// Self reference for detached project transactions.
    me: std::sync::Weak<Host>,
    /// Project transactions (apply, revert, recovery) in flight; shutdown waits for them.
    txns: Arc<std::sync::atomic::AtomicUsize>,
    /// Interrupted applies are still being resolved: calls that read or change the project wait for it.
    recovering: AtomicBool,
}

/// Counts one in-flight project transaction for as long as it lives.
struct TxnGuard(Arc<std::sync::atomic::AtomicUsize>);

impl TxnGuard {
    fn new(c: &Arc<std::sync::atomic::AtomicUsize>) -> TxnGuard {
        c.fetch_add(1, Ordering::SeqCst);
        TxnGuard(c.clone())
    }
}

impl Drop for TxnGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Session {
    pub fn meta(&self) -> SessionMeta {
        lock(&self.meta).clone()
    }
    pub fn subscribe(&self) -> broadcast::Receiver<Event> {
        self.tx.subscribe()
    }
    pub fn events_since(&self, seq: u64) -> Vec<Event> {
        lock(&self.journal).since(seq)
    }
    pub fn protocol(&self, offset: usize, limit: usize) -> Vec<Value> {
        lock(&self.journal).protocol_since(offset, limit)
    }
    pub fn check_token(&self, t: &str) -> bool {
        constant_time_eq(t.as_bytes(), self.mcp_token.as_bytes())
    }
    pub fn workspace(&self) -> PathBuf {
        let m = lock(&self.meta);
        store::workspace_dir(&m.project, &m.id)
    }
    pub fn context(&self) -> VisualContext {
        lock(&self.context).clone()
    }

    fn emit(&self, turn: Option<&str>, kind: &str, data: Value) -> Option<Event> {
        self.emit_id(turn, kind, data, None)
    }

    fn emit_id(&self, turn: Option<&str>, kind: &str, data: Value, id: Option<String>) -> Option<Event> {
        let r = lock(&self.journal).append(&self.id, turn, kind, data, id);
        match r {
            Ok(Some(ev)) => {
                {
                    let mut m = lock(&self.meta);
                    m.last_seq = ev.seq;
                    m.updated_ms = ev.ts_ms;
                }
                let _ = self.tx.send(ev.clone());
                Some(ev)
            }
            Ok(None) => None,
            Err(e) => {
                log::error("journal.append", json!({ "session": self.id, "error": e }));
                None
            }
        }
    }

    fn set_state(&self, s: SessionState, reason: Option<&str>) {
        let changed = {
            let mut m = lock(&self.meta);
            let c = m.state != s;
            m.state = s;
            c
        };
        if changed {
            self.emit(self.turn_id().as_deref(), "session.state", json!({ "state": s, "reason": reason }));
        }
        let _ = store::save_meta(&self.meta());
    }

    fn turn_id(&self) -> Option<String> {
        lock(&self.turn).as_ref().map(|t| t.id.clone())
    }

    fn error(&self, e: &AgentError) {
        self.emit(self.turn_id().as_deref(), "error", serde_json::to_value(e).unwrap_or(Value::Null));
    }

    /// Bounded transcript of the Mosio history, used to prime a fresh agent session.
    fn transcript(&self, max_chars: usize) -> Option<String> {
        let evs = self.events_since(0);
        let mut turns: Vec<String> = Vec::new();
        let mut cur = String::new();
        for e in &evs {
            match e.kind.as_str() {
                "turn.started" => {
                    if !cur.is_empty() {
                        turns.push(std::mem::take(&mut cur));
                    }
                    cur = format!("User: {}\n", e.data.get("text").and_then(Value::as_str).unwrap_or(""));
                }
                "message.chunk" if e.data.get("role").and_then(Value::as_str) == Some("agent") => {
                    if !cur.contains("\nAgent: ") {
                        cur.push_str("\nAgent: ");
                    }
                    cur.push_str(e.data.get("text").and_then(Value::as_str).unwrap_or(""));
                }
                _ => {}
            }
        }
        if !cur.is_empty() {
            turns.push(cur);
        }
        if turns.is_empty() {
            return None;
        }
        let mut out = String::new();
        for t in turns.iter().rev() {
            if out.len() + t.len() > max_chars {
                break;
            }
            out = format!("{t}\n{out}");
        }
        Some(format!("[Earlier conversation in this Mosio session, for context]\n{out}[End of earlier conversation]\n"))
    }
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn new_id(prefix: &str) -> String {
    format!("{prefix}_{}", &uuid::Uuid::new_v4().simple().to_string()[..16])
}

/// Withdraws a pending approval when the future waiting on it is dropped.
struct PermGuard {
    s: Arc<Session>,
    rid: String,
    prev: SessionState,
    armed: bool,
}

impl Drop for PermGuard {
    fn drop(&mut self) {
        if !self.armed || lock(&self.s.perms).remove(&self.rid).is_none() {
            return;
        }
        let turn = self.s.turn_id();
        self.s.emit(turn.as_deref(), "permission.resolved", json!({ "request_id": self.rid, "outcome": "cancelled", "by": "client_gone" }));
        if self.s.meta().state == SessionState::AwaitingPermission {
            let back = if self.prev == SessionState::AwaitingPermission { SessionState::Running } else { self.prev };
            let back = if turn.is_none() && back == SessionState::Running { SessionState::Ready } else { back };
            self.s.set_state(back, Some("the tool call that asked for approval went away"));
        }
    }
}

/// ACP `auth_required` is JSON-RPC error -32000 (by code, never by message text).
/// Wait until `handled` reaches `target` (woken by `tick`), at most `max`. False when the pump did not catch up.
async fn wait_handled(target: u64, handled: &std::sync::atomic::AtomicU64, tick: &tokio::sync::Notify, max: Duration) -> bool {
    tokio::time::timeout(max, async {
        loop {
            let t = tick.notified();
            if handled.load(Ordering::SeqCst) >= target {
                return;
            }
            t.await;
        }
    })
    .await
    .is_ok()
}

/// Tool arguments as journaled: file content and edit text are replaced by their length (the journal is replayed to
/// every client and kept; the workspace file itself is the record).
fn journal_args(args: &Value) -> Value {
    let short = |t: &str| json!({ "bytes": t.len(), "blake3": blake3::hash(t.as_bytes()).to_hex()[..16].to_string() });
    let mut a = args.clone();
    if let Some(c) = a.get("content").and_then(Value::as_str).map(short) {
        a["content"] = c;
    }
    for e in a.get_mut("edits").and_then(Value::as_array_mut).into_iter().flatten() {
        for k in ["old_text", "new_text"] {
            if let Some(n) = e.get(k).and_then(Value::as_str).map(short) {
                e[k] = n;
            }
        }
    }
    a
}

fn is_auth_required(e: &AgentError) -> bool {
    e.details.as_ref().and_then(|d| d.get("rpc_code")).and_then(Value::as_i64) == Some(-32000)
}

fn mosio_options(class: Class) -> Value {
    let mut o = vec![json!({ "optionId": "allow_once", "name": "Allow once", "kind": "allow_once" })];
    if Policy::always_allowed(class) {
        o.push(json!({ "optionId": "allow_always", "name": "Always allow in this session", "kind": "allow_always" }));
    }
    o.push(json!({ "optionId": "reject_once", "name": "Deny", "kind": "reject_once" }));
    Value::Array(o)
}

fn tool_summary(name: &str, args: &Value) -> String {
    match name {
        "apply_project_patch" => {
            format!("Apply proposal {} to the project", args.get("proposal_id").and_then(Value::as_str).unwrap_or("?"))
        }
        "render_export" => format!(
            "Render and export ({}) the {}",
            args.get("preset").and_then(Value::as_str).unwrap_or("default"),
            args.get("target").and_then(Value::as_str).unwrap_or("workspace")
        ),
        "reply_review_note" | "note_reply" => format!(
            "Reply to review note {} (recorded as a revision of the project): {}",
            args.get("id").and_then(Value::as_str).unwrap_or("?"),
            args.get("text").and_then(Value::as_str).unwrap_or("").chars().take(200).collect::<String>()
        ),
        "resolve_review_note" | "note_resolve" => format!(
            "Mark review note {} {} at revision {}",
            args.get("id").and_then(Value::as_str).unwrap_or("?"),
            args.get("status").and_then(Value::as_str).unwrap_or("resolved"),
            args.get("revision").and_then(Value::as_str).unwrap_or("?")
        ),
        _ => name.replace('_', " "),
    }
}

fn tool_fields(u: &Value) -> Value {
    let mut d = serde_json::Map::new();
    for k in ["toolCallId", "title", "kind", "status", "content", "locations", "rawInput", "rawOutput", "name"] {
        if let Some(v) = u.get(k) {
            d.insert(k.into(), v.clone());
        }
    }
    Value::Object(d)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU64;

    #[tokio::test]
    async fn the_turn_waits_for_the_pump_and_a_stalled_pump_is_bounded() {
        let (handled, tick) = (Arc::new(AtomicU64::new(0)), Arc::new(tokio::sync::Notify::new()));
        let (h2, t2) = (handled.clone(), tick.clone());
        tokio::spawn(async move {
            for _ in 0..300 {
                tokio::task::yield_now().await;
                h2.fetch_add(1, Ordering::SeqCst);
                t2.notify_waiters();
            }
        });
        assert!(wait_handled(300, &handled, &tick, Duration::from_secs(5)).await, "a draining pump is waited for");
        assert_eq!(handled.load(Ordering::SeqCst), 300);
        // A pump that never catches up: the wait gives up after its bound instead of hanging the turn.
        let t0 = std::time::Instant::now();
        assert!(!wait_handled(301, &handled, &tick, Duration::from_millis(200)).await);
        assert!(t0.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn journaled_args_carry_no_file_content() {
        let a = journal_args(&json!({ "path": "a.html", "content": "secret", "edits": [{ "old_text": "x", "new_text": "yy" }] }));
        assert_eq!(a["content"]["bytes"], 6);
        assert_eq!(a["content"]["blake3"], blake3::hash(b"secret").to_hex()[..16].to_string());
        assert_eq!(a["edits"][0]["new_text"]["bytes"], 2);
        assert!(!a.to_string().contains("secret") && !a.to_string().contains("\"yy\""), "{a}");
    }
}
