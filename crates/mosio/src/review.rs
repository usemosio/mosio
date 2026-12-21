//! Actionable review helpers shared by `inspect` and `stills`: where an element lives in the scene source, crops
//! of the element at the finding frame, time anchors for contact sheets, and the cheap motion checks (one-frame
//! pop, position jump). Everything here is pure or file-only, so it is unit-tested without a browser.

use crate::compile::ID_ATTR;
use crate::project::{Project, Scene};
use crate::safefs::Root;
use anyhow::{Result, bail};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::process::Command;

/// 1-based line and column (in characters) of the tag that carries `data-mosio-id="<id>"`; the first match wins.
fn index_ids(html: &str) -> HashMap<String, (usize, usize)> {
    let mut out = HashMap::new();
    let (mut line, mut line_start, mut pos) = (1usize, 0usize, 0usize);
    for c in ID_ATTR.captures_iter(html) {
        let Some(g) = c.get(1) else { continue };
        let Some(tag) = html[..g.start()].rfind('<') else { continue };
        if tag < pos {
            continue;
        }
        let seg = &html[pos..tag];
        let nl = seg.matches('\n').count();
        if nl > 0 {
            line += nl;
            line_start = pos + seg.rfind('\n').map_or(0, |n| n + 1);
        }
        pos = tag;
        let col = html[line_start..tag].chars().count() + 1;
        out.entry(c[1].to_string()).or_insert((line, col));
    }
    out
}

/// 1-based line and column of the tag that carries `data-mosio-id="<id>"`.
#[cfg(test)]
pub fn locate_id(html: &str, id: &str) -> Option<(usize, usize)> {
    index_ids(html).get(id).copied()
}

/// A scene source larger than this is not indexed (no `at`/`src` on its findings).
const MAX_SOURCE_BYTES: u64 = 16 << 20;

/// Per-scene index: `scene id -> (file, id -> (line, column))`, built once.
pub struct Sources(BTreeMap<String, SceneIndex>);

/// A scene's source file and its `id -> (line, column)` index.
type SceneIndex = (String, HashMap<String, (usize, usize)>, Option<usize>);

impl Sources {
    pub fn load(p: &Project, dir: &Path) -> Sources {
        let root = Root::open(dir).ok();
        Sources(
            p.scenes
                .iter()
                .filter_map(|s| {
                    // no link is followed below the project directory; size-capped
                    let bytes = root.as_ref()?.read(Path::new(&s.src), MAX_SOURCE_BYTES).ok()??;
                    let html = String::from_utf8(bytes).ok()?;
                    let cam = camera_line(&html);
                    Some((s.id.clone(), (s.src.clone(), index_ids(&html), cam)))
                })
                .collect(),
        )
    }

    /// `{ "file", "line", "column" }` for an element of a scene, when it can be found in the source.
    pub fn locate(&self, scene: &str, id: &str) -> Option<Value> {
        let (file, idx, _) = self.0.get(scene)?;
        let (line, column) = idx.get(id)?;
        Some(json!({ "file": file, "line": line, "column": column }))
    }

    /// `{ "file", "line" }` of a scene's `application/mosio-camera` block, when it has one.
    pub fn camera_block(&self, scene: &str) -> Option<Value> {
        let (file, _, line) = self.0.get(scene)?;
        Some(json!({ "file": file, "line": (*line)? }))
    }
}

/// 1-based line of the scene's camera block (`<script type="application/mosio-camera">`).
fn camera_line(html: &str) -> Option<usize> {
    let at = html.find("application/mosio-camera")?;
    Some(html[..at].matches('\n').count() + 1)
}

/// A camera finding: `at` and `src` of the element it names, else of the camera block; `camera_at` is always the block.
pub fn attach_camera_source(f: &mut Value, srcs: &Sources) {
    attach_source(f, srcs);
    let Some(scene) = f["scene"].as_str() else { return };
    if let Some(b) = srcs.camera_block(scene) {
        let at = format!("{}:{}", b["file"].as_str().unwrap_or(""), b["line"]);
        if f.get("at").is_none() {
            f["at"] = json!(at);
            f["src"] = b;
        }
        f["camera_at"] = json!(at);
    }
}

/// Add `src` (`{file,line,column}`) and `at` (`file:line`) to a finding that names a scene and an element.
pub fn attach_source(f: &mut Value, srcs: &Sources) {
    let (Some(scene), Some(id)) = (f["scene"].as_str(), f["id"].as_str()) else { return };
    if let Some(src) = srcs.locate(scene, id) {
        f["at"] = json!(format!("{}:{}", src["file"].as_str().unwrap_or(""), src["line"]));
        f["src"] = src;
    }
}

