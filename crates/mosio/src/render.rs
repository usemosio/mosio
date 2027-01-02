//! Chromium frame source: one scene document per page, absolute seek driven only by
//! the frame number, frame-ready barrier, lossless PNG capture decoded to raw RGBA.
//! Scenes whose code depends on the clock/rAF/timers/RNG after load ("stateful") are always rendered
//! as one sequential run from frame 0 on a page, replaying skipped frames, so their output never
//! depends on the order frames were requested in.

use crate::cdp::{Browser, Page, Policy};
use crate::compile::SceneDeps;
use crate::project::{Project, Scene};
use anyhow::{Context, Result, anyhow, bail};
use base64::Engine;
use serde::Serialize;
use serde_json::json;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const RUNTIME_JS: &str = include_str!("runtime.js");

/// Everything about the renderer that changes pixels; part of every cache key.
pub fn renderer_fingerprint(chrome_version: &str, chrome_sha: &str) -> String {
    let flags = crate::cdp::BASE_FLAGS.join(" ");
    let libs: String = crate::server::EMBEDDED_LIBS.iter().map(|(p, b)| format!("{p}={}\n", blake3::hash(b.as_bytes()))).collect();
    let h = blake3::hash(format!("{chrome_version}\n{chrome_sha}\n{flags}\n{RUNTIME_JS}\ncapture=png-beginframe\n{libs}").as_bytes());
    h.to_hex()[..16].to_string()
}

#[derive(Clone, Debug)]
pub struct SceneCtx {
    pub id: String,
    pub src: String,
    pub fps: u32,
    pub width: u32,
    pub height: u32,
    pub dsf: f64,
    pub transparent: bool,
    pub seed: u32,
    pub allowed: Option<HashSet<String>>,
    pub timeout_ms: u64,
    /// "png" (lossless reference) or "jpeg:Q" (explicit, lossy)
    pub capture: String,
    /// render artifacts shown by this scene: id -> frame count (served at /_render/<id>/NNNNNN.png)
    pub renders: BTreeMap<String, u32>,
    /// the renderer profile promises a hardware GPU: mosio-three fails if WebGL reports a software rasteriser
    pub gpu: bool,
    /// the params this scene sees (`__mosio.params`)
    pub params: BTreeMap<String, serde_json::Value>,
    /// this scene's named time point overrides (`timing.json`; `__mosio.at`)
    pub timing: crate::timing::SceneTimes,
    /// `MOSIO_SLICE_SEEK=direct` (opt-in, screenshot capture): a page that starts a slice or a chunk in the middle seeks
    /// straight to its first frame instead of replaying the frames before it. Faster, and visually the same (SSIM >= 0.9997
    /// on the HyperFrames bench), but not bit-exact: Chromium's raster scale depends on the frames a page drew before.
    pub direct: bool,
}

/// `window.__MOSIO_CFG` of a scene page. The bridge's preview origin builds the same `timing` from the same file.
pub fn page_cfg(c: &SceneCtx) -> serde_json::Value {
    json!({ "fps": c.fps, "seed": c.seed, "timeoutMs": c.timeout_ms, "renders": c.renders, "gpu": c.gpu, "params": c.params,
        "timing": c.timing })
}

pub fn scene_seed(project_seed: u64, scene_id: &str) -> u32 {
    let h = blake3::hash(format!("{project_seed}/{scene_id}").as_bytes());
    u32::from_le_bytes(h.as_bytes()[..4].try_into().unwrap())
}

/// The paths a scene's page may read, as its asset origin names them (one ending in `/` is a folder); `None` when the
/// scan could not follow the page, and every file of the project is readable. Both engines are held to this list.
pub fn allowed_reads(p: &Project, s: &Scene, deps: &SceneDeps) -> Option<HashSet<String>> {
    if deps.opaque() {
        return None;
    }
    // every read the scan found that the project holds, declared or not (an undeclared one is a warning, not a refusal)
    let mut a: HashSet<String> = deps.reads.iter().filter(|r| !deps.missing.contains(*r)).map(|r| format!("/{r}")).collect();
    a.insert(format!("/{}", s.src));
    // the engine's own scene primitives are served to every scene
    a.insert(format!("/_lib/{}/", crate::server::BUILTIN_LIB));
    for l in &deps.libraries {
        if p.libraries.contains(l) {
            a.insert(format!("/_lib/{l}/"));
        }
    }
    for r in &deps.renders {
        a.insert(format!("/_render/{r}/"));
    }
    // files named by file-typed params and by `reads.files` are fetched by computed URLs
    for f in p.scene_param_files(s).into_iter().chain(s.reads.iter().flat_map(|r| r.files.iter().flatten().cloned())) {
        a.insert(format!("/{f}"));
    }
    Some(a)
}

