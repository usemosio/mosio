//! Process lifecycle: cooperative cancellation, child-process hardening and temporary-file hygiene.
//! This module is the contract for every component that spawns processes or waits.
//!
//! - **Cancellation** is a tree of `CancelToken`s: cancelling a token cancels every descendant (service → session →
//!   job → stage). SIGINT/SIGTERM cancel the process root (`global()`); a second signal exits at once. Core entry
//!   points take a token (`export::Opts::cancel`, `checkpoint`, `output`, `SegmentEncoder`), so one job can be
//!   cancelled without touching the others; only `main` uses `global()` directly. Long operations call
//!   `checkpoint(token, stage)` between units of work; blocking waits (CDP calls, child processes, encoder writes)
//!   poll their token every `POLL` or less.
//! - **Signals** belong to this module: `install_signal_handlers` is the only code that may handle SIGINT/SIGTERM.
//!   `checkpoint` fails with `E_INTERNAL` if another handler replaced ours (a port calling `libc::signal`).
//! - **Children** (Chromium, FFmpeg, any tool) go through `harden`: their own process group (a terminal Ctrl-C or a
//!   group kill reaches only mosio, which then cancels cleanly), and `PR_SET_PDEATHSIG = SIGKILL` so they die with
//!   mosio even after SIGKILL. PDEATHSIG follows the *thread* that spawned the child: spawn, wait and drop a child
//!   on the same long-lived thread (never a pool thread that may exit).
//! - **Temporary files**: `TempDir` creates `<prefix><pid>-<random>` with mkdtemp (0700, never an existing or
//!   foreign directory) and holds an `flock` on `<dir>/.lock` for its lifetime; `sweep_stale_temp` removes only
//!   directories whose lock it can take, which is correct across PID namespaces and after PID reuse. `Staged` is an
//!   output written next to its destination under a unique hidden name and renamed into place.
//! - **Fault injection** (tests only): `MOSIO_FAULT=<kind>@<stage>:<n>` fires on the n-th hit of a stage
//!   (`cancel@encode:3` raises SIGTERM, `crash@frame:30` kills the page's renderer, `kill@write:1` SIGKILLs mosio
//!   between a temp write and its rename, `kill@piece:1` / `cancel@piece:1` right after a render stored a piece of a
//!   scene run). Inert unless the variable is set.

use anyhow::{Context, Result, anyhow, bail};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

/// Poison-tolerant locking. A worker thread that panics while holding one of the Core's mutexes (queues, logs, maps of
/// pending calls, counters) must not turn every later lock into a second panic: the guarded data is plain state that
/// stays valid, and the panic itself is already reported by whoever joins that thread. Use this instead of
/// `.lock().unwrap()`.
pub trait LockRecover<T> {
    fn lock_or_recover(&self) -> std::sync::MutexGuard<'_, T>;
}

impl<T> LockRecover<T> for Mutex<T> {
    fn lock_or_recover(&self) -> std::sync::MutexGuard<'_, T> {
        self.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// Longest interval between two looks at the cancel token in a blocking wait.
pub const POLL: Duration = Duration::from_millis(50);

#[derive(Debug, Default)]
struct Node {
    flag: Arc<AtomicBool>,
    parent: Option<Arc<Node>>,
}

/// A cancellation token. Cancelling it cancels all its descendants; it never affects its parent or siblings.
#[derive(Clone, Debug, Default)]
pub struct CancelToken(Arc<Node>);

impl CancelToken {
    pub fn new() -> CancelToken {
        CancelToken::default()
    }

    /// A new token below this one (any depth).
    pub fn child(&self) -> CancelToken {
        CancelToken(Arc::new(Node { flag: Arc::default(), parent: Some(self.0.clone()) }))
    }

    pub fn cancel(&self) {
        self.0.flag.store(true, Ordering::SeqCst);
    }

    /// Cancelled itself or through any ancestor.
    pub fn is_cancelled(&self) -> bool {
        let mut n = Some(&self.0);
        while let Some(x) = n {
            if x.flag.load(Ordering::SeqCst) {
                return true;
            }
            n = x.parent.as_ref();
        }
        false
    }

