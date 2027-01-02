//! `--workers auto` where a worker is a process that opens the page itself (macOS and Windows), and for WebGL.
//!
//! That costs what opening the page cost, and a short video is drawn sooner than that pays. So this process starts
//! alone and measures: what opening took, what a frame takes, what going through a frame without drawing it takes, and
//! how many cores it keeps busy by itself. Others are started when the frames that are left would be done sooner with
//! them, by more than one opening of the page. What is left is not taken to need more than half the time the drawing
//! has taken so far, whatever the frames say: the entrance of a page is often its only heavy part. So a render that
//! others turn out not to help has been long already, and loses little. This process goes on to the next place where
//! the video can be cut.
//!
//! Where this process can be copied with the page open (src/ahead.rs) the others cost little, and start sooner.
use crate::ahead::{self, Ahead, Begun, Other};
use crate::frames::Step;
use crate::join::{self, Part};
use crate::machine::{cores, cpu_ms};
use crate::share::{Guess, Out, Pace};
use crate::workers::{Pieces, Table, pieces, remove, set_pieces};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::process::Child;
use std::time::Instant;

/// How a page's frames can be shared: see where workers are started in `main`.
pub(crate) struct Kind { /* pieces from a table, else one share each */ pub pieces: bool, /* the pieces are compared where they meet */ pub look: bool }

/// Of a machine's cores, the part that several workers and their encoders turn into speed: 900 frames of moving cards
/// were done 2.4 times as fast by three workers on three cores, 1.5 to 1.6 times on two cores with four threads.
const USED: f64 = 0.8;
/// How long the drawing is expected to go on, of the time it has taken.
const AHEAD: f64 = 0.5;
/// The same for a page with WebGL, whose scenes are seldom over after an entrance. What is risked is little: this process
/// draws on while the others open the page, and they end when there is nothing for them.
const AHEAD_GL: f64 = 2.0;
/// What copying this process takes, in milliseconds, with what the copy needs to go on (1 GB of memory: 5 to 40).
const COPY: f64 = 50.0;
/// Frames that are looked at to tell what the next ones take.
const RECENT: usize = 15;

pub(crate) struct Auto {
    out: String, frames: u32, fps: u32, /* of a piece */ len: u32, max: u32, open_ms: f64, kind: Box<dyn Fn() -> Kind>,
    began: (Instant, f64), cores: f64, recent: VecDeque<(f64, f64)>, drawn_ms: f64,
    children: Vec<Child>, /* where the others are copies: the first of them, and for that one what it does */ other: Option<Other>, ahead: Option<Ahead>, /* this process could not be copied */ alone: bool, parts: Vec<Part>, seen: Value,
}

/// How long `left` frames from `at` on take `n` workers that together are as fast as `speed` single ones, and where the
/// shares of the others begin when all end at once. `frame`, `skip` and `open` are milliseconds with one worker; the pages
/// of the others have been through the frames before `from`.
fn plan(at: u32, frames: u32, frame: f64, (from, skip): (u32, f64), open: f64, n: u32, speed: f64) -> (f64, Vec<u32>) {
    let slower = n as f64 / speed.min(n as f64);
    let (frame, skip, open) = (frame * slower, skip * slower, open * slower);
    let cuts = |t: f64| {
        let mut x = at as f64 + t / frame;
        let mut all = vec![x];
        for _ in 1..n { x += (t - open - (x - from as f64) * skip).max(0.0) / frame; all.push(x); }
        all
    };
    let (mut lo, mut hi) = (0.0, (frames - at) as f64 * frame);
    for _ in 0..40 { let t = (lo + hi) / 2.0; if *cuts(t).last().unwrap() < frames as f64 { lo = t; } else { hi = t; } }
    let mut at: Vec<u32> = cuts(hi).iter().map(|x| (x.round() as u32).min(frames)).collect();
    at.pop();
    (hi, at)
}

impl Auto {
    pub(crate) fn new(out: &str, (frames, fps): (u32, u32), len: u32, max: u32, open_ms: f64, kind: Box<dyn Fn() -> Kind>) -> Auto {
        Auto { out: out.into(), frames, fps, len, max, open_ms, kind, began: (Instant::now(), cpu_ms()), cores: cores() as f64, recent: VecDeque::new(), drawn_ms: 0.0, children: vec![], other: None, ahead: None, alone: false, parts: vec![], seen: Value::Null }
    }
    fn table(&self) -> String { format!("{}.pieces", self.out) }
    fn threads(&self, n: u32) -> Option<usize> { crate::gl::threads::each(n, self.frames, self.fps) }
    fn seg(&self, k: u32) -> String { format!("{}.seg{k}.mp4", self.out) }

