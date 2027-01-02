//! `mosio render --engine`: `mnext` (experiments/mnext), the renderer without a browser, or Chromium. mnext is a separate
//! program that refuses every page it would not draw as Chromium does. The default is `auto`: mnext where its program is
//! installed and takes the video, else Chromium.
//!
//! What mnext is not asked to do: an option of the render it cannot honour exactly, and an output preset it would not
//! encode the same way, are reasons against it like the ones it gives itself. `auto` then renders with Chromium and says
//! why (`W_ENGINE_FALLBACK`); `mnext` stops with the reasons.
//!
//! mnext runs the page's scripts in its own process, without the browser's sandbox, and reads only the files Chromium's
//! pages may read (`--reads`): where a sandbox is required, Chromium renders. It is chosen on the command line or in the environment only, never by a project.

use super::render_quality::Quality;
use super::render_warn::warn_stderr;
use super::*;
use std::collections::BTreeMap;
use std::process::{ExitStatus, Stdio};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub(crate) enum Engine {
    /// headless Chromium
    Chromium,
    /// mnext, or an error with its reasons
    Mnext,
    /// mnext when it is installed and takes the video, else Chromium
    Auto,
}

/// `--engine`, else `$MOSIO_ENGINE`; `None` when neither names one: `auto`, and without the mnext program the result
/// says nothing about the engine.
fn requested(flag: Option<Engine>, env: Option<&str>) -> Result<Option<Engine>> {
    match (flag, env.filter(|v| !v.is_empty())) {
        (Some(e), _) => Ok(Some(e)),
        (None, None) => Ok(None),
        (None, Some(v)) => match <Engine as clap::ValueEnum>::from_str(v, false) {
            Ok(e) => Ok(Some(e)),
            Err(_) => bail!("E_ENGINE: $MOSIO_ENGINE must be chromium, mnext or auto, not {v:?}"),
        },
    }
}

/// The mnext program: `$MOSIO_MNEXT`, else `mnext` (`mnext.exe` on Windows) next to the mosio executable.
pub(crate) fn find_binary() -> Option<PathBuf> {
    let path = match std::env::var_os("MOSIO_MNEXT").filter(|v| !v.is_empty()) {
        Some(p) => PathBuf::from(p),
        None => beside(&std::env::current_exe().ok()?),
    };
    std::path::absolute(path).ok().filter(|p| p.is_file())
}

/// Where a package has mnext: next to the executable itself. macOS names a program by the path it was started with,
/// which is a link where install.sh or Homebrew put `mosio` on the PATH.
fn beside(exe: &Path) -> PathBuf {
    let exe = crate::platform::canonicalize(exe).unwrap_or_else(|_| exe.to_path_buf());
    exe.with_file_name(format!("mnext{}", std::env::consts::EXE_SUFFIX))
}

/// What a user sets for mnext's WebGL: where ANGLE is, on what it draws, which card, and whether it says so on stderr.
const GL_VARS: [&str; 4] = ["MNEXT_GL", "MNEXT_GL_DEVICE", "MNEXT_GL_ADAPTER", "MNEXT_GL_INFO"];

/// mnext with only the allowlisted environment (a page's scripts run in this program) and its own settings. They are
/// named here, not in `childenv`'s list, because that one also feeds Chromium and FFmpeg, which have no use for them.
pub(super) fn command(bin: &Path) -> std::process::Command {
    let mut cmd = childenv::command(bin);
    cmd.envs(GL_VARS.iter().filter_map(|k| Some((k, std::env::var_os(k)?))));
    cmd
}

/// What drew the video's WebGL, of mnext's stats per scene: one word for the video (`gpu` when any scene was drawn on a
/// card, else the first scene's that used WebGL, else `none`), and the distinct renderers (a string when there is one).
fn webgl_used(scenes: &Value) -> (Option<&str>, Option<Value>) {
    let of = |key: &'static str| scenes.as_array().into_iter().flatten().filter_map(move |s| s[key].as_str());
    let used = || of("webgl").filter(|w| *w != "none");
    let word = used().find(|w| *w == "gpu").or_else(|| used().next()).or_else(|| of("webgl").next());
    let mut names: Vec<&str> = Vec::new();
    for n in of("webgl_renderer").filter(|n| !n.is_empty()) {
        if !names.contains(&n) {
            names.push(n);
        }
    }
    let renderer = match names[..] {
        [] => None,
        [one] => Some(json!(one)),
        _ => Some(json!(names)),
    };
    (word, renderer)
}

