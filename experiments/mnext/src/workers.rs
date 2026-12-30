//! What decides how a video is shared out among workers, and what the workers share while they draw it.
use std::sync::atomic::{AtomicU64, Ordering::SeqCst};

/// Set when the page's HTML or a style sheet names an animation or a transition. Those start when a style changes,
/// so a worker that begins in the middle of the video first goes through the frames before its own.
pub(crate) static TIMED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// A page with `will-change`: how a frame looks depends on the frames before it (the raster scale of a layer).
pub(crate) static HISTORY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub(crate) fn note_history(text: &str) { if text.contains("will-change") || text.contains("willChange") { HISTORY.store(true, std::sync::atomic::Ordering::Relaxed); } }
pub(crate) fn note_timed(text: &[u8]) { let t = String::from_utf8_lossy(text); note_history(&t); if t.contains("@keyframes") || t.contains("transition") || t.contains("animation") { TIMED.store(true, std::sync::atomic::Ordering::Relaxed); } }

/// What the workers that take pieces of a video share: the number of the next piece and, for a page whose pieces are
/// checked where they meet, what the first frame of each piece looked like to the worker that jumped to it and to the
/// one that came to it from the frame before.
pub(crate) struct Pieces { pub(crate) next: &'static AtomicU64, pub(crate) bad: &'static AtomicU64, pub(crate) seams: &'static [AtomicU64] }
pub(crate) static PIECES: std::sync::OnceLock<Pieces> = std::sync::OnceLock::new();
impl Pieces {
    /// In memory that a forked process shares with this one or, with a file, any process that opens it.
    #[cfg(unix)]
    pub(crate) fn shared(frames: u32, file: Option<&std::path::Path>) -> Pieces {
        use std::os::fd::AsRawFd;
        let n = 2 + 2 * frames as usize;
        let file = file.map(|f| { let f = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).open(f).unwrap(); f.set_len(n as u64 * 8).unwrap(); f });
        let (kind, fd) = match &file { Some(f) => (libc::MAP_SHARED, f.as_raw_fd()), None => (libc::MAP_SHARED | libc::MAP_ANONYMOUS, -1) };
        // SAFETY: a fresh mapping of that many words, aligned to a page, zeros to begin with, never taken away
        let all = unsafe {
            let p = libc::mmap(std::ptr::null_mut(), n * 8, libc::PROT_READ | libc::PROT_WRITE, kind, fd, 0);
            assert!(p != libc::MAP_FAILED);
            std::slice::from_raw_parts(p as *const AtomicU64, n)
        };
        Pieces { next: &all[0], bad: &all[1], seams: &all[2..] }
    }
    /// Windows: this process's own memory, which is enough for its one worker (see `workers` in `main`).
    #[cfg(windows)]
    pub(crate) fn shared(frames: u32, file: Option<&std::path::Path>) -> Pieces {
        assert!(file.is_none(), "MNEXT_PIECES: processes do not share memory on Windows yet");
        let all: &'static [AtomicU64] = Box::leak((0..2 + 2 * frames as usize).map(|_| AtomicU64::new(0)).collect::<Box<[_]>>());
        Pieces { next: &all[0], bad: &all[1], seams: &all[2..] }
    }
    pub(crate) fn take(&self, len: u32, frames: u32) -> Option<(u32, u32, u32)> {
        let i = self.next.fetch_add(1, SeqCst) as u32;
        (i < frames.div_ceil(len)).then(|| (i, i * len, ((i + 1) * len).min(frames)))
    }
    /// Frame `f`, the first of a piece, as drawn after a jump or after the frame before it.
    pub(crate) fn seam(&self, f: u32, jumped: bool, pixels: &[u8]) {
        let mut h = 0xcbf29ce484222325u64;
        for c in pixels.chunks_exact(8) { h = (h.rotate_left(5) ^ u64::from_le_bytes(c.try_into().unwrap())).wrapping_mul(0x517cc1b727220a95); }
        let (h, at) = (h | 1, 2 * f as usize);
        self.seams[at + jumped as usize].store(h, SeqCst);
        let other = self.seams[at + !jumped as usize].load(SeqCst);
        if other != 0 && other != h { self.bad.store(1, SeqCst); }
    }
}
/// Set for a second go at a page whose frames turned out to depend on the ones before: every worker goes through all of
/// them up to its share.
pub(crate) fn straight() -> bool { std::env::var_os("MNEXT_STRAIGHT").is_some() }
