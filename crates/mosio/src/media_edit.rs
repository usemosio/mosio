//! Native editorial operations (NM4) on media clips, by clip id. They change `mosio.json` only (the project
//! store stays the single source of truth) and follow OpenTimelineIO semantics:
//! - a clip is (timeline `start`, `frames`) + (`source_in`, `speed`); speed does not change the timeline length;
//! - trim moves an edge and keeps the other edge's source frame fixed; slip moves the source under a fixed
//!   timeline range; split cuts one clip into two continuous ones; freeze holds one source frame.
//!
//! Every result is validated (`check`) before it is written; a failing edit leaves the file untouched.

use crate::media::{self, Rational};
use crate::project::{Clip, ClipTransition, Crop, Project, Transform};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::path::Path;

/// A derived source time that `mosio.json` can hold. Exact when it fits the rational bound
/// (`Rational::try_new`); otherwise (a deep trim of a clip whose `source_in` and `speed` have large denominators)
/// rounded to the nearest 1/(2·fps·speed_den) s, a quarter-frame grid that keeps every mid-frame sample on the same
/// source frame, or to the nearest microsecond when even that grid is too fine.
fn src_time(r: Rational, c: &Clip, fps: u32) -> Result<Rational> {
    if let Ok(x) = Rational::try_new(r.num as i128, r.den as i128) {
        return Ok(x);
    }
    let sp = speed(c)?;
    for den in [2 * fps as i128 * sp.den.max(1) as i128, 1_000_000] {
        let n = (r.num as i128 * den * 2 + r.den as i128).div_euclid(2 * r.den as i128);
        if let Ok(x) = Rational::try_new(n, den) {
            return Ok(x);
        }
    }
    bail!("E_RATIONAL: source time {r} cannot be stored")
}

fn r_json(r: Rational) -> Value {
    if r.den == 1 { json!(r.num) } else { json!(format!("{}/{}", r.num, r.den)) }
}

fn find<'a>(p: &'a mut Project, id: &str) -> Result<(usize, usize, &'a mut Clip)> {
    for (ti, t) in p.tracks.iter_mut().enumerate() {
        if let Some(ci) = t.clips.iter().position(|c| c.id == id) {
            return Ok((ti, ci, &mut t.clips[ci]));
        }
    }
    bail!("E_UNKNOWN_CLIP: no clip '{id}' (mosio media clips P lists them)")
}

fn sin(c: &Clip) -> Result<Rational> {
    Ok(c.source_in.as_ref().map(Rational::from_json).transpose()?.unwrap_or(Rational::ZERO))
}

fn speed(c: &Clip) -> Result<Rational> {
    Ok(c.speed.as_ref().map(Rational::from_json).transpose()?.unwrap_or(Rational::int(1)))
}

/// Source seconds consumed by `frames` timeline frames.
fn consumed(c: &Clip, frames: i64, fps: u32) -> Result<Rational> {
    Ok(Rational::new(frames as i128, fps as i128).mul(speed(c)?))
}

#[derive(Debug, Clone)]
pub enum Op {
    Trim { clip: String, head: i64, tail: i64 },
    Split { clip: String, at: u32, new_id: Option<String> },
    Slip { clip: String, by: Rational },
    Move { clip: String, to: u32 },
    Speed { clip: String, speed: Rational, keep_source_range: bool },
    Freeze { clip: String, at: u32, frames: u32 },
    Crop { clip: String, crop: Crop },
    Fit { clip: String, fit: String },
    Transform { clip: String, t: Transform },
    TransformKeys { clip: String, keys: Vec<crate::project::TransformKey> },
    Opacity { clip: String, opacity: f64 },
    Gain { clip: String, db: f64 },
    Fade { clip: String, fade_in: Option<u32>, fade_out: Option<u32> },
    Mute { clip: String, mute: bool },
    Transition { clip: String, kind: Option<String>, frames: u32 },
    TrackMix { track: String, gain_db: Option<f64>, mute: Option<bool>, solo: Option<bool> },
}

