//! Bridge to the Mosio Core. The Core's agent surface is its CLI: every command prints one JSON document and fails
//! with `{ok:false, code, error}`. The host invokes it with argument vectors (never a shell), a minimal environment,
//! a timeout and a cancellation token. The Core stays authoritative for project state, rendering and revisions.

use crate::error::{AResult, AgentError, E_CANCELLED, E_CORE, E_TIMEOUT};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::AsyncReadExt;
use tokio::sync::watch;

#[derive(Debug, Clone)]
pub struct Core {
    pub bin: PathBuf,
    /// toolchain.lock.json, passed as `--lock` when known.
    pub lock: Option<PathBuf>,
    /// Containment for Core runs over agent-controlled trees (workspaces, shadow copies).
    pub jail: crate::jail::Mode,
    /// Grace period between SIGTERM and SIGKILL (the Core exits 130 with E_CANCELLED on SIGTERM).
    pub grace: Duration,
    revisions: std::sync::Arc<std::sync::OnceLock<RevisionMode>>,
}

/// How this Core build coordinates project mutations (the project-lock contract, detected once from `mosio status` → `features`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RevisionMode {
    /// No `status`: the Core takes no lock; the host's lock alone serialises, no `--base-tree`.
    Legacy,
    /// `features` has `lock_fd_handoff` (and `base_tree`): hand the locked fd over, pass `--base-tree`.
    Handoff,
    /// `status` without `lock_fd_handoff` (interim builds): committing under a held lock would block, so the
    /// host refuses to apply rather than accept a race window.
    Unsupported,
}

/// Cooperative cancellation shared between a job and whoever may cancel it.
#[derive(Clone)]
pub struct Cancel(watch::Sender<bool>);

impl Default for Cancel {
    fn default() -> Self {
        Cancel(watch::channel(false).0)
    }
}

impl Cancel {
    pub fn cancel(&self) {
        let _ = self.0.send(true);
    }
    pub fn is_cancelled(&self) -> bool {
        *self.0.borrow()
    }
    pub async fn cancelled(&self) {
        let mut rx = self.0.subscribe();
        while !*rx.borrow_and_update() {
            if rx.changed().await.is_err() {
                std::future::pending::<()>().await;
            }
        }
    }
}