/// A crop window (padded, clamped to the canvas) as integer `x, y, w, h`.
pub fn crop_window(rect: [f64; 4], canvas: (f64, f64), pad: f64) -> Option<(u32, u32, u32, u32)> {
    let x0 = (rect[0] - pad).max(0.0).floor();
    let y0 = (rect[1] - pad).max(0.0).floor();
    let x1 = (rect[0] + rect[2] + pad).min(canvas.0).ceil();
    let y1 = (rect[1] + rect[3] + pad).min(canvas.1).ceil();
    (x1 - x0 >= 2.0 && y1 - y0 >= 2.0).then_some((x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32))
}

/// `<slug of at most 40 chars>-<8 hex of a hash of the raw parts>.png`: unique per (scene, id, code), length-limited.
pub fn crop_name(scene: &str, id: &str, code: &str) -> String {
    let slug: String = id.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).take(40).collect();
    let mut h = blake3::Hasher::new();
    for part in [scene, id, code] {
        h.update(part.as_bytes());
        h.update(&[0]);
    }
    format!("{scene}-{slug}-{}-{}.png", code.to_lowercase().replace('_', ""), &h.finalize().to_hex()[..8])
}

/// PNG bytes of `rect` (padded) cut from the captured frame `image` (PNG or JPEG). In-process: no external program
/// and no path is involved, so nothing can be written through a link.
pub fn crop_png(image: &[u8], rect: [f64; 4], canvas: (f64, f64)) -> Result<Vec<u8>> {
    let Some((x, y, w, h)) = crop_window(rect, canvas, 16.0) else { bail!("empty crop") };
    let (rgba, iw, ih) = crate::render::decode_image(image)?;
    anyhow::ensure!(x + w <= iw && y + h <= ih, "crop outside the {iw}x{ih} frame");
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    for row in y..y + h {
        let start = ((row * iw + x) * 4) as usize;
        px.extend_from_slice(&rgba[start..start + (w * 4) as usize]);
    }
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header()?.write_image_data(&px)?;
    Ok(out)
}

/// An output directory that every write goes through `safefs`: no link is followed while creating directories, files
/// are staged under a random `O_EXCL` name and renamed into place, and an existing non-regular target is refused.
pub struct OutDir {
    root: Root,
    path: PathBuf,
}

impl OutDir {
    /// The directory as the operator sees it.
    pub fn dir(&self) -> &Path {
        &self.path
    }

    /// `out` is the operator's `-o` (used as named); without it `<project>/<default_rel>` is walked without following
    /// links, because the project tree is untrusted.
    pub fn open(project: &Path, out: Option<&Path>, default_rel: &str) -> Result<OutDir> {
        match out {
            Some(p) => {
                std::fs::create_dir_all(p)?;
                Ok(OutDir { root: Root::open(p)?, path: p.to_path_buf() })
            }
            None => Ok(OutDir { root: Root::open(project)?.sub(Path::new(default_rel), true)?, path: project.join(default_rel) }),
        }
    }

    /// Read back `rel` (plain, relative) without following links; `None` when it does not exist.
    pub fn read(&self, rel: &str) -> Result<Option<Vec<u8>>> {
        self.root.read(Path::new(rel), 1 << 28)
    }

    /// Write `rel` (plain, relative) atomically; returns the path as the operator would see it.
    pub fn write(&self, rel: &str, bytes: &[u8]) -> Result<PathBuf> {
        self.root.write_atomic(Path::new(rel), bytes, false)?;
        Ok(self.path.join(rel))
    }
}

/// Inputs of a contact sheet, staged in a private temp directory (random name, 0700) that ffmpeg reads and writes.
pub struct Sheet {
    dir: tempfile::TempDir,
    n: usize,
}

impl Sheet {
    pub fn new() -> Result<Sheet> {
        Ok(Sheet { dir: tempfile::Builder::new().prefix("mosio-sheet-").tempdir()?, n: 0 })
    }

    pub fn len(&self) -> usize {
        self.n
    }

    pub fn add(&mut self, bytes: &[u8]) -> Result<()> {
        std::fs::write(self.dir.path().join(format!("in{:04}.png", self.n)), bytes)?;
        self.n += 1;
        Ok(())
    }

