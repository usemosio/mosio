//! Shared export state, the run scheduler and the scene/transition workers that capture pages.

use super::*;

pub(super) struct Shared<'a> {
    pub(super) plan: &'a Plan,
    pub(super) env: &'a Env,
    pub(super) origin: String,
    pub(super) cache: &'a Cache,
    pub(super) work: PathBuf,
    pub(super) queue: Mutex<VecDeque<usize>>,
    pub(super) abort: AtomicBool,
    /// cancelled by the first failure (and by the global token): stops every worker's CDP waits promptly
    pub(super) job: crate::lifecycle::CancelToken,
    pub(super) error: Mutex<Option<anyhow::Error>>,
    pub(super) done: Mutex<HashMap<usize, Entry>>,
    pub(super) times: Mutex<Profile>,
    pub(super) canary: bool,
    pub(super) policy: crate::canary::Policy,
    /// one record per canary comparison, for the report's `determinism` entry
    pub(super) canary_log: Mutex<Vec<Value>>,
    pub(super) diag_dir: PathBuf,
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) fps: u32,
    pub(super) trace: Mutex<Vec<Value>>,
    pub(super) t0: Instant,
    pub(super) progress: Option<Progress>,
    /// frames encoded per segment in the current attempt (a crash retry subtracts its segment's partial count)
    pub(super) ticks: Mutex<HashMap<usize, u64>>,
    pub(super) frames_to_render: u64,
    /// (time of the last progress event, highest frames_done emitted): emitted values never go backwards
    pub(super) last_progress: Mutex<(Instant, u64)>,
    /// scene runs (indices into the plan) of which only the transition edge frames are rendered: a part's halo
    pub(super) halo: std::collections::HashSet<usize>,
    /// the slices of the scene runs to render, and who takes which
    pub(super) sched: Mutex<Sched>,
}

/// One captured slice of a scene run, kept until every slice of the run is done (its body frames went to the
/// encoders of the pieces they belong to).
pub(super) struct SliceOut {
    pub(super) head: Vec<String>,
    pub(super) tail: Vec<String>,
    pub(super) stateful: bool,
    /// the slice's first frame, when its page replayed the frames before it (not sequential from frame 0)
    pub(super) replayed_first: Option<crate::render::Frame>,
    /// the next slice's first frame rendered sequentially on this slice's page, when another page took that slice
    pub(super) next_first: Option<crate::render::Frame>,
    /// the run's frame at the canary frame, when it is in this slice
    pub(super) canary: Option<crate::render::Frame>,
}

/// The encoder of one piece of a run, started by the first page that captures a frame of it (`resume::Piece`).
pub(super) type PieceSlot = Arc<Mutex<Piece>>;

pub(super) struct RunWork {
    pub(super) slices: Vec<(u32, u32)>,
    /// one per encoded piece (one GOP of body frames), in order
    pub(super) pieces: Vec<PieceSlot>,
    pub(super) taken: Vec<bool>,
    pub(super) outs: Vec<Option<SliceOut>>,
    /// pages working on this run now (each but the first replayed the frames before its slice)
    pub(super) pages: usize,
    /// the scene is stateful (clock, rAF, timers or RNG after load): one page renders the run from frame 0, since each
    /// further page would replay every frame before its slice
    pub(super) serial: bool,
}

/// Work-splitting over the slices of the scene runs. A worker continues on its page with the next slice of its run
/// (no replay); otherwise it starts a run nobody has started; otherwise it takes the middle of the longest stretch of
/// slices nobody has taken, so a run is split in halves and pages replay only at the split points. With one worker
/// every run is rendered sequentially on one page, as before slicing.
#[derive(Default)]
pub(super) struct Sched {
    pub(super) runs: BTreeMap<usize, RunWork>,
    /// the most pages one run is split over (`pages_per_run`)
    pub(super) max_pages: usize,
    /// pages start their slices with a direct seek: a new page costs no replay
    pub(super) direct: bool,
}