/// Apply one op in memory. Returns a summary of what changed (for the agent and the revision message).
pub fn apply(p: &mut Project, op: &Op) -> Result<Value> {
    let fps = p.fps_int();
    match op {
        Op::Trim { clip, head, tail } => {
            let (_, _, c) = find(p, clip)?;
            let old = (c.start, c.frames, sin(c)?);
            let nstart = c.start as i64 + head;
            let nframes = c.frames as i64 - head - tail;
            ensure!(nstart >= 0, "E_CLIP_RANGE: trim would move '{clip}' before frame 0");
            ensure!(nframes > 0, "E_CLIP_RANGE: trim leaves '{clip}' with {nframes} frames");
            let ns = src_time(old.2.add(consumed(c, *head, fps)?), c, fps)?;
            ensure!(ns.num >= 0, "E_SOURCE_IN: trim would start '{clip}' before its media");
            c.start = nstart as u32;
            c.frames = nframes as u32;
            c.source_in = (ns != Rational::ZERO).then(|| r_json(ns));
            c.fade_in = c.fade_in.min(c.frames);
            c.fade_out = c.fade_out.min(c.frames - c.fade_in);
            Ok(json!({ "op": "trim", "clip": clip, "start": [old.0, c.start], "frames": [old.1, c.frames], "source_in": [old.2, ns] }))
        }
        Op::Split { clip, at, new_id } => {
            let (ti, ci, c) = find(p, clip)?;
            ensure!(
                *at > c.start && *at < c.start + c.frames,
                "E_CLIP_RANGE: split point {at} is not inside '{clip}' ({}..{})",
                c.start,
                c.start + c.frames
            );
            let k = at - c.start;
            let mut b = c.clone();
            b.id = new_id.clone().unwrap_or_else(|| format!("{clip}-b"));
            b.start = *at;
            b.frames = c.frames - k;
            let bs = src_time(sin(c)?.add(consumed(c, k as i64, fps)?), c, fps)?;
            b.source_in = Some(r_json(bs));
            b.transition = None;
            b.fade_in = 0;
            c.frames = k;
            c.fade_out = 0;
            b.fade_out = b.fade_out.min(b.frames);
            c.fade_in = c.fade_in.min(c.frames);
            let bid = b.id.clone();
            p.tracks[ti].clips.insert(ci + 1, b);
            Ok(json!({ "op": "split", "clip": clip, "at": at, "left": clip, "right": bid, "right_source_in": bs }))
        }
        Op::Slip { clip, by } => {
            let (_, _, c) = find(p, clip)?;
            let old = sin(c)?;
            let ns = src_time(old.add(*by), c, fps)?;
            ensure!(ns.num >= 0, "E_SOURCE_IN: slip would start '{clip}' before its media");
            c.source_in = (ns != Rational::ZERO).then(|| r_json(ns));
            Ok(json!({ "op": "slip", "clip": clip, "source_in": [old, ns] }))
        }
        Op::Move { clip, to } => {
            let (_, _, c) = find(p, clip)?;
            let old = c.start;
            c.start = *to;
            Ok(json!({ "op": "move", "clip": clip, "start": [old, to] }))
        }
        Op::Speed { clip, speed: s, keep_source_range } => {
            ensure!(crate::audio::speed_supported(*s), "E_SPEED: speed {s} outside 1/4..=8 (0 = freeze)");
            let (_, _, c) = find(p, clip)?;
            let old = speed(c)?;
            let of = c.frames;
            if *keep_source_range && s.num > 0 {
                // same source span: frames * old = frames' * new
                c.frames = Rational::int(c.frames as i64).mul(old).div(*s).round().max(1) as u32;
            }
            c.speed = (*s != Rational::int(1)).then(|| r_json(*s));
            Ok(json!({ "op": "speed", "clip": clip, "speed": [old, s], "frames": [of, c.frames] }))
        }
        Op::Freeze { clip, at, frames } => {
            ensure!(*frames > 0, "E_CLIP_FRAMES: freeze needs frames > 0");
            let (ti, ci, c) = find(p, clip)?;
            ensure!(*at >= c.start && *at < c.start + c.frames, "E_CLIP_RANGE: freeze point {at} is not inside '{clip}'");
            let k = at - c.start;
            let t_at = src_time(sin(c)?.add(consumed(c, k as i64, fps)?), c, fps)?;
            let mut hold = c.clone();
            hold.id = format!("{clip}-freeze");
            hold.start = *at;
            hold.frames = *frames;
            hold.source_in = Some(r_json(t_at));
            hold.speed = Some(json!(0));
            hold.transition = None;
            hold.fade_in = 0;
            hold.fade_out = 0;
            let mut rest = c.clone();
            rest.id = format!("{clip}-b");
            rest.start = at + frames;
            rest.frames = c.frames - k;
            rest.source_in = Some(r_json(t_at));
            rest.transition = None;
            rest.fade_in = 0;
            let mut out = vec![];
            if k == 0 {
                // freeze at the clip's first frame: the original clip becomes the continuation
                *c = rest;
                c.id = clip.clone();
                p.tracks[ti].clips.insert(ci, hold.clone());
                out.push(hold.id);
                out.push(clip.clone());
            } else {
                c.frames = k;
                c.fade_out = 0;
                p.tracks[ti].clips.insert(ci + 1, hold.clone());
                p.tracks[ti].clips.insert(ci + 2, rest.clone());
                out.extend([clip.clone(), hold.id, rest.id]);
            }
            Ok(
                json!({ "op": "freeze", "clip": clip, "at": at, "frames": frames, "source_time": t_at, "clips": out, "note": "later clips on this track are not moved (no ripple)" }),
            )
        }
        Op::Crop { clip, crop } => {
            let (_, _, c) = find(p, clip)?;
            c.crop = (*crop != Crop::default()).then(|| crop.clone());
            Ok(json!({ "op": "crop", "clip": clip, "crop": crop }))
        }
        Op::Fit { clip, fit } => {
            let (_, _, c) = find(p, clip)?;
            c.fit = Some(fit.clone());
            Ok(json!({ "op": "fit", "clip": clip, "fit": fit }))
        }
        Op::Transform { clip, t } => {
            let (_, _, c) = find(p, clip)?;
            c.transform = (*t != Transform { x: 0.0, y: 0.0, scale: 1.0, rotation: 0.0 }).then(|| t.clone());
            Ok(json!({ "op": "transform", "clip": clip, "transform": t }))
        }
        Op::TransformKeys { clip, keys } => {
            let (_, _, c) = find(p, clip)?;
            c.transform_keys = keys.clone();
            Ok(json!({ "op": "transform-keys", "clip": clip, "keys": keys.len() }))
        }
        Op::Opacity { clip, opacity } => {
            let (_, _, c) = find(p, clip)?;
            c.opacity = (*opacity != 1.0).then_some(*opacity);
            Ok(json!({ "op": "opacity", "clip": clip, "opacity": opacity }))
        }
        Op::Gain { clip, db } => {
            let (_, _, c) = find(p, clip)?;
            let old = c.gain_db;
            c.gain_db = *db;
            Ok(json!({ "op": "gain", "clip": clip, "gain_db": [old, db] }))
        }
        Op::Fade { clip, fade_in, fade_out } => {
            let (_, _, c) = find(p, clip)?;
            if let Some(v) = fade_in {
                c.fade_in = *v;
            }
            if let Some(v) = fade_out {
                c.fade_out = *v;
            }
            Ok(json!({ "op": "fade", "clip": clip, "fade_in": c.fade_in, "fade_out": c.fade_out }))
        }
        Op::Mute { clip, mute } => {
            let (_, _, c) = find(p, clip)?;
            c.mute = *mute;
            Ok(json!({ "op": "mute", "clip": clip, "mute": mute }))
        }
        Op::Transition { clip, kind, frames } => {
            let (_, _, c) = find(p, clip)?;
            c.transition = kind.as_ref().map(|k| ClipTransition { kind: k.clone(), frames: *frames });
            Ok(json!({ "op": "transition", "clip": clip, "transition": c.transition }))
        }
        Op::TrackMix { track, gain_db, mute, solo } => {
            let t = p.tracks.iter_mut().find(|t| &t.id == track).with_context(|| format!("E_UNKNOWN_TRACK: no track '{track}'"))?;
            if let Some(g) = gain_db {
                t.gain_db = *g;
            }
            if let Some(m) = mute {
                t.mute = *m;
            }
            if let Some(s) = solo {
                t.solo = *s;
            }
            Ok(json!({ "op": "track", "track": track, "gain_db": t.gain_db, "mute": t.mute, "solo": t.solo }))
        }
    }
}