    /// After every frame: where this process is to stop, when now is the time to start others for the rest.
    pub(crate) fn cut(&mut self, s: Step) -> Option<u32> {
        if !self.children.is_empty() {
            // (a worker also stops where the pieces do not fit together, and then all is done again)
            let lost = self.children.iter_mut().any(|c| matches!(c.try_wait(), Ok(Some(s)) if !s.success() && s.code() != Some(join::AGAIN)));
            if lost && !pieces().is_some_and(|p| p.bad()) {
                for c in &mut self.children { let _ = c.kill(); let _ = c.wait(); }
                join::not_rendered(json!({ "failed_workers": 1, "auto": self.seen }))
            }
            return None;
        }
        if let Some(o) = &mut self.other {
            if o.failed() && !pieces().is_some_and(|p| p.bad()) { join::not_rendered(json!({ "failed_workers": 1, "auto": self.seen })) }
            if let Some(copy) = o.help(Pace { at: s.at, frame_ms: s.frame_ms, skip_ms: s.skip_ms, leave: 0 }) { (self.ahead, self.other) = (Some(copy), None); }
            return None;
        }
        self.drawn_ms += s.frame_ms;
        if self.recent.len() == RECENT { self.recent.pop_front(); }
        self.recent.push_back((s.frame_ms, s.skip_ms));
        // (MNEXT_AUTO=always: share every video, to test that)
        let always = std::env::var("MNEXT_AUTO").is_ok_and(|v| v == "always");
        if self.recent.len() < RECENT { return None; }
        let mean = |f: fn(&(f64, f64)) -> f64| self.recent.iter().map(f).sum::<f64>() / RECENT as f64;
        // the lower of what frames took lately and what they took so far
        let frame = mean(|r| r.0).min(self.drawn_ms / s.at as f64).max(1e-3);
        let skip = mean(|r| r.1).min(frame);
        // copies of this process have the page open, where this one has it
        let kind = (self.kind)();
        let copies = kind.pieces && kind.look && self.can_copy(s.at.div_ceil(self.len));
        let (open_ms, skip) = if copies { (COPY.min(self.open_ms), (s.at, skip)) } else { (self.open_ms, (0, skip)) };
        // a page whose WebGL is drawn by the processor can keep every core busy alone
        let busy = ((cpu_ms() - self.began.1) / (self.began.0.elapsed().as_secs_f64() * 1e3)).max(1.0);
        let speed = (USED * self.cores / busy).max(1.0);
        let plans: Vec<_> = (2..=self.max).map(|n| (n, plan(s.at, self.frames, frame, skip, open_ms, n, speed))).collect();
        let best = plans.iter().map(|p| p.1.0).fold(f64::INFINITY, f64::min);
        // as many as may be, where fewer are not clearly sooner done
        let (mut n, (with, mut cuts)) = plans.into_iter().rev().find(|p| p.1.0 <= best * if copies { 1.15 } else { 1.05 })?;
        if always { n = self.max; cuts = (1..n).map(|k| s.at + (self.frames - s.at) * k / n).collect(); }
        let sure = ((if kind.look { AHEAD_GL } else { AHEAD } * self.drawn_ms / frame) as u32).clamp(1, self.frames - s.at);
        let saved = |frames: u32, with: f64| (frames - s.at) as f64 * frame - with;
        let gain = saved(self.frames, with).min(saved(s.at + sure, plan(s.at, s.at + sure, frame, skip, open_ms, n, speed).0));
        self.seen = json!({ "at": s.at, "open_ms": open_ms, "frame_ms": frame, "skip_ms": skip.1, "busy_cores": busy, "cores": self.cores, "drawn_ms": self.drawn_ms, "alone_ms": (self.frames - s.at) as f64 * frame, "shared_ms": with, "gain_ms": gain, "workers": n });
        if gain <= if copies { 5.0 * open_ms } else { open_ms } && !always { return None; }
        if !kind.pieces {
            let ends = cuts.iter().skip(1).copied().chain([self.frames]);
            let shares: Vec<(u32, u32)> = cuts.iter().copied().zip(ends).filter(|s| s.0 < s.1).collect();
            for (k, &(lo, hi)) in shares.iter().enumerate() {
                self.parts.push((lo, hi, self.seg(k as u32)));
                self.children.push(join::worker((lo, hi), &self.seg(k as u32), None, self.threads(n)));
            }
            return cuts.first().copied();
        }
        let first = s.at.div_ceil(self.len);
        if first * self.len >= self.frames { return None; }
        if copies { return self.copies(s.at, first, n).then_some(first * self.len); }
        self.hand_out(first, n, kind.look, Guess { skip: (skip.1 / frame).min(0.9), open: self.open_ms / frame });
        Some(first * self.len)
    }

    /// Whether the video can be shared with copies of this process from piece `first` on.
    fn can_copy(&self, first: u32) -> bool { !self.alone && ahead::can(self.frames, first * self.len, self.len) }
    /// Shares the frames from piece `first` on among `n` workers, this process, which has drawn the frames before `at`, and
    /// copies of it, which are made then (src/ahead.rs). The first of them returns from here too, to do what `ahead` says.
    /// False when there are none.
    pub(crate) fn copies(&mut self, at: u32, first: u32, n: u32) -> bool {
        if !self.can_copy(first) { return false; }
        let file = self.table();
        set_pieces(Some(Pieces::of(Table::create(self.frames, file.as_ref()).unwrap_or_else(|e| panic!("{file}: {e}")).begin(self.len, first, Some((n, Guess::blind(0.0, self.len)))))));
        match ahead::begin(&self.out, at, first * self.len, n) {
            Begun::Draws(other) => self.other = Some(other),
            Begun::Ahead(ahead) => self.ahead = Some(ahead),
            Begun::Alone => { set_pieces(None); remove(file); self.alone = true; return false; }
        }
        self.cut_up(first);
        true
    }
    /// The files of the pieces from `first` on.
    fn cut_up(&mut self, first: u32) {
        for i in first..self.frames.div_ceil(self.len) { self.parts.push((i * self.len, ((i + 1) * self.len).min(self.frames), self.seg(i))); }
    }