    /// The tiled sheet as PNG bytes (4 columns of 384x216 thumbnails).
    pub fn finish(self) -> Result<Vec<u8>> {
        anyhow::ensure!(self.n > 0, "no stills for a contact sheet");
        let d = self.dir.path();
        let run = |c: &mut Command, what: &str| -> Result<()> {
            let o = crate::lifecycle::output(c, what, crate::lifecycle::global())?;
            anyhow::ensure!(o.status.success(), "{what} failed: {}", String::from_utf8_lossy(&o.stderr).lines().last().unwrap_or(""));
            Ok(())
        };
        for i in 0..self.n {
            let mut c = crate::childenv::command("ffmpeg");
            c.args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y", "-i"])
                .arg(d.join(format!("in{i:04}.png")))
                .args(["-vf", "scale=384:216:force_original_aspect_ratio=decrease,pad=384:216:(ow-iw)/2:(oh-ih)/2:color=gray"])
                .arg(d.join(format!("th{i:04}.png")));
            run(&mut c, "ffmpeg thumbnail")?;
        }
        let cols = 4.min(self.n);
        let rows = self.n.div_ceil(cols).max(1);
        let mut c = crate::childenv::command("ffmpeg");
        c.args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y", "-framerate", "1", "-i"])
            .arg(d.join("th%04d.png"))
            .args(["-vf", &format!("tile={cols}x{rows}:padding=4:color=white"), "-frames:v", "1"])
            .arg(d.join("sheet.png"));
        run(&mut c, "ffmpeg contact sheet")?;
        Ok(std::fs::read(d.join("sheet.png"))?)
    }
}

// ---- time anchors -------------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub enum Anchor {
    SceneStart,
    SceneEnd,
    TransitionStart,
    TransitionEnd,
    /// a scene-local frame number, in every scene
    Frame(u32),
    /// scene-local seconds, in every scene
    Time(f64),
    /// a frame of the whole film (`@372`): only in the scene that shows it
    FilmFrame(u64),
    /// seconds of the whole film (`@12.4s`): only in the scene that shows it
    FilmTime(f64),
}

impl Anchor {
    pub fn label(&self) -> String {
        match self {
            Anchor::SceneStart => "scene.start".into(),
            Anchor::SceneEnd => "scene.end".into(),
            Anchor::TransitionStart => "transition.start".into(),
            Anchor::TransitionEnd => "transition.end".into(),
            Anchor::Frame(f) => format!("{f}"),
            Anchor::Time(t) => format!("{t}s"),
            Anchor::FilmFrame(f) => format!("@{f}"),
            Anchor::FilmTime(t) => format!("@{t}s"),
        }
    }
}

/// Most anchors in one `--at`, and most stills (frames) of one `stills`/`preview` run.
pub const MAX_ANCHORS: usize = 32;
pub const MAX_STILLS: usize = 64;

pub fn parse_anchors(spec: &str) -> Result<Vec<Anchor>> {
    let mut out = Vec::new();
    for raw in spec.split(',') {
        let a = raw.trim();
        let anchor = match a {
            "scene.start" => Anchor::SceneStart,
            "scene.end" => Anchor::SceneEnd,
            "transition.start" => Anchor::TransitionStart,
            "transition.end" => Anchor::TransitionEnd,
            _ if a.starts_with('@') => {
                let g = &a[1..];
                if let Some(t) = g.strip_suffix('s').and_then(|x| x.parse::<f64>().ok()).filter(|t| t.is_finite() && *t >= 0.0) {
                    Anchor::FilmTime(t)
                } else if let Ok(f) = g.parse::<u64>() {
                    Anchor::FilmFrame(f)
                } else {
                    bail!("E_ANCHOR: unknown anchor '{a}'; a film time is @SECONDSs (@12.4s) or @FRAME (@372)")
                }
            }
            _ => {
                if let Some(t) =
                    a.strip_suffix('s').and_then(|x| x.parse::<f64>().ok()).filter(|t| t.is_finite() && *t >= 0.0 && !t.is_sign_negative())
                {
                    Anchor::Time(t)
                } else if let Ok(f) = a.parse::<u32>() {
                    Anchor::Frame(f)
                } else {
                    bail!(
                        "E_ANCHOR: unknown anchor '{a}'; use scene.start, scene.end, transition.start, transition.end, a frame number or seconds such as 1.5s (in every scene), or @12.4s / @372 (one moment of the whole film)"
                    )
                }
            }
        };
        if !out.contains(&anchor) {
            out.push(anchor);
        }
    }
    anyhow::ensure!(!out.is_empty(), "E_ANCHOR: --at needs at least one anchor");
    anyhow::ensure!(out.len() <= MAX_ANCHORS, "E_ANCHOR: at most {MAX_ANCHORS} anchors (got {})", out.len());
    Ok(out)
}

