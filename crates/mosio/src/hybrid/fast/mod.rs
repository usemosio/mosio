//! The fast path for talking-head edits (`MOSIO_HYBRID_FAST=1`, opt-in): footage never goes through Chromium.
//!
//! - **Footage** (cuts, reframe, punch-in zoom, decode) runs in FFmpeg, one process per run of consecutive frames of a
//!   clip, in YUV (`graph.rs`); the picture is encoded by the same x264 segment encoder as every other window, fed YUV
//!   (`SegmentEncoder::start_yuv`), so the windows still join by stream copy.
//! - **Overlays** are stickers (`stickers.rs`): Chromium renders each unique overlay state once, cropped to its
//!   bounding box, with alpha, on a page whose compositor runs freely. A frame whose DOM probe is unchanged reuses the
//!   previous frame's stickers and costs no capture. Stickers blend into the frame inside their box only (`blend.rs`).
//! - **Effects that need the video** (backdrop blur, `mix-blend-mode` multiply and screen) are done natively inside
//!   their box, in RGB. Any other such effect (another backdrop filter, a blend mode, a mask, canvas, video) sends that
//!   window, and only that window, to the hybrid path, with a warning that names the effect.
//! - A window with no overlay never touches Chromium.
//!
//! A window the fast path cannot take (several clips, fades, native captions, scene transitions, footage that is not
//! yuv420p BT.709, ...) is rendered by the hybrid path exactly as without the switch.

use super::*;

pub(super) mod blend;
mod graph;
mod stickers;

use blend::Yuv;
use graph::{Decoder, Run};
use stickers::SceneStickers;

pub fn enabled() -> bool {
    std::env::var("MOSIO_HYBRID_FAST").as_deref() == Ok("1")
}

/// The part of a frame's layer stack that matters here.
#[derive(Clone, Copy)]
pub(super) struct FSpec {
    /// (run, index of the decoded frame inside the run); None: the flat background
    run: Option<(usize, usize)>,
    /// (scene, scene-local frame)
    html: Option<(usize, u32)>,
}

#[derive(Clone)]
pub(super) struct FastWin {
    frames: Vec<FSpec>,
    runs: Vec<Run>,
    scenes: BTreeSet<usize>,
    bg: [u8; 3],
}

pub(super) enum Kind {
    Fast(FastWin),
    Hybrid(String),
}

pub(super) struct Prepared {
    pub kinds: Vec<Option<Kind>>,
    /// scene -> frames a sticker run must cover
    pub sticker_scenes: BTreeMap<usize, u32>,
}

#[derive(Default)]
pub(super) struct FastStats {
    pub fallbacks: Vec<Value>,
    pub scene_stats: BTreeMap<String, stickers::StickerStats>,
    pub windows_fast: u64,
    pub decode_wait_ms: f64,
    pub scene_wait_ms: f64,
    pub blend_ms: f64,
    pub hash_ms: f64,
    pub encode_ms: f64,
    pub frames_with_stickers: u64,
}

pub(super) struct FastShared {
    pub kinds: Vec<Option<Kind>>,
    pub scenes: Mutex<HashMap<usize, Arc<SceneStickers>>>,
    /// slices done so far, by scene, and how many a scene has
    parts: Mutex<HashMap<usize, Vec<(u32, SceneStickers)>>>,
    slices_of: HashMap<usize, usize>,
    /// scenes whose full-frame run the hybrid windows need
    hybrid_scenes: BTreeSet<usize>,
    pub cv: Condvar,
    pub stats: Mutex<FastStats>,
}

/// Which missed windows the fast path takes, and what Chromium must run for the rest.
pub(super) fn prepare(p: &Project, plan: &HybridPlan, misses: &[usize]) -> Prepared {
    let mut kinds: Vec<Option<Kind>> = plan.windows.iter().map(|_| None).collect();
    let mut sticker_scenes: BTreeMap<usize, u32> = BTreeMap::new();
    for &wi in misses {
        let w = &plan.windows[wi];
        let k = if w.path == "stream_copy" { Err("stream copy".to_string()) } else { analyze(p, plan, w) };
        match k {
            Ok(fw) => {
                for f in fw.frames.iter().filter_map(|s| s.html) {
                    let e = sticker_scenes.entry(f.0).or_insert(0);
                    *e = (*e).max(f.1 + 1);
                }
                kinds[wi] = Some(Kind::Fast(fw));
            }
            Err(why) => {
                kinds[wi] = Some(Kind::Hybrid(why));
            }
        }
    }
    Prepared { kinds, sticker_scenes }
}