impl Core {
    #[expect(clippy::disallowed_methods, reason = "the Core binary and lock file are chosen by the operator (flags/env), not by an agent")]
    pub fn discover(explicit: Option<PathBuf>, lock: Option<PathBuf>) -> Core {
        let bin = explicit
            .or_else(|| std::env::var_os("MOSIO_BIN").map(PathBuf::from))
            .or_else(|| std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.join("mosio"))).filter(|p| p.is_file()))
            .unwrap_or_else(|| PathBuf::from("mosio"));
        let bin = std::fs::canonicalize(&bin).unwrap_or(bin);
        let lock = lock.or_else(|| std::env::var_os("MOSIO_LOCK").map(PathBuf::from)).map(|l| std::fs::canonicalize(&l).unwrap_or(l));
        Core { bin, lock, jail: crate::jail::Mode::None, grace: Duration::from_secs(5), revisions: Default::default() }
    }

    pub fn with_jail(mut self, jail: crate::jail::Mode) -> Core {
        self.jail = jail;
        self
    }

    /// The Core's revision coordination mode, from `mosio status <project>` (no lock, no side effects).
    pub async fn revision_mode(&self, project: &Path) -> RevisionMode {
        if let Some(m) = self.revisions.get() {
            return *m;
        }
        let m = match self.run(&["status".into(), s(project)], Duration::from_secs(60), &Cancel::default()).await {
            Ok(v) => {
                let features: Vec<&str> =
                    v.get("features").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
                if features.contains(&"lock_fd_handoff") && features.contains(&"base_tree") {
                    RevisionMode::Handoff
                } else {
                    RevisionMode::Unsupported
                }
            }
            // No `status` subcommand: a Core from before the project lock.
            Err(_) => RevisionMode::Legacy,
        };
        *self.revisions.get_or_init(|| m)
    }

    /// Run `mosio <args>` on the trusted project (not jailed).
    pub async fn run(&self, args: &[String], timeout: Duration, cancel: &Cancel) -> AResult<Value> {
        self.run_locked(args, timeout, cancel, None).await
    }

    /// As [`Core::run`], handing the caller's locked `.mosio/lock` fd to the Core. Callers
    /// pass a lock only in [`RevisionMode::Handoff`]; the fd is the same open file description that holds the flock
    /// (never reopened), which the Core re-flocks with LOCK_NB to verify.
    pub async fn run_locked(&self, args: &[String], timeout: Duration, cancel: &Cancel, lock: Option<&ProjectLock>) -> AResult<Value> {
        let mut argv = vec![self.bin.display().to_string()];
        if let Some(l) = &self.lock {
            argv.extend(["--lock".into(), l.display().to_string()]);
        }
        argv.extend(args.iter().cloned());
        let mut env = Vec::new();
        for k in [
            "PATH",
            "HOME",
            "LANG",
            "LC_ALL",
            "TMPDIR",
            "MOSIO_HOME",
            "MOSIO_LOCK",
            "FONTCONFIG_PATH",
            "XDG_CACHE_HOME",
            "XDG_CONFIG_HOME",
            "MOSIO_ISSUER",
        ] {
            if let Ok(v) = std::env::var(k) {
                env.push((k.to_string(), v));
            }
        }
        if let Some(l) = lock {
            env.push(("MOSIO_LOCK_FD".into(), l.handoff()));
        }
        self.exec_fd(argv, env, None, timeout, cancel, lock).await
    }

    /// Current working-tree token, computed the way this Core computes it: `mosio status` (no lock, safe while the
    /// caller holds it) on a locking Core, the local rule otherwise.
    pub async fn tree_token(&self, project: &Path) -> AResult<String> {
        if self.revision_mode(project).await == RevisionMode::Handoff {
            let v = self.run(&["status".into(), s(project)], Duration::from_secs(60), &Cancel::default()).await?;
            if let Some(t) = v.get("tree").and_then(Value::as_str) {
                return Ok(t.to_string());
            }
        }
        // A Core without the project lock hashes every file except the root exclusions; match it exactly.
        Ok(tree_id(&tree_legacy(project)?))
    }

    /// Run `mosio <args>` over an agent-controlled directory: jailed with only `dir` writable, no network, no HOME,
    /// so a hostile manifest, symlink or revision file can only ever affect `dir` itself.
    pub async fn run_ws(&self, dir: &Path, args: &[String], timeout: Duration, cancel: &Cancel) -> AResult<Value> {
        self.run_ws_out(dir, None, args, timeout, cancel).await
    }

    /// [`Core::run_ws`] with one more writable directory: a host-owned output dir (previews).
    #[expect(clippy::disallowed_methods, reason = "MOSIO_HOME next to the operator-chosen toolchain lock")]
    pub async fn run_ws_out(&self, dir: &Path, out: Option<&Path>, args: &[String], timeout: Duration, cancel: &Cancel) -> AResult<Value> {
        let mut argv = vec![self.bin.display().to_string()];
        if let Some(l) = &self.lock {
            argv.extend(["--lock".into(), l.display().to_string()]);
        }
        argv.extend(args.iter().cloned());
        let mut env = crate::jail::base_env(Path::new("/tmp"));
        let mut ro = vec![self.bin.clone()];
        if let Some(l) = &self.lock {
            ro.push(l.clone());
            env.push(("MOSIO_LOCK".into(), l.display().to_string()));
        }
        if let Ok(h) = std::env::var("MOSIO_HOME") {
            ro.push(PathBuf::from(&h));
            env.push(("MOSIO_HOME".into(), h));
        } else if let Some(h) = self.lock.as_ref().and_then(|l| l.parent()).map(|d| d.join(".mosio-home")).filter(|p| p.is_dir()) {
            ro.push(h.clone());
            env.push(("MOSIO_HOME".into(), h.display().to_string()));
        }
        let mut rw = vec![dir.to_path_buf()];
        rw.extend(out.map(Path::to_path_buf));
        let spec = crate::jail::Spec { rw, ro, cwd: dir.to_path_buf(), env: env.clone() };
        let argv = crate::jail::wrap(&self.jail, &spec, &argv);
        let env = if self.jail == crate::jail::Mode::None { env } else { vec![] };
        self.exec(argv, env, Some(dir), timeout, cancel).await
    }

    async fn exec(
        &self,
        argv: Vec<String>,
        env: Vec<(String, String)>,
        cwd: Option<&Path>,
        timeout: Duration,
        cancel: &Cancel,
    ) -> AResult<Value> {
        self.exec_fd(argv, env, cwd, timeout, cancel, None).await
    }

    async fn exec_fd(
        &self,
        argv: Vec<String>,
        env: Vec<(String, String)>,
        cwd: Option<&Path>,
        timeout: Duration,
        cancel: &Cancel,
        inherit: Option<&ProjectLock>,
    ) -> AResult<Value> {
        let mut cmd = tokio::process::Command::new(&argv[0]);
        // No kill_on_drop: a dropped call is stopped with SIGTERM → grace → SIGKILL by `StopGuard`.
        cmd.args(&argv[1..]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).env_clear();
        #[cfg(unix)]
        if let Some(fd) = inherit.map(ProjectLock::raw_fd) {
            // Only the Core child inherits the locked fd; the host's copy keeps FD_CLOEXEC, so providers never do.
            // SAFETY: fcntl(2) on an fd number in the freshly forked child; async-signal-safe, no allocation.
            unsafe {
                cmd.pre_exec(move || {
                    if libc::fcntl(fd, libc::F_SETFD, 0) != 0 {
                        return Err(std::io::Error::last_os_error());
                    }
                    Ok(())
                });
            }
        }
        for (k, v) in &env {
            cmd.env(k, v);
        }
        if let Some(d) = cwd {
            cmd.current_dir(d);
        }
        set_parent_death_signal(&mut cmd);
        let what = argv.iter().skip_while(|a| !a.ends_with("mosio") || a.contains("bwrap")).nth(1).cloned().unwrap_or_default();
        // Windows: the lock handle is inheritable only while this child starts (Rust starts children with handle
        // inheritance on; a provider started in that instant could get a copy too, but a Windows lock belongs to the
        // process that took it, so a copy can neither hold nor release it)
        #[cfg(windows)]
        if let Some(l) = inherit {
            mosio_winfs::set_inheritable(&l._fd, true)?;
        }
        let spawned = cmd.spawn();
        #[cfg(windows)]
        if let Some(l) = inherit {
            mosio_winfs::set_inheritable(&l._fd, false)?;
        }
        let mut child = spawned
            .map_err(|e| AgentError::new(E_CORE, format!("cannot start {}: {e}", argv[0])).fix("set MOSIO_BIN to the mosio binary"))?;
        let pid = child.id();
        let mut guard = StopGuard::new(pid, self.grace);
        let mut out = child.stdout.take().expect("piped");
        let mut err = child.stderr.take().expect("piped");
        let read = async {
            let (mut o, mut e) = (Vec::new(), Vec::new());
            let _ = tokio::join!(out.read_to_end(&mut o), err.read_to_end(&mut e));
            let status = child.wait().await;
            (o, e, status)
        };
        tokio::pin!(read);
        let mut stopped: Option<AgentError> = None;
        let (o, e, status) = tokio::select! {
            r = &mut read => r,
            _ = tokio::time::sleep(timeout) => {
                stopped = Some(AgentError::new(E_TIMEOUT, format!("mosio {what} exceeded {} s", timeout.as_secs())).retryable());
                terminate(pid, self.grace, &mut read).await
            }
            _ = cancel.cancelled() => {
                stopped = Some(AgentError::new(E_CANCELLED, "cancelled"));
                terminate(pid, self.grace, &mut read).await
            }
        };
        guard.disarm();
        if let Some(e) = stopped {
            return Err(e);
        }
        let code = status.ok().and_then(|s| s.code()).unwrap_or(-1);
        let v: Value = serde_json::from_slice(&o).map_err(|_| {
            AgentError::new(
                E_CORE,
                format!(
                    "mosio exited {code} without JSON: {}",
                    crate::redact::text(&String::from_utf8_lossy(&e).chars().take(800).collect::<String>())
                ),
            )
        })?;
        if code == 130 || v.get("code").and_then(Value::as_str) == Some("E_CANCELLED") {
            return Err(AgentError::new(E_CANCELLED, "cancelled"));
        }
        if code == 2 || v.get("ok") == Some(&Value::Bool(false)) && v.get("code").is_some() {
            let c = v.get("code").and_then(Value::as_str).unwrap_or("E_INTERNAL").to_string();
            let mut err = AgentError::new(E_CORE, v.get("error").and_then(Value::as_str).unwrap_or("core error").to_string())
                .details(serde_json::json!({ "core_code": c, "core": v.get("details") }));
            if c == "E_REVISION_CONFLICT" {
                err.code = crate::error::E_REVISION_CONFLICT;
            }
            return Err(err);
        }
        Ok(v)
    }
}