    /// `Err(E_CANCELLED)` once cancelled.
    pub fn check(&self, stage: &str) -> Result<()> {
        if self.is_cancelled() {
            bail!("E_CANCELLED: cancelled during {stage}");
        }
        Ok(())
    }
}

/// The process root token (cancelled by SIGINT/SIGTERM). Only the CLI edge should use it directly.
pub fn global() -> &'static CancelToken {
    static G: OnceLock<CancelToken> = OnceLock::new();
    G.get_or_init(CancelToken::new)
}

/// Handler addresses installed for SIGINT and SIGTERM (to detect replacement).
static HANDLERS: OnceLock<[usize; 2]> = OnceLock::new();

#[cfg(unix)]
fn current_handler(sig: i32) -> usize {
    // SAFETY: sigaction with a null new action only reads the current disposition into a zeroed struct we own.
    unsafe {
        let mut old: libc::sigaction = std::mem::zeroed();
        libc::sigaction(sig, std::ptr::null(), &mut old);
        old.sa_sigaction
    }
}

/// The C runtime on Windows cannot read a handler without replacing it, so replacement is not detected there.
#[cfg(windows)]
fn current_handler(_sig: i32) -> usize {
    0
}

/// SIGINT/SIGTERM cancel the process root; a second signal terminates at once (exit status 1). Call once, in main.
pub fn install_signal_handlers() -> Result<()> {
    let flag = global().0.flag.clone();
    for sig in [signal_hook::consts::SIGINT, signal_hook::consts::SIGTERM] {
        // order matters: the conditional shutdown sees the flag set by the *previous* signal
        signal_hook::flag::register_conditional_shutdown(sig, 1, flag.clone())?;
        signal_hook::flag::register(sig, flag.clone())?;
    }
    let _ = HANDLERS.set([current_handler(libc::SIGINT), current_handler(libc::SIGTERM)]);
    Ok(())
}

/// Whether SIGINT/SIGTERM are still handled by `install_signal_handlers` (true if it was never called).
pub fn signal_ownership_ok() -> bool {
    HANDLERS.get().is_none_or(|h| *h == [current_handler(libc::SIGINT), current_handler(libc::SIGTERM)])
}

/// A unit-of-work boundary: fires injected faults, verifies signal ownership, then fails with `E_CANCELLED` if
/// `token` (or an ancestor) is cancelled.
pub fn checkpoint(token: &CancelToken, stage: &str) -> Result<()> {
    if fault("cancel", stage) {
        // exercise the real signal path, not a shortcut
        // SAFETY: raise(2) on our own process.
        unsafe { libc::raise(libc::SIGTERM) };
    }
    if !signal_ownership_ok() {
        bail!("E_INTERNAL: the SIGINT/SIGTERM handler was replaced; only lifecycle::install_signal_handlers may own them");
    }
    token.check(stage)
}

/// Whether the injected fault `kind@stage:n` fires on this hit.
pub fn fault(kind: &str, stage: &str) -> bool {
    static SPEC: OnceLock<Option<(String, String, u64)>> = OnceLock::new();
    static HITS: OnceLock<Mutex<HashMap<String, u64>>> = OnceLock::new();
    let spec = SPEC.get_or_init(|| {
        let v = std::env::var("MOSIO_FAULT").ok()?;
        let (k, rest) = v.split_once('@')?;
        let (s, n) = rest.split_once(':')?;
        Some((k.to_string(), s.to_string(), n.parse().ok()?))
    });
    let Some((k, s, n)) = spec else { return false };
    if k != kind || s != stage {
        return false;
    }
    let mut hits = HITS.get_or_init(Default::default).lock_or_recover();
    let c = hits.entry(stage.to_string()).or_insert(0);
    *c += 1;
    *c == *n
}

/// Prepare a child: it never gets mosio's Ctrl-C or group signals (mosio cancels it instead) and it dies when mosio
/// does, even when mosio is killed. Unix: own process group + `PR_SET_PDEATHSIG` (Linux); Windows: a new process
/// group inside mosio's kill-on-close job. See `platform::harden_command`.
pub fn harden(cmd: &mut Command) -> &mut Command {
    crate::platform::harden_command(cmd)
}

