//! Shared pieces of the engine: parameter access, per-key locks, running the Core, temp dirs, the base checks and the
//! working-tree token.

use super::LocalEngine;
use crate::studio_host::core::{CoreError, RunOpts};
use crate::studio_host::iface::{HandlerCtx, RpcError};
use crate::studio_host::proto;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

pub type Res<T> = Result<T, RpcError>;

pub fn bad(msg: &str) -> RpcError {
    RpcError::new("E_BAD_REQUEST", msg)
}

pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// a required string parameter
pub fn p_str(p: &Value, k: &str) -> Res<String> {
    p.get(k).and_then(Value::as_str).map(str::to_string).ok_or_else(|| bad(&format!("{k}: required string")))
}

pub fn p_opt<'a>(p: &'a Value, k: &str) -> Option<&'a str> {
    p.get(k).and_then(Value::as_str)
}

pub fn p_i64(p: &Value, k: &str) -> Res<i64> {
    p.get(k).and_then(Value::as_i64).ok_or_else(|| bad(&format!("{k}: required integer")))
}

/// `^[0-9a-f]{6,64}$`
pub fn is_rev(s: &str) -> bool {
    (6..=64).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub fn check_rev(s: &str) -> Res<()> {
    if is_rev(s) { Ok(()) } else { Err(bad(&format!("invalid revision id {s:?}"))) }
}

/// One mutex per key (a project directory); the lock is held for the guard's life.
#[derive(Default)]
pub struct Locks(Mutex<HashMap<String, Arc<Mutex<()>>>>);

impl Locks {
    pub fn get(&self, key: &str) -> Arc<Mutex<()>> {
        lock(&self.0).entry(key.to_string()).or_default().clone()
    }
}

pub struct HashEntry {
    mtime_ns: i128,
    ctime_ns: i128,
    size: u64,
    hash: String,
}

fn clean_text(t: &str, project: &str) -> String {
    let t = t.replace(project, "<project>");
    let re = regex::Regex::new(r#"/(?:home|tmp|var|work|Users|root)/[^\s'"]*"#).ok();
    re.map_or_else(|| t.clone(), |r| r.replace_all(&t, "<path>").into_owned())
}

/// a Core or fs error with the host's project path replaced: clients get relative paths and codes only
pub fn scrub(mut e: RpcError, dir: &Path) -> RpcError {
    let d = dir.to_string_lossy();
    e.message = clean_text(&e.message, &d);
    e.fix = e.fix.as_deref().map(|t| clean_text(t, &d));
    // argv carries the host path
    if let Some(Value::Object(m)) = e.details.as_mut() {
        m.remove("argv");
        if m.is_empty() {
            e.details = None;
        }
    }
    e
}

/// Per-call options of a Core run.
#[derive(Default)]
pub struct Run {
    pub secs: u64,
    pub cancel: Option<Arc<AtomicBool>>,
    pub stderr: Option<super::super::core::LineHook>,
    pub input: Option<String>,
}

impl Run {
    pub fn secs(secs: u64) -> Run {
        Run { secs, ..Run::default() }
    }
    pub fn cancel(mut self, c: &Arc<AtomicBool>) -> Run {
        self.cancel = Some(c.clone());
        self
    }
}

fn mtime_ns(md: &std::fs::Metadata) -> (i128, i128) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        (
            i128::from(md.mtime()) * 1_000_000_000 + i128::from(md.mtime_nsec()),
            i128::from(md.ctime()) * 1_000_000_000 + i128::from(md.ctime_nsec()),
        )
    }
    #[cfg(not(unix))]
    {
        let t = md.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos() as i128);
        (t, t)
    }
}

impl LocalEngine {
    /// `mosio <args>` -> its JSON document
    pub(super) fn cli(&self, args: Vec<String>, r: Run) -> Res<Value> {
        let o = RunOpts {
            timeout: Duration::from_secs(r.secs.max(1)),
            cancel: r.cancel,
            on_stderr_line: r.stderr,
            input: r.input,
            ..RunOpts::default()
        };
        self.o.core.run(&args, o).map_err(|e: CoreError| e.into())
    }

    /// a Core result with ok:false becomes its typed error
    pub(super) fn cli_ok(&self, args: Vec<String>, r: Run, fallback: &str) -> Res<Value> {
        let v = self.cli(args, r)?;
        if v.get("ok") == Some(&Value::Bool(false)) {
            let code = v.get("code").and_then(Value::as_str).unwrap_or(fallback);
            return Err(RpcError::new(code, v.get("error").and_then(Value::as_str).unwrap_or("mosio command failed")));
        }
        Ok(v)
    }

