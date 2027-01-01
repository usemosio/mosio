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
/// to the one that came to it from the frame before (`Seam`).
pub(crate) struct Pieces { words: Words, pub(crate) look: bool }
enum Words { #[cfg(unix)] Forked(&'static [AtomicU64]), File(Table) }
static PIECES: std::sync::RwLock<Option<std::sync::Arc<Pieces>>> = std::sync::RwLock::new(None);
/// The table this process takes pieces from, once it shares the video.
pub(crate) fn pieces() -> Option<std::sync::Arc<Pieces>> { PIECES.read().unwrap().clone() }
pub(crate) fn set_pieces(p: Option<Pieces>) -> Option<std::sync::Arc<Pieces>> { *PIECES.write().unwrap() = p.map(std::sync::Arc::new); pieces() }
impl Pieces {
    /// In memory that a forked process shares with this one.
    #[cfg(unix)]
    pub(crate) fn forked(frames: u32, look: bool) -> Pieces { Pieces { look, words: Words::Forked(forked(words(frames))) } }
    /// In a file that every worker maps.
    pub(crate) fn of(table: Table, look: bool) -> Pieces { Pieces { words: Words::File(table), look } }
    fn words(&self) -> &[AtomicU64] { match &self.words { #[cfg(unix)] Words::Forked(w) => w, Words::File(t) => t.words() } }
    /// Whether it is known by now that a worker drew something wrong.
    pub(crate) fn bad(&self) -> bool { self.words()[1].load(SeqCst) != 0 }
    /// The same when all workers are done, and nothing is left to be found.
    pub(crate) fn wrong(&self) -> bool { wrong(self.words()) }
    /// A worker needed something of a frame it only went through: no other can be right about it either.
    pub(crate) fn spoil(&self) { self.words()[1].store(1, SeqCst); }
    pub(crate) fn take(&self, len: u32, frames: u32) -> Option<(u32, u32, u32)> {
        let i = self.words()[0].fetch_add(1, SeqCst) as u32;
        (i < frames.div_ceil(len)).then(|| (i, i * len, ((i + 1) * len).min(frames)))
    }
    /// Frame `f`, the first of a piece, as drawn after a jump or after the frame before it: the hash of its picture and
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

/// So many words, zeros to begin with, that a forked process shares with this one.
#[cfg(unix)]
fn forked(n: usize) -> &'static [AtomicU64] {
    // SAFETY: a fresh mapping of that many words, aligned to a page, zeros to begin with, never taken away
    unsafe {
        let p = libc::mmap(std::ptr::null_mut(), n * 8, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED | libc::MAP_ANONYMOUS, -1, 0);
        assert!(p != libc::MAP_FAILED);
        std::slice::from_raw_parts(p as *const AtomicU64, n)
    }
}

/// The shares of forked workers that draw a page with a 2D canvas. Everything before a worker's first frame is drawn on
/// its canvases too, so taking pieces from all over the video would have every worker go through all of it. Each has an
/// equal share instead, and one that is done takes the end of another's, further on in the video, for as long as that
/// saves time: a worker cannot go back.
#[cfg(unix)]
pub(crate) struct Shares { /* two for each worker: the frame after the one it draws and its last one, and what a frame takes it */ words: &'static [AtomicU64], k: usize, /* milliseconds of a frame, and of its scripts */ spent: (f64, f64), /* the first frame of each range it drew */ pub(crate) began: Vec<u32> }
#[cfg(unix)]
impl Shares {
    /// What has to be saved for another encoder and another frame to compare, in milliseconds.
    const WORTH: f64 = 300.0;
    pub(crate) fn new(frames: u32, workers: u32) -> Shares {
        let words = forked(2 * workers as usize);
        for k in 0..workers { words[2 * k as usize].store(range(frames * k / workers, frames * (k + 1) / workers), SeqCst); }
        Shares { words, k: 0, spent: (0.0, 0.0), began: vec![] }
    }
    /// The share of worker `k`, to be drawn by this process.
    pub(crate) fn of(mut self, k: u32) -> Shares { self.k = k as usize; self }
    /// The next frames to draw: the share, and then what is taken from others.
    pub(crate) fn next(&mut self) -> Option<(u32, u32)> {
        let own = &self.words[2 * self.k];
        let (lo, hi) = if self.began.is_empty() { ends(own.load(SeqCst)) } else { self.take()? };
        self.began.push(lo);
        own.store(range(lo + 1, hi), SeqCst);
        Some((lo, hi))
    }
    /// After a frame, with `at` the next one: where the range ends by now.
    pub(crate) fn drew(&mut self, at: u32, frame_ms: f64, script_ms: f64) -> u32 {
        let mean = |old: f64, new: f64| if old == 0.0 { new } else { old + (new - old) / 8.0 };
        self.spent = (mean(self.spent.0, frame_ms), mean(self.spent.1, script_ms));
        self.words[2 * self.k + 1].store(self.spent.0.to_bits(), SeqCst);
        ends(self.words[2 * self.k].fetch_update(SeqCst, SeqCst, |w| Some(range(at + 1, ends(w).1))).unwrap()).1
    }
    /// The end of the share where that saves most, cut for both to be done at about the same time.
    fn take(&self) -> Option<(u32, u32)> {
        let here = ends(self.words[2 * self.k].load(SeqCst)).1;
        loop {
            let (saved, v, was, cut) = (0..self.words.len() / 2).filter_map(|v| {
                let was = self.words[2 * v].load(SeqCst);
                let (at, end) = ends(was);
                if at < here || at >= end { return None; }
                let frame = match f64::from_bits(self.words[2 * v + 1].load(SeqCst)) { 0.0 => self.spent.0, ms => ms };
                let (left, skip) = ((end - at) as f64, self.spent.1.min(frame));
                // the other draws `keep` frames more while this one goes through all up to there and draws the rest
                let keep = (left * frame + (at - here) as f64 * skip) / (2.0 * frame - skip);
                // Fewer are left to it, by as much as drawing a frame costs more than going through it: where its frames
                // turn out heavier than the last ones it could not be helped again, but it can help in turn when done.
                let less = keep * (1.0 + skip / frame) / 2.0;
                let cut = at + less.ceil().max(1.0) as u32;
                (cut < end).then_some(((left - keep) * frame, v, was, cut))
            }).max_by(|a, b| a.0.total_cmp(&b.0))?;
            if saved < Shares::WORTH { return None; }
            let (at, end) = ends(was);
            if self.words[2 * v].compare_exchange(was, range(at, cut), SeqCst, SeqCst).is_ok() { return Some((cut, end)); }
        }
    }
}
/// Two frames in a word.
#[cfg(unix)]
fn range(at: u32, end: u32) -> u64 { (at as u64) << 32 | end as u64 }
#[cfg(unix)]
fn ends(range: u64) -> (u32, u32) { ((range >> 32) as u32, range as u32) }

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
    fn of(words: &'a [AtomicU64], f: u32) -> Seam<'a> { Seam(&words[2 + f as usize * Seam::WORDS..][..Seam::WORDS]) }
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
    let frames = ((words.len() - 2) / Seam::WORDS) as u32;
    let differs = |f: u32, k: usize| {
        let (s, bit) = (Seam::of(words, f), canvas_bit(k));
        // a canvas that both have whole has to be the same, seen or not
        let whole = s.get(Seam::WHOLE) & !s.get(Seam::LACKING) & bit != 0 && s.get(0) != 0 && s.get(Seam::LOOKS + 2 * k) != s.get(Seam::LOOKS + 2 * k + 1);
        whole || s.get(Seam::NEEDED) & bit != 0 && !right(words, f, k)
    };
    words[1].load(SeqCst) != 0 || (0..frames).any(|f| (0..CANVASES).any(|k| differs(f, k)))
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
fn words(frames: u32) -> usize { 2 + Seam::WORDS * frames as usize }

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

    /// What four workers draw of 480 frames that take `cost` milliseconds, `script` of them for scripts: the ranges, and
    /// when each worker is done.
    fn shared(cost: fn(u32) -> f64, script: f64) -> (Vec<(u32, u32)>, Vec<f64>) {
        let all = Shares::new(480, 4);
        let mut workers: Vec<_> = (0..4).map(|k| (Shares { words: all.words, k: 0, spent: (0.0, 0.0), began: vec![] }.of(k), 0.0f64, 0, None)).collect();
        let (mut drawn, mut ended) = (vec![], vec![0.0; 4]);
        // (the one whose clock is behind goes on)
        while let Some(k) = (0..4).filter(|k| ended[*k] == 0.0).min_by(|a, b| workers[*a].1.total_cmp(&workers[*b].1)) {
            let (w, clock, at, hi) = &mut workers[k];
            let Some(end) = *hi else {
                let Some((lo, end)) = w.next() else { ended[k] = *clock; continue };
                assert!(lo >= *at, "back from {at} to {lo}");
                *clock += (lo - *at) as f64 * script;
                (*at, *hi) = (lo, Some(end));
                continue;
            };
            *clock += cost(*at);
            *at += 1;
            let end = if *at < end { w.drew(*at, cost(*at - 1), script) } else { end };
            *hi = (*at < end).then_some(end);
            if hi.is_none() { drawn.push((*w.began.last().unwrap(), end)); }
        }
        drawn.sort();
        (drawn, ended)
    }

    #[test]
    fn a_worker_that_is_done_helps_one_further_on() {
        let whole = |drawn: &[(u32, u32)]| assert!(drawn[0].0 == 0 && drawn.last().unwrap().1 == 480 && drawn.windows(2).all(|w| w[0].1 == w[1].0), "{drawn:?}");
        // the second share is heavy: alone its worker would need 12 s
        let (drawn, ended) = shared(|f| if (120..240).contains(&f) { 100.0 } else { 5.0 }, 1.0);
        whole(&drawn);
        assert!(drawn.len() > 4 && ended.iter().all(|t| *t < 7000.0), "{drawn:?} {ended:?}");
        // all frames alike, and little but scripts: nobody is helped who would be done as soon alone
        let (drawn, _) = shared(|_| 20.0, 1.0);
        whole(&drawn);
        assert_eq!(drawn.len(), 4, "{drawn:?}");
        let (drawn, ended) = shared(|_| 20.0, 19.0);
        whole(&drawn);
        assert!(ended.iter().all(|t| *t <= 360.0 * 19.0 + 120.0 * 20.0), "{drawn:?} {ended:?}");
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
