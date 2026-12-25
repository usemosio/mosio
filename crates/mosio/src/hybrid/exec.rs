//! Execution: rendering scenes, composing frames and rendering windows.

use super::*;

// ---------------------------------------------------------------- execution

#[derive(Debug, Default, Serialize)]
pub struct HProfile {
    pub wall_ms: f64,
    pub plan_ms: f64,
    pub scene_render_ms: f64,
    pub html_frames_captured: u64,
    pub decode_ms: f64,
    pub composite_ms: f64,
    pub html_png_decode_ms: f64,
    pub captions_ms: f64,
    pub encode_ms: f64,
    pub stream_copy_ms: f64,
    pub audio_mix_ms: f64,
    pub concat_mux_ms: f64,
    pub peak_rss_mb: f64,
    pub decoder_seeks: u64,
    pub frames_decoded: u64,
    pub frame_cache_hits: u64,
    pub frame_cache_misses: u64,
    /// layer instances skipped under a covering opaque layer (occlusion)
    pub layers_occluded: u64,
    /// Chromium screenshots actually taken (a frame without damage costs none)
    pub html_screenshots: u64,
}

pub(super) struct Shared<'a> {
    pub(super) p: &'a Project,
    pub(super) dir: &'a Path,
    pub(super) plan: &'a HybridPlan,
    pub(super) cache: &'a Cache,
    pub(super) work: PathBuf,
    pub(super) queue: Mutex<VecDeque<usize>>,
    pub(super) error: Mutex<Option<anyhow::Error>>,
    pub(super) abort: AtomicBool,
    pub(super) done: Mutex<HashMap<usize, Entry>>,
    pub(super) prof: Mutex<HProfile>,
    pub(super) frames: Arc<Mutex<FrameCache>>,
    pub(super) scene_frames: Mutex<HashMap<usize, Arc<Vec<String>>>>,
    /// scene runs of this export still being rendered: the PNG digests of the frames captured so far, so window
    /// workers compose while the run goes on (a scene listed here is read from here, waiting for frames to arrive)
    pub(super) live: Mutex<HashMap<usize, Vec<String>>>,
    pub(super) live_cv: Condvar,
    pub(super) progress: &'a ProgressSink,
    pub(super) canary: bool,
    pub(super) policy: crate::canary::Policy,
    pub(super) canary_log: Mutex<Vec<Value>>,
    pub(super) diag_dir: PathBuf,
    /// this export's token (a child of `Opts::cancel`): the first failure cancels it, so the other workers stop
    pub(super) cancel: crate::lifecycle::CancelToken,
    /// `Opts::cancel` itself: decides whether an error is reported as a cancel
    pub(super) job: crate::lifecycle::CancelToken,
    /// the fast talking-head path (`MOSIO_HYBRID_FAST=1`)
    pub(super) fast: Option<fast::FastShared>,
}

impl Shared<'_> {
    pub(super) fn fail(&self, e: anyhow::Error) {
        self.abort.store(true, Ordering::SeqCst);
        self.cancel.cancel();
        self.error.lock_or_recover().get_or_insert(prefer_cancel(e, &self.job));
    }
    pub(super) fn stopped(&self) -> bool {
        self.abort.load(Ordering::SeqCst) || self.cancel.is_cancelled()
    }
}