/// SIGTERM, wait for the cooperative exit (Core: 130 / E_CANCELLED, children cleaned up by the Core), then SIGKILL.
async fn terminate<F: std::future::Future<Output = T>, T>(pid: Option<u32>, grace: Duration, read: &mut std::pin::Pin<&mut F>) -> T {
    // Windows: the Core runs without a console, so there is no polite stop to send; it is ended at once below
    #[cfg(unix)]
    if let Some(p) = pid {
        // SAFETY: kill(2) on the pid of our own child; no memory is shared.
        unsafe {
            libc::kill(p as i32, libc::SIGTERM);
        }
    }
    #[cfg(windows)]
    let grace = {
        let _ = grace;
        Duration::ZERO
    };
    match tokio::time::timeout(grace, read.as_mut()).await {
        Ok(r) => r,
        Err(_) => {
            if let Some(p) = pid {
                // SAFETY: as above; the child did not exit within the grace period.
                #[cfg(unix)]
                unsafe {
                    libc::kill(p as i32, libc::SIGKILL);
                }
                // our own child, not yet reaped by tokio, so the pid is still this process
                #[cfg(windows)]
                if let Some(h) = mosio_winfs::process::Proc::open(p) {
                    h.terminate();
                }
            }
            read.as_mut().await
        }
    }
}

