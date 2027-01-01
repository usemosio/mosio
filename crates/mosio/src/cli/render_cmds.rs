//! Render, split, frames and the helpers the commands share (printing, the lock, export options).

use super::*;
use std::collections::BTreeMap;

/// Progress events to stderr through a writer thread: `t_ms` comes from one clock (command start);
/// `progress` events are dropped rather than blocking a render worker when the consumer does not drain stderr; all
/// other events are always delivered; write errors (a closed stderr) are ignored, never a panic.
pub(crate) struct ProgressSink {
    pub(crate) tx: std::sync::Mutex<Option<std::sync::mpsc::SyncSender<String>>>,
    pub(crate) handle: std::sync::Mutex<Option<std::thread::JoinHandle<()>>>,
    pub(crate) t0: std::time::Instant,
}

impl ProgressSink {
    pub(crate) fn start() -> std::sync::Arc<ProgressSink> {
        let (tx, rx) = std::sync::mpsc::sync_channel::<String>(256);
        let handle = std::thread::spawn(move || {
            for line in rx {
                stderr_line(&line);
            }
        });
        std::sync::Arc::new(ProgressSink {
            tx: std::sync::Mutex::new(Some(tx)),
            handle: std::sync::Mutex::new(Some(handle)),
            t0: std::time::Instant::now(),
        })
    }

    pub(crate) fn emitter(self: &std::sync::Arc<Self>) -> export::Progress {
        let me = self.clone();
        export::Progress(std::sync::Arc::new(move |mut v: Value| {
            let lossy = v["event"] == "progress";
            // stamp under the same lock that orders the queue, so t_ms never goes backwards in the stream
            let tx = me.tx.lock_or_recover();
            v["t_ms"] = json!(me.t0.elapsed().as_millis() as u64);
            if let Some(tx) = tx.as_ref() {
                let line = v.to_string();
                let _ = if lossy { tx.try_send(line).map_err(|_| ()) } else { tx.send(line).map_err(|_| ()) };
            }
        }))
    }

    /// Flush every queued line and stop the writer (later events are discarded).
    pub(crate) fn finish(&self) {
        self.tx.lock_or_recover().take();
        if let Some(h) = self.handle.lock_or_recover().take() {
            let _ = h.join();
        }
    }
}

