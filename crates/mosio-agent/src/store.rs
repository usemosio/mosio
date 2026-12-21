//! Session Store and Event Journal (Mosio-side persistence, independent of what the provider can persist).
//!
//! All agent state lives in a host-owned state directory **outside the project**, never under a path
//! an agent process can reach (providers run jailed with only their workspace and private HOME writable):
//! ```text
//! $MOSIO_AGENT_STATE | $XDG_STATE_HOME/mosio/agent | ~/.local/state/mosio/agent
//!   projects/<blake3(project path)[..16]>/
//!     project.json                    which project this state belongs to
//!     sessions/<sid>/meta.json        session metadata (atomically replaced)
//!     sessions/<sid>/events.jsonl     append-only journal of `mosio.agent.event/1` records
//!     sessions/<sid>/protocol.jsonl   redacted raw ACP traffic (protocol inspector)
//!     sessions/<sid>/base.json        host snapshot of the project tree the workspace was synced from
//!     workspaces/<sid>/               the agent's working copy (the only agent-writable project data)
//!     homes/<sid>/                    the agent's private HOME (no user config, no credentials files)
//!     run/<sid>/                      unix sockets bridging the jail to MCP and the egress proxy
//!     blobs/<aa>/<blake3>             host content store (proposal snapshots, base files)
//!     proposals/<pid>/proposal.json   proposals (bytes in blobs/, bound by digest)
//!     artifacts/, audit.jsonl
//! ```
//! Events carry a per-session monotonic `seq` (ordering, replay with `since`) and a unique `id` (deduplication).
#![expect(
    clippy::disallowed_methods,
    reason = "host-owned state dir: paths are built from the project id and host-generated ids, never from agent input"
)]

use crate::error::{AResult, AgentError, E_UNKNOWN_SESSION};
use crate::redact;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::io::Write;
use std::path::{Path, PathBuf};