/// `Command::output()` that honours `token`: the child is killed and reaped on cancel. stdout/stderr are read on
/// helper threads so a chatty child cannot block on a full pipe.
pub fn output(cmd: &mut Command, what: &str, token: &CancelToken) -> Result<Output> {
    use std::io::Read;
    use std::process::Stdio;
    token.check(what)?;
    let mut child = harden(cmd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("spawning {what}"))?;
    let mut so = child.stdout.take().context("stdout")?;
    let mut se = child.stderr.take().context("stderr")?;
    let ho = std::thread::spawn(move || {
        let mut b = Vec::new();
        let _ = so.read_to_end(&mut b);
        b
    });
    let he = std::thread::spawn(move || {
        let mut b = Vec::new();
        let _ = se.read_to_end(&mut b);
        b
    });
    let status = loop {
        if let Some(st) = child.try_wait()? {
            break st;
        }
        if token.is_cancelled() {
            let _ = child.kill();
            let _ = child.wait();
            let _ = (ho.join(), he.join());
            bail!("E_CANCELLED: cancelled while running {what}");
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    let stdout = ho.join().map_err(|_| anyhow!("E_PANIC: {what} stdout reader"))?;
    let stderr = he.join().map_err(|_| anyhow!("E_PANIC: {what} stderr reader"))?;
    Ok(Output { status, stdout, stderr })
}

/// Take an exclusive non-blocking lock on `f` (`flock` / `LockFileEx`).
fn try_flock(f: &std::fs::File) -> bool {
    crate::platform::try_lock_exclusive(f)
}

/// A private temp directory `<tmp>/<prefix><pid>-<random>` (mode 0700, created exclusively), holding an `flock` on
/// `.lock` inside it while alive; removed on drop.
pub struct TempDir {
    // field order = drop order: release the lock before the directory goes away
    _lock: std::fs::File,
    dir: tempfile::TempDir,
}

impl TempDir {
    pub fn new(prefix: &str) -> Result<TempDir> {
        TempDir::new_in(&std::env::temp_dir(), prefix)
    }

    pub fn new_in(tmp: &Path, prefix: &str) -> Result<TempDir> {
        let name = format!("{prefix}{}-", std::process::id());
        let mut b = tempfile::Builder::new();
        b.prefix(&name);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            b.permissions(std::fs::Permissions::from_mode(0o700));
        }
        let dir = b.tempdir_in(tmp).with_context(|| format!("creating a {prefix} temp dir"))?;
        // private regardless of how the directory was created (mode 0700: no other user may list or plant files).
        // Windows: %TEMP% is per user and its ACL already keeps other users out.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700))?;
        }
        let lock = std::fs::OpenOptions::new().write(true).create_new(true).open(dir.path().join(".lock"))?;
        if !try_flock(&lock) {
            bail!("E_INTERNAL: could not lock {}", dir.path().display());
        }
        Ok(TempDir { _lock: lock, dir })
    }

    pub fn path(&self) -> &Path {
        self.dir.path()
    }
}

/// Temp-directory prefixes this crate creates (as `<prefix><pid>-<random>`).
pub const TEMP_PREFIXES: &[&str] = &["mosio-chrome-", "mosio-work-", "mosio-clean-", MNEXT_PREFIX];

/// Prefix of the folder an mnext render works in, which is beside its output (`cli/engine.rs`).
pub const MNEXT_PREFIX: &str = ".tmp-mosio-mnext-";

fn pid_of(name: &str) -> Option<u32> {
    let rest = TEMP_PREFIXES.iter().find_map(|p| name.strip_prefix(p))?;
    rest.split('-').next()?.parse().ok()
}

/// Remove abandoned mosio temp directories of this user in `tmp`: a directory with a `.lock` is removed only if
/// that lock can be taken (its owner is gone, in any PID namespace); older directories without one fall back to a
/// pid check. Returns the removed paths.
pub fn sweep_stale_temp(tmp: &Path) -> Vec<PathBuf> {
    let mut removed = Vec::new();
    let Ok(rd) = std::fs::read_dir(tmp) else { return removed };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let Some(pid) = pid_of(&name) else { continue };
        let Ok(m) = std::fs::symlink_metadata(e.path()) else { continue };
        if !m.is_dir() || !crate::platform::owned_by_current_user(&m) {
            continue;
        }
        let abandoned = match std::fs::OpenOptions::new().write(true).open(e.path().join(".lock")) {
            Ok(f) => try_flock(&f),
            Err(_) => pid != std::process::id() && !crate::platform::pid_alive(pid),
        };
        if abandoned && std::fs::remove_dir_all(e.path()).is_ok() {
            removed.push(e.path());
        }
    }
    removed
}