fn analyze(p: &Project, plan: &HybridPlan, w: &Window) -> Result<FastWin, String> {
    let tl = &plan.tl;
    let (cw, ch) = (p.width, p.height);
    if plan.bg[3] != 255 {
        return Err("transparent background".into());
    }
    if cw % 2 == 1 || ch % 2 == 1 {
        return Err("odd output size".into());
    }
    let mut frames = Vec::new();
    let mut runs: Vec<Run> = Vec::new();
    let mut scenes = BTreeSet::new();
    let mut cur: Option<usize> = None;
    let mut last_src = 0usize;
    for f in w.start..w.end {
        let (mut clip, mut html, mut seen_html) = (None, None, false);
        for (.., l) in tl.layers_at(p, f) {
            match l {
                LayerRef::Clip { clip: ci, src, k, opacity, reveal } => {
                    if seen_html {
                        return Err("footage above the overlay".into());
                    }
                    if clip.is_some() {
                        return Err("more than one clip at a frame".into());
                    }
                    if opacity < 1.0 || reveal.is_some() {
                        return Err("fade or clip transition".into());
                    }
                    clip = Some((ci, src, k));
                }
                LayerRef::Html { scene, f: lf } => {
                    seen_html = true;
                    html = Some((scene, lf));
                    scenes.insert(scene);
                }
                LayerRef::HtmlBlend { .. } => return Err("scene transition".into()),
                LayerRef::Captions { .. } => return Err("native caption track (libass)".into()),
            }
        }
        let mut spec = FSpec { run: None, html };
        match clip {
            None => cur = None,
            Some((ci, src, k)) => {
                let c = &tl.clips[ci];
                check_clip(c)?;
                let tr = graph::transform_at(c, k, cw, ch)?;
                let extend = cur.is_some_and(|ri| runs[ri].clip == ci && src >= last_src);
                if !extend {
                    runs.push(Run { clip: ci, first_src: src, n_src: 1, map: Vec::new(), tr: vec![tr] });
                    cur = Some(runs.len() - 1);
                }
                let ri = cur.unwrap();
                let run = &mut runs[ri];
                // new decoded frames (a skipped one takes the same transform)
                while run.first_src + run.n_src <= src {
                    run.n_src += 1;
                    run.tr.push(tr);
                }
                last_src = src;
                let di = src - run.first_src;
                run.map.push(di);
                spec.run = Some((ri, di));
            }
        }
        frames.push(spec);
    }
    Ok(FastWin { frames, runs, scenes, bg: [plan.bg[0], plan.bg[1], plan.bg[2]] })
}

fn check_clip(c: &RClip) -> Result<(), String> {
    let Source::Video { info, .. } = &c.source else { return Err("image or sequence clip".into()) };
    let v = info.video.as_ref().ok_or("no picture")?;
    if v.pix_fmt != "yuv420p" || v.rotation != 0 || v.alpha || v.hdr {
        return Err(format!("footage is {} (rotation {}, alpha {}): only upright yuv420p SDR", v.pix_fmt, v.rotation, v.alpha));
    }
    if v.color.matrix != "bt709" || v.color.range != "tv" {
        return Err(format!("footage colour {}/{}: only BT.709 limited range", v.color.matrix, v.color.range));
    }
    if c.grade.is_some() {
        return Err("colour grade".into());
    }
    if c.clip.retime.as_deref() == Some("blend") {
        return Err("retime blend".into());
    }
    if !matches!(c.alpha, Alpha::Ignore) {
        return Err("footage with alpha".into());
    }
    Ok(())
}

impl FastShared {
    pub(super) fn new(kinds: Vec<Option<Kind>>, jobs: &[Job], hybrid_scenes: BTreeSet<usize>) -> FastShared {
        let mut slices_of: HashMap<usize, usize> = HashMap::new();
        for j in jobs {
            if let Job::Slice { scene, .. } = j {
                *slices_of.entry(*scene).or_default() += 1;
            }
        }
        FastShared {
            kinds,
            scenes: Mutex::new(HashMap::new()),
            parts: Mutex::new(HashMap::new()),
            slices_of,
            hybrid_scenes,
            cv: Condvar::new(),
            stats: Mutex::new(FastStats::default()),
        }
    }

    fn scene(&self, sh: &Shared, i: usize) -> Result<Arc<SceneStickers>> {
        let mut g = self.scenes.lock_or_recover();
        loop {
            if let Some(s) = g.get(&i) {
                return Ok(s.clone());
            }
            crate::lifecycle::checkpoint(&sh.cancel, "window")?;
            ensure!(!sh.stopped(), "E_ABORTED: a scene run failed");
            g = self.cv.wait_timeout(g, std::time::Duration::from_millis(100)).map_or_else(|e| e.into_inner().0, |r| r.0);
        }
    }
}