/// The most pages one scene run is split over: one page keeps about two CPUs busy (its renderer, SwiftShader raster
/// and the screenshot encode, plus its FFmpeg), and each further page first replays the frames before its slice, so
/// pages beyond that only add replay. Measured on a 300-frame 1080x1920 scene in Docker with 4 CPUs: one page 21.8 s,
/// two 16.3-17.8 s, three 17.8-23.2 s, four 18.9 s. `MOSIO_RUN_PAGES` overrides it (measurements).
pub(crate) fn pages_per_run() -> usize {
    if let Some(n) = std::env::var("MOSIO_RUN_PAGES").ok().and_then(|v| v.parse::<usize>().ok()) {
        return n.max(1);
    }
    std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2).div_ceil(2).max(1)
}

/// Replayed frames that cost about as much as one captured frame (a replayed frame is composited and presented, only
/// not read back): a page is split off for a stretch only when it captures at least a quarter of what it replays.
/// Without this a 900-frame scene in 1 s slices replayed 2880 frames on 4 pages instead of 1440 (E2B, 8 vCPU).
pub(super) const REPLAY_PER_FRAME: u32 = 4;

impl Sched {
    /// Take slice `k` of run `seg` for a page of its own.
    pub(super) fn take(&mut self, seg: usize, k: usize) -> (usize, usize) {
        let r = self.runs.get_mut(&seg).expect("planned run");
        r.taken[k] = true;
        r.pages += 1;
        (seg, k)
    }
    /// Take slice `k` of run `seg` when nobody has (the worker that rendered slice `k - 1` continues on its page).
    pub(super) fn claim(&mut self, seg: usize, k: usize) -> bool {
        let free = self.runs.get(&seg).and_then(|r| r.taken.get(k)) == Some(&false);
        if free {
            self.runs.get_mut(&seg).expect("checked").taken[k] = true;
        }
        free
    }
    /// The next slice for a worker without a slice to continue with.
    pub(super) fn pick(&mut self) -> Option<(usize, usize)> {
        // a run nobody has started: the longest first (the last, long scene would otherwise start when the others end
        // and be the tail of the render); equal lengths in timeline order
        let len = |r: &RunWork| r.slices.last().map_or(0, |l| l.1) - r.slices.first().map_or(0, |f| f.0);
        let untouched = self
            .runs
            .iter()
            .filter(|(_, r)| r.taken.iter().all(|t| !t))
            .fold(None, |best: Option<(usize, u32)>, (&s, r)| if best.is_none_or(|b| len(r) > b.1) { Some((s, len(r))) } else { best });
        if let Some((s, _)) = untouched {
            return Some(self.take(s, 0));
        }
        // longest stretch of untaken slices (the first one on ties): its middle while a page works on the run (it
        // continues into the first half), else its start
        let mut best: Option<(usize, usize, usize)> = None; // (seg, first, len)
        for (&s, r) in self.runs.iter().filter(|(_, r)| r.pages < if r.serial { 1 } else { self.max_pages.max(1) }) {
            let mut k = 0;
            while k < r.taken.len() {
                if r.taken[k] {
                    k += 1;
                    continue;
                }
                let a = k;
                while k < r.taken.len() && !r.taken[k] {
                    k += 1;
                }
                // a single slice right after one in progress: that page continues into it without replaying
                let next_to_work = a > 0 && r.outs[a - 1].is_none();
                if k - a == 1 && next_to_work {
                    continue;
                }
                // a new page in the middle replays every frame before it: not worth it for the last few slices of a
                // stretch that the page in progress will reach anyway (the frames it would render must be at least
                // `1 / REPLAY_PER_FRAME` of those it replays)
                if next_to_work && r.pages > 0 && !self.direct {
                    let mid = a + (k - a) / 2;
                    let (start, work) = (r.slices[mid].0, r.slices[k - 1].1.saturating_sub(r.slices[mid].0));
                    if work * REPLAY_PER_FRAME < start {
                        continue;
                    }
                }
                if best.is_none_or(|b| k - a > b.2) {
                    best = Some((s, a, k - a));
                }
            }
        }
        best.map(|(s, a, len)| {
            let k = if self.runs[&s].pages > 0 { a + len / 2 } else { a };
            self.take(s, k)
        })
    }
    /// Run `seg` turned out stateful: from now on one page renders it, in order.
    pub(super) fn serialize(&mut self, seg: usize) {
        if let Some(r) = self.runs.get_mut(&seg) {
            r.serial = true;
        }
    }
    /// Give a slice back (its attempt failed and is retried).
    pub(super) fn untake(&mut self, seg: usize, k: usize) {
        if let Some(r) = self.runs.get_mut(&seg) {
            r.taken[k] = false;
        }
    }
    /// A page stops working on run `seg` (it moves on, or it crashed).
    pub(super) fn leave(&mut self, seg: usize) {
        if let Some(r) = self.runs.get_mut(&seg) {
            r.pages = r.pages.saturating_sub(1);
        }
    }
    /// Store a finished slice; all slices of the run and its pieces when this was the last one.
    pub(super) fn finish(&mut self, seg: usize, k: usize, out: SliceOut) -> Option<(Vec<SliceOut>, Vec<PieceSlot>)> {
        let r = self.runs.get_mut(&seg).expect("planned run");
        r.outs[k] = Some(out);
        if r.outs.iter().all(Option::is_some) {
            Some((r.outs.iter_mut().map(|o| o.take().expect("checked")).collect(), std::mem::take(&mut r.pieces)))
        } else {
            None
        }
    }
}