/// Why mnext did not render: the error code of `--engine mnext`, and the reasons.
#[derive(Debug)]
pub(super) struct Miss {
    code: &'static str,
    why: Vec<String>,
    /// files the project names and does not have: Chromium may fail on them too
    missing: Vec<String>,
}

impl Miss {
    pub(super) fn refused(why: Vec<String>) -> Miss {
        Miss { code: "E_ENGINE_REFUSED", why, missing: vec![] }
    }
    fn failed(why: Vec<String>) -> Miss {
        Miss { code: "E_ENGINE_FAILED", why, missing: vec![] }
    }
    /// The same, knowing the project at `dir`.
    pub(super) fn of_project(self, p: &project::Project, dir: &Path) -> Miss {
        Miss { missing: missing_files(p, dir), ..self }
    }
    /// The first `n` reasons in one line.
    fn first(&self, n: usize) -> String {
        first(&self.why, n)
    }
    /// What to do about it. Chromium has not rendered yet, so this never says that the video is fine.
    fn fix(&self) -> String {
        if !self.missing.is_empty() {
            return format!(
                "the project does not have {}: put the files there (`mosio check` lists them); a page that needs one fails in Chromium too",
                first(&self.missing, 5)
            );
        }
        match self.code {
            "E_ENGINE_FAILED" => {
                "mnext broke off, so Chromium is tried; if it fails too, look for the cause in the project (`mosio check`)"
            }
            _ => "nothing has to change if Chromium renders the video; --engine chromium renders it without this notice",
        }
        .into()
    }
}

/// The first `n` of `list` in one line.
fn first(list: &[String], n: usize) -> String {
    let more = list.len().saturating_sub(n);
    let tail = if more > 0 { format!(" (and {more} more)") } else { String::new() };
    format!("{}{tail}", list.iter().take(n).cloned().collect::<Vec<_>>().join("; "))
}

/// The files `mosio check` reports as missing (`E_ASSET_MISSING`): declared, or read by a scene, and not there.
fn missing_files(p: &project::Project, dir: &Path) -> Vec<String> {
    let mut files: std::collections::BTreeSet<String> = p.assets.iter().chain(p.shared.iter()).cloned().collect();
    for s in &p.scenes {
        files.insert(s.src.clone());
        if let Ok(d) = compile::scene_deps(p, dir, s) {
            files.extend(d.reads);
        }
    }
    files.into_iter().filter(|f| !dir.join(f).is_file()).collect()
}

/// The engine of one render: what was asked for, and mnext's program while it is still a candidate.
pub(super) struct Choice {
    asked: Option<Engine>,
    /// mnext's program was there when the render began
    installed: bool,
    mnext: Option<PathBuf>,
    warning: Option<Value>,
}

impl Choice {
    pub(super) fn new(flag: Option<Engine>) -> Result<Choice> {
        let asked = requested(flag, std::env::var("MOSIO_ENGINE").ok().as_deref())?;
        let mnext = if asked == Some(Engine::Chromium) { None } else { find_binary() };
        anyhow::ensure!(
            asked != Some(Engine::Mnext) || mnext.is_some(),
            "E_ENGINE_MISSING: --engine mnext needs the mnext program: name it in $MOSIO_MNEXT or put it next to the mosio executable (--engine auto renders with Chromium without it)"
        );
        Ok(Choice { asked, installed: mnext.is_some(), mnext, warning: None })
    }

    /// The program to try, while mnext is a candidate.
    pub(super) fn mnext(&self) -> Option<PathBuf> {
        self.mnext.clone()
    }

    /// mnext does not render this: an error when it was asked for by name, else a warning and Chromium renders.
    pub(super) fn give_up(&mut self, miss: &Miss, emit: Option<&export::Progress>) -> Result<()> {
        if self.asked == Some(Engine::Mnext) {
            bail!("{}: mnext did not render this video: {}", miss.code, miss.first(8));
        }
        self.mnext = None;
        let mut w = json!({ "code": "W_ENGINE_FALLBACK",
            "message": format!("Chromium renders this video instead of mnext: {}", miss.first(3)),
            "fix": miss.fix(),
            "reasons": miss.why });
        if !miss.missing.is_empty() {
            w["missing_files"] = json!(miss.missing);
        }
        warn_stderr(&w, emit);
        self.warning = Some(w);
        Ok(())
    }

