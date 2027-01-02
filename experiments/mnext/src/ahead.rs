//! Workers of a WebGL page that are copies of one process (Linux), so that the page is opened once and no worker runs the
//! scripts of the frames before its own.
//!
//! The process that has the page open draws from where it is. A copy of it, made by `copy` in src/copy.rs, goes ahead: it
//! runs the scripts of the frames and draws nothing, and where the rest of the video is to be shared (`Runs::leave`) it
//! leaves a copy of itself that draws from there. The last part it draws itself. From there on all are workers like others
//! (src/share.rs), and where two meet, their frames are compared. But one that comes to the end of its run does not go
//! through the frames between to take a part of another's: it is done, and the worker with the most left makes a copy of
//! itself that takes that part (`help`). That one goes on for the first, so there are never more at work than were asked for.
//!
//! The processes end with the one they were copied from (src/stop.rs). So each waits for its copies, and the one that drew
//! first, which joins the video, for all. Each leaves its report in a file.
use crate::copy::{Copy, copy};
use crate::frames::{Step, Turn, frames_range};
use crate::gl;
use crate::page::st;
use crate::share::{Due, Leave, Out, Pace, Runs};
use crate::workers::{pieces, remove};
use serde_json::Value;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};

static COPIED: AtomicBool = AtomicBool::new(false);
static NEW: AtomicBool = AtomicBool::new(false);
/// Whether this process is a copy.
pub(crate) fn copied() -> bool { COPIED.load(SeqCst) }
/// Whether it has become the one that goes ahead: true once.
pub(crate) fn new() -> bool { NEW.swap(false, SeqCst) }