/// `mosio render`: check and snapshot under the project lock, then render the manifest *of that snapshot*
/// so the output always matches the revision it reports.
#[expect(clippy::too_many_arguments, reason = "one CLI command's arguments")]
pub(crate) fn render_cmd(
    cli_lock: Option<&Path>,
    project: &Path,
    out: Option<&Path>,
    (no_cache, fresh): (bool, bool),
    no_canary: bool,
    message: &str,
    base: &BaseArgs,
    video: Option<&str>,
    r: &RenderArgs,
    engine: Option<Engine>,
    split: &SplitArgs,
    emit: Option<export::Progress>,
) -> Result<Value> {
    anyhow::ensure!(
        project.join("mosio.json").is_file(),
        "E_NOT_A_PROJECT: {} has no mosio.json (mosio init creates a project)",
        project.display()
    );
    let mut o = opts(r, no_cache, !no_canary)?;
    o.fresh = fresh;
    // --cache-dir without a split: the whole render reads and writes that cache (the Cloud Run entrypoint syncs it)
    o.cache_dir = split.cache_dir.clone();
    o.progress = emit.clone();
    // no --quality, no --capture: the default quality ($MOSIO_QUALITY, else high on every platform)
    let defaulted = r.capture.is_none() && r.quality.is_none();
    let quality = match (r.quality.as_deref(), r.capture.as_deref()) {
        (Some(q), _) => q,
        (None, Some(_)) => "",
        (None, None) => render_quality_default()?,
    };
    if defaulted {
        apply_quality(&mut o, quality)?;
    }
    let mut engine = engine::Choice::new(engine)?;
    if engine.mnext().is_some() {
        let sandbox = crate::sandbox::mode() == crate::sandbox::Mode::Required;
        let why = engine::unsupported_options(r, split, emit.is_some(), quality, out, sandbox);
        if !why.is_empty() {
            engine.give_up(&engine::Miss::refused(why), emit.as_ref())?;
        }
    }
    let ranged = split.start.is_some() || split.end.is_some();
    if split.plan.is_some() || split.part.is_some() || split.parts.is_some() || split.max_frames.is_some() {
        anyhow::ensure!(!ranged, "E_SPLIT_ARGS: --start/--end render one range of the video; leave out --plan and --part");
        anyhow::ensure!(
            r.encoder.as_deref().is_none_or(|e| e == "libx264"),
            "E_SPLIT_ARGS: a split render encodes with libx264; leave out --encoder"
        );
        anyhow::ensure!(!r.fast, "E_SPLIT_ARGS: a split render is exact (its parts join from any machine); leave out --fast");
        let mut v = split_cmd(cli_lock, project, out, video, &o, split)?;
        engine.report(&mut v);
        return Ok(v);
    }
    // reject a draft-quality export before taking the lock (no revision is committed for an invalid request)
    if o.render_quality == blender::Quality::Proxy && !videos::load(project, video)?.0.renders.is_empty() {
        bail!("E_PROXY_EXPORT: --render-quality proxy is for previews; export always uses final render artifacts");
    }
    // the render itself does not hold the lock (edits stay possible meanwhile)
    let (rev, (p, sel)) = revision::guarded(project, &base.base(), |st| {
        if no_cache {
            return Ok((None, videos::load(project, video)?));
        }
        let (rev, _) = st.commit_with(message, &base.meta()?)?;
        let manifest = rev.files.get("mosio.json").and_then(|d| st.blob_text(d)).context("E_REVISION: snapshot has no mosio.json")?;
        let full = project::Project::parse_video_checked(&manifest, project)?;
        let (mut p, sel) = videos::resolve(project, &full, video)?;
        // the snapshot's time point overrides too, so the output matches the revision it reports
        p.timing = match rev.files.get(timing::FILE) {
            Some(d) => timing::parse(st.blob_text(d).context("E_REVISION: snapshot timing.json is unreadable")?.as_bytes())?,
            None => Default::default(),
        };
        Ok((Some((rev.id, rev.token, rev.files)), (p, sel)))
    })?;
    o.last_render = sel.state_path();
    let (rev, tree, base) = rev.map_or((None, None, None), |(r, t, f)| (Some(r), Some(t), Some(f)));
    // the revision being rendered is known (and reported) before any rendering starts
    if let Some(e) = &emit {
        (e.0)(json!({ "event": "revision", "revision": rev, "tree": tree }));
    }
    if let Some(bin) = engine.mnext() {
        let preset = encode::OutputPreset::from_project(&p.output, &o.preset, p.fps_int())?;
        let out = out.map_or_else(|| sel.out_file(project, &p.name, ".mp4"), |o| Ok(o.to_path_buf()))?;
        let job = engine::Job {
            bin: &bin,
            lock: cli_lock,
            p: &p,
            dir: project,
            out: &out,
            preset: &preset,
            workers: r.workers,
            base: base.as_ref(),
            o: &o,
        };
        match engine::render(&job)? {
            Ok(mut v) => {
                v["revision"] = json!(rev);
                v["video"] = sel.json(&p);
                if !sel.warnings.is_empty() {
                    v["warnings"] = json!(sel.warnings);
                }
                engine.report(&mut v);
                add_render_warnings(&mut v, &p, project, None, &out, emit.as_ref())?;
                return Ok(v);
            }
            Err(miss) => engine.give_up(&miss.of_project(&p, project), emit.as_ref())?,
        }
    }
    // external renders (Blender) of the snapshot's manifest; part of the Env and of every scene key
    let (env, renders) = blender::project_env(&lock_path(cli_lock)?, &p, project, o.render_quality, true, None)?;
    let preset = encode::OutputPreset::from_project(&p.output, &o.preset, p.fps_int())?;
    // --start/--end: the timeline frames of the range (rounded to the nearest frame); its own default output name
    if ranged {
        o.range = Some(time_range(&p, split.start, split.end)?);
    }
    let out = match out {
        Some(o) => o.to_path_buf(),
        None => {
            let stem: std::borrow::Cow<str> = match o.range {
                Some((a, b)) => format!("{}-{}s-{}s", p.name, secs(a, &p), secs(b, &p)).into(),
                None => p.name.as_str().into(),
            };
            sel.out_file(project, &stem, &format!(".{}", preset.container()))?
        }
    };
    // audio tracks only (no video track, no captions): the pictures take the scene pipeline at every quality (png too:
    // no per-frame composite), and the timeline's audio is mixed as a hybrid render mixes it
    // the capture is decided here from the project alone: transparent output is png, footage tracks are the hybrid path
    // (png layers), else what was asked for. Whatever differs from the request is reported
    let requested = o.capture.clone();
    let choice = render_path::decide(&requested, p.background == "transparent", p.is_hybrid() && !hybrid::scene_pictures(&p));
    let static_warning = render_path::warning(&requested, &choice);
    if let Some(w) = &static_warning {
        o.capture = choice.capture;
        warn_stderr(w, emit.as_ref());
    }
    let audio_only = p.is_hybrid() && hybrid::audio_only(&p);
    // high (JPEG screenshots) of the same timeline: the scene pipeline renders the pictures (transitions blended
    // there) and libass burns the captions into the joined render (export, `captions::burn_filter`)
    let shot_captioned = burns_captions(&o.capture, !p.captions.is_empty(), hybrid::scene_pictures(&p));
    if audio_only || shot_captioned {
        o.timeline_audio = true;
    }
    // --fast without --encoder takes the first hardware encoder that works here, and libx264 without a word when none does
    let choice = r.encoder.as_deref().unwrap_or(if r.fast { "auto" } else { "libx264" });
    let (hw, fallback) = encode::pick_encoder(choice, &preset)?;
    let fallback = fallback.filter(|_| r.encoder.is_some());
    let encoder = hw.as_ref().map_or("libx264", |h| h.codec);
    o.hw = hw;
    let encoder_report = |v: &mut Value| {
        v["encoder"] = json!(encoder);
        v["fast"] = json!(r.fast);
        if let Some(why) = &fallback {
            let mut ws = v["warnings"].as_array().cloned().unwrap_or_default();
            ws.push(json!({ "code": "W_ENCODER_FALLBACK", "message": format!("--encoder {choice}: {why}; encoded with libx264") }));
            v["warnings"] = json!(ws);
        }
        engine.report(v);
    };
    if o.range.is_some() && ((p.is_hybrid() && !audio_only) || shot_captioned) {
        bail!(
            "E_RANGE_UNSUPPORTED: --start/--end render Chromium scenes with audio (the audio list or audio tracks); this project has video tracks or captions. Render it whole"
        );
    }
    // native-media timelines render through hybrid::export (its own per-unit progress lines on stderr), captions
    // over scenes alone burn into the scene pipeline's render instead
    if p.is_hybrid() && !audio_only && !shot_captioned {
        let rep = hybrid::export(&p, project, &env, &out, &o, emit.is_some())?;
        let mut v = serde_json::to_value(&rep)?;
        v["revision"] = json!(rev);
        v["video"] = sel.json(&p);
        // fast: the windows take the draft x264 preset (high keeps the project's x264 preset)
        v["execution"]["capture"] = json!({ "mode": o.capture, "requested": o.capture_requested, "quality": quality_label(quality, &o),
            "defaulted": defaulted, "scenes": capture_by_scene(&p, &o.capture) });
        encoder_report(&mut v);
        if let Some(w) = static_warning {
            let mut ws = v["warnings"].as_array().cloned().unwrap_or_default();
            ws.push(w);
            v["warnings"] = json!(ws);
        }
        add_render_warnings(&mut v, &p, project, base.as_ref(), &out, emit.as_ref())?;
        return Ok(v);
    }
    let rep = export::export(&p, project, &env, &out, &o)?;
    let mut v = serde_json::to_value(&rep)?;
    v["revision"] = json!(rev);
    v["video"] = sel.json(&p);
    v["execution"]["capture"]["requested"] = json!(o.capture_requested);
    v["execution"]["capture"]["quality"] = json!(quality_label(quality, &o));
    v["execution"]["capture"]["defaulted"] = json!(defaulted);
    if audio_only {
        v["execution"]["timeline"] = json!("audio tracks only: pictures through the scene pipeline, audio mixed from the timeline");
    } else if shot_captioned {
        v["execution"]["timeline"] = json!(
            "audio tracks and captions: pictures through the scene pipeline (JPEG pipe), captions burned in by libass, audio mixed from the timeline"
        );
    }
    encoder_report(&mut v);
    if let Some(w) = static_warning {
        let mut ws = v["warnings"].as_array().cloned().unwrap_or_default();
        ws.push(w);
        v["warnings"] = json!(ws);
    }
    if !renders.is_empty() {
        v["renders"] = json!(renders);
    }
    add_render_warnings(&mut v, &p, project, base.as_ref(), &out, emit.as_ref())?;
    if !sel.warnings.is_empty() {
        let mut ws = v["warnings"].as_array().cloned().unwrap_or_default();
        ws.extend(sel.warnings.iter().cloned());
        v["warnings"] = json!(ws);
    }
    Ok(v)
}

