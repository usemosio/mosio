//! Planning: per-unit cache keys, slice layout and the `explain` diff.

use super::*;

/// `mosio cache explain`: the key of each unit with the digest of every key component, so a cache miss can be
/// traced to the component that changed.
pub fn explain_keys(plan: &Plan, scene: Option<&str>) -> Value {
    let digest = |v: &Value| h(v)[..16].to_string();
    let units: Vec<Value> = plan
        .segments
        .iter()
        .filter(|s| {
            // body:<id>, transition:<a>><b>
            scene.is_none_or(|id| {
                s.id == format!("body:{id}")
                    || s.id.starts_with(&format!("body:{id}#"))
                    || s.id.starts_with(&format!("transition:{id}>"))
                    || (s.id.starts_with("transition:") && s.id.ends_with(&format!(">{id}")))
            })
        })
        .map(|s| {
            let mut comps = serde_json::Map::new();
            if let Some(o) = s.inputs.as_object() {
                for (k, v) in o {
                    if k == "scene"
                        && let Some(sc) = v.as_object()
                    {
                        for (k2, v2) in sc {
                            comps.insert(format!("scene.{k2}"), json!(digest(v2)));
                        }
                    } else {
                        comps.insert(k.clone(), json!(digest(v)));
                    }
                }
            }
            json!({ "id": s.id, "key": s.key, "status": s.status, "reason": s.reason, "components": comps, "inputs": s.inputs })
        })
        .collect();
    json!({ "ok": true, "key_schema": KEY_SCHEMA, "engine_version": crate::cache::ENGINE_VERSION, "units": units })
}

pub(crate) fn h(v: &Value) -> String {
    blake3::hash(serde_json::to_string(v).unwrap().as_bytes()).to_hex().to_string()
}

/// Hash every file a scene reads; opaque scenes depend on every project input.
pub(crate) fn scene_key_inputs(
    p: &Project,
    dir: &Path,
    idx: usize,
    deps: &SceneDeps,
    env: &Env,
    preset: &OutputPreset,
    capture: &str,
) -> Result<Value> {
    let s = &p.scenes[idx];
    let mut files = BTreeMap::new();
    files.insert(s.src.clone(), hash_file(&dir.join(&s.src))?);
    // Negative control only: a deliberately broken key schema must be caught by the oracle.
    let mutant_omit_reads = std::env::var("MOSIO_KEY_MUTANT").as_deref() == Ok("omit_reads");
    let reads: Vec<String> = if deps.opaque() {
        // an opaque scene has no read gate: it may load any file the asset origin serves, declared or not, so it is keyed on
        // every tracked file of the project (the revision tree, through its stat cache), not only the declared ones
        if !mutant_omit_reads {
            files.extend(crate::revision::tree_files(dir)?);
        }
        p.assets.iter().chain(p.shared.iter()).cloned().chain(p.scenes.iter().map(|x| x.src.clone())).collect()
    } else {
        deps.reads.iter().cloned().collect()
    };
    // files the scene declares in `reads.files` or names through file params are read by computed URLs
    let extra = s.reads.iter().flat_map(|r| r.files.iter().flatten().cloned()).chain(p.scene_param_files(s));
    for r in reads.into_iter().chain(extra).filter(|_| !mutant_omit_reads) {
        let f = dir.join(&r);
        // a symlink is never followed into the key (the asset origin never serves one either)
        let digest = match std::fs::symlink_metadata(&f) {
            Ok(m) if m.file_type().is_symlink() => "symlink".into(),
            Ok(m) if m.is_file() => hash_file(&f)?,
            _ => "missing".into(),
        };
        files.insert(r, digest);
    }
    let mut v = json!({
        "renderer": env.fingerprint,
        // the Rust side of rendering (capture, blending, encoding glue) and the fonts a family can fall back to
        "engine": crate::keyenv::engine_id(),
        "system_fonts": crate::keyenv::system_fonts(),
        "scene_id": s.id,
        "seed": crate::render::scene_seed(p.seed, &s.id),
        "fps": p.fps_int(), "width": p.width, "height": p.height, "dsf": preset.scale,
        "background": p.background,
        "capture": capture,
        "libraries": deps.libraries,
        "opaque": deps.opaque(),
        "files": files,
        "replay": "canonical",
        "color_pipeline": COLOR_PIPELINE,
    });
    // params the scene sees; file params are keyed by the files' content above (their value is a path)
    let params = p.scene_params(s);
    if !params.is_empty() {
        v["params"] = json!(params);
    }
    // hand-tuned time points (timing.json): only a scene with overrides gets this field, so every other key is unchanged
    if let Some(t) = p.timing.get(&s.id).filter(|t| !t.is_empty()) {
        v["timing"] = json!(t);
    }
    // only scenes that show a render artifact get this field, so every other key stays unchanged
    if !deps.renders.is_empty() {
        let r: BTreeMap<&String, Option<&String>> = deps.renders.iter().map(|id| (id, env.render_keys.get(id))).collect();
        v["renders"] = json!(r);
    }
    Ok(v)
}