/// Worker progress counter key of slice `k` of segment `seg`.
pub(super) fn tick_key(seg: usize, k: usize) -> usize {
    (seg << 20) | k
}

impl Shared<'_> {
    pub(super) fn out_size(&self) -> (u32, u32) {
        // every scene of a project shares the output size; SceneCtx owns the rule
        self.plan.ctxs.first().map_or((self.width, self.height), SceneCtx::out_size)
    }
    pub(super) fn fail(&self, e: anyhow::Error) {
        self.abort.store(true, Ordering::SeqCst);
        self.job.cancel();
        self.error.lock_or_recover().get_or_insert(e);
    }
    /// Extra Chromium flags for this export. A preset `scale` != 1 must also scale the compositor surface:
    /// `Emulation.setDeviceMetricsOverride` alone changes layout DSF, but BeginFrame screenshots keep the window's
    /// logical size: `--preset uhd`, scale 3, captured 1280x720). The DSF is part of every scene key.
    /// The renderer profile's extra flags (part of the fingerprint) come first.
    pub(super) fn browser_flags(&self) -> Vec<String> {
        let mut f = self.env.extra_flags.clone();
        if let Some(d) = self.plan.ctxs.first().map(|c| c.dsf).filter(|d| (d - 1.0).abs() > f64::EPSILON) {
            f.push(format!("--force-device-scale-factor={d}"));
        }
        f
    }
    /// Send an event; `t_ms` is stamped by the receiver (one clock for the whole command).
    pub(super) fn emit(&self, v: Value) {
        if let Some(p) = &self.progress {
            (p.0)(v);
        }
    }
    /// `n` more output frames of segment `seg` encoded; emits a throttled `progress` event (`force` = always). The
    /// count and the emission happen under one lock, and the emitted value is clamped so it never decreases and never
    /// exceeds `frames_to_render`, also across crash retries.
    pub(super) fn tick(&self, seg: usize, n: u64, force: bool) {
        let mut last = self.last_progress.lock_or_recover();
        let done = {
            let mut t = self.ticks.lock_or_recover();
            *t.entry(seg).or_insert(0) += n;
            t.values().sum::<u64>().min(self.frames_to_render)
        };
        if self.progress.is_none() || !(force || last.0.elapsed() >= PROGRESS_EVERY) {
            return;
        }
        let shown = done.max(last.1);
        *last = (Instant::now(), shown);
        self.emit(json!({ "event": "progress", "frames_done": shown, "frames_to_render": self.frames_to_render }));
    }
    /// A segment is retried from scratch: forget the frames its failed attempt had counted.
    pub(super) fn untick(&self, seg: usize) {
        self.ticks.lock_or_recover().remove(&seg);
    }
    pub(super) fn span(&self, name: &str, ts: u64, tid: usize) {
        self.trace
            .lock_or_recover()
            .push(json!({ "name": name, "ph": "X", "ts": ts, "dur": self.t0.elapsed().as_micros() as u64 - ts, "pid": 1, "tid": tid }));
    }
}