/// Timeline frames `[a, b)` of `--start S --end E` (seconds; `--start` defaults to 0, `--end` to the end), each rounded to
/// the nearest frame.
pub(crate) fn time_range(p: &project::Project, start: Option<f64>, end: Option<f64>) -> Result<(u32, u32)> {
    let total = p.total_frames();
    let fps = p.fps.as_f64().max(1.0);
    let s = start.unwrap_or(0.0);
    let e = end.unwrap_or(total as f64 / fps);
    anyhow::ensure!(
        s.is_finite() && e.is_finite() && s >= 0.0 && e >= 0.0,
        "E_RANGE: --start and --end are seconds from the start of the video (0 or more)"
    );
    let (a, b) = ((s * fps).round() as u64, ((e * fps).round() as u64).min(total));
    anyhow::ensure!(
        a < b,
        "E_RANGE: --start {s} --end {e} hold no frame of the video ({} s, {total} frames at {fps} fps): --start must be before --end and the end",
        total as f64 / fps
    );
    Ok((a as u32, b as u32))
}

/// Timeline frame `f` as seconds for a file name (`12`, `12.5`).
fn secs(f: u32, p: &project::Project) -> String {
    let s = format!("{:.3}", f as f64 / p.fps.as_f64().max(1.0));
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// `mosio render --plan` and `mosio render --part N --plan FILE`. Neither records a revision: a part is a piece of one
/// render of the working tree, and the plan's content hash names exactly what it was made from.
pub(crate) fn split_cmd(
    cli_lock: Option<&Path>,
    project: &Path,
    out: Option<&Path>,
    video: Option<&str>,
    o: &export::Opts,
    split: &SplitArgs,
) -> Result<Value> {
    let (p, sel) = videos::load(project, video)?;
    anyhow::ensure!(
        !p.is_hybrid() && p.renders.is_empty(),
        "E_SPLIT_UNSUPPORTED: split render covers Chromium scene projects without external render artifacts (Blender) or native media"
    );
    anyhow::ensure!(o.render_quality == blender::Quality::Final, "E_SPLIT_ARGS: split render uses final quality");
    let mut o = o.clone();
    o.last_render = sel.state_path();
    let (env, _) = blender::project_env(&lock_path(cli_lock)?, &p, project, o.render_quality, false, None)?;
    match split.part {
        None => {
            anyhow::ensure!(split.plan.is_some(), "E_SPLIT_ARGS: --parts and --max-frames need --plan");
            let pm = o.preset.clone();
            // the plan never depends on the cache: a part on a cold machine must see the same units
            let use_cache = !o.no_cache;
            o.no_cache = true;
            let plan = export::plan(&p, project, &env, None, &o)?;
            // the parts capture the way the plan was made: JPEG at master and fast, png at lossless
            let capture = if o.capture.starts_with("jpeg:") { o.capture.clone() } else { "png".to_string() };
            // a cache is consulted only when one is named: the plan of a project never silently depends on a local cache
            let cached: Option<std::collections::HashSet<String>> = match &split.cache_dir {
                Some(dir) if use_cache => {
                    let c = cache::Cache::open(dir)?;
                    Some(plan.segments.iter().filter(|s| c.get(&s.key).is_some()).map(|s| s.key.clone()).collect())
                }
                _ => None,
            };
            let req = parts::PlanReq {
                cached: cached.as_ref(),
                ffmpeg: &env.ffmpeg_build_id,
                video: &sel.id,
                preset_name: &pm,
                parts: split.parts,
                // MOSIO_CHUNK_FRAMES set: a part holds one chunk (scenes shorter than a chunk are grouped up to its length)
                max_frames: split.max_frames.or_else(|| {
                    let auto = std::env::var("MOSIO_CHUNK_FRAMES").is_ok_and(|v| !matches!(v.trim(), "" | "0"));
                    let longest = plan.segments.iter().filter(|s| s.id.contains('#')).map(|s| s.frames).max();
                    if auto && split.parts.is_none() { longest } else { None }
                }),
                capture: &capture,
                capture_requested: &o.capture_requested,
            };
            let file = parts::make_plan(&plan, &p, project, &req)?;
            let path = out
                .map(Path::to_path_buf)
                .or_else(|| split.plan.clone().flatten())
                .map_or_else(|| sel.out_file(project, &p.name, ".plan.json"), Ok)?;
            if let Some(parent) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
                std::fs::create_dir_all(parent).with_context(|| format!("E_OUTPUT: cannot create {}", parent.display()))?;
            }
            std::fs::write(&path, serde_json::to_vec_pretty(&file)?)
                .with_context(|| format!("E_OUTPUT: cannot write {}", path.display()))?;
            let mut v = serde_json::to_value(&file)?;
            v["ok"] = json!(true);
            // one part is a render the caller does better as a single `mosio render` on one instance: plan, part and
            // assemble would each pay an instance start for nothing
            v["recommend"] = json!(if file.parts.len() <= 1 { "single" } else { "split" });
            v["plan_path"] = json!(path);
            v["video"] = sel.json(&p);
            // the audio track's cache key: a shared cache (the Cloud Run entrypoint) carries the mix with the segments
            v["audio_key"] = json!(export::audio_key(&p, project, &env, &plan)?);
            Ok(v)
        }
        Some(n) => {
            anyhow::ensure!(
                split.parts.is_none() && split.max_frames.is_none(),
                "E_SPLIT_ARGS: --parts and --max-frames are for --plan; a part takes its range from the plan"
            );
            let plan_path = split.plan.clone().flatten().context("E_SPLIT_ARGS: --part N needs the plan: --plan FILE")?;
            let file = parts::read_plan(&plan_path)?;
            anyhow::ensure!(
                n < file.parts.len(),
                "E_SPLIT_ARGS: --part {n} is out of range: the plan has {} parts (0..{})",
                file.parts.len(),
                file.parts.len()
            );
            anyhow::ensure!(
                file.preset_name == o.preset,
                "E_SPLIT_MISMATCH: the plan was made for preset '{}', this render asks for '{}'",
                file.preset_name,
                o.preset
            );
            let out =
                out.map_or_else(|| sel.out_file(project, &p.name, &format!(".part{n}.{}", file.container)), |o| Ok(o.to_path_buf()))?;
            o.cache_dir = split.cache_dir.clone();
            // the plan decides how its parts capture
            o.capture = file.capture.clone();
            o.capture_requested = if file.capture_requested.is_empty() { file.capture.clone() } else { file.capture_requested.clone() };
            let sel_part = parts::PartSel { file, index: n };
            let rep = export::export_scoped(&p, project, &env, &out, &o, Some(&sel_part))?;
            let meta = parts::write_meta(&sel_part.file, n, &out)?;
            let mut v = serde_json::to_value(&rep)?;
            v["part"] = serde_json::to_value(&meta)?;
            v["video"] = sel.json(&p);
            Ok(v)
        }
    }
}

