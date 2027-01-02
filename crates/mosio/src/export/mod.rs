//! Planner + export.
//! Timeline: scene bodies and transition spans are the cache units. Each unit's key is computed from
//! the resolved inputs that produce its pixels; scene-local time makes
//! later scenes independent of earlier durations. Misses are rendered by a pool of browsers, encoded
//! as closed-GOP segments, stored in the CAS, then everything is concatenated by stream copy.

use crate::cache::{Cache, Entry, KEY_SCHEMA, hash_file};
use crate::cdp::Browser;
use crate::compile::{self, SceneDeps};
use crate::encode::{self, AudioInput, OutputPreset, SegmentEncoder};
use crate::lifecycle::LockRecover;
use crate::parts::{self, PartSel};
use crate::project::Project;
use crate::render::{Env, SceneCtx, ScenePage, StageTimes};
use crate::server::AssetServer;
use anyhow::{Context, Result, anyhow, bail};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

mod audio;
mod plan;
mod range;
mod resume;
mod rss;
mod slice_enc;
mod stitch;
mod work;

pub(crate) use audio::{audio_key, mix_project_audio};
pub use plan::*;
pub(crate) use resume::cached_piece_frames;
use resume::*;
pub(crate) use rss::{available_mb, rss_tree_mb};
use slice_enc::*;
pub(crate) use stitch::blend;
use stitch::*;
use work::*;

pub const VER: &str = "mosio-1";

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SegKind {
    Body { scene: usize, start: u32, end: u32 },
    Transition { a: usize, b: usize, effect: String, frames: u32, a_start: u32 },
}

#[derive(Debug, Clone, Serialize)]
pub struct Segment {
    pub id: String,
    #[serde(flatten)]
    pub kind: SegKind,
    pub frames: u32,
    pub key: String,
    pub inputs: Value,
    pub status: String,
    pub reason: String,
}

/// Receives render progress events. Called from worker threads; must be cheap.
#[derive(Clone)]
pub struct Progress(pub Arc<dyn Fn(Value) + Send + Sync>);

impl std::fmt::Debug for Progress {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Progress")
    }
}

/// Minimum interval between two `progress` events.
const PROGRESS_EVERY: std::time::Duration = std::time::Duration::from_millis(100);

#[derive(Debug, Clone)]
pub struct Opts {
    pub preset: String,
    /// a hardware encoder picked for this local render (`--encoder`); part of the preset key
    pub hw: Option<crate::encode::HwEncoder>,
    /// `--fast`: the faster, not bit-exact conversion and encode (`OutputPreset::make_fast`); part of the preset key
    pub fast: bool,
    pub workers: Option<usize>,
    pub timeout_ms: u64,
    pub capture: String,
    /// what was asked for: `master`, `fast` (the draft), or the `--capture` value
    pub capture_requested: String,
    pub canary: bool,
    pub delays: HashMap<String, u64>,
    pub cache_dir: Option<PathBuf>,
    pub no_cache: bool,
    /// `--fresh`: no cache hits, every unit is rendered again and stored (the cache stays on)
    pub fresh: bool,
    /// render-artifact quality used by scenes that show external renders (final for export, proxy for drafts)
    pub render_quality: crate::blender::Quality,
    pub progress: Option<Progress>,
    /// cancels this export only (a child of the service/session token, or `lifecycle::global()` in the CLI)
    pub cancel: crate::lifecycle::CancelToken,
    /// project-relative file holding the last render's unit inputs (per video: see `videos::Sel::state_path`)
    pub last_render: String,
    /// an audio-only timeline (`hybrid::audio_only`) rendered by the scene pipeline: the audio is the timeline's mix
    /// (`hybrid::timeline_audio`), not the legacy `audio` entries
    pub timeline_audio: bool,
    /// single frames (`stills`, `preview`, `frames`, `media frame`) seek straight to the frame instead of replaying
    /// from frame 0 (`--direct`, or a scene's `"seek": "direct"`); renders never read it
    pub direct_seek: bool,
    /// `render --start/--end`: only timeline frames `[a, b)`, the output starting at 0 with the audio of that range
    /// (`range.rs`)
    pub range: Option<(u32, u32)>,
    /// what a renderer other than Chromium adds to the key of each scene, by its id (`cli/engine_cache.rs`)
    pub scene_keys: BTreeMap<String, Value>,
}