/// One unit of Chromium work.
pub(super) enum Job {
    /// stickers of frames `from..to` of a scene
    Slice { scene: usize, from: u32, to: u32 },
    /// the hybrid path's full-frame run of a scene (windows that fall back need it)
    Full { scene: usize },
}

/// Frames per sticker slice: pages run in parallel, each slice costs a page load.
const SLICE_FRAMES: u32 = 90;

fn slice_frames() -> u32 {
    std::env::var("MOSIO_FAST_SLICE").ok().and_then(|v| v.parse().ok()).unwrap_or(SLICE_FRAMES).max(1)
}

pub(super) fn jobs(sticker_scenes: &BTreeMap<usize, u32>, full: &BTreeSet<usize>) -> Vec<Job> {
    let mut out = Vec::new();
    for (&scene, &upto) in sticker_scenes {
        let mut from = 0;
        while from < upto {
            let to = (from + slice_frames()).min(upto);
            out.push(Job::Slice { scene, from, to });
            from = to;
        }
    }
    out.extend(full.iter().filter(|s| !sticker_scenes.contains_key(s)).map(|&scene| Job::Full { scene }));
    out
}

/// Chromium workers for the sticker pass: a page mostly waits for the compositor, so as many as there are cores.
pub(super) fn workers(requested: Option<usize>, jobs: usize) -> usize {
    let cpus = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2);
    let env = std::env::var("MOSIO_FAST_SCENE_WORKERS").ok().and_then(|v| v.parse().ok());
    requested.or(env).unwrap_or(cpus.min(6)).clamp(1, jobs.max(1))
}

/// Run one job. `sb` is this worker's sticker browser (started on first use: it runs without BeginFrame control).
pub(super) fn run_job(sh: &Shared, env: &Env, job: &Job, sb: &mut Option<Browser>) -> Result<()> {
    let fs = sh.fast.as_ref().context("E_INTERNAL: fast state missing")?;
    match *job {
        Job::Full { scene } => {
            if sh.cache.get(&sh.plan.scene_keys[scene]).is_none() {
                let b = Browser::launch_with(&env.chrome, &scene_browser_flags(env), sh.cancel.clone())?;
                render_scene(sh, scene, &b)?;
            }
            Ok(())
        }
        Job::Slice { scene, from, to } => {
            if sb.is_none() {
                // a page the compositor runs freely: the browser must not wait for external BeginFrames
                let mut flags = scene_browser_flags(env);
                flags.extend(["--mosio-drop=--enable-begin-frame-control".to_string(), "--disable-frame-rate-limit".to_string()]);
                // determinism flags of the screenshot path that only cost time here: whole 4096 px tiles re-rastered at
                // every change, no partial raster (a sticker is a picture of the page, not a reproducible frame)
                flags.extend(
                    ["--disable-partial-raster", "--default-tile-width", "--default-tile-height"].map(|f| format!("--mosio-drop={f}")),
                );
                // MOSIO_FAST_CHROME_ADD / _DROP: comma-separated flags, for measuring the sticker browser
                let list = |k: &str| {
                    std::env::var(k)
                        .map(|v| v.split(',').filter(|s| !s.is_empty()).map(String::from).collect())
                        .unwrap_or_else(|_| Vec::<String>::new())
                };
                flags.retain(|f| !list("MOSIO_FAST_CHROME_DROP").iter().any(|d| f == d));
                flags.extend(list("MOSIO_FAST_CHROME_ADD"));
                *sb = Some(Browser::launch_with(&env.chrome, &flags, sh.cancel.clone())?);
            }
            let t = Instant::now();
            let part = stickers::run_slice(sh, scene, from, to, sb.as_ref().unwrap())?;
            sh.progress.emit(
                "scene_run",
                &sh.p.scenes[scene].id,
                json!({ "from": from, "to": to, "captures": part.stats.chromium_captures, "ms": t.elapsed().as_millis() as u64 }),
            );
            sh.progress.frames_done.fetch_add((to - from) as u64, Ordering::Relaxed);
            let all = {
                let mut g = fs.parts.lock_or_recover();
                let v = g.entry(scene).or_default();
                v.push((from, part));
                (v.len() == fs.slices_of[&scene]).then(|| std::mem::take(v))
            };
            let Some(mut all) = all else { return Ok(()) };
            all.sort_by_key(|x| x.0);
            let run = stickers::merge(all.into_iter().map(|x| x.1).collect());
            let unsup = run.frames.iter().any(|f| !f.unsup.is_empty());
            if (unsup || fs.hybrid_scenes.contains(&scene)) && sh.cache.get(&sh.plan.scene_keys[scene]).is_none() {
                let b = Browser::launch_with(&env.chrome, &scene_browser_flags(env), sh.cancel.clone())?;
                render_scene(sh, scene, &b)?;
            }
            fs.stats.lock_or_recover().scene_stats.insert(sh.p.scenes[scene].id.clone(), run.stats.clone());
            fs.scenes.lock_or_recover().insert(scene, Arc::new(run));
            fs.cv.notify_all();
            Ok(())
        }
    }
}