/// Warnings a render reports (and streams as `warning` events): fields this engine ignored (a newer format minor
/// version; anything that changes output must come with a `requires` entry, so this is the only notice) and edits
/// made while rendering (compared with the rendered revision's tree, C-04 v2). The render's own output (`out`, its
/// `.frames.json` and `.trace.json`) is not an edit, even when it is written inside the project.
pub(crate) fn add_render_warnings(
    v: &mut Value,
    p: &project::Project,
    project: &Path,
    base: Option<&BTreeMap<String, String>>,
    out: &Path,
    emit: Option<&export::Progress>,
) -> Result<()> {
    // warnings the render already reported (an encoder fallback) come first and are kept
    let mut ws: Vec<Value> = v["warnings"].as_array().cloned().unwrap_or_default();
    ws.extend(p.unknown_fields.keys().map(|k| {
        json!({ "code": "W_UNKNOWN_FIELD",
            "message": format!("mosio.json field '{k}' is not known to this engine and was ignored (written by a newer mosio?)"),
            "fix": "upgrade mosio if the field changes the output" })
    }));
    // a GPU profile that could not be pointed at the wanted adapter says so
    if let Some(w) = v["execution"]["renderer"]["gpu_adapter"]["warning"].as_str() {
        ws.push(json!({ "code": "W_GPU_NOT_SELECTED", "message": w.trim_start_matches("W_GPU_NOT_SELECTED: "),
            "fix": "see `mosio caps` (chromium[\"webgl-gpu\"].tried); MOSIO_GPU or renderer.adapter picks another adapter" }));
    }
    // Chromium ran without its sandbox (auto mode fell back)
    ws.extend(crate::sandbox::warning());
    // <audio> in a scene that mosio.json does not mix: the render has no sound from it
    ws.extend(
        crate::scene_audio::unmixed_issues(p, project).into_iter().map(|i| json!({ "code": i.code, "message": i.message, "fix": i.fix })),
    );
    // text drawn with another font than it asked for; canary frames accepted within tolerance (GPU profiles)
    ws.extend(crate::font_probe::take().into_iter().chain(crate::canary::warnings(&v["execution"]["determinism"])));
    if let Some(base) = base
        && changed_besides(project, base, &own_outputs(out))?
    {
        ws.push(json!({ "code": "W_TREE_CHANGED_DURING_RENDER",
            "message": "the project changed while rendering; the output is the reported revision, later edits are not in it",
            "fix": "render again to include them" }));
    }
    if let Some(e) = emit {
        for w in &ws {
            (e.0)(json!({ "event": "warning", "code": w["code"], "message": w["message"] }));
        }
    }
    if !ws.is_empty() {
        v["warnings"] = json!(ws);
    }
    Ok(())
}

