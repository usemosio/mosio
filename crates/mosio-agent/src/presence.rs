//! Agent presence (`mosio.agent/1`): while `mosio mcp` runs, it keeps `<project>/.mosio/agents/<pid>.json` fresh so
//! Studio (or `mosio agent status`) can show that an external agent CLI is connected to the project.
//!
//! - one file per server process, so several agents on one project never overwrite each other;
//! - written atomically and without following links ([`crate::fsat::Root`], like the Studio's `focus.json`);
//! - refreshed every [`BEAT`] and on every tool call; removed on a clean exit. A crash leaves the file behind and
//!   readers treat a `last_seen` older than [`STALE_AFTER_S`] as gone; files stale for [`SWEEP_AFTER_S`] are cleaned
//!   up when the next server starts;
//! - `.mosio/` is outside every revision tree and cache key: presence never makes a project dirty.
//!
//! Nothing is written until the directory holds a `mosio.json`; the next beat or tool call starts the file then.
//! The file is best effort: a failed write never fails a tool call.

use crate::fsat::Root;
use serde_json::{Value, json};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const SCHEMA: &str = "mosio.agent/1";
pub const DIR: &str = ".mosio/agents";
/// Heartbeat period.
pub const BEAT: Duration = Duration::from_secs(10);
/// Readers treat an older `last_seen` as not connected.
pub const STALE_AFTER_S: u64 = 30;
/// Files this old (crashed servers) are removed when a server starts.
pub const SWEEP_AFTER_S: u64 = 3600;
const MAX_FILE: u64 = 16 * 1024;

fn wall_clock() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// A name taken from the client: printable, bounded, never empty.
fn clean(s: &str, max: usize) -> String {
    s.chars().filter(|c| !c.is_control()).take(max).collect::<String>().trim().to_string()
}

struct Inner {
    client: Option<String>,
    client_version: Option<String>,
    last_tool: Option<String>,
    started: u64,
    live: bool,
}

/// The heartbeat of one server process.
pub struct Presence {
    root: Option<Root>,
    pid: u32,
    now: Arc<dyn Fn() -> u64 + Send + Sync>,
    inner: Mutex<Inner>,
}

impl Presence {
    pub fn new(project: &Path) -> Presence {
        Self::with(project, std::process::id(), Arc::new(wall_clock))
    }

    /// A presence that writes nothing: the server started in a directory that is not a project.
    pub fn disabled() -> Presence {
        Presence {
            root: None,
            pid: std::process::id(),
            now: Arc::new(wall_clock),
            inner: Mutex::new(Inner { client: None, client_version: None, last_tool: None, started: 0, live: false }),
        }
    }

    /// With an explicit pid and clock (tests).
    pub fn with(project: &Path, pid: u32, now: Arc<dyn Fn() -> u64 + Send + Sync>) -> Presence {
        let started = now();
        Presence {
            root: Root::open(project).ok(),
            pid,
            now,
            inner: Mutex::new(Inner { client: None, client_version: None, last_tool: None, started, live: false }),
        }
    }

    fn rel(&self) -> String {
        format!("{DIR}/{}.json", self.pid)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn write(&self, i: &Inner) {
        let Some(root) = &self.root else { return };
        // only a project in use: a directory that is still empty must stay empty (a recipe or create_project fills it)
        if root.file_len("mosio.json").is_none() {
            return;
        }
        let mut doc = json!({ "schema": SCHEMA, "client": i.client.as_deref().unwrap_or("unknown"), "pid": self.pid,
            "started": i.started, "last_seen": (self.now)() });
        if let Some(v) = &i.client_version {
            doc["client_version"] = json!(v);
        }
        if let Some(t) = &i.last_tool {
            doc["last_tool"] = json!(t);
        }
        if let Ok(bytes) = serde_json::to_vec_pretty(&doc) {
            let _ = root.write(&self.rel(), &bytes);
        }
    }

    /// The MCP `initialize` arrived: record who the client is and start the file.
    pub fn connect(&self, client_info: &Value) {
        let mut i = self.lock();
        i.client = client_info.get("name").and_then(Value::as_str).map(|s| clean(s, 64)).filter(|s| !s.is_empty());
        i.client_version = client_info.get("version").and_then(Value::as_str).map(|s| clean(s, 64)).filter(|s| !s.is_empty());
        i.live = true;
        self.sweep();
        self.write(&i);
    }

    /// A tool call: refresh `last_seen` and record the tool's name.
    pub fn tool(&self, name: &str) {
        let mut i = self.lock();
        i.last_tool = Some(clean(name, 64));
        i.live = true;
        self.write(&i);
    }

    /// Periodic refresh. Does nothing before `initialize` and after `stop`.
    pub fn beat(&self) {
        let i = self.lock();
        if i.live {
            self.write(&i);
        }
    }

    /// Clean exit: remove the file.
    pub fn stop(&self) {
        let mut i = self.lock();
        i.live = false;
        if let Some(root) = &self.root {
            let _ = root.remove(&self.rel());
        }
    }

    /// Remove files left by crashed servers (stale for [`SWEEP_AFTER_S`]); never touches this process's file.
    fn sweep(&self) {
        let Some(root) = &self.root else { return };
        let Ok(entries) = root.read_dir(DIR) else { return };
        let now = (self.now)();
        for (name, ty) in entries {
            if !ty.is_file() || name == format!("{}.json", self.pid) {
                continue;
            }
            let rel = format!("{DIR}/{name}");
            let seen =
                root.read(&rel, MAX_FILE).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).and_then(|v| v["last_seen"].as_u64());
            if seen.is_none_or(|s| now.saturating_sub(s) > SWEEP_AFTER_S) {
                let _ = root.remove(&rel);
            }
        }
    }