/// Render a window on the fast path, or None (after saying why) when it must go to the hybrid path.
pub(super) fn try_window<'a>(sh: &'a Shared, wi: usize, prof: &mut HProfile) -> Result<Option<WindowOut<'a>>> {
    let Some(fs) = &sh.fast else { return Ok(None) };
    let win = &sh.plan.windows[wi];
    let fw = match &fs.kinds[wi] {
        Some(Kind::Fast(fw)) => fw,
        Some(Kind::Hybrid(why)) => {
            note_fallback(sh, fs, &win.id, why);
            return Ok(None);
        }
        None => return Ok(None),
    };
    let t = Instant::now();
    let mut ss: HashMap<usize, Arc<SceneStickers>> = HashMap::new();
    for &s in &fw.scenes {
        ss.insert(s, fs.scene(sh, s)?);
    }
    let waited = t.elapsed().as_secs_f64() * 1000.0;
    let mut why: BTreeSet<String> = BTreeSet::new();
    for spec in &fw.frames {
        if let Some((s, l)) = spec.html {
            let set = ss[&s].frames.get(l as usize).ok_or_else(|| anyhow!("E_CACHE: sticker frame {l} of scene {s} missing"))?;
            why.extend(set.unsup.iter().cloned());
        }
    }
    if !why.is_empty() {
        note_fallback(sh, fs, &win.id, &why.into_iter().collect::<Vec<_>>().join(", "));
        return Ok(None);
    }
    let _ = &prof;
    fs.stats.lock_or_recover().scene_wait_ms += waited;
    Ok(Some(render_fast(sh, fs, wi, fw, &ss)?))
}

fn note_fallback(sh: &Shared, fs: &FastShared, id: &str, why: &str) {
    let mut st = fs.stats.lock_or_recover();
    if st.fallbacks.iter().any(|f| f["window"] == id) {
        return;
    }
    eprintln!("mosio: W_FAST_FALLBACK: window {id} rendered by the hybrid path: {why}");
    sh.progress.emit("warning", id, json!({ "code": "W_FAST_FALLBACK", "why": why }));
    st.fallbacks.push(json!({ "window": id, "why": why }));
}