pub(crate) fn print<T: Serialize>(v: &T) -> Result<()> {
    let text = serde_json::to_string_pretty(v)?;
    match sink() {
        Some(s) => s(false, &text),
        None => {
            use std::io::Write;
            let mut out = std::io::stdout().lock();
            // a reader that went away (`mosio whoami | head -1`) is not a failure of the command, and never a panic
            if let Err(e) = writeln!(out, "{text}").and_then(|()| out.flush())
                && e.kind() != std::io::ErrorKind::BrokenPipe
            {
                return Err(e.into());
            }
        }
    }
    Ok(())
}

/// Where [`print`] (stdout, `false`) and progress lines (stderr, `true`) go instead of this process's own streams:
/// the connection of the client a render daemon serves (`daemon.rs`). One line or document per call.
pub(crate) type Sink = std::sync::Arc<dyn Fn(bool, &str) + Send + Sync>;

static SINK: std::sync::Mutex<Option<Sink>> = std::sync::Mutex::new(None);

pub(crate) fn set_sink(s: Option<Sink>) {
    *SINK.lock_or_recover() = s;
}

fn sink() -> Option<Sink> {
    SINK.lock_or_recover().clone()
}

/// One line on stderr, or to the client of a render daemon; a closed stderr is ignored.
pub(crate) fn stderr_line(line: &str) {
    use std::io::Write;
    match sink() {
        Some(s) => s(true, line),
        None => {
            let _ = writeln!(std::io::stderr().lock(), "{line}");
        }
    }
}

