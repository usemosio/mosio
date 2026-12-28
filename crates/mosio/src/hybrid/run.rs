//! The entry points: export, compose one frame, and the plan as JSON.

use super::*;

/// The mixed audio: (WAV, PCM hash, mix info, loudness report, milliseconds).
type Mixed = (Option<PathBuf>, Option<String>, Value, Value, f64);

/// A window whose encoder is finishing on its own thread: (window index, finisher).
type Tail<'s> = Option<(usize, std::thread::ScopedJoinHandle<'s, Result<(Entry, f64)>>)>;

#[derive(Debug, Serialize)]
pub struct HReport {
    pub ok: bool,
    pub mode: &'static str,
    pub output: PathBuf,
    pub frames_manifest: PathBuf,
    pub total_frames: u64,
    pub windows_total: usize,
    pub windows_reused: usize,
    pub windows_composited: usize,
    pub windows_stream_copied: usize,
    pub frames_composited: u64,
    pub frames_stream_copied: u64,
    pub frames_reused: u64,
    pub scene_runs_rendered: Vec<String>,
    pub audio_pcm: Option<String>,
    pub audio: Value,
    /// EBU R128 loudness of the mix (output.<preset>.audio.loudness), null without audio
    pub loudness: Value,
    pub workers: usize,
    pub execution: Value,
    pub profile: HProfile,
    pub windows: Vec<Window>,
    pub cache_bytes: u64,
    /// scene runs dropped after the render to stay in the frame budget; null when nothing was checked
    pub frames_trimmed: Option<crate::fsck::Trimmed>,
}

