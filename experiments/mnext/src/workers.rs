//! What decides how a video is shared out among workers, and what the workers share while they draw it.
use crate::share::{self, Guess, Out, Pace, Runs};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering::SeqCst};

/// Set when the page's HTML or a style sheet names an animation or a transition. Those start when a style changes,
/// so a worker that begins in the middle of the video first goes through the frames before its own.
pub(crate) static TIMED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// A page with `will-change`: how a frame looks depends on the frames before it (the raster scale of a layer).
pub(crate) fn timed() -> bool { TIMED.load(SeqCst) || HISTORY.load(SeqCst) }
pub(crate) static HISTORY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub(crate) fn note_history(text: &str) { if text.contains("will-change") || text.contains("willChange") { HISTORY.store(true, std::sync::atomic::Ordering::Relaxed); } }
/// A page with a media query about the resolution.
pub(crate) static RATIO: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
fn note_ratio(text: &str) { if text.split("@media").skip(1).any(|q| { let q = q.split('{').next().unwrap().to_ascii_lowercase(); q.contains("resolution") || q.contains("pixel-ratio") }) { RATIO.store(true, std::sync::atomic::Ordering::Relaxed); } }
pub(crate) fn note_timed(text: &[u8]) { let t = String::from_utf8_lossy(text); note_history(&t); note_ratio(&t); if t.contains("@keyframes") || t.contains("transition") || t.contains("animation") { TIMED.store(true, std::sync::atomic::Ordering::Relaxed); } }

/// What the workers that take pieces of a video share: the number of the next piece or, for a page whose workers are
/// compared where they meet (`look`), who draws which frames (src/share.rs) and what the first frame of each run looked
/// like to the worker that jumped to it and to the one that came to it from the frame before (`Seam`).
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
    pub(crate) fn of(table: Table) -> Pieces { Pieces { look: table.words()[LOOK].load(SeqCst) != 0, words: Words::File(table) } }
    fn words(&self) -> &[AtomicU64] { match &self.words { #[cfg(unix)] Words::Forked(w) => w, Words::File(t) => t.words() } }
    /// Whether it is known by now that a worker drew something wrong.
    pub(crate) fn bad(&self) -> bool { self.words()[BAD].load(SeqCst) != 0 }
    /// The same when all workers are done, and nothing is left to be found.
    pub(crate) fn wrong(&self) -> bool { wrong(self.words()) }
    /// A worker needed something of a frame it only went through: no other can be right about it either.
    pub(crate) fn spoil(&self) { self.words()[BAD].store(1, SeqCst); }
    fn take(&self, len: u32, frames: u32) -> Option<(u32, u32, u32)> {
        let i = self.words()[NEXT].fetch_add(1, SeqCst) as u32;
        (i < frames.div_ceil(len)).then(|| (i, i * len, ((i + 1) * len).min(frames)))
    }
    /// What a worker draws next, for the video `out`.
    pub(crate) fn next(&self, out: &str, len: u32, frames: u32, pace: Pace) -> Option<(u32, u32, Out)> {
        if self.look { return self.runs().next(pace).map(|lo| (lo, frames, Out::Pieces(out.into()))); }
        self.take(len, frames).map(|(i, lo, hi)| (lo, hi, Out::File(format!("{out}.seg{i}.mp4"))))
    }
    pub(crate) fn runs(&self) -> Runs<'_> { runs(self.words()) }
    /// Whether a worker draws frame `f` only to compare it with who comes there from the frame before.
    pub(crate) fn probed(&self, f: u32) -> bool { f != 0 && self.words()[PROBE].load(SeqCst) == f as u64 }
    /// Counts the reports of workers that are copies.
    pub(crate) fn reports(&self) -> &AtomicU64 { &self.words()[REPORTS] }
    /// Frame `f`, the first of a run, as drawn after a jump or after the frame before it: the hash of its picture and
    /// of each WebGL canvas, and a bit for each canvas that drawings are missing from, which it can only be since `from`,
    /// the frame this worker jumped to last.
    pub(crate) fn seam(&self, f: u32, jumped: bool, look: u64, canvases: &[u64], lacking: u64, from: u32) {
        let s = Seam::of(self.words(), f);
        for k in 0..canvases.len().min(CANVASES) {
            // (the last place is for all the canvases there are from there on)
            let all = if k + 1 == CANVASES { &canvases[k..] } else { &canvases[k..k + 1] };
            s.0[Seam::LOOKS + 2 * k + jumped as usize].store(all.iter().fold(0, |h: u64, c| h.rotate_left(5) ^ c) | 1, SeqCst);
        }
        if jumped {
            s.0[Seam::WHOLE].store(!lacking, SeqCst);
        } else {
            s.0[Seam::LACKING].store(lacking, SeqCst);
            s.0[Seam::FROM].store(from as u64, SeqCst);
        }
        s.0[jumped as usize].store(look | 1, SeqCst);
        let other = s.0[!jumped as usize].load(SeqCst);
        if other != 0 && other != look | 1 { self.spoil(); }
    }
    /// The worker that jumped to frame `f` shows these canvases (a bit each) with drawings missing from them: they have to
    /// be what the other worker had there after all, as where a page draws over all of a canvas without clearing it.
    pub(crate) fn needed(&self, f: u32, canvases: u64) { Seam::of(self.words(), f).0[Seam::NEEDED].fetch_or(canvases, SeqCst); }
}

/// The words the table begins with: the next piece;
const NEXT: usize = 0;
/// whether it is known that something was drawn wrong;
const BAD: usize = 1;
/// whether the workers draw runs, and not one piece after the other;
const LOOK: usize = 2;
/// and the frames of a piece and of the video.
const LEN: usize = 3;
const FRAMES: usize = 4;
/// Where the workers are copies of one process (src/ahead.rs): the frame that one of them draws only to be compared.
const PROBE: usize = 5;
/// Of such workers too: a bit for each that has nothing left to do (`Runs::idle`);
const IDLE: usize = 6;
/// and how many have left a report.
const REPORTS: usize = 7;
const HEAD: usize = 8;
/// After those come the words of `Seam` for every frame, and then those of `Runs`.
fn runs(words: &[AtomicU64]) -> Runs<'_> {
    let frames = (words.len() - HEAD) / (Seam::WORDS + share::WORDS);
    Runs { words: &words[HEAD + frames * Seam::WORDS..], frames: words[FRAMES].load(SeqCst) as u32, len: words[LEN].load(SeqCst) as u32, probe: &words[PROBE], idle: &words[IDLE] }
}

