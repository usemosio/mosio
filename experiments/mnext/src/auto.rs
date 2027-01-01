//! `--workers auto` where a worker is a process that opens the page itself (macOS, Windows, and on Linux one that cannot be copied).
//!
//! That costs what opening the page cost, and a short video is drawn sooner than that pays. So this process starts
//! alone and measures: what opening took, what a frame takes, what going through a frame without drawing it takes, and
//! how many cores it keeps busy by itself. Others are started when the frames that are left would be done sooner with
//! them, by more than one opening of the page. What is left is not taken to need more than half the time the drawing
//! has taken so far, whatever the frames say: the entrance of a page is often its only heavy part. So a render that
//! others turn out not to help has been long already, and loses little. This process goes on to the next place where
//! the video can be cut.
use crate::frames::Step;
use crate::join::{self, Part};
use crate::machine::{cores, cpu_ms};
use crate::page::st;
use crate::report::refuse;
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
/// Frames that are looked at to tell what the next ones take.
const RECENT: usize = 15;

pub(crate) struct Auto {
    out: String, frames: u32, /* of a piece */ len: u32, max: u32, open_ms: f64, kind: Box<dyn Fn() -> Kind>,
    began: (Instant, f64), cores: f64, recent: VecDeque<(f64, f64)>, drawn_ms: f64,
    children: Vec<Child>, parts: Vec<Part>, seen: Value,
}

/// How long `left` frames from `at` on take `n` workers that together are as fast as `speed` single ones, and where the
/// shares of the others begin when all end at once. `frame`, `skip` and `open` are milliseconds with one worker.
fn plan(at: u32, frames: u32, frame: f64, skip: f64, open: f64, n: u32, speed: f64) -> (f64, Vec<u32>) {
    let slower = n as f64 / speed.min(n as f64);
    let (frame, skip, open) = (frame * slower, skip * slower, open * slower);
    let cuts = |t: f64| {
        let mut x = at as f64 + t / frame;
        let mut all = vec![x];
        for _ in 1..n { x += (t - open - x * skip).max(0.0) / frame; all.push(x); }
        all
    };
    let (mut lo, mut hi) = (0.0, (frames - at) as f64 * frame);
    for _ in 0..40 { let t = (lo + hi) / 2.0; if *cuts(t).last().unwrap() < frames as f64 { lo = t; } else { hi = t; } }
    let mut at: Vec<u32> = cuts(hi).iter().map(|x| (x.round() as u32).min(frames)).collect();
    at.pop();
    (hi, at)
}

impl Auto {
    pub(crate) fn new(out: &str, frames: u32, len: u32, max: u32, open_ms: f64, kind: Box<dyn Fn() -> Kind>) -> Auto {
        Auto { out: out.into(), frames, len, max, open_ms, kind, began: (Instant::now(), cpu_ms()), cores: cores() as f64, recent: VecDeque::new(), drawn_ms: 0.0, children: vec![], parts: vec![], seen: Value::Null }
    }
    fn table(&self) -> String { format!("{}.pieces", self.out) }
    fn seg(&self, k: u32) -> String { format!("{}.seg{k}.mp4", self.out) }