pub(crate) fn lock_path(cli_lock: Option<&Path>) -> Result<PathBuf> {
    match cli_lock.map(Path::to_path_buf).or_else(|| std::env::var_os("MOSIO_LOCK").map(PathBuf::from)) {
        Some(p) => Ok(p),
        None => doctor::find_lock(None),
    }
}

/// The quality a render without $MOSIO_QUALITY defaults to: high (JPEG q95) on every platform, GPU or not, and in the
/// cloud worker.
pub(crate) const PLATFORM_DEFAULT_QUALITY: &str = "high";

/// The quality of a `mosio render` that names neither --quality nor --capture: $MOSIO_QUALITY (old names accepted),
/// else [`PLATFORM_DEFAULT_QUALITY`].
pub(crate) fn render_quality_default() -> Result<&'static str> {
    match std::env::var("MOSIO_QUALITY").ok().filter(|v| !v.is_empty()).as_deref() {
        None => Ok(PLATFORM_DEFAULT_QUALITY),
        Some(q) => Quality::parse(q).map(Quality::name),
    }
}

pub(crate) fn opts(r: &RenderArgs, no_cache: bool, canary: bool) -> Result<export::Opts> {
    let mut delays = HashMap::new();
    for d in &r.delays {
        let (p, ms) = d.split_once('=').context("--delay expects PATH=MS")?;
        delays.insert(p.to_string(), ms.parse()?);
    }
    // --capture wins over --quality; neither: png here (stills, frames, previews), `mosio render` applies its default
    // quality itself (`render_quality_default`)
    let capture = match (&r.capture, r.quality.as_deref()) {
        (Some(c), _) if matches!(c.as_str(), "canvas" | "canvas:match" | "auto") => {
            bail!(
                "E_CAPTURE_MODE: canvas capture is experimental and lives on the canvas-experimental branch; use --capture png or jpeg:1..100, or --quality high|fast"
            )
        }
        (Some(c), _) => c.clone(),
        (None, Some(q)) => capture_of_quality(q)?.into(),
        (None, None) => "png".into(),
    };
    if capture != "png" && !capture.strip_prefix("jpeg:").and_then(|q| q.parse::<u32>().ok()).is_some_and(|q| (1..=100).contains(&q)) {
        bail!("E_CAPTURE_MODE: --capture must be png or jpeg:1..100");
    }
    Ok(export::Opts {
        render_quality: blender::Quality::parse(&r.render_quality)?,
        preset: r.preset.clone(),
        hw: None,
        fast: r.fast,
        workers: r.workers,
        timeout_ms: r.timeout_ms,
        canary,
        delays,
        cache_dir: None,
        no_cache,
        fresh: false,
        capture_requested: match (r.capture.as_deref(), r.quality.as_deref()) {
            (None, Some("fast" | "small")) => "fast".into(),
            (None, Some("high" | "master")) => "high".into(),
            _ => capture.clone(),
        },
        capture,
        progress: None,
        cancel: lifecycle::global().clone(),
        last_render: ".mosio/last-render.json".into(),
        timeline_audio: false,
        direct_seek: false,
        range: None,
        scene_keys: BTreeMap::new(),
    })
}

pub(crate) fn load(project: &Path) -> Result<project::Project> {
    project::Project::load_checked(project)
}

pub(crate) fn pick_scene<'a>(p: &'a project::Project, scene: Option<&str>) -> Result<&'a project::Scene> {
    match scene {
        Some(id) => p.scenes.iter().find(|s| s.id == id).with_context(|| format!("E_UNKNOWN_SCENE: {id}")),
        None if p.scenes.len() == 1 => Ok(&p.scenes[0]),
        None => bail!("E_SCENE_REQUIRED: the project has several scenes; pass --scene"),
    }
}