/// The only colour pipeline this engine renders (output.color defaults: BT.709 primaries and transfer, limited range,
/// 8 bit); part of every scene key so a future pipeline never shares cache entries.
pub const COLOR_PIPELINE: &str = "bt709-tv-8";

// ---------------------------------------------------------------- execution

#[derive(Debug, Default, Serialize)]
pub struct Profile {
    pub wall_ms: f64,
    pub plan_ms: f64,
    pub browser_launch_ms: f64,
    pub stages: StageTimes,
    pub transition_blend_ms: f64,
    pub hash_ms: f64,
    pub encode_write_ms: f64,
    pub encode_finish_ms: f64,
    pub cache_store_ms: f64,
    pub canary_ms: f64,
    /// joining the slices of sliced scene runs (stream copy)
    pub slice_join_ms: f64,
    pub audio_mix_ms: f64,
    pub concat_mux_ms: f64,
    pub peak_rss_mb: f64,
    /// scene runs retried after a browser/renderer crash
    pub retries: u32,
}

#[derive(Debug, Serialize)]
pub struct Report {
    pub ok: bool,
    pub output: PathBuf,
    pub frames_manifest: PathBuf,
    pub total_frames: u64,
    pub segments_total: usize,
    pub segments_reused: usize,
    pub segments_rendered: usize,
    pub frames_rendered: u64,
    pub frames_reused: u64,
    /// frames of scene runs that an interrupted render had stored as pieces and this one took from the cache (part of
    /// `frames_reused`; their runs count as rendered)
    pub frames_resumed: u64,
    pub audio_pcm: Option<String>,
    /// EBU R128 loudness of the mix (output.<preset>.audio.loudness), null without audio
    pub loudness: Value,
    /// a timeline's audio report (sources, preflight) when its audio is the timeline mix (`Opts::timeline_audio`)
    #[serde(skip_serializing_if = "Value::is_null")]
    pub audio: Value,
    pub workers: usize,
    pub execution: Value,
    pub profile: Profile,
    pub segments: Vec<Segment>,
    pub cache_bytes: u64,
    /// `render --start/--end`: the range rendered (`start_frame`, `end_frame`, seconds), null for a whole render
    #[serde(skip_serializing_if = "Value::is_null")]
    pub range: Value,
}

const WORKER_MB: u64 = 1200;

/// Memory kept free for Mosio itself, FFmpeg's mux and the rest of the machine.
const RESERVE_MB: u64 = 1024;
/// A browser with its renderer, GPU and network processes and one page, apart from the frame-sized buffers.
const BROWSER_MB: u64 = 600;
/// Most scene workers (browsers) of one render.
const MAX_SCENE_WORKERS: usize = 8;

/// What one scene worker holds at `width` x `height`: the browser, plus the encoder (x264 look-ahead and reference frames),
/// the frames in flight to it and the pipes, the part `hybrid::window_worker_bytes` measured for a window worker. About
/// 1.2 GB at 1080x1920, the peak RSS per worker of a whole render (1.6 / 2.7 / 3.7 / 5.0 / 7.3 GB at 1 / 2 / 3 / 4 / 6 workers).
pub(crate) fn scene_worker_mb(width: u32, height: u32) -> u64 {
    BROWSER_MB + (crate::hybrid::window_worker_bytes(width, height, &[]) >> 20)
}