    /// Which engine rendered, in the result; nothing when no engine was asked for and mnext is not installed.
    pub(super) fn report(&self, v: &mut Value) {
        if self.asked.is_none() && !self.installed {
            return;
        }
        v["engine"] = json!(if self.mnext.is_some() { "mnext" } else { "chromium" });
        if let Some(w) = &self.warning {
            let mut ws = v["warnings"].as_array().cloned().unwrap_or_default();
            ws.push(w.clone());
            v["warnings"] = json!(ws);
        }
    }
}

/// The options of a render mnext cannot honour exactly. Every option `mosio render` gains must be looked at here.
pub(super) fn unsupported_options(
    r: &RenderArgs,
    split: &SplitArgs,
    progress: bool,
    quality: &str,
    out: Option<&Path>,
    sandbox_required: bool,
) -> Vec<String> {
    let RenderArgs { preset: _, encoder, fast, workers: _, timeout_ms, delays, quality: _, capture, render_quality } = r;
    // (--cache-dir and --fresh: `engine_cache`)
    let SplitArgs { plan, parts, max_frames, part, cache_dir: _, start, end } = split;
    let split_render = plan.is_some() || part.is_some() || parts.is_some() || max_frames.is_some();
    [
        (split_render, "a split render (--plan, --part)"),
        (start.is_some() || end.is_some(), "a time range (--start, --end)"),
        (progress, "--progress (mnext reports no progress)"),
        (encoder.as_deref().is_some_and(|e| e != "libx264"), "--encoder other than libx264"),
        (*fast, "--fast"),
        (capture.is_some(), "--capture (mnext takes no captures)"),
        (capture.is_none() && Quality::parse(quality).ok() != Some(Quality::High), "a quality other than high"),
        (*timeout_ms != DEFAULT_TIMEOUT_MS, "--timeout-ms"),
        (!delays.is_empty(), "--delay"),
        (render_quality != "final", "--render-quality"),
        (out.is_some_and(|o| !o.extension().is_some_and(|e| e.eq_ignore_ascii_case("mp4"))), "an output file that is not .mp4"),
        (sandbox_required, "--sandbox (mnext has none)"),
    ]
    .into_iter()
    .filter(|(on, _)| *on)
    .map(|(_, what)| format!("option: {what}"))
    .collect()
}

/// The size of the video: the project's, times the preset's `scale`. None where that is not whole and even, which H.264
/// at 4:2:0 cannot have.
pub(super) fn video_size(p: &project::Project, o: &encode::OutputPreset) -> Option<(u32, u32)> {
    let of = |n: u32| {
        let v = f64::from(n) * o.scale;
        let whole = v.round() as u32;
        (whole >= 2 && whole.is_multiple_of(2) && (v - v.round()).abs() < 1e-6).then_some(whole)
    };
    Some((of(p.width)?, of(p.height)?))
}

/// What of the output preset mnext would encode differently (it reads the codec, pixel format, crf and x264 preset).
fn unsupported_preset(p: &project::Project, o: &encode::OutputPreset) -> Vec<String> {
    let l = &o.audio.loudness;
    let normalized = l.mode == "normalize" && (l.target_lufs, l.true_peak_dbtp, l.lra_max) == (-14.0, -1.0, 11.0);
    [
        (o.codec != "h264" || o.pix_fmt != "yuv420p", format!("{} {}", o.codec, o.pix_fmt)),
        (
            video_size(p, o).is_none(),
            format!(
                "scale {} of {}x{} is {}x{} (mnext makes sizes that come out whole and even)",
                o.scale,
                p.width,
                p.height,
                f64::from(p.width) * o.scale,
                f64::from(p.height) * o.scale
            ),
        ),
        (o.gop_frames != 2 * p.fps_int(), format!("gop_frames {}", o.gop_frames)),
        (o.threads != 2, format!("threads {}", o.threads)),
        (!p.audio.is_empty() && o.audio.bitrate_kbps.is_some_and(|b| b != 192), "its audio bitrate".into()),
        (!p.audio.is_empty() && l.mode != "measure" && !normalized, "its audio loudness".into()),
    ]
    .into_iter()
    .filter(|(on, _)| *on)
    .map(|(_, what)| format!("output preset '{}': {what}", o.name))
    .collect()
}

