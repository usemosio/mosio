//! How the workers of a WebGL page, which each open it, share the frames of a video (`Pieces::look` in src/workers.rs).
//!
//! To get to a frame a worker runs the scripts of all the frames before it, and one that took every third or fourth piece
//! ran nearly all of them. So each worker begins in a place of its own and goes on from there, frame by frame: a run of
//! frames. One that comes to the end of its run takes the second part of another's, if that lies ahead: a page cannot go
//! back to an earlier frame. It takes as much as makes both end at the same time.
//!
//! What is drawn stays what one worker draws, for the same reason as with pieces: a worker goes through every frame before
//! its own, in order, and wherever a run begins after a jump, the worker of the run before draws that frame too and the two
//! are compared (`Pieces::seam`). Every frame is claimed once, by who draws it (`Runs::claim`), or it is taken from who would
//! have (`Runs::part`), never both: both change the one word of the run.
//!
//! The video is encoded in the same pieces whoever drew what: a piece belongs to the worker that drew its first frame, and
//! others that draw some of it leave those frames in files for that one (`Sheets`).
use crate::workers::Pieces;
use std::io::Write;
use std::process::Child;
use std::sync::atomic::{AtomicU64, Ordering::SeqCst};

/// Where a worker is: the next frame its page comes to, what it takes to draw a frame and to go past one (milliseconds; 0
/// where that is not known), and how many frames it may leave to another to encode.
#[derive(Clone, Copy, Default)]
pub(crate) struct Pace { pub at: u32, pub frame_ms: f64, pub skip_ms: f64, pub leave: u32 }

/// What the last frames took to draw, and what of that a worker that goes past them spends too, in milliseconds.
#[derive(Clone, Copy, Default)]
pub(crate) struct Lately { pub frame: f64, pub skip: f64 }
impl Lately {
    /// One more frame, the `shown`th from 0. The first says nothing: in it a page sets up a lot.
    pub(crate) fn add(&mut self, shown: u32, frame: f64, skip: f64) {
        if shown == 0 { return; }
        let of = |old: f64, new: f64| if shown == 1 { new } else { old * 0.8 + new * 0.2 };
        *self = Lately { frame: of(self.frame, frame), skip: of(self.skip, skip) };
    }
    // (in microseconds, and no more than an hour)
    fn word(self) -> u64 { ((self.frame * 1e3) as u32 as u64) << 32 | (self.skip * 1e3) as u32 as u64 }
    fn of(w: u64) -> Lately { Lately { frame: (w >> 32) as f64 / 1e3, skip: w as u32 as f64 / 1e3 } }
}

/// Where the frames of a range go.
pub(crate) enum Out { Nowhere, /* all into this video */ File(String), /* into the pieces of this one; the range is a run, which can end sooner */ Pieces(String) }

/// A run in one word, kept at the frame it begins with: whether somebody draws it, the next frame to draw, and the one it
/// ends before.
#[derive(Clone, Copy)]
struct Run { begun: bool, next: u32, end: u32 }
impl Run {
    fn word(self) -> u64 { (self.begun as u64) << 63 | (self.next as u64) << 32 | self.end as u64 }
    fn of(w: u64) -> Option<Run> { (w != 0).then_some(Run { begun: w >> 63 != 0, next: (w >> 32) as u32 & 0x7fff_ffff, end: w as u32 }) }
}
/// What is supposed before the workers start, in frames drawn: what going past a frame takes, and what opening the page
/// takes longer than it takes the one that is there already.
#[derive(Clone, Copy)]
pub(crate) struct Guess { pub skip: f64, pub open: f64 }
impl Guess {
    /// Before any frame is drawn: of a page that opens in `open_ms`. (Not much is staked on it: a frame can take seconds.)
    pub(crate) fn blind(open_ms: f64, len: u32) -> Guess { Guess { skip: 0.1, open: (open_ms / 50.0).min(len as f64 / 2.0) } }
}
/// What changing places costs, in frames: one is drawn twice, and the first after a jump is drawn from nothing.
const JUMP: f64 = 2.0;
/// Fewer frames than this are left to who is drawing there.
const LEAST: u32 = 4;