pub struct Plan {
    pub segments: Vec<Segment>,
    pub total_frames: u64,
    pub ctxs: Vec<SceneCtx>,
    pub preset: OutputPreset,
    pub deps: BTreeMap<String, SceneDeps>,
    pub scene_frames: Vec<u32>,
    /// body frames per encoded piece of a scene run (`slice_frames`)
    pub slice_frames: u32,
    /// body frames per captured slice (`capture_frames`): a piece is captured as `slice_frames / capture_frames` slices
    pub capture_frames: u32,
    /// why each scene has the capture it has (`execution.capture.scenes`)
    pub capture_why: Vec<String>,
    pub slice_seek: SliceSeek,
}

/// Body frames per slice of a scene run: one GOP. A scene run longer than this is rendered as slices that separate
/// browser pages can render at once (a page starts a slice by replaying the frames before it without screenshots) and
/// that are encoded as closed-GOP pieces joined by stream copy. The length depends only on the encoder preset, never on
/// the worker count, so the encoded bytes do not either. Short slices let the pages split a run evenly.
pub(crate) fn slice_frames(preset: &OutputPreset, _fps: u32) -> u32 {
    preset.gop_frames.max(1)
}

/// Body frames per captured slice: about a second, and a divisor of the piece (`slice_frames`), so each piece is
/// captured as a few slices that separate pages render at once and that reach the piece's one encoder in order. A
/// piece stays one GOP whatever the slices, so the encoded bytes do not depend on them (nor on the worker count).
pub(crate) fn capture_frames(piece: u32, fps: u32) -> u32 {
    let piece = piece.max(1);
    let mut m = piece.div_ceil(fps.max(1)).max(1);
    while !piece.is_multiple_of(m) {
        m += 1;
    }
    piece / m
}

/// Page frames `[from, to)` of each slice of a scene run with body `start..end` in a scene of `total` frames: the
/// body is cut every `len` frames from `start`; the first slice also renders the head edge frames, the last the tail.
#[cfg(test)]
pub(crate) fn run_slices(start: u32, end: u32, total: u32, len: u32) -> Vec<(u32, u32)> {
    run_slices_in(start, end, total, len, true, true)
}

/// [`run_slices`] for one chunk of a scene (`MOSIO_CHUNK_FRAMES`): only the first chunk of a scene renders the head
/// edge frames (from frame 0), only the last the tail; a later chunk's first page replays the frames before it.
pub(crate) fn run_slices_in(start: u32, end: u32, total: u32, len: u32, first: bool, last: bool) -> Vec<(u32, u32)> {
    let n = (end - start).div_ceil(len.max(1)).max(1);
    (0..n)
        .map(|k| {
            let from = if k == 0 { if first { 0 } else { start } } else { start + k * len };
            let to = if k + 1 == n { if last { total } else { end } } else { start + (k + 1) * len };
            (from, to)
        })
        .collect()
}

