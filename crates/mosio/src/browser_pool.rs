//! Warm Chromium processes kept between the renders of a long-lived mosio (the render daemon, `daemon.rs`), so a
//! render does not pay for starting the browser (about 0.3 s on Linux, more on Windows).
//!
//! A browser is launched by the pool's own thread, which lives as long as the pool: a browser dies with the thread
//! that started it (`lifecycle::harden`), and the render threads that borrow it come and go. A borrowed browser gets
//! the job's cancel token and a new browser context, so nothing a page stored in an earlier job (cookies, storage,
//! caches) is visible to the next one; every render also serves its files from a new origin. A browser comes back to
//! the pool only alive; one that crashed is dropped and the next borrower gets a new one.

use crate::cdp::Browser;
use crate::lifecycle::{CancelToken, LockRecover};
use anyhow::{Result, anyhow};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, mpsc};

type Launch = (PathBuf, Vec<String>, mpsc::Sender<Result<Browser>>);

pub struct BrowserPool {
    launcher: Mutex<mpsc::Sender<Launch>>,
    idle: Mutex<Vec<Idle>>,
    max_idle: usize,
}

struct Idle {
    chrome: PathBuf,
    flags: Vec<String>,
    b: Browser,
}

impl BrowserPool {
    /// A pool that keeps at most `max_idle` browsers between jobs.
    pub fn new(max_idle: usize) -> Result<Arc<BrowserPool>> {
        let (tx, rx) = mpsc::channel::<Launch>();
        std::thread::Builder::new().name("mosio-browser-launcher".into()).spawn(move || {
            for (chrome, flags, reply) in rx {
                let _ = reply.send(Browser::launch_with(&chrome, &flags, CancelToken::new()));
            }
        })?;
        Ok(Arc::new(BrowserPool { launcher: Mutex::new(tx), idle: Mutex::new(Vec::new()), max_idle }))
    }

    /// A browser for one job: a kept one started with the same binary and flags, else a new one.
    pub fn take(&self, chrome: &Path, flags: &[String], job: CancelToken) -> Result<Browser> {
        let kept = {
            let mut idle = self.idle.lock_or_recover();
            let i = idle.iter().position(|x| x.chrome == chrome && x.flags == flags);
            i.map(|i| idle.swap_remove(i).b)
        };
        let mut b = match kept.filter(|b| !b.is_dead()) {
            Some(b) => b,
            None => self.launch(chrome, flags)?,
        };
        b.set_cancel(job);
        b.fresh_context()?;
        Ok(b)
    }

    /// Launch a browser on the pool's thread (also the replacement for one that crashed during a job).
    pub fn launch(&self, chrome: &Path, flags: &[String]) -> Result<Browser> {
        let (tx, rx) = mpsc::channel();
        self.launcher
            .lock_or_recover()
            .send((chrome.to_path_buf(), flags.to_vec(), tx))
            .map_err(|_| anyhow!("E_INTERNAL: the browser launcher stopped"))?;
        rx.recv().map_err(|_| anyhow!("E_INTERNAL: the browser launcher stopped"))?
    }

    /// Give a browser back after its job. A dead one is dropped; beyond `max_idle` the oldest kept one is closed.
    pub fn put(&self, chrome: &Path, flags: &[String], mut b: Browser) {
        if b.is_dead() {
            return;
        }
        b.set_cancel(CancelToken::new());
        let closed = {
            let mut idle = self.idle.lock_or_recover();
            idle.push(Idle { chrome: chrome.to_path_buf(), flags: flags.to_vec(), b });
            if idle.len() > self.max_idle { Some(idle.remove(0)) } else { None }
        };
        drop(closed);
    }

    /// Close every kept browser.
    pub fn clear(&self) {
        let all = std::mem::take(&mut *self.idle.lock_or_recover());
        drop(all);
    }
}

static CURRENT: OnceLock<Arc<BrowserPool>> = OnceLock::new();

/// The pool of this process: set once by the render daemon; None in a one-shot command (renders launch their own).
pub fn current() -> Option<Arc<BrowserPool>> {
    CURRENT.get().cloned()
}

/// Make `pool` the process's pool (the render daemon, at start).
pub fn install(pool: Arc<BrowserPool>) {
    let _ = CURRENT.set(pool);
}