/// `mosio scene times`: load each scene once at frame 0 (the render's own `_ready` barrier) and report the time points
/// its runtime declared. Deterministic: scene code runs on the virtual clock with the seeded RNG.
pub(crate) fn scene_times_cmd(lock: &Path, project: &Path, scene: Option<&str>, r: &RenderArgs) -> Result<Value> {
    // the token is read before anything else, and checked again at the end: the report and its tree belong together
    let tree = revision::tree_token(project)?;
    let p = load(project)?;
    let scenes: Vec<&project::Scene> = match scene {
        Some(id) => vec![pick_scene(&p, Some(id))?],
        None => p.scenes.iter().collect(),
    };
    let ids: Vec<String> = scenes.iter().map(|s| s.id.clone()).collect();
    let o = opts(r, true, false)?;
    // cached render artifacts only: listing labels never starts an external (Blender) render
    let (env, renders) = blender::project_env(lock, &p, project, o.render_quality, false, Some(ids.as_slice()))?;
    let missing: Vec<&str> = renders.iter().filter(|st| st.status != "hit").map(|st| st.id.as_str()).collect();
    let server = server::AssetServer::start(project, &env.lib_dir, o.delays, &env.renders)?;
    let b = cdp::Browser::launch(&env.chrome, &env.extra_flags)?;
    let mut out = Vec::new();
    for s in scenes {
        let deps = compile::scene_deps(&p, project, s)?;
        if let Some(rid) = deps.renders.iter().find(|r| missing.contains(&r.as_str())) {
            out.push(timing::incomplete_report(&p, &s.id, &format!("render '{rid}' has no cached frames yet (run mosio render first)")));
            continue;
        }
        let ctx = render::SceneCtx::new(&p, s, &deps, 1.0, o.timeout_ms, &o.capture);
        let sp = render::ScenePage::open(&b, &server.origin, ctx)?;
        let at_load = sp.eval("window.__mosio._timePoints()")?;
        // cheap probe for points declared in seek code: two absolute seeks without capture, then read again
        let (mid, last) = (s.frames / 2, s.frames.saturating_sub(1));
        let probed = sp.eval(&format!(
            "window.__mosio._seek({mid}).then(() => window.__mosio._seek({last})).then(() => window.__mosio._timePoints(), () => window.__mosio._timePoints())"
        ));
        sp.close();
        let mut reported = at_load;
        if let Ok(v) = probed {
            reported["late"] = v["late"].clone();
            reported["unknown"] = v["unknown"].clone();
        }
        out.push(timing::scene_report(&p, &s.id, &reported));
    }
    anyhow::ensure!(
        revision::tree_token(project)? == tree,
        "E_TREE_CHANGED: the project changed while its scenes were loading; read the times again"
    );
    let complete = out.iter().all(|r| r["complete"] == true);
    Ok(json!({ "ok": true, "schema": "mosio.scene-times/1", "tree": tree, "complete": complete, "scenes": out }))
}