/// Stops a Core child whose caller went away (dropped future): SIGTERM now, SIGKILL after the grace period. Linux
/// signals through a pidfd so a recycled pid is never signalled; macOS has no pidfd and signals the pid of our own,
/// not yet reaped child (the pid cannot be reused before it is reaped).
struct StopGuard {
    handle: Option<StopHandle>,
    grace: Duration,
    armed: bool,
}

#[cfg(unix)]
type StopHandle = i32;
/// Windows: a process handle, opened while the child is still ours (the pid cannot be reused while it is held).
#[cfg(windows)]
type StopHandle = mosio_winfs::process::Proc;
#[cfg(unix)]
const TERM: i32 = libc::SIGTERM;
#[cfg(unix)]
const KILL: i32 = libc::SIGKILL;
#[cfg(windows)]
const TERM: i32 = 15;
#[cfg(windows)]
const KILL: i32 = 9;

/// A handle to signal `pid` by: a pidfd (Linux), the pid itself elsewhere.
#[cfg(target_os = "linux")]
fn stop_handle(pid: u32) -> Option<i32> {
    // SAFETY: pidfd_open(2) on our own child's pid; returns a new fd or -1.
    Some(unsafe { libc::syscall(libc::SYS_pidfd_open, pid as libc::c_long, 0 as libc::c_long) } as i32).filter(|fd| *fd >= 0)
}

#[cfg(all(unix, not(target_os = "linux")))]
fn stop_handle(pid: u32) -> Option<i32> {
    i32::try_from(pid).ok()
}

#[cfg(windows)]
fn stop_handle(pid: u32) -> Option<StopHandle> {
    mosio_winfs::process::Proc::open(pid)
}