/// Scene workers for a master render: one fewer than the CPUs (the host's encode pipes and FFmpeg need one), at least
/// one and at most [`MAX_SCENE_WORKERS`], and as many as fit in the memory that is free after a reserve. With JPEG
/// screenshots a page no longer keeps three CPUs busy (6 vCPU, 1155 frames: 2 workers 60 s, 6 workers 49 s), and a long
/// scene is cut over the pages (`SliceSeek`), so the workers have something to do. Never more than `units`. An explicit
/// request wins. Pure, so it is testable without /proc.
pub(crate) fn scene_workers(
    requested: Option<usize>,
    units: usize,
    cpus: usize,
    avail_mb: Option<u64>,
    per_worker_mb: u64,
) -> (usize, String) {
    let by_cpu = cpus.saturating_sub(1).clamp(1, MAX_SCENE_WORKERS);
    let by_mem = avail_mb.map(|a| (a.saturating_sub(RESERVE_MB) / per_worker_mb.max(1)).max(1) as usize);
    let auto = by_mem.map_or(by_cpu, |m| by_cpu.min(m));
    let n = requested.unwrap_or(auto).max(1).min(units.max(1));
    let why = format!(
        "cpus={cpus} by_cpu={by_cpu} mem_available_mb={} per_worker_mb={per_worker_mb} by_mem={} requested={requested:?} units={units} -> {n}",
        avail_mb.map_or("?".into(), |a| a.to_string()),
        by_mem.map_or("?".into(), |m| m.to_string())
    );
    (n, why)
}

/// The most workers mnext may start when nobody says how many: one per CPU, at most [`MAX_SCENE_WORKERS`], and as many as
/// fit in the memory that is free after a reserve. An mnext is no browser: the workers of a 1920x1080 page with WebGL add
/// 740 MB each where every one opens the page, and 270 MB where they are copies of one process (peak of a whole render with
/// 1 / 4 / 8 workers: 1.0 / 3.3 / 6.2 GB and 1.0 / 1.9 / 2.9 GB). mnext starts fewer where more would not help. Never more
/// than `units`. Pure, like `scene_workers`.
pub(crate) fn mnext_workers(units: usize, cpus: usize, avail_mb: Option<u64>, (width, height): (u32, u32)) -> usize {
    let per_worker_mb = 500 + u64::from(width) * u64::from(height) * 150 / 1_000_000;
    let by_mem = avail_mb.map_or(usize::MAX, |a| (a.saturating_sub(RESERVE_MB) / per_worker_mb) as usize);
    cpus.min(MAX_SCENE_WORKERS).min(by_mem).min(units).max(1)
}

/// Workers of a render: [`scene_workers`] for every scene plan (one scene or many), so there is one rule: one page per
/// CPU but one, capped by free memory. Measured on 6 vCPU, 11 scenes with captions and crossfades (1665 frames):
/// 2 workers 208-259 s, 5 workers 162 s.
pub(crate) fn choose_scene_workers(requested: Option<usize>, units: usize, size: (u32, u32)) -> (usize, String) {
    let cpus = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2);
    let avail = available_mb().map(|m| m as u64);
    scene_workers(requested, units, cpus, avail, scene_worker_mb(size.0, size.1))
}

/// `units`: the pieces of work there are (scene-run slices, or scenes): never more workers than that.
pub fn choose_workers(requested: Option<usize>, units: usize) -> (usize, String) {
    let cpus = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2);
    let avail_mb = available_mb().map_or(4096, |m| m as u64);
    // One worker per three CPUs, rounded (1 at 2, 2 at 4-6, 3 at 7-9, 4 from 10): a worker is a browser (renderer
    // and software GPU threads) plus a two-thread x264, and the render stops scaling well before one worker per CPU.
    // Measured on 6 cores (p1 300 frames, p2 900, png): 2 workers 21.4 / 39.8 s, 3 23.2 / 41.1 s, 4 24.3 / 41.3 s;
    // on 4 cores: 1 worker 25.8 s, 2 20.8 s, 3 20.7 s; on 2 cores 1-3 workers are equal (32 s), 1 holds the least memory.
    let by_cpu = cpus.div_ceil(3).max(1);
    // ~ one browser + its pages + the encoders: a worker adds about 1.1 GiB of resident memory (peak RSS of the whole render
    // at 1 / 2 / 3 / 4 / 6 workers: 1.6 / 2.7 / 3.7 / 5.0 / 7.3 GB, 1080x1920 over a photo)
    let by_mem = (avail_mb / WORKER_MB).max(1) as usize;
    let auto = by_cpu.min(by_mem).min(4);
    let n = requested.unwrap_or(auto).max(1).min(units.max(1));
    (
        n,
        format!(
            "cpus={cpus} mem_available_mb={avail_mb} by_cpu={by_cpu} by_mem({WORKER_MB}MB/worker)={by_mem} cap=4 requested={requested:?} units={units} -> {n}"
        ),
    )
}