/// Frames per chunk of a scene body (`MOSIO_CHUNK_FRAMES`, 0 or unset = scenes are never cut: the default). A body is
/// cut into chunks that are separate units: a split render puts them on separate instances, each chunk's first page
/// replays the frames before it without screenshots. Chunks are whole GOPs (`slice`), so the joined chunks are the
/// same pieces an uncut run would encode. A body that is not clearly longer than one chunk stays whole.
pub(crate) fn chunk_cuts(start: u32, end: u32, slice: u32, want: u32) -> Vec<(u32, u32)> {
    let body = end - start;
    let slice = slice.max(1);
    if want == 0 || body <= want + want / 2 {
        return vec![(start, end)];
    }
    // equal chunks, whole GOPs, sizes differing by at most one GOP (the last one only shorter by the body's remainder):
    // measured on a scene of heavy raster, replaying the frames before a chunk costs far less than a quarter of a captured
    // frame, so chunks that shrink to even out the replay finish later, not sooner
    let gops = body.div_ceil(slice);
    let n = body.div_ceil(want).min(gops).max(1);
    let (base, extra) = (gops / n, gops % n);
    let mut v = Vec::new();
    let mut a = start;
    for c in 0..n {
        let b = if c + 1 == n { end } else { (a + (base + u32::from(c < extra)) * slice).min(end) };
        v.push((a, b));
        a = b;
    }
    v
}

/// Target frames per chunk of `MOSIO_CHUNK_FRAMES=auto` with screenshot capture (measured on
/// 2 vCPU / 4 GiB parts: about 25 to 30 s of render per chunk, so a chunk's cold start and browser start stay small).
pub(crate) const AUTO_CHUNK_TARGET: u32 = 225;
/// Most chunks one scene body is cut into in `auto`.
pub(crate) const AUTO_CHUNK_MAX: u32 = 20;
/// Videos up to this many frames are never chunked in `auto` (the default split of `parts.rs` keeps them
/// in one part too): measured on Cloud Run, one 8 vCPU instance is as fast or faster there, and cheaper (15 s: 9.8 s and
/// Rp 53 in one instance against 38 s through plan, part and assemble).
pub(crate) const AUTO_MIN_FRAMES: u64 = 450;

/// Balanced chunk length for a body of `body` frames: `n = clamp(round(body / target), 1, 20)` equal chunks (the last
/// one takes what is left), the length rounded up to whole GOPs by [`chunk_cuts`].
pub(crate) fn balanced_chunk(body: u32) -> u32 {
    let n = ((body as f64 / AUTO_CHUNK_TARGET as f64).round() as u32).clamp(1, AUTO_CHUNK_MAX);
    body.div_ceil(n)
}

/// `MOSIO_SLICE_SEEK=direct` set explicitly: the only case where a long png scene is cut into chunks in `auto`.
pub(crate) fn slice_seek_direct() -> bool {
    std::env::var("MOSIO_SLICE_SEEK").is_ok_and(|v| v == "direct")
}

/// Frames per chunk for one scene body: `MOSIO_CHUNK_FRAMES` is a number (frames), `auto` (balanced, see
/// [`balanced_chunk`], only for videos over [`AUTO_MIN_FRAMES`]), or unset/0 (never cut).
pub(crate) fn chunk_frames_env(opts_capture: &str, body: u32, total_frames: u64) -> u32 {
    if opts_capture != "png" {
        return 0;
    }
    match std::env::var("MOSIO_CHUNK_FRAMES").ok().as_deref().map(str::trim) {
        // screenshot capture replays every frame before a chunk (a scene is not bit-exact when a page seeks straight to
        // its first frame), so a long scene is cut in `auto` only with MOSIO_SLICE_SEEK=direct:
        // measured on Cloud Run, a 60 s one-scene video took 111 s in 8 replaying chunks against 103 s in one instance
        Some("auto") if total_frames > AUTO_MIN_FRAMES && slice_seek_direct() => balanced_chunk(body),
        Some("auto") => 0,
        Some(v) => v.parse().unwrap_or(0),
        None => 0,
    }
}