/// One render of the project at `dir`, whose resolved manifest is `p`.
pub(super) struct Job<'a> {
    pub(super) bin: &'a Path,
    pub(super) lock: Option<&'a Path>,
    pub(super) p: &'a project::Project,
    pub(super) dir: &'a Path,
    pub(super) out: &'a Path,
    pub(super) preset: &'a encode::OutputPreset,
    pub(super) workers: Option<usize>,
    /// the files of the revision this render reports; None without one (`--no-cache`)
    pub(super) base: Option<&'a BTreeMap<String, String>>,
    /// the cache it may use (`--no-cache`, `--fresh`, `--cache-dir`), and what the keys take from the options
    pub(super) o: &'a export::Opts,
}

/// Render with mnext and publish the video. The outer error stops the render (cancelled, or the output cannot be
/// written); the inner one is a video mnext does not make, and nothing of it is left on disk.
pub(super) fn render(j: &Job) -> Result<std::result::Result<Value, Miss>> {
    let why = unsupported_preset(j.p, j.preset);
    if !why.is_empty() {
        return Ok(Err(Miss::refused(why)));
    }
    card_asked_for(j.bin, std::env::var_os("MNEXT_GL_ADAPTER").as_deref())?;
    let t0 = Instant::now();
    let parent = j.out.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
    std::fs::create_dir_all(parent).with_context(|| format!("E_OUTPUT: cannot create the output directory {}", parent.display()))?;
    // next to the output, so publishing is a rename; everything mnext writes is in it and goes with it. The name is one
    // the revision store ignores (`revision::ignored`)
    // a render that was killed with all its processes left its own there; one that still runs holds the lock of its folder
    lifecycle::sweep_stale_temp(parent);
    let work = lifecycle::TempDir::new_in(parent, lifecycle::MNEXT_PREFIX)?;
    let video = std::path::absolute(work.path())?.join("video.mp4");
    let total = j.p.total_frames();
    let cpus = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
    // mnext gives a worker 15 frames or more
    let (width, height) = video_size(j.p, j.preset).unwrap_or((j.p.width, j.p.height));
    let per_worker = export::scene_worker_mb(width, height);
    let units = usize::try_from(total / 15).unwrap_or(usize::MAX);
    // asked for, that many; else mnext finds out how many are worth starting, up to what the machine has room for
    let count = match j.workers {
        Some(n) => vec!["--workers".to_string(), n.max(1).to_string()],
        None => {
            let (most, _) = export::scene_workers(None, units, cpus, export::available_mb().map(|m| m as u64), per_worker);
            vec!["--workers".into(), "auto".into(), "--max-workers".into(), most.to_string()]
        }
    };
    // what each scene's page may read: the list Chromium's pages are held to
    let mut reads = serde_json::Map::new();
    for s in &j.p.scenes {
        let deps = compile::scene_deps(j.p, j.dir, s)?;
        let list = crate::render::allowed_reads(j.p, s, &deps).map(|a| a.into_iter().collect::<std::collections::BTreeSet<_>>());
        reads.insert(s.id.clone(), json!(list));
    }
    let reads_file = std::path::absolute(work.path())?.join("reads.json");
    std::fs::write(&reads_file, serde_json::to_vec(&reads)?).with_context(|| format!("E_OUTPUT: cannot write {}", reads_file.display()))?;
    let units = engine_cache::Units::find(j, &reads, std::path::absolute(work.path())?.join("units"))?;
    let mut cmd = command(j.bin);
    cmd.arg("project").arg(std::path::absolute(j.dir)?).arg("--out").arg(&video).arg("--reads").arg(&reads_file);
    cmd.arg("--lib").arg(lib_dir(j.lock)?).args(count);
    // (mosio.json does not have the draft that is built in)
    if j.preset.name != "default" && !j.preset.builtin_draft {
        cmd.arg("--output").arg(&j.preset.name);
    }
    if j.preset.name == encode::DRAFT {
        cmd.arg("--crf").arg(j.preset.crf.to_string()).arg("--preset").arg(&j.preset.preset);
    }
    if j.preset.scale != 1.0 {
        cmd.arg("--scale").arg(j.preset.scale.to_string());
    }
    if j.preset.audio.loudness.mode == "measure" {
        cmd.args(["--loudness", "measure"]);
    }
    if let Some(dir) = units.dir() {
        cmd.arg("--units").arg(dir);
    }
    // as long as Chromium's frame barrier would allow for every frame: only a page that never ends gets there
    let limit = Duration::from_millis(DEFAULT_TIMEOUT_MS.saturating_mul(total.max(4)));
    let done = match run(&mut cmd, limit)? {
        Ok(d) => d,
        Err(why) => return Ok(Err(Miss::failed(vec![why]))),
    };
    let mut stats = match verdict(&done, total) {
        Ok(s) => s,
        Err(m) => return Ok(Err(m)),
    };
    // (an mnext from before `--scale` leaves it out without a word)
    if j.preset.scale != 1.0 && stats["size"] != json!([width, height]) {
        return Ok(Err(Miss::failed(vec![format!("mnext made a video of another size than {width}x{height}")])));
    }
    if std::fs::metadata(&video).map_or(0, |m| m.len()) == 0 {
        return Ok(Err(Miss::failed(vec!["mnext reported a video and wrote none".into()])));
    }
    // mnext reads the working tree, the result names a revision: they must be the same files
    if let Some(base) = j.base
        && changed_besides(j.dir, base, &own_outputs(j.out))?
    {
        return Ok(Err(Miss::failed(vec!["the project changed while mnext was rendering it".into()])));
    }
    lifecycle::checkpoint(lifecycle::global(), "finalize")?;
    let staged = lifecycle::Staged::next_to(j.out)?;
    std::fs::rename(&video, staged.path()).with_context(|| format!("E_OUTPUT: cannot write {}", j.out.display()))?;
    // the frame hashes and trace of an earlier Chromium render do not describe this video
    let [_, frames, trace] = own_outputs(j.out);
    for side in [frames, trace] {
        let _ = std::fs::remove_file(side);
    }
    staged.publish_or_keep(j.out)?;
    // what was asked for with it is on mnext's stderr
    if std::env::var_os("MNEXT_GL_INFO").is_some() {
        String::from_utf8_lossy(&done.stderr).lines().for_each(stderr_line);
    }
    units.complete(&mut stats);
    // the video is done: what the next render would not find is made again then
    let t_store = Instant::now();
    if let Err(e) = units.store(j, &stats) {
        stderr_line(&format!("mosio: W_CACHE_STORE: parts of this render were not kept for the next one: {e:#}"));
    }
    let store_ms = t_store.elapsed().as_secs_f64() * 1000.0;
    let mut renderer = json!({ "engine": "mnext", "binary": j.bin, "sandbox": "none" });
    let (webgl, names) = webgl_used(&stats["scene_stats"]);
    if let Some(w) = webgl {
        renderer["webgl"] = json!(w);
    }
    if let Some(n) = names {
        renderer["webgl_renderer"] = n;
    }
    // the most any scene was drawn by (a scene drawn by one does not say so)
    let scenes = stats["scene_stats"].as_array().into_iter().flatten();
    let workers = scenes.filter_map(|s| s["workers"].as_u64()).max().unwrap_or(1);
    if let Some(o) = stats.as_object_mut() {
        o.retain(|k, _| !matches!(k.as_str(), "engine" | "rendered" | "unsupported" | "scene_stats"));
    }
    let mut v = json!({
        "ok": true, "output": j.out, "total_frames": total, "workers": workers,
        "encoder": "libx264", "fast": false,
        "execution": { "renderer": renderer, "stats": stats },
        "profile": { "wall_ms": t0.elapsed().as_secs_f64() * 1000.0, "cache_store_ms": store_ms },
    });
    units.report(j, &mut v)?;
    Ok(Ok(v))
}