/// Prefix of a staged output: `.mosio-tmp-<pid>-<random><.ext>`. Short and independent of the destination's name,
/// so staging never makes a path longer than the destination by more than ~30 characters (Windows MAX_PATH).
const STAGED_PREFIX: &str = ".mosio-tmp-";

/// Windows' classic path limit (MAX_PATH minus the terminating NUL).
pub const WIN_MAX_PATH: usize = 259;

/// An output staged next to its destination under a unique hidden name (`.mosio-tmp-<pid>-<random><.ext>`, the
/// extension kept for tools that infer formats). `publish` fsyncs and renames it into place; dropping it unpublished
/// removes it.
pub struct Staged {
    path: tempfile::TempPath,
}

/// The absolute form of `p` (for error messages and length checks), `p` itself when that fails.
fn absolute(p: &Path) -> PathBuf {
    std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf())
}

fn path_len(p: &Path) -> usize {
    absolute(p).as_os_str().len()
}

/// The `\\?\` verbatim form of an absolute Windows path (`\\?\UNC\server\share\...` for a share): the OS then takes it
/// as is, past the 259-character limit and without LongPathsEnabled. Other platforms: the path unchanged.
fn verbatim(p: &Path) -> PathBuf {
    if !cfg!(windows) {
        return p.to_path_buf();
    }
    let abs = absolute(p);
    let s = abs.to_string_lossy();
    if s.starts_with(r"\\?\") || s.starts_with(r"\\.\") {
        abs
    } else if let Some(share) = s.strip_prefix(r"\\") {
        PathBuf::from(format!(r"\\?\UNC\{share}"))
    } else {
        PathBuf::from(format!(r"\\?\{s}"))
    }
}

/// Rename `src` over `dst`, with explicit verbatim paths on Windows (`tempfile`'s persist called MoveFileExW on the
/// plain path, and std's rename does not lengthen every path either), so a path over 259 characters still works. On
/// Windows a few short retries ride out a file briefly held by an indexer, antivirus or sync client (OneDrive).
fn rename_retrying(src: &Path, dst: &Path) -> std::io::Result<()> {
    let (src, dst) = (verbatim(src), verbatim(dst));
    let mut tries = 0;
    loop {
        match std::fs::rename(&src, &dst) {
            Ok(()) => return Ok(()),
            // 3 path not found, 5 access denied, 32 sharing violation, 33 lock violation
            Err(e) if cfg!(windows) && tries < 8 && matches!(e.raw_os_error(), Some(3 | 5 | 32 | 33)) => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(50 * tries));
            }
            Err(e) => return Err(e),
        }
    }
}

/// The error for a failed publish of `src` to `dst`, naming both paths; `E_PATH_TOO_LONG` when a path is over the
/// Windows limit and the OS said the path was not found or too long.
fn publish_error(e: &std::io::Error, src: &Path, dst: &Path) -> anyhow::Error {
    let (ls, ld) = (path_len(src), path_len(dst));
    let long = cfg!(windows) && ls.max(ld) > WIN_MAX_PATH && matches!(e.raw_os_error(), Some(3 | 206));
    let code = if long { "E_PATH_TOO_LONG" } else { "E_PUBLISH" };
    let mut msg = format!(
        "{code}: publishing {} (from {}): {e} [destination {ld} characters, source {ls}]",
        absolute(dst).display(),
        absolute(src).display()
    );
    if long {
        msg.push_str(&format!(
            "; Windows limits paths to {WIN_MAX_PATH} characters: render into a shorter folder (-o C:\\out\\video.mp4) or enable LongPathsEnabled"
        ));
    }
    anyhow!(msg)
}

impl Staged {
    pub fn next_to(dst: &Path) -> Result<Staged> {
        let dir = dst.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
        let ext = dst.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
        let mut b = tempfile::Builder::new();
        let prefix = format!("{STAGED_PREFIX}{}-", std::process::id());
        b.prefix(&prefix).suffix(&ext);
        // outputs are for the user (and whatever reads them next, a web server or another account): 0666 minus the
        // umask (0644 usually), not the 0600 a temp file gets
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            b.permissions(std::fs::Permissions::from_mode(0o666));
        }
        let f = b
            .tempfile_in(dir)
            .with_context(|| format!("staging {} in {} ({} characters)", dst.display(), absolute(dir).display(), path_len(dst)))?;
        Ok(Staged { path: f.into_temp_path() })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// fsync the file, rename it over `dst`, fsync the directory. On failure the staged file is removed.
    pub fn publish(self, dst: &Path) -> Result<()> {
        self.publish_inner(dst, false)
    }