/// The runs of a video in pieces of `len` frames. For every frame there are `WORDS`: the run that begins with it, what the
/// frames of that run take lately (`Lately`), and whether the frame lies in a file for who encodes it.
pub(crate) struct Runs<'a> { pub words: &'a [AtomicU64], pub frames: u32, pub len: u32 }
pub(crate) const WORDS: usize = 3;
impl Runs<'_> {
    fn run(&self, f: u32) -> &AtomicU64 { &self.words[f as usize * WORDS] }
    fn lately(&self, f: u32) -> &AtomicU64 { &self.words[f as usize * WORDS + 1] }
    fn left(&self, f: u32) -> &AtomicU64 { &self.words[f as usize * WORDS + 2] }
    /// Before the workers start: one piece, so that it is known early whether a worker may jump to where it ends, and then
    /// a run for each of `n`, from a frame where a piece begins. Who begins later has more frames to go past and gets
    /// fewer to draw. The last run is for the worker that draws that one piece.
    pub(crate) fn lay(&self, first: u32, n: u32, guess: Guess) {
        let (len, skip) = (self.len as f64, guess.skip);
        let from = first as f64 + len;
        // All are to be done after the time of `t` frames: a run that begins at s ends at s + t - open - skip s, and the
        // last one at s + t - len - skip (s - from). So where a run begins is b t + c.
        let mut at = vec![(0.0, from)];
        for k in 1..n as usize { let (b, c) = at[k - 1]; at.push((b * (1.0 - skip) + 1.0, c * (1.0 - skip) - guess.open)); }
        let (b, c) = at[n as usize - 1];
        let t = (self.frames as f64 - c * (1.0 - skip) + len - skip * from) / (b * (1.0 - skip) + 1.0);
        let mut lo = first;
        for end in at.iter().map(|(b, c)| ((b * t + c) / len).round().max(0.0) as u32 * self.len).chain([self.frames]) {
            let end = end.min(self.frames);
            if lo < end { self.run(lo).store(Run { begun: false, next: lo, end }.word(), SeqCst); lo = end; }
        }
    }
    /// Takes the run that begins with frame `f`, if nobody has begun it.
    fn begin(&self, f: u32) -> bool {
        f < self.frames && self.run(f).fetch_update(SeqCst, SeqCst, |w| Run::of(w).filter(|r| !r.begun && r.next < r.end).map(|r| Run { begun: true, ..r }.word())).is_ok()
    }
    /// Where a worker at `pace.at` goes on: the next run that nobody has begun, or else a part of another. (None is left
    /// behind: whoever draws the run before comes to it.) One that has just opened the page waits as long as it would not be
    /// there much sooner than who is before that: a page that draws into framebuffers of its own does that in the frames
    /// gone past too, and one worker has such a page done in less time than several. `over`: nothing matters any more.
    /// (The process that starts the workers has the page open, so it is the first and never waits: it is the one that sees
    /// that another has died.)
    pub(crate) fn next(&self, pace: Pace, always: bool, over: &dyn Fn() -> bool) -> Option<u32> {
        if pace.at > 0 { return (pace.at..self.frames).find(|f| self.begin(*f)).or_else(|| self.part(pace)); }
        loop {
            if over() { return None; }
            if let Some(f) = self.soon(always).or_else(|| self.open().find(|f| (always || self.worth(*f)) && self.begin(*f))) { return Some(f); }
            if self.open().next().is_none() { return self.part(pace); }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }
    fn all(&self) -> impl Iterator<Item = (u32, u64, Run)> + use<'_> { (0..self.frames).filter_map(|f| { let w = self.run(f).load(SeqCst); Run::of(w).map(|r| (f, w, r)) }) }
    /// The runs nobody has begun.
    fn open(&self) -> impl Iterator<Item = u32> + use<'_> { self.all().filter(|(_, _, r)| !r.begun).map(|(f, _, _)| f) }
    /// Whether a worker that has just opened the page is at frame `f` in half the time of the one that draws the frames
    /// before. Not as long as nobody knows what a frame takes.
    fn worth(&self, f: u32) -> bool {
        let known = self.all().map(|(lo, _, _)| Lately::of(self.lately(lo).load(SeqCst))).filter(|l| l.frame > 0.0).last();
        let Some((_, _, r)) = self.all().take_while(|(lo, _, _)| *lo < f).last() else { return true };
        let Some(l) = known else { return false };
        f as f64 * l.skip < 0.5 * f.saturating_sub(r.next) as f64 * l.frame
    }
    /// For the first that comes to one that has drawn alone so far: what that one has before it, from the next piece on
    /// that there is time to get to. So it is known soon whether the two may jump.
    fn soon(&self, always: bool) -> Option<u32> {
        let all: Vec<(u32, u64, Run)> = self.all().collect();
        let mut drawn = all.iter().filter(|(_, _, r)| r.begun && r.next < r.end);
        let (Some(&(lo, word, r)), None, Some(rest)) = (drawn.next(), drawn.next(), all.iter().find(|(_, _, r)| !r.begun)) else { return None };
        let at = (r.next + r.next / 8 + 2).next_multiple_of(self.len);
        (r.end == rest.0 && at + self.len <= r.end && (always || self.worth(at)) && self.give(lo, word, r, at)).then_some(at)
    }
    /// Takes the frames from `at` on of run `r`, if that is still as it was.
    fn give(&self, lo: u32, word: u64, r: Run, at: u32) -> bool {
        let ok = self.run(lo).compare_exchange(word, Run { end: at, ..r }.word(), SeqCst, SeqCst).is_ok();
        if ok { self.run(at).store(Run { begun: true, next: at, end: r.end }.word(), SeqCst); }
        ok
    }
    /// Whether frame `f` of the run that begins with `lo` is still for who draws that; then nobody else takes it.
    pub(crate) fn claim(&self, lo: u32, f: u32, lately: Lately) -> bool {
        self.lately(lo).store(lately.word(), SeqCst);
        self.run(lo).fetch_update(SeqCst, SeqCst, |w| Run::of(w).filter(|r| f < r.end).map(|r| Run { next: f + 1, ..r }.word())).is_ok()
    }
    /// The second part of somebody's run, the one that saves most; the frame it begins with.
    fn part(&self, pace: Pace) -> Option<u32> {
        loop {
            let (mut best, mut most) = (None, 0.0);
            for lo in 0..self.frames {
                let word = self.run(lo).load(SeqCst);
                let Some(r) = Run::of(word) else { continue };
                let Lately { frame: lately, skip } = Lately::of(self.lately(lo).load(SeqCst));
                let pace = Pace { skip_ms: pace.skip_ms.max(skip), ..pace };
                let Some(at) = self.cut(r, pace, if lately > 0.0 { lately } else { pace.frame_ms.max(1.0) }) else { continue };
                let saves = (r.end - at) as f64 * lately.max(1.0);
                if saves > most { (best, most) = (Some((lo, word, r, at)), saves); }
            }
            let (lo, word, r, at) = best?;
            if self.give(lo, word, r, at) { return Some(at); }
        }
    }
    /// Where a worker at `pace.at` and the one that draws `r`, at `frame` milliseconds each, are done together.
    fn cut(&self, r: Run, pace: Pace, frame: f64) -> Option<u32> {
        // (one that has not gone past any frame yet has to say something)
        let skip = if pace.skip_ms > 0.0 { pace.skip_ms } else { frame / 10.0 };
        if r.end <= pace.at || r.next >= r.end || skip > 1.8 * frame { return None; }
        // (at - next) frame = (at - pace.at) skip + JUMP frame + (end - at) frame
        let at = ((r.next as f64 + r.end as f64 + JUMP) * frame - pace.at as f64 * skip) / (2.0 * frame - skip);
        let mut at = (at.ceil().max(0.0) as u32).max(r.next + 1).max(pace.at);
        let round = (at + self.len / 2) / self.len * self.len;
        let over = at.next_multiple_of(self.len).min(r.end);
        // with much left to do a piece is not worth cutting
        if at + 3 * self.len <= r.end && round > r.next && round >= pace.at { at = round; } else if over - at.min(over) > pace.leave { at = over - pace.leave; }
        (at + LEAST <= r.end).then_some(at)
    }
}