/// Source-range warnings: a clip that reads past the end of its media holds the last frame (pictures) and is
/// silent (audio). That is legal but usually a mistake, so it is reported.
pub fn source_warnings(p: &Project, dir: &Path) -> Vec<Value> {
    let mut w = Vec::new();
    for t in &p.tracks {
        for c in &t.clips {
            if c.src.ends_with("artifact.json") {
                continue;
            }
            let Ok((info, _)) = media::probe(&dir.join(&c.src)) else { continue };
            let Some(dur) = info.duration_us else { continue };
            if info.kind == "image" {
                continue;
            }
            let end = sin(c).unwrap_or(Rational::ZERO).add(consumed(c, c.frames as i64, p.fps_int()).unwrap_or(Rational::ZERO));
            if end.floor_us() > dur + 1 {
                w.push(json!({ "code": "W_SOURCE_OVERRUN", "clip": c.id, "message": format!("clip reads to {:.3} s, media is {:.3} s (last frame holds)", end.f64(), dur as f64 / 1e6) }));
            }
        }
    }
    // overlaps on a video track without an entry transition hide the lower clip abruptly
    for t in p.tracks.iter().filter(|t| t.kind == "video") {
        let mut v: Vec<&Clip> = t.clips.iter().collect();
        v.sort_by_key(|c| c.start);
        for x in v.windows(2) {
            if x[1].start < x[0].start + x[0].frames && x[1].transition.is_none() {
                w.push(json!({ "code": "W_CLIP_OVERLAP", "clip": x[1].id, "message": format!("overlaps '{}' by {} frames without a transition (the later clip is on top)", x[0].id, x[0].start + x[0].frames - x[1].start) }));
            }
        }
    }
    w
}

