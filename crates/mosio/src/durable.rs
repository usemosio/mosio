//! Deferred durability for the writes of one locked project operation.
//!
//! Every atomic write used to end with an `fsync` of the file and of its directory: about 18 journal commits for one
//! note. Inside [`batch`] those two calls are postponed and made once, by [`flush`], with one `syncfs` per filesystem
//! (Linux) or an `fsync` of each file and directory (elsewhere). The files are still written to a temp name and renamed,
//! so a reader never sees a partial file; only *when they reach the disk* changes.
//!
//! Crash-safety ordering for a revision (`Store::record`). Everything the revision points at is written first and
//! deferred: the blobs, the tree objects, the revision file, the reflog line, and the project files themselves. Then
//! [`flush`] makes all of it durable, renames included. Only then is the ref (`.mosio/refs/heads/<take>`, or HEAD when
//! detached) replaced, by temp file + rename with its own fsync and directory fsync ([`strict`]). So a ref that is on the
//! disk always points at a revision whose objects and record are on the disk too; a crash before the ref moves leaves the
//! old HEAD and some unreferenced objects (swept as garbage), never a HEAD that names missing or partial data. After the
//! ref, anything still deferred (the idempotency index, the pending-ops cleanup) is flushed when the batch ends, before
//! the project lock is released. Files that can be rebuilt (the stat index) are written with no fsync at all.

use anyhow::Result;
#[cfg(unix)]
use std::cell::{Cell, RefCell};

/// more deferred files than this are flushed early: each one holds two descriptors until then
#[cfg(unix)]
const MAX_PENDING: usize = 64;

#[cfg(unix)]
pub(crate) struct Deferred {
    pub(crate) file: std::fs::File,
    pub(crate) dir: std::os::fd::OwnedFd,
}

#[cfg(unix)]
thread_local! {
    static DEPTH: Cell<usize> = const { Cell::new(0) };
    static SUSPENDED: Cell<bool> = const { Cell::new(false) };
    static PENDING: RefCell<Vec<Deferred>> = const { RefCell::new(Vec::new()) };
}

#[cfg(all(test, unix))]
thread_local! {
    static EVENTS: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Test hook: what the write path did, in order (`deferred <path>`, `synced <path>`, `flush`).
#[cfg(all(test, unix))]
pub(crate) fn event(e: String) {
    EVENTS.with(|v| v.borrow_mut().push(e));
}

#[cfg(all(test, unix))]
pub(crate) fn take_events() -> Vec<String> {
    EVENTS.with(|v| std::mem::take(&mut *v.borrow_mut()))
}

/// Whether a write may be deferred right now (inside [`batch`], not inside [`strict`]).
#[cfg(unix)]
pub(crate) fn active() -> bool {
    DEPTH.with(Cell::get) > 0 && !SUSPENDED.with(Cell::get)
}

/// Run `f` with the durability of its atomic writes deferred to [`flush`]; the outermost batch flushes when it ends,
/// also when `f` failed (what it did write is then the rolled-back state).
pub fn batch<T>(f: impl FnOnce() -> Result<T>) -> Result<T> {
    #[cfg(unix)]
    {
        DEPTH.with(|d| d.set(d.get() + 1));
        let r = f();
        let outer = DEPTH.with(|d| {
            d.set(d.get() - 1);
            d.get() == 0
        });
        if outer {
            let flushed = flush();
            return match (r, flushed) {
                (Ok(v), Ok(())) => Ok(v),
                (Err(e), _) | (Ok(_), Err(e)) => Err(e),
            };
        }
        r
    }
    #[cfg(not(unix))]
    {
        f()
    }
}

/// Run `f` with every write synced the old way, one at a time (the ref move that must come last).
pub fn strict<T>(f: impl FnOnce() -> T) -> T {
    #[cfg(unix)]
    {
        let was = SUSPENDED.with(|s| s.replace(true));
        let r = f();
        SUSPENDED.with(|s| s.set(was));
        r
    }
    #[cfg(not(unix))]
    {
        f()
    }
}

/// Make every deferred write durable: contents and directory entries.
pub fn flush() -> Result<()> {
    #[cfg(unix)]
    {
        let items = PENDING.with(|p| std::mem::take(&mut *p.borrow_mut()));
        #[cfg(all(test, unix))]
        event("flush".into());
        if items.is_empty() {
            return Ok(());
        }
        sync_all(&items)
    }
    #[cfg(not(unix))]
    {
        Ok(())
    }
}

/// Postpone the sync of a written and renamed file and of its directory.
#[cfg(unix)]
pub(crate) fn defer(item: Deferred) -> Result<()> {
    let full = PENDING.with(|p| {
        let mut p = p.borrow_mut();
        p.push(item);
        p.len() >= MAX_PENDING
    });
    if full { flush() } else { Ok(()) }
}

#[cfg(unix)]
fn sync_all(items: &[Deferred]) -> Result<()> {
    use std::os::fd::AsRawFd;
    #[cfg(target_os = "linux")]
    {
        // one journal commit per filesystem covers every file and rename on it
        let mut seen: Vec<u64> = Vec::new();
        let mut ok = true;
        for it in items {
            let Ok(md) = it.file.metadata() else {
                ok = false;
                break;
            };
            let dev = std::os::unix::fs::MetadataExt::dev(&md);
            if seen.contains(&dev) {
                continue;
            }
            seen.push(dev);
            // SAFETY: syncfs on a descriptor this function holds open.
            if unsafe { libc::syncfs(it.file.as_raw_fd()) } != 0 {
                ok = false;
                break;
            }
        }
        if ok {
            return Ok(());
        }
    }
    for it in items {
        it.file.sync_all()?;
        // SAFETY: fsync on a descriptor this function holds open.
        unsafe { libc::fsync(it.dir.as_raw_fd()) };
    }
    Ok(())
}