impl SceneCtx {
    pub fn new(p: &Project, s: &Scene, deps: &SceneDeps, dsf: f64, timeout_ms: u64, capture: &str) -> SceneCtx {
        let allowed = allowed_reads(p, s, deps);
        let renders = p.renders.iter().filter(|r| deps.renders.contains(&r.id)).map(|r| (r.id.clone(), r.frames)).collect();
        SceneCtx {
            id: s.id.clone(),
            src: s.src.clone(),
            fps: p.fps_int(),
            width: p.width,
            height: p.height,
            dsf,
            transparent: p.background == "transparent",
            seed: scene_seed(p.seed, &s.id),
            allowed,
            timeout_ms,
            // a transparent page needs alpha: a JPEG has none
            capture: if p.background == "transparent" && capture.starts_with("jpeg:") { "png".into() } else { capture.to_string() },
            renders,
            gpu: gpu_profile(p),
            params: p.scene_params(s),
            timing: p.timing.get(&s.id).cloned().unwrap_or_default(),
            direct: std::env::var("MOSIO_SLICE_SEEK").is_ok_and(|v| v == "direct"),
        }
    }

    /// Pixel size of a captured frame: what Chromium draws of the page at the device scale factor ([`device_px`]).
    pub fn out_size(&self) -> (u32, u32) {
        (device_px(self.width, self.dsf as f32), device_px(self.height, self.dsf as f32))
    }
}

/// The pixels Chromium draws for `n` CSS pixels at a device scale factor: it multiplies in single precision and rounds
/// up. 1350 at 0.5 is 675 and at 0.75 it is 1013; at 0.6 it is 811, because the `f32` nearest 0.6 is a little more.
fn device_px(n: u32, dsf: f32) -> u32 {
    (n as f32 * dsf).ceil() as u32
}

/// The device scale factor that makes Chromium draw a `width` x `height` page at `scale` times its size, and the size
/// of those frames: each side times `scale`, rounded up where that is not whole. The factor is `scale`, or the `f32`
/// next to it where single precision would carry a whole side over by a pixel (0.6 of 1350). Where there is none, what
/// is wrong, with the sizes: under half the size, which Chromium does not draw, or a side that no nearby factor gives.
pub fn device_scale(width: u32, height: u32, scale: f64) -> std::result::Result<(f64, (u32, u32)), String> {
    let exact = |n: u32| f64::from(n) * scale;
    let side = |n: u32| if (exact(n) - exact(n).round()).abs() < 1e-6 { exact(n).round() } else { exact(n).ceil() } as u32;
    let want = (side(width), side(height));
    let what = format!("scale {scale} of {width}x{height} is {}x{}", exact(width), exact(height));
    if scale.is_nan() || scale < 0.5 {
        return Err(format!("{what}: Chromium draws a page no smaller than half its size (use a scale of 0.5 or more)"));
    }
    let drawn = |f: f32| (device_px(width, f), device_px(height, f));
    let nearest = scale as f32;
    match [nearest, nearest.next_down(), nearest.next_up()].into_iter().find(|f| drawn(*f) == want) {
        Some(f) if f == nearest => Ok((scale, want)),
        Some(f) => Ok((f64::from(f), want)),
        None => {
            let (w, h) = drawn(nearest);
            Err(format!("{what}, and Chromium draws {w}x{h} at that scale (use a scale that gives whole pixels)"))
        }
    }
}

#[derive(Debug, Default, Clone, Serialize)]
pub struct StageTimes {
    pub page_load_ms: f64,
    pub seek_barrier_ms: f64,
    pub capture_ms: f64,
    pub decode_ms: f64,
    pub replayed_frames: u64,
    pub captured_frames: u64,
    /// captured frames whose image is byte-identical to the previous captured frame (decode and hash are reused)
    pub still_frames: u64,
    /// BeginFrames that returned an image / returned none (no damage), and the time each kind took
    pub shot_calls: u64,
    pub shot_ms: f64,
    pub idle_calls: u64,
    pub idle_ms: f64,
}

impl StageTimes {
    pub fn add(&mut self, o: &StageTimes) {
        self.page_load_ms += o.page_load_ms;
        self.seek_barrier_ms += o.seek_barrier_ms;
        self.capture_ms += o.capture_ms;
        self.decode_ms += o.decode_ms;
        self.replayed_frames += o.replayed_frames;
        self.captured_frames += o.captured_frames;
        self.still_frames += o.still_frames;
        self.shot_calls += o.shot_calls;
        self.shot_ms += o.shot_ms;
        self.idle_calls += o.idle_calls;
        self.idle_ms += o.idle_ms;
    }
}

/// How long the driver waits for `__mosio._ready()`: the page load and the frame's dependencies each get the
/// barrier timeout, an image decode still running then one more (runtime.js `barrier`), plus 10 s for the round trip.
pub fn ready_budget(timeout_ms: u64) -> Duration {
    Duration::from_millis(timeout_ms * 3 + 10_000)
}

/// How long the driver waits for `__mosio._seek()`: the barrier timeout, one more for an image decode still running.
pub fn seek_budget(timeout_ms: u64) -> Duration {
    Duration::from_millis(timeout_ms * 2 + 10_000)
}