/// Scene-local frame an anchor resolves to in `scene`, if it applies there. `transition.start` is the first frame
/// of the overlap in the outgoing scene; `transition.end` is the first frame after the overlap in the incoming one.
/// A film time (`@12.4s`, `@372`) applies only to the scene that shows that frame of the program; inside a transition
/// overlap that is the incoming scene.
pub fn resolve(a: &Anchor, p: &Project, scene: &Scene) -> Option<u32> {
    let last = scene.frames.saturating_sub(1);
    let film = |g: u64| {
        let spans = crate::scene_edit::spans(p);
        let (id, start, _) = spans.iter().rev().find(|(_, s, e)| *s <= g && g < *e)?;
        (id == &scene.id).then(|| ((g - start) as u32).min(last))
    };
    match a {
        Anchor::FilmFrame(g) => film(*g),
        Anchor::FilmTime(t) => film(((t * p.fps.num as f64) / p.fps.den.max(1) as f64).round() as u64),
        Anchor::SceneStart => Some(0),
        Anchor::SceneEnd => Some(last),
        Anchor::Frame(f) => Some((*f).min(last)),
        Anchor::Time(t) => Some((((t * p.fps.num as f64) / p.fps.den.max(1) as f64).round() as u32).min(last)),
        Anchor::TransitionStart => {
            p.transitions.iter().find(|t| t.from == scene.id).map(|t| scene.frames.saturating_sub(t.frames).min(last))
        }
        Anchor::TransitionEnd => p.transitions.iter().find(|t| t.to == scene.id).map(|t| t.frames.min(last)),
    }
}

/// Frames for one scene: sorted, unique, each with the anchors that produced it.
pub fn scene_frames(anchors: &[Anchor], p: &Project, scene: &Scene) -> Vec<(u32, Vec<String>)> {
    let mut m: BTreeMap<u32, Vec<String>> = BTreeMap::new();
    for a in anchors {
        if let Some(f) = resolve(a, p, scene) {
            m.entry(f).or_default().push(a.label());
        }
    }
    m.into_iter().collect()
}

// ---- motion checks ------------------------------------------------------------------------------------------
//
// A scene page is sequential: frame N is only valid after frames 0..N were played, and every played frame is a
// compositor capture, so a "sparse seek" does not exist. The cost of the check is therefore proportional to the frames
// it covers, and it is bounded by covering only the first frames of a scene, a total frame budget, an element cap
// and a wall-clock budget; whatever is not covered is reported as `I_MOTION_CAPPED`.

/// Frames probed per scene (the first ones), over the whole project, and elements tracked per scene.
pub const MOTION_SCENE_FRAMES: u32 = 900;
pub const MOTION_TOTAL_FRAMES: u32 = 4500;
pub const MOTION_MAX_ELEMENTS: usize = 1000;
/// Wall-clock budget of the whole motion pass, shared between the scenes: each gets an equal share of what is left.
pub const MOTION_BUDGET_S: u64 = 150;

/// How many frames of a scene of `frames` frames to probe given what is left of the total budget.
pub fn motion_plan(frames: u32, total_left: u32) -> u32 {
    frames.min(MOTION_SCENE_FRAMES).min(total_left)
}

/// One element of one frame: centre and whether it is visible on the canvas.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pos {
    pub cx: f32,
    pub cy: f32,
    pub visible: bool,
}

/// Per-element tracks over the probed frames; ids are interned once.
pub struct Tracks {
    frames: usize,
    index: HashMap<String, usize>,
    names: Vec<String>,
    data: Vec<Vec<Option<Pos>>>,
}

impl Tracks {
    pub fn new(frames: u32) -> Tracks {
        Tracks { frames: frames as usize, index: HashMap::new(), names: Vec::new(), data: Vec::new() }
    }