    /// Like `publish`, but a failed rename keeps the staged file (a finished render is never thrown away) and the
    /// error names where it is.
    pub fn publish_or_keep(self, dst: &Path) -> Result<()> {
        self.publish_inner(dst, true)
    }

    fn publish_inner(mut self, dst: &Path, keep_on_error: bool) -> Result<()> {
        // disarmed: from here on this function decides whether the staged file is removed. Not `TempPath::keep`: on
        // Windows it calls SetFileAttributesW on the plain path, which fails past 259 characters (the next.5 error).
        self.path.disable_cleanup(true);
        let src = self.path.to_path_buf();
        #[cfg(windows)]
        crate::platform::windows::clear_temporary_attr(&verbatim(&src));
        // a write handle: Windows flushes only through one
        let synced = std::fs::OpenOptions::new().write(true).open(verbatim(&src)).and_then(|f| f.sync_all());
        if let Err(e) = synced.and_then(|()| rename_retrying(&src, dst)) {
            if !keep_on_error {
                let _ = std::fs::remove_file(&src);
                return Err(publish_error(&e, &src, dst));
            }
            // kept under a visible name the stale-staged sweep never removes (`<stem>.unpublished-<pid>.<ext>`), or
            // where it is when even that rename fails
            let err = publish_error(&e, &src, dst);
            let stem = dst.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "output".into());
            let ext = dst.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
            let visible = src.with_file_name(format!("{stem}.unpublished-{}{ext}", std::process::id()));
            let kept = if rename_retrying(&src, &visible).is_ok() { visible } else { src };
            return Err(anyhow!("{err}; the finished file is kept at {}", absolute(&kept).display()));
        }
        if let Some(d) = dst.parent().filter(|p| !p.as_os_str().is_empty()) {
            crate::platform::sync_dir(d)?;
        }
        Ok(())
    }
}

/// Publish a finished video and then its sidecars (frame manifest, trace). The video goes first so a failure on a
/// sidecar never costs the render: a stale sidecar from an earlier run is removed beforehand (a reader keyed on the
/// video never sees it next to an old manifest), the video is published (kept as `<stem>.unpublished-<pid>.<ext>`, named in the error,
/// if even that fails), then each sidecar; a sidecar error names its source and destination and says the video is
/// in place.
pub fn publish_video_and_sidecars(video: Staged, out: &Path, sidecars: Vec<(Staged, &Path)>) -> Result<()> {
    for (_, p) in &sidecars {
        if std::fs::symlink_metadata(p).is_ok_and(|m| m.is_dir()) {
            continue; // not ours to remove; its publish below fails with both paths named
        }
        match std::fs::remove_file(p) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(publish_error(&e, p, p).context("removing the previous sidecar")),
        }
    }
    video.publish_or_keep(out)?;
    for (st, p) in sidecars {
        st.publish(p).map_err(|e| anyhow!("{e:#}; the video itself was published to {}", absolute(out).display()))?;
    }
    Ok(())
}

/// Paths this long are near Windows' limit (with a staged name of ~30 characters on top): `mosio check` warns.
pub const LONG_PATH_WARN: usize = 240;

/// W_LONG_PATH for a render output path (the longest file a render writes, e.g. `out/<name>.frames.json`), on
/// Windows only. mosio itself publishes past the limit (verbatim paths), but tools that open the output afterwards
/// (players, editors, sync clients) may not.
pub fn long_path_issue(longest_output: &Path) -> Option<crate::project::Issue> {
    if !cfg!(windows) {
        return None;
    }
    long_path_issue_for(&absolute(longest_output))
}

fn long_path_issue_for(abs: &Path) -> Option<crate::project::Issue> {
    let n = abs.as_os_str().len();
    (n >= LONG_PATH_WARN).then(|| crate::project::Issue {
        code: "W_LONG_PATH",
        message: format!("the render output {} is {n} characters, near Windows' {WIN_MAX_PATH}-character path limit", abs.display()),
        fix: "move the project to a shorter folder, render with -o into one (e.g. C:\\out\\video.mp4), or enable LongPathsEnabled".into(),
    })
}