/// Frame-level test surface: frames in any order across independent browsers.
pub(crate) fn frames_cmd(lock: &Path, a: &FramesArgs) -> Result<Value> {
    let FramesArgs { project, scene, frames, order, pages, png_dir, direct, out, v, r } = a;
    let pages = *pages;
    let (p, sel) = videos::load(project, v.video.as_deref())?;
    let s = pick_scene(&p, scene.as_deref())?;
    let o0 = opts(r, true, false)?;
    let (env, _) = blender::project_env(lock, &p, project, o0.render_quality, true, Some(std::slice::from_ref(&s.id)))?;
    let deps = compile::scene_deps(&p, project, s)?;
    let o = opts(r, true, false)?;
    let ctx = render::SceneCtx::new(&p, s, &deps, 1.0, o.timeout_ms, &o.capture);
    let mut list = parse_frames(frames, s.frames)?;
    if order == "random" {
        let mut x: u64 = 0x9E3779B97F4A7C15 ^ list.len() as u64;
        for i in (1..list.len()).rev() {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            list.swap(i, (x % (i as u64 + 1)) as usize);
        }
    }
    let server = server::AssetServer::start(project, &env.lib_dir, o.delays, &env.renders)?;
    if let Some(d) = png_dir {
        std::fs::create_dir_all(d)?;
    }
    let t0 = std::time::Instant::now();
    let pages = pages.max(1).min(list.len().max(1));
    let chunks: Vec<Vec<u32>> = (0..pages).map(|k| list.iter().copied().skip(k).step_by(pages).collect()).collect();
    let results: Vec<Result<PageResult>> = std::thread::scope(|sc| {
        #[expect(
            clippy::needless_collect,
            reason = "collecting spawns every worker before the first join; a lazy iterator would run them one after another"
        )]
        let hs: Vec<_> = chunks
            .iter()
            .map(|chunk| {
                let (env, ctx, origin) = (&env, ctx.clone(), server.origin.clone());
                sc.spawn(move || -> Result<PageResult> {
                    let b = cdp::Browser::launch(&env.chrome, &env.extra_flags)?;
                    let mut sp = render::ScenePage::open(&b, &origin, ctx)?;
                    sp.replay_progress();
                    if *direct || s.seek_direct() {
                        sp.direct_seek();
                    }
                    let mut out = Vec::new();
                    for &f in chunk {
                        let fr = sp.frame(f)?;
                        if let Some(d) = png_dir {
                            std::fs::write(d.join(format!("{}-{f:05}.png", sp.ctx.id)), &fr.png)?;
                        }
                        out.push((f, blake3::hash(&fr.rgba).to_hex().to_string()));
                    }
                    let (t, st, d) = (sp.times.clone(), sp.stateful, sp.seeks_directly());
                    sp.close();
                    Ok((out, t, st, d))
                })
            })
            .collect();
        hs.into_iter().map(|h| h.join().unwrap_or_else(|_| Err(anyhow::anyhow!("E_PANIC: a frame worker panicked")))).collect()
    });
    let mut by_frame = std::collections::BTreeMap::new();
    let mut times = render::StageTimes::default();
    let mut stateful = false;
    let mut direct_all = true;
    for r in results {
        let (v, t, st, d) = r?;
        times.add(&t);
        stateful |= st;
        direct_all &= d;
        by_frame.extend(v);
    }
    let m = oracle::HashManifest {
        schema: 1,
        kind: "raw-rgba".into(),
        source: format!("{}#{}", project.display(), s.id),
        width: p.width,
        height: p.height,
        frames: by_frame.values().cloned().collect(),
        audio_pcm: None,
        audio_samples: None,
    };
    if let Some(o) = out {
        std::fs::write(o, serde_json::to_vec(&m)?)?;
    }
    Ok(json!({
        "ok": true, "scene": s.id, "frames": m.frames.len(), "order": order, "pages": pages, "stateful": stateful,
        "seek": if direct_all { "direct" } else { "replay" },
        "wall_ms": t0.elapsed().as_secs_f64() * 1000.0, "stages": times, "manifest": out,
        "renderer_fingerprint": env.fingerprint, "width": p.width, "height": p.height, "video": sel.json(&p),
    }))
}

/// (frame, hash) pairs, stage times, stateful flag, and whether it still seeked directly, of one page in `frames`
pub(crate) type PageResult = (Vec<(u32, String)>, render::StageTimes, bool, bool);

/// The files a render writes: the video and its `.frames.json` and `.trace.json` next to it.
pub(crate) fn own_outputs(out: &Path) -> [PathBuf; 3] {
    [out.to_path_buf(), out.with_extension("frames.json"), out.with_extension("trace.json")]
}

/// Whether the project tree differs from `base` in any file other than `outputs` (paths anywhere; those inside the
/// project are left out of both sides).
pub(crate) fn changed_besides(project: &Path, base: &BTreeMap<String, String>, outputs: &[PathBuf]) -> Result<bool> {
    // both sides resolved by the file system (`..`, symlinks, and on Windows the case of a path typed differently
    // from the folder's: `-o C:\users\me\proj\out.mp4` for C:\Users\Me\proj), so the output is recognised however it
    // was spelled
    let resolve = |p: &Path| -> Option<PathBuf> {
        let abs = std::path::absolute(p).ok()?;
        match (abs.parent(), abs.file_name()) {
            (Some(d), Some(f)) => std::fs::canonicalize(d).ok().map(|d| d.join(f)).or(Some(abs)),
            _ => Some(abs),
        }
    };
    let root = std::fs::canonicalize(project).or_else(|_| std::path::absolute(project))?;
    let skip: Vec<String> =
        outputs.iter().filter_map(|o| resolve(o)?.strip_prefix(&root).ok().map(|r| r.to_string_lossy().replace('\\', "/"))).collect();
    let keep = |m: &BTreeMap<String, String>| {
        m.iter().filter(|(k, _)| !skip.contains(k)).map(|(k, v)| (k.clone(), v.clone())).collect::<BTreeMap<_, _>>()
    };
    Ok(keep(&revision::tree_files(project)?) != keep(base))
}

use super::render_path;
use super::render_quality::{Quality, apply_quality, capture_by_scene, capture_of_quality, quality_label};
use super::render_warn::{burns_captions, warn_stderr};

#[cfg(test)]
#[path = "render_cmds_tests.rs"]
mod own_output_tests;