/// Exclusive project lock `<project>/.mosio/lock` (flock), the same lock file and semantics as the Core's project lock
/// (`revision::lock`). Released on drop and when the process dies. Waits up to `LOCK_WAIT`.
pub struct ProjectLock(#[expect(dead_code)] std::fs::File);

/// Same wait as the Core.
pub const LOCK_WAIT: std::time::Duration = std::time::Duration::from_secs(60);

pub fn lock(dir: &Path) -> Result<ProjectLock> {
    let root = crate::safefs::Root::open(dir)?;
    root.mkdir_all(Path::new(".mosio"))?;
    let f = root.open_lock(Path::new(".mosio/lock"))?;
    let t0 = std::time::Instant::now();
    loop {
        if crate::platform::try_lock_exclusive(&f) {
            return Ok(ProjectLock(f));
        }
        if crate::lifecycle::global().is_cancelled() {
            bail!("E_CANCELLED: cancelled while waiting for the project lock");
        }
        if t0.elapsed() > LOCK_WAIT {
            bail!("E_PROJECT_LOCKED: another mosio process has held {} for {LOCK_WAIT:?}", dir.join(".mosio/lock").display());
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

/// A failed `--base-tree` / `--base-rev` precondition. Same shape as the Core's `revision::Conflict`;
/// replaced by it when the Core's revisions land.
#[derive(Debug, Clone)]
pub struct Conflict {
    /// "tree" (working-tree token) or "revision" (HEAD)
    pub kind: &'static str,
    pub base: String,
    pub current: String,
}

impl std::fmt::Display for Conflict {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "E_REVISION_CONFLICT: base {} {} is not the current {} {}", self.kind, self.base, self.kind, self.current)
    }
}

impl std::error::Error for Conflict {}

/// Names excluded from the token at any depth, files and directories alike:
/// temp files of an interrupted write, VCS and package directories, OS and editor droppings.
pub fn ignored(name: &str) -> bool {
    name.starts_with(".tmp")
        || crate::safefs::vcs_name(name)
        || matches!(name, "node_modules" | ".DS_Store" | "Thumbs.db" | "4913")
        || name.starts_with("._")
        || name.ends_with('~')
        || (name.starts_with('.') && (name.ends_with(".swp") || name.ends_with(".swx") || name.ends_with(".swo")))
}

/// Tracked project files: regular files, links not followed, except `.mosio/`, `out/`, `expect.json` at
/// the root and `ignored` names at any depth.
fn tracked_files(dir: &Path) -> Result<Vec<String>> {
    let mut out = Vec::new();
    let mut stack = vec![std::path::PathBuf::new()];
    while let Some(rel) = stack.pop() {
        for e in std::fs::read_dir(dir.join(&rel))? {
            let e = e?;
            let name = e.file_name().to_string_lossy().into_owned();
            if rel.as_os_str().is_empty() && (crate::safefs::control_name(&name) || name == "out" || name == "expect.json") {
                continue;
            }
            if ignored(&name) {
                continue;
            }
            let r = rel.join(&name);
            if e.file_type()?.is_dir() {
                stack.push(r);
            } else if e.file_type()?.is_file() {
                out.push(r.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    out.sort();
    Ok(out)
}

/// The working-tree token: the revision id a commit of the current tree would get.
pub fn tree_token(dir: &Path) -> Result<String> {
    let mut files = std::collections::BTreeMap::new();
    for f in tracked_files(dir)? {
        files.insert(f.clone(), crate::cache::hash_file(&dir.join(&f))?);
    }
    Ok(blake3::hash(serde_json::to_string(&files)?.as_bytes()).to_hex()[..16].to_string())
}

/// Check the preconditions under the lock. `base_rev` "none" means "no revision yet".
pub fn check_base(dir: &Path, base_tree: Option<&str>, base_rev: Option<&str>) -> Result<()> {
    if let Some(b) = base_tree {
        let cur = tree_token(dir)?;
        if b != cur {
            return Err(Conflict { kind: "tree", base: b.into(), current: cur }.into());
        }
    }
    if let Some(b) = base_rev {
        // project-owned state: read without following links, size-capped (the Core's revision store does the same)
        let root = crate::safefs::Root::open(dir)?;
        let cur = crate::refs::head_text(dir).unwrap_or_else(|| "none".into());
        // a revision id from before the C-04 v2 migration names the revision it was rewritten to
        let mapped = match root.read(Path::new(".mosio/revs/id-map.json"), 64 << 20)? {
            Some(t) => serde_json::from_slice::<std::collections::BTreeMap<String, String>>(&t)
                .map_err(|_| anyhow::anyhow!("E_REVISION_IDMAP: .mosio/revs/id-map.json is not a JSON object of revision ids"))?
                .get(b)
                .cloned(),
            None => None,
        };
        if mapped.as_deref().unwrap_or(b) != cur {
            return Err(Conflict { kind: "revision", base: b.into(), current: cur }.into());
        }
    }
    Ok(())
}

/// Write a file below the project `dir` atomically (temp file in the same directory, fsync, rename). A rewritten
/// file keeps its mode; a new one gets 0666 minus the umask. No symlink below `dir` is followed.
pub fn atomic_write(dir: &Path, path: &Path, bytes: &[u8]) -> Result<()> {
    crate::revision::atomic_write(dir, path, bytes)
}

/// Apply, validate and write `mosio.json`. The revision is recorded by the caller (same as `mosio edit`).
/// The caller holds the project lock (see `lock`) across this and the revision commit.
pub fn edit(dir: &Path, op: &Op) -> Result<Value> {
    let mut p = Project::load_single(dir)?;
    let summary = apply(&mut p, op)?;
    let report = p.check(dir, true);
    if let Some(e) = report.errors.first() {
        bail!("{}: edit rejected, project would be invalid: {}", e.code, e.message);
    }
    let warnings = source_warnings(&p, dir);
    atomic_write(dir, &dir.join("mosio.json"), p.to_manifest()?.as_bytes())?;
    Ok(
        json!({ "ok": true, "edited": summary, "warnings": warnings, "next": "mosio plan (only windows whose pixels changed are re-rendered), then mosio render" }),
    )
}

/// Default limit for one imported file (`mosio media import --max-gib`): a huge or still-growing source cannot fill
/// the disk. The SDK's import resolver applies its own, lower limit before calling the Core.
pub const DEFAULT_MAX_IMPORT_GIB: u64 = 8;
/// Free space kept on the project's file system beyond the copy itself.
const IMPORT_SPACE_MARGIN: u64 = 256 << 20;

/// The staging copy of an import below the project: removed on every early return (copy, probe, verify, lock,
/// rename or manifest failure). After the rename it names the placed file, which is removed too if the manifest
/// cannot be updated, unless it replaced an existing asset. It only ever removes the inode it created.
struct Staging<'a> {
    root: &'a crate::safefs::Root,
    rel: std::path::PathBuf,
    armed: bool,
    ours: Option<(u64, u64)>,
}

impl Drop for Staging<'_> {
    fn drop(&mut self) {
        if self.armed && (self.ours.is_none() || self.root.ident(&self.rel).ok().flatten() == self.ours) {
            let _ = self.root.remove_file(&self.rel);
        }
    }
}

/// `.tmp-import-<random>-<name>`: unpredictable (no collision with a leftover of an earlier process with the same
/// pid) and short enough for any file name limit.
fn staging_name(file_name: &str) -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    let seed = format!("{}:{:?}:{}", std::process::id(), std::time::SystemTime::now(), N.fetch_add(1, Ordering::Relaxed));
    let token = &blake3::hash(seed.as_bytes()).to_hex()[..12];
    let mut keep = file_name.len().min(100);
    while !file_name.is_char_boundary(keep) {
        keep -= 1;
    }
    format!(".tmp-import-{token}-{}", &file_name[file_name.len() - keep..])
}

/// Free bytes for this user on the volume of `dir`.
#[cfg(windows)]
fn free_space(dir: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    let w: Vec<u16> = dir.as_os_str().encode_wide().chain([0]).collect();
    let mut avail = 0u64;
    // SAFETY: NUL-terminated wide path; the other two outputs may be null.
    let ok = unsafe {
        windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(w.as_ptr(), &mut avail, std::ptr::null_mut(), std::ptr::null_mut())
    };
    (ok != 0).then_some(avail)
}

/// Free bytes for an unprivileged writer on the file system of `dir`.
#[cfg(unix)]
fn free_space(dir: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(dir.as_os_str().as_bytes()).ok()?;
    // SAFETY: an all-zero statvfs is a valid value for this plain C struct; the kernel overwrites it.
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: NUL-terminated path and a buffer we own.
    if unsafe { libc::statvfs(c.as_ptr(), &mut st) } != 0 {
        return None;
    }
    Some((st.f_bavail as u64).saturating_mul(st.f_frsize as u64))
}

/// Copy a media file into the project (`assets/media/<name>`), declare it, probe it.
///
/// The operator's directory is resolved once (`realpath`), so directory links on the way, including ones someone
/// else planted, are followed: the CLI trusts the directories its operator typed. Protocol callers go through the
/// SDK's import resolver, which allows only files physically inside an import root. From the resolved directory on,
/// nothing is followed: the source must be a regular file, so a source that is a symlink (it could point at any
/// file on the host) is refused. The size is checked against `max_bytes` and the free space before anything is
/// copied. The bytes are copied from that descriptor into an `O_EXCL` 0600 staging file, and probe and full decode
/// read it through a read-only reopen of that descriptor (`/proc/<pid>/fd/<n>` on Linux; on macOS the staging path,
/// re-checked to be the same inode after FFmpeg read it), never by the source's name: the decoded bytes are the
/// copied bytes. Placing it is checked against the same inode before and after the rename, so a staging entry swapped by another writer is refused instead of declared.
pub fn import(dir: &Path, file: &Path, as_path: Option<&str>, max_bytes: u64) -> Result<Value> {
    #[cfg(windows)]
    use crate::safefs::{same_file, shareable_path};
    #[cfg(unix)]
    use crate::unixfd::{same_file, shareable_path};
    use std::io::{Read, Write};
    let name = file.file_name().context("file name")?.to_string_lossy().to_string();
    let rel = as_path.map(String::from).unwrap_or_else(|| format!("assets/media/{name}"));
    ensure!(!rel.starts_with('/') && !rel.contains(".."), "E_PATH: {rel} must be project-relative");
    let rel_path = Path::new(&rel);
    ensure!(crate::safefs::plain_relative(rel_path), "E_PATH: {rel} must be project-relative");
    #[cfg(target_os = "linux")]
    ensure!(Path::new("/proc/self/fd").is_dir(), "E_PATH: media import needs Linux with /proc mounted (it decodes the copy by descriptor)");
    let root = crate::safefs::Root::open(dir)?;
    let source = crate::safefs::canonical_parent(file)?;
    let mut src = crate::safefs::open_source(&source)?;
    let size = src.metadata()?.len();
    let gib = |b: u64| format!("{:.1} GiB", b as f64 / (1u64 << 30) as f64);
    ensure!(
        size <= max_bytes,
        "E_MEDIA_TOO_LARGE: {} is {}, over the import limit of {} (raise it with --max-gib)",
        file.display(),
        gib(size),
        gib(max_bytes)
    );
    if let Some(free) = free_space(dir) {
        let need = size + IMPORT_SPACE_MARGIN.max(size / 20);
        ensure!(
            free >= need,
            "E_DISK_FULL: importing {} needs {} free on the project's disk, {} is free",
            file.display(),
            gib(need),
            gib(free)
        );
    }
    // the copy, the probe and the full verify happen before the lock (the project-lock contract: the Core sweeps
    // only stale `.tmp*` files, older than 10 min); placing the file and the manifest update are locked
    let file_name = rel_path.file_name().context("file name")?.to_string_lossy().into_owned();
    let mut staging = Staging { root: &root, rel: rel_path.with_file_name(staging_name(&file_name)), armed: false, ours: None };
    let mut out = root.create_excl(&staging.rel, 0o600)?;
    staging.armed = true;
    let ours = file_ident(&out)?;
    staging.ours = Some(ours);
    // a source that grows while it is copied stops at the limit too
    let copied = std::io::copy(&mut (&mut src).take(max_bytes + 1), &mut out)?;
    ensure!(
        copied <= max_bytes,
        "E_MEDIA_TOO_LARGE: {} grew past the import limit of {} while it was copied",
        file.display(),
        gib(max_bytes)
    );
    out.flush()?;
    out.sync_all()?;
    // probe through a read-only descriptor of the same inode; the writable one is closed first
    let ro = reopen_read_only(&out)?;
    drop(out);
    ensure!(
        file_ident(&ro)? == ours,
        "E_PATH: the staging copy of {} was replaced by another writer during the import; nothing was placed",
        file.display()
    );
    // Linux: /proc/<pid>/fd/<n>, this very inode. macOS: the staging file's path, checked to still be this inode
    // after FFmpeg has read it (see docs/design/macos.md)
    let view = shareable_path(&ro)?;
    let checked = media::probe(&view).and_then(|(info, _)| Ok((info, media::verify(&view)?))).and_then(|r| {
        // only a path can be swapped (macOS); the Linux view is this descriptor itself
        ensure!(
            cfg!(target_os = "linux") || same_file(&ro, &view),
            "E_PATH: the staging copy of {} was replaced by another writer while it was checked; nothing was placed",
            file.display()
        );
        Ok(r)
    });
    let (mut info, verified) = checked.map_err(|e| {
        // report the file the operator named, not the descriptor path or the staging copy
        let staged_abs = dir.join(&staging.rel);
        let msg = format!("{e:#}")
            .replace(&view.display().to_string(), &file.display().to_string())
            .replace(&staged_abs.display().to_string(), &file.display().to_string());
        anyhow::anyhow!(msg)
    })?;
    info.path = file.to_path_buf();
    // readable like any other project file once it is verified (it was 0600 while it could still be swapped)
    #[cfg(unix)]
    ro.set_permissions(std::os::unix::fs::PermissionsExt::from_mode(crate::safefs::default_file_mode()))?;
    let lock = lock(dir)?;
    let placed = (|| -> Result<(Value, bool)> {
        ensure!(
            root.ident(&staging.rel)? == Some(ours),
            "E_PATH: the staging copy of {} was replaced by another writer during the import; nothing was placed",
            file.display()
        );
        let replaced = root.ident(rel_path)?.is_some();
        root.rename(&staging.rel, rel_path)?;
        staging.rel = rel_path.to_path_buf();
        staging.armed = !replaced;
        ensure!(
            root.ident(rel_path)? == Some(ours),
            "E_PATH: {rel} is not the verified copy after placing it (another writer is changing the project)"
        );
        let mut p = Project::load(dir)?;
        if !p.assets.contains(&rel) {
            p.assets.push(rel.clone());
            atomic_write(dir, &dir.join("mosio.json"), p.to_manifest()?.as_bytes())?;
        }
        staging.armed = false;
        Ok((
            json!({ "ok": true, "path": rel, "media": info, "verified": verified, "next": "add a clip that uses this path to a track" }),
            replaced,
        ))
    })();
    // any cleanup happens while the lock is still held
    drop(staging);
    drop(lock);
    let (mut v, replaced) = placed?;
    if replaced {
        v["replaced"] = json!(true);
        v["warnings"] = json!([{ "code": "W_ASSET_REPLACED", "message": format!("{rel} already existed and was replaced") }]);
    }
    Ok(v)
}

/// `(st_dev, st_ino)` of an open file (Windows: volume serial and file index), the identity [`crate::safefs::Root::ident`]
/// compares with.
fn file_ident(f: &std::fs::File) -> Result<(u64, u64)> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let m = f.metadata()?;
        Ok((m.dev(), m.ino()))
    }
    #[cfg(windows)]
    {
        Ok(crate::safefs::file_ident(f)?)
    }
}

/// A read-only descriptor of the file open on `f` (Linux: reopened through `/proc/self/fd`, so it is the same inode
/// without a name lookup; macOS: reopened by its current path, which the caller compares with the original inode).
fn reopen_read_only(f: &std::fs::File) -> Result<std::fs::File> {
    #[cfg(target_os = "linux")]
    {
        use std::os::fd::AsRawFd;
        Ok(std::fs::File::open(format!("/proc/self/fd/{}", f.as_raw_fd()))?)
    }
    #[cfg(windows)]
    {
        let p = crate::safefs::shareable_path(f)?;
        Ok(crate::platform::windows::open_nofollow_read(&p)?)
    }
    #[cfg(all(unix, not(target_os = "linux")))]
    {
        use std::os::unix::fs::OpenOptionsExt;
        let p = crate::unixfd::path_of(f)?;
        Ok(std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC).open(p)?)
    }
}