pub const EVENT_SCHEMA: &str = "mosio.agent.event/1";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Event {
    pub schema: String,
    pub seq: u64,
    pub id: String,
    pub session_id: String,
    pub ts_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub turn_id: Option<String>,
    pub kind: String,
    pub data: Value,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SessionState {
    /// No provider process; the next prompt starts (or resumes) one.
    Idle,
    Starting,
    Ready,
    Running,
    AwaitingPermission,
    Cancelling,
    /// The host or provider stopped during a turn; recoverable by prompting again.
    Interrupted,
    Failed,
    Closed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionMeta {
    pub id: String,
    pub project: PathBuf,
    pub provider: String,
    pub title: String,
    pub created_ms: u64,
    pub updated_ms: u64,
    pub state: SessionState,
    /// Agent-side session id (from `session/new`); used for `session/resume` or `session/load` when advertised.
    pub provider_session_id: Option<String>,
    /// Core revision id of the workspace state proposals are diffed against.
    pub base_revision: Option<String>,
    pub forked_from: Option<ForkRef>,
    /// Client message ids already accepted (idempotent prompts).
    #[serde(default)]
    pub client_msg_ids: Vec<String>,
    /// Permission grants made with an "always" option, scoped to this session: tool/kind keys.
    #[serde(default)]
    pub always_allow: Vec<String>,
    #[serde(default)]
    pub always_deny: Vec<String>,
    pub last_seq: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ForkRef {
    pub session_id: String,
    pub at_seq: u64,
}

pub fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

#[cfg(test)]
static TEST_STATE: std::sync::LazyLock<tempfile::TempDir> = std::sync::LazyLock::new(|| tempfile::tempdir().expect("tempdir"));

/// Root of all agent state, outside every project.
#[cfg(not(test))]
pub fn state_root() -> PathBuf {
    if let Some(p) = std::env::var_os("MOSIO_AGENT_STATE") {
        return PathBuf::from(p);
    }
    let base = std::env::var_os("XDG_STATE_HOME").map(PathBuf::from).unwrap_or_else(|| {
        std::env::var_os("HOME")
            .map(PathBuf::from)
            .or_else(std::env::home_dir)
            .unwrap_or_else(|| PathBuf::from("/tmp"))
            .join(".local/state")
    });
    base.join("mosio/agent")
}

/// Unit tests never touch the developer's state directory.
#[cfg(test)]
pub fn state_root() -> PathBuf {
    TEST_STATE.path().to_path_buf()
}

/// Host-owned state directory of one project (created 0700).
pub fn agent_dir(project: &Path) -> PathBuf {
    let id = blake3::hash(project.to_string_lossy().as_bytes()).to_hex()[..16].to_string();
    let d = state_root().join("projects").join(id);
    if !d.is_dir() {
        let _ = mkdir_private(&d);
        let _ = std::fs::write(d.join("project.json"), serde_json::to_vec(&json!({ "project": project })).unwrap_or_default());
    }
    d
}

pub fn mkdir_private(d: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(d)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(d, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

pub fn session_dir(project: &Path, sid: &str) -> PathBuf {
    agent_dir(project).join("sessions").join(sid)
}

pub fn workspace_dir(project: &Path, sid: &str) -> PathBuf {
    agent_dir(project).join("workspaces").join(sid)
}

pub fn home_dir(project: &Path, sid: &str) -> PathBuf {
    agent_dir(project).join("homes").join(sid)
}

pub fn run_dir(project: &Path, sid: &str) -> PathBuf {
    agent_dir(project).join("run").join(sid)
}

/// Host-owned output of preview tools for one session; copied into the workspace afterwards.
pub fn previews_dir(project: &Path, sid: &str) -> PathBuf {
    agent_dir(project).join("previews").join(sid)
}

pub fn blobs_dir(project: &Path) -> PathBuf {
    agent_dir(project).join("blobs")
}

/// Session ids are generated by the host; anything else coming from a URL is rejected before touching the disk.
pub fn valid_id(s: &str) -> bool {
    !s.is_empty() && s.len() <= 64 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    // Unique temp name per call (concurrent writers in one process must not share it).
    let tmp = path.with_file_name(format!(
        ".tmp-{}-{}",
        path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        uuid::Uuid::new_v4().simple()
    ));
    {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    std::fs::rename(tmp, path)
}

/// Rename within the host state dir (both paths host-owned).
pub fn rename_private(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::rename(from, to)
}

pub fn save_meta(m: &SessionMeta) -> AResult<()> {
    let d = session_dir(&m.project, &m.id);
    std::fs::create_dir_all(&d)?;
    write_atomic(&d.join("meta.json"), &serde_json::to_vec_pretty(m)?)?;
    Ok(())
}

pub fn load_meta(project: &Path, sid: &str) -> AResult<SessionMeta> {
    if !valid_id(sid) {
        return Err(AgentError::new(E_UNKNOWN_SESSION, "invalid session id"));
    }
    let p = session_dir(project, sid).join("meta.json");
    let b = std::fs::read(&p).map_err(|_| AgentError::new(E_UNKNOWN_SESSION, format!("no session {sid}")))?;
    Ok(serde_json::from_slice(&b)?)
}

pub fn list_sessions(project: &Path) -> Vec<SessionMeta> {
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(agent_dir(project).join("sessions")) {
        for e in rd.flatten() {
            let id = e.file_name().to_string_lossy().into_owned();
            if let Ok(m) = load_meta(project, &id) {
                out.push(m);
            }
        }
    }
    out.sort_by_key(|m| std::cmp::Reverse(m.updated_ms));
    out
}

/// Append-only journal for one session.
pub struct Journal {
    path: PathBuf,
    proto_path: PathBuf,
    file: std::fs::File,
    pub last_seq: u64,
    seen: HashSet<String>,
}

impl Journal {
    pub fn open(project: &Path, sid: &str) -> AResult<Journal> {
        let d = session_dir(project, sid);
        std::fs::create_dir_all(&d)?;
        let path = d.join("events.jsonl");
        let mut last_seq = 0;
        let mut seen = HashSet::new();
        for e in read_events(&path, 0) {
            last_seq = last_seq.max(e.seq);
            seen.insert(e.id);
        }
        let mut file = std::fs::OpenOptions::new().create(true).append(true).open(&path)?;
        // Terminate a torn last line so the next record starts on its own line.
        if std::fs::read(&path).map(|b| b.last().is_some_and(|&c| c != b'\n')).unwrap_or(false) {
            file.write_all(b"\n")?;
        }
        Ok(Journal { path, proto_path: d.join("protocol.jsonl"), file, last_seq, seen })
    }

    /// Append an event. Data is redacted before it is persisted or broadcast. Returns `None` for a duplicate id.
    pub fn append(&mut self, sid: &str, turn_id: Option<&str>, kind: &str, data: Value, id: Option<String>) -> AResult<Option<Event>> {
        let id = id.unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        if !self.seen.insert(id.clone()) {
            return Ok(None);
        }
        self.last_seq += 1;
        let ev = Event {
            schema: EVENT_SCHEMA.into(),
            seq: self.last_seq,
            id,
            session_id: sid.into(),
            ts_ms: now_ms(),
            turn_id: turn_id.map(str::to_string),
            kind: kind.into(),
            data: redact::json(&data),
        };
        let mut line = serde_json::to_vec(&ev)?;
        line.push(b'\n');
        self.file.write_all(&line)?;
        self.file.flush()?;
        Ok(Some(ev))
    }

    pub fn since(&self, seq: u64) -> Vec<Event> {
        read_events(&self.path, seq)
    }

    pub fn protocol(&self, outbound: bool, msg: &Value) {
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&self.proto_path) {
            let rec = json!({ "ts_ms": now_ms(), "dir": if outbound { "out" } else { "in" }, "msg": redact::json(msg) });
            let _ = writeln!(f, "{rec}");
        }
    }

    pub fn protocol_since(&self, offset: usize, limit: usize) -> Vec<Value> {
        std::fs::read_to_string(&self.proto_path)
            .unwrap_or_default()
            .lines()
            .skip(offset)
            .take(limit)
            .filter_map(|l| serde_json::from_str(l).ok())
            .collect()
    }
}

/// Events with `seq > since`, in order. A torn last line (crash during append) is skipped, not fatal.
pub fn read_events(path: &Path, since: u64) -> Vec<Event> {
    let mut v: Vec<Event> = std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str::<Event>(l).ok())
        .filter(|e| e.seq > since)
        .collect();
    v.sort_by_key(|e| e.seq);
    v.dedup_by(|a, b| a.id == b.id);
    v
}

pub fn audit(project: &Path, kind: &str, data: Value) {
    let d = agent_dir(project);
    let _ = std::fs::create_dir_all(&d);
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(d.join("audit.jsonl")) {
        let _ = writeln!(f, "{}", json!({ "ts_ms": now_ms(), "kind": kind, "data": redact::json(&data) }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn journal_orders_dedups_and_replays() {
        let t = tempfile::tempdir().unwrap();
        let mut j = Journal::open(t.path(), "s1").unwrap();
        j.append("s1", None, "a", json!({}), Some("x".into())).unwrap().unwrap();
        assert!(j.append("s1", None, "a", json!({}), Some("x".into())).unwrap().is_none());
        j.append("s1", Some("t"), "b", json!({"k": "sk-ant-aaaaaaaaaaaaaaaaaaaaaaaa"}), None).unwrap();
        let all = j.since(0);
        assert_eq!(all.iter().map(|e| e.seq).collect::<Vec<_>>(), vec![1, 2]);
        assert_eq!(all[1].data["k"], redact::MASK);
        assert_eq!(j.since(1).len(), 1);
        // reopen continues the sequence and remembers ids
        drop(j);
        let mut j = Journal::open(t.path(), "s1").unwrap();
        assert_eq!(j.last_seq, 2);
        assert!(j.append("s1", None, "a", json!({}), Some("x".into())).unwrap().is_none());
        assert_eq!(j.append("s1", None, "c", json!({}), None).unwrap().unwrap().seq, 3);
    }

    #[test]
    fn torn_last_line_is_ignored() {
        let t = tempfile::tempdir().unwrap();
        let mut j = Journal::open(t.path(), "s").unwrap();
        j.append("s", None, "a", json!({}), None).unwrap();
        let p = session_dir(t.path(), "s").join("events.jsonl");
        let mut f = std::fs::OpenOptions::new().append(true).open(&p).unwrap();
        f.write_all(b"{\"schema\":\"mosio.agent.ev").unwrap();
        assert_eq!(read_events(&p, 0).len(), 1);
    }

    #[test]
    fn rejects_path_like_ids() {
        assert!(!valid_id("../x"));
        assert!(!valid_id(""));
        assert!(valid_id("ses_0b9a-x"));
    }
}