/// Render one scene sequentially from frame 0 (canonical history) with a transparent page and keep every frame
/// as a PNG blob.
pub(super) fn render_scene(sh: &Shared, i: usize, b: &Browser) -> Result<Entry> {
    let ctx = sh.plan.ctxs[i].clone();
    let n = sh.p.scenes[i].frames;
    let mut page = ScenePage::open(b, &sh.progress_origin(), ctx)?;
    let mut pngs = Vec::with_capacity(n as usize);
    let mut hashes = Vec::with_capacity(n as usize);
    let canary_f = 10.min(n.saturating_sub(1));
    let mut canary_run = None;
    let r = (|| -> Result<()> {
        for f in 0..n {
            crate::lifecycle::checkpoint(&sh.cancel, "scene")?;
            let fr = page.frame(f)?;
            if sh.canary && f == canary_f {
                canary_run = Some(fr.clone());
            }
            hashes.push(blake3::hash(&fr.rgba).to_hex().to_string());
            let d = sh.cache.put_bytes(&fr.png)?;
            if let Some(v) = sh.live.lock_or_recover().get_mut(&i) {
                v.push(d.clone());
                sh.live_cv.notify_all();
            }
            pngs.push(d);
        }
        Ok(())
    })();
    let stateful = !page.why.is_empty();
    let shots = page.shots();
    page.close();
    r?;
    // the Core's determinism canary: one frame again on a fresh page, replayed from frame 0. A scene that
    // renders differently twice (unseeded entropy, wall clock, external state) is an error and is never cached.
    if let (true, Some(run)) = (sh.canary, canary_run) {
        let f = canary_f;
        let origin = sh.progress_origin();
        let mut fresh = ScenePage::open(b, &origin, sh.plan.ctxs[i].clone())?;
        let fr = fresh.frame(f);
        fresh.close();
        let fr = fr?;
        let ctx = &sh.plan.ctxs[i];
        let rec = crate::canary::compare(
            &sh.policy,
            &crate::canary::At { scene: &sh.p.scenes[i].id, frame: f, size: ctx.out_size(), dir: &sh.diag_dir },
            &run,
            &fr,
            || {
                let mut p = ScenePage::open(b, &origin, ctx.clone()).ok()?;
                let h = p.frame(f).ok().map(|x| blake3::hash(&x.rgba).to_hex().to_string());
                p.close();
                h
            },
        );
        sh.canary_log.lock_or_recover().push(rec?);
    }
    let blob = sh.cache.put_bytes(&serde_json::to_vec(&pngs)?)?;
    let e = Entry {
        schema: KEY_SCHEMA.into(),
        blob,
        frames: hashes,
        stateful,
        inputs: sh.plan.scene_inputs[i].clone(),
        head: vec![],
        tail: vec![],
    };
    sh.cache.put(&sh.plan.scene_keys[i], &e)?;
    {
        let mut pr = sh.prof.lock_or_recover();
        pr.html_frames_captured += n as u64;
        pr.html_screenshots += shots;
    }
    Ok(e)
}

/// `media frame` with direct seek: only the scene-local frames `local` of scene `i`, each seeked straight to on one page
/// (`ScenePage::direct_seek`), held for this composite only; the scene's run is not cached (it is not the canonical
/// history). Returns false when the scene turned out stateful and its frames were replayed instead.
pub(super) fn seek_scene_frames(sh: &Shared, i: usize, local: &BTreeSet<u32>, b: &Browser) -> Result<bool> {
    let n = sh.p.scenes[i].frames;
    let mut page = ScenePage::open(b, &sh.progress_origin(), sh.plan.ctxs[i].clone())?;
    page.direct_seek();
    page.replay_progress();
    let mut list = vec![String::new(); n as usize];
    let r = (|| -> Result<()> {
        for &f in local.iter().filter(|&&f| f < n) {
            crate::lifecycle::checkpoint(&sh.cancel, "scene")?;
            list[f as usize] = sh.cache.put_bytes(&page.frame(f)?.png)?;
        }
        Ok(())
    })();
    let direct = page.seeks_directly();
    page.close();
    r?;
    sh.scene_frames.lock_or_recover().insert(i, Arc::new(list));
    Ok(direct)
}

thread_local! {
    pub(super) static ORIGIN: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}

impl Shared<'_> {
    pub(super) fn progress_origin(&self) -> String {
        ORIGIN.with(|o| o.borrow().clone())
    }
    pub(super) fn scene_pngs(&self, i: usize) -> Result<Arc<Vec<String>>> {
        if let Some(v) = self.scene_frames.lock_or_recover().get(&i) {
            return Ok(v.clone());
        }
        let (e, blob) =
            self.cache.get(&self.plan.scene_keys[i]).ok_or_else(|| anyhow!("E_CACHE: scene run {} unavailable", self.p.scenes[i].id))?;
        let list: Vec<String> = serde_json::from_slice(&std::fs::read(blob)?)?;
        ensure!(list.len() == e.frames.len(), "E_CACHE: scene run manifest length mismatch");
        let a = Arc::new(list);
        self.scene_frames.lock_or_recover().insert(i, a.clone());
        Ok(a)
    }
    /// The digest of frame `f` of a scene run this export is rendering (waits until it is captured), or None for a
    /// scene that is not being rendered.
    fn live_png(&self, scene: usize, f: u32) -> Result<Option<String>> {
        let mut g = self.live.lock_or_recover();
        if !g.contains_key(&scene) {
            return Ok(None);
        }
        ensure!(f < self.p.scenes[scene].frames, "E_CACHE: scene frame {f} missing");
        loop {
            if let Some(d) = g.get(&scene).and_then(|v| v.get(f as usize)) {
                return Ok(Some(d.clone()));
            }
            crate::lifecycle::checkpoint(&self.cancel, "window")?;
            ensure!(!self.stopped(), "E_ABORTED: a scene run failed");
            g = self.live_cv.wait_timeout(g, std::time::Duration::from_millis(100)).map_or_else(|e| e.into_inner().0, |r| r.0);
        }
    }
    pub(super) fn html_frame(&self, scene: usize, f: u32) -> Result<Vec<u8>> {
        let d = match self.live_png(scene, f)? {
            Some(d) => d,
            None => self.scene_pngs(scene)?.get(f as usize).cloned().ok_or_else(|| anyhow!("E_CACHE: scene frame {f} missing"))?,
        };
        let d = &d;
        let p = self.cache.verified_blob(d).ok_or_else(|| anyhow!("E_CACHE: scene frame blob {d} missing or corrupt"))?;
        Ok(crate::render::decode_image(&std::fs::read(p)?)?.0)
    }
}