fn render_fast<'a>(
    sh: &'a Shared,
    fs: &'a FastShared,
    wi: usize,
    fw: &FastWin,
    ss: &HashMap<usize, Arc<SceneStickers>>,
) -> Result<WindowOut<'a>> {
    let win = &sh.plan.windows[wi];
    let tmp = sh.work.join(format!("{}-{}.{}", win.id.replace(':', "_"), &win.key[..16], sh.plan.preset.container()));
    let (w, h) = (sh.p.width, sh.p.height);
    let mut enc = SegmentEncoder::start_yuv(&tmp, w, h, sh.p.fps_int(), &sh.plan.preset, sh.cancel.clone())?;
    let flat = blend::flat(w, h, fw.bg);
    let mut hashes = Vec::with_capacity(fw.frames.len());
    let (mut wait_ms, mut blend_ms, mut hash_ms) = (0f64, 0f64, 0f64);
    let mut with_stickers = 0u64;
    let encode_ms = std::thread::scope(|s| -> Result<f64> {
        let (btx, brx) = std::sync::mpsc::sync_channel::<Result<Vec<u8>>>(3);
        let (wtx, wrx) = std::sync::mpsc::sync_channel::<Vec<u8>>(3);
        let enc = &mut enc;
        let writer = s.spawn(move || -> Result<f64> {
            let mut ms = 0.0;
            for f in wrx {
                let t = Instant::now();
                enc.write(&f)?;
                ms += t.elapsed().as_secs_f64() * 1000.0;
            }
            Ok(ms)
        });
        // footage: one decoder per run, frames read in order
        let reader = s.spawn(move || {
            // (run, decoder, index of the last decoded frame read, its bytes)
            let mut cur: Option<(usize, Decoder, isize, Vec<u8>)> = None;
            for spec in &fw.frames {
                if sh.stopped() {
                    let _ = btx.send(Err(anyhow!("E_ABORTED: another unit failed")));
                    return;
                }
                let r = (|| -> Result<Vec<u8>> {
                    let Some((ri, di)) = spec.run else { return Ok(flat.clone()) };
                    if cur.as_ref().is_none_or(|c| c.0 != ri) {
                        cur = Some((ri, Decoder::start(sh, &fw.runs[ri])?, -1, Vec::new()));
                    }
                    let c = cur.as_mut().unwrap();
                    while c.2 < di as isize {
                        c.1.next(&mut c.3)?;
                        c.2 += 1;
                    }
                    Ok(c.3.clone())
                })();
                let failed = r.is_err();
                if btx.send(r).is_err() || failed {
                    return;
                }
            }
        });
        let produced = (|| -> Result<()> {
            for (i, spec) in fw.frames.iter().enumerate() {
                crate::lifecycle::checkpoint(&sh.cancel, "window")?;
                let t = Instant::now();
                let mut buf = brx.recv().map_err(|_| anyhow!("E_MEDIA_DECODE: the footage reader stopped"))??;
                wait_ms += t.elapsed().as_secs_f64() * 1000.0;
                let t = Instant::now();
                if let Some((sc, l)) = spec.html {
                    let sk = &ss[&sc];
                    let set = &sk.frames[l as usize];
                    if set.a.is_some() || !set.glass.is_empty() || !set.blends.is_empty() {
                        with_stickers += 1;
                    }
                    let mut y = Yuv { w: w as usize, h: h as usize, data: &mut buf };
                    for g in &set.glass {
                        blend::glass(&mut y, g.rect, g.sigma, &sk.stickers[g.mask as usize]);
                    }
                    if let Some(a) = set.a {
                        sk.stickers[a as usize].over(&mut y);
                    }
                    for (mode, id) in &set.blends {
                        blend::blend_mode(&mut y, &sk.stickers[*id as usize], *mode);
                    }
                }
                blend_ms += t.elapsed().as_secs_f64() * 1000.0;
                let t = Instant::now();
                hashes.push(blake3::hash(&buf).to_hex().to_string());
                hash_ms += t.elapsed().as_secs_f64() * 1000.0;
                if wtx.send(buf).is_err() {
                    break;
                }
                let d = sh.progress.frames_done.fetch_add(1, Ordering::Relaxed) + 1;
                if d.is_multiple_of(30) {
                    sh.progress.emit("composite", &win.id, json!({ "path": "fast" }));
                }
                let _ = i;
            }
            Ok(())
        })();
        drop(wtx);
        drop(brx);
        let written = writer.join().map_err(|_| anyhow!("E_ENCODE: encoder thread panicked"))?;
        let _ = reader.join();
        produced?;
        written
    })?;
    {
        let mut st = fs.stats.lock_or_recover();
        st.windows_fast += 1;
        st.decode_wait_ms += wait_ms;
        st.blend_ms += blend_ms;
        st.hash_ms += hash_ms;
        st.encode_ms += encode_ms;
        st.frames_with_stickers += with_stickers;
    }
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
        sh.progress.emit("window", &win.id, json!({ "path": "fast" }));
        Ok((e, ms + encode_ms))
    })))
}

/// The `execution.fast` section of the report.
pub(super) fn report(fs: &FastShared) -> Value {
    let st = fs.stats.lock_or_recover();
    let (mut captures, mut px, mut frames, mut same, mut uniq) = (0u64, 0u64, 0u64, 0u64, 0usize);
    let (mut probe, mut cap, mut prep) = (0f64, 0f64, 0f64);
    for s in st.scene_stats.values() {
        captures += s.chromium_captures;
        px += s.captured_pixels;
        frames += s.frames;
        same += s.frames_probed_unchanged;
        uniq += s.unique_stickers;
        probe += s.seek_probe_ms;
        cap += s.capture_ms;
        prep += s.decode_prep_ms;
    }
    json!({
        "windows_fast": st.windows_fast,
        "fallbacks": st.fallbacks,
        "chromium": { "scene_frames_probed": frames, "frames_unchanged_not_captured": same, "captures": captures, "captured_pixels": px,
            "unique_stickers": uniq, "seek_probe_ms": probe, "capture_ms": cap, "sticker_prep_ms": prep, "scenes": st.scene_stats },
        "native_ms": { "scene_wait": st.scene_wait_ms, "decode_wait": st.decode_wait_ms, "blend": st.blend_ms, "frame_hash": st.hash_ms, "encode_write": st.encode_ms },
        "frames_with_stickers": st.frames_with_stickers,
    })
}