/// Kind of a declared asset, by extension (what a client may do with it; the Core probes before using it).
pub fn asset_kind(path: &str) -> &'static str {
    let ext = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    if path.ends_with("/artifact.json") || path == "artifact.json" || path.ends_with("/manifest.json") {
        return "render_artifact";
    }
    match ext.as_str() {
        "mp4" | "mov" | "m4v" | "mkv" | "webm" => "video",
        "wav" | "mp3" | "m4a" | "aac" | "flac" | "ogg" | "opus" => "audio",
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "avif" => "image",
        "srt" | "vtt" | "ass" | "ssa" => "captions",
        "otf" | "ttf" | "woff" | "woff2" => "font",
        "html" | "htm" | "js" | "css" | "svg" | "json" => "scene_resource",
        _ => "other",
    }
}

/// `mosio media assets P`: every declared asset (mosio.json `assets`) with its kind and the clips, caption tracks,
/// fonts and legacy audio entries that use it. Nothing outside `assets` is listed; a render artifact's frame files
/// are reached only through its manifest.
pub fn assets(p: &Project) -> Value {
    let list: Vec<Value> = p
        .assets
        .iter()
        .map(|a| {
            let mut by: Vec<Value> = Vec::new();
            for t in &p.tracks {
                for c in t.clips.iter().filter(|c| &c.src == a) {
                    by.push(json!({ "kind": "clip", "id": c.id, "track": t.id }));
                }
            }
            for c in &p.captions {
                if &c.src == a {
                    by.push(json!({ "kind": "captions", "id": c.id }));
                }
                if c.fonts.contains(a) {
                    by.push(json!({ "kind": "caption_font", "id": c.id }));
                }
            }
            for au in p.audio.iter().filter(|x| &x.src == a) {
                by.push(json!({ "kind": "audio", "id": au.id }));
            }
            let kind = if p.captions.iter().any(|c| &c.src == a) { "captions" } else { asset_kind(a) };
            json!({ "path": a, "kind": kind, "declared_by": by })
        })
        .collect();
    json!({ "ok": true, "assets": list })
}