impl Plan {
    /// The first scene-run segment of `scene` (its head edge frames), or `usize::MAX`.
    pub fn first_body(&self, scene: usize) -> usize {
        self.segments.iter().position(|s| matches!(s.kind, SegKind::Body { scene: x, .. } if x == scene)).unwrap_or(usize::MAX)
    }
    /// The last scene-run segment of `scene` (its tail edge frames), or `usize::MAX`.
    pub fn last_body(&self, scene: usize) -> usize {
        self.segments.iter().rposition(|s| matches!(s.kind, SegKind::Body { scene: x, .. } if x == scene)).unwrap_or(usize::MAX)
    }
    /// Whether segment `idx` is the first and the last chunk of its scene.
    pub fn roles(&self, idx: usize) -> (bool, bool) {
        match self.segments[idx].kind {
            SegKind::Body { scene, .. } => (self.first_body(scene) == idx, self.last_body(scene) == idx),
            _ => (true, true),
        }
    }
}

/// How the slices of a scene run reach their first frame (`MOSIO_SLICE_SEEK`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SliceSeek {
    /// a page that starts a slice in the middle seeks straight to its first frame
    Direct,
    /// it replays the frames before the slice without screenshots (canonical history, bit-exact against one page)
    Replay,
    /// a scene run is never split over pages
    Off,
}

/// `MOSIO_SLICE_SEEK=direct|replay|off`. Unset: direct for `--quality high` (the frames of a sliced scene can differ
/// from a single page's in compositor detail, SSIM >= 0.9997, because Chromium's raster scale depends on the frames a page
/// drew before; the bytes then also depend on which page took which slice), replay for every other capture, whose
/// contract is the lossless reference.
pub(crate) fn slice_seek(opts: &Opts) -> SliceSeek {
    match std::env::var("MOSIO_SLICE_SEEK").ok().as_deref().map(str::trim) {
        Some("direct") => SliceSeek::Direct,
        Some("replay") => SliceSeek::Replay,
        Some("off") => SliceSeek::Off,
        _ if opts.capture_requested == "high" || opts.capture == crate::cli::MASTER_CAPTURE => SliceSeek::Direct,
        _ => SliceSeek::Replay,
    }
}

/// The capture every scene gets and why: the requested one, except that a transparent background cannot be JPEG.
pub(crate) fn capture_of(requested: &str, transparent: bool) -> (String, &'static str) {
    if transparent && requested.starts_with("jpeg:") {
        ("png".into(), "transparent background needs alpha, which JPEG has none of")
    } else {
        (requested.into(), "as requested")
    }
}

/// The capture of each scene and why: always the requested one (`--quality master` is JPEG q95 for every scene; only
/// `--quality lossless` / `--capture png` gives PNG). A transparent background needs alpha, which JPEG has none of, so
/// such a project captures PNG (as `SceneCtx::new` does).
fn scene_captures(
    (p, dir): (&Project, &Path),
    env: &Env,
    opts: &Opts,
    deps: &BTreeMap<String, compile::SceneDeps>,
    preset: &OutputPreset,
) -> Result<Vec<(Value, String, String)>> {
    let (capture, why) = capture_of(&opts.capture, p.background == "transparent");
    (0..p.scenes.len())
        .map(|i| {
            let id = &p.scenes[i].id;
            let mut key = scene_key_inputs(p, dir, i, &deps[id], env, preset, &capture)?;
            // only another renderer adds this field, so every key of Chromium's is unchanged
            if let Some(k) = opts.scene_keys.get(id) {
                key["mnext"] = k.clone();
            }
            Ok((key, capture.clone(), why.to_string()))
        })
        .collect()
}