/// How many WebGL canvases are told apart where two workers meet.
const CANVASES: usize = 12;
/// The bit of the `k`th canvas.
pub(crate) fn canvas_bit(k: usize) -> u64 { 1 << k.min(CANVASES - 1) }
/// The words about one frame in the table: the hash of its picture as drawn after the frame before it, and after a jump;
/// for the worker that jumped, the canvases it shows with drawings missing, and those that nothing is missing from; for
/// the other, the canvases drawings are missing from, and the frame it had jumped to; and two hashes for each canvas, in
/// the order of the first two.
struct Seam<'a>(&'a [AtomicU64]);
impl<'a> Seam<'a> {
    const NEEDED: usize = 2;
    const WHOLE: usize = 3;
    const LACKING: usize = 4;
    const FROM: usize = 5;
    const LOOKS: usize = 6;
    const WORDS: usize = Seam::LOOKS + 2 * CANVASES;
    fn of(words: &'a [AtomicU64], f: u32) -> Seam<'a> { Seam(&words[HEAD + f as usize * Seam::WORDS..][..Seam::WORDS]) }
    fn get(&self, i: usize) -> u64 { self.0[i].load(SeqCst) }
}
/// Whether canvas `k` was right for the worker that jumped to frame `f`: the same as for the worker that came there from
/// the frame before, which itself had it right, from where it jumped to or because nothing was missing from it.
fn right(words: &[AtomicU64], f: u32, k: usize) -> bool {
    let s = Seam::of(words, f);
    let (other, own) = (s.get(Seam::LOOKS + 2 * k), s.get(Seam::LOOKS + 2 * k + 1));
    let from = s.get(Seam::FROM) as u32;
    other != 0 && other == own && (s.get(Seam::LACKING) & canvas_bit(k) == 0 || from < f && right(words, from, k))
}
/// Whether the workers, all done, drew something wrong.
fn wrong(words: &[AtomicU64]) -> bool {
    let frames = ((words.len() - HEAD) / (Seam::WORDS + share::WORDS)) as u32;
    let differs = |f: u32, k: usize| {
        let (s, bit) = (Seam::of(words, f), canvas_bit(k));
        // a canvas that both have whole has to be the same, seen or not
        let whole = s.get(Seam::WHOLE) & !s.get(Seam::LACKING) & bit != 0 && s.get(0) != 0 && s.get(Seam::LOOKS + 2 * k) != s.get(Seam::LOOKS + 2 * k + 1);
        whole || s.get(Seam::NEEDED) & bit != 0 && !right(words, f, k)
    };
    words[BAD].load(SeqCst) != 0 || (0..frames).any(|f| (0..CANVASES).any(|k| differs(f, k)))
}
/// The hash of a picture's pixels.
pub(crate) fn hash(pixels: &[u8]) -> u64 {
    let mut h = 0xcbf29ce484222325u64;
    let mut next = |v: u64| h = (h.rotate_left(5) ^ v).wrapping_mul(0x517cc1b727220a95);
    let all = pixels.chunks_exact(8);
    // (a picture of an odd number of pixels has four bytes left)
    let rest = all.remainder();
    for c in all { next(u64::from_le_bytes(c.try_into().unwrap())); }
    for b in rest { next(*b as u64); }
    h
}
/// How many words the table of a video has: see `Pieces`.
fn words(frames: u32) -> usize { HEAD + (Seam::WORDS + share::WORDS) * frames as usize }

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
    /// Whether the workers, all done, drew something wrong.
    pub(crate) fn wrong(&self) -> bool { wrong(self.words()) }
    /// For pieces of `len` frames from piece `first` on. `look`: for that many workers, which are compared where they
    /// meet.
    pub(crate) fn begin(self, len: u32, first: u32, look: Option<(u32, Guess)>) -> Table {
        let w = self.words();
        let frames = (w.len() - HEAD) / (Seam::WORDS + share::WORDS);
        for (i, v) in [(NEXT, first), (LOOK, look.is_some() as u32), (LEN, len), (FRAMES, frames as u32)] { w[i].store(v as u64, SeqCst); }
        if let Some((n, guess)) = look { runs(w).lay(first * len, n, guess); }
        self
    }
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

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn table() -> Vec<AtomicU64> { (0..words(40)).map(|_| AtomicU64::new(0)).collect() }
    // a table like the one that forked workers share
    fn pieces() -> Pieces { Pieces { look: true, words: Words::Forked(table().leak()) } }