/// Whether a page can be left to copies: its WebGL is drawn by the processor, and no decoder of a video is running, which
/// two processes would read from.
pub(crate) fn can(frames: u32, first: u32, len: u32) -> bool {
    let st = st();
    frames > first + len && cfg!(all(target_os = "linux", target_arch = "x86_64", target_env = "gnu")) && st.gpu.is_none() && st.gr.is_none() && st.driver.as_ref().is_some_and(|d| !d.gpu) && st.media.videos.is_empty()
}
fn works() -> bool { #[cfg(target_os = "linux")] { st().driver.as_ref().is_none_or(gl::Driver::works) } #[cfg(not(target_os = "linux"))] { false } }
fn report(out: &str, k: u64) -> String { format!("{out}.copy{k}.json") }

/// The copies this process has made, all children of it.
#[derive(Default)]
struct Copies(Vec<i32>);
impl Copies {
    /// Whether one has ended and not well. Those that have ended well are gone from here.
    fn failed(&mut self) -> bool {
        let mut failed = false;
        self.0.retain(|p| match end_of(*p) { None => true, Some(ok) => { failed |= !ok; false } });
        failed
    }
    /// Waits until all have ended well (true) or one has not.
    fn wait(&mut self) -> bool {
        while !self.failed() {
            if self.0.is_empty() { return true; }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        false
    }
}
/// Whether that child has ended, and well.
#[cfg(unix)]
fn end_of(pid: i32) -> Option<bool> {
    let mut code = 0;
    loop {
        // SAFETY: a child of this process that nothing else waits for
        match unsafe { libc::waitpid(pid, &mut code, libc::WNOHANG) } {
            0 => return None,
            p if p == pid => { if code != 0 { eprintln!("mnext: a worker ended with {}", <std::process::ExitStatus as std::os::unix::process::ExitStatusExt>::from_raw(code)); } return Some(code == 0) }
            _ if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted => {}
            _ => return Some(false),
        }
    }
}
#[cfg(not(unix))]
fn end_of(_: i32) -> Option<bool> { None }

/// The others, seen from the process that drew first.
pub(crate) struct Other { out: String, frames: u32, len: u32, failed: bool, copies: Copies }
impl Other {
    pub(crate) fn failed(&mut self) -> bool { self.failed |= self.copies.failed(); self.failed }
    /// Where this process draws next; without that it says that it has nothing to do.
    pub(crate) fn next(&self, pace: Pace) -> Option<(u32, u32, Out)> { on(&self.out, self.frames, 0, pace) }
    /// After a frame: leaves a copy for a worker that has nothing to do, if it is for this process to do. Gives what the
    /// copy is to do, in that one.
    pub(crate) fn help(&mut self, pace: Pace) -> Option<Ahead> {
        let k = help(&mut self.copies, pace)?;
        Some(Ahead { out: self.out.clone(), at: pace.at, frames: self.frames, len: self.len, many: false, compare: false, to_leave: 0, skip_ms: 0.0, role: Role::Worker, from: Some(pace), worker: k, workers: 0, copies: Copies::default() })
    }
    /// The reports of all copies, and whether one failed.
    pub(crate) fn reports(mut self) -> (Vec<Value>, u32) {
        let ok = !self.failed && self.copies.wait();
        let n = pieces().map_or(0, |p| p.reports().load(SeqCst));
        let all = (0..n).filter_map(|k| { let file = report(&self.out, k); let r = std::fs::read(&file).ok(); remove(&file); serde_json::from_slice(&r?).ok() }).collect();
        (all, !ok as u32)
    }
}
fn on(out: &str, frames: u32, worker: u32, pace: Pace) -> Option<(u32, u32, Out)> {
    let all = pieces()?;
    let lo = all.runs().next(pace);
    if lo.is_none() { all.runs().idle(worker); }
    lo.map(|lo| (lo, frames, Out::Pieces(out.into())))
}
/// The number of the worker the copy goes on for, in that copy.
fn help(copies: &mut Copies, pace: Pace) -> Option<u32> {
    let all = pieces()?;
    // (this one only waits, or goes past frames)
    if pace.frame_ms == 0.0 { return None; }
    let k = all.runs().help(pace.at)?;
    st().media.videos.values_mut().for_each(|v| v.close());
    match copy(works) {
        Copy::Made(pid) => copies.0.push(pid),
        Copy::None => all.runs().alone(),
        Copy::Here => { COPIED.store(true, SeqCst); NEW.store(true, SeqCst); return Some(k); }
    }
    None
}

/// What this process is once `begin` has made its copy.
pub(crate) enum Begun { /* it draws on */ Draws(Other), /* it is the copy */ Ahead(Ahead), /* there is no copy */ Alone }
/// Shares the frames of a video among `n` workers, this process, which has drawn those before `at` and draws on to
/// `first`, and copies. The table is there already.
pub(crate) fn begin(out: &str, at: u32, first: u32, n: u32) -> Begun {
    let all = pieces().unwrap();
    let runs = all.runs();
    runs.clear();
    runs.lay_one(first);
    runs.led(Runs::many(runs.frames, first, runs.len, n));
    match copy(works) {
        Copy::Made(pid) => Begun::Draws(Other { out: out.into(), frames: runs.frames, len: runs.len, failed: false, copies: Copies(vec![pid]) }),
        Copy::Here => {
            COPIED.store(true, SeqCst);
            NEW.store(true, SeqCst);
            let many = Runs::many(runs.frames, first, runs.len, n);
            Begun::Ahead(Ahead { out: out.into(), at, frames: runs.frames, len: runs.len, many, compare: all.probed(first + runs.len), to_leave: n - 1, skip_ms: 0.0, role: Role::Ahead, from: None, worker: 1, workers: 1, copies: Copies::default() })
        }
        Copy::None => Begun::Alone,
    }
}

/// The cores with nothing to do at this moment, by the number of threads that run or could (`/proc/loadavg`).
pub(crate) fn idle() -> usize {
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    let run = std::fs::read_to_string("/proc/loadavg").ok().and_then(|l| l.split_whitespace().nth(3)?.split('/').next()?.parse::<usize>().ok()).unwrap_or(cores);
    // (this one is among them)
    (cores + 1).saturating_sub(run)
}
/// Copies look at the page in place of this process, which goes on; this is one of them, with its number; there are none.
pub(crate) enum Aside { Look(Lookers), Here(usize), Alone }
pub(crate) struct Lookers { file: String, n: usize, copies: Copies }
/// `n` copies, which write what they find to files named after `file`.
pub(crate) fn aside(file: &str, n: usize) -> Aside {
    let st = st();
    if st.gpu.is_some() || st.gr.is_some() || st.driver.as_ref().is_some_and(|d| d.gpu) || !st.media.videos.is_empty() { return Aside::Alone; }
    let mut copies = Copies::default();
    for k in 0..n {
        match copy(works) {
            Copy::Made(pid) => copies.0.push(pid),
            Copy::Here => return Aside::Here(k),
            // (the last of them would have said it: so nothing is said yet)
            Copy::None => { copies.wait(); for k in 0..k { remove(&format!("{file}{k}")); } return Aside::Alone; }
        }
    }
    Aside::Look(Lookers { file: file.into(), n, copies })
}
impl Lookers {
    /// Whether one of them has failed by now, so that nothing will be said.
    pub(crate) fn failed(&mut self) -> bool { self.copies.failed() }
    /// What they found together, when all are done. None when one of them failed.
    pub(crate) fn found(mut self) -> Option<Vec<String>> {
        let ok = self.copies.wait();
        let all = read(&self.file);
        remove(&self.file);
        swept(&self.file, self.n);
        all.filter(|_| ok)
    }
}
fn read(file: &str) -> Option<Vec<String>> { serde_json::from_slice(&std::fs::read(file).ok()?).ok() }
/// Ends one of the `n` of them, which has found `what`. The last one puts together what all have found and says it: the
/// process they are copies of may be drawing.
pub(crate) fn said(file: &str, k: usize, n: usize, what: &[String]) -> ! {
    let own = format!("{file}{k}");
    // (whoever sees a file sees all of it)
    let write = |to: &str, what: &[String]| { let new = format!("{own}.new"); std::fs::write(&new, serde_json::json!(what).to_string()).and_then(|()| std::fs::rename(&new, to)) };
    if write(&own, what).is_err() { end(1) }
    let all = || -> Option<Vec<String>> { let mut all = vec![]; for k in 0..n { all.append(&mut read(&format!("{file}{k}"))?); } all.sort(); all.dedup(); Some(all) };
    let Some(all) = all() else { end(0) };
    // (two can be the last)
    if std::fs::OpenOptions::new().write(true).create_new(true).open(format!("{file}.last")).is_err() { end(0) }
    let ok = write(file, &all).is_ok();
    if ok { println!("{}", serde_json::json!({ "renders": true, "unsupported": all })); }
    end(!ok as i32)
}
/// Takes away what `said` left.
fn swept(file: &str, n: usize) { for k in 0..n { remove(&format!("{file}{k}")); } remove(&format!("{file}.last")); }

#[derive(PartialEq)]
enum Role { /* goes past frames, and leaves copies */ Ahead, /* draws */ Worker, /* draws one frame, to be compared */ Probe }
/// The process that goes ahead, and the copies it and others leave.
pub(crate) struct Ahead {
    out: String,
    /// The frame its page comes to next, where it begins.
    at: u32,
    frames: u32, len: u32,
    /// Whether the next copy is the one that draws a frame to be compared.
    compare: bool,
    /// Whether it leaves a copy whenever a worker is free (`Runs::due`).
    many: bool,
    /// Workers that have still to begin, this one too.
    to_leave: u32,
    skip_ms: f64, role: Role,
    /// Of a copy made for a worker that had nothing to do: how fast the one drew that it is a copy of.
    from: Option<Pace>,
    /// The number of this worker, and how many there are so far besides the one that drew first.
    worker: u32, workers: u32,
    copies: Copies,
}
impl Ahead {
    fn next(&mut self, pace: Pace) -> Option<(u32, u32, Out)> {
        if self.role == Role::Probe { return None; }
        if self.role == Role::Ahead {
            self.skip_ms = pace.skip_ms;
            // where the next piece begins
            let f = (pace.at + 1).max(self.at).next_multiple_of(self.len);
            if f < self.frames { return Some((f, self.frames, Out::Pieces(self.out.clone()))); }
            self.role = Role::Worker;
        }
        on(&self.out, self.frames, self.worker, self.from.take().map_or(pace, |p| Pace { leave: pace.leave, ..p }))
    }
    fn turn(&mut self, f: u32) -> Turn {
        if self.role != Role::Ahead { return Turn::Draw; }
        let all = pieces().unwrap();
        let probe = self.compare && all.probed(f);
        let (mut late, mut who) = (false, self.workers + 1);
        if probe {
            self.compare = false;
        } else if self.many {
            let runs = all.runs();
            match runs.due(f, self.to_leave > 1 || runs.free(false).is_some()) {
                Due::Not => return Turn::Pass,
                // (for a worker that has not begun, or that is done)
                Due::Free => if self.to_leave > 1 { self.to_leave -= 1 } else if let Some(k) = runs.free(true) { who = k },
                own => { runs.led(false); self.role = Role::Worker; return if own == Due::Late { Turn::Pass } else { Turn::Draw }; }
            }
        } else {
            match all.runs().leave(self.at, f, self.to_leave, self.skip_ms) { Leave::Not => return Turn::Pass, Leave::Here => {} Leave::Late => late = true }
            self.to_leave -= 1;
            if self.to_leave == 0 { self.role = Role::Worker; return if late { Turn::Pass } else { Turn::Draw }; }
        }
        // a decoder that runs is this process's alone: who needs the video starts one
        st().media.videos.values_mut().for_each(|v| v.close());
        match copy(works) {
            Copy::Made(pid) => { self.copies.0.push(pid); self.workers += (!probe && who > self.workers) as u32; Turn::Pass }
            Copy::Here => {
                (self.role, self.worker, self.copies) = (if probe { Role::Probe } else { Role::Worker }, who, Copies::default());
                if probe { Turn::Compare } else if late { Turn::Late } else { Turn::Copied }
            }
            // then this process draws it
            Copy::None => if probe || late { Turn::Pass } else { all.runs().alone(); self.role = Role::Worker; Turn::Draw },
        }
    }
    /// After a frame. Ends this process when a copy has failed: the others, and the one that waits for this, see that.
    fn look(&mut self, s: Step) {
        if self.copies.failed() { end(1) }
        let pace = Pace { at: s.at, frame_ms: s.frame_ms, skip_ms: s.skip_ms, leave: 0 };
        if self.role != Role::Worker { return; }
        if let Some(k) = help(&mut self.copies, pace) { (self.at, self.from, self.worker, self.copies) = (s.at, Some(pace), k, Copies::default()); }
    }
    /// Goes ahead, draws, and ends the process.
    pub(crate) fn go(self, scope: &mut v8::HandleScope, w: u32, h: u32, fps: u32, enc_args: &(String, String)) -> ! {
        let me = std::cell::RefCell::new(self);
        let mut r = loop {
            // (what it is a copy of has counted until here)
            new();
            (st().canvas_ms, st().media_ms, st().check.ms) = (0.0, 0.0, 0.0);
            let at = me.borrow().at;
            let r = frames_range(scope, &mut |pace| me.borrow_mut().next(pace), &mut |s| { me.borrow_mut().look(s); None }, at, &mut |f| me.borrow_mut().turn(f), w, h, fps, enc_args);
            // (nothing: this is a copy of the one that was drawing there)
            if !r.is_null() { break r; }
        };
        let mut me = me.into_inner();
        if me.role == Role::Probe { end(0) }
        gl::report(&mut r, st().driver.as_ref().map(gl::Driver::drew));
        r["worker"] = me.worker.into();
        let k = pieces().unwrap().reports().fetch_add(1, SeqCst);
        let _ = std::fs::write(report(&me.out, k), r.to_string());
        end(!me.copies.wait() as i32)
    }
}
fn end(code: i32) -> ! {
    st().media.videos.values_mut().for_each(|v| v.close());
    // SAFETY: ends the process and runs nothing of it
    unsafe { libc::_exit(code) }
}