/// Sets the flag on drop: stops the RSS sampler on every exit path.
struct StopOnDrop(Arc<AtomicBool>);

impl Drop for StopOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// Render and publish `out`. `opts.cancel` is checked at every frame, encoder write and finalization step, and by
/// every wait inside; cancelling it stops this export only. Cache entries committed before a cancel stay valid. The
/// frame manifest, trace and video are staged next to their destinations under unique names and renamed into place
/// only after everything succeeded, the video last (it is the commit marker), so a failed or cancelled export never
/// leaves a new partial output and an older output stays untouched. A cancel always reports `E_CANCELLED`, even when
/// a child died of the same signal first.
pub fn export(p: &Project, dir: &Path, env: &Env, out: &Path, opts: &Opts) -> Result<Report> {
    export_scoped(p, dir, env, out, opts, None)
}

/// `export`, or with `part` only that part of a split plan (video only, no audio; see `parts.rs`).
pub fn export_scoped(p: &Project, dir: &Path, env: &Env, out: &Path, opts: &Opts, part: Option<&PartSel>) -> Result<Report> {
    let r = export_inner(p, dir, env, out, opts, part);
    match r {
        Err(e) if opts.cancel.is_cancelled() && crate::render::error_code(&e).as_deref() != Some("E_CANCELLED") => {
            Err(anyhow!("E_CANCELLED: export cancelled (a worker had failed first with: {e:#})"))
        }
        r => r,
    }
}