/// A piece that is being encoded: the next frame it waits for, and its end.
struct Sheet { next: u32, end: u32, encoder: Option<Child>, file: String }
/// The pieces a worker encodes, and the files frames are left in.
pub(crate) struct Sheets<'a> { all: Vec<Sheet>, out: String, new: &'a dyn Fn(&str) -> Child, /* a frame that is not encoded */ edge: &'a dyn Fn(u32) -> bool, /* how many frames were left to others */ pub(crate) away: u32 }
impl<'a> Sheets<'a> {
    pub(crate) fn new(out: &str, new: &'a dyn Fn(&str) -> Child, edge: &'a dyn Fn(u32) -> bool) -> Self { Sheets { all: vec![], out: out.into(), new, edge, away: 0 } }
    fn write(s: &mut Sheet, new: &dyn Fn(&str) -> Child, frame: &[u8]) {
        s.encoder.get_or_insert_with(|| new(&s.file)).stdin.as_mut().unwrap().write_all(frame).unwrap();
        s.next += 1;
    }
    /// Frame `f` is drawn: it goes to the encoder if this worker has that piece and all of it before `f`, else into a file.
    pub(crate) fn put(&mut self, pieces: &Pieces, f: u32, frame: &[u8]) {
        let runs = pieces.runs();
        let (len, end) = (runs.len, runs.frames);
        if f % len == 0 { self.all.push(Sheet { next: f, end: (f + len).min(end), encoder: None, file: format!("{}.seg{}.mp4", self.out, f / len) }); }
        if let Some(s) = self.all.iter_mut().find(|s| s.next == f) {
            if (self.edge)(f) { s.next += 1; } else { Self::write(s, self.new, frame); }
            return;
        }
        if !(self.edge)(f) { std::fs::write(left(&self.out, f), frame).unwrap(); }
        runs.left(f).store(1, SeqCst);
        self.away += 1;
    }
    /// Encodes what others have left for this worker's pieces. The encoders that got their last frame are given back.
    pub(crate) fn fetch(&mut self, pieces: &Pieces) -> Vec<Child> {
        let runs = pieces.runs();
        for s in &mut self.all {
            while s.next < s.end && runs.left(s.next).load(SeqCst) != 0 {
                if (self.edge)(s.next) { s.next += 1; continue; }
                let file = left(&self.out, s.next);
                Self::write(s, self.new, &std::fs::read(&file).unwrap());
                crate::workers::remove(file);
            }
        }
        let (done, open) = std::mem::take(&mut self.all).into_iter().partition(|s| s.next == s.end);
        self.all = open;
        let done: Vec<Sheet> = done;
        done.into_iter().filter_map(|s| s.encoder).map(|mut e| { drop(e.stdin.take()); e }).collect()
    }
    /// Whether frames are still to come from others.
    pub(crate) fn wait(&self) -> bool { !self.all.is_empty() }
    /// The encoders, to be stopped.
    pub(crate) fn stop(self) -> impl Iterator<Item = Child> { self.all.into_iter().filter_map(|s| s.encoder) }
}
/// The file frame `f` is left in.
pub(crate) fn left(out: &str, f: u32) -> String { format!("{out}.frame{f}") }