pub fn export(p: &Project, dir: &Path, env: &Env, out: &Path, opts: &Opts, progress_jsonl: bool) -> Result<HReport> {
    let t0 = Instant::now();
    crate::lifecycle::checkpoint(&opts.cancel, "prepare")?;
    // temp dirs use the Core's sweepable prefixes and are removed on every exit path
    let tmp_cache = crate::lifecycle::TempDir::new("mosio-clean-")?;
    let cache = if opts.no_cache { Cache::open(tmp_cache.path())? } else { Cache::open_for(dir, opts.cache_dir.as_deref())? };
    let frames_held = cache.hold_frames();
    let mut plan = plan(p, dir, env, &cache, opts)?;
    // the built-in draft composites a halved project; the scenes keep their own layout (`plan.ctxs`)
    let media = plan.media.clone();
    let p = media.as_ref().unwrap_or(p);
    if opts.fresh {
        // --fresh: the scene runs are rendered again too (the steps below render a scene run only when it is missing)
        for k in &plan.scene_keys {
            cache.remove_entry(k)?;
        }
    }
    // fail before any frame is rendered if the audio mix cannot fit
    let audio_preflight = audio_preflight(p, &plan.tl)?;
    let plan_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let misses: Vec<usize> = plan.windows.iter().enumerate().filter(|(_, w)| w.status == "miss").map(|(i, _)| i).collect();
    // the fast talking-head path (`MOSIO_HYBRID_FAST=1`): which missed windows it takes
    let fast_on = fast::enabled() && plan.preset.splits() && plan.preset.codec == "h264";
    if fast::enabled() && !fast_on {
        eprintln!("mosio: W_FAST_UNAVAILABLE: MOSIO_HYBRID_FAST needs h264 on yuv420p; rendering with the hybrid path");
    }
    let prep = fast_on.then(|| fast::prepare(p, &plan, &misses));
    if let Some(pr) = &prep {
        for &wi in &misses {
            if matches!(pr.kinds[wi], Some(fast::Kind::Fast(_))) {
                plan.windows[wi].path = "fast".into();
            }
        }
    }
    let plan = plan;
    // scenes needed by any missed window whose frames are not cached
    let mut need_scenes = BTreeSet::new();
    // the first missed window (as a position in `misses`) that shows each scene: the order scenes are rendered in
    let mut first_use: HashMap<usize, usize> = HashMap::new();
    for (mi, &wi) in misses.iter().enumerate() {
        if let Some(pr) = &prep {
            // fast mode: only what the hybrid windows need (the sticker runs are counted below)
            if pr.kinds[wi].as_ref().is_some_and(|k| matches!(k, fast::Kind::Fast(_))) {
                continue;
            }
        }
        let w = &plan.windows[wi];
        if w.path == "stream_copy" {
            continue;
        }
        for f in w.start..w.end {
            for (.., l) in plan.tl.layers_at(p, f) {
                match l {
                    LayerRef::Html { scene, .. } => {
                        need_scenes.insert(scene);
                        first_use.entry(scene).or_insert(mi);
                    }
                    LayerRef::HtmlBlend { a, b, .. } => {
                        need_scenes.insert(a);
                        need_scenes.insert(b);
                        first_use.entry(a).or_insert(mi);
                        first_use.entry(b).or_insert(mi);
                    }
                    _ => {}
                }
            }
        }
    }
    let need_scenes: Vec<usize> =
        need_scenes.into_iter().filter(|&i| opts.no_cache || opts.fresh || cache.get(&plan.scene_keys[i]).is_none()).collect();
    // fast mode: sticker slices and full-frame runs; hybrid mode: one full-frame run per scene
    let fast_jobs: Vec<fast::Job> =
        prep.as_ref().map_or_else(Vec::new, |pr| fast::jobs(&pr.sticker_scenes, &need_scenes.iter().copied().collect()));
    let scene_jobs: BTreeMap<usize, (Option<u32>, bool)> = need_scenes.iter().map(|&i| (i, (None, true))).collect();
    let use_fast = prep.is_some();
    let scene_jobs = if use_fast { BTreeMap::new() } else { scene_jobs };
    let unit_count = if use_fast { fast_jobs.len() } else { scene_jobs.len() };
    let prep_scenes: Vec<usize> = prep.as_ref().map_or_else(Vec::new, |pr| pr.sticker_scenes.keys().copied().collect());
    // frames of work, not of video: composited window frames plus HTML scene-run frames (a cold render of a timeline
    // made of HTML scenes counts each frame twice)
    let composite_frames = plan.windows.iter().filter(|w| w.status == "miss").map(|w| w.end - w.start).sum::<u64>();
    let scene_run_frames = if let Some(pr) = &prep {
        pr.sticker_scenes.values().map(|&n| n as u64).sum::<u64>() + need_scenes.iter().map(|&i| p.scenes[i].frames as u64).sum::<u64>()
    } else {
        need_scenes.iter().map(|&i| p.scenes[i].frames as u64).sum::<u64>()
    };
    let frames_total = composite_frames + scene_run_frames;
    let progress = ProgressSink { enabled: progress_jsonl, frames_total, frames_done: AtomicU64::new(0), t0 };
    progress.emit(
        "plan",
        "",
        json!({ "windows": plan.windows.len(), "misses": misses.len(), "scene_runs": need_scenes.len(),
            "composite_frames": composite_frames, "scene_run_frames": scene_run_frames }),
    );
    let kinds = prep.map(|pr| pr.kinds);
    let work_dir = crate::lifecycle::TempDir::new("mosio-work-")?;
    crate::tmpspace::ensure(p)?;
    let work = work_dir.path().to_path_buf();
    let sh = Shared {
        p,
        dir,
        plan: &plan,
        cache: &cache,
        work: work.clone(),
        queue: Mutex::new(misses.iter().copied().collect()),
        error: Mutex::new(None),
        abort: AtomicBool::new(false),
        done: Mutex::new(HashMap::new()),
        prof: Mutex::new(HProfile::default()),
        frames: Arc::new(Mutex::new(FrameCache::new(256 << 20))),
        scene_frames: Mutex::new(HashMap::new()),
        live: Mutex::new(need_scenes.iter().map(|&i| (i, Vec::new())).collect()),
        live_cv: Condvar::new(),
        progress: &progress,
        canary: opts.canary,
        policy: crate::canary::Policy::for_project(p, env),
        canary_log: Mutex::new(Vec::new()),
        diag_dir: crate::canary::diag_dir(out),
        cancel: opts.cancel.child(),
        job: opts.cancel.clone(),
        fast: kinds.map(|k| fast::FastShared::new(k, &fast_jobs, need_scenes.iter().copied().collect())),
    };
    let sampler = RssSampler::start();
    // scene runs (Chromium) and windows (native decode + composite + encode, or stream copy) run at the same time: a
    // window composes each HTML frame as soon as its scene run has captured it (`Shared::live`), so the windows of a
    // scene start while the scene still renders instead of after every scene is done
    let t = Instant::now();
    let (sworkers, _) =
        if use_fast { (fast::workers(opts.workers, unit_count), String::new()) } else { export::choose_workers(opts.workers, unit_count) };
    let sworkers = if unit_count == 0 { 0 } else { sworkers };
    let cpus = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2);
    let per_worker = window_worker_bytes(p.width, p.height, &window_decoders(&plan.tl, &misses, &plan.windows));
    // the scene workers' browsers hold their memory at the same time (export::choose_workers sizes one at ~900 MB)
    let mem = mem_available().map(|a| a.saturating_sub(sworkers as u64 * (900 << 20)));
    let (wworkers, wworkers_why) = choose_window_workers(opts.workers, misses.len(), cpus, mem, per_worker);
    // compositor threads per window worker: the cores left per worker, so windows do not oversubscribe
    crate::composite::set_threads((cpus / wworkers).max(1));
    let server = if unit_count == 0 { None } else { Some(AssetServer::start(dir, &env.lib_dir, opts.delays.clone(), &env.renders)?) };
    let scene_queue: Mutex<VecDeque<usize>> = Mutex::new(if use_fast {
        (0..fast_jobs.len()).collect()
    } else {
        scene_order(scene_jobs.keys().copied(), &first_use, misses.len(), wworkers)
    });
    let fast_jobs = &fast_jobs;
    // the audio mix (and its loudness passes) does not depend on any picture: it runs beside the scenes and windows
    let audio_job = || -> Result<Mixed> {
        let t = Instant::now();
        progress.emit("audio", "", json!({}));
        let mixed = mix_timeline(p, dir, &plan.tl).map_err(|e| prefer_cancel(e, &opts.cancel))?;
        crate::lifecycle::checkpoint(&opts.cancel, "audio")?;
        let (audio_wav, audio_pcm, audio_info) = match mixed {
            Some((m, info)) => {
                let pcm = audio::to_s16(&m);
                let wav = work.join("audio.wav");
                audio::write_wav(&pcm, &wav)?;
                (Some(wav), Some(blake3::hash(&pcm).to_hex().to_string()), info)
            }
            None => (None, None, Value::Null),
        };
        // loudness: always measured and reported; normalised only when the preset asks for it (OD-39)
        let (audio_wav, audio_pcm, loudness) = match audio_wav {
            Some(wav) => {
                match encode::apply_loudness(&wav, &plan.preset.audio.loudness, plan.preset.container() != "mov", &work, &opts.cancel)? {
                    (Some(norm), rep) => {
                        let h = encode::pcm_hash(&norm, &opts.cancel)?;
                        (Some(norm), Some(h), rep)
                    }
                    (None, rep) => (Some(wav), audio_pcm, rep),
                }
            }
            None => (None, audio_pcm, Value::Null),
        };
        Ok((audio_wav, audio_pcm, audio_info, loudness, t.elapsed().as_secs_f64() * 1000.0))
    };
    let mut audio_h = None;
    std::thread::scope(|s| {
        let audio_thread = s.spawn(|| audio_job().map_err(|e| sh.fail(e)).ok());
        let mut scene_threads = Vec::with_capacity(sworkers);
        for _ in 0..sworkers {
            let (sh, scene_queue) = (&sh, &scene_queue);
            let origin = server.as_ref().map(|x| x.origin.clone()).unwrap_or_default();
            scene_threads.push(s.spawn(move || {
                ORIGIN.with(|o| *o.borrow_mut() = origin);
                // the fast path starts the browsers it needs per job (a sticker page runs without BeginFrame control)
                let mut sticker_browser: Option<Browser> = None;
                let b = if sh.fast.is_some() {
                    None
                } else {
                    match Browser::launch_with(&env.chrome, &scaled_browser_flags(env, sh.plan.preset.scale), sh.cancel.clone()) {
                        Ok(b) => Some(b),
                        Err(e) => return sh.fail(e),
                    }
                };
                while !sh.stopped() {
                    let Some(i) = scene_queue.lock_or_recover().pop_front() else { break };
                    if sh.fast.is_some() {
                        if let Err(e) = fast::run_job(sh, env, &fast_jobs[i], &mut sticker_browser) {
                            return sh.fail(e);
                        }
                        continue;
                    }
                    let Some(b) = b.as_ref() else { break };
                    match render_scene(sh, i, b) {
                        Ok(_) => {
                            sh.progress.frames_done.fetch_add(sh.p.scenes[i].frames as u64, Ordering::Relaxed);
                            sh.progress.emit("scene_run", &sh.p.scenes[i].id, json!({}));
                        }
                        Err(e) => return sh.fail(e),
                    }
                }
            }));
        }
        for wk in 0..wworkers {
            let sh = &sh;
            // this worker's run of consecutive windows: its decoders read each clip straight through
            let run = window_run(&misses, wk, wworkers);
            s.spawn(move || {
                let mut wm = WorkerMedia { videos: HashMap::new() };
                let mut prof = HProfile::default();
                // the previous window's encoder tail, finishing on its own thread while this worker composes the next
                let mut tail: Tail<'_> = None;
                let settle = |tail: &mut Tail<'_>, prof: &mut HProfile| {
                    if let Some((i, h)) = tail.take() {
                        match h.join().unwrap_or_else(|_| Err(anyhow!("E_ENCODE: encoder finish panicked"))) {
                            Ok((e, ms)) => {
                                prof.encode_ms += ms;
                                sh.done.lock_or_recover().insert(i, e);
                            }
                            Err(e) => sh.fail(e),
                        }
                    }
                };
                while !sh.stopped() {
                    let Some(i) = take_window(&mut sh.queue.lock_or_recover(), run) else { break };
                    match render_window(sh, i, &mut wm, &mut prof) {
                        Ok(WindowOut::Done(e)) => {
                            sh.done.lock_or_recover().insert(i, e);
                        }
                        Ok(WindowOut::Finish(f)) => {
                            settle(&mut tail, &mut prof);
                            tail = Some((i, s.spawn(f)));
                        }
                        Err(e) => {
                            sh.fail(e);
                            break;
                        }
                    }
                }
                settle(&mut tail, &mut prof);
                merge(&mut sh.prof.lock_or_recover(), &prof);
            });
        }
        // a scene worker that panicked must stop the windows waiting for its frames
        for h in scene_threads {
            if h.join().is_err() {
                sh.fail(anyhow!("E_RENDER: a scene worker panicked"));
            }
        }
        sh.prof.lock_or_recover().scene_render_ms = t.elapsed().as_secs_f64() * 1000.0;
        match audio_thread.join() {
            Ok(r) => audio_h = r,
            Err(_) => sh.fail(anyhow!("E_AUDIO: the audio mix panicked")),
        }
    });
    drop(server);
    let scene_runs_rendered: Vec<String> =
        prep_scenes.iter().chain(need_scenes.iter()).copied().collect::<BTreeSet<_>>().iter().map(|&i| p.scenes[i].id.clone()).collect();
    if let Some(e) = sh.error.lock_or_recover().take() {
        return Err(prefer_cancel(e, &opts.cancel));
    }
    crate::lifecycle::checkpoint(&opts.cancel, "audio")?;
    // assemble
    let mut done = std::mem::take(&mut *sh.done.lock_or_recover());
    let mut seg_files = Vec::new();
    let mut frames = Vec::new();
    let (mut fc, mut fsc) = (0u64, 0u64);
    for (i, w) in plan.windows.iter().enumerate() {
        let (e, path) = match done.remove(&i) {
            Some(e) => {
                if w.path == "stream_copy" {
                    fsc += w.end - w.start;
                } else {
                    fc += w.end - w.start;
                }
                let pth = cache.verified_blob(&e.blob).ok_or_else(|| anyhow!("E_CACHE: blob for {} vanished", w.id))?;
                (e, pth)
            }
            None => cache.get(&w.key).ok_or_else(|| anyhow!("E_CACHE: planned hit for {} is no longer valid", w.id))?,
        };
        ensure!(e.frames.len() as u64 == w.end - w.start, "E_CACHE: {} holds {} frames", w.id, e.frames.len());
        frames.extend(e.frames);
        seg_files.push(path);
    }
    let (audio_wav, audio_pcm, audio_info, loudness, audio_mix_ms) =
        audio_h.ok_or_else(|| anyhow!("E_AUDIO: the audio mix did not run"))?;
    let t = Instant::now();
    progress.emit("mux", "", json!({}));
    if let Some(parent) = out.parent() {
        std::fs::create_dir_all(parent)?;
    }
    // write to a sibling temp name and rename: a cancelled or failed mux never leaves a partial output
    crate::lifecycle::checkpoint(&opts.cancel, "mux")?;
    // staged under a unique hidden sibling name, published (fsync + rename) only after the mux succeeded
    let staged = crate::lifecycle::Staged::next_to(out)?;
    encode::concat_mux(&seg_files, audio_wav.as_deref(), &plan.preset, staged.path(), &work, &opts.cancel)
        .map_err(|e| prefer_cancel(e, &opts.cancel))?;
    crate::lifecycle::checkpoint(&opts.cancel, "mux")?;
    let concat_mux_ms = t.elapsed().as_secs_f64() * 1000.0;
    // the sidecar is published (temp + rename) before the main artifact
    let manifest = crate::oracle::HashManifest {
        schema: 1,
        kind: "raw-rgba".into(),
        source: out.display().to_string(),
        width: p.width,
        height: p.height,
        frames,
        audio_pcm: audio_pcm.clone(),
        audio_samples: audio_pcm.as_ref().map(|_| audio::frame_to_sample(plan.tl.total, p.fps_int())),
    };
    // the video first (a failed sidecar never costs the render), the old manifest removed before it lands
    let manifest_path = out.with_extension("frames.json");
    let manifest_st = crate::lifecycle::Staged::next_to(&manifest_path)?;
    std::fs::write(manifest_st.path(), serde_json::to_vec(&manifest)?)?;
    crate::lifecycle::publish_video_and_sidecars(staged, out, vec![(manifest_st, &manifest_path)])?;
    let mut prof = std::mem::take(&mut *sh.prof.lock_or_recover());
    {
        let fcache = sh.frames.lock_or_recover();
        prof.frame_cache_hits = fcache.hits;
        prof.frame_cache_misses = fcache.misses;
    }
    prof.plan_ms = plan_ms;
    prof.audio_mix_ms = audio_mix_ms;
    prof.concat_mux_ms = concat_mux_ms;
    prof.peak_rss_mb = sampler.peak();
    prof.wall_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let reused = plan.windows.iter().filter(|w| w.status == "hit" || w.status == "dedup").count();
    let copied = plan.windows.iter().filter(|w| w.status == "miss" && w.path == "stream_copy").count();
    let mut rep = HReport {
        ok: true,
        mode: "hybrid",
        output: out.to_path_buf(),
        frames_manifest: manifest_path,
        total_frames: plan.tl.total,
        windows_total: plan.windows.len(),
        windows_reused: reused,
        windows_composited: plan.windows.len() - reused - copied,
        windows_stream_copied: copied,
        frames_composited: fc,
        frames_stream_copied: fsc,
        frames_reused: plan.tl.total - fc - fsc,
        scene_runs_rendered,
        audio_pcm,
        audio: if audio_info.is_null() { Value::Null } else { json!({ "mix": audio_info, "preflight": audio_preflight }) },
        loudness,
        workers: wworkers,
        execution: json!({
            "renderer": { "engine": "chrome-headless-shell", "version": env.chrome_version, "fingerprint": env.fingerprint, "gpu_adapter": env.gpu_pick.as_ref().map(|s| s.json()), "page_background": "transparent (HTML is a layer)" },
            "browser": env.browser_report(),
            "media": { "decode": "FFmpeg CLI subprocess per clip and worker, rgba via explicit matrix/range, frame pts verified by showinfo", "ffmpeg": env.ffmpeg_build_id },
            "composite": { "selected": "Mosio CPU compositor (premultiplied f32, bilinear, row-parallel)", "gpu": "none (no mandatory GPU dependency)", "color": "SDR BT.709/sRGB, non-linear blending (CSS/Chromium semantics)" },
            "encode": { "codec": plan.preset.codec, "preset": plan.preset.key(), "window_frames": plan.preset.gop_frames },
            "stream_copy": { "reference_extradata": plan.reference_extradata },
            "workers": { "scene_runs": sworkers, "windows": wworkers, "windows_why": wworkers_why },
            "determinism": sh.policy.describe(std::mem::take(&mut *sh.canary_log.lock_or_recover())),
            "fast": sh.fast.as_ref().map_or(json!({ "enabled": false }), |f| {
                let mut r = fast::report(f);
                r["enabled"] = json!(true);
                r
            }),
        }),
        profile: prof,
        windows: plan.windows.clone(),
        cache_bytes: 0,
        frames_trimmed: None,
    };
    drop(work_dir);
    if !opts.no_cache {
        let ws: Vec<Value> = plan.windows.iter().map(|w| json!({ "id": w.id, "key": w.key, "inputs": w.inputs })).collect();
        crate::safefs::Root::open(dir)?.write_atomic(
            Path::new(".mosio/last-render.json"),
            &serde_json::to_vec(&json!({ "windows": ws }))?,
            false,
        )?;
        // a cache directory the caller chose may be shared, so only the project's own is trimmed
        drop(frames_held);
        if opts.cache_dir.is_none() {
            match crate::fsck::trim_scene_runs(dir, &plan.scene_keys, crate::fsck::frame_budget()) {
                Ok(t) => rep.frames_trimmed = t,
                Err(e) => eprintln!("mosio: W_FRAME_CACHE: old scene frames were not removed: {e:#}"), // the video is done
            }
        }
        rep.cache_bytes = cache.size_bytes();
    }
    drop(tmp_cache);
    progress.emit("done", "", json!({ "output": out }));
    Ok(rep)
}

