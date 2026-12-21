//! `LocalCoreEngine`: the RPC handlers behind the bridge (`packages/runtime/src/node/local-engine.ts`). Every operation is a
//! `mosio` command run as a child process of the host (see core.rs); the protocol shapes come from proto.rs. Spawning the
//! binary instead of calling its functions is the first step: it keeps the Core's own locking and error codes.
//!
//! Concurrency, as in the Node engine: reads take no lock; writes take one lock per project, and the client's base (HEAD
//! and working-tree token) is checked inside it; previews take a second lock per project tree.

mod caps;
mod files;
mod media;
mod notes;
mod preview;
mod read;
mod util;
mod write;

use super::core::Core;
use super::iface::{BridgeUrls, Emit, Engine, HandlerCtx, RpcError};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;
use util::{Locks, Res, p_str};

pub struct EngineOptions {
    pub core: Core,
    pub projects: Vec<PathBuf>,
    pub core_commit: Option<String>,
    pub timeout: Option<Duration>,
    pub work_dir: Option<PathBuf>,
    /// directories media.import may copy from (relative `source` paths)
    pub import_roots: Vec<PathBuf>,
    pub import_max_bytes: Option<u64>,
}

/// A background job (render, cutout): its public document and the flag that stops it.
pub struct Job {
    pub public: Arc<Mutex<Value>>,
    pub cancel: Arc<AtomicBool>,
}

pub struct LocalEngine {
    me: Weak<LocalEngine>,
    o: EngineOptions,
    urls: Arc<dyn BridgeUrls>,
    emit: Emit,
    dirs: Vec<PathBuf>,
    writes: Locks,
    captures: Locks,
    previews: Locks,
    capturing: Mutex<HashSet<String>>,
    tree_alias: Mutex<HashMap<String, String>>,
    jobs: Mutex<HashMap<String, Arc<Job>>>,
    rev_trees: Mutex<Vec<(String, PathBuf)>>,
    last_export: Mutex<HashMap<String, PathBuf>>,
    temps: Mutex<HashSet<PathBuf>>,
    proxies: Mutex<Vec<(String, PathBuf)>>,
    hash_cache: Mutex<HashMap<PathBuf, util::HashEntry>>,
    probe_cache: Mutex<HashMap<String, Value>>,
    stop: Arc<AtomicBool>,
}

pub fn new(o: EngineOptions, urls: Arc<dyn BridgeUrls>, emit: Emit) -> Arc<dyn Engine> {
    let dirs = o.projects.iter().map(|d| std::path::absolute(d).unwrap_or_else(|_| d.clone())).collect();
    Arc::new_cyclic(|me| LocalEngine {
        me: me.clone(),
        o,
        urls,
        emit,
        dirs,
        writes: Locks::default(),
        captures: Locks::default(),
        previews: Locks::default(),
        capturing: Mutex::default(),
        tree_alias: Mutex::default(),
        jobs: Mutex::default(),
        rev_trees: Mutex::default(),
        last_export: Mutex::default(),
        temps: Mutex::default(),
        proxies: Mutex::default(),
        hash_cache: Mutex::default(),
        probe_cache: Mutex::default(),
        stop: Arc::new(AtomicBool::new(false)),
    })
}

impl LocalEngine {
    /// the registered directory of a project id
    fn dir(&self, project_id: &str) -> Res<PathBuf> {
        let want = std::path::absolute(project_id).unwrap_or_else(|_| PathBuf::from(project_id));
        self.dirs
            .iter()
            .find(|d| **d == want)
            .cloned()
            .ok_or_else(|| RpcError::new("E_NOT_FOUND", format!("project {project_id} is not registered with this bridge")))
    }

    fn pdir(&self, p: &Value) -> Res<PathBuf> {
        self.dir(&p_str(p, "project_id")?)
    }

    fn timeout_ms(&self) -> u64 {
        self.o.timeout.map_or(15_000, |t| u64::try_from(t.as_millis()).unwrap_or(u64::MAX))
    }

    fn ttl(&self) -> Option<Duration> {
        Some(Duration::from_secs(600))
    }
}

impl Engine for LocalEngine {
    fn capabilities(&self) -> Value {
        caps::capabilities(self.o.core_commit.as_deref(), !self.o.import_roots.is_empty())
    }

    fn handle(&self, method: &str, p: Value, ctx: &HandlerCtx) -> Option<Result<Value, RpcError>> {
        self.dispatch(method, &p, ctx)
    }

    fn watch(&self, dir: &Path) {
        self.watch_dir(dir);
    }

    fn close(&self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Ok(jobs) = self.jobs.lock() {
            jobs.values().for_each(|j| j.cancel.store(true, Ordering::Relaxed));
        }
        // children of this engine's jobs stop through their cancel flags; the process-wide kill is the host's shutdown
        // (killing every child here would stop other projects' work)
        let temps: Vec<PathBuf> = self.temps.lock().map_or_default(|t| t.iter().cloned().collect());
        for t in temps {
            let _ = std::fs::remove_dir_all(t);
        }
    }
}

impl LocalEngine {
    /// method name -> handler. `None` = not a method of this engine
    fn dispatch(&self, method: &str, p: &Value, ctx: &HandlerCtx) -> Option<Res<Value>> {
        let r = match method {
            "project.list" => self.project_list(),
            "project.snapshot" => self.project_snapshot(p, ctx),
            "project.check" => self.project_check(p, ctx),
            "timeline.get" => self.timeline_get(p, ctx),
            "assets.list" => self.assets_list(p, ctx),
            m if m.starts_with("preview.") || m == "inspection.run" => return self.dispatch_preview(m, p, ctx),
            m if m.starts_with("revisions.") || m.starts_with("edit.") || m.starts_with("files.") => return self.dispatch_write(m, p, ctx),
            m if m.starts_with("notes.") => return self.dispatch_notes(m, p, ctx),
            m if m.starts_with("videos.") || m.starts_with("render.") || m.starts_with("times.") || m.starts_with("media.") => {
                return self.dispatch_media(m, p, ctx);
            }
            _ => return None,
        };
        Some(r)
    }
}