#[cfg(test)]
mod tests {
    use super::*;

    /// Workers that take `frame` milliseconds to draw a frame and `skip` to go past one, one event after the other. Gives
    /// who drew each frame, and when each worker was done.
    fn play(frames: u32, len: u32, n: u32, open: &[f64], frame: &dyn Fn(u32) -> f64, skip: f64) -> (Vec<u32>, Vec<f64>) {
        let words: Vec<AtomicU64> = (0..frames as usize * WORDS).map(|_| AtomicU64::new(0)).collect();
        let runs = Runs { words: &words, frames, len };
        runs.lay(0, n, Guess::blind(0.0, len));
        // (time, the run it draws, the next frame)
        let mut at: Vec<(f64, Option<(u32, u32)>, bool)> = open.iter().map(|t| (*t, None, false)).collect();
        let (mut by, mut done) = (vec![u32::MAX; frames as usize], vec![0.0; n as usize]);
        while let Some(k) = (0..n as usize).filter(|k| !at[*k].2).min_by(|a, b| at[*a].0.total_cmp(&at[*b].0)) {
            let (t, run, _) = at[k];
            let pace = |f| Pace { at: f, frame_ms: frame(f.min(frames - 1)), skip_ms: if f == 0 { 0.0 } else { skip }, leave: 20 };
            let (here, new) = match run {
                None => (0, runs.next(pace(0), true, &|| false)),
                Some((lo, f)) if f < frames && runs.claim(lo, f, Lately { frame: frame(f), skip }) => {
                    assert_eq!(by[f as usize], u32::MAX, "frame {f} twice");
                    by[f as usize] = k as u32;
                    at[k] = (t + frame(f), Some((lo, f + 1)), false);
                    continue;
                }
                Some((_, f)) => (f, runs.next(pace(f), true, &|| false)),
            };
            match new {
                Some(lo) => { assert!(lo >= here, "back from {here} to {lo}"); at[k] = (t + (lo - here) as f64 * skip, Some((lo, lo)), false); }
                None => { done[k] = t; at[k].2 = true; }
            }
        }
        (by, done)
    }