/// A worker's open page: the scene run it belongs to and the next frame it would render sequentially.
pub(super) struct OpenPage<'b> {
    pub(super) seg: usize,
    pub(super) next: u32,
    pub(super) page: ScenePage<'b>,
}

/// Phase 1 unit: slice `k` of a scene run. The page continues from the previous slice when the worker rendered that
/// one; otherwise a fresh page replays the frames before the slice without screenshots (canonical history: frame f
/// is frame f of a sequential run from frame 0, docs/ARCHITECTURE.md). Frames before the body and after it are kept
/// as PNG blobs (transition edges); body frames stream into the encoder of their piece, in frame order.
pub(super) fn render_slice<'b>(
    sh: &Shared,
    seg_idx: usize,
    k: usize,
    (from, to): (u32, u32),
    b: &'b Browser,
    open: &mut Option<OpenPage<'b>>,
    local: &mut Profile,
) -> Result<SliceOut> {
    let seg = &sh.plan.segments[seg_idx];
    let SegKind::Body { scene, start, end } = seg.kind.clone() else { bail!("not a scene run") };
    if open.as_ref().is_some_and(|o| o.seg != seg_idx || o.next != from)
        && let Some(o) = open.take()
    {
        local.stages.add(&o.page.times);
        o.page.close();
    }
    let fresh = open.is_none();
    if fresh {
        let mut page = ScenePage::open(b, &sh.origin, sh.plan.ctxs[scene].clone())?;
        page.fast_replay();
        if from > 0 && sh.plan.ctxs[scene].direct && !sh.sched.lock_or_recover().runs[&seg_idx].serial {
            // opt-in (`MOSIO_SLICE_SEEK=direct`): no replay of the frames before the slice. A scene that then shows
            // clock/rAF/timer/RNG use falls back to a replay from frame 0 by itself.
            page.direct_seek();
            page.bail_on_stateful();
        }
        *open = Some(OpenPage { seg: seg_idx, next: 0, page });
    }
    let o = open.as_mut().expect("opened above");
    let capture = o.page.ctx.out_size();
    let pieces = sh.sched.lock_or_recover().runs[&seg_idx].pieces.clone();
    let len = sh.plan.slice_frames;
    let mut out = SliceOut { head: Vec::new(), tail: Vec::new(), stateful: false, replayed_first: None, next_first: None, canary: None };
    let canary_f = (start + 10).min(end - 1);
    // the few frames the joins and the canary compare are decoded here; every other frame goes to the encode thread
    let decoded = |png: &Arc<[u8]>, f: u32| -> Result<crate::render::Frame> {
        let (rgba, cw, ch) = crate::render::decode_image(png)?;
        anyhow::ensure!((cw, ch) == capture, "E_CAPTURE: frame {f}: captured {cw}x{ch}, expected {}x{}", capture.0, capture.1);
        Ok(crate::render::Frame { rgba: Arc::new(rgba), png: png.clone() })
    };
    for f in from..to {
        sh.job.check("frame")?;
        let (png, _) = o.page.frame_image(f)?;
        o.next = f + 1;
        if f == from && fresh && from > 0 && sh.canary {
            out.replayed_first = Some(decoded(&png, f)?);
        }
        if sh.canary && f == canary_f {
            out.canary = Some(decoded(&png, f)?);
        }
        if f < start || f >= end {
            let t = Instant::now();
            let d = sh.cache.put_bytes(&png)?;
            local.cache_store_ms += t.elapsed().as_secs_f64() * 1000.0;
            if f < start {
                out.head.push(d)
            } else {
                out.tail.push(d)
            }
            continue;
        }
        let p = ((f - start) / len) as usize;
        let mut slot = pieces.get(p).context("E_INTERNAL: frame outside the run's pieces")?.lock_or_recover();
        if matches!(*slot, Piece::Idle) {
            let tmp = sh.work.join(format!("{}.{p}.{}", seg.key, sh.plan.preset.container()));
            let first = start + p as u32 * len;
            let spill = sh.work.join(format!("{}.{p}.early", seg.key));
            let enc = SliceEnc::start(sh, tmp, capture, jpeg_direct(&sh.plan.ctxs[scene].capture, &sh.plan.preset, capture))?;
            *slot = Piece::Open(PieceEnc::new(enc, first, (first + len).min(end), spill));
        }
        // a piece taken from the cache (or already encoded) needs no frame: this slice renders transition edge frames
        let completed = match &mut *slot {
            Piece::Open(e) => {
                e.put(f, png)?;
                e.order.next == e.order.end
            }
            _ => false,
        };
        drop(slot);
        if completed {
            // the pieces that were complete before this one are stored now: an interrupted render keeps them
            checkpoint_pieces(sh, seg_idx, p, &pieces, local)?;
        }
        sh.tick(tick_key(seg_idx, k), 1, false);
    }
    out.stateful = !o.page.why.is_empty();
    Ok(out)
}