    pub(super) fn emit(&self, ev: Value) {
        (self.emit)(ev);
    }

    /// a fresh temp dir, removed on close
    pub(super) fn tmp(&self, prefix: &str) -> Res<PathBuf> {
        let base = self.o.work_dir.clone().unwrap_or_else(std::env::temp_dir);
        let d = base.join(format!("{prefix}{}", rand_hex(6)));
        std::fs::create_dir_all(&d).map_err(|e| RpcError::new("E_INTERNAL", format!("temp dir: {e}")))?;
        lock(&self.temps).insert(d.clone());
        Ok(d)
    }

    /// remove a temp dir after the artifact TTL
    pub(super) fn expire(&self, d: &Path) {
        let (d, stop) = (d.to_path_buf(), self.stop.clone());
        std::thread::spawn(move || {
            for _ in 0..600 {
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                std::thread::sleep(Duration::from_secs(1));
            }
            let _ = std::fs::remove_dir_all(d);
        });
    }

    pub(super) fn forget_tmp(&self, d: &Path) {
        lock(&self.temps).remove(d);
        let _ = std::fs::remove_dir_all(d);
    }

    pub(super) fn head(&self, dir: &Path) -> Res<Option<String>> {
        let r = self.cli(vec!["log".into(), dir.display().to_string()], Run::secs(60))?;
        Ok(r.get("head").and_then(Value::as_str).map(str::to_string))
    }

    /// the Core's own tree token (`mosio log`), the base the Core verifies under its project lock
    pub(super) fn core_tree(&self, dir: &Path) -> Res<String> {
        self.o.core.tree_token(dir).map_err(Into::into)
    }

    /// Working-tree token: SHA-256 over (path, SHA-256(content)) of every tracked file with the Core's exclusions;
    /// unchanged files reuse a (mtime, ctime, size) cache.
    pub(super) fn tree_token(&self, dir: &Path) -> Res<String> {
        let mut files = Vec::new();
        walk(dir, "", &mut files).map_err(|e| RpcError::new("E_INTERNAL", format!("cannot read the project: {e}")))?;
        files.sort();
        let mut h = Sha256::new();
        for f in &files {
            let abs = dir.join(f);
            let md = std::fs::symlink_metadata(&abs).map_err(|e| RpcError::new("E_INTERNAL", e.to_string()))?;
            let (m, c) = mtime_ns(&md);
            let hit = lock(&self.hash_cache)
                .get(&abs)
                .filter(|e| e.mtime_ns == m && e.ctime_ns == c && e.size == md.len())
                .map(|e| e.hash.clone());
            let hash = if let Some(h) = hit {
                h
            } else {
                let hash = hex(&sha256_file(&abs).map_err(|e| RpcError::new("E_INTERNAL", e.to_string()))?);
                lock(&self.hash_cache).insert(abs, HashEntry { mtime_ns: m, ctime_ns: c, size: md.len(), hash: hash.clone() });
                hash
            };
            h.update(f.as_bytes());
            h.update(b"\0");
            h.update(hash.as_bytes());
            h.update(b"\n");
        }
        Ok(format!("t1:{}", hex(&h.finalize())))
    }

    /// the client's base against HEAD and the working tree (`E_REVISION_CONFLICT`); the caller holds the write lock
    pub(super) fn verify_base(&self, dir: &Path, ctx: &HandlerCtx) -> Res<()> {
        let conflict = |msg: String, details: Value| {
            let mut e = RpcError::new("E_REVISION_CONFLICT", msg);
            e.fix = Some("refetch the snapshot and re-apply the change".into());
            e.details = Some(details);
            e
        };
        if let Some(base) = &ctx.base_revision {
            let head = self.head(dir)?;
            let base = super::files::read_id_map(dir)?.get(base).cloned().unwrap_or_else(|| base.clone());
            if head.as_deref() != Some(base.as_str()) {
                let cur = head.map_or(Value::Null, Value::String);
                return Err(conflict(
                    format!("base revision {base} is not HEAD ({cur})"),
                    json!({"kind": "revision", "base": base, "current": cur}),
                ));
            }
        }
        if let Some(base) = &ctx.base_tree {
            let tree = self.tree_token(dir)?;
            if &tree != base && !self.alias_reaches(base, &tree) {
                let msg = "the working tree changed since the client's snapshot (another edit or an external change)".to_string();
                return Err(conflict(msg, json!({"kind": "tree", "base": base, "current": tree})));
            }
        }
        Ok(())
    }

    /// true when `base` became `tree` only through background capture attaches
    fn alias_reaches(&self, base: &str, tree: &str) -> bool {
        let al = lock(&self.tree_alias);
        let mut t = base.to_string();
        for _ in 0..64 {
            match al.get(&t) {
                Some(n) if n == tree => return true,
                Some(n) => t = n.clone(),
                None => return false,
            }
        }
        false
    }