pub fn plan(p: &Project, dir: &Path, env: &Env, cache: Option<&Cache>, opts: &Opts) -> Result<Plan> {
    let mut preset = OutputPreset::from_project(&p.output, &opts.preset, p.fps_int())?;
    preset.hw = opts.hw.clone();
    if opts.capture_requested == "fast" {
        preset.speed_up_for_draft();
    }
    if opts.fast {
        preset.make_fast();
    }
    let deps = compile::all_deps(p, dir)?;
    let enc = json!({ "preset": preset.key(), "ffmpeg": env.ffmpeg_build_id });
    let captures = scene_captures((p, dir), env, opts, &deps, &preset)?;
    let scene_inputs: Vec<Value> = captures.iter().map(|c| c.0.clone()).collect();
    let tlen = |a: &str, b: &str| p.transitions.iter().find(|t| t.from == a && t.to == b);
    let n = p.scenes.len();
    let slice = slice_frames(&preset, p.fps_int());
    // pass 1: scene runs. A run renders the whole scene in canonical history (docs/ARCHITECTURE.md): its body segment
    // plus head/tail edge frames for the neighbouring transitions.
    let mut bodies: Vec<Segment> = Vec::new();
    // per scene: its first and last body segment in `bodies`
    let mut scene_body: Vec<(usize, usize)> = Vec::new();
    for i in 0..n {
        let s = &p.scenes[i];
        let t_in = if i > 0 { tlen(&p.scenes[i - 1].id, &s.id).map_or(0, |t| t.frames) } else { 0 };
        let t_out = if i + 1 < n { tlen(&s.id, &p.scenes[i + 1].id).map_or(0, |t| t.frames) } else { 0 };
        let end = s.frames - t_out;
        if end <= t_in {
            bail!("E_SCENE_FRAMES: scene '{}' is shorter than its transitions", s.id);
        }
        let cuts = chunk_cuts(t_in, end, slice, chunk_frames_env(&opts.capture, end - t_in, p.total_frames()));
        let chunked = cuts.len() > 1;
        let nchunks = cuts.len();
        for (c, &(cs, ce)) in cuts.iter().enumerate() {
            let mut inputs = json!({ "v": VER, "schema": KEY_SCHEMA, "unit": "scene_run", "scene": scene_inputs[i], "scene_frames": s.frames, "range": [cs, ce], "encoder": enc });
            // a sliced body is encoded in closed-GOP pieces: other bytes than one piece, so another key. A body of one
            // slice keeps the key (and the bytes) it always had
            if ce - cs > slice || chunked {
                inputs["slice"] = json!(slice);
            }
            // a page that seeks straight into a slice is not bit-exact against one that replays to it: separate entries
            if slice_seek(opts) == SliceSeek::Direct {
                inputs["slice_seek"] = json!("direct");
            }
            if chunked {
                // the head and tail edge frames an entry holds depend on which chunk it is
                inputs["chunk"] = json!([c, nchunks, t_in, end]);
            }
            bodies.push(Segment {
                id: if chunked { format!("body:{}#{c}", s.id) } else { format!("body:{}", s.id) },
                key: h(&inputs),
                inputs,
                kind: SegKind::Body { scene: i, start: cs, end: ce },
                frames: ce - cs,
                status: String::new(),
                reason: String::new(),
            });
        }
        scene_body.push((bodies.len() - nchunks, bodies.len() - 1));
    }
    // pass 2: timeline order, transitions keyed on both neighbours' scene-run keys (they consume their edge frames)
    let mut segs = Vec::new();
    for i in 0..n {
        segs.extend(bodies[scene_body[i].0..=scene_body[i].1].iter().cloned());
        if i + 1 < n
            && let Some(t) = tlen(&p.scenes[i].id, &p.scenes[i + 1].id)
        {
            let a_start = p.scenes[i].frames - t.frames;
            let inputs = json!({ "v": VER, "schema": KEY_SCHEMA, "unit": "transition", "effect": t.effect(), "frames": t.frames,
                "a_run": bodies[scene_body[i].1].key, "b_run": bodies[scene_body[i + 1].0].key, "encoder": enc });
            segs.push(Segment {
                id: format!("transition:{}>{}", p.scenes[i].id, p.scenes[i + 1].id),
                key: h(&inputs),
                inputs,
                kind: SegKind::Transition { a: i, b: i + 1, effect: t.effect().to_string(), frames: t.frames, a_start },
                frames: t.frames,
                status: String::new(),
                reason: String::new(),
            });
        }
    }
    // status + reason (compare with the previous render's inputs, by segment id)
    let prev: HashMap<String, Value> = std::fs::read(dir.join(&opts.last_render))
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .and_then(|v| v["segments"].as_array().cloned())
        .map(|a| a.into_iter().filter_map(|s| Some((s["id"].as_str()?.to_string(), s["inputs"].clone()))).collect())
        .unwrap_or_default();
    for s in &mut segs {
        let hit = !opts.no_cache && !opts.fresh && cache.is_some_and(|c| c.get(&s.key).is_some());
        s.status = if hit { "hit" } else { "miss" }.into();
        s.reason = if hit {
            "cached (identical inputs)".into()
        } else if opts.no_cache {
            "clean render requested".into()
        } else if opts.fresh {
            "fresh render requested (--fresh)".into()
        } else {
            match prev.get(&s.id) {
                None if prev.is_empty() => "no previous render".into(),
                None => "new unit (scene order or transition changed)".into(),
                Some(old) => explain(old, &s.inputs).unwrap_or_else(|| "not in cache".into()),
            }
        };
    }
    // (a scale Chromium has no frames for stops the render, not the plan: `export_inner`)
    let dsf = crate::render::device_scale(p.width, p.height, preset.scale).map_or(preset.scale, |d| d.0);
    let seek = slice_seek(opts);
    let ctxs = p
        .scenes
        .iter()
        .zip(&captures)
        .map(|(s, c)| {
            let mut ctx = SceneCtx::new(p, s, &deps[&s.id], dsf, opts.timeout_ms, &c.1);
            ctx.direct = seek == SliceSeek::Direct;
            ctx
        })
        .collect();
    Ok(Plan {
        total_frames: p.total_frames(),
        segments: segs,
        ctxs,
        preset,
        deps,
        scene_frames: p.scenes.iter().map(|s| s.frames).collect(),
        slice_frames: slice,
        capture_frames: capture_frames(slice, p.fps_int()),
        capture_why: captures.into_iter().map(|c| c.2).collect(),
        slice_seek: seek,
    })
}

/// Human/agent-readable reason why a unit's inputs changed.
pub(crate) fn explain(old: &Value, new: &Value) -> Option<String> {
    let mut out = Vec::new();
    fn walk(path: &str, a: &Value, b: &Value, out: &mut Vec<String>) {
        if a == b {
            return;
        }
        match (a, b) {
            (Value::Object(x), Value::Object(y)) => {
                for k in x.keys().chain(y.keys().filter(|k| !x.contains_key(*k))) {
                    let p = if path.is_empty() { k.clone() } else { format!("{path}.{k}") };
                    walk(&p, x.get(k).unwrap_or(&Value::Null), y.get(k).unwrap_or(&Value::Null), out);
                }
            }
            _ => out.push(path.to_string()),
        }
    }
    walk("", old, new, &mut out);
    if out.is_empty() {
        return None;
    }
    let pretty: Vec<String> = out
        .iter()
        .map(|p| {
            if let Some(f) = p.split(".files.").nth(1) {
                format!("{} changed", f)
            } else if p.ends_with("range") {
                format!("{p} changed (scene length or transition)")
            } else {
                format!("{p} changed")
            }
        })
        .collect();
    Some(pretty.join("; "))
}