/// Windows has no signals: both the polite and the final stop end the process.
#[cfg(windows)]
fn stop_signal(h: &StopHandle, _sig: i32) {
    h.terminate();
}

#[cfg(target_os = "linux")]
fn stop_signal(fd: &i32, sig: i32) {
    let fd = *fd;
    // SAFETY: pidfd_send_signal(2) on a pidfd we own; a process that already exited is a no-op (ESRCH).
    unsafe {
        libc::syscall(
            libc::SYS_pidfd_send_signal,
            fd as libc::c_long,
            sig as libc::c_long,
            std::ptr::null::<libc::siginfo_t>(),
            0 as libc::c_long,
        );
    }
}

#[cfg(all(unix, not(target_os = "linux")))]
fn stop_signal(pid: &i32, sig: i32) {
    // SAFETY: kill(2) on our own child; one that already exited is a no-op (ESRCH).
    unsafe { libc::kill(*pid, sig) };
}

fn stop_close(h: StopHandle) {
    #[cfg(target_os = "linux")]
    // SAFETY: closing the pidfd we opened.
    unsafe {
        libc::close(h);
    }
    // macOS: a pid, nothing to close
    #[cfg(all(unix, not(target_os = "linux")))]
    let _ = h;
    // Windows: the handle closes when dropped
    #[cfg(windows)]
    drop(h);
}