/// The next slice's first frame on this page, sequential from frame 0: the reference its replayed page is checked
/// against when the run is joined.
pub(super) fn boundary_frame(open: &mut Option<OpenPage>, f: u32) -> Result<crate::render::Frame> {
    let o = open.as_mut().context("E_INTERNAL: no page for the slice boundary")?;
    let fr = o.page.frame(f)?;
    o.next = f + 1;
    Ok(fr)
}

pub(super) fn merge(sh: &Shared, local: &Profile) {
    let mut t = sh.times.lock_or_recover();
    t.browser_launch_ms += local.browser_launch_ms;
    t.stages.add(&local.stages);
    t.transition_blend_ms += local.transition_blend_ms;
    t.hash_ms += local.hash_ms;
    t.encode_write_ms += local.encode_write_ms;
    t.encode_finish_ms += local.encode_finish_ms;
    t.cache_store_ms += local.cache_store_ms;
    t.canary_ms += local.canary_ms;
    t.slice_join_ms += local.slice_join_ms;
    t.retries += local.retries;
}

/// A browser for a scene worker: borrowed from the process's pool when there is one (the render daemon keeps them
/// warm between renders), else launched for this render.
fn worker_browser(sh: &Shared) -> Result<Browser> {
    match crate::browser_pool::current() {
        Some(pool) => pool.take(&sh.env.chrome, &sh.browser_flags(), sh.job.clone()),
        None => Browser::launch_with(&sh.env.chrome, &sh.browser_flags(), sh.job.clone()),
    }
}