    #[test]
    fn every_frame_is_drawn_once_and_nobody_goes_back() {
        for (frames, len, n) in [(1, 1, 1), (3, 1, 3), (7, 2, 4), (59, 15, 4), (240, 60, 3), (241, 60, 4), (900, 60, 16), (1800, 60, 4)] {
            for (skip, late) in [(0.0, 0.0), (3.0, 500.0), (30.0, 5000.0), (80.0, 0.0)] {
                let open: Vec<f64> = (0..n).map(|k| (k * 37 % 5) as f64 * late).collect();
                let (by, _) = play(frames, len, n, &open, &|f| if f % 97 < 40 { 5.0 } else { 60.0 }, skip);
                assert!(by.iter().all(|k| *k != u32::MAX), "{frames} frames, {n} workers, {skip} ms");
            }
        }
    }

    #[test]
    fn nobody_helps_where_going_past_a_frame_takes_as_long_as_drawing_it() {
        let words: Vec<AtomicU64> = (0..240 * WORDS).map(|_| AtomicU64::new(0)).collect();
        let runs = Runs { words: &words, frames: 240, len: 60 };
        runs.lay(0, 4, Guess::blind(0.0, 60));
        let first = Pace { at: 0, frame_ms: 0.0, skip_ms: 0.0, leave: 20 };
        assert_eq!(runs.next(first, false, &|| false), Some(0));
        for (skip, worth) in [(45.0, false), (2.0, true)] {
            assert!(runs.claim(0, 5, Lately { frame: 50.0, skip }));
            assert_eq!(runs.worth(60), worth);
        }
        assert_eq!(runs.next(first, false, &|| false), Some(60));
    }

    #[test]
    fn two_workers_meet_after_the_first_piece() {
        let (by, _) = play(1800, 60, 4, &[0.0; 4], &|_| 40.0, 4.0);
        assert!(by[..60].iter().all(|k| *k == by[0]) && by[60] != by[0]);
        // where the others open the page later
        let (by, _) = play(1800, 60, 4, &[0.0, 3000.0, 3001.0, 3002.0], &|_| 40.0, 4.0);
        assert!(by[..120].iter().all(|k| *k == 0) && by[120..180].iter().all(|k| *k == 1));
    }

    #[test]
    fn workers_end_together() {
        // the last part is four times as slow as the rest
        let (_, done) = play(1800, 60, 4, &[0.0; 4], &|f| if f < 1400 { 40.0 } else { 160.0 }, 4.0);
        let (first, last) = (done.iter().copied().fold(f64::MAX, f64::min), done.iter().copied().fold(0.0, f64::max));
        assert!(last - first < 0.15 * last, "{done:?}");
    }
}