/// Cue text must stay one cue: no blank line (it ends the cue), no `-->` (it starts a new one), no CR.
pub fn check_cue_text(text: &str) -> Result<()> {
    ensure!(!text.trim().is_empty(), "E_CAPTION_TEXT: cue text is empty");
    ensure!(!text.contains("-->"), "E_CAPTION_TEXT: cue text may not contain '-->'");
    ensure!(!text.contains('\r'), "E_CAPTION_TEXT: cue text may not contain carriage returns");
    ensure!(!text.split('\n').any(|l| l.trim().is_empty()), "E_CAPTION_TEXT: cue text may not contain blank lines (they end the cue)");
    Ok(())
}

/// Replace the text of cue `index` (0-based) in an SRT/VTT file, keeping its timing. The new file is built and
/// parsed in memory first; nothing is written unless it is valid (the caller holds the project lock).
pub fn caption_text(dir: &Path, caption_id: &str, index: usize, text: &str) -> Result<Value> {
    check_cue_text(text)?;
    let p = Project::load(dir)?;
    let c = p.captions.iter().find(|c| c.id == caption_id).with_context(|| format!("E_UNKNOWN_CAPTIONS: '{caption_id}'"))?;
    ensure!(
        !c.src.ends_with(".json"),
        "E_CAPTION_TEXT: captions '{caption_id}' are a word list ({}); edit the word in the JSON file",
        c.src
    );
    let path = dir.join(&c.src);
    let src = std::fs::read_to_string(&path)?.replace("\r\n", "\n");
    let before = crate::captions::parse(&src)?;
    let mut blocks: Vec<String> = src.split("\n\n").map(String::from).collect();
    let mut n = 0;
    let mut found = None;
    for (bi, b) in blocks.iter().enumerate() {
        if b.contains("-->") {
            if n == index {
                found = Some(bi);
                break;
            }
            n += 1;
        }
    }
    let bi = found.with_context(|| format!("E_CAPTION_INDEX: no cue {index}"))?;
    let lines: Vec<&str> = blocks[bi].lines().collect();
    let ti = lines.iter().position(|l| l.contains("-->")).with_context(|| format!("E_CAPTION_PARSE: cue {index} has no timing line"))?;
    let old = lines[ti + 1..].join("\n");
    let mut nb: Vec<String> = lines[..=ti].iter().map(|s| s.to_string()).collect();
    nb.push(text.to_string());
    blocks[bi] = nb.join("\n");
    let new = blocks.join("\n\n");
    let after = crate::captions::parse(&new)?;
    ensure!(
        after.len() == before.len()
            && after[index].text == text
            && after.iter().zip(&before).all(|(a, b)| a.start_us == b.start_us && a.end_us == b.end_us),
        "E_CAPTION_TEXT: the edit would change cue structure or timing"
    );
    atomic_write(dir, &path, new.as_bytes())?;
    Ok(json!({ "ok": true, "captions": caption_id, "cue": index, "text": [old, text], "file": c.src }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)] // plants a symlink or FIFO, or checks a Unix mode
    #[test]
    fn import_refuses_symlinked_sources_and_cleans_up_rejected_copies() {
        let has_ffprobe = std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join("ffprobe").is_file()));
        if !has_ffprobe && std::env::var_os("MOSIO_REQUIRE_PREREQS").is_none() {
            eprintln!("SKIP: import_refuses_symlinked_sources: `ffprobe` is not on PATH");
            return;
        }
        let d = tempfile::tempdir().unwrap();
        let (proj, outside) = (d.path().join("p"), d.path().join("outside"));
        std::fs::create_dir_all(&proj).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        let manifest = r#"{"mosio":0,"name":"t","width":640,"height":360,"fps":30,"scenes":[]}"#;
        std::fs::write(proj.join("mosio.json"), manifest).unwrap();
        std::fs::write(outside.join("secret.mp4"), b"not media").unwrap();
        std::os::unix::fs::symlink(outside.join("secret.mp4"), d.path().join("clip.mp4")).unwrap();
        let e = import(&proj, &d.path().join("clip.mp4"), None, 1 << 30).unwrap_err().to_string();
        assert!(e.starts_with("E_PATH") && e.contains("symlinks are refused"), "{e}");
        // a regular file that is not media is copied, rejected, and its staging copy removed
        let e = import(&proj, &outside.join("secret.mp4"), None, 1 << 30).unwrap_err().to_string();
        assert!(e.starts_with("E_MEDIA") && !e.contains(".tmp-import") && !e.contains("/proc/"), "{e}");
        let left: Vec<_> =
            std::fs::read_dir(proj.join("assets/media")).map(|r| r.flatten().map(|e| e.file_name()).collect()).unwrap_or_default();
        assert!(left.is_empty(), "{left:?}");
        assert_eq!(std::fs::read_to_string(proj.join("mosio.json")).unwrap(), manifest);
    }

    #[cfg(unix)] // plants a symlink or FIFO, or checks a Unix mode
    #[test]
    fn import_places_the_verified_copy_through_a_linked_directory() {
        let d = tempfile::tempdir().unwrap();
        let (proj, real) = (d.path().join("p"), d.path().join("real"));
        std::fs::create_dir_all(&proj).unwrap();
        std::fs::create_dir_all(&real).unwrap();
        let src = real.join("clip.mp4");
        let made = crate::childenv::command("ffmpeg")
            .args(["-v", "error", "-f", "lavfi", "-i", "testsrc=size=64x64:rate=10:d=0.3", "-pix_fmt", "yuv420p"])
            .arg(&src)
            .status();
        if !made.is_ok_and(|s| s.success()) {
            eprintln!("ffmpeg unavailable: skipped");
            return;
        }
        std::fs::write(proj.join("mosio.json"), r#"{"mosio":0,"name":"t","width":640,"height":360,"fps":30,"scenes":[]}"#).unwrap();
        // the operator's directory may be a link (resolved once); the file itself is not
        std::os::unix::fs::symlink(&real, d.path().join("alias")).unwrap();
        let v = import(&proj, &d.path().join("alias/clip.mp4"), None, 1 << 30).unwrap();
        assert_eq!(v["path"], "assets/media/clip.mp4");
        assert_eq!(std::fs::read(proj.join("assets/media/clip.mp4")).unwrap(), std::fs::read(&src).unwrap());
        assert!(Project::load(&proj).unwrap().assets.contains(&"assets/media/clip.mp4".to_string()));
        let again = import(&proj, &src, None, 1 << 30).unwrap();
        // the size limit applies before anything is copied
        let e = import(&proj, &src, Some("assets/media/small.mp4"), 16).unwrap_err().to_string();
        assert!(e.starts_with("E_MEDIA_TOO_LARGE"), "{e}");
        assert!(!proj.join("assets/media/small.mp4").exists());
        // placed files get the normal mode (staging is 0600)
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(proj.join("assets/media/clip.mp4")).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, crate::safefs::default_file_mode());
        assert_eq!(again["warnings"][0]["code"], "W_ASSET_REPLACED");
        let names: Vec<_> = std::fs::read_dir(proj.join("assets/media")).unwrap().flatten().map(|e| e.file_name()).collect();
        assert_eq!(names.len(), 1, "{names:?}");
    }

    #[test]
    fn staging_names_are_unique_and_bounded() {
        let long = "x".repeat(250) + ".mp4";
        let (a, b) = (staging_name(&long), staging_name(&long));
        assert_ne!(a, b);
        assert!(a.len() <= 130 && a.starts_with(".tmp-import-") && a.ends_with(".mp4"), "{a}");
        assert!(staging_name("é.mp4").ends_with("é.mp4"));
    }

    fn proj() -> Project {
        serde_json::from_str(
            r#"{"mosio":0,"name":"t","width":640,"height":360,"fps":30,"scenes":[],"assets":["a.mp4"],
                "tracks":[{"id":"v","kind":"video","clips":[{"id":"c","src":"a.mp4","start":30,"frames":90,"source_in":"1"}]}]}"#,
        )
        .unwrap()
    }

    fn clip(p: &Project, id: &str) -> Clip {
        p.tracks[0].clips.iter().find(|c| c.id == id).unwrap().clone()
    }

    #[test]
    fn cue_text_that_would_split_a_cue_is_rejected() {
        assert!(check_cue_text("one line\nsecond line").is_ok());
        assert!(check_cue_text("a\n\nb").is_err());
        assert!(check_cue_text("x --> y").is_err());
        assert!(check_cue_text("  ").is_err());
    }

    #[test]
    fn trim_head_moves_source_in() {
        let mut p = proj();
        apply(&mut p, &Op::Trim { clip: "c".into(), head: 15, tail: 15 }).unwrap();
        let c = clip(&p, "c");
        assert_eq!((c.start, c.frames), (45, 60));
        assert_eq!(Rational::from_json(c.source_in.as_ref().unwrap()).unwrap(), Rational::new(3, 2));
    }

    #[test]
    fn split_is_continuous() {
        let mut p = proj();
        apply(&mut p, &Op::Split { clip: "c".into(), at: 60, new_id: None }).unwrap();
        let (a, b) = (clip(&p, "c"), clip(&p, "c-b"));
        assert_eq!((a.start, a.frames, b.start, b.frames), (30, 30, 60, 60));
        assert_eq!(Rational::from_json(b.source_in.as_ref().unwrap()).unwrap(), Rational::int(2));
    }

    #[test]
    fn split_with_speed_consumes_scaled_source() {
        let mut p = proj();
        apply(&mut p, &Op::Speed { clip: "c".into(), speed: Rational::int(2), keep_source_range: false }).unwrap();
        apply(&mut p, &Op::Split { clip: "c".into(), at: 60, new_id: Some("d".into()) }).unwrap();
        assert_eq!(Rational::from_json(clip(&p, "d").source_in.as_ref().unwrap()).unwrap(), Rational::int(3));
    }

    #[test]
    fn slip_keeps_timeline_range() {
        let mut p = proj();
        apply(&mut p, &Op::Slip { clip: "c".into(), by: Rational::parse("-0.5").unwrap() }).unwrap();
        let c = clip(&p, "c");
        assert_eq!((c.start, c.frames), (30, 90));
        assert_eq!(Rational::from_json(c.source_in.as_ref().unwrap()).unwrap(), Rational::new(1, 2));
        assert!(apply(&mut p, &Op::Slip { clip: "c".into(), by: Rational::int(-1) }).is_err());
    }

    #[test]
    fn freeze_inserts_hold_and_continuation() {
        let mut p = proj();
        apply(&mut p, &Op::Freeze { clip: "c".into(), at: 60, frames: 15 }).unwrap();
        let ids: Vec<_> = p.tracks[0].clips.iter().map(|c| (c.id.clone(), c.start, c.frames)).collect();
        assert_eq!(ids, vec![("c".into(), 30, 30), ("c-freeze".into(), 60, 15), ("c-b".into(), 75, 60)]);
        let hold = clip(&p, "c-freeze");
        assert_eq!(Rational::from_json(hold.speed.as_ref().unwrap()).unwrap(), Rational::ZERO);
        assert_eq!(Rational::from_json(hold.source_in.as_ref().unwrap()).unwrap(), Rational::int(2));
    }

    #[test]
    fn speed_can_keep_source_range() {
        let mut p = proj();
        apply(&mut p, &Op::Speed { clip: "c".into(), speed: Rational::int(2), keep_source_range: true }).unwrap();
        assert_eq!(clip(&p, "c").frames, 45);
    }

    #[cfg(unix)] // plants a symlink or FIFO, or checks a Unix mode
    #[test]
    fn base_preconditions_follow_c04() {
        let d = std::env::temp_dir().join(format!("mosio-base-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("assets")).unwrap();
        std::fs::write(d.join("mosio.json"), "{}").unwrap();
        std::fs::write(d.join("assets/a.txt"), "a").unwrap();
        let t0 = tree_token(&d).unwrap();
        assert_eq!(t0.len(), 16);
        // untracked: .mosio/, out/, expect.json, interrupted temp files
        std::fs::create_dir_all(d.join(".mosio")).unwrap();
        std::fs::create_dir_all(d.join("out")).unwrap();
        std::fs::write(d.join("out/x.mp4"), "x").unwrap();
        std::fs::write(d.join("expect.json"), "{}").unwrap();
        std::fs::write(d.join("assets/.tmp-a.txt-1"), "partial").unwrap();
        for junk in
            [".git/HEAD", "node_modules/x/i.js", "assets/.DS_Store", "assets/4913", "assets/._a.txt", "assets/a.txt~", "assets/.a.txt.swp"]
        {
            std::fs::create_dir_all(d.join(junk).parent().unwrap()).unwrap();
            std::fs::write(d.join(junk), "x").unwrap();
        }
        std::os::unix::fs::symlink(d.join("assets/a.txt"), d.join("assets/link.txt")).unwrap();
        assert_eq!(tree_token(&d).unwrap(), t0);
        check_base(&d, Some(&t0), Some("none")).unwrap();
        // atomic_write keeps the mode of the file it replaces
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(d.join("mosio.json"), std::fs::Permissions::from_mode(0o640)).unwrap();
        atomic_write(&d, &d.join("mosio.json"), b"{}").unwrap();
        assert_eq!(std::fs::metadata(d.join("mosio.json")).unwrap().permissions().mode() & 0o777, 0o640);
        assert_eq!(tree_token(&d).unwrap(), t0);
        // an external edit changes the token
        std::fs::write(d.join("assets/a.txt"), "b").unwrap();
        let e = check_base(&d, Some(&t0), None).unwrap_err();
        let c = e.downcast_ref::<Conflict>().unwrap();
        assert_eq!((c.kind, c.base.as_str()), ("tree", t0.as_str()));
        assert!(format!("{e}").starts_with("E_REVISION_CONFLICT: base tree"));
        std::fs::write(d.join(".mosio/HEAD"), "abc\n").unwrap();
        let e = check_base(&d, None, Some("none")).unwrap_err();
        let c = e.downcast_ref::<Conflict>().unwrap();
        assert_eq!((c.kind, c.current.as_str()), ("revision", "abc"));
        check_base(&d, None, Some("abc")).unwrap();
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn deep_trims_stay_storable() {
        // source_in 1/999983 at speed 1000003/1000000 → exact sums overflow the bound; the edit is rounded,
        // written, and reads back through the bounded parser
        let mut p = proj();
        {
            let (_, _, c) = find(&mut p, "c").unwrap();
            c.source_in = Some(json!("1/999983"));
            c.speed = Some(json!("1000003/1000000"));
        }
        apply(&mut p, &Op::Trim { clip: "c".into(), head: 7, tail: 0 }).unwrap();
        let c = clip(&p, "c");
        let back = Rational::from_json(c.source_in.as_ref().unwrap()).unwrap();
        let exact = Rational::new(1, 999983).add(Rational::new(7 * 1000003, 30 * 1000000));
        assert!((back.f64() - exact.f64()).abs() < 1.0 / 60.0 / 2.0, "{back} vs {exact}");
    }

    #[test]
    fn assets_lists_declared_files_with_their_users() {
        let mut p = proj();
        p.assets.push("assets/cube/artifact.json".into());
        let v = assets(&p);
        let a = v["assets"].as_array().unwrap();
        assert_eq!(a.len(), 2);
        assert_eq!((a[0]["path"].as_str(), a[0]["kind"].as_str()), (Some("a.mp4"), Some("video")));
        assert_eq!(a[0]["declared_by"][0]["id"], "c");
        assert_eq!(a[1]["kind"], "render_artifact");
        assert!(a[1]["declared_by"].as_array().unwrap().is_empty());
    }
}