impl StopGuard {
    fn new(pid: Option<u32>, grace: Duration) -> StopGuard {
        StopGuard { handle: pid.and_then(stop_handle), grace, armed: true }
    }
    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for StopGuard {
    fn drop(&mut self) {
        let Some(h) = self.handle.take() else { return };
        if !self.armed {
            stop_close(h);
            return;
        }
        stop_signal(&h, TERM);
        let grace = self.grace;
        std::thread::spawn(move || {
            std::thread::sleep(grace);
            stop_signal(&h, KILL);
            stop_close(h);
        });
    }
}

/// The child gets SIGKILL if the host dies, so a crashed host never leaves Core or provider processes behind.
pub fn set_parent_death_signal(cmd: &mut tokio::process::Command) {
    // macOS has no PR_SET_PDEATHSIG; the host's children there end with their pipes (kill_on_drop, EOF on stdin)
    #[cfg(not(target_os = "linux"))]
    let _ = cmd;
    #[cfg(target_os = "linux")]
    // SAFETY: prctl(PR_SET_PDEATHSIG) is async-signal-safe and touches no memory of the parent.
    unsafe {
        cmd.pre_exec(|| {
            if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
}

// ------------------------------------------------------------------------------------------- project lock

/// The Core's project lock: `flock(LOCK_EX)` on `<project>/.mosio/lock`, own fd, never truncated.
/// Released when dropped. Taken by the host around check → write → commit while the Core has no project lock.
pub struct ProjectLock {
    _fd: std::fs::File,
}

impl ProjectLock {
    #[cfg(unix)]
    pub fn raw_fd(&self) -> i32 {
        use std::os::fd::AsRawFd;
        self._fd.as_raw_fd()
    }

    /// The `MOSIO_LOCK_FD` value a Core child gets: the fd number (Unix) or the inherited handle's value (Windows).
    pub fn handoff(&self) -> String {
        #[cfg(unix)]
        let v = self.raw_fd().to_string();
        #[cfg(windows)]
        let v = (std::os::windows::io::AsRawHandle::as_raw_handle(&self._fd) as usize).to_string();
        v
    }

    pub async fn acquire(project: &Path, wait: Duration) -> AResult<ProjectLock> {
        let f = open_lock_file(project)?;
        let t0 = std::time::Instant::now();
        loop {
            #[cfg(unix)]
            // SAFETY: flock(2) on an fd we own.
            let locked = unsafe { libc::flock(std::os::fd::AsRawFd::as_raw_fd(&f), libc::LOCK_EX | libc::LOCK_NB) } == 0;
            #[cfg(windows)]
            let locked = mosio_winfs::try_lock(&f)?;
            if locked {
                return Ok(ProjectLock { _fd: f });
            }
            if t0.elapsed() > wait {
                return Err(AgentError::new("E_PROJECT_LOCKED", "the project is locked by another writer").retryable());
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    }
}

/// Windows: the same walk by handle (`mosio-winfs`).
#[cfg(windows)]
fn open_lock_file(project: &Path) -> AResult<std::fs::File> {
    mosio_winfs::open_lock_file(project)
        .map_err(|e| AgentError::new(crate::error::E_PATH_DENIED, format!(".mosio/lock cannot be opened (symlinks are refused): {e}")))
}

/// Open (creating it if needed) `<project>/.mosio/lock` without following a link: the project is untrusted, so a
/// planted `.mosio` or `.mosio/lock` symlink must not redirect the lock file (or its creation) elsewhere.
#[cfg(unix)]
fn open_lock_file(project: &Path) -> AResult<std::fs::File> {
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::os::unix::ffi::OsStrExt;
    let denied = |what: &str| AgentError::new(crate::error::E_PATH_DENIED, format!("{what}: {}", std::io::Error::last_os_error()));
    let p = std::ffi::CString::new(project.as_os_str().as_bytes())
        .map_err(|_| AgentError::new(crate::error::E_PATH_DENIED, "NUL in project path"))?;
    // SAFETY: NUL-terminated path; the result is checked.
    let root = unsafe { libc::open(p.as_ptr(), libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC) };
    if root < 0 {
        return Err(denied("cannot open the project"));
    }
    // SAFETY: `root` is a fresh descriptor that nothing else owns.
    let root = unsafe { OwnedFd::from_raw_fd(root) };
    // SAFETY: valid directory descriptor and a NUL-terminated name; an existing directory is not an error.
    unsafe { libc::mkdirat(root.as_raw_fd(), c".mosio".as_ptr(), 0o777) };
    // SAFETY: as above; the result is checked.
    let dir = unsafe {
        libc::openat(root.as_raw_fd(), c".mosio".as_ptr(), libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC)
    };
    if dir < 0 {
        return Err(denied(".mosio is not a plain directory (symlinks are refused)"));
    }
    // SAFETY: `dir` is a fresh descriptor that nothing else owns.
    let dir = unsafe { OwnedFd::from_raw_fd(dir) };
    // SAFETY: valid directory descriptor and a NUL-terminated name; the result is checked.
    let fd = unsafe {
        libc::openat(
            dir.as_raw_fd(),
            c"lock".as_ptr(),
            libc::O_RDWR | libc::O_APPEND | libc::O_CREAT | libc::O_NOFOLLOW | libc::O_CLOEXEC,
            0o666,
        )
    };
    if fd < 0 {
        return Err(denied(".mosio/lock cannot be opened (symlinks are refused)"));
    }
    // SAFETY: `fd` is a fresh descriptor that nothing else owns.
    Ok(unsafe { std::fs::File::from_raw_fd(fd) })
}

pub fn s(x: impl AsRef<std::ffi::OsStr>) -> String {
    x.as_ref().to_string_lossy().into_owned()
}

// ------------------------------------------------------------------------------------------------- project trees

/// Files the Core tracks in a revision (same rule as `revision::tracked_files`: everything except root-level
/// `.mosio/`, `out/`, `expect.json`). Symlinks are skipped: they could point outside the project.
pub fn tracked_files(dir: &Path) -> AResult<Vec<String>> {
    let root = crate::fsat::Root::open(dir)?;
    let mut out = Vec::new();
    let mut stack = vec![String::new()];
    while let Some(rel) = stack.pop() {
        for (name, ft) in root.read_dir(&rel)? {
            if (rel.is_empty() && (control_name(&name) || name == "out" || name == "expect.json")) || ignored(&name) {
                continue;
            }
            let r = if rel.is_empty() { name } else { format!("{rel}/{name}") };
            if ft.is_dir() {
                stack.push(r);
            } else if ft.is_file() {
                out.push(r);
            }
        }
    }
    out.sort();
    Ok(out)
}

/// Folds a name the way NTFS, HFS+ and Git's protections do (ASCII case, trailing dots and spaces, `:stream` suffix,
/// HFS+-ignorable characters). Kept in step with `crates/mosio/src/safefs.rs` (`vcs_name`); the three working-tree
/// token implementations must skip the same names.
fn fold_name(name: &str) -> String {
    let base = name.split(':').next().unwrap_or("");
    let kept: String = base
        .chars()
        .filter(|c| !matches!(*c, '\u{200c}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{206a}'..='\u{206f}' | '\u{feff}'))
        .collect();
    kept.trim_end_matches(['.', ' ']).to_ascii_lowercase()
}

/// A version-control directory name under any spelling a case-insensitive or NTFS/HFS+ filesystem folds to the same entry.
pub fn vcs_name(name: &str) -> bool {
    matches!(fold_name(name).as_str(), ".git" | ".hg" | ".svn" | "git~1")
}

/// [`vcs_name`] plus Mosio's `.mosio` state directory in any case.
pub fn control_name(name: &str) -> bool {
    vcs_name(name) || fold_name(name) == ".mosio"
}

/// Names excluded from the working tree at any depth: temp files, VCS and package
/// directories, editor swap/backup files and OS metadata.
pub fn ignored(name: &str) -> bool {
    name.starts_with(".tmp")
        || vcs_name(name)
        || matches!(name, "node_modules" | ".DS_Store" | "Thumbs.db" | "4913")
        || name.starts_with("._")
        || name.ends_with('~')
        || (name.starts_with('.') && (name.ends_with(".swp") || name.ends_with(".swx") || name.ends_with(".swo")))
}

/// Digest of `rel` under `root`, read without following symlinks (the tree may be an agent workspace).
fn hash_at(root: &crate::fsat::Root, rel: &str) -> AResult<String> {
    root.hash(rel) // streamed from the opened fd, no size limit
}

/// The tree as a Core without the project lock sees it (root `.mosio/`, `out/`, `expect.json` excluded, nothing else).
pub fn tree_legacy(dir: &Path) -> AResult<BTreeMap<String, String>> {
    let root = crate::fsat::Root::open(dir)?;
    let mut m = BTreeMap::new();
    let mut stack = vec![String::new()];
    while let Some(rel) = stack.pop() {
        for (name, ft) in root.read_dir(&rel)? {
            if rel.is_empty() && (control_name(&name) || name == "out" || name == "expect.json") {
                continue;
            }
            let r = if rel.is_empty() { name } else { format!("{rel}/{name}") };
            if ft.is_dir() {
                stack.push(r);
            } else if ft.is_file() {
                let h = hash_at(&root, &r)?;
                m.insert(r, h);
            }
        }
    }
    Ok(m)
}

/// path → blake3 digest; the same digests the Core stores in revisions.
pub fn tree(dir: &Path) -> AResult<BTreeMap<String, String>> {
    let root = crate::fsat::Root::open(dir)?;
    let mut m = BTreeMap::new();
    for f in tracked_files(dir)? {
        let h = hash_at(&root, &f)?;
        m.insert(f, h);
    }
    Ok(m)
}

/// The Core's tree token for a tree (`blake3(json(files))[..16]`). Since C-04 v2 a revision id also covers the
/// parents, so "is the working tree at revision X" compares this with X's `tree` ([`revision_tree`]).
pub fn tree_id(t: &BTreeMap<String, String>) -> String {
    blake3::hash(serde_json::to_string(t).unwrap_or_default().as_bytes()).to_hex()[..16].to_string()
}

/// A revision id from before the C-04 v2 migration names the revision it was rewritten to
/// (`.mosio/revs/id-map.json`); any other id is returned as is.
pub fn current_id(dir: &Path, id: &str) -> String {
    crate::fsat::Root::open(dir)
        .ok()
        .and_then(|r| r.read(".mosio/revs/id-map.json", 64 << 20).ok())
        .and_then(|b| serde_json::from_slice::<BTreeMap<String, String>>(&b).ok())
        .and_then(|m| m.get(id).cloned())
        .unwrap_or_else(|| id.to_string())
}

/// The tree token of revision `id`: the `tree` its record holds (C-04 v2), or the id itself for a record written
/// before C-04 v2 (then the id was the tree token). `None` when there is no such revision.
pub fn revision_tree(dir: &Path, id: &str) -> Option<String> {
    let id = current_id(dir, id);
    if id.len() != 16 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let b = crate::fsat::Root::open(dir).ok()?.read(&format!(".mosio/revs/{id}.json"), 64 << 20).ok()?;
    let v: Value = serde_json::from_slice(&b).ok()?;
    // mosio.revision/2 keeps the token next to the root tree object; earlier records hold the token as `tree`
    let field = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
    Some(field("tree_token").or_else(|| field("tree")).unwrap_or(id))
}

/// The tree token of HEAD: the working tree is clean when it equals [`tree_id`] of the current files.
pub fn head_tree(dir: &Path) -> Option<String> {
    revision_tree(dir, &head(dir)?)
}

/// The revision HEAD names, read without following symlinks (an agent can plant one in its workspace, symlink safe)
/// and only when it looks like a revision id, so nothing else can be echoed back. `.mosio/HEAD` is either a bare id
/// or `ref: refs/heads/<take>`, whose file holds the id.
pub fn head(dir: &Path) -> Option<String> {
    let root = crate::fsat::Root::open(dir).ok()?;
    let text = |rel: &str| -> Option<String> { Some(String::from_utf8(root.read(rel, 256).ok()?).ok()?.trim().to_string()) };
    let mut s = text(".mosio/HEAD")?;
    if let Some(name) = s.strip_prefix("ref: refs/heads/") {
        let ok = !name.is_empty()
            && name.len() <= 64
            && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b))
            && !name.contains("..");
        if !ok {
            return None;
        }
        s = text(&format!(".mosio/refs/heads/{name}"))?;
    }
    (!s.is_empty() && s.len() <= 64 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')).then_some(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)] // plants a symlink
    #[tokio::test]
    #[expect(clippy::disallowed_methods, reason = "test scaffolding in a scratch directory")]
    async fn a_symlinked_state_directory_is_not_followed_for_the_project_lock() {
        let root = std::env::temp_dir().join(format!("mosio-agent-lock-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (proj, outside) = (root.join("proj"), root.join("outside"));
        std::fs::create_dir_all(&proj).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::os::unix::fs::symlink(&outside, proj.join(".mosio")).unwrap();
        let r = ProjectLock::acquire(&proj, Duration::from_millis(100)).await;
        assert!(r.is_err(), "the lock was taken through the .mosio link");
        assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0, "a lock file was created outside the project");
        std::fs::remove_dir_all(&root).ok();
        // a normal project still locks
        let ok = std::env::temp_dir().join(format!("mosio-agent-lock-ok-{}", std::process::id()));
        std::fs::create_dir_all(&ok).unwrap();
        assert!(ProjectLock::acquire(&ok, Duration::from_millis(100)).await.is_ok());
        std::fs::remove_dir_all(&ok).ok();
    }

    #[test]
    fn ignore_set_matches_c04() {
        for n in [
            ".GIT",
            ".Git",
            ".git.",
            ".git ",
            "git~1",
            ".tmp-x",
            ".git",
            "node_modules",
            ".DS_Store",
            "Thumbs.db",
            "4913",
            "._x",
            "x~",
            ".a.swp",
            ".b.swo",
        ] {
            assert!(ignored(n), "{n}");
        }
        for n in ["scene.html", "a.swp", "mosio.json", "git"] {
            assert!(!ignored(n), "{n}");
        }
    }

    #[test]
    fn tree_id_matches_core_definition() {
        // Core: blake3(serde_json::to_string(&BTreeMap<String,String>)).to_hex()[..16]
        let mut m = BTreeMap::new();
        m.insert("mosio.json".to_string(), "ab".to_string());
        let want = blake3::hash(br#"{"mosio.json":"ab"}"#).to_hex()[..16].to_string();
        assert_eq!(tree_id(&m), want);
    }
}
