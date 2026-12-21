//! Split render: `mosio render P --plan` divides the timeline into K parts, `--part N` renders one part, and
//! `mosio render-assemble` joins the parts by stream copy and mixes the audio once.
//!
//! The units are the export's own cache units (scene runs and transition spans), so a part boundary is always a
//! unit boundary: every unit is an independently encoded closed-GOP segment with the same encoder settings, which is
//! exactly what makes the final concat a stream copy. A transition blends the tail of scene A with the head of scene
//! B; when a cut falls next to one, the part that owns the transition re-renders only the edge frames of the
//! neighbour it does not own (its "halo"). The plan carries a content hash over every unit key (which already holds
//! the renderer fingerprint, encoder settings and the content of every file a scene reads), the frame counts, the
//! preset and the audio inputs, so a part rendered from another project state or another engine build is refused.

use crate::export::{Plan, SegKind, h};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::ops::Range;
use std::path::{Path, PathBuf};

pub const PLAN_SCHEMA: &str = "mosio.render-plan/1";
pub const PART_SCHEMA: &str = "mosio.render-part/1";

/// Default most output frames per part (10 s at 30 fps): every part pays its own browser start (5 to 7 s on Cloud Run),
/// so smaller parts cost more than they save. A part may exceed it only when a single unit does.
pub const DEFAULT_MAX_FRAMES: u32 = 300;
const MAX_PARTS: usize = 256;
/// Relative cost of one transition frame (a blend and an encode, no browser) against one scene frame.
const TRANSITION_WEIGHT: f64 = 0.2;
/// Relative cost of a scene frame that runs a 3D library (software WebGL) against a plain HTML frame.
const WEBGL_WEIGHT: f64 = 3.0;
/// Relative cost of replaying a frame before a chunk of a cut scene (no screenshot) against capturing one: about 0.1 on a
/// raster-heavy scene (docs/deploy/CLOUD-RUN.md, "Engine speed").
const REPLAY_COST: f64 = 0.1;
/// The same for a scene that seeks straight to its first frame (`"seek": "direct"`): only the tween warm-up frames.
const DIRECT_REPLAY_COST: f64 = 0.02;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Unit {
    pub id: String,
    pub frames: u32,
    /// estimated cost in plain-frame equivalents
    pub cost: f64,
    pub key: String,
    /// the segment cache the plan was made against holds this unit (docs/design/SEGMENT-CACHE.md)
    #[serde(default)]
    pub cached: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PartEntry {
    pub index: usize,
    /// units `first_unit..end_unit` of `units`
    pub first_unit: usize,
    pub end_unit: usize,
    pub units: Vec<String>,
    pub first_frame: u64,
    pub frames: u64,
    pub est_cost: f64,
    /// scenes whose edge frames this part re-renders for a transition it owns (their body belongs to another part)
    pub halo: Vec<String>,
    /// every unit of this part is in the segment cache: nothing to render, the assembler reads them from the cache
    #[serde(default)]
    pub cached: bool,
    /// the cache keys a worker needs before it renders this part: its own units, and the scene runs whose edge frames
    /// its transitions blend (a remote cache is synced for exactly these)
    #[serde(default)]
    pub keys: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlanFile {
    pub schema: String,
    pub content_hash: String,
    pub project: String,
    pub video: String,
    pub preset_name: String,
    pub preset: String,
    pub container: String,
    /// the project's audio inputs (path, content hash, start frame, gain): mixed once, by the assembler
    pub audio: Value,
    pub ffmpeg: String,
    pub fps: u32,
    pub width: u32,
    pub height: u32,
    pub total_frames: u64,
    /// how the parts capture: "png" (lossless screenshots) or "jpeg:Q" (JPEG screenshots, `--quality master`/`fast`);
    /// x264 parts either way. Absent in older plans = png.
    #[serde(default = "png_capture", skip_serializing_if = "is_png_capture")]
    pub capture: String,
    /// what the render asked for (`master`, `fast`, ...): a part captures its scenes the way the plan was made
    /// (`export::scene_capture`). Absent = the capture itself.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub capture_requested: String,
    pub requested: Value,
    pub units: Vec<Unit>,
    pub parts: Vec<PartEntry>,
    pub estimate: Value,
    #[serde(default)]
    pub warnings: Vec<String>,
    /// `{ checked, units_cached, parts_cached }` when the plan was made against a cache; never part of `content_hash`
    #[serde(default)]
    pub cache: Value,
}

fn png_capture() -> String {
    "png".into()
}

fn is_png_capture(c: &String) -> bool {
    c == "png"
}

/// Which part of a plan one export renders.
pub struct PartSel {
    pub file: PlanFile,
    pub index: usize,
}

impl PartSel {
    pub fn entry(&self) -> &PartEntry {
        &self.file.parts[self.index]
    }
    pub fn range(&self) -> Range<usize> {
        self.entry().first_unit..self.entry().end_unit
    }
}

/// Sidecar of a rendered part (`<part>.part.json`), read by the assembler.
#[derive(Debug, Serialize, Deserialize)]
pub struct PartMeta {
    pub schema: String,
    pub content_hash: String,
    pub index: usize,
    pub parts: usize,
    pub first_frame: u64,
    pub frames: u64,
    pub container: String,
    pub bytes: u64,
    /// BLAKE3 of the part file
    pub blake3: String,
}

pub fn meta_path(part: &Path) -> PathBuf {
    part.with_extension("part.json")
}

pub fn frames_path(part: &Path) -> PathBuf {
    part.with_extension("frames.json")
}

fn weight(plan: &Plan, scene: usize) -> f64 {
    let id = &plan.ctxs[scene].id;
    if plan.deps.get(id).is_some_and(|d| d.libraries.iter().any(|l| l.starts_with("three"))) { WEBGL_WEIGHT } else { 1.0 }
}

/// The unit costs. A scene run renders every frame of its scene; a chunk of a cut scene renders its own frames
/// (plus its edge frames when it is the first or last chunk) and replays the frames before it, about a quarter of a
/// captured frame each (`REPLAY_PER_FRAME` in the export).
fn unit_costs(plan: &Plan) -> Vec<f64> {
    plan.segments
        .iter()
        .enumerate()
        .map(|(i, s)| match &s.kind {
            SegKind::Body { scene, start, end } => {
                let (first, last) = plan.roles(i);
                let w = weight(plan, *scene);
                if first && last {
                    plan.scene_frames[*scene] as f64 * w
                } else {
                    let from = if first { 0 } else { *start };
                    let to = if last { plan.scene_frames[*scene] } else { *end };
                    ((to - from) as f64
                        + if first { 0.0 } else { *start as f64 * if plan.ctxs[*scene].direct { DIRECT_REPLAY_COST } else { REPLAY_COST } })
                        * w
                }
            }
            SegKind::Transition { frames, .. } => *frames as f64 * TRANSITION_WEIGHT,
        })
        .collect()
}

/// The scene-run units outside `range` whose edge frames a transition inside it needs: the last chunk of scene a, the
/// first chunk of scene b.
fn halo_bodies(plan: &Plan, range: &Range<usize>) -> Vec<usize> {
    let mut out = Vec::new();
    for i in range.clone() {
        if let SegKind::Transition { a, b, .. } = &plan.segments[i].kind {
            for bi in [plan.last_body(*a), plan.first_body(*b)] {
                if !range.contains(&bi) && !out.contains(&bi) {
                    out.push(bi);
                }
            }
        }
    }
    out
}

/// The scenes whose bodies lie outside `range` but whose edge frames a transition inside it needs.
pub fn halo_scenes(plan: &Plan, range: &Range<usize>) -> Vec<usize> {
    let mut out = Vec::new();
    for bi in halo_bodies(plan, range) {
        if let SegKind::Body { scene, .. } = plan.segments[bi].kind
            && !out.contains(&scene)
        {
            out.push(scene);
        }
    }
    out
}

fn halo_cost(plan: &Plan, range: &Range<usize>) -> f64 {
    let mut c = 0.0;
    for i in range.clone() {
        if let SegKind::Transition { a, b, frames, .. } = &plan.segments[i].kind {
            for (bi, sc) in [(plan.last_body(*a), *a), (plan.first_body(*b), *b)] {
                if !range.contains(&bi) {
                    c += *frames as f64 * weight(plan, sc);
                }
            }
        }
    }
    c
}

fn audio_digest(p: &crate::project::Project, dir: &Path) -> Result<Value> {
    p.audio
        .iter()
        .map(|a| Ok(json!([a.src, crate::cache::hash_file(&dir.join(&a.src))?, a.start_frame, a.gain_db])))
        .collect::<Result<Vec<_>>>()
        .map(Value::from)
}

/// The identity of everything a render of this project produces.
pub fn content_hash(plan: &Plan, p: &crate::project::Project, dir: &Path, capture: &str) -> Result<String> {
    let segs: Vec<Value> = plan.segments.iter().map(|s| json!([s.id, s.key, s.frames])).collect();
    let mut v = json!({
        "schema": PLAN_SCHEMA, "segments": segs, "total_frames": plan.total_frames, "preset": plan.preset.key(),
        "fps": p.fps_int(), "width": p.width, "height": p.height, "audio": audio_digest(p, dir)?,
    });
    // a png plan keeps the hash it always had
    if capture != "png" {
        v["capture"] = json!(capture);
    }
    Ok(h(&v))
}

fn bounds(cuts: &[usize], n: usize) -> Vec<Range<usize>> {
    let mut v = Vec::new();
    let mut s = 0;
    for &c in cuts.iter().chain(std::iter::once(&n)) {
        v.push(s..c);
        s = c;
    }
    v
}

/// Best split of the units into `k` contiguous parts: minimises the most expensive part (halo included), among the
/// splits whose parts all fit `max_frames` (a single unit is allowed to exceed it). `None` when `k` parts cannot.
fn split_into(plan: &Plan, costs: &[f64], k: usize, max_frames: Option<u32>) -> Option<Vec<Range<usize>>> {
    let n = plan.segments.len();
    let frames: Vec<u64> = plan.segments.iter().map(|s| s.frames as u64).collect();
    let part_cost = |r: &Range<usize>| costs[r.clone()].iter().sum::<f64>() + halo_cost(plan, r);
    let fits = |r: &Range<usize>| max_frames.is_none_or(|m| r.len() == 1 || frames[r.clone()].iter().sum::<u64>() <= m as u64);
    // dp[j][i]: the best (smallest) maximum cost when the first i units form j parts
    let inf = f64::INFINITY;
    let mut dp = vec![vec![inf; n + 1]; k + 1];
    let mut cut = vec![vec![0usize; n + 1]; k + 1];
    dp[0][0] = 0.0;
    for j in 1..=k {
        for i in j..=n {
            for s in (j - 1)..i {
                let r = s..i;
                if dp[j - 1][s].is_infinite() || !fits(&r) {
                    continue;
                }
                let v = dp[j - 1][s].max(part_cost(&r));
                if v < dp[j][i] {
                    dp[j][i] = v;
                    cut[j][i] = s;
                }
            }
        }
    }
    if dp[k][n].is_infinite() {
        return None;
    }
    let mut cuts = Vec::new();
    let (mut i, mut j) = (n, k);
    while j > 1 {
        i = cut[j][i];
        cuts.push(i);
        j -= 1;
    }
    cuts.reverse();
    Some(bounds(&cuts, n))
}

/// What a plan is made for.
pub struct PlanReq<'a> {
    pub ffmpeg: &'a str,
    pub video: &'a str,
    pub preset_name: &'a str,
    pub parts: Option<usize>,
    pub max_frames: Option<u32>,
    /// "png" or "jpeg:Q" (see `PlanFile::capture`)
    pub capture: &'a str,
    /// what the render asked for (see `PlanFile::capture_requested`)
    pub capture_requested: &'a str,
    /// keys the segment cache holds (verified), when the plan is made against one
    pub cached: Option<&'a HashSet<String>>,
}

/// Build the plan file. `parts` is the target part count; `max_frames` the most output frames a part may hold. With
/// both, `max_frames` can only raise the count; with neither, the default is `max_frames = DEFAULT_MAX_FRAMES`.
pub fn make_plan(plan: &Plan, p: &crate::project::Project, dir: &Path, req: &PlanReq) -> Result<PlanFile> {
    let PlanReq { ffmpeg, video, preset_name, parts, max_frames, capture, capture_requested, cached } = *req;
    let is_cached = |k: &str| cached.is_some_and(|c| c.contains(k));
    ensure!(parts != Some(0), "E_SPLIT_ARGS: --parts must be at least 1");
    ensure!(max_frames != Some(0), "E_SPLIT_ARGS: --max-frames must be at least 1");
    let n = plan.segments.len();
    ensure!(n > 0, "E_SPLIT_ARGS: the project has no units to split");
    let costs = unit_costs(plan);
    let mut warnings = Vec::new();
    let max_frames_eff = match (parts, max_frames) {
        (None, None) => Some(DEFAULT_MAX_FRAMES),
        (_, m) => m,
    };
    // short video, nothing asked for: one part, the browser start of a second part would cost more than it saves
    let single = parts.is_none() && max_frames.is_none() && plan.total_frames <= DEFAULT_MAX_FRAMES as u64 * 3 / 2;
    let want = if single { 1 } else { parts.unwrap_or(1).min(MAX_PARTS) };
    let max_frames_eff = if single { None } else { max_frames_eff };
    if parts.is_some_and(|k| k > n) {
        warnings.push(format!("--parts {} exceeds the {n} units of this timeline: planned {n}", parts.unwrap_or(0)));
    }
    let mut chosen = None;
    for k in want.min(n)..=n.min(MAX_PARTS) {
        if let Some(r) = split_into(plan, &costs, k, max_frames_eff) {
            chosen = Some(r);
            break;
        }
    }
    let ranges = chosen.context("E_SPLIT_ARGS: no split fits --max-frames (more than 256 parts)")?;
    if parts.is_some_and(|k| ranges.len() > k.min(n)) {
        warnings.push(format!("--max-frames {} raised the part count to {}", max_frames.unwrap_or(0), ranges.len()));
    }
    if let Some(m) = max_frames_eff {
        for r in ranges.iter().filter(|r| r.len() == 1) {
            let s = &plan.segments[r.start];
            if s.frames > m {
                warnings.push(format!("unit {} has {} frames, over --max-frames {m}: a scene is never split inside", s.id, s.frames));
            }
        }
    }
    let units: Vec<Unit> = plan
        .segments
        .iter()
        .zip(&costs)
        .map(|(s, c)| Unit { id: s.id.clone(), frames: s.frames, cost: round1(*c), key: s.key.clone(), cached: is_cached(&s.key) })
        .collect();
    let mut first_frame = 0u64;
    let mut entries = Vec::new();
    for (index, r) in ranges.iter().enumerate() {
        let fr: u64 = plan.segments[r.clone()].iter().map(|s| s.frames as u64).sum();
        let halo_sc = halo_scenes(plan, r);
        let halo = halo_sc.iter().map(|&sc| plan.ctxs[sc].id.clone()).collect();
        let mut keys: Vec<String> = plan.segments[r.clone()].iter().map(|s| s.key.clone()).collect();
        keys.extend(halo_bodies(plan, r).iter().map(|&bi| plan.segments[bi].key.clone()));
        let part_cached = cached.is_some() && plan.segments[r.clone()].iter().all(|s| is_cached(&s.key));
        entries.push(PartEntry {
            index,
            first_unit: r.start,
            end_unit: r.end,
            units: plan.segments[r.clone()].iter().map(|s| s.id.clone()).collect(),
            first_frame,
            frames: fr,
            est_cost: round1(costs[r.clone()].iter().sum::<f64>() + halo_cost(plan, r)),
            halo,
            cached: part_cached,
            keys,
        });
        first_frame += fr;
    }
    let cache_summary = match cached {
        Some(_) => json!({
            "checked": true,
            "units_cached": units.iter().filter(|u| u.cached).count(),
            "parts_cached": entries.iter().filter(|e| e.cached).count(),
        }),
        None => Value::Null,
    };
    let serial: f64 = costs.iter().sum();
    let heaviest = entries.iter().map(|e| e.est_cost).fold(0.0, f64::max);
    Ok(PlanFile {
        schema: PLAN_SCHEMA.into(),
        content_hash: content_hash(plan, p, dir, capture)?,
        project: p.name.clone(),
        video: video.into(),
        preset_name: preset_name.into(),
        preset: plan.preset.key(),
        audio: audio_digest(p, dir)?,
        container: plan.preset.container().into(),
        ffmpeg: ffmpeg.into(),
        capture: capture.into(),
        capture_requested: capture_requested.into(),
        fps: p.fps_int(),
        width: p.width,
        height: p.height,
        total_frames: plan.total_frames,
        requested: json!({ "parts": parts, "max_frames": max_frames, "max_frames_applied": max_frames_eff }),
        units,
        estimate: json!({
            "unit": "plain scene frames (a 3D-library frame counts 3, a transition frame 0.2)",
            "serial_cost": round1(serial),
            "heaviest_part_cost": round1(heaviest),
            "speedup": if heaviest > 0.0 { round1(serial / heaviest) } else { 1.0 },
            "note": "relative estimate from frame counts, not a timing; the frames of the other parts' scenes that a part's transitions need are included",
        }),
        parts: entries,
        warnings,
        cache: cache_summary,
    })
}

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

pub fn read_plan(path: &Path) -> Result<PlanFile> {
    let b = std::fs::read(path).with_context(|| format!("E_SPLIT_PLAN: cannot read the plan {}", path.display()))?;
    ensure!(b.len() <= 8 << 20, "E_SPLIT_PLAN: {} is larger than 8 MiB", path.display());
    let f: PlanFile =
        serde_json::from_slice(&b).map_err(|e| anyhow::anyhow!("E_SPLIT_PLAN: {} is not a render plan: {e}", path.display()))?;
    ensure!(f.schema == PLAN_SCHEMA, "E_SPLIT_PLAN: {} has schema {}, expected {PLAN_SCHEMA}", path.display(), f.schema);
    ensure!(
        f.capture == "png" || f.capture.starts_with("jpeg:"),
        "E_SPLIT_PLAN: {} was made for the removed '{}' capture; make a new plan",
        path.display(),
        f.capture
    );
    // the parts must tile the units exactly
    let mut at = 0usize;
    for (i, e) in f.parts.iter().enumerate() {
        ensure!(
            e.index == i && e.first_unit == at && e.end_unit > e.first_unit,
            "E_SPLIT_PLAN: the parts of {} do not tile its units",
            path.display()
        );
        at = e.end_unit;
    }
    ensure!(at == f.units.len(), "E_SPLIT_PLAN: the parts of {} do not cover every unit", path.display());
    Ok(f)
}

/// Refuse a plan made for another project state, preset or engine build.
pub fn verify(file: &PlanFile, plan: &Plan, p: &crate::project::Project, dir: &Path) -> Result<()> {
    let now = content_hash(plan, p, dir, &file.capture)?;
    ensure!(
        now == file.content_hash && file.units.len() == plan.segments.len(),
        "E_SPLIT_MISMATCH: the plan was made for content {} but this project, preset or renderer is {}; make a new plan",
        &file.content_hash[..12.min(file.content_hash.len())],
        &now[..12]
    );
    Ok(())
}

pub fn write_meta(file: &PlanFile, index: usize, part: &Path) -> Result<PartMeta> {
    let e = &file.parts[index];
    let md = std::fs::metadata(part).with_context(|| format!("E_OUTPUT: part {} was not written", part.display()))?;
    let meta = PartMeta {
        schema: PART_SCHEMA.into(),
        content_hash: file.content_hash.clone(),
        index,
        parts: file.parts.len(),
        first_frame: e.first_frame,
        frames: e.frames,
        container: file.container.clone(),
        bytes: md.len(),
        blake3: crate::cache::hash_file(part)?,
    };
    let st = crate::lifecycle::Staged::next_to(&meta_path(part))?;
    std::fs::write(st.path(), serde_json::to_vec_pretty(&meta)?)?;
    st.publish(&meta_path(part))?;
    Ok(meta)
}

/// One checked part for the assembler: its file, and the frame hashes of its sidecar.
pub struct Checked {
    pub path: PathBuf,
    pub frames: Vec<String>,
}

/// One cached unit as the assembler joins it: the segment blob and its frame hashes.
pub type CachedUnit = (PathBuf, Vec<String>);

/// The segments of one plan part as the cache holds them (blob path and frame hashes per unit, in order), or `None`
/// when any unit is missing, corrupt (a blob is re-hashed on read) or has another frame count than the plan.
pub fn cached_units(cache: &crate::cache::Cache, file: &PlanFile, e: &PartEntry) -> Option<Vec<CachedUnit>> {
    file.units[e.first_unit..e.end_unit]
        .iter()
        .map(|u| {
            let (entry, blob) = cache.get(&u.key)?;
            (entry.frames.len() as u32 == u.frames).then_some((blob, entry.frames))
        })
        .collect()
}

/// Every part named at most once, each made for this plan, with the bytes it was written with and the frames the plan
/// expects. A part may be left out (`None`) only where `optional` says its segments are in the cache.
pub fn check_parts(file: &PlanFile, paths: &[PathBuf], optional: &[bool]) -> Result<Vec<Option<Checked>>> {
    let mut slots: Vec<Option<Checked>> = (0..file.parts.len()).map(|_| None).collect();
    for path in paths {
        let mp = meta_path(path);
        let meta: PartMeta = serde_json::from_slice(
            &std::fs::read(&mp).with_context(|| format!("E_SPLIT_PART: {} has no {} next to it", path.display(), mp.display()))?,
        )
        .map_err(|e| anyhow::anyhow!("E_SPLIT_PART: {} is not a part description: {e}", mp.display()))?;
        ensure!(meta.schema == PART_SCHEMA, "E_SPLIT_PART: {} has schema {}", mp.display(), meta.schema);
        ensure!(
            meta.content_hash == file.content_hash,
            "E_SPLIT_MISMATCH: {} was rendered for another plan (content {} not {})",
            path.display(),
            &meta.content_hash[..12.min(meta.content_hash.len())],
            &file.content_hash[..12.min(file.content_hash.len())]
        );
        let Some(e) = file.parts.get(meta.index) else {
            bail!("E_SPLIT_PART: {} claims part {} of a {}-part plan", path.display(), meta.index, file.parts.len())
        };
        ensure!(
            meta.frames == e.frames && meta.first_frame == e.first_frame,
            "E_SPLIT_PART: {} does not match plan part {}",
            path.display(),
            meta.index
        );
        ensure!(slots[meta.index].is_none(), "E_SPLIT_PART: part {} is given twice", meta.index);
        ensure!(
            std::fs::metadata(path).map(|m| m.len()).ok() == Some(meta.bytes) && crate::cache::hash_file(path)? == meta.blake3,
            "E_SPLIT_PART: {} changed after it was rendered (size or hash differs from {})",
            path.display(),
            mp.display()
        );
        let fm: crate::oracle::HashManifest = serde_json::from_slice(
            &std::fs::read(frames_path(path)).with_context(|| format!("E_SPLIT_PART: {} has no frames manifest", path.display()))?,
        )
        .map_err(|e| anyhow::anyhow!("E_SPLIT_PART: the frames manifest of {} is unreadable: {e}", path.display()))?;
        ensure!(
            fm.frames.len() as u64 == e.frames,
            "E_SPLIT_PART: the frames manifest of {} lists {} frames, expected {}",
            path.display(),
            fm.frames.len(),
            e.frames
        );
        slots[meta.index] = Some(Checked { path: path.clone(), frames: fm.frames });
    }
    let missing: Vec<usize> = slots.iter().enumerate().filter(|(i, s)| s.is_none() && !optional[*i]).map(|(i, _)| i).collect();
    ensure!(
        missing.is_empty(),
        "E_SPLIT_PART: part(s) {missing:?} of {} are missing (and their segments are not all in the cache)",
        file.parts.len()
    );
    Ok(slots)
}

/// `mosio render-assemble`: join the parts by stream copy, mix the audio once over the whole timeline, and write the
/// video and its frame manifest (the hashes the parts reported, in order, plus the PCM hash of the mix). With a
/// segment `cache`, a part whose units are all in it is read from there (and needs no part file); when that holds for
/// every part the join is the very concat a single render does, so the bytes are the same.
pub fn assemble(
    p: &crate::project::Project,
    dir: &Path,
    file: &PlanFile,
    part_paths: &[PathBuf],
    out: &Path,
    cache: Option<&crate::cache::Cache>,
    cancel: &crate::lifecycle::CancelToken,
) -> Result<Value> {
    use crate::encode;
    let t0 = std::time::Instant::now();
    let preset = encode::OutputPreset::from_project(&p.output, &file.preset_name, p.fps_int())?;
    ensure!(
        preset.key() == file.preset
            && p.fps_int() == file.fps
            && p.width == file.width
            && p.height == file.height
            && p.total_frames() == file.total_frames
            && audio_digest(p, dir)? == file.audio,
        "E_SPLIT_MISMATCH: the project (size, length, preset or audio) is not the one the plan was made for; make a new plan"
    );
    ensure!(
        encode::ffmpeg_build_id()? == file.ffmpeg,
        "E_SPLIT_MISMATCH: this FFmpeg build is not the one that rendered the parts ({})",
        file.ffmpeg
    );
    let from_cache: Vec<Option<Vec<CachedUnit>>> = file.parts.iter().map(|e| cache.and_then(|c| cached_units(c, file, e))).collect();
    let optional: Vec<bool> = from_cache.iter().map(Option::is_some).collect();
    let parts = check_parts(file, part_paths, &optional)?;
    let (mut files, mut frames, mut cached_parts): (Vec<PathBuf>, Vec<String>, usize) = (Vec::new(), Vec::new(), 0);
    for (c, units) in parts.into_iter().zip(from_cache) {
        match (units, c) {
            (Some(units), _) => {
                cached_parts += 1;
                for (blob, fr) in units {
                    files.push(blob);
                    frames.extend(fr);
                }
            }
            (None, Some(c)) => {
                files.push(c.path);
                frames.extend(c.frames);
            }
            (None, None) => unreachable!("check_parts refuses a missing part that is not cached"),
        }
    }
    let work_dir = crate::lifecycle::TempDir::new("mosio-assemble-")?;
    let work = work_dir.path();
    crate::lifecycle::sweep_stale_temp(&std::env::temp_dir());
    if let Some(parent) = out.parent().filter(|p| !p.as_os_str().is_empty()) {
        crate::lifecycle::sweep_stale_staged(parent);
        std::fs::create_dir_all(parent).with_context(|| format!("E_OUTPUT: cannot create the output directory {}", parent.display()))?;
    }
    let t = std::time::Instant::now();
    let (audio, loudness) = crate::export::mix_project_audio(p, dir, file.total_frames, &preset, work, cancel)?;
    let audio_mix_ms = t.elapsed().as_secs_f64() * 1000.0;
    crate::lifecycle::checkpoint(cancel, "finalize")?;
    let manifest_path = out.with_extension("frames.json");
    let (video_st, manifest_st) = (crate::lifecycle::Staged::next_to(out)?, crate::lifecycle::Staged::next_to(&manifest_path)?);
    let t = std::time::Instant::now();
    encode::concat_mux(&files, audio.as_ref().map(|a| a.0.as_path()), &preset, video_st.path(), work, cancel)?;
    let concat_mux_ms = t.elapsed().as_secs_f64() * 1000.0;
    ensure!(
        frames.len() as u64 == file.total_frames,
        "E_SPLIT_PART: the parts hold {} frames, the plan {}",
        frames.len(),
        file.total_frames
    );
    let manifest = crate::oracle::HashManifest {
        schema: 1,
        kind: "raw-rgba".into(),
        source: out.display().to_string(),
        width: file.width,
        height: file.height,
        frames,
        audio_pcm: audio.as_ref().map(|a| a.1.clone()),
        audio_samples: audio.as_ref().map(|_| file.total_frames * 48000 / file.fps as u64),
    };
    std::fs::write(manifest_st.path(), serde_json::to_vec(&manifest)?)?;
    crate::lifecycle::checkpoint(cancel, "finalize")?;
    crate::lifecycle::publish_video_and_sidecars(video_st, out, vec![(manifest_st, &manifest_path)])?;
    Ok(json!({
        "ok": true,
        "output": out,
        "frames_manifest": manifest_path,
        "total_frames": file.total_frames,
        "parts": file.parts.len(),
        "parts_from_cache": cached_parts,
        "content_hash": file.content_hash,
        "audio_pcm": audio.map(|a| a.1),
        "loudness": loudness,
        "profile": { "wall_ms": t0.elapsed().as_secs_f64() * 1000.0, "audio_mix_ms": audio_mix_ms, "concat_mux_ms": concat_mux_ms },
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bounds_of(v: &[Range<usize>]) -> Vec<(usize, usize)> {
        v.iter().map(|r| (r.start, r.end)).collect()
    }

    #[test]
    fn bounds_tile_the_units() {
        assert_eq!(bounds_of(&bounds(&[2, 5], 8)), vec![(0, 2), (2, 5), (5, 8)]);
        assert_eq!(bounds_of(&bounds(&[], 3)), vec![(0, 3)]);
    }

    #[test]
    fn a_part_sidecar_sits_next_to_the_part() {
        let p = Path::new("/tmp/out/part3.mp4");
        assert_eq!(meta_path(p), Path::new("/tmp/out/part3.part.json"));
        assert_eq!(frames_path(p), Path::new("/tmp/out/part3.frames.json"));
    }
}