/// One composited frame (exact native preview). HTML scene runs are rendered and cached if needed.
pub fn compose_one(p: &Project, dir: &Path, env: &Env, f: u64, out: &Path, opts: &Opts) -> Result<Value> {
    ensure!(f < p.total_frames(), "E_FRAME_RANGE: frame {f} of {}", p.total_frames());
    let cache = Cache::open_project(dir)?;
    let _frames_held = cache.hold_frames();
    let plan = plan(p, dir, env, &cache, opts)?;
    let p = plan.media.as_ref().unwrap_or(p);
    let progress = ProgressSink { enabled: false, frames_total: 0, frames_done: AtomicU64::new(0), t0: Instant::now() };
    // a TempDir with the sweepable prefix: removed on every exit path, and by the stale-temp sweep after a kill
    let work = crate::lifecycle::TempDir::new("mosio-work-")?;
    let sh = Shared {
        p,
        dir,
        plan: &plan,
        cache: &cache,
        work: work.path().to_path_buf(),
        queue: Mutex::new(VecDeque::new()),
        error: Mutex::new(None),
        abort: AtomicBool::new(false),
        done: Mutex::new(HashMap::new()),
        prof: Mutex::new(HProfile::default()),
        frames: Arc::new(Mutex::new(FrameCache::new(64 << 20))),
        scene_frames: Mutex::new(HashMap::new()),
        live: Mutex::new(HashMap::new()),
        live_cv: Condvar::new(),
        progress: &progress,
        canary: opts.canary,
        policy: crate::canary::Policy::for_project(p, env),
        canary_log: Mutex::new(Vec::new()),
        diag_dir: crate::canary::diag_dir(out),
        cancel: opts.cancel.child(),
        job: opts.cancel.clone(),
        fast: None,
    };
    let t = Instant::now();
    // each scene this frame shows, with the scene-local frames it needs
    let mut scenes: BTreeMap<usize, BTreeSet<u32>> = BTreeMap::new();
    for (.., l) in plan.tl.layers_at(p, f) {
        match l {
            LayerRef::Html { scene, f } => {
                scenes.entry(scene).or_default().insert(f);
            }
            LayerRef::HtmlBlend { a, fa, b, fb, .. } => {
                scenes.entry(a).or_default().insert(fa);
                scenes.entry(b).or_default().insert(fb);
            }
            _ => {}
        }
    }
    let (mut rendered, mut seeked) = (Vec::new(), Vec::new());
    for (i, local) in scenes {
        if cache.get(&plan.scene_keys[i]).is_none() {
            let server = AssetServer::start(dir, &env.lib_dir, opts.delays.clone(), &env.renders)?;
            ORIGIN.with(|o| *o.borrow_mut() = server.origin.clone());
            let b = Browser::launch_with(&env.chrome, &scaled_browser_flags(env, sh.plan.preset.scale), sh.cancel.clone())?;
            let id = p.scenes[i].id.clone();
            if opts.direct_seek || p.scenes[i].seek_direct() {
                if seek_scene_frames(&sh, i, &local, &b)? {
                    seeked.push(id);
                } else {
                    rendered.push(id);
                }
            } else {
                eprintln!(
                    "mosio: scene '{id}' has no cached run: rendering its {} frames from frame 0 (cached for the next frame and the \
                     render); a scene whose picture depends only on the frame can seek directly: \"seek\": \"direct\" or --direct",
                    p.scenes[i].frames
                );
                render_scene(&sh, i, &b)?;
                rendered.push(id);
            }
        }
    }
    let mut wm = WorkerMedia { videos: HashMap::new() };
    let mut prof = HProfile::default();
    let mut caps = HashMap::new();
    for (ti, c) in p.captions.iter().enumerate() {
        let mut r = CaptionRender::start_scaled(dir, c, plan.layout, (p.width, p.height), p.fps_int(), f, f + 1, &sh.work)?;
        caps.insert(ti, r.next()?);
    }
    let rgba = compose_frame(&sh, &mut wm, f, &caps, &mut prof)?;
    media::write_image(&rgba, p.width, p.height, out)?;
    let stack: Vec<Value> = plan.tl.layers_at(p, f).iter().map(|x| layer_desc(&plan.tl, &plan.scene_keys, &x.4)).collect();
    // a directly seeked scene frame has no canonical history: it can differ from the rendered frame in compositor detail
    Ok(json!({ "ok": true, "frame": f, "image": out, "exact": seeked.is_empty(), "rgba_blake3": blake3::hash(&rgba).to_hex().to_string(),
        "layers": stack, "scene_runs_rendered": rendered, "scene_frames_seeked": seeked, "ms": t.elapsed().as_secs_f64() * 1000.0,
        "profile": prof }))
}

