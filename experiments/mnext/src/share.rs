//! How the workers of a WebGL page, which each open it, share the frames of a video (`Pieces::look` in src/workers.rs).
//!
//! To get to a frame a worker runs the scripts of all the frames before it, and one that took every third or fourth piece
//! ran nearly all of them. So each worker begins in a place of its own and goes on from there, frame by frame: a run of
//! frames. One that comes to the end of its run takes the second part of another's, if that lies ahead: a page cannot go
//! back to an earlier frame. It takes as much as makes both end at the same time.
//!
//! A video of few pieces (`FEW`) is shared piece by piece, each whole, in order. SwiftShader keeps several cores busy for
//! one page already, and a scene whose frames are nearly all drawing is done sooner when the last piece is drawn by one
//! worker alone than when the others help. Of a longer video that end is a small part.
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

/// Where the frames of a range go.
pub(crate) enum Out { Nowhere, /* all into this video */ File(String), /* into the pieces of this one; the range is a run, which can end sooner */ Pieces(String) }

/// A run in one word, kept at the frame it begins with: whether somebody draws it, the next frame to draw, and the one it
/// ends before. Of one that is `whole` nobody takes a part.
#[derive(Clone, Copy)]
struct Run { begun: bool, whole: bool, next: u32, end: u32 }
impl Run {
    fn word(self) -> u64 { (self.begun as u64) << 63 | (self.whole as u64) << 62 | (self.next as u64) << 32 | self.end as u64 }
    fn of(w: u64) -> Option<Run> { (w != 0).then_some(Run { begun: w >> 63 != 0, whole: w >> 62 & 1 != 0, next: (w >> 32) as u32 & 0x3fff_ffff, end: w as u32 }) }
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
/// Up to so many pieces for each worker, a video is not drawn in long runs.
const FEW: u32 = 3;
/// Whether the next worker begins where the one that goes ahead is now (`Runs::leave`).
#[derive(PartialEq)]
pub(crate) enum Leave { Not, Here, /* somebody has drawn that already: it is to look for a part further on */ Late }
/// Who draws from where the one that goes ahead is now (`Runs::due`).
#[derive(PartialEq, Debug)]
pub(crate) enum Due { Not, /* a worker that is free */ Free, /* this process */ Own, /* this process, but somebody has drawn that already */ Late }
/// In the place of the frame that is compared early, where there is none.
const NONE: u64 = u64::MAX;
/// In `Runs::idle`: a process could not be copied, so nobody is to wait for that.
const ALONE: u64 = 1 << 63;
/// There too: see `Runs::led`.
const AHEAD: u64 = 1 << 62;
/// What a run has to have left for a copy to be made for a part of it, and what it saves at least to have the page near:
/// milliseconds.
const WORTH: f64 = 500.0;
const NEAR: f64 = 60.0;
/// Fewer frames than this are left to who is drawing there.
const LEAST: u32 = 4;

/// The runs of a video in pieces of `len` frames. For every frame there are `WORDS`: the run that begins with it, what the
/// frames of that run take lately (microseconds), and whether the frame lies in a file for who encodes it.
pub(crate) struct Runs<'a> { pub words: &'a [AtomicU64], pub frames: u32, pub len: u32, /* not 0 where the workers are copies: see `lay_one` */ pub probe: &'a AtomicU64, /* a bit for each of them that has nothing left to do */ pub idle: &'a AtomicU64 }
pub(crate) const WORDS: usize = 3;
impl Runs<'_> {
    fn run(&self, f: u32) -> &AtomicU64 { &self.words[f as usize * WORDS] }
    fn lately(&self, f: u32) -> &AtomicU64 { &self.words[f as usize * WORDS + 1] }
    fn left(&self, f: u32) -> &AtomicU64 { &self.words[f as usize * WORDS + 2] }
    /// Before the workers start: one piece, so that it is known early whether a worker may jump to where it ends, and then
    /// a run for each of `n`, from a frame where a piece begins. Who begins later has more frames to go past and gets
    /// fewer to draw. The last run is for the worker that draws that one piece. Of a video with
    /// `FEW` pieces each is a run.
    pub(crate) fn lay(&self, first: u32, n: u32, guess: Guess) {
        if !Runs::long(self.frames, first, self.len, n) {
            for lo in (first..self.frames).step_by(self.len as usize) { self.run(lo).store(Run { begun: false, whole: true, next: lo, end: (lo + self.len).min(self.frames) }.word(), SeqCst); }
            return;
        }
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
            if lo < end { self.run(lo).store(Run { begun: false, whole: false, next: lo, end }.word(), SeqCst); lo = end; }
        }
    }
    /// The same where the workers are copies of one process (src/ahead.rs). All is one run to begin with, drawn by the
    /// process the page was opened in. One copy goes past the frames ahead of it and gives others the rest (`leave`).
    /// To be known early is whether a worker may jump, so one draws a single frame soon after `first`, to be compared.
    pub(crate) fn lay_one(&self, first: u32) {
        let few = !Runs::long(self.frames, first, self.len, 1);
        self.run(first).store(Run { begun: false, whole: false, next: first, end: self.frames }.word(), SeqCst);
        self.probe.store(if few { NONE } else { (first + self.len) as u64 }, SeqCst);
    }
    /// For the one that goes ahead and is at frame `f`, where a piece begins (who drew before this is at `at`): whether `n`
    /// more workers, itself the last of them, and who draws now end together when the first of them begins here. Then the
    /// run from here on is begun. `skip_ms`: what going past a frame takes.
    pub(crate) fn leave(&self, at: u32, f: u32, n: u32, skip_ms: f64) -> Leave {
        loop {
            // (none before this one: who drew goes on to where the first begins, and needs not go on with that)
            let last = (0..f).rev().find_map(|lo| { let w = self.run(lo).load(SeqCst); Run::of(w).map(|r| (lo, w, r)) });
            let (next, until) = last.map_or((at, self.frames), |(_, _, r)| (r.next, r.end));
            let taken: Vec<f64> = (0..f).map(|lo| self.lately(lo).load(SeqCst) as f64 / 1e3).filter(|t| *t > 0.0).collect();
            let skip = if taken.is_empty() { 0.1 } else { (skip_ms * taken.len() as f64 / taken.iter().sum::<f64>()).clamp(0.0, 0.9) };
            // All are done after the time of `t` more frames: that run ends at next + t, and one that begins at s ends at
            // s + t - skip (s - f). So where a run ends is b t + c.
            let (mut b, mut c) = (1.0, next as f64);
            for _ in 0..n { (b, c) = (b * (1.0 - skip) + 1.0, c * (1.0 - skip) + skip * f as f64); }
            let end = next as f64 + (self.frames as f64 - c) / b;
            // (with no more pieces than workers each gets one)
            let few = (self.frames - f).div_ceil(self.len) <= n;
            if !few && end > f as f64 + self.len as f64 / 2.0 || next + 1 >= f || f >= until { return if few && last.is_some() { Leave::Late } else { Leave::Not }; }
            match last { None => return if self.begin(f) { Leave::Here } else { Leave::Not }, Some((lo, word, r)) => if self.give(lo, word, r, f) { return Leave::Here; } }
        }
    }
    /// Whether a video is long enough for the one that goes ahead to leave a copy whenever a worker is free (`due`), with
    /// two pieces to draw or more, and not only once for each worker.
    pub(crate) fn many(frames: u32, first: u32, len: u32, n: u32) -> bool { frames.saturating_sub(first).div_ceil(len) >= 2 * n }
    /// For the one that goes ahead and is at frame `f`, where a piece begins: whether somebody is to draw from here on. That
    /// is a worker that is `free`; where none is, it is this process itself once about as much is left as the one that draws
    /// last has before it, since a page cannot come back to help there. Then the run from here on is begun.
    pub(crate) fn due(&self, f: u32, free: bool) -> Due {
        let last = f + self.len >= self.frames;
        loop {
            let Some((lo, word, r)) = (0..f).rev().find_map(|lo| { let w = self.run(lo).load(SeqCst); Run::of(w).map(|r| (lo, w, r)) }) else { return Due::Not };
            let own = last || !free && self.frames - f <= 2 * f.saturating_sub(r.next);
            if !own && !(free && f - lo >= 2 * self.len) { return Due::Not; }
            if r.next + 1 >= f || f >= r.end { return if last { Due::Late } else { Due::Not }; }
            if self.give(lo, word, r, f) { return if own { Due::Own } else { Due::Free }; }
        }
    }
    /// Whether a worker has nothing left to do; `take`: that one is found something now.
    pub(crate) fn free(&self, take: bool) -> Option<u32> {
        let idle = self.idle.load(SeqCst) & !(ALONE | AHEAD);
        let k = (idle != 0).then(|| idle.trailing_zeros())?;
        if take { self.idle.fetch_and(!(1 << k), SeqCst); }
        Some(k)
    }
    /// Says whether one process goes ahead that finds the others something to do: until then they do not do it themselves.
    pub(crate) fn led(&self, led: bool) { if led { self.idle.fetch_or(AHEAD, SeqCst); } else { self.idle.fetch_and(!AHEAD, SeqCst); } }
    /// Takes all runs back.
    pub(crate) fn clear(&self) {
        for f in 0..self.frames { self.run(f).store(0, SeqCst); }
        self.probe.store(0, SeqCst);
        self.idle.store(0, SeqCst);
    }
    /// Worker `k`, one of copies, has nothing left to do. Its page is far from where there is, so it does not go there: the
    /// worker with the most left sees this after its next frame (`help`) and leaves a copy of itself, which takes a part.
    pub(crate) fn idle(&self, k: u32) { if k < 62 { self.idle.fetch_or(1 << k, SeqCst); } }
    /// For a worker that has drawn all before frame `at`: whether it is to leave a copy, and for which worker that goes on.
    pub(crate) fn help(&self, at: u32) -> Option<u32> {
        let idle = self.idle.load(SeqCst);
        if idle == 0 || idle & (ALONE | AHEAD) != 0 { return None; }
        let (mut own, mut most) = (0.0, 0.0);
        for f in 0..self.frames {
            let Some(r) = Run::of(self.run(f).load(SeqCst)) else { continue };
            let left = r.end.saturating_sub(r.next) as f64 * self.lately(f).load(SeqCst) as f64 / 1e3;
            if r.next == at { own = left; } else if left > most { most = left; }
        }
        let k = idle.trailing_zeros();
        (own >= WORTH && own >= most && self.idle.compare_exchange(idle, idle & !(1 << k), SeqCst, SeqCst).is_ok()).then_some(k)
    }
    /// There are no copies any more.
    pub(crate) fn alone(&self) { self.idle.fetch_or(ALONE, SeqCst); }
    /// Whether a video of so many frames from `first` on is drawn in long runs by `n` workers.
    pub(crate) fn long(frames: u32, first: u32, len: u32, n: u32) -> bool { frames.saturating_sub(first).div_ceil(len) > FEW * n }
    /// Takes the run that begins with frame `f`, if nobody has begun it.
    pub(crate) fn begin(&self, f: u32) -> bool {
        f < self.frames && self.run(f).fetch_update(SeqCst, SeqCst, |w| Run::of(w).filter(|r| !r.begun && r.next < r.end).map(|r| Run { begun: true, ..r }.word())).is_ok()
    }
    /// Where a worker at `pace.at` goes on: the next run that nobody has begun, or else a part of another. (All the runs
    /// that are not begun lie after those that are, so none is left behind.)
    pub(crate) fn next(&self, pace: Pace) -> Option<u32> {
        // (a run that is not begun waits for a copy that comes there; a worker takes only one that goes on from its own)
        if self.probe.load(SeqCst) != 0 { return if self.begin(pace.at) { Some(pace.at) } else { self.part(pace) }; }
        if pace.at == 0 { if let Some(f) = self.soon() { return Some(f); } }
        (pace.at..self.frames).find(|f| self.begin(*f)).or_else(|| self.part(pace))
    }
    /// For the first that comes to one that has drawn alone so far: what that one has before it, from the next piece on
    /// that there is time to get to. So it is known soon whether the two may jump.
    fn soon(&self) -> Option<u32> {
        let all: Vec<(u32, u64, Run)> = (0..self.frames).filter_map(|f| { let w = self.run(f).load(SeqCst); Run::of(w).map(|r| (f, w, r)) }).collect();
        let mut drawn = all.iter().filter(|(_, _, r)| r.begun && r.next < r.end);
        let (Some(&(lo, word, r)), None, Some(rest)) = (drawn.next(), drawn.next(), all.iter().find(|(_, _, r)| !r.begun)) else { return None };
        let at = (r.next + r.next / 8 + 2).next_multiple_of(self.len);
        (r.end == rest.0 && at + self.len <= r.end && self.give(lo, word, r, at)).then_some(at)
    }
    /// Takes the frames from `at` on of run `r`, if that is still as it was.
    fn give(&self, lo: u32, word: u64, r: Run, at: u32) -> bool {
        let ok = self.run(lo).compare_exchange(word, Run { end: at, ..r }.word(), SeqCst, SeqCst).is_ok();
        if ok { self.run(at).store(Run { begun: true, whole: false, next: at, end: r.end }.word(), SeqCst); }
        ok
    }
    /// Whether frame `f` of the run that begins with `lo` is still for who draws that; then nobody else takes it.
    /// `frame_ms`: what the last frames took.
    pub(crate) fn claim(&self, lo: u32, f: u32, frame_ms: f64) -> bool {
        self.lately(lo).store((frame_ms * 1e3) as u64, SeqCst);
        self.run(lo).fetch_update(SeqCst, SeqCst, |w| Run::of(w).filter(|r| f < r.end).map(|r| Run { next: f + 1, ..r }.word())).is_ok()
    }
    /// The second part of somebody's run, the one that saves most; the frame it begins with.
    fn part(&self, pace: Pace) -> Option<u32> {
        // (where there are copies one is made there instead: `idle`)
        let copies = self.probe.load(SeqCst) != 0 && self.idle.load(SeqCst) & ALONE == 0;
        loop {
            let (mut best, mut most) = (None, 0.0);
            for lo in 0..self.frames {
                let word = self.run(lo).load(SeqCst);
                let Some(r) = Run::of(word) else { continue };
                // (nothing is drawn yet of a run that has just begun)
                let lately = match self.lately(lo).load(SeqCst) { 0 => pace.frame_ms.max(1.0), us => us as f64 / 1e3 };
                if copies && r.next.saturating_sub(pace.at) as f64 * pace.skip_ms > NEAR && r.end.saturating_sub(r.next) as f64 * lately > WORTH { continue; }
                let Some(at) = self.cut(r, pace, lately) else { continue };
                let saves = (r.end - at) as f64 * lately.max(0.001);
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
        if r.whole || r.end <= pace.at || r.next >= r.end || skip > 1.8 * frame { return None; }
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
        let (probe, idle) = (AtomicU64::new(0), AtomicU64::new(0));
        let runs = Runs { words: &words, frames, len, probe: &probe, idle: &idle };
        runs.lay(0, n, Guess::blind(0.0, len));
        // (time, the run it draws, the next frame)
        let mut at: Vec<(f64, Option<(u32, u32)>, bool)> = open.iter().map(|t| (*t, None, false)).collect();
        let (mut by, mut done) = (vec![u32::MAX; frames as usize], vec![0.0; n as usize]);
        while let Some(k) = (0..n as usize).filter(|k| !at[*k].2).min_by(|a, b| at[*a].0.total_cmp(&at[*b].0)) {
            let (t, run, _) = at[k];
            let pace = |f| Pace { at: f, frame_ms: frame(f.min(frames - 1)), skip_ms: if f == 0 { 0.0 } else { skip }, leave: 20 };
            let (here, new) = match run {
                None => (0, runs.next(pace(0))),
                Some((lo, f)) if f < frames && runs.claim(lo, f, frame(f)) => {
                    assert_eq!(by[f as usize], u32::MAX, "frame {f} twice");
                    by[f as usize] = k as u32;
                    at[k] = (t + frame(f), Some((lo, f + 1)), false);
                    continue;
                }
                Some((_, f)) => (f, runs.next(pace(f))),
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
        for (frames, len, n) in [(1, 1, 1), (3, 1, 3), (7, 2, 4), (59, 15, 4), (240, 60, 3), (241, 60, 4), (240, 15, 3), (241, 12, 4), (900, 60, 16), (1800, 60, 4)] {
            for (skip, late) in [(0.0, 0.0), (3.0, 500.0), (30.0, 5000.0), (80.0, 0.0)] {
                let open: Vec<f64> = (0..n).map(|k| (k * 37 % 5) as f64 * late).collect();
                let (by, _) = play(frames, len, n, &open, &|f| if f % 97 < 40 { 5.0 } else { 60.0 }, skip);
                assert!(by.iter().all(|k| *k != u32::MAX), "{frames} frames, {n} workers, {skip} ms");
            }
        }
    }

    #[test]
    fn a_video_of_few_pieces_is_drawn_piece_by_piece() {
        // the first worker is done long before the others
        let (by, _) = play(60, 15, 4, &[0.0; 4], &|f| if f < 15 { 5.0 } else { 600.0 }, 4.0);
        assert!((0..4).all(|k| by[k * 15..][..15].iter().all(|w| *w as usize == k)), "{by:?}");
        // the last piece is for who is done first, all of it
        let (by, _) = play(300, 60, 4, &[0.0; 4], &|f| if f / 60 == 2 { 20.0 } else { 40.0 }, 4.0);
        assert!(by[240..].iter().all(|k| *k == by[120]), "{by:?}");
        // one that opens the page so late that its piece is drawn already has nothing to do
        let (by, _) = play(60, 15, 4, &[0.0, 0.0, 0.0, 1e6], &|_| 40.0, 4.0);
        assert!(by.iter().all(|k| *k < 3), "{by:?}");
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

    /// The same with workers that are copies: one goes ahead and leaves the others. (Whom it leaves, and when.)
    fn play_copies(frames: u32, len: u32, n: u32, frame: &dyn Fn(u32) -> f64, skip: f64) -> (Vec<u32>, Vec<f64>) {
        let words: Vec<AtomicU64> = (0..frames as usize * WORDS).map(|_| AtomicU64::new(0)).collect();
        let (probe, idle) = (AtomicU64::new(0), AtomicU64::new(0));
        let runs = Runs { words: &words, frames, len, probe: &probe, idle: &idle };
        runs.lay_one(0);
        assert!(runs.begin(0));
        // (time, the run it draws, the next frame); who goes ahead, and how many are still to begin
        let mut at: Vec<(f64, Option<(u32, u32)>)> = vec![(0.0, Some((0, 0)))];
        let (mut ahead, mut left) = (Some((0.0, 0)), n - 1);
        let (mut by, mut done) = (vec![u32::MAX; frames as usize], vec![]);
        // (who is found something to do by the one that goes ahead, and what it goes past itself)
        let many = Runs::many(frames, 0, len, n);
        runs.led(many);
        loop {
            let first = (0..at.len()).filter(|k| at[*k].1.is_some()).min_by(|a, b| at[*a].0.total_cmp(&at[*b].0));
            if let Some((t, f)) = ahead.filter(|a| many && first.is_none_or(|k| a.0 <= at[k].0)) {
                let who = if left > 1 { Some(at.len()) } else { runs.free(false).map(|k| k as usize) };
                let due = if f == 0 || probe.load(SeqCst) == f as u64 { Due::Not } else { runs.due(f, who.is_some()) };
                ahead = Some((t + len as f64 * skip, f + len));
                let run = Some((f, f));
                match due {
                    Due::Not => {}
                    Due::Free if left > 1 => { left -= 1; at.push((t, run)); }
                    Due::Free => { let k = runs.free(true).unwrap() as usize; at[k] = (t, run); done.pop(); }
                    Due::Own => { runs.led(false); ahead = None; at.push((t, run)); }
                    Due::Late => { runs.led(false); ahead = None; at.push((t, runs.next(Pace { at: f, frame_ms: 0.0, skip_ms: skip, leave: 20 }).map(|lo| (lo, lo)))); }
                }
                continue;
            }
            if let Some((t, f)) = ahead.filter(|a| first.is_none_or(|k| a.0 <= at[k].0)) {
                let how = if f == 0 || probe.load(SeqCst) == f as u64 { Leave::Not } else { runs.leave(0, f, left, skip) };
                let pace = Pace { at: f, frame_ms: 0.0, skip_ms: skip, leave: 20 };
                let lo = match how { Leave::Here => Some(f), Leave::Late => runs.next(pace), Leave::Not => None };
                let to = (f + 1).next_multiple_of(len);
                if how != Leave::Not { left -= 1; at.push((t + (lo.unwrap_or(f) - f) as f64 * skip, lo.map(|lo| (lo, lo)))); }
                ahead = (left > 0 && to < frames).then_some((t + (to - f) as f64 * skip, to));
                if ahead.is_none() && left > 0 { at.push((t, None)); }
                continue;
            }
            let Some(k) = first else { return (by, done) };
            let (t, Some((lo, f))) = at[k] else { unreachable!() };
            if f < frames && runs.claim(lo, f, frame(f)) {
                assert_eq!(by[f as usize], u32::MAX, "frame {f} twice");
                by[f as usize] = k as u32;
                at[k] = (t + frame(f), Some((lo, f + 1)));
                // (the copy goes on in the place of the one it is made for)
                if let Some(who) = runs.help(f + 1) {
                    let t = t + frame(f);
                    let new = runs.next(Pace { at: f + 1, frame_ms: frame(f), skip_ms: skip, leave: 20 });
                    if let Some(lo) = new { at[who as usize] = (t + (lo - f - 1) as f64 * skip, Some((lo, lo))); done.pop(); }
                }
                continue;
            }
            let new = runs.next(Pace { at: f, frame_ms: frame(f.min(frames - 1)), skip_ms: skip, leave: 20 });
            at[k] = (t + new.map_or(0, |lo| lo - f) as f64 * skip, new.map(|lo| (lo, lo)));
            if new.is_none() { runs.idle(k as u32); done.push(t); }
        }
    }

    #[test]
    fn copies_draw_every_frame_once() {
        for (frames, len, n) in [(3, 1, 3), (7, 2, 4), (59, 15, 4), (240, 60, 3), (241, 60, 4), (240, 15, 3), (241, 12, 4), (900, 60, 16), (1800, 60, 4)] {
            for skip in [0.0, 3.0, 30.0, 80.0] {
                let (by, _) = play_copies(frames, len, n, &|f| if f % 97 < 40 { 5.0 } else { 60.0 }, skip);
                assert!(by.iter().all(|k| *k != u32::MAX), "{frames} frames, {n} workers, {skip} ms");
            }
        }
    }

    #[test]
    fn copies_end_together() {
        let (by, done) = play_copies(1800, 60, 4, &|_| 40.0, 5.0);
        let last = done.iter().copied().fold(0.0, f64::max);
        assert!(done.len() == 4 && done.iter().all(|t| last - t < 0.15 * last), "{done:?}");
        // (a quarter of the drawing, and not much for the one process that goes past the frames)
        assert!(last < 1800.0 * 40.0 / 4.0 * 1.25, "{last} {by:?}");
        // where the last part is four times as slow as the rest, the one that drew the first is helped with it all the same
        let (by, done) = play_copies(1800, 60, 4, &|f| if f < 1400 { 40.0 } else { 160.0 }, 5.0);
        let last = done.iter().copied().fold(0.0, f64::max);
        assert!(done.iter().all(|t| last - t < 0.05 * last), "{done:?}");
        assert!(by.iter().all(|k| *k < 4));
        // eight end soon after the one that goes ahead has been through the video (9 s), and nobody waits long before that
        for slow in [1.0, 4.0] {
            let all = |f: u32| if (1500..1680).contains(&f) { 40.0 * slow } else { 40.0 };
            let (_, done) = play_copies(1800, 60, 8, &all, 5.0);
            let last = done.iter().copied().fold(0.0, f64::max);
            assert!(last < 1.35 * ((0..1800).map(all).sum::<f64>() + 9000.0) / 8.0, "{last} {done:?}");
        }
        // with no more pieces than workers each draws some
        let (by, _) = play_copies(240, 80, 3, &|_| 40.0, 1.0);
        assert!((0..3).all(|k| by.contains(&k)), "{by:?}");
    }
}