    /// Keep the file fresh until the task is aborted or the process ends.
    pub fn spawn_heartbeat(self: &Arc<Self>) -> tokio::task::JoinHandle<()> {
        let p = self.clone();
        tokio::spawn(async move {
            let mut t = tokio::time::interval(BEAT);
            t.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            t.tick().await;
            loop {
                t.tick().await;
                p.beat();
            }
        })
    }
}

/// Removes the presence file when the server returns, also on an error path.
pub struct StopOnDrop(pub Arc<Presence>);

impl Drop for StopOnDrop {
    fn drop(&mut self) {
        self.0.stop();
    }
}

#[cfg(test)]
mod tests {
    #![expect(clippy::disallowed_methods, reason = "tests build fixtures in temp dirs")]
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn clock(t: &Arc<AtomicU64>) -> Arc<dyn Fn() -> u64 + Send + Sync> {
        let t = t.clone();
        Arc::new(move || t.load(Ordering::SeqCst))
    }

    fn project() -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("mosio.json"), "{}").unwrap();
        d
    }

    fn read(p: &Path, pid: u32) -> Option<Value> {
        std::fs::read(p.join(format!(".mosio/agents/{pid}.json"))).ok().and_then(|b| serde_json::from_slice(&b).ok())
    }

    #[test]
    fn lifecycle_start_tool_beat_stop() {
        let d = project();
        let t = Arc::new(AtomicU64::new(1_000));
        let p = Presence::with(d.path(), 11, clock(&t));
        p.beat();
        assert!(read(d.path(), 11).is_none(), "nothing before initialize");
        p.connect(&json!({ "name": "claude-code", "version": "2.1.0" }));
        let v = read(d.path(), 11).unwrap();
        assert_eq!(
            (v["schema"].as_str(), v["client"].as_str(), v["client_version"].as_str(), v["pid"].as_u64()),
            (Some(SCHEMA), Some("claude-code"), Some("2.1.0"), Some(11))
        );
        assert_eq!((v["started"].as_u64(), v["last_seen"].as_u64(), v["last_tool"].is_null()), (Some(1_000), Some(1_000), true));
        t.store(1_010, Ordering::SeqCst);
        p.beat();
        assert_eq!(read(d.path(), 11).unwrap()["last_seen"], 1_010);
        t.store(1_015, Ordering::SeqCst);
        p.tool("stills");
        let v = read(d.path(), 11).unwrap();
        assert_eq!((v["last_seen"].as_u64(), v["last_tool"].as_str(), v["started"].as_u64()), (Some(1_015), Some("stills"), Some(1_000)));
        p.stop();
        assert!(read(d.path(), 11).is_none(), "removed on a clean exit");
        p.beat();
        assert!(read(d.path(), 11).is_none(), "no beat after stop");
    }

    #[test]
    fn several_servers_keep_their_own_files_and_a_crash_is_swept_later() {
        let d = project();
        let t = Arc::new(AtomicU64::new(10_000));
        let a = Presence::with(d.path(), 1, clock(&t));
        a.connect(&json!({ "name": "codex" }));
        let crashed = Presence::with(d.path(), 2, clock(&t));
        crashed.connect(&json!({ "name": "cursor" }));
        t.store(10_000 + SWEEP_AFTER_S + 5, Ordering::SeqCst);
        a.beat();
        let b = Presence::with(d.path(), 3, clock(&t));
        b.connect(&json!({ "name": "claude-code\u{7}\n" }));
        assert!(read(d.path(), 1).is_some() && read(d.path(), 3).is_some());
        assert!(read(d.path(), 2).is_none(), "the crashed server's old file is swept");
        assert_eq!(read(d.path(), 3).unwrap()["client"], "claude-code");
        a.stop();
        assert!(read(d.path(), 1).is_none() && read(d.path(), 3).is_some(), "stopping one leaves the other");
    }

    #[test]
    fn an_empty_directory_stays_empty_until_it_is_a_project() {
        let d = tempfile::tempdir().unwrap();
        let p = Presence::with(d.path(), 6, Arc::new(|| 1));
        p.connect(&json!({ "name": "x" }));
        p.tool("create_project");
        assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 0);
        std::fs::write(d.path().join("mosio.json"), "{}").unwrap();
        p.beat();
        assert!(read(d.path(), 6).is_some(), "the next beat starts the file");
    }

    #[cfg(unix)] // plants a symlink or FIFO
    #[test]
    fn links_are_refused_and_failures_are_silent() {
        let d = project();
        let elsewhere = tempfile::tempdir().unwrap();
        // .mosio is a link out of the project
        std::os::unix::fs::symlink(elsewhere.path(), d.path().join(".mosio")).unwrap();
        let p = Presence::with(d.path(), 5, Arc::new(|| 1));
        p.connect(&json!({ "name": "x" }));
        p.tool("check");
        p.stop();
        assert_eq!(std::fs::read_dir(elsewhere.path()).unwrap().count(), 0, "nothing was written through the link");
        // the heartbeat file itself is a link
        std::fs::remove_file(d.path().join(".mosio")).unwrap();
        std::fs::create_dir_all(d.path().join(".mosio/agents")).unwrap();
        let victim = elsewhere.path().join("victim");
        std::fs::write(&victim, "keep").unwrap();
        std::os::unix::fs::symlink(&victim, d.path().join(".mosio/agents/5.json")).unwrap();
        p.connect(&json!({ "name": "x" }));
        assert_eq!(std::fs::read_to_string(&victim).unwrap(), "keep");
    }
}