/// The pinned libraries (`/_lib/`), where the Chromium render takes them from.
fn lib_dir(lock: Option<&Path>) -> Result<PathBuf> {
    let home = match std::env::var_os("MOSIO_HOME") {
        Some(h) => PathBuf::from(h),
        None => lock_path(lock)?.parent().unwrap_or(Path::new(".")).join(".mosio-home"),
    };
    Ok(std::path::absolute(home.join("lib"))?)
}

struct Done {
    status: ExitStatus,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
}

/// Run mnext to its end. It starts processes of its own (a worker per core, FFmpeg), so a cancel or the deadline ends
/// its whole process group. The inner error is a program that did not start or did not finish.
fn run(cmd: &mut std::process::Command, limit: Duration) -> Result<std::result::Result<Done, String>> {
    use std::io::Read;
    let token = lifecycle::global();
    token.check("mnext")?;
    let mut child = match lifecycle::harden(cmd).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn() {
        Ok(c) => c,
        Err(e) => return Ok(Err(format!("mnext did not start: {e}"))),
    };
    let mut so = child.stdout.take().context("stdout")?;
    let mut se = child.stderr.take().context("stderr")?;
    let ho = std::thread::spawn(move || {
        let mut b = Vec::new();
        let _ = so.read_to_end(&mut b);
        b
    });
    let he = std::thread::spawn(move || {
        let mut b = Vec::new();
        let _ = se.read_to_end(&mut b);
        b
    });
    let t0 = Instant::now();
    let status = loop {
        if let Some(st) = child.try_wait()? {
            break st;
        }
        let cancelled = token.is_cancelled();
        if cancelled || t0.elapsed() > limit {
            // not reaped yet, so the pid is still this child's
            crate::platform::kill_group(child.id());
            let _ = child.wait();
            let _ = (ho.join(), he.join());
            anyhow::ensure!(!cancelled, "E_CANCELLED: cancelled while running mnext");
            return Ok(Err(format!("mnext did not finish within {} s", limit.as_secs())));
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    let stdout = ho.join().map_err(|_| anyhow::anyhow!("E_PANIC: mnext stdout reader"))?;
    let stderr = he.join().map_err(|_| anyhow::anyhow!("E_PANIC: mnext stderr reader"))?;
    Ok(Ok(Done { status, stdout, stderr }))
}

/// What mnext would draw WebGL with (`mnext gl-info`: one JSON line), or why it did not say. An older mnext has no such
/// command and stops with an error.
pub(crate) fn gl_info(bin: &Path, limit: Duration) -> std::result::Result<Value, String> {
    let done = run(command(bin).arg("gl-info"), limit).map_err(|e| format!("{e:#}"))??;
    if !done.status.success() {
        return Err(format!("mnext gl-info stopped with {} (an older mnext has no such command)", done.status));
    }
    let out = String::from_utf8_lossy(&done.stdout);
    let info = out.lines().rev().filter_map(|l| serde_json::from_str::<Value>(l).ok()).find(|v| v["webgl"].is_string());
    info.ok_or_else(|| "mnext gl-info gave no answer (an older mnext has no such command)".into())
}

/// A card asked for by name (`MNEXT_GL_ADAPTER`) is used or the render stops: Chromium would draw on another one.
fn card_asked_for(bin: &Path, asked: Option<&std::ffi::OsStr>) -> Result<()> {
    if asked.is_none_or(|v| v.is_empty()) {
        return Ok(());
    }
    match gl_info(bin, Duration::from_secs(5)) {
        Ok(v) => match v["error"].as_str() {
            Some(e) => bail!("E_GL_ADAPTER: {e} (unset MNEXT_GL_ADAPTER to render on the card the system gives)"),
            None => Ok(()),
        },
        Err(e) => bail!("E_GL_ADAPTER: MNEXT_GL_ADAPTER is set and mnext did not say which card it would use: {e}"),
    }
}

/// mnext's report when it rendered all `frames`, else why not: exit code 3 is a page it refuses, anything else a failure.
fn verdict(d: &Done, frames: u64) -> std::result::Result<Value, Miss> {
    let report: Value = String::from_utf8_lossy(&d.stdout).lines().rev().find_map(|l| serde_json::from_str(l).ok()).unwrap_or(Value::Null);
    if d.status.success() && report["rendered"] == true && report["frames"] == frames {
        return Ok(report);
    }
    let why: Vec<String> = report["unsupported"].as_array().into_iter().flatten().filter_map(|u| u.as_str().map(String::from)).collect();
    if d.status.code() == Some(3) && !why.is_empty() {
        return Err(Miss::refused(why));
    }
    let err = String::from_utf8_lossy(&d.stderr);
    let last = err.lines().rev().map(str::trim).find(|l| !l.is_empty()).unwrap_or("no message");
    let what = if d.status.success() { "mnext did not report a whole video".into() } else { format!("mnext stopped with {}", d.status) };
    Err(Miss::failed(vec![format!("{what}: {last}")]))
}

#[cfg(test)]
#[path = "engine_tests.rs"]
mod tests;
