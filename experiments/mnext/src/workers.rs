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
    pub(crate) fn forked(frames: u32) -> Pieces {
        let n = words(frames);
        // SAFETY: a fresh mapping of that many words, aligned to a page, zeros to begin with, never taken away
        Pieces { look: false, words: Words::Forked(unsafe {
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
        if other != 0 && other != h { self.words()[1].store(1, SeqCst); }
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