    /// Starts `n` workers less one, this process, and shares the frames from piece `first` on among them.
    pub(crate) fn hand_out(&mut self, first: u32, n: u32, look: bool, guess: Guess) {
        let file = self.table();
        let table = Table::create(self.frames, file.as_ref()).unwrap_or_else(|e| panic!("{file}: {e}")).begin(self.len, first, look.then_some((n, guess)));
        set_pieces(Some(Pieces::of(table)));
        self.cut_up(first);
        for _ in 1..n { self.children.push(join::worker((0, self.frames), &self.out, Some(format!("{}:{file}", self.len)), self.threads(n))); }
    }

    /// The frames this process takes when its own range is done.
    pub(crate) fn next(&self, pace: Pace) -> Option<(u32, u32, Out)> {
        if let Some(o) = &self.other { return o.next(pace); }
        pieces()?.next(&self.out, self.len, self.frames, pace)
    }

    /// What this process is to do now if it has become a copy of the one that drew.
    pub(crate) fn ahead(&mut self) -> Option<Ahead> { self.ahead.take() }

    /// Waits for the others and joins what all made; `own` is this process's report.
    pub(crate) fn end(mut self, own: Value) -> Value {
        let workers = self.children.len();
        if workers == 0 && self.other.is_none() {
            // (a small canvas that a script wanted whole: src/gl/small.rs)
            if own.is_null() { join::start_over(&[], &self.out); }
            let mut own = own; own["auto"] = self.seen; return own;
        }
        let copies = self.other.is_some();
        let (reports, failed) = match self.other.take() { Some(o) => o.reports(), None => join::reports(std::mem::take(&mut self.children)) };
        let shared = pieces();
        let bad = shared.as_ref().is_some_and(|p| p.wrong()) || failed == join::AGAIN as u32 || own.is_null();
        let handed = shared.is_some();
        // (Windows does not take away a file that is still mapped)
        drop((shared, set_pieces(None)));
        if handed { remove(self.table()); }
        // this process began with the whole video in its file: now it is the first part
        let first = format!("{}.first.mp4", self.out);
        let _ = std::fs::rename(&self.out, &first);
        self.parts.insert(0, (0, self.parts[0].0, first));
        if bad { join::start_over(&self.parts, &self.out); }
        let reports: Vec<Value> = [own].into_iter().chain(reports).collect();
        let mut all = join::join(&self.out, self.frames, &self.parts, &reports, failed);
        // (a copy can have gone on for a worker that was done)
        let number = |r: &Value| r["worker"].as_u64().unwrap_or(0);
        let n = if copies { reports.iter().map(number).max().unwrap_or(0) as usize + 1 } else { 1 + workers };
        if copies {
            let of = |k: u64| reports.iter().filter(move |r| number(r) == k);
            all["workers_drawn"] = (0..n as u64).map(|k| of(k).filter_map(|r| r["drawn"].as_u64()).sum::<u64>()).collect();
            all["workers_ms"] = (0..n as u64).map(|k| of(k).filter_map(|r| r["busy_ms"].as_f64()).sum::<f64>()).collect();
        }
        all["workers"] = json!(n); all["own_page_per_worker"] = json!(!copies); all["auto"] = self.seen;
        all["pieces"] = json!(if handed { self.parts.len() } else { 0 });
        all
    }
}

#[cfg(test)]
mod tests {
    use super::plan;

    #[test]
    fn many_heavy_frames_are_shared_and_few_are_not() {
        // 900 frames of 36 ms after 15 of them, a page that opens in 0.3 s, three workers on two cores
        let (t, cuts) = plan(15, 900, 36.0, (0, 2.0), 300.0, 3, 1.6);
        assert!((19_000.0..24_000.0).contains(&t), "{t}");
        assert!(cuts.len() == 2 && 15 < cuts[0] && cuts[0] < cuts[1] && cuts[1] < 900, "{cuts:?}");
        // 80 frames of 8 ms are done before the others have opened the page
        let (t, _) = plan(10, 90, 8.0, (0, 1.0), 300.0, 3, 1.6);
        assert!(80.0 * 8.0 - t < 300.0, "{t}");
        // where going through a frame costs nearly what drawing it does, sharing gains nothing
        let (t, _) = plan(15, 360, 28.0, (0, 24.0), 300.0, 3, 1.6);
        assert!(345.0 * 28.0 - t < 300.0, "{t}");
    }
}