    /// run a mutation under the project's write lock after verifying the client's base
    pub(super) fn mutation<T>(&self, dir: &Path, ctx: &HandlerCtx, f: impl FnOnce() -> Res<T>) -> Res<T> {
        let l = self.writes.get(&dir.to_string_lossy());
        let _g = lock(&l);
        if ctx.cancel.load(Ordering::Relaxed) {
            return Err(RpcError::new("E_CANCELLED", "cancelled while queued"));
        }
        self.verify_base(dir, ctx)?;
        f()
    }

    /// a mutation whose result also carries the working-tree token taken right after the write, still under the lock
    pub(super) fn write_with_tree(&self, dir: &Path, ctx: &HandlerCtx, f: impl FnOnce() -> Res<Value>) -> Res<Value> {
        self.mutation(dir, ctx, || {
            let mut r = f()?;
            let tree = self.tree_token(dir)?;
            if let Value::Object(m) = &mut r {
                m.insert("tree".into(), Value::String(tree));
            }
            Ok(r)
        })
    }

    /// the project's manifest, normalized (pool scenes of a multi-video project dropped)
    pub(super) fn manifest(&self, dir: &Path) -> Res<Value> {
        let read = || -> Result<Value, String> {
            let mut raw: Value =
                serde_json::from_slice(&std::fs::read(dir.join("mosio.json")).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
            if raw.get("videos").is_some_and(|v| !v.is_null())
                && let Some(Value::Array(s)) = raw.get_mut("scenes")
            {
                s.retain(|x| x.get("primary") != Some(&Value::Bool(false)));
            }
            Ok(raw)
        };
        let raw = read().map_err(|e| RpcError::new("E_MANIFEST", format!("cannot read {}/mosio.json: {e}", dir.display())))?;
        proto::normalize_manifest(&raw).map_err(Into::into)
    }

    /// methods that read one video's program refuse a project with several videos (`E_VIDEO_UNSUPPORTED`)
    pub(super) fn refuse_multi(&self, dir: &Path, what: &str) -> Res<()> {
        let m: Value = std::fs::read(dir.join("mosio.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null);
        let more = m.pointer("/videos/more").and_then(Value::as_array).map_or(0, Vec::len);
        if more > 0 {
            let mut e = RpcError::new("E_VIDEO_UNSUPPORTED", format!("{what} does not support projects with more than one video yet"));
            e.fix = Some("use videos.list, render.plan and render.start with video_id".into());
            return Err(e);
        }
        Ok(())
    }
}

fn walk(root: &Path, rel: &str, out: &mut Vec<String>) -> std::io::Result<()> {
    for e in std::fs::read_dir(root.join(rel))? {
        let e = e?;
        let name = e.file_name().to_string_lossy().into_owned();
        if rel.is_empty() && (name == ".mosio" || name == "out" || name == "expect.json") || name.starts_with(".tmp") {
            continue;
        }
        let r = if rel.is_empty() { name } else { format!("{rel}/{name}") };
        let t = e.file_type()?;
        if t.is_dir() {
            walk(root, &r, out)?;
        } else if t.is_file() {
            out.push(r);
        }
    }
    Ok(())
}

fn sha256_file(p: &Path) -> std::io::Result<Vec<u8>> {
    use std::io::Read;
    let mut f = std::fs::File::open(p)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            return Ok(h.finalize().to_vec());
        }
        h.update(&buf[..n]);
    }
}

/// `n` random bytes as hex (job ids, temp dir names)
pub fn rand_hex(n: usize) -> String {
    let mut b = vec![0u8; n];
    if getrandom::fill(&mut b).is_err() {
        b.iter_mut().enumerate().for_each(|(i, x)| *x = std::process::id().wrapping_add(u32::try_from(i).unwrap_or(0)).to_le_bytes()[0]);
    }
    hex(&b)
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn revision_ids_are_hex_of_six_to_sixty_four() {
        assert!(is_rev("abc123"));
        assert!(!is_rev("abc12"));
        assert!(!is_rev("ABC123"));
        assert!(!is_rev("zzzzzz"));
    }

    #[test]
    fn scrub_drops_argv_and_host_paths() {
        let mut e = RpcError::new("E_CORE", "failed in /work/proj/a.json");
        e.details = Some(json!({"argv": ["x"]}));
        let s = scrub(e, Path::new("/work/proj"));
        assert_eq!(s.message, "failed in <project>/a.json");
        assert!(s.details.is_none());
    }
}