    #[test]
    fn a_canvas_that_nobody_shows_may_differ() {
        let p = pieces();
        p.seam(10, false, 7, &[1, 2], 0, 0);
        p.seam(10, true, 7, &[1, 5], 0b10, 0);
        assert!(!p.wrong());
        p.needed(10, 0b10);
        assert!(p.wrong());
    }

    #[test]
    fn a_picture_or_a_whole_canvas_may_not_differ() {
        let p = pieces();
        p.seam(10, true, 7, &[], 0, 0);
        assert!(!p.wrong());
        p.seam(10, false, 8, &[], 0, 0);
        assert!(p.bad() && p.wrong());
        let p = pieces();
        p.seam(10, false, 7, &[1], 0, 0);
        p.seam(10, true, 7, &[2], 0, 0);
        assert!(p.wrong());
    }

    #[test]
    fn a_canvas_is_right_only_if_the_other_worker_had_it_right() {
        // the worker that jumped to 10 lacks what the one before had; the one that jumped to 20 agrees with it
        let p = pieces();
        p.seam(10, false, 7, &[1], 0, 0);
        p.seam(10, true, 7, &[2], 1, 0);
        p.seam(20, false, 7, &[2], 1, 10);
        p.seam(20, true, 7, &[2], 1, 0);
        assert!(!p.wrong());
        p.needed(20, 1);
        assert!(p.wrong());
        // and where the first had it right, so has the second
        let p = pieces();
        p.seam(10, false, 7, &[2], 0, 0);
        p.seam(10, true, 7, &[2], 1, 0);
        p.seam(20, false, 7, &[2], 1, 10);
        p.seam(20, true, 7, &[2], 1, 0);
        p.needed(20, 1);
        assert!(!p.wrong());
    }

    #[test]
    fn a_whole_canvas_is_not_held_against_one_that_lacks_drawings() {
        // the worker that jumped to 20 drew the canvas to its end before, the other went past that and does not show it
        let p = pieces();
        p.seam(20, true, 7, &[1], 0, 0);
        p.seam(20, false, 7, &[2], 1, 10);
        assert!(!p.wrong());
    }

    #[test]
    fn many_canvases_share_the_last_place() {
        let (many, mut other) = ((1..=20).collect::<Vec<u64>>(), (1..=20).collect::<Vec<u64>>());
        other[17] = 99;
        let p = pieces();
        p.seam(10, false, 7, &many, 0, 0);
        p.seam(10, true, 7, &many, 0, 0);
        assert!(!p.wrong());
        p.seam(10, true, 7, &other, 0, 0);
        assert!(p.wrong());
    }
}