    /// Record an element at frame `f`; false when the element cap is reached (the element is not tracked).
    pub fn add(&mut self, f: u32, id: &str, pos: Pos) -> bool {
        let i = match self.index.get(id) {
            Some(&i) => i,
            None => {
                if self.names.len() >= MOTION_MAX_ELEMENTS {
                    return false;
                }
                self.names.push(id.to_string());
                self.data.push(vec![None; self.frames]);
                self.index.insert(id.to_string(), self.names.len() - 1);
                self.names.len() - 1
            }
        };
        if let Some(slot) = self.data[i].get_mut(f as usize) {
            *slot = Some(pos);
        }
        true
    }
}

fn dist(a: Pos, b: Pos) -> f64 {
    f64::from(a.cx - b.cx).hypot(f64::from(a.cy - b.cy))
}

/// Findings from probed frames of one scene: `W_ONE_FRAME_POP` (visible, or hidden, for exactly one frame between
/// two frames of the other state) and `W_POSITION_JUMP` (an isolated move of more than `jump_px` between adjacent
/// frames, much larger than the moves just before and after it). Scene edges are never judged (cuts and
/// transitions are intentional). `frames` is the number of probed frames (a prefix of the scene).
pub fn analyze(scene: &str, frames: u32, fps: f64, jump_px: f64, tracks: &Tracks) -> Vec<Value> {
    let mut out = Vec::new();
    let min_hold = ((fps / 10.0).ceil() as u32).max(3);
    let t = |f: u32| (f as f64 / fps * 1000.0).round() / 1000.0;
    for (i, id) in tracks.names.iter().enumerate() {
        let d = &tracks.data[i];
        let at = |f: u32| d.get(f as usize).copied().flatten();
        let (mut pops, mut gaps, mut jumps): (Vec<u32>, Vec<u32>, Vec<(u32, f64)>) = (Vec::new(), Vec::new(), Vec::new());
        for f in 1..frames.saturating_sub(1) {
            let (Some(p), Some(c), Some(n)) = (at(f - 1), at(f), at(f + 1)) else { continue };
            if c.visible != p.visible && c.visible != n.visible && p.visible == n.visible {
                if c.visible { pops.push(f) } else { gaps.push(f) }
            }
            if p.visible && c.visible {
                let dd = dist(p, c);
                let before = if f >= 2 { at(f - 2).filter(|b| b.visible).map_or(0.0, |b| dist(b, p)) } else { 0.0 };
                let after = if n.visible { dist(c, n) } else { 0.0 };
                if dd > jump_px && dd > 3.0 * before.max(after) {
                    jumps.push((f, dd));
                }
            }
        }
        if let Some(&f) = pops.first() {
            out.push(json!({ "code": "W_ONE_FRAME_POP", "severity": "warning", "scene": scene, "id": id, "frame": f, "time_s": t(f),
                "frames": pops.iter().take(8).collect::<Vec<_>>(), "count": pops.len(),
                "detail": format!("element is visible for exactly one frame (frame {f}, {}s): it pops in and out", t(f)),
                "fix": format!("keep the element on screen for at least {min_hold} frames ({}s) or fade it with opacity over several frames; if the flash is a stray set() or visibility toggle, remove it", t(min_hold)),
                "fix_options": [{ "action": "hold", "min_frames": min_hold }] }));
        }
        if let Some(&f) = gaps.first() {
            out.push(json!({ "code": "W_ONE_FRAME_POP", "severity": "warning", "scene": scene, "id": id, "frame": f, "time_s": t(f),
                "frames": gaps.iter().take(8).collect::<Vec<_>>(), "count": gaps.len(),
                "detail": format!("element is hidden for exactly one frame (frame {f}, {}s) between two visible frames: it flickers", t(f)),
                "fix": "find the toggle that hides the element for one frame (a set() with opacity 0 or visibility, or an animation that restarts) and remove it or span it over several frames".to_string(),
                "fix_options": [{ "action": "remove", "what": "one-frame hide" }] }));
        }
        if let Some(&(f, dd)) = jumps.first() {
            let need = ((dd / 60.0).ceil() as u32).max(2);
            out.push(json!({ "code": "W_POSITION_JUMP", "severity": "warning", "scene": scene, "id": id, "frame": f, "time_s": t(f),
                "frames": jumps.iter().take(8).map(|j| j.0).collect::<Vec<_>>(), "count": jumps.len(), "distance_px": dd.round(),
                "detail": format!("element jumps {}px between frame {} and {f} inside the scene (neighbouring frames move far less)", dd.round(), f - 1),
                "fix": format!("tween the {}px move over at least {need} frames ({}s, about 60px per frame) instead of setting the position at once", dd.round(), t(need)),
                "fix_options": [{ "action": "tween", "property": "position", "distance_px": dd.round(), "min_frames": need }] }));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locates_the_tag_not_the_selector_string() {
        let html = "<html>\n<body>\n  <div class=\"a\" data-mosio-id=\"s/title\">Hi</div>\n<script>gsap.from('[data-mosio-id=\"s/title\"]')</script></body>";
        assert_eq!(locate_id(html, "s/title"), Some((3, 3)));
        assert_eq!(locate_id(html, "s/none"), None);
    }

    #[test]
    fn camera_findings_point_at_the_element_or_the_camera_block() {
        let html = "<p>\n<b data-mosio-id=\"s/x\">x</b>\n<script type=\"application/mosio-camera\">[]</script>";
        assert_eq!(camera_line(html), Some(3));
        let srcs = Sources(BTreeMap::from([("s".to_string(), ("scenes/a.html".to_string(), index_ids(html), camera_line(html)))]));
        let mut f = json!({ "scene": "s", "id": "s/x" });
        attach_camera_source(&mut f, &srcs);
        assert_eq!((f["at"].as_str(), f["camera_at"].as_str()), (Some("scenes/a.html:2"), Some("scenes/a.html:3")));
        let mut g = json!({ "scene": "s" });
        attach_camera_source(&mut g, &srcs);
        assert_eq!((g["at"].as_str(), g["camera_at"].as_str()), (Some("scenes/a.html:3"), Some("scenes/a.html:3")));
    }

    #[test]
    fn attach_source_adds_file_and_line() {
        let srcs = Sources(BTreeMap::from([(
            "s".to_string(),
            ("scenes/a.html".to_string(), index_ids("<p>\n<b data-mosio-id=\"s/x\">x</b>"), Some(7)),
        )]));
        let mut f = json!({ "scene": "s", "id": "s/x", "code": "E_TEXT_OVERFLOW" });
        attach_source(&mut f, &srcs);
        assert_eq!(f["at"], "scenes/a.html:2");
        assert_eq!(f["src"], json!({ "file": "scenes/a.html", "line": 2, "column": 1 }));
        let mut g = json!({ "scene": "s", "id": "s/missing" });
        attach_source(&mut g, &srcs);
        assert!(g.get("at").is_none());
    }

    #[test]
    fn crop_window_pads_and_clamps() {
        assert_eq!(crop_window([10.0, 10.0, 100.0, 50.0], (1280.0, 720.0), 16.0), Some((0, 0, 126, 76)));
        assert_eq!(crop_window([1200.0, 700.0, 200.0, 100.0], (1280.0, 720.0), 16.0), Some((1184, 684, 96, 36)));
        assert_eq!(crop_window([2000.0, 0.0, 10.0, 10.0], (1280.0, 720.0), 0.0), None);
    }

    #[test]
    fn anchors_parse_and_reject_unknown() {
        assert_eq!(
            parse_anchors("scene.start, transition.end,30,1.5s,scene.start").unwrap(),
            vec![Anchor::SceneStart, Anchor::TransitionEnd, Anchor::Frame(30), Anchor::Time(1.5)]
        );
        let e = parse_anchors("scene.mid").unwrap_err().to_string();
        assert!(e.starts_with("E_ANCHOR"), "{e}");
        assert!(parse_anchors("").is_err());
    }

    fn project() -> Project {
        serde_json::from_value(json!({ "mosio": 0, "name": "t", "width": 1280, "height": 720, "fps": 30, "seed": 1,
            "libraries": [], "shared": [], "assets": [],
            "scenes": [{ "id": "a", "src": "a.html", "frames": 90 }, { "id": "b", "src": "b.html", "frames": 60 }],
            "transitions": [{ "from": "a", "to": "b", "kind": "crossfade", "frames": 12 }], "audio": [] }))
        .unwrap()
    }

    #[test]
    fn film_time_anchors_resolve_in_the_scene_that_shows_them() {
        let p = project(); // a: frames 0..90, b: 78..138 (12-frame crossfade)
        let (a, b) = (&p.scenes[0], &p.scenes[1]);
        let all = parse_anchors("@1s,@2.8s,@100,@200").unwrap();
        assert_eq!(all[0], Anchor::FilmTime(1.0));
        assert_eq!(scene_frames(&all, &p, a), vec![(30, vec!["@1s".into()])]);
        // 2.8 s = frame 84, inside the overlap: the incoming scene; past the end: nowhere
        assert_eq!(scene_frames(&all, &p, b), vec![(6, vec!["@2.8s".into()]), (22, vec!["@100".into()])]);
        assert!(parse_anchors("@x").unwrap_err().to_string().contains("@12.4s"));
    }

    #[test]
    fn anchors_resolve_per_scene() {
        let p = project();
        let (a, b) = (&p.scenes[0], &p.scenes[1]);
        let all = parse_anchors("scene.start,scene.end,transition.start,transition.end,45,1s,9999").unwrap();
        assert_eq!(
            scene_frames(&all, &p, a),
            vec![
                (0, vec!["scene.start".into()]),
                (30, vec!["1s".into()]),
                (45, vec!["45".into()]),
                (78, vec!["transition.start".into()]),
                (89, vec!["scene.end".into(), "9999".into()])
            ]
        );
        assert_eq!(
            scene_frames(&all, &p, b),
            vec![
                (0, vec!["scene.start".into()]),
                (12, vec!["transition.end".into()]),
                (30, vec!["1s".into()]),
                (45, vec!["45".into()]),
                (59, vec!["scene.end".into(), "9999".into()])
            ]
        );
    }

    fn tracks(rows: &[(u32, f32, bool)]) -> Tracks {
        let mut t = Tracks::new(rows.len() as u32);
        for &(f, x, v) in rows {
            t.add(f, "s/a", Pos { cx: x, cy: 100.0, visible: v });
        }
        t
    }

    #[test]
    fn motion_cost_is_bounded_whatever_the_scene_length() {
        assert_eq!(motion_plan(10, 4500), 10);
        assert_eq!(motion_plan(18_000, 4500), MOTION_SCENE_FRAMES);
        assert_eq!(motion_plan(18_000, 120), 120);
        // a project of 50 long scenes never plans more than the total budget
        let mut left = MOTION_TOTAL_FRAMES;
        for _ in 0..50 {
            left -= motion_plan(18_000, left);
        }
        assert_eq!(left, 0);
        // a tracked element cap bounds memory
        let mut t = Tracks::new(3);
        let accepted =
            (0..MOTION_MAX_ELEMENTS + 50).filter(|i| t.add(0, &format!("e{i}"), Pos { cx: 0.0, cy: 0.0, visible: true })).count();
        assert_eq!(accepted, MOTION_MAX_ELEMENTS);
    }

    #[test]
    fn analyzing_a_full_budget_scene_is_fast() {
        let n = MOTION_SCENE_FRAMES;
        let mut t = Tracks::new(n);
        for e in 0..200 {
            for f in 0..n {
                t.add(f, &format!("s/e{e}"), Pos { cx: f as f32, cy: 5.0, visible: true });
            }
        }
        let start = std::time::Instant::now();
        assert!(analyze("s", n, 30.0, 200.0, &t).is_empty());
        assert!(start.elapsed().as_secs() < 5, "analysis took {:?}", start.elapsed());
    }

    #[test]
    fn flags_a_one_frame_pop_and_a_one_frame_gap() {
        let pop = tracks(&[(0, 10.0, false), (1, 10.0, false), (2, 10.0, true), (3, 10.0, false), (4, 10.0, false)]);
        let f = analyze("s", 5, 30.0, 200.0, &pop);
        assert_eq!(f.len(), 1);
        assert_eq!((f[0]["code"].as_str(), f[0]["frame"].as_u64()), (Some("W_ONE_FRAME_POP"), Some(2)));
        assert!(f[0]["detail"].as_str().unwrap().contains("visible for exactly one frame"));
        let gap = tracks(&[(0, 10.0, true), (1, 10.0, true), (2, 10.0, false), (3, 10.0, true), (4, 10.0, true)]);
        let g = analyze("s", 5, 30.0, 200.0, &gap);
        assert!(g[0]["detail"].as_str().unwrap().contains("hidden for exactly one frame"));
        assert!(g[0]["fix"].as_str().unwrap().contains("remove it"));
    }

    #[test]
    fn an_entrance_and_scene_edges_are_not_pops() {
        let ok = tracks(&[(0, 0.0, false), (1, 0.0, false), (2, 0.0, false), (3, 0.0, true), (4, 0.0, true), (5, 0.0, true)]);
        assert!(analyze("s", 6, 30.0, 200.0, &ok).is_empty());
        let edge = tracks(&[(0, 0.0, false), (1, 0.0, false), (2, 0.0, true)]);
        assert!(analyze("s", 3, 30.0, 200.0, &edge).is_empty());
    }

    #[test]
    fn flags_an_isolated_jump_but_not_a_fast_ease() {
        let jump = tracks(&[(0, 100.0, true), (1, 100.0, true), (2, 100.0, true), (3, 700.0, true), (4, 700.0, true), (5, 700.0, true)]);
        let f = analyze("s", 6, 30.0, 200.0, &jump);
        assert_eq!(
            (f[0]["code"].as_str(), f[0]["frame"].as_u64(), f[0]["distance_px"].as_f64()),
            (Some("W_POSITION_JUMP"), Some(3), Some(600.0))
        );
        assert!(f[0]["fix"].as_str().unwrap().contains("10 frames"));
        let fast = tracks(&[(0, 0.0, true), (1, 250.0, true), (2, 500.0, true), (3, 750.0, true), (4, 1000.0, true), (5, 1000.0, true)]);
        assert!(analyze("s", 6, 30.0, 200.0, &fast).is_empty());
    }

    #[test]
    fn crop_names_are_unique_and_short() {
        let a = crop_name("s", "a/b", "E_TEXT_OVERFLOW");
        let b = crop_name("s", "a-b", "E_TEXT_OVERFLOW");
        assert_ne!(a, b);
        let long = crop_name("s", &"x".repeat(5000), "E_OFF_CANVAS");
        assert!(long.len() < 80, "{long}");
        assert!(a.ends_with(".png") && !a.contains('/'));
    }

    #[test]
    fn crop_png_cuts_the_requested_window() {
        let (w, h) = (64u32, 48u32);
        let mut src = Vec::new();
        {
            let mut e = png::Encoder::new(&mut src, w, h);
            e.set_color(png::ColorType::Rgba);
            e.set_depth(png::BitDepth::Eight);
            e.write_header().unwrap().write_image_data(&vec![200u8; (w * h * 4) as usize]).unwrap();
        }
        let out = crop_png(&src, [10.0, 10.0, 8.0, 8.0], (64.0, 48.0)).unwrap();
        let (_, cw, ch) = crate::render::decode_image(&out).unwrap();
        assert_eq!((cw, ch), (34, 34));
        assert!(crop_png(&src, [1000.0, 0.0, 5.0, 5.0], (64.0, 48.0)).is_err());
    }

    #[cfg(unix)] // plants a symlink, FIFO or Unix mode
    #[test]
    fn writes_refuse_symlinks_in_the_output_tree() {
        let tmp = tempfile::tempdir().unwrap();
        let project = tmp.path().join("p");
        let victim = tmp.path().join("victim");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::create_dir_all(&victim).unwrap();
        // `out` is a link to somewhere else: the default output directory must be refused
        std::os::unix::fs::symlink(&victim, project.join("out")).unwrap();
        assert!(OutDir::open(&project, None, "out/inspect").is_err());
        assert!(std::fs::read_dir(&victim).unwrap().next().is_none());
        // `out/crops` as a link, and a crop file that is a link to an existing file
        std::fs::remove_file(project.join("out")).unwrap();
        let od = OutDir::open(&project, None, "out/inspect").unwrap();
        std::os::unix::fs::symlink(&victim, project.join("out/inspect/crops")).unwrap();
        assert!(od.write("crops/x.png", b"png").is_err());
        assert!(std::fs::read_dir(&victim).unwrap().next().is_none());
        std::fs::write(victim.join("secret"), b"keep").unwrap();
        std::os::unix::fs::symlink(victim.join("secret"), project.join("out/inspect/a.png")).unwrap();
        assert!(od.write("a.png", b"png").is_err());
        assert_eq!(std::fs::read(victim.join("secret")).unwrap(), b"keep");
        // a normal write works and replaces atomically
        assert!(od.write("b.png", b"1").is_ok() && od.write("b.png", b"2").is_ok());
        assert_eq!(std::fs::read(project.join("out/inspect/b.png")).unwrap(), b"2");
    }

    #[test]
    fn too_many_anchors_are_refused() {
        let spec = (0..=MAX_ANCHORS).map(|i| i.to_string()).collect::<Vec<_>>().join(",");
        assert!(parse_anchors(&spec).unwrap_err().to_string().starts_with("E_ANCHOR"));
        assert!(parse_anchors("-0s").is_err());
    }
}