/// Per-worker media state: one decoder per clip (sequential reads inside a window), images and sequences.
pub(super) struct WorkerMedia {
    pub(super) videos: HashMap<usize, VideoSource>,
}

pub(super) fn clip_rgba(sh: &Shared, wm: &mut WorkerMedia, ci: usize, src: usize, prof: &mut HProfile) -> Result<Arc<Vec<u8>>> {
    let c = &sh.plan.tl.clips[ci];
    let t = Instant::now();
    let r = match &c.source {
        Source::Video { info, index } | Source::Image { info, index } => {
            let vs = wm
                .videos
                .entry(ci)
                .or_insert_with(|| VideoSource::from_probe(&sh.dir.join(&c.clip.src), (**info).clone(), index.clone(), c.dec_size));
            let before = (vs.seeks, vs.decoded);
            let f = vs.frame(src, &sh.frames)?;
            prof.decoder_seeks += vs.seeks - before.0;
            prof.frames_decoded += vs.decoded - before.1;
            f
        }
        Source::Sequence { art, dir } => {
            let key = (art.content_key.clone(), src, art.width, art.height);
            if let Some(f) = sh.frames.lock_or_recover().get(&key) {
                f
            } else {
                let f = Arc::new(artifact::read_frame(dir, art, src as u64)?);
                sh.frames.lock_or_recover().put(key, f.clone());
                prof.frames_decoded += 1;
                f
            }
        }
        Source::AudioOnly { .. } => bail!("audio clip has no picture"),
    };
    prof.decode_ms += t.elapsed().as_secs_f64() * 1000.0;
    // graded after the shared frame cache: two clips of one file share decoded frames, not their grades
    if let Some(g) = &c.grade {
        let mut px = (*r).clone();
        g.apply(&mut px);
        return Ok(Arc::new(px));
    }
    Ok(r)
}

/// `a·(256−w) + b·w`, rounded, per byte (colour and alpha alike: both frames share the clip's alpha mode).
pub(super) fn blend(a: &[u8], b: &[u8], w: u32) -> Vec<u8> {
    let (wa, wb) = (256 - w.min(256), w.min(256));
    a.iter().zip(b).map(|(&x, &y)| ((x as u32 * wa + y as u32 * wb + 128) >> 8) as u8).collect()
}