pub(super) fn scene_worker(sh: &Shared, wid: usize) {
    let t = Instant::now();
    let mut browser = match worker_browser(sh) {
        Ok(b) => b,
        Err(e) => return sh.fail(e),
    };
    let mut local = Profile { browser_launch_ms: t.elapsed().as_secs_f64() * 1000.0, ..Default::default() };
    let mut retried: Option<(usize, usize)> = None;
    // the slice this worker claimed to continue on its page
    let mut next: Option<(usize, usize)> = None;
    'browser: loop {
        let mut open: Option<OpenPage> = None;
        let crashed = loop {
            if sh.abort.load(Ordering::SeqCst) {
                break None;
            }
            // a transition whose two runs are done goes first: it spreads over the render instead of queueing behind the last run
            if next.is_none()
                && let Some((t, runs)) = take_ready_transition(sh)
            {
                if !run_transition(sh, wid, t, &runs, &mut local) {
                    break None;
                }
                continue;
            }
            let Some((i, k)) = next.take().or_else(|| sh.sched.lock_or_recover().pick()) else { break None };
            let id = &sh.plan.segments[i].id;
            let ts = sh.t0.elapsed().as_micros() as u64;
            if k == 0 {
                sh.emit(json!({ "event": "segment", "state": "start", "segment": id, "worker": wid }));
            }
            let slices = sh.sched.lock_or_recover().runs[&i].slices.clone();
            let r = if sh.halo.contains(&i) {
                // a halo renders only edge frames, on a page of its own
                if let Some(o) = open.take() {
                    local.stages.add(&o.page.times);
                    o.page.close();
                }
                render_edge_run(sh, i, &browser, &mut local).map(Some)
            } else {
                render_slice(sh, i, k, slices[k], &browser, &mut open, &mut local).and_then(|mut out| {
                    // continue on this page with the next slice, or leave the reference frame for the page that took it
                    let mut cont = false;
                    if k + 1 < slices.len() {
                        if sh.sched.lock_or_recover().claim(i, k + 1) {
                            next = Some((i, k + 1));
                            cont = true;
                        } else if sh.canary {
                            out.next_first = Some(boundary_frame(&mut open, slices[k + 1].0)?);
                        }
                    }
                    let all = {
                        let mut sc = sh.sched.lock_or_recover();
                        if !cont {
                            sc.leave(i);
                        }
                        sc.finish(i, k, out)
                    };
                    // the worker that completes the run joins it (a continuing worker never does: its next slice is not done)
                    all.map(|(outs, pieces)| finish_run(sh, i, outs, pieces, &browser, &mut local)).transpose()
                })
            };
            sh.span(&format!("{id}#{k}"), ts, wid);
            match r {
                Ok(done) => {
                    if let Some(e) = done {
                        sh.emit(json!({ "event": "segment", "state": "done", "segment": id, "worker": wid }));
                        sh.done.lock_or_recover().insert(i, e);
                    }
                }
                Err(e) => {
                    let code = crate::render::error_code(&e);
                    if code.as_deref() == Some("E_STATEFUL_SLICE") && !sh.job.is_cancelled() {
                        // a page that seeked straight into a stateful scene: give the slice back, render the run on one page
                        eprintln!("mosio: scene '{id}' uses clock, rAF, timers or RNG after load: rendering it on one page, in order");
                        sh.untick(tick_key(i, k));
                        if let Some(o) = open.take() {
                            local.stages.add(&o.page.times);
                            o.page.close();
                        }
                        let mut sc = sh.sched.lock_or_recover();
                        sc.serialize(i);
                        sc.untake(i, k);
                        sc.leave(i);
                        if let Some((a, b)) = next.take() {
                            sc.untake(a, b);
                        }
                        continue;
                    }
                    let crash = matches!(code.as_deref(), Some("E_BROWSER_CRASHED" | "E_RENDERER_CRASHED" | "E_TARGET_CLOSED"))
                        || browser.is_dead();
                    if crash && retried != Some((i, k)) && !sh.job.is_cancelled() {
                        // the partial slice was never committed; relaunch and retry it once
                        retried = Some((i, k));
                        local.retries += 1;
                        sh.untick(tick_key(i, k));
                        sh.emit(json!({ "event": "segment", "state": "retry", "segment": id, "worker": wid }));
                        let mut sc = sh.sched.lock_or_recover();
                        sc.untake(i, k);
                        sc.leave(i);
                        if let Some((a, b)) = next.take() {
                            sc.untake(a, b);
                        }
                        break Some(());
                    }
                    sh.fail(e);
                    break None;
                }
            }
        };
        if let Some(o) = open.take() {
            local.stages.add(&o.page.times);
            if crashed.is_none() {
                o.page.close();
            }
        }
        if crashed.is_none() {
            break 'browser;
        }
        // the crashed browser is closed and reaped before its replacement starts
        drop(browser);
        browser = match worker_browser(sh) {
            Ok(b) => b,
            Err(e) => return sh.fail(e),
        };
    }
    drain_transitions(sh, wid, &mut local);
    merge(sh, &local);
    if let Some(pool) = crate::browser_pool::current() {
        pool.put(&sh.env.chrome, &sh.browser_flags(), browser);
    }
}