/// The stable error code of an error (`E_…`/`W_…`), taken from the first link in its context chain whose message
/// starts with one. Errors are created as `"E_CODE: detail"`; this survives any `.context()` added around them.
pub fn error_code(e: &anyhow::Error) -> Option<String> {
    e.chain().find_map(|c| {
        let m = c.to_string();
        let code = m.split(':').next()?;
        ((code.starts_with("E_") || code.starts_with("W_"))
            && code.len() > 2
            && code[2..].bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_'))
        .then(|| code.to_string())
    })
}

/// A typed render error: `code` is stable, the message names scene and frame.
pub fn render_error(code: &str, scene: &str, frame: Option<u32>, detail: impl std::fmt::Display) -> anyhow::Error {
    match frame {
        Some(f) => anyhow!("{code}: scene '{scene}' frame {f}: {detail}"),
        None => anyhow!("{code}: scene '{scene}': {detail}"),
    }
}

pub struct ScenePage<'b> {
    page: Option<Page<'b>>,
    b: &'b Browser,
    origin: String,
    pub ctx: SceneCtx,
    last: Option<u32>,
    sequential: bool,
    pub stateful: bool,
    pub why: Vec<String>,
    pub times: StageTimes,
    pub console: Vec<String>,
    /// BeginFrame clock: advanced by one frame interval per BeginFrame, identical for runs and replays
    ticks: f64,
    shot: Option<Arc<[u8]>>,
    /// the last captured image and its decoded pixels: a frame whose image is unchanged is not decoded again
    decoded: Option<Decoded>,
    /// the last captured frame was unchanged: probe the next one for damage before paying for a screenshot
    probe: bool,
    /// replayed (never captured) frames request a cheap screenshot; see `fast_replay`
    fast_replay: bool,
    /// a frame drew after the held `shot` was taken and its screenshot was not kept
    damaged_after_shot: bool,
    /// scene-local frame of the last BeginFrame that returned a screenshot
    last_damage: Option<u32>,
    /// the image of the last frame handed out (`frame` or `frame_image`): an identical next image is a still frame
    last_image: Option<Arc<[u8]>>,
    /// replayed frames from here on request PNG (lifts the cheap shot of a damage-free final stretch)
    png_floor: u32,
    /// `__mosio.motionBlur` of the loaded scene: captured frames average sub-frames (see `motion_blur`)
    blur: Option<crate::motion_blur::Blur>,
    /// seek straight to a requested frame instead of replaying from frame 0 (see `direct_seek`)
    direct: bool,
    /// print a progress line to stderr every few seconds while frames are replayed (see `replay_progress`)
    progress: bool,
    /// a page the compositor runs freely (no BeginFrame control): frames are never captured by `seek`, only the
    /// clipped screenshots the sticker path asks for (render/sticker.rs)
    free: bool,
    /// the fall-back from direct seek to replay was reported on stderr
    told_replay: bool,
    /// a direct seek that finds the scene stateful fails with `E_STATEFUL_SLICE` instead of replaying from frame 0
    bail_stateful: bool,
}

/// A captured image and the pixels decoded from it.
type Decoded = (Arc<[u8]>, Arc<Vec<u8>>);

#[derive(Clone)]
pub struct Frame {
    /// shared with the page: a frame identical to the previous one reuses the same buffer
    pub rgba: Arc<Vec<u8>>,
    /// the captured image bytes (PNG or JPEG), shared with the page so capture does not copy them
    pub png: Arc<[u8]>,
}

impl Frame {
    /// The pixels as an owned buffer (no copy when nothing else holds them).
    pub fn into_rgba(self) -> Vec<u8> {
        Arc::try_unwrap(self.rgba).unwrap_or_else(|a| (*a).clone())
    }
}