fn export_inner(p: &Project, dir: &Path, env: &Env, out: &Path, opts: &Opts, part: Option<&PartSel>) -> Result<Report> {
    let t0 = Instant::now();
    let cancel = &opts.cancel;
    crate::lifecycle::sweep_stale_temp(&std::env::temp_dir());
    if let Some(parent) = out.parent().filter(|p| !p.as_os_str().is_empty()) {
        crate::lifecycle::sweep_stale_staged(parent);
    }
    let mut tmp_cache = None;
    let cache = if opts.no_cache {
        let t = crate::lifecycle::TempDir::new("mosio-clean-")?;
        let c = Cache::open(t.path())?;
        tmp_cache = Some(t);
        c
    } else {
        Cache::open_for(dir, opts.cache_dir.as_deref())?
    };
    crate::lifecycle::checkpoint(cancel, "prepare")?;
    let plan = plan(p, dir, env, Some(&cache), opts)?;
    let plan_ms = t0.elapsed().as_secs_f64() * 1000.0;
    // a split render owns only some units; its transitions may need the edge frames of a scene it does not own. A time
    // range renders the units that overlap it, covering timeline frames `span`
    let mut span = (0, plan.total_frames as u32);
    let range = match (part, opts.range) {
        (Some(ps), _) => {
            parts::verify(&ps.file, &plan, p, dir)?;
            ps.range()
        }
        (None, Some(fr)) => {
            let (r, first, end) = range::range_units(&plan, fr)?;
            span = (first, end);
            r
        }
        (None, None) => 0..plan.segments.len(),
    };
    let misses: Vec<usize> =
        plan.segments.iter().enumerate().filter(|(i, s)| range.contains(i) && s.status == "miss").map(|(i, _)| i).collect();
    let mut run_misses: Vec<usize> = misses.iter().copied().filter(|&i| matches!(plan.segments[i].kind, SegKind::Body { .. })).collect();
    let trans_misses: Vec<usize> =
        misses.iter().copied().filter(|&i| matches!(plan.segments[i].kind, SegKind::Transition { .. })).collect();
    let mut halo = std::collections::HashSet::new();
    for &t in &trans_misses {
        if let SegKind::Transition { a, b, .. } = &plan.segments[t].kind {
            // a transition blends the tail of scene a (its last chunk) with the head of scene b (its first)
            for bi in [plan.last_body(*a), plan.first_body(*b)] {
                if !range.contains(&bi) && plan.segments[bi].status == "miss" && halo.insert(bi) {
                    run_misses.push(bi);
                }
            }
        }
    }
    let work_dir = crate::lifecycle::TempDir::new("mosio-work-")?;
    let work = work_dir.path().to_path_buf();
    // every scene run is split into its slices, captured on separate pages, and its pieces, encoded separately (a halo
    // is one slice without pieces: it renders only edge frames). Pieces an interrupted render stored are taken from the
    // cache, and the slices that hold only their frames are not captured again (`resume`)
    let mut sched = Sched::default();
    let mut resumed: HashMap<usize, u32> = HashMap::new();
    for &i in &run_misses {
        let slices = match plan.segments[i].kind {
            SegKind::Body { scene, start, end } if !halo.contains(&i) => {
                let (first, last) = plan.roles(i);
                run_slices_in(start, end, plan.scene_frames[scene], plan.capture_frames, first, last)
            }
            _ => vec![(0, 0)],
        };
        let n = slices.len();
        let (pieces, taken, outs) = if halo.contains(&i) {
            (Vec::new(), vec![false; n], (0..n).map(|_| None).collect())
        } else {
            let (pieces, taken, outs, frames) = resume_run(&plan, &cache, i, &slices, &work, opts.fresh);
            if frames > 0 {
                resumed.insert(i, frames);
            }
            (pieces, taken, outs)
        };
        sched.runs.insert(i, RunWork { slices, pieces, taken, outs, pages: 0, serial: false });
    }
    let frames_resumed: u64 = resumed.values().map(|&f| f as u64).sum();
    // direct seeks cost no replay, so a run can take as many pages as there are workers; replaying pages stop paying off
    // at about two CPUs each (`pages_per_run`)
    let direct = plan.slice_seek == SliceSeek::Direct;
    sched.max_pages = match plan.slice_seek {
        SliceSeek::Off => 1,
        SliceSeek::Direct => usize::MAX,
        SliceSeek::Replay => pages_per_run(),
    };
    sched.direct = direct;
    let pieces: usize = sched.runs.values().map(|r| r.slices.len().min(sched.max_pages)).sum();
    let (workers, decision) = choose_scene_workers(opts.workers, pieces, plan.ctxs.first().map_or((p.width, p.height), SceneCtx::out_size));
    if direct {
        sched.max_pages = workers;
    }
    let server = AssetServer::start(dir, &env.lib_dir, opts.delays.clone(), &env.renders)?;
    crate::tmpspace::ensure(p)?;
    crate::lifecycle::checkpoint(cancel, "prepare")?;
    let sh = Shared {
        plan: &plan,
        env,
        origin: server.origin.clone(),
        cache: &cache,
        work: work.clone(),
        queue: Mutex::new(VecDeque::new()),
        abort: AtomicBool::new(false),
        job: cancel.child(),
        error: Mutex::new(None),
        done: Mutex::new(HashMap::new()),
        times: Mutex::new(Profile::default()),
        canary: opts.canary && !opts.capture.starts_with("jpeg:"),
        policy: crate::canary::Policy::for_project(p, env),
        canary_log: Mutex::new(Vec::new()),
        diag_dir: crate::canary::diag_dir(out),
        width: p.width,
        height: p.height,
        fps: p.fps_int(),
        trace: Mutex::new(Vec::new()),
        t0,
        progress: opts.progress.clone(),
        ticks: Mutex::new(HashMap::new()),
        frames_to_render: misses.iter().map(|&i| plan.segments[i].frames as u64).sum::<u64>() - frames_resumed,
        last_progress: Mutex::new((Instant::now(), 0)),
        halo,
        sched: Mutex::new(sched),
    };
    sh.emit(json!({
        "event": "plan", "frames_total": plan.total_frames, "frames_to_render": sh.frames_to_render, "frames_resumed": frames_resumed,
        "segments_total": plan.segments.len(), "segments_to_render": misses.len(), "workers": workers,
    }));
    let peak = Arc::new(Mutex::new(0f64));
    let stop = Arc::new(AtomicBool::new(false));
    let me = std::process::id();
    let (pk, st) = (peak.clone(), stop.clone());
    let _stop_sampler = StopOnDrop(stop.clone());
    let sampler = std::thread::spawn(move || {
        while !st.load(Ordering::Relaxed) {
            let r = rss_tree_mb(me);
            let mut g = pk.lock_or_recover();
            if r > *g {
                *g = r;
            }
            drop(g);
            std::thread::sleep(std::time::Duration::from_millis(250));
        }
    });
    // transitions are taken by the scene workers as soon as their two runs are done; what is left runs after them
    *sh.queue.lock_or_recover() = trans_misses.iter().copied().collect();
    if !run_misses.is_empty() {
        std::thread::scope(|s| {
            for wid in 0..workers {
                let sh = &sh;
                s.spawn(move || scene_worker(sh, wid));
            }
        });
    }
    if sh.error.lock_or_recover().is_none() && !sh.queue.lock_or_recover().is_empty() {
        let runs = sh.done.lock_or_recover().clone();
        let tw = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2).clamp(1, 4).min(trans_misses.len());
        std::thread::scope(|s| {
            for wid in 0..tw {
                let (sh, runs) = (&sh, &runs);
                s.spawn(move || transition_worker(sh, wid, runs));
            }
        });
    }
    stop.store(true, Ordering::Relaxed);
    let _ = sampler.join();
    if let Some(e) = sh.error.lock_or_recover().take() {
        return Err(e);
    }
    // assemble in timeline order
    let mut done = std::mem::take(&mut *sh.done.lock_or_recover());
    let mut seg_files = Vec::new();
    let mut frames = Vec::new();
    let mut frames_rendered = 0u64;
    for (i, s) in plan.segments.iter().enumerate().filter(|(i, _)| range.contains(i)) {
        let (e, path) = match done.remove(&i) {
            Some(e) => {
                frames_rendered += (s.frames - resumed.get(&i).copied().unwrap_or(0)) as u64;
                let pth = cache.verified_blob(&e.blob).ok_or_else(|| anyhow!("E_CACHE: blob for {} vanished", s.id))?;
                (e, pth)
            }
            None => cache.get(&s.key).ok_or_else(|| anyhow!("E_CACHE: planned hit for {} is no longer valid", s.id))?,
        };
        if e.frames.len() as u32 != s.frames {
            bail!("E_CACHE: {} holds {} frames, expected {}", s.id, e.frames.len(), s.frames);
        }
        frames.extend(e.frames);
        seg_files.push(path);
    }
    sh.tick(usize::MAX, 0, true);
    crate::lifecycle::checkpoint(cancel, "finalize")?;
    sh.emit(json!({ "event": "finalize", "stage": "audio" }));
    let t = Instant::now();
    // a part carries video only: the assembler mixes the audio once over the whole timeline
    let (audio, loudness, audio_report) = if part.is_some() {
        (None, Value::Null, Value::Null)
    } else if let Some(fr) = opts.range {
        range::range_audio(p, dir, &plan, opts, &work, fr)?
    } else if opts.timeline_audio {
        crate::hybrid::timeline_audio(p, dir, &plan.preset, &work, cancel)?
    } else {
        let (a, l) = audio::audio_track(p, dir, env, &plan, Some(&cache), opts.fresh, &work, cancel)?;
        (a, l, Value::Null)
    };
    let audio_mix_ms = t.elapsed().as_secs_f64() * 1000.0;
    crate::lifecycle::checkpoint(cancel, "finalize")?;
    sh.emit(json!({ "event": "finalize", "stage": "mux" }));
    let t = Instant::now();
    // a time range: the units cut to its exact frames
    let out_frames = match opts.range {
        Some((a, b)) => {
            seg_files = range::cut_video(seg_files, &plan.preset, p.fps_int(), span, (a, b), &work, cancel)?;
            frames = frames.drain((a - span.0) as usize..(b - span.0) as usize).collect();
            (b - a) as u64
        }
        None => plan.total_frames,
    };
    if let Some(parent) = out.parent() {
        std::fs::create_dir_all(parent).with_context(|| format!("E_OUTPUT: cannot create the output directory {}", parent.display()))?;
    }
    let manifest_path = out.with_extension("frames.json");
    let trace_path = out.with_extension("trace.json");
    // dropped unpublished on any error or cancel: the staged files are removed
    let (video_st, manifest_st, trace_st) = (
        crate::lifecycle::Staged::next_to(out)?,
        crate::lifecycle::Staged::next_to(&manifest_path)?,
        crate::lifecycle::Staged::next_to(&trace_path)?,
    );
    // an audio + captions timeline rendered by screenshots: the joined render goes through libass once (captions over
    // the finished frames, transitions included)
    // the built-in draft keeps the captions of the full size (line breaks, sizes), drawn on its smaller frames
    let raster = sh.out_size();
    let layout = if plan.preset.builtin_draft { (p.width, p.height) } else { raster };
    match opts
        .timeline_audio
        .then(|| crate::captions::burn_filter(dir, &p.captions, layout, raster, p.fps_int(), &work))
        .transpose()?
        .flatten()
    {
        Some((vf, conf)) => {
            let joined = work.join(format!("joined.{}", plan.preset.container()));
            encode::concat_mux(&seg_files, audio.as_ref().map(|a| a.0.as_path()), &plan.preset, &joined, &work, cancel)?;
            let mut cmd = plan.preset.burn_cmd(&joined, &vf, video_st.path());
            cmd.env("FONTCONFIG_FILE", &conf).current_dir(&work);
            let o = crate::lifecycle::output(&mut cmd, "ffmpeg captions", cancel)?;
            if !o.status.success() {
                bail!("E_CAPTION_RENDER: {}", String::from_utf8_lossy(&o.stderr).trim());
            }
        }
        None => encode::concat_mux(&seg_files, audio.as_ref().map(|a| a.0.as_path()), &plan.preset, video_st.path(), &work, cancel)?,
    }
    let concat_mux_ms = t.elapsed().as_secs_f64() * 1000.0;
    let (w, hh) = sh.out_size();
    let manifest = crate::oracle::HashManifest {
        schema: 1,
        kind: "raw-rgba".into(),
        source: out.display().to_string(),
        width: w,
        height: hh,
        frames,
        audio_pcm: audio.as_ref().map(|a| a.1.clone()),
        audio_samples: audio.as_ref().map(|_| out_frames * 48000 / p.fps_int() as u64),
    };
    std::fs::write(manifest_st.path(), serde_json::to_vec(&manifest)?)?;
    std::fs::write(trace_st.path(), serde_json::to_vec(&json!({ "traceEvents": *sh.trace.lock_or_recover() }))?)?;
    // last cancellation point: after it, the three renames below publish a complete result
    crate::lifecycle::checkpoint(cancel, "finalize")?;
    sh.emit(json!({ "event": "finalize", "stage": "publish" }));
    // the video first (a failed sidecar never costs the render), stale sidecars removed before it lands
    crate::lifecycle::publish_video_and_sidecars(video_st, out, vec![(manifest_st, &manifest_path), (trace_st, &trace_path)])?;
    let mut prof = std::mem::take(&mut *sh.times.lock_or_recover());
    prof.plan_ms = plan_ms;
    prof.audio_mix_ms = audio_mix_ms;
    prof.concat_mux_ms = concat_mux_ms;
    prof.peak_rss_mb = *peak.lock_or_recover();
    prof.wall_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let reused = plan.segments[range.clone()].iter().filter(|s| s.status == "hit").count();
    let scope_frames: u64 = plan.segments[range.clone()].iter().map(|s| s.frames as u64).sum();
    let range_report = match opts.range {
        Some((a, b)) => {
            let fps = p.fps.as_f64().max(1.0);
            json!({ "start_frame": a, "end_frame": b, "frames": b - a, "start_s": a as f64 / fps, "end_s": b as f64 / fps,
                "units_frames": [span.0, span.1], "cut": a != span.0 || b != span.1 })
        }
        None => Value::Null,
    };
    let report = Report {
        ok: true,
        output: out.to_path_buf(),
        frames_manifest: manifest_path,
        total_frames: if opts.range.is_some() { out_frames } else { scope_frames },
        segments_total: range.len(),
        segments_reused: reused,
        segments_rendered: range.len() - reused,
        frames_rendered,
        frames_reused: scope_frames - frames_rendered,
        frames_resumed,
        audio_pcm: audio.map(|a| a.1),
        loudness,
        audio: audio_report,
        workers,
        execution: json!({
            "renderer": { "engine": "chrome-headless-shell", "version": env.chrome_version, "fingerprint": env.fingerprint, "gpu_adapter": env.gpu_pick.as_ref().map(|s| s.json()), },
            "browser": env.browser_report(),
            "capture": { "mode": opts.capture, "requested": opts.capture_requested, "scenes": plan.ctxs.iter().zip(&plan.capture_why).map(|(c, why)| json!({ "scene": c.id, "capture": c.capture, "why": why })).collect::<Vec<_>>(), "slice_seek": format!("{:?}", plan.slice_seek).to_lowercase(), "lossy": opts.capture != "png", "note": if opts.capture == "png" { "lossless reference" } else { "JPEG screenshots (--quality high); --capture png is the lossless reference" } },
            "capabilities": {
                "raster": { "selected": "SwiftShader (CPU) via --use-angle=swiftshader", "reason": "default: deterministic, portable; GPU raster only when measured to help" },
                "decode": { "selected": "Chromium <video> software decode, frame-exact seek", "reason": "default" },
                "compute": { "selected": "in-page as authored (Canvas2D/WebGL on SwiftShader; WebGPU only if an adapter exists)", "reason": "default" },
                "composite": { "selected": "Chromium compositor in-page; Mosio integer blend for transitions", "reason": "deterministic, cacheable spans" },
                "encode": { "selected": plan.preset.codec, "preset": plan.preset.key(), "reason": "portable, shareable via cache; hardware encode only after a successful trial open" },
            },
            "concurrency": { "workers": workers, "decision": decision, "pipe_backpressure": "capture blocks on a full encoder pipe (64 KiB kernel buffer + 1 frame)" },
            "determinism": sh.policy.describe(std::mem::take(&mut *sh.canary_log.lock_or_recover())),
            "trace": trace_path,
        }),
        profile: prof,
        segments: plan.segments.clone(),
        cache_bytes: if opts.no_cache { 0 } else { cache.size_bytes() },
        range: range_report,
    };
    drop(server);
    drop(work_dir);
    if opts.no_cache {
        drop(tmp_cache);
    } else if part.is_none() && opts.range.is_none() {
        crate::safefs::Root::open(dir)?
            .write_atomic(Path::new(&opts.last_render), &serde_json::to_vec_pretty(&json!({ "segments": plan.segments }))?, false)
            .with_context(|| format!("writing {}", opts.last_render))?;
    }
    Ok(report)
}

#[cfg(test)]
mod tests;