    /// After every frame: where this process is to stop, when now is the time to start others for the rest.
    pub(crate) fn cut(&mut self, s: Step) -> Option<u32> {
        if !self.children.is_empty() {
            // (a worker also stops where the pieces do not fit together, and then all is done again)
            let lost = self.children.iter_mut().any(|c| matches!(c.try_wait(), Ok(Some(s)) if !s.success()));
            if lost && !pieces().is_some_and(|p| p.bad()) {
                // (one that met something mnext does not draw says so, and stops the render)
                for c in &mut self.children {
                    if !matches!(c.try_wait(), Ok(Some(s)) if s.code() == Some(join::REFUSED)) { continue; }
                    let report: Option<Value> = c.stdout.take().and_then(|o| serde_json::from_reader(o).ok());
                    for u in report.iter().flat_map(|r| r["unsupported"].as_array()).flatten() { if let Some(u) = u.as_str() { st().unsup.push(u.to_string()); } }
                }
                for c in &mut self.children { let _ = c.kill(); let _ = c.wait(); }
                let blocking = st().blocking();
                if !blocking.is_empty() { refuse(&blocking, Some(&self.out)); }
                join::not_rendered(json!({ "failed_workers": 1, "auto": self.seen }))
            }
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
        // a page whose WebGL is drawn by the processor can keep every core busy alone
        let busy = ((cpu_ms() - self.began.1) / (self.began.0.elapsed().as_secs_f64() * 1e3)).max(1.0);
        let speed = (USED * self.cores / busy).max(1.0);
        let plans: Vec<_> = (2..=self.max).map(|n| (n, plan(s.at, self.frames, frame, skip, self.open_ms, n, speed))).collect();
        let best = plans.iter().map(|p| p.1.0).fold(f64::INFINITY, f64::min);
        // as many as may be, where fewer are not clearly sooner done
        let (mut n, (with, mut cuts)) = plans.into_iter().rev().find(|p| p.1.0 <= best * 1.05)?;
        if always { n = self.max; cuts = (1..n).map(|k| s.at + (self.frames - s.at) * k / n).collect(); }
        let sure = ((AHEAD * self.drawn_ms / frame) as u32).clamp(1, self.frames - s.at);
        let saved = |frames: u32, with: f64| (frames - s.at) as f64 * frame - with;
        let gain = saved(self.frames, with).min(saved(s.at + sure, plan(s.at, s.at + sure, frame, skip, self.open_ms, n, speed).0));
        self.seen = json!({ "at": s.at, "open_ms": self.open_ms, "frame_ms": frame, "skip_ms": skip, "busy_cores": busy, "cores": self.cores, "drawn_ms": self.drawn_ms, "alone_ms": (self.frames - s.at) as f64 * frame, "shared_ms": with, "gain_ms": gain, "workers": n });
        if gain <= self.open_ms && !always { return None; }
        let kind = (self.kind)();
        if !kind.pieces {
            let ends = cuts.iter().skip(1).copied().chain([self.frames]);
            let shares: Vec<(u32, u32)> = cuts.iter().copied().zip(ends).filter(|s| s.0 < s.1).collect();
            for (k, &(lo, hi)) in shares.iter().enumerate() {
                self.parts.push((lo, hi, self.seg(k as u32)));
                self.children.push(join::worker((lo, hi), &self.seg(k as u32), None));
            }
            return cuts.first().copied();
        }
        let first = s.at.div_ceil(self.len);
        if first * self.len >= self.frames { return None; }
        let file = self.table();
        let table = Table::create(self.frames, file.as_ref()).unwrap_or_else(|e| panic!("{file}: {e}")).from(first);
        set_pieces(Some(Pieces::of(table, kind.look)));
        for i in first..self.frames.div_ceil(self.len) { self.parts.push((i * self.len, ((i + 1) * self.len).min(self.frames), self.seg(i))); }
        for _ in 1..n { self.children.push(join::worker((0, self.frames), &self.out, Some(format!("{}:{file}", self.len)))); }
        Some(first * self.len)
    }

    /// The pieces this process takes when its own range is done.
    pub(crate) fn next(&self) -> Option<Part> {
        pieces()?.take(self.len, self.frames).map(|(i, lo, hi)| (lo, hi, self.seg(i)))
    }

    /// Waits for the others and joins what all made; `own` is this process's report.
    pub(crate) fn end(mut self, own: Value) -> Value {
        if self.children.is_empty() { let mut own = own; own["auto"] = self.seen; return own; }
        let n = 1 + self.children.len();
        let (reports, failed) = join::reports(std::mem::take(&mut self.children));
        let shared = pieces();
        // (where a worker is missing, pieces that do not fit together say nothing)
        let bad = shared.as_ref().is_some_and(|p| if failed > 0 { p.bad() } else { p.wrong() });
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
        all["workers"] = json!(n); all["own_page_per_worker"] = json!(true); all["auto"] = self.seen;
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
        let (t, cuts) = plan(15, 900, 36.0, 2.0, 300.0, 3, 1.6);
        assert!((19_000.0..24_000.0).contains(&t), "{t}");
        assert!(cuts.len() == 2 && 15 < cuts[0] && cuts[0] < cuts[1] && cuts[1] < 900, "{cuts:?}");
        // 80 frames of 8 ms are done before the others have opened the page
        let (t, _) = plan(10, 90, 8.0, 1.0, 300.0, 3, 1.6);
        assert!(80.0 * 8.0 - t < 300.0, "{t}");
        // where going through a frame costs nearly what drawing it does, sharing gains nothing
        let (t, _) = plan(15, 360, 28.0, 24.0, 300.0, 3, 1.6);
        assert!(345.0 * 28.0 - t < 300.0, "{t}");
    }
}