/// Render transition `i` on worker `wid` (its two scene runs are in `runs`); false after a failure (reported on `sh`).
fn run_transition(sh: &Shared, wid: usize, i: usize, runs: &HashMap<usize, Entry>, local: &mut Profile) -> bool {
    let ts = sh.t0.elapsed().as_micros() as u64;
    sh.emit(json!({ "event": "segment", "state": "start", "segment": sh.plan.segments[i].id, "worker": 100 + wid }));
    match render_transition(sh, i, runs, local) {
        Ok(e) => {
            sh.emit(json!({ "event": "segment", "state": "done", "segment": sh.plan.segments[i].id, "worker": 100 + wid }));
            sh.done.lock_or_recover().insert(i, e);
            sh.span(&sh.plan.segments[i].id, ts, 100 + wid);
            true
        }
        Err(e) => {
            sh.fail(e);
            false
        }
    }
}

/// The next queued transition whose two scene runs are available, with those runs' entries. A run is available when it
/// is rendered (in `done`) or was not scheduled (a cache hit).
fn take_ready_transition(sh: &Shared) -> Option<(usize, HashMap<usize, Entry>)> {
    let mut q = sh.queue.lock_or_recover();
    if q.is_empty() {
        return None;
    }
    let done = sh.done.lock_or_recover();
    let sched = sh.sched.lock_or_recover();
    let avail = |i: usize| done.contains_key(&i) || !sched.runs.contains_key(&i);
    let pos = q.iter().position(|&i| matches!(sh.plan.segments[i].kind, SegKind::Transition { a, b, .. } if avail(sh.plan.last_body(a)) && avail(sh.plan.first_body(b))))?;
    let i = q.remove(pos)?;
    let mut runs = HashMap::new();
    if let SegKind::Transition { a, b, .. } = sh.plan.segments[i].kind {
        for k in [sh.plan.last_body(a), sh.plan.first_body(b)] {
            if let Some(e) = done.get(&k) {
                runs.insert(k, e.clone());
            }
        }
    }
    Some((i, runs))
}

/// The scene worker has no slice left: it takes the transitions still queued, waiting for the last scene runs of the
/// other workers. Returns when none is left.
fn drain_transitions(sh: &Shared, wid: usize, local: &mut Profile) {
    while !sh.abort.load(Ordering::SeqCst) {
        if sh.queue.lock_or_recover().is_empty() {
            return;
        }
        match take_ready_transition(sh) {
            Some((i, runs)) => {
                if !run_transition(sh, wid, i, &runs, local) {
                    return;
                }
            }
            None => std::thread::sleep(std::time::Duration::from_millis(5)),
        }
    }
}

pub(super) fn transition_worker(sh: &Shared, wid: usize, runs: &HashMap<usize, Entry>) {
    let mut local = Profile::default();
    while !sh.abort.load(Ordering::SeqCst) {
        let Some(i) = sh.queue.lock_or_recover().pop_front() else { break };
        if !run_transition(sh, wid, i, runs, &mut local) {
            break;
        }
    }
    merge(sh, &local);
}