/// Compose global frame f into straight RGBA. `caps` holds this frame's caption overlays by track.
pub(super) fn compose_frame(
    sh: &Shared,
    wm: &mut WorkerMedia,
    f: u64,
    caps: &HashMap<usize, Vec<u8>>,
    prof: &mut HProfile,
) -> Result<Vec<u8>> {
    let (w, hh) = (sh.p.width, sh.p.height);
    let layers = sh.plan.tl.layers_at(sh.p, f);
    // occlusion: start at the topmost layer that alone determines every pixel; the ones below are
    // neither decoded nor composited (bit-identical: the reference computes d = s·1 + d·0 there)
    let covering = |l: &LayerRef| -> bool {
        match l {
            LayerRef::Clip { clip, k, opacity, reveal, .. } => {
                let c = &sh.plan.tl.clips[*clip];
                let (lw, lh) = match c.source {
                    Source::Sequence { ref art, .. } => (art.width, art.height),
                    _ => c.dec_size,
                };
                crate::composite::covers_canvas(
                    &Layer {
                        rgba: &[],
                        width: lw,
                        height: lh,
                        alpha: c.alpha,
                        placement: c.placement_at(*k),
                        opacity: *opacity,
                        reveal_from_x: *reveal,
                    },
                    w,
                    hh,
                )
            }
            _ => false,
        }
    };
    let first = if *crate::composite::REFERENCE { 0 } else { layers.iter().rposition(|(.., l)| covering(l)).unwrap_or(0) };
    prof.layers_occluded += first as u64;
    // gather the visible layers (decoding as needed), then blend them all in one fused pass (composite::compose)
    enum Px<'c> {
        Shared(Arc<Vec<u8>>),
        Owned(Vec<u8>),
        Borrowed(&'c [u8]),
    }
    struct Pending<'c> {
        px: Px<'c>,
        width: u32,
        height: u32,
        alpha: Alpha,
        placement: crate::composite::Placement,
        opacity: f32,
        reveal_from_x: Option<f64>,
    }
    fn full(px: Px<'_>, w: u32, hh: u32) -> Pending<'_> {
        Pending {
            px,
            width: w,
            height: hh,
            alpha: Alpha::Straight,
            placement: place(w, hh, w, hh, None, "none", None),
            opacity: 1.0,
            reveal_from_x: None,
        }
    }
    let mut pending: Vec<Pending> = Vec::new();
    for (_, _, _, _, l) in layers.into_iter().skip(first) {
        match l {
            LayerRef::Clip { clip, src, k, opacity, reveal } => {
                let c = &sh.plan.tl.clips[clip];
                let px = match c.blend_at(k, sh.plan.tl.fps) {
                    Some((i, _, 0)) => clip_rgba(sh, wm, clip, i, prof)?,
                    Some((i, j, w)) => {
                        let a = clip_rgba(sh, wm, clip, i, prof)?;
                        let b = clip_rgba(sh, wm, clip, j, prof)?;
                        Arc::new(blend(&a, &b, w))
                    }
                    None => clip_rgba(sh, wm, clip, src, prof)?,
                };
                let (lw, lh) = match c.source {
                    Source::Sequence { ref art, .. } => (art.width, art.height),
                    _ => c.dec_size,
                };
                pending.push(Pending {
                    px: Px::Shared(px),
                    width: lw,
                    height: lh,
                    alpha: c.alpha,
                    placement: c.placement_at(k),
                    opacity,
                    reveal_from_x: reveal,
                });
            }
            LayerRef::Html { scene, f: k } => {
                let t = Instant::now();
                let px = sh.html_frame(scene, k)?;
                prof.html_png_decode_ms += t.elapsed().as_secs_f64() * 1000.0;
                pending.push(full(Px::Owned(px), w, hh));
            }
            LayerRef::HtmlBlend { a, fa, b, fb, effect, k, n } => {
                let t = Instant::now();
                let (pa, pb) = (sh.html_frame(a, fa)?, sh.html_frame(b, fb)?);
                prof.html_png_decode_ms += t.elapsed().as_secs_f64() * 1000.0;
                let t = Instant::now();
                let px = export::blend(&effect, &pa, &pb, w, k, n);
                prof.composite_ms += t.elapsed().as_secs_f64() * 1000.0;
                pending.push(full(Px::Owned(px), w, hh));
            }
            LayerRef::Captions { track } => {
                if let Some(px) = caps.get(&track) {
                    pending.push(full(Px::Borrowed(px), w, hh));
                }
            }
        }
    }
    let t = Instant::now();
    let stack: Vec<Layer> = pending
        .iter()
        .map(|p| Layer {
            rgba: match &p.px {
                Px::Shared(a) => a.as_slice(),
                Px::Owned(v) => v.as_slice(),
                Px::Borrowed(b) => b,
            },
            width: p.width,
            height: p.height,
            alpha: p.alpha,
            placement: p.placement,
            opacity: p.opacity,
            reveal_from_x: p.reveal_from_x,
        })
        .collect();
    let out = crate::composite::compose(w, hh, sh.plan.bg, &stack);
    prof.composite_ms += t.elapsed().as_secs_f64() * 1000.0;
    Ok(out)
}

/// A rendered window: done, or its frames are all with the encoder and `finish` waits for FFmpeg and stores the
/// segment. The worker runs `finish` on a helper thread while it composes its next window, so the encoder's tail
/// (lookahead flush, cache copy) overlaps real work.
pub(super) enum WindowOut<'a> {
    Done(Entry),
    Finish(Box<dyn FnOnce() -> Result<(Entry, f64)> + Send + 'a>),
}