/// Plan output for `mosio plan` on a hybrid project.
pub fn plan_json(p: &Project, dir: &Path, env: &Env, opts: &Opts) -> Result<Value> {
    let cache = Cache::open_project(dir)?;
    let pl = plan(p, dir, env, &cache, opts)?;
    let p = pl.media.as_ref().unwrap_or(p);
    let miss = |path: &str| pl.windows.iter().filter(|w| w.status == "miss" && w.path == path).map(|w| w.end - w.start).sum::<u64>();
    let scene_cached: Vec<Value> =
        p.scenes.iter().enumerate().map(|(i, s)| json!({ "scene": s.id, "cached": cache.get(&pl.scene_keys[i]).is_some() })).collect();
    Ok(json!({
        "ok": true, "mode": "hybrid", "total_frames": pl.tl.total, "window_frames": pl.preset.gop_frames,
        "frames_to_composite": miss("composite"), "frames_to_stream_copy": miss("stream_copy"),
        "frames_reused": pl.windows.iter().filter(|w| w.status == "hit" || w.status == "dedup").map(|w| w.end - w.start).sum::<u64>(),
        "scene_runs": scene_cached,
        "units": pl.windows.iter().map(|w| json!({ "id": w.id, "status": w.status, "path": w.path, "frames": w.end - w.start,
            "layers": w.layers, "requires": w.requires, "stream_copy": w.stream_copy, "reason": w.reason })).collect::<Vec<_>>(),
        "clips": pl.tl.clips.iter().map(|c| json!({ "id": c.clip.id, "track": c.track_id, "start": c.clip.start, "frames": c.clip.frames,
            "source_in": c.source_in, "speed": c.speed, "decode_size": [c.dec_size.0, c.dec_size.1], "source_size": [c.src_size.0, c.src_size.1],
            "first_source_frame": c.source_frame(0, p.fps_int()), "last_source_frame": c.source_frame(c.clip.frames - 1, p.fps_int()) })).collect::<Vec<_>>(),
    }))
}

/// Chromium flags for a hybrid project's scene pages: the renderer profile's flags, as for a plain render
/// (`renderer.webgl = "gpu"` must not fall back to SwiftShader here).
pub(super) fn scene_browser_flags(env: &Env) -> Vec<String> {
    env.extra_flags.clone()
}

/// [`scene_browser_flags`] for pages captured at a device scale other than 1 (the built-in draft): the compositor
/// surface must scale too, as in a plain render (`export::work`), or the screenshots keep the layout size.
pub(super) fn scaled_browser_flags(env: &Env, dsf: f64) -> Vec<String> {
    let mut f = scene_browser_flags(env);
    if (dsf - 1.0).abs() > f64::EPSILON {
        f.push(format!("--force-device-scale-factor={dsf}"));
    }
    f
}
