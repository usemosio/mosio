//! What decides how a video is shared out among workers, and what the workers share while they draw it.
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering::SeqCst};

/// Set when the page's HTML or a style sheet names an animation or a transition. Those start when a style changes,
/// so a worker that begins in the middle of the video first goes through the frames before its own.
pub(crate) static TIMED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// A page with `will-change`: how a frame looks depends on the frames before it (the raster scale of a layer).
pub(crate) static HISTORY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub(crate) fn note_history(text: &str) { if text.contains("will-change") || text.contains("willChange") { HISTORY.store(true, std::sync::atomic::Ordering::Relaxed); } }
pub(crate) fn note_timed(text: &[u8]) { let t = String::from_utf8_lossy(text); note_history(&t); if t.contains("@keyframes") || t.contains("transition") || t.contains("animation") { TIMED.store(true, std::sync::atomic::Ordering::Relaxed); } }

/// What the workers that take pieces of a video share: the number of the next piece and, for a page whose pieces are
/// checked where they meet (`look`), what the first frame of each piece looked like to the worker that jumped to it and
/// to the one that came to it from the frame before.
pub(crate) struct Pieces { words: Words, pub(crate) look: bool }
enum Words { #[cfg(unix)] Forked(&'static [AtomicU64]), File(Table) }
static PIECES: std::sync::RwLock<Option<std::sync::Arc<Pieces>>> = std::sync::RwLock::new(None);
/// The table this process takes pieces from, once it shares the video.
pub(crate) fn pieces() -> Option<std::sync::Arc<Pieces>> { PIECES.read().unwrap().clone() }
pub(crate) fn set_pieces(p: Option<Pieces>) -> Option<std::sync::Arc<Pieces>> { *PIECES.write().unwrap() = p.map(std::sync::Arc::new); pieces() }
impl Pieces {
    /// In memory that a forked process shares with this one.
    #[cfg(unix)]
    pub(crate) fn forked(frames: u32, look: bool) -> Pieces {
        let n = words(frames);
        // SAFETY: a fresh mapping of that many words, aligned to a page, zeros to begin with, never taken away
        Pieces { look, words: Words::Forked(unsafe {
            let p = libc::mmap(std::ptr::null_mut(), n * 8, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED | libc::MAP_ANONYMOUS, -1, 0);
            assert!(p != libc::MAP_FAILED);
            std::slice::from_raw_parts(p as *const AtomicU64, n)
        }) }
    }
    /// In a file that every worker maps.
    pub(crate) fn of(table: Table, look: bool) -> Pieces { Pieces { words: Words::File(table), look } }
    fn words(&self) -> &[AtomicU64] { match &self.words { #[cfg(unix)] Words::Forked(w) => w, Words::File(t) => t.words() } }
    /// Whether two workers drew the first frame of a piece differently.
    pub(crate) fn bad(&self) -> bool { self.words()[1].load(SeqCst) != 0 }
    pub(crate) fn take(&self, len: u32, frames: u32) -> Option<(u32, u32, u32)> {
        let i = self.words()[0].fetch_add(1, SeqCst) as u32;
        (i < frames.div_ceil(len)).then(|| (i, i * len, ((i + 1) * len).min(frames)))
    }
    /// Frame `f`, the first of a piece, as drawn after a jump or after the frame before it.
    pub(crate) fn seam(&self, f: u32, jumped: bool, pixels: &[u8]) {
        let mut h = 0xcbf29ce484222325u64;
        for c in pixels.chunks_exact(8) { h = (h.rotate_left(5) ^ u64::from_le_bytes(c.try_into().unwrap())).wrapping_mul(0x517cc1b727220a95); }
        let (h, at) = (h | 1, 2 * f as usize);
        let seams = &self.words()[2..];
        seams[at + jumped as usize].store(h, SeqCst);
        let other = seams[at + !jumped as usize].load(SeqCst);
        if other != 0 && other != h { if std::env::var_os("UJI_GOON").is_none() { self.words()[1].store(1, SeqCst); } eprintln!("uji-seam frame {f} differs (this one jumped: {jumped})"); }
    }
}
/// How many words the table of a video has: see `Pieces`.
fn words(frames: u32) -> usize { 2 + 2 * frames as usize }

/// The table of the pieces in a file, for workers that are not copies of this process: each maps the file.
pub(crate) struct Table { map: memmap2::MmapRaw, len: usize }
impl Table {
    /// A new table of zeros. Made at its full size before any worker opens it: Windows does not let the size of a
    /// mapped file change.
    pub(crate) fn create(frames: u32, file: &Path) -> std::io::Result<Table> {
        std::fs::File::create(file)?.set_len(words(frames) as u64 * 8)?;
        Table::open(frames, file)
    }
    pub(crate) fn open(frames: u32, file: &Path) -> std::io::Result<Table> {
        let len = words(frames);
        let f = std::fs::OpenOptions::new().read(true).write(true).open(file)?;
        assert_eq!(f.metadata()?.len(), len as u64 * 8, "{}: not the table of this video", file.display());
        Ok(Table { map: memmap2::MmapOptions::new().len(len * 8).map_raw(&f)?, len })
    }
    fn words(&self) -> &[AtomicU64] {
        // SAFETY: the mapping has that many words, is aligned to a page and lives as long as `self`; every process
        // reads and writes it through atomics alone
        unsafe { std::slice::from_raw_parts(self.map.as_mut_ptr() as *const AtomicU64, self.len) }
    }
    /// Whether two workers drew the first frame of a piece differently.
    pub(crate) fn bad(&self) -> bool { self.words()[1].load(SeqCst) != 0 }
    /// The first piece to hand out.
    pub(crate) fn from(self, piece: u32) -> Table { self.words()[0].store(piece as u64, SeqCst); self }
}

/// Takes a file of a worker away. On Windows a file stays while another process has it open, and an encoder whose
/// worker stopped, or a virus scanner, can have it for a moment longer.
pub(crate) fn remove(file: impl AsRef<Path>) {
    for _ in 0..if cfg!(windows) { 20 } else { 1 } {
        match std::fs::remove_file(&file) { Err(e) if e.kind() != std::io::ErrorKind::NotFound => std::thread::sleep(std::time::Duration::from_millis(if cfg!(windows) { 50 } else { 0 })), _ => return }
    }
}

/// Set for a second go at a page whose frames turned out to depend on the ones before: every worker goes through all of
/// them up to its share.
pub(crate) fn straight() -> bool { std::env::var_os("MNEXT_STRAIGHT").is_some() }

/// (trial) a stamp of the clock, to see where the time outside the drawing goes
pub(crate) fn stamp(what: &str) {
    if std::env::var_os("UJI_TIME").is_some() { eprintln!("uji-t {} {} {what}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis(), std::process::id()); }
}

/// (trial) Frames shared out one by one among the copies of a process. The video is still encoded in pieces of a fixed
/// length, each by the worker that took it, so the file does not depend on who drew what. A worker without a piece
/// draws frames of another one's piece and leaves them, as the encoder takes them, in memory both can see.
#[cfg(unix)]
pub(crate) struct Share { words: &'static [AtomicU64], pixels: *mut u8, slots: usize, spare: usize, size: usize, pub frames: u32, pub len: u32 }
#[cfg(unix)]
unsafe impl Sync for Share {}
#[cfg(unix)]
unsafe impl Send for Share {}
#[cfg(unix)]
static SHARE: std::sync::OnceLock<Share> = std::sync::OnceLock::new();
#[cfg(unix)]
pub(crate) fn share() -> Option<&'static Share> { SHARE.get() }
#[cfg(unix)]
const FREE: u64 = 0;
#[cfg(unix)]
const TAKEN: u64 = 1;
#[cfg(unix)]
const DONE: u64 = 2;
#[cfg(unix)]
const SLOT: u64 = 3;
/// A run of frames shorter than this is left to the one who draws there: a jump costs a frame drawn twice.
#[cfg(unix)]
pub(crate) const SPLIT: u32 = 6;
/// And one shorter than this is not worth a new copy of the page.
#[cfg(unix)]
pub(crate) const FRESH: u32 = 16;
/// Set by a worker that has only frames behind it: a new copy of the page is to take over.
pub(crate) static RETIRED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
#[cfg(unix)]
impl Share {
    pub(crate) fn start(frames: u32, len: u32, size: usize, workers: usize) -> &'static Share {
        let slots = std::env::var("UJI_SLOTS").ok().and_then(|v| v.parse().ok()).unwrap_or(((200usize << 20) / size).clamp(4, 2 * len as usize)) + workers;
        let n = frames as usize + frames.div_ceil(len) as usize + slots + 1;
        // SAFETY: fresh mappings, zeros to begin with, never taken away
        let map = |bytes: usize| unsafe {
            let p = libc::mmap(std::ptr::null_mut(), bytes, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED | libc::MAP_ANONYMOUS, -1, 0);
            assert!(p != libc::MAP_FAILED);
            p
        };
        let words = unsafe { std::slice::from_raw_parts(map(n * 8) as *const AtomicU64, n) };
        SHARE.get_or_init(|| Share { words, pixels: map(slots * size) as *mut u8, slots, spare: workers, size, frames, len })
    }
    fn frame(&self, f: u32) -> &AtomicU64 { &self.words[f as usize] }
    fn piece(&self, i: u32) -> &AtomicU64 { &self.words[(self.frames + i) as usize] }
    fn slot(&self, k: usize) -> &AtomicU64 { &self.words[(self.frames + self.count()) as usize + k] }
    fn count(&self) -> u32 { self.frames.div_ceil(self.len) }
    /// A worker has died: what it had taken is never done, so nobody is to wait for it.
    pub(crate) fn stop(&self) { self.words[self.words.len() - 1].store(1, SeqCst); }
    pub(crate) fn stopped(&self) -> bool { self.words[self.words.len() - 1].load(SeqCst) != 0 }
    /// Whether nobody has begun frame `f`.
    pub(crate) fn is_free(&self, f: u32) -> bool { f < self.frames && self.frame(f).load(SeqCst) == FREE }
    /// Whether the one who encodes `f` waits for it: all before it in its piece is encoded.
    fn awaited(&self, f: u32) -> bool { f < self.frames && (f / self.len * self.len..f).all(|g| self.frame(g).load(SeqCst) == DONE) }
    fn first(a: &AtomicU64) -> bool { a.compare_exchange(FREE, TAKEN, SeqCst, SeqCst).is_ok() }
    pub(crate) fn claim(&self, f: u32) -> bool { Self::first(self.frame(f)) }
    pub(crate) fn range(&self, i: u32) -> (u32, u32) { (i * self.len, ((i + 1) * self.len).min(self.frames)) }
    /// The next piece for a worker that is at frame `at`: the one it comes to, or one in the middle of the longest
    /// stretch nobody has begun. `on`: a worker that cannot jump takes the first one after it. `used`: one that has
    /// drawn, which only goes on: what a page shows can depend on what came after it (`Err`: there are only pieces behind).
    pub(crate) fn take(&self, at: u32, on: bool, used: bool) -> Result<Option<u32>, ()> {
        let here = at / self.len;
        let free = |i: &u32| self.piece(*i).load(SeqCst) == FREE;
        // (for a test: always the last one left, so that every piece is come to from behind)
        let back = std::env::var_os("UJI_BACK").is_some();
        if !back && at % self.len == 0 && here < self.count() && Self::first(self.piece(here)) { return Ok(Some(here)); }
        loop {
            let from = if used || on { at.div_ceil(self.len) } else { 0 };
            let i = if on || back { #[allow(unused_mut)] let mut all = from..self.count(); if back { all.rev().find(free) } else { all.find(free) } } else { middle((0..self.count()).map(|i| i >= from && free(&i)), 1) };
            let Some(i) = i else { return if !on && used && (0..self.count()).any(|i| free(&i)) { Err(()) } else { Ok(None) } };
            if Self::first(self.piece(i)) { return Ok(Some(i)); }
        }
    }
    /// A frame to go on from in a piece that somebody else draws.
    pub(crate) fn help(&self, from: u32, least: u32) -> Option<u32> {
        // (runs end where a piece does: the next one may not be begun)
        let (mut best, mut size) = (None, least - 1);
        for i in from / self.len..self.count() {
            if self.piece(i).load(SeqCst) == FREE { continue; }
            let (lo, hi) = self.range(i);
            let lo = lo.max(from);
            let mut a = lo;
            while a < hi {
                let mut b = a;
                while b < hi && self.frame(b).load(SeqCst) == FREE { b += 1; }
                if b - a > size { (best, size) = (Some(a + (b - a) / 2), b - a); }
                a = b + 1;
            }
        }
        best
    }
    /// Whether there are frames nobody has begun.
    pub(crate) fn left(&self) -> bool { self.help(0, SPLIT).is_some() || (0..self.count()).any(|i| self.piece(i).load(SeqCst) == FREE) }
    pub(crate) fn done(&self, f: u32) { self.frame(f).store(DONE, SeqCst); }
    /// A place for a frame, to be asked for before the frame is taken: whoever waits for one goes on encoding.
    /// One for every worker is kept back for a frame that is waited for, so that frames whose turn has not come cannot
    /// take all the places and stop everybody.
    pub(crate) fn place(&self, at: u32) -> Option<usize> { (if self.awaited(at) { 0 } else { self.spare }..self.slots).rev().find(|k| Self::first(self.slot(*k))) }
    /// Leaves a frame at a place for the one who encodes it.
    pub(crate) fn leave(&self, f: u32, k: usize, planes: &[u8]) {
        assert_eq!(planes.len(), self.size);
        // SAFETY: the place is this worker's until the frame is said to be there
        unsafe { std::ptr::copy_nonoverlapping(planes.as_ptr(), self.pixels.add(k * self.size), self.size) };
        self.frame(f).store(SLOT + k as u64, SeqCst);
    }
    /// Whether frame `f` is drawn; its pixels go to `to` if they were left here.
    pub(crate) fn fetch(&self, f: u32, to: impl FnOnce(&[u8])) -> bool {
        match self.frame(f).load(SeqCst) {
            FREE | TAKEN => false,
            DONE => true,
            s => {
                let k = (s - SLOT) as usize;
                // SAFETY: written before the frame was said to be there, and not again before it is given back
                to(unsafe { std::slice::from_raw_parts(self.pixels.add(k * self.size), self.size) });
                self.frame(f).store(DONE, SeqCst);
                self.slot(k).store(FREE, SeqCst);
                true
            }
        }
    }
}
/// The middle of the longest run of `true`, if it is at least `least` long.
#[cfg(unix)]
fn middle(free: impl Iterator<Item = bool>, least: u32) -> Option<u32> {
    let (mut best, mut run) = ((0, 0), 0);
    for (i, f) in (0u32..).zip(free) {
        run = if f { run + 1 } else { 0 };
        if run > best.0 { best = (run, i + 1 - run); }
    }
    (best.0 >= least).then_some(best.1 + best.0 / 2)
}

/// Whether frames are shared out one by one.
pub(crate) fn shared() -> bool { #[cfg(unix)] { share().is_some() } #[cfg(not(unix))] { false } }

/// Where this copy starts and what the files of the pieces are called.
#[cfg(unix)]
pub(crate) static PLACE: std::sync::OnceLock<(u32, String)> = std::sync::OnceLock::new();