pub(super) fn render_window<'a>(sh: &'a Shared, wi: usize, wm: &mut WorkerMedia, prof: &mut HProfile) -> Result<WindowOut<'a>> {
    if let Some(out) = fast::try_window(sh, wi, prof)? {
        return Ok(out);
    }
    let win = &sh.plan.windows[wi];
    let tmp = sh.work.join(format!("{}-{}.{}", win.id.replace(':', "_"), &win.key[..16], sh.plan.preset.container()));
    let (w, hh) = (sh.p.width, sh.p.height);
    if win.path == "stream_copy" {
        let t = Instant::now();
        let sc = &win.stream_copy;
        let ci = sh.plan.tl.clips.iter().position(|c| sc["clip"] == c.clip.id).unwrap();
        let s0 = sc["source_frame"].as_u64().unwrap() as usize;
        let c = &sh.plan.tl.clips[ci];
        let Source::Video { info, index } = &c.source else { bail!("stream copy of a non-video clip") };
        let n = (win.end - win.start) as usize;
        let src = sh.dir.join(&c.clip.src);
        let seek = Rational::int(index.pts[s0]).mul(index.time_base).sub(index.format_start).floor_us();
        let mut cmd = crate::childenv::command("ffmpeg");
        cmd.args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y"])
            .args(crate::ffjob::untrusted_input(&src)?)
            .args(["-ss", &format!("{}.{:06}", seek / 1_000_000, seek % 1_000_000), "-i"])
            .arg(&src)
            .args([
                "-map",
                &format!("0:{}", info.video.as_ref().unwrap().stream),
                "-c",
                "copy",
                "-frames:v",
                &n.to_string(),
                "-an",
                "-sn",
                "-dn",
                "-map_metadata",
                "-1",
                "-fflags",
                "+bitexact",
            ])
            .args(["-f", sh.plan.preset.container()])
            .arg(&tmp);
        let o = crate::ffjob::run(&mut cmd, "ffmpeg stream copy", crate::ffjob::deadline(60, 0.5, n as f64 / sh.p.fps_int() as f64))?;
        ensure!(o.status.success(), "E_STREAM_COPY: {}", String::from_utf8_lossy(&o.stderr).trim());
        // frame hashes = decoded pixels of the copied packets; also proves the copy holds exactly n frames
        let (ci2, ix) = media::probe(&tmp)?;
        let ix = Arc::new(ix.ok_or_else(|| anyhow!("E_STREAM_COPY: no video in copied segment"))?);
        ensure!(ix.len() == n, "E_STREAM_COPY: copied {} frames, expected {n}", ix.len());
        // the copied frames must be the planned source frames, not just the right number of packets:
        // their presentation times, relative to the first, must equal the source index's
        for k in 0..n {
            let copied = Rational::int(ix.pts[k] - ix.pts[0]).mul(ix.time_base);
            let source = Rational::int(index.pts[s0 + k] - index.pts[s0]).mul(index.time_base);
            ensure!(
                copied == source,
                "E_STREAM_COPY: copied frame {k} is at {copied} s, source frame {} at {source} s (open GOP or reordered packets)",
                s0 + k
            );
        }
        let mut d = media::Decoder::open(&tmp, ci2.video.as_ref().unwrap(), ix, 0, None)?;
        let mut hashes = Vec::with_capacity(n);
        while let Some(f) = d.next_frame()? {
            hashes.push(blake3::hash(&f.rgba).to_hex().to_string());
        }
        drop(d);
        ensure!(hashes.len() == n, "E_STREAM_COPY: decoded {} frames, expected {n}", hashes.len());
        prof.stream_copy_ms += t.elapsed().as_secs_f64() * 1000.0;
        let blob = sh.cache.put_file(&tmp)?;
        let _ = std::fs::remove_file(&tmp);
        let e = Entry {
            schema: KEY_SCHEMA.into(),
            blob,
            frames: hashes,
            stateful: false,
            inputs: win.inputs.clone(),
            head: vec![],
            tail: vec![],
        };
        sh.cache.put(&win.key, &e)?;
        sh.progress.frames_done.fetch_add(n as u64, Ordering::Relaxed);
        sh.progress.emit("window", &win.id, json!({ "path": "stream_copy" }));
        return Ok(WindowOut::Done(e));
    }
    // keep only the decoders of clips this window shows: a worker would otherwise keep one FFmpeg decoder (process +
    // frame buffers) alive for every clip it has ever composited, so its memory grew with the number of clips
    wm.videos.retain(|ci, _| clip_overlaps(&sh.plan.tl.clips[*ci], win.start, win.end));
    let mut enc = SegmentEncoder::start(&tmp, w, hh, sh.p.fps_int(), &sh.plan.preset, sh.cancel.clone())?;
    // caption renderers for this window (only tracks with a cue in range)
    let t = Instant::now();
    let mut caps_r: Vec<(usize, CaptionRender)> = Vec::new();
    for (ti, c) in sh.p.captions.iter().enumerate() {
        let any = match &sh.plan.tl.cues[ti] {
            Some(cs) => !captions::cues_in(cs, sh.p.fps_int(), c.offset_frames, win.start, win.end).is_empty(),
            None => true,
        };
        if any {
            caps_r
                .push((ti, CaptionRender::start_scaled(sh.dir, c, sh.plan.layout, (w, hh), sh.p.fps_int(), win.start, win.end, &sh.work)?));
        }
    }
    prof.captions_ms += t.elapsed().as_secs_f64() * 1000.0;
    let mut hashes = Vec::new();
    // the encoder is fed from its own thread through a short queue, so composing frame f + 1 overlaps FFmpeg taking
    // frame f; the frames, their order and therefore the bytes are the same as writing inline
    let encode_ms = std::thread::scope(|s| -> Result<f64> {
        let (tx, rx) = std::sync::mpsc::sync_channel::<Vec<u8>>(2);
        let enc = &mut enc;
        let writer = s.spawn(move || -> Result<f64> {
            let mut ms = 0.0;
            for rgba in rx {
                let t = Instant::now();
                enc.write(&rgba)?;
                ms += t.elapsed().as_secs_f64() * 1000.0;
            }
            Ok(ms)
        });
        let produced = (|| -> Result<()> {
            for f in win.start..win.end {
                crate::lifecycle::checkpoint(&sh.cancel, "window")?;
                if sh.stopped() {
                    bail!("E_ABORTED: another unit failed");
                }
                let t = Instant::now();
                let mut caps = HashMap::new();
                for (ti, r) in caps_r.iter_mut() {
                    caps.insert(*ti, r.next()?);
                }
                prof.captions_ms += t.elapsed().as_secs_f64() * 1000.0;
                let rgba = compose_frame(sh, wm, f, &caps, prof)?;
                hashes.push(blake3::hash(&rgba).to_hex().to_string());
                if tx.send(rgba).is_err() {
                    // the writer stopped: its error is reported below
                    break;
                }
                let d = sh.progress.frames_done.fetch_add(1, Ordering::Relaxed) + 1;
                if d.is_multiple_of(30) {
                    sh.progress.emit("composite", &win.id, json!({}));
                }
            }
            Ok(())
        })();
        drop(tx);
        let written = writer.join().map_err(|_| anyhow!("E_ENCODE: encoder thread panicked"))?;
        produced?;
        written
    })?;
    prof.encode_ms += encode_ms;
    Ok(WindowOut::Finish(Box::new(move || {
        let t = Instant::now();
        let out = enc.finish()?;
        let ms = t.elapsed().as_secs_f64() * 1000.0;
        let blob = sh.cache.put_file(&out)?;
        let _ = std::fs::remove_file(&out);
        let e = Entry {
            schema: KEY_SCHEMA.into(),
            blob,
            frames: hashes,
            stateful: false,
            inputs: win.inputs.clone(),
            head: vec![],
            tail: vec![],
        };
        sh.cache.put(&win.key, &e)?;
        sh.progress.emit("window", &win.id, json!({ "path": "composite" }));
        Ok((e, ms))
    })))
}

#[cfg(test)]
mod blend_tests {
    use super::blend;

    #[test]
    fn blend_weights_the_two_frames_and_keeps_the_ends_exact() {
        let a = [0u8, 100, 200, 255];
        let b = [255u8, 200, 100, 255];
        assert_eq!(blend(&a, &b, 0), a);
        assert_eq!(blend(&a, &b, 256), b);
        assert_eq!(blend(&a, &b, 128), [128, 150, 150, 255]);
        assert_eq!(blend(&a, &b, 64), [64, 125, 175, 255]);
    }
}