/// The pid in a staged output's name: `.mosio-tmp-<pid>-…`, or the older `.<name>.tmp-<pid>-…`.
fn staged_pid(name: &str) -> Option<u32> {
    let rest = match name.strip_prefix(STAGED_PREFIX) {
        Some(r) => r,
        None => name.strip_prefix('.')?.split_once(".tmp-")?.1,
    };
    rest.split('-').next()?.parse().ok()
}

/// Remove staged outputs (`.mosio-tmp-<pid>-…`, older `.<name>.tmp-<pid>-…`) in `dir` left by mosio processes that
/// no longer exist.
pub fn sweep_stale_staged(dir: &Path) -> usize {
    let Ok(rd) = std::fs::read_dir(dir) else { return 0 };
    let mut n = 0;
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let Some(pid) = staged_pid(&name) else {
            continue;
        };
        if pid != std::process::id()
            && !crate::platform::pid_alive(pid)
            && e.file_type().is_ok_and(|t| t.is_file())
            && std::fs::remove_file(e.path()).is_ok()
        {
            n += 1;
        }
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancellation_reaches_every_descendant_and_nothing_else() {
        let root = CancelToken::new();
        let session = root.child();
        let job = session.child();
        let stage = job.child();
        let sibling = session.child();
        job.cancel();
        assert!(job.is_cancelled() && stage.is_cancelled());
        assert!(!session.is_cancelled() && !sibling.is_cancelled() && !root.is_cancelled());
        root.cancel();
        assert!(sibling.is_cancelled() && session.child().child().child().is_cancelled());
        assert!(sibling.check("frame").unwrap_err().to_string().starts_with("E_CANCELLED"));
    }

    #[test]
    fn temp_dirs_are_private_unique_and_swept_only_when_abandoned() {
        let tmp = tempfile::tempdir().unwrap();
        let a = TempDir::new_in(tmp.path(), "mosio-work-").unwrap();
        let b = TempDir::new_in(tmp.path(), "mosio-work-").unwrap();
        assert_ne!(a.path(), b.path());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(a.path()).unwrap().permissions().mode() & 0o777, 0o700);
        }
        // a live directory (lock held) survives a sweep even though its pid is ours or looks dead
        let dead_legacy = tmp.path().join("mosio-work-999999999");
        std::fs::create_dir(&dead_legacy).unwrap();
        let abandoned = tmp.path().join("mosio-clean-999999998-x");
        std::fs::create_dir(&abandoned).unwrap();
        std::fs::write(abandoned.join(".lock"), b"").unwrap();
        let mut removed = sweep_stale_temp(tmp.path());
        removed.sort();
        assert_eq!(removed, vec![abandoned, dead_legacy]);
        assert!(a.path().exists() && b.path().exists());
        let pa = a.path().to_path_buf();
        drop(a);
        assert!(!pa.exists());
    }

    /// A published output is readable by others (0666 minus the umask), not a 0600 temp file.
    #[cfg(target_os = "linux")]
    #[test]
    fn staged_outputs_are_world_readable() {
        use std::os::unix::fs::PermissionsExt;
        let umask = std::fs::read_to_string("/proc/self/status")
            .ok()
            .and_then(|s| s.lines().find_map(|l| l.strip_prefix("Umask:").map(|v| u32::from_str_radix(v.trim(), 8).unwrap_or(0o022))))
            .unwrap_or(0o022);
        let tmp = tempfile::tempdir().unwrap();
        let dst = tmp.path().join("v.mp4");
        let s = Staged::next_to(&dst).unwrap();
        std::fs::write(s.path(), b"x").unwrap();
        s.publish(&dst).unwrap();
        assert_eq!(std::fs::metadata(&dst).unwrap().permissions().mode() & 0o777, 0o666 & !umask);
    }

    #[test]
    fn staged_outputs_publish_atomically_or_vanish() {
        let tmp = tempfile::tempdir().unwrap();
        let dst = tmp.path().join("a.mp4");
        std::fs::write(&dst, b"old").unwrap();
        let s = Staged::next_to(&dst).unwrap();
        assert!(s.path().to_string_lossy().ends_with(".mp4"));
        assert!(s.path().file_name().unwrap().to_string_lossy().starts_with(".mosio-tmp-"));
        std::fs::write(s.path(), b"new").unwrap();
        let unpublished = Staged::next_to(&dst).unwrap();
        let up = unpublished.path().to_path_buf();
        std::fs::write(&up, b"partial").unwrap();
        drop(unpublished);
        assert!(!up.exists());
        assert_eq!(std::fs::read(&dst).unwrap(), b"old");
        s.publish(&dst).unwrap();
        assert_eq!(std::fs::read(&dst).unwrap(), b"new");
        // a dead process's leftovers are swept
        std::fs::write(tmp.path().join(".a.mp4.tmp-999999999-abc.mp4"), b"x").unwrap();
        assert_eq!(sweep_stale_staged(tmp.path()), 1);
        std::fs::write(tmp.path().join(".mosio-tmp-999999999-abc.json"), b"x").unwrap();
        assert_eq!(sweep_stale_staged(tmp.path()), 1);
        assert_eq!(staged_pid(".mosio-tmp-42-xYz.mp4"), Some(42));
        assert_eq!(staged_pid("final.mp4"), None);
    }

    #[test]
    fn verbatim_paths_on_windows_only() {
        let p = std::env::temp_dir().join("x.mp4");
        let v = verbatim(&p);
        if cfg!(windows) {
            assert!(v.to_string_lossy().starts_with(r"\\?\"), "{}", v.display());
            assert_eq!(verbatim(&v), v, "already verbatim stays as is");
        } else {
            assert_eq!(v, p);
        }
    }

    #[test]
    fn long_output_paths_get_a_warning() {
        assert!(long_path_issue_for(Path::new(&"a".repeat(LONG_PATH_WARN - 1))).is_none());
        let w = long_path_issue_for(Path::new(&"a".repeat(LONG_PATH_WARN + 20))).unwrap();
        assert_eq!(w.code, "W_LONG_PATH");
        assert!(w.message.contains(&(LONG_PATH_WARN + 20).to_string()) && w.fix.contains("LongPathsEnabled"));
        // only Windows has the limit
        assert_eq!(long_path_issue(Path::new(&"a".repeat(400))).is_some(), cfg!(windows));
    }

    /// A destination deep enough that destination and staged name are over Windows' 259 characters (a reported
    /// `final-canvas.frames.json` case) publishes (relative `-o` is covered by the CLI test in CI).
    #[test]
    fn staged_outputs_publish_past_max_path() {
        let tmp = tempfile::tempdir().unwrap();
        let mut deep = tmp.path().to_path_buf();
        while deep.as_os_str().len() <= WIN_MAX_PATH {
            deep.push("a-rather-long-folder-name");
        }
        std::fs::create_dir_all(&deep).unwrap();
        for dst in [deep.join("final-canvas.frames.json"), deep.join("final-canvas.mp4")] {
            assert!(path_len(&dst) > WIN_MAX_PATH);
            let s = Staged::next_to(&dst).unwrap();
            assert!(s.path().file_name().unwrap().len() < 40, "{}", s.path().display());
            std::fs::write(s.path(), b"x").unwrap();
            s.publish(&dst).unwrap();
            assert_eq!(std::fs::read(&dst).unwrap(), b"x");
        }
    }

    /// The video is published first; a sidecar that cannot be published leaves the video in place and the error
    /// names the sidecar's source and destination. A video that cannot be published stays staged, with its path in
    /// the error.
    #[test]
    fn a_failed_sidecar_never_costs_the_video() {
        let tmp = tempfile::tempdir().unwrap();
        let out = tmp.path().join("v.mp4");
        let manifest = tmp.path().join("v.frames.json");
        let (video, side) = (Staged::next_to(&out).unwrap(), Staged::next_to(&manifest).unwrap());
        std::fs::write(video.path(), b"video").unwrap();
        std::fs::write(side.path(), b"{}").unwrap();
        let side_src = side.path().to_path_buf();
        // a destination the rename cannot replace: a non-empty directory
        let blocker = tmp.path().join("blocked.frames.json");
        std::fs::create_dir_all(blocker.join("x")).unwrap();
        let e = publish_video_and_sidecars(video, &out, vec![(side, &blocker)]).unwrap_err().to_string();
        assert_eq!(std::fs::read(&out).unwrap(), b"video", "{e}");
        assert!(e.starts_with("E_PUBLISH"), "{e}");
        assert!(e.contains("blocked.frames.json") && e.contains(&*side_src.file_name().unwrap().to_string_lossy()), "{e}");
        assert!(e.contains("the video itself was published"), "{e}");
        assert!(!side_src.exists(), "a failed sidecar is not left behind");
        // a stale sidecar is removed before the new video lands
        std::fs::write(&manifest, b"stale").unwrap();
        let (video, side) = (Staged::next_to(&out).unwrap(), Staged::next_to(&manifest).unwrap());
        std::fs::write(video.path(), b"v2").unwrap();
        std::fs::write(side.path(), b"fresh").unwrap();
        publish_video_and_sidecars(video, &out, vec![(side, &manifest)]).unwrap();
        assert_eq!((std::fs::read(&out).unwrap(), std::fs::read(&manifest).unwrap()), (b"v2".to_vec(), b"fresh".to_vec()));
        // the video itself fails: kept under a visible name, its path in the error
        let blocked_out = tmp.path().join("blocked.mp4");
        std::fs::create_dir_all(blocked_out.join("x")).unwrap();
        let video = Staged::next_to(&blocked_out).unwrap();
        std::fs::write(video.path(), b"keep me").unwrap();
        let e = publish_video_and_sidecars(video, &blocked_out, vec![]).unwrap_err().to_string();
        let kept = tmp.path().join(format!("blocked.unpublished-{}.mp4", std::process::id()));
        assert_eq!(std::fs::read(&kept).unwrap(), b"keep me", "{e}");
        assert!(e.contains("the finished file is kept at") && e.contains("blocked.unpublished-"), "{e}");
        // a kept file is not a staged leftover: the sweep leaves it
        assert_eq!(sweep_stale_staged(tmp.path()), 0);
        assert!(kept.exists());
    }

    #[test]
    fn output_runs_captures_and_honours_cancel() {
        let t = CancelToken::new();
        let o = output(Command::new("sh").args(["-c", "echo hi; echo err >&2"]), "sh", &t).unwrap();
        assert!(o.status.success());
        assert_eq!((o.stdout.as_slice(), o.stderr.as_slice()), (&b"hi\n"[..], &b"err\n"[..]));
        let c = t.child();
        let c2 = c.clone();
        let canceller = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            c2.cancel();
        });
        let t0 = std::time::Instant::now();
        let e = output(Command::new("sleep").arg("10"), "sleep", &c).unwrap_err();
        canceller.join().unwrap();
        assert!(e.to_string().starts_with("E_CANCELLED") && t0.elapsed() < Duration::from_secs(2));
        // a sibling of the cancelled token is unaffected
        assert!(output(&mut Command::new("true"), "true", &t.child()).is_ok());
    }

    /// SEC-13 class: no production code may build a fixed or guessable name under the shared temp dir
    /// (`temp_dir().join(...)`); scratch space is a `TempDir` / `tempfile` (unique, 0700, created exclusively).
    /// A file that holds only tests: `*_tests.rs`, a module's `tests.rs`, or anything under a module's `tests/`.
    fn is_test_file(p: &std::path::Path) -> bool {
        let name = p.to_string_lossy();
        name.ends_with("_tests.rs") || p.file_name().is_some_and(|n| n == "tests.rs") || p.components().any(|c| c.as_os_str() == "tests")
    }

    #[test]
    fn production_code_never_joins_a_fixed_name_onto_the_temp_dir() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let mut checked = 0;
        for krate in ["mosio", "mosio-agent"] {
            let mut stack = vec![root.join(krate).join("src")];
            while let Some(d) = stack.pop() {
                for e in std::fs::read_dir(&d).unwrap().flatten() {
                    let p = e.path();
                    if p.is_dir() {
                        stack.push(p);
                    } else if p.extension().is_some_and(|x| x == "rs") && !is_test_file(&p) {
                        let text = std::fs::read_to_string(&p).unwrap();
                        let prod = text.split("#[cfg(test)]").next().unwrap();
                        checked += 1;
                        assert!(!prod.contains("temp_dir().join("), "{} joins a fixed name onto temp_dir()", p.display());
                    }
                }
            }
        }
        assert!(checked > 30, "scanned {checked} files");
    }
}