impl<'b> ScenePage<'b> {
    pub fn open(b: &'b Browser, origin: &str, ctx: SceneCtx) -> Result<ScenePage<'b>> {
        Self::open_with(b, origin, ctx, false)
    }

    pub(super) fn open_with(b: &'b Browser, origin: &str, ctx: SceneCtx, free: bool) -> Result<ScenePage<'b>> {
        // Canonical history: Chromium's compositor output depends on which frames a page
        // rendered before (raster-scale heuristics), so every scene is treated as stateful: one sequential
        // run from frame 0 per page; out-of-order requests reload and replay.
        let mut sp = ScenePage {
            page: None,
            b,
            origin: origin.to_string(),
            ctx,
            last: None,
            sequential: true,
            stateful: true,
            why: vec![],
            times: StageTimes::default(),
            console: vec![],
            ticks: 0.0,
            shot: None,
            decoded: None,
            probe: false,
            fast_replay: false,
            damaged_after_shot: false,
            last_image: None,
            last_damage: None,
            png_floor: u32::MAX,
            blur: None,
            direct: false,
            progress: false,
            told_replay: false,
            bail_stateful: false,
            free,
        };
        sp.load()?;
        Ok(sp)
    }

    fn page(&self) -> &Page<'b> {
        // `page` is only None between `load()` closing the old page and opening the new one; a failed `load()`
        // propagates its error and no caller reuses the ScenePage afterwards.
        self.page.as_ref().expect("scene page used after a failed load")
    }

    fn load(&mut self) -> Result<()> {
        if let Some(p) = self.page.take() {
            p.close();
        }
        let t0 = Instant::now();
        let c = &self.ctx;
        let page = Page::open_with(self.b, c.width, c.height, c.dsf, c.transparent, !self.free)?;
        self.b.set_policy(&page.session, Policy { origin: self.origin.clone(), allowed: c.allowed.clone() });
        let cfg = format!("window.__MOSIO_CFG = {};\n", page_cfg(c));
        page.call("Page.addScriptToEvaluateOnNewDocument", json!({ "source": format!("{cfg}{RUNTIME_JS}") }))?;
        let url = format!("{}/{}", self.origin, c.src);
        let nav = page.call("Page.navigate", json!({ "url": url }))?;
        if let Some(e) = nav.get("errorText") {
            bail!(render_error("E_SCENE_LOAD", &c.id, None, e));
        }
        // wait until the new document (with the runtime) is the one being evaluated
        let deadline = Instant::now() + Duration::from_millis(c.timeout_ms.max(5000));
        loop {
            let v = match page.eval("typeof window.__mosio === 'object' && location.href", Duration::from_secs(10)) {
                Ok(v) => v,
                // a crashed/closed page or a cancel will not recover by polling again
                Err(e)
                    if matches!(
                        error_code(&e).as_deref(),
                        Some("E_RENDERER_CRASHED" | "E_TARGET_CLOSED" | "E_BROWSER_CRASHED" | "E_CANCELLED")
                    ) =>
                {
                    let code = error_code(&e).unwrap_or_default();
                    bail!(render_error(&code, &c.id, None, format!("{e:#}")))
                }
                Err(_) => serde_json::Value::Null,
            };
            if v.as_str() == Some(url.as_str()) {
                break;
            }
            if Instant::now() > deadline {
                bail!(render_error("E_SCENE_LOAD", &c.id, None, "document did not load"));
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        self.page = Some(page);
        let r = self.page().eval("window.__mosio._ready()", ready_budget(c.timeout_ms));
        self.check(r, None)?;
        let b = self.page().eval("window.__mosio._blur()", Duration::from_secs(10))?;
        self.blur = crate::motion_blur::Blur::from_page(&b).map_err(|e| render_error("E_MOTION_BLUR", &self.ctx.id, None, e))?;
        self.ticks = 0.0;
        self.shot = None;
        self.damaged_after_shot = false;
        self.last_damage = None;
        self.probe = false;
        crate::font_probe::probe(self.page(), &self.origin, &self.ctx.id);
        self.begin_frame(None, false)?;
        // fixed clock base after load, so the number of load retries never shifts later frame times
        self.ticks = 10_000.0;
        self.last = None;
        self.sequential = true;
        self.times.page_load_ms += t0.elapsed().as_secs_f64() * 1000.0;
        Ok(())
    }

    /// Turn a runtime result + session log into Ok or a typed error.
    fn check(&mut self, r: Result<serde_json::Value>, frame: Option<u32>) -> Result<()> {
        let id = self.ctx.id.clone();
        let log = self.b.take_log(&self.page().session);
        self.console.extend(log.console_errors.iter().cloned());
        if log.crashed || self.b.is_dead() {
            bail!(render_error("E_RENDERER_CRASHED", &id, frame, "renderer process crashed"));
        }
        if let Some(v) = log.violations.first() {
            bail!(render_error("E_UNDECLARED_READ", &id, frame, format!("{} (all: {})", v, log.violations.join("; "))));
        }
        if let Some(e) = log.exceptions.first() {
            bail!(render_error("E_SCENE_SCRIPT_ERROR", &id, frame, e.lines().next().unwrap_or(e)));
        }
        let v = r.map_err(|e| {
            let code = error_code(&e).unwrap_or_else(|| "E_RUNTIME".into());
            render_error(&code, &id, frame, format!("{e:#}"))
        })?;
        if v["stateful"].as_bool() == Some(true) {
            self.why = v["why"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
        }
        if v["ok"].as_bool() != Some(true) {
            let code = v["code"].as_str().unwrap_or("E_RUNTIME");
            let detail = match code {
                "E_BARRIER_TIMEOUT" => format!("pending after {} ms: {}", self.ctx.timeout_ms, v["pending"]),
                _ => format!(
                    "{} {} {}",
                    v["detail"].as_str().unwrap_or(""),
                    v["id"].as_str().map(|i| format!("(id {i})")).unwrap_or_default(),
                    v["errors"].as_array().map(|e| format!("{e:?}")).unwrap_or_default()
                ),
            };
            bail!(render_error(code, &id, frame, detail.trim()));
        }
        Ok(())
    }

    /// One deterministic compositor frame. Every BeginFrame (load, replay, capture) asks for a screenshot, so the
    /// held image always matches what is displayed (a frame without damage returns none: the previous one is still
    /// valid) and a page's compositor history is identical whether a frame was captured or only replayed.
    ///
    /// `cheap` (replayed frames of a `fast_replay` page): no screenshot is requested, so the frame is composited and
    /// presented as always but nothing is read back, encoded or transferred. Stills are checked against sequential
    /// renders on every acceptance project (`scripts/acceptance/stills.sh`).
    fn begin_frame(&mut self, f: Option<u32>, cheap: bool) -> Result<()> {
        if self.free {
            return Ok(());
        }
        if !crate::cdp::BEGIN_FRAME_CONTROL {
            return self.screenshot(f, cheap);
        }
        let interval = 1000.0 / self.ctx.fps as f64;
        // right after a navigation the compositor surface may not be ready yet (a scene with <video> needed
        // several BeginFrames): retry the load frame; captured frames get a few attempts
        let attempts = if f.is_none() { 40 } else { 4 };
        // A held frame: the screenshot request itself forces a draw, so a page that did not change still pays for a
        // full PNG. The previous capture was unchanged, so first ask for the frame without one; no damage means
        // the displayed image, and so the held `shot`, is still what the page shows. Same frame time either way.
        for i in 0..attempts {
            self.ticks += interval;
            if self.probe && !cheap && f.is_some() && i == 0 && self.shot.is_some() {
                let tb = Instant::now();
                let r = self.page().call(
                    "HeadlessExperimental.beginFrame",
                    json!({ "frameTimeTicks": self.ticks, "interval": interval, "noDisplayUpdates": false }),
                )?;
                if probe_holds(&r) {
                    self.times.idle_calls += 1;
                    self.times.idle_ms += tb.elapsed().as_secs_f64() * 1000.0;
                    return Ok(());
                }
            }
            let shot = match self.ctx.capture.strip_prefix("jpeg:") {
                Some(q) => json!({ "format": "jpeg", "quality": q.parse::<u32>().unwrap_or(80), "optimizeForSpeed": true }),
                None => json!({ "format": "png", "optimizeForSpeed": true }),
            };
            let mut p = json!({ "frameTimeTicks": self.ticks, "interval": interval, "noDisplayUpdates": false });
            if !cheap {
                p["screenshot"] = shot;
            }
            let tb = Instant::now();
            let r = self.page().call("HeadlessExperimental.beginFrame", p)?;
            let ms = tb.elapsed().as_secs_f64() * 1000.0;
            if r["screenshotData"].as_str().is_some() {
                self.times.shot_calls += 1;
                self.times.shot_ms += ms;
            } else {
                self.times.idle_calls += 1;
                self.times.idle_ms += ms;
            }
            if let Some(d) = r["screenshotData"].as_str() {
                let new: Arc<[u8]> = base64::engine::general_purpose::STANDARD.decode(d)?.into();
                self.probe = probe_next(f, self.shot.as_deref(), &new);
                self.shot = Some(new);
                self.damaged_after_shot = false;
                self.last_damage = f;
                return Ok(());
            }
            if cheap {
                if r["hasDamage"] != false {
                    self.probe = false;
                    self.damaged_after_shot = true;
                    self.last_damage = f;
                }
                return Ok(());
            }
            if r["hasDamage"] == false && self.shot.is_some() {
                return Ok(());
            }
            if f.is_none() && i > 2 {
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        bail!(render_error("E_CAPTURE", &self.ctx.id, f, "BeginFrame returned no screenshot"))
    }

    fn seek(&mut self, f: u32) -> Result<()> {
        self.seek_with(f, false)
    }

    fn seek_with(&mut self, f: u32, cheap: bool) -> Result<()> {
        crate::lifecycle::checkpoint(self.b.token(), "frame")?;
        if crate::lifecycle::fault("crash", "frame") {
            self.b.kill_renderers();
        }
        let t0 = Instant::now();
        let r =
            self.page().eval(&format!("window.__mosio._seek({f}{})", if cheap { ", true" } else { "" }), seek_budget(self.ctx.timeout_ms));
        // a frame that seeked a <video> is always captured: its new picture may reach the compositor after a probe
        let video = r.as_ref().is_ok_and(|v| v["video"].as_bool() == Some(true));
        let settle = settle::wanted(&r);
        self.check(r, Some(f))?;
        if video {
            self.probe = false;
        }
        self.times.seek_barrier_ms += t0.elapsed().as_secs_f64() * 1000.0;
        let t1 = Instant::now();
        match settle {
            Some(want) => self.settled_frame(f, want)?,
            None => self.begin_frame(Some(f), cheap)?,
        }
        self.times.capture_ms += t1.elapsed().as_secs_f64() * 1000.0;
        self.sequential = self.sequential && self.last.map_or(f == 0, |l| f == l + 1);
        self.last = Some(f);
        Ok(())
    }

    /// Render scene-local frame `f`.
    pub fn frame(&mut self, f: u32) -> Result<Frame> {
        self.ready(f)?;
        self.capture(f)
    }

    /// [`frame`](Self::frame) without decoding: the captured image, and whether it is byte-identical to the previous
    /// image this page handed out (then its pixels are the previous frame's). The caller decodes it ([`decode_image`]),
    /// off this thread: `export::work::render_slice` captures the next frame meanwhile.
    pub fn frame_image(&mut self, f: u32) -> Result<(Arc<[u8]>, bool)> {
        self.ready(f)?;
        // the cancel point `capture` has before its decode (the decode itself runs on the caller's encode thread)
        crate::lifecycle::checkpoint(self.b.token(), "decode")?;
        let png = self.shot.clone().ok_or_else(|| render_error("E_CAPTURE", &self.ctx.id, Some(f), "no frame captured"))?;
        self.times.captured_frames += 1;
        let still = self.last_image.as_ref().is_some_and(|p| Arc::ptr_eq(p, &png) || p[..] == png[..]);
        if still {
            self.times.still_frames += 1;
        }
        self.last_image = Some(png.clone());
        Ok((png, still))
    }

    /// Move to frame `f` and hold its capture in `shot`.
    fn ready(&mut self, f: u32) -> Result<()> {
        self.advance(f)?;
        if self.fast_replay && self.damaged_after_shot {
            // the final frame had no damage and a replayed frame drew after the held image was taken: replay once more
            // with screenshots from the last frame that drew, which ends in a real capture of identical pixels
            self.png_floor = self.last_damage.unwrap_or(0);
            self.load()?;
            let r = self.advance(f);
            self.png_floor = u32::MAX;
            r?;
        }
        Ok(())
    }

    /// Replay skipped frames with cheap screenshots (stills): the frame that is returned is always a full-quality
    /// capture, identical to the same frame of a sequential render. Renders use it for a slice that starts on a fresh page
    /// (`export::work::render_slice`), where every such boundary frame is checked against the sequential one.
    pub fn fast_replay(&mut self) {
        self.fast_replay = true;
    }

    /// Frame `f` with motion blur: the mean of the sub-frames of the open shutter and the frame itself, held as the
    /// frame's image. The earliest sub-frame is taken first, then the frame: when both images are identical nothing moved
    /// during the shutter and the frame is kept as it is (a held title costs two captures, not `samples`). Sub-frames
    /// never count as the page's last frame (`last`, `sequential`).
    fn seek_blurred(&mut self, f: u32, subs: &[f64]) -> Result<()> {
        self.seek_sub(subs[0], f)?;
        let first = self.shot.clone();
        self.seek(f)?;
        if first.is_some() && first == self.shot {
            return Ok(());
        }
        let own = self.shot.clone();
        let mut acc = crate::motion_blur::Acc::default();
        self.add_shot(&mut acc, first, f)?;
        for &sub in &subs[1..] {
            self.seek_sub(sub, f)?;
            self.add_shot(&mut acc, self.shot.clone(), f)?;
        }
        self.add_shot(&mut acc, own, f)?;
        self.shot = Some(acc.png().map_err(|e| render_error("E_MOTION_BLUR", &self.ctx.id, Some(f), e))?.into());
        // the page now shows a sub-frame and the held image is a mean: the next frame must be captured, never probed
        self.probe = false;
        Ok(())
    }

    fn seek_sub(&mut self, sub: f64, f: u32) -> Result<()> {
        crate::lifecycle::checkpoint(self.b.token(), "frame")?;
        let r = self.page().eval(&format!("window.__mosio._seek({sub})"), seek_budget(self.ctx.timeout_ms));
        let settle = settle::wanted(&r);
        self.check(r, Some(f))?;
        self.probe = false;
        match settle {
            Some(want) => self.settled_frame(f, want),
            None => self.begin_frame(Some(f), false),
        }
    }

    fn add_shot(&mut self, acc: &mut crate::motion_blur::Acc, png: Option<Arc<[u8]>>, f: u32) -> Result<()> {
        let png = png.ok_or_else(|| render_error("E_CAPTURE", &self.ctx.id, Some(f), "no frame captured"))?;
        let (rgba, w, h) = decode_image(&png).map_err(|e| render_error("E_CAPTURE", &self.ctx.id, Some(f), e))?;
        acc.add(&rgba, w, h).map_err(|e| render_error("E_MOTION_BLUR", &self.ctx.id, Some(f), e))
    }

    fn capture(&mut self, f: u32) -> Result<Frame> {
        crate::lifecycle::checkpoint(self.b.token(), "decode")?;
        let png = self.shot.clone().ok_or_else(|| render_error("E_CAPTURE", &self.ctx.id, Some(f), "no frame captured"))?;
        self.times.captured_frames += 1;
        if let Some((prev, rgba)) = &self.decoded
            && (Arc::ptr_eq(prev, &png) || prev[..] == png[..])
        {
            // no damage since the last capture, or damage that left every pixel as it was: same image, same pixels
            self.times.still_frames += 1;
            self.last_image = Some(png.clone());
            return Ok(Frame { rgba: rgba.clone(), png });
        }
        let t1 = Instant::now();
        let (rgba, w, h) = decode_image(&png).map_err(|e| render_error("E_CAPTURE", &self.ctx.id, Some(f), e))?;
        self.times.decode_ms += t1.elapsed().as_secs_f64() * 1000.0;
        let (ew, eh) = self.ctx.out_size();
        if (w, h) != (ew, eh) {
            bail!(render_error("E_CAPTURE", &self.ctx.id, Some(f), format!("captured {w}x{h}, expected {ew}x{eh}")));
        }
        let rgba = Arc::new(rgba);
        self.decoded = Some((png.clone(), rgba.clone()));
        self.last_image = Some(png.clone());
        Ok(Frame { rgba, png })
    }

    /// A digest of the last captured frame's image bytes, if one was captured: equal digests mean identical frames
    /// (the encoder is deterministic), so the motion pass can find still spans without decoding.
    pub fn shot_key(&self) -> Option<u64> {
        let h = blake3::hash(self.shot.as_deref()?);
        h.as_bytes()[..8].try_into().ok().map(u64::from_le_bytes)
    }

    /// Run arbitrary inspection JS on the current frame (used by `inspect`).
    pub fn eval(&self, expr: &str) -> Result<serde_json::Value> {
        self.page().eval(expr, Duration::from_secs(60))
    }

    pub fn cdp(&self, method: &str, params: serde_json::Value) -> Result<serde_json::Value> {
        self.page().call(method, params)
    }

    pub fn close(mut self) {
        if let Some(p) = self.page.take() {
            p.close();
        }
    }
}

/// A probe BeginFrame (no screenshot requested) that reports no damage: the held image is still what the page shows.
/// Anything else (damage, or no answer about it) means the frame must be captured.
fn probe_holds(reply: &serde_json::Value) -> bool {
    reply["hasDamage"] == false
}

/// Whether the next frame is probed first: only after a captured frame (not the load frame) whose image is
/// byte-identical to the one held before it.
fn probe_next(frame: Option<u32>, held: Option<&[u8]>, new: &[u8]) -> bool {
    frame.is_some() && held == Some(new)
}

/// Decode a captured frame (PNG reference or explicit JPEG) to RGBA.
pub fn decode_image(bytes: &[u8]) -> Result<(Vec<u8>, u32, u32)> {
    if bytes.starts_with(&[0xFF, 0xD8]) {
        let mut d = jpeg_decoder::Decoder::new(bytes);
        let px = d.decode()?;
        let info = d.info().context("jpeg without header")?;
        let rgba = match info.pixel_format {
            jpeg_decoder::PixelFormat::RGB24 => px.as_chunks::<3>().0.iter().flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
            jpeg_decoder::PixelFormat::L8 => px.iter().flat_map(|&g| [g, g, g, 255]).collect(),
            other => bail!("unsupported JPEG pixel format {other:?}"),
        };
        return Ok((rgba, info.width as u32, info.height as u32));
    }
    decode_png(bytes)
}

pub fn decode_png(png: &[u8]) -> Result<(Vec<u8>, u32, u32)> {
    let mut dec = png::Decoder::new(png);
    dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut r = dec.read_info()?;
    let mut buf = vec![0; r.output_buffer_size()];
    let info = r.next_frame(&mut buf)?;
    buf.truncate(info.buffer_size());
    let (w, h) = (info.width, info.height);
    let rgba = match info.color_type {
        png::ColorType::Rgba => buf,
        png::ColorType::Rgb => {
            let mut o = Vec::with_capacity((w * h * 4) as usize);
            for px in buf.as_chunks::<3>().0 {
                o.extend_from_slice(&[px[0], px[1], px[2], 255]);
            }
            o
        }
        png::ColorType::GrayscaleAlpha => buf.as_chunks::<2>().0.iter().flat_map(|p| [p[0], p[0], p[0], p[1]]).collect(),
        png::ColorType::Grayscale => buf.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::Indexed => bail!("unexpected indexed PNG after EXPAND"),
    };
    Ok((rgba, w, h))
}

/// Paths of the pinned toolchain.
#[derive(Clone, Debug)]
pub struct Env {
    pub chrome: PathBuf,
    pub chrome_version: String,
    pub lib_dir: PathBuf,
    pub fingerprint: String,
    pub ffmpeg_build_id: String,
    /// renderer-profile flags added to the browser (docs/3d/RENDERERS.md); empty = M1 baseline
    pub extra_flags: Vec<String>,
    /// render id -> artifact directory with frame PNGs (filled by blender::prepare)
    pub renders: HashMap<String, PathBuf>,
    /// render id -> artifact key (part of the key of every scene that shows it)
    pub render_keys: BTreeMap<String, String>,
    pub lock: PathBuf,
    /// the adapter a WebGL GPU profile was pointed at on this machine (gpu_pick); None = no choice was needed
    pub gpu_pick: Option<Arc<crate::gpu_pick::Selection>>,
    /// who rasterises this project's pages on this machine, and why (`renderer.raster`; `for_project` decides)
    pub raster: crate::raster::Decision,
}

/// Whether the project's renderer profile uses a hardware GPU (WebGL or WebGPU).
pub fn gpu_profile(p: &crate::project::Project) -> bool {
    p.renderer.as_ref().is_some_and(|r| r.webgl == "gpu" || r.webgpu == "gpu")
}

impl Env {
    /// The environment for one project: renderer-profile flags join the fingerprint (so profiles never share cache
    /// entries); the baseline profile keeps the M1 fingerprint unchanged.
    pub fn for_project(&self, p: &crate::project::Project) -> Env {
        self.for_project_decided(p, crate::raster::decide(self, p))
    }
}

impl Env {
    pub fn from_lock(lock_path: &Path) -> Result<Env> {
        let lock: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(lock_path)?)?;
        let repo = lock_path.parent().unwrap_or(Path::new("."));
        let home = std::env::var_os("MOSIO_HOME").map(PathBuf::from).unwrap_or_else(|| repo.join(".mosio-home"));
        let chrome = match std::env::var_os("MOSIO_CHROME") {
            Some(c) => PathBuf::from(c),
            None => crate::doctor::chrome_path(&lock, &home)?,
        };
        let sha = crate::doctor::lock_for_host(&lock, "chrome_headless_shell")["binary_sha256"].as_str().unwrap_or("").to_string();
        // Verify the pinned binary before every run; a mismatch is an error, never a silent switch.
        // remembered per version of the file (`binid`): any change to it is hashed again
        let actual = crate::binid::remembered("sha256", &chrome, || crate::doctor::sha256_file(&chrome)).with_context(|| {
            format!("E_BROWSER_MISSING: {} (run `mosio setup` for an npm install, or scripts/bootstrap.sh in a checkout)", chrome.display())
        })?;
        if actual != sha {
            bail!("E_BROWSER_MISMATCH: {} has sha256 {actual}, lock says {sha}", chrome.display());
        }
        let ver = lock["chrome_headless_shell"]["version"].as_str().unwrap_or("").to_string();
        Ok(Env {
            fingerprint: renderer_fingerprint(&ver, &sha),
            chrome,
            chrome_version: ver,
            lib_dir: home.join("lib"),
            ffmpeg_build_id: crate::encode::ffmpeg_build_id()?,
            extra_flags: vec![],
            renders: HashMap::new(),
            render_keys: BTreeMap::new(),
            lock: lock_path.to_path_buf(),
            gpu_pick: None,
            raster: Default::default(),
        })
    }
}

mod profile;
mod screenshot;
mod seek;
mod settle;
mod sticker;
pub use profile::{GPU_WEBGL_ANGLE, gpu_raster_flags, profile_flags};
pub use sticker::Shot;

#[cfg(test)]
mod tests {
    use super::{device_scale, probe_holds, probe_next, scene_seed};
    use serde_json::json;

    /// The frames Chromium draws at a device scale factor, as measured with the pinned Chromium on a 1080x1350 page.
    #[test]
    fn the_frames_of_a_scaled_page_are_the_size_chromium_draws() {
        let of = |scale: f64| device_scale(1080, 1350, scale);
        for (scale, size) in [
            (1.0, (1080, 1350)),
            (0.5, (540, 675)),
            (0.7, (756, 945)),
            (0.9, (972, 1215)),
            (1.1, (1188, 1485)),
            (1.5, (1620, 2025)),
            (2.0, (2160, 2700)),
            // a side that is not whole is rounded up
            (0.75, (810, 1013)),
            (0.501, (542, 677)),
            (0.667, (721, 901)),
        ] {
            assert_eq!(of(scale), Ok((scale, size)), "{scale}");
        }
        assert_eq!(device_scale(1920, 1080, 0.7), Ok((0.7, (1344, 756))));
        assert_eq!(device_scale(1280, 720, 3.0), Ok((3.0, (3840, 2160))));
        // 1350 * 0.6 is 810, and 811 in single precision: the factor is the f32 under 0.6
        let (factor, size) = of(0.6).unwrap();
        assert_eq!(size, (648, 810));
        assert!(factor < 0.6 && 0.6 - factor < 1e-7, "{factor}");
        assert_eq!(factor, f64::from(0.6f32.next_down()));
        // under half the size Chromium draws the half
        for scale in [0.25, 0.33, 0.49] {
            let why = of(scale).unwrap_err();
            assert!(why.starts_with(&format!("scale {scale} of 1080x1350 is ")) && why.contains("half its size"), "{why}");
        }
        assert!(of(0.25).unwrap_err().contains("is 270x337.5:"), "{}", of(0.25).unwrap_err());
    }

    /// The damage probe: no damage keeps the held image, damage (or an unknown answer) recaptures; the next frame is
    /// probed only after an unchanged captured frame.
    #[test]
    fn damage_probe_decisions() {
        assert!(probe_holds(&json!({ "hasDamage": false })));
        assert!(!probe_holds(&json!({ "hasDamage": true })));
        assert!(!probe_holds(&json!({})));
        let (a, b) = (b"\x89PNG-a".as_slice(), b"\x89PNG-b".as_slice());
        assert!(probe_next(Some(3), Some(a), a), "unchanged capture arms the probe");
        assert!(!probe_next(Some(3), Some(a), b), "a changed capture does not");
        assert!(!probe_next(Some(3), None, a), "nothing held yet");
        assert!(!probe_next(None, Some(a), a), "the load frame never arms it");
    }

    /// Live preview derives the same seed in TypeScript (packages/runtime/src/scene-seed.ts); the same table is in
    /// tests/sdk/determinism.test.ts. The long id spans several BLAKE3 chunks.
    #[test]
    fn scene_seed_vectors() {
        let long = "x".repeat(3000);
        let got: Vec<u32> = [(0, "a"), (7, "intro"), (11, "e"), (9_007_199_254_740_991, "scene_1-x"), (3, long.as_str())]
            .iter()
            .map(|(s, id)| scene_seed(*s, id))
            .collect();
        assert_eq!(got, [1_532_843_205, 2_452_381_844, 3_913_030_080, 3_043_643_253, 2_266_060_807]);
        assert_eq!(blake3::hash(b"abc").to_hex().as_str(), "6437b3ac38465133ffb63b75273a8db548c558465d79db03fd359c6cd5bd9d85");
    }
}
