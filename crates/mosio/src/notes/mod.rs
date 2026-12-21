//! Review notes (`mosio.notes/1`): a human marks a frame or a time range of the video with a shape and a comment; an
//! agent reads the note, acts on it, and answers with a reply or a resolution that names the revision with the fix.
//!
//! Storage. The notes live in the project, not in `.mosio`: `review/notes.json` (the document) and
//! `review/captures/<id>.png` (the frame the note was made on, with the region drawn on it). They are tracked project
//! files, so every change goes through the revision path: under the project lock, against an optional base
//! (`--base-tree`, `--base-rev`), written atomically through `safefs` (no link is followed) and recorded as a revision
//! with the author. A note edit never touches scenes, assets or the manifest, so it cannot change a render key.
//!
//! Geometry is in composition pixels. The element under the region comes from the same inspector geometry as
//! `mosio preview` / `inspect`, at the exact frame, and the scene source line from `review::Sources`.
//!
//! Time. A note carries the global frame (the project timeline), the seconds it stands for and the rational fps of
//! the project. A global frame inside a transition overlap resolves to the incoming scene.

use crate::export::Opts;
use crate::inspect::{ElementBox, Rect};
use crate::project::Project;
use crate::revision::{self, Author, Base, CommitMeta};
use crate::safefs::Root;
use crate::{BaseArgs, RenderArgs, review};
use anyhow::{Context, Result, bail, ensure};
use clap::Subcommand;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

mod cli;
mod draw;
mod ops;
mod review_link;
#[cfg(test)]
mod tests;
mod time;

pub(crate) use self::cli::*;
pub use self::draw::*;
pub use self::ops::*;
pub use self::review_link::*;
pub use self::time::*;

pub const SCHEMA: &str = "mosio.notes/1";
pub const NOTES_FILE: &str = "review/notes.json";
pub const CAPTURES_DIR: &str = "review/captures";
pub const MAX_TEXT: usize = 4000;
pub const MAX_REPLY_TEXT: usize = 2000;
pub const MAX_NOTES: usize = 500;
pub const MAX_REPLIES: usize = 50;
pub const MAX_STROKE_POINTS: usize = 2000;
/// a stroke may travel at most this many times the longer canvas side (bounds the drawing work)
const MAX_STROKE_TRAVEL: f64 = 20.0;
/// a write is refused when the document would be larger than this (half the read cap, so a document always stays readable)
pub const MAX_DOC_BYTES: usize = 8 << 20;
const MAX_FILE_BYTES: u64 = 16 << 20;
/// largest capture image `show`/the agent tools will hand out
pub const MAX_CAPTURE_BYTES: u64 = 8 << 20;
/// captures wider than this are scaled down (the note keeps the composition geometry)
pub const MAX_CAPTURE_WIDTH: u32 = 1280;
const COORD_LIMIT: f64 = 100_000.0;

// ---- data model -----------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Pt {
    pub x: f64,
    pub y: f64,
}

/// The marked region, in composition pixels.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Shape {
    Point { at: Pt },
    Box { rect: Rect },
    Arrow { from: Pt, to: Pt },
    Stroke { points: Vec<Pt> },
}

impl Shape {
    pub fn kind(&self) -> &'static str {
        match self {
            Shape::Point { .. } => "point",
            Shape::Box { .. } => "box",
            Shape::Arrow { .. } => "arrow",
            Shape::Stroke { .. } => "stroke",
        }
    }

    pub fn validate(&self) -> Result<()> {
        let ok = |v: f64| v.is_finite() && v.abs() <= COORD_LIMIT;
        let pt = |p: &Pt| ok(p.x) && ok(p.y);
        let good = match self {
            Shape::Point { at } => pt(at),
            Shape::Box { rect } => ok(rect.x) && ok(rect.y) && ok(rect.width) && ok(rect.height) && rect.width >= 0.0 && rect.height >= 0.0,
            Shape::Arrow { from, to } => pt(from) && pt(to),
            Shape::Stroke { points } => (2..=MAX_STROKE_POINTS).contains(&points.len()) && points.iter().all(pt),
        };
        ensure!(
            good,
            "E_NOTE_SHAPE: the shape needs finite coordinates within +-{COORD_LIMIT} (a box with width and height >= 0, a stroke with 2..={MAX_STROKE_POINTS} points)"
        );
        Ok(())
    }

    /// The shape clamped to the composition (`w` x `h`): drawing and storing are bounded by the canvas, never by the
    /// coordinates a client sent. A box entirely outside it, or a stroke that travels more than 20 canvas widths, is refused.
    pub fn fit(&self, w: f64, h: f64) -> Result<Shape> {
        let c = |p: &Pt| Pt { x: (p.x.clamp(0.0, w) * 100.0).round() / 100.0, y: (p.y.clamp(0.0, h) * 100.0).round() / 100.0 };
        Ok(match self {
            Shape::Point { at } => Shape::Point { at: c(at) },
            Shape::Box { rect } => {
                let (a, b) = (c(&Pt { x: rect.x, y: rect.y }), c(&Pt { x: rect.x + rect.width, y: rect.y + rect.height }));
                let r = Rect { x: a.x, y: a.y, width: b.x - a.x, height: b.y - a.y };
                ensure!(
                    !((r.width <= 0.0 && rect.width > 0.0) || (r.height <= 0.0 && rect.height > 0.0)),
                    "E_NOTE_SHAPE: the box is outside the composition"
                );
                Shape::Box { rect: r }
            }
            Shape::Arrow { from, to } => Shape::Arrow { from: c(from), to: c(to) },
            Shape::Stroke { points } => {
                let pts: Vec<Pt> = points.iter().map(c).collect();
                let travel: f64 = pts.windows(2).map(|p| (p[1].x - p[0].x).hypot(p[1].y - p[0].y)).sum();
                ensure!(travel <= MAX_STROKE_TRAVEL * w.max(h), "E_NOTE_SHAPE: the stroke is too long ({travel:.0} px)");
                Shape::Stroke { points: pts }
            }
        })
    }

    /// The point that decides which element a note is about: the point itself, the centre of a box or a stroke, the tip
    /// of an arrow.
    pub fn anchor(&self) -> Pt {
        match self {
            Shape::Point { at } => *at,
            Shape::Box { rect } => Pt { x: rect.x + rect.width / 2.0, y: rect.y + rect.height / 2.0 },
            Shape::Arrow { to, .. } => *to,
            Shape::Stroke { points } => {
                let b = bounds(points);
                Pt { x: b.x + b.width / 2.0, y: b.y + b.height / 2.0 }
            }
        }
    }
}

fn bounds(pts: &[Pt]) -> Rect {
    let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    for p in pts {
        x0 = x0.min(p.x);
        y0 = y0.min(p.y);
        x1 = x1.max(p.x);
        y1 = y1.max(p.y);
    }
    if pts.is_empty() {
        return Rect { x: 0.0, y: 0.0, width: 0.0, height: 0.0 };
    }
    Rect { x: x0, y: y0, width: x1 - x0, height: y1 - y0 }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FpsRat {
    pub num: u32,
    pub den: u32,
}

/// When: the global frame (and the exclusive end of a range) with the seconds they stand for, at the project's fps.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Time {
    pub fps: FpsRat,
    pub frame: u64,
    pub time_s: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_frame: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_time_s: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SceneRef {
    pub id: String,
    /// scene-local frame of `time.frame`
    pub frame: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RevisionRef {
    /// HEAD when the note was made (null before the first revision)
    pub id: Option<String>,
    /// working-tree token the note was made on
    pub tree: String,
    /// token of the project files outside `review/`: what "the video changed since" compares (a note edit changes `tree`)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
}

/// The files this module owns: the document and the captures (other files below `review/` are the project's).
fn is_notes_path(k: &str) -> bool {
    k == NOTES_FILE || k.strip_prefix(CAPTURES_DIR).is_some_and(|r| r.starts_with('/'))
}

/// Review notes are the log across versions, not part of the video: a restore (rollback, undo, redo, take switch)
/// leaves `review/notes.json` and `review/captures/` exactly as they are in the working tree.
pub(crate) fn kept_on_restore(path: &str) -> bool {
    is_notes_path(path)
}

/// `review/captures/n<1..9 digits>.png`, the only place a capture may be read from.
pub fn valid_capture_path(p: &str) -> bool {
    p.strip_prefix("review/captures/n")
        .and_then(|r| r.strip_suffix(".png"))
        .is_some_and(|d| !d.is_empty() && d.len() <= 9 && d.bytes().all(|b| b.is_ascii_digit()))
}

/// The bytes of a capture, or why they are not served: a valid path, a regular file reached without a link, at most
/// [`MAX_CAPTURE_BYTES`], with a PNG signature. `notes show` reports a capture only if this passes.
pub fn read_capture(project: &Path, path: &str) -> Result<Vec<u8>> {
    ensure!(valid_capture_path(path), "E_NOTE_CAPTURE: {path:?} is not a review capture path");
    let bytes = Root::open(project)?
        .read(Path::new(path), MAX_CAPTURE_BYTES)
        .map_err(|_| anyhow::anyhow!("E_NOTE_CAPTURE: {path} is not a plain file of at most {MAX_CAPTURE_BYTES} bytes"))?
        .with_context(|| format!("E_NOTE_CAPTURE: {path} does not exist"))?;
    ensure!(bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]), "E_NOTE_CAPTURE: {path} is not a PNG");
    Ok(bytes)
}

/// Token of every tracked file outside `review/` (same hash as the working-tree token, over fewer files).
pub fn content_token(project: &Path) -> Result<String> {
    let files: BTreeMap<String, String> = revision::tree_files(project)?.into_iter().filter(|(k, _)| !is_notes_path(k)).collect();
    Ok(blake3::hash(serde_json::to_string(&files)?.as_bytes()).to_hex()[..16].to_string())
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Element {
    pub id: String,
    pub scene: String,
    pub rect: Rect,
    /// `file:line` of the element in the scene source when the note was made
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Capture {
    pub path: String,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Reply {
    pub id: String,
    pub created: String,
    pub author: Author,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Resolution {
    /// the revision that holds the fix (or that the decision was made on)
    pub revision: String,
    pub by: Author,
    pub at: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Status {
    #[serde(rename = "open")]
    Open,
    #[serde(rename = "resolved")]
    Resolved,
    #[serde(rename = "wont-fix")]
    WontFix,
}

impl Status {
    pub fn parse(s: &str) -> Result<Status> {
        match s {
            "open" => Ok(Status::Open),
            "resolved" => Ok(Status::Resolved),
            "wont-fix" => Ok(Status::WontFix),
            _ => bail!("E_NOTE_STATUS: status must be open, resolved or wont-fix (got {s:?})"),
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Status::Open => "open",
            Status::Resolved => "resolved",
            Status::WontFix => "wont-fix",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Note {
    pub id: String,
    pub created: String,
    pub updated: String,
    pub author: Author,
    pub revision: RevisionRef,
    pub time: Time,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scene: Option<SceneRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shape: Option<Shape>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub element: Option<Element>,
    pub text: String,
    #[serde(default)]
    pub replies: Vec<Reply>,
    pub status: Status,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolution: Option<Resolution>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capture: Option<Capture>,
    /// `pending` while the frame capture is still to be taken (`notes add --defer-capture`), `failed` when it could not
    /// be (see `capture_error`); absent once the capture is attached, or when none was asked for
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capture_status: Option<String>,
    /// why the capture failed
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capture_error: Option<String>,
    /// fields a newer writer added: kept when the document is written back
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Doc {
    pub schema: String,
    pub notes: Vec<Note>,
}

impl Default for Doc {
    fn default() -> Doc {
        Doc { schema: SCHEMA.into(), notes: Vec::new() }
    }
}

impl Doc {
    fn find(&mut self, id: &str) -> Result<&mut Note> {
        self.notes.iter_mut().find(|n| n.id == id).with_context(|| format!("E_NOTE_NOT_FOUND: no note {id}"))
    }

    fn next_id(&self) -> String {
        let max = self.notes.iter().filter_map(|n| n.id.strip_prefix('n').and_then(|d| d.parse::<u64>().ok())).max().unwrap_or(0);
        format!("n{}", max.saturating_add(1))
    }
}

/// The notes document of a project (empty when there is none). Read without following links, size-capped.
pub fn load(project: &Path) -> Result<Doc> {
    let root = Root::open(project)?;
    let Some(bytes) = root.read(Path::new(NOTES_FILE), MAX_FILE_BYTES).map_err(|e| anyhow::anyhow!("E_NOTES_READ: {NOTES_FILE}: {e:#}"))?
    else {
        return Ok(Doc::default());
    };
    let doc: Doc =
        serde_json::from_slice(&bytes).map_err(|e| anyhow::anyhow!("E_NOTES_FORMAT: {NOTES_FILE} is not a {SCHEMA} document: {e}"))?;
    ensure!(doc.schema == SCHEMA, "E_NOTES_SCHEMA: {NOTES_FILE} has schema {:?}; this engine reads {SCHEMA}", doc.schema);
    let mut seen = std::collections::HashSet::new();
    for n in &doc.notes {
        let ok = n.id.strip_prefix('n').is_some_and(|d| !d.is_empty() && d.len() <= 9 && d.bytes().all(|b| b.is_ascii_digit()));
        ensure!(ok && seen.insert(n.id.as_str()), "E_NOTES_FORMAT: {NOTES_FILE} has an invalid or repeated note id {:?}", n.id);
    }
    Ok(doc)
}

/// The document as it will be written; refused (before anything is written) when it would pass [`MAX_DOC_BYTES`].
fn render_doc(doc: &Doc) -> Result<Vec<u8>> {
    let mut bytes = serde_json::to_vec_pretty(doc)?;
    bytes.push(b'\n');
    ensure!(
        bytes.len() <= MAX_DOC_BYTES,
        "E_NOTES_LIMIT: the notes document would be {} bytes; the limit is {MAX_DOC_BYTES}. Close or delete old notes first",
        bytes.len()
    );
    Ok(bytes)
}

/// A note write records the whole tree as a revision, so it is refused without a first revision, and while the project has changes outside the notes
/// that are not in a revision yet: they would be attributed to the note's author.
fn ensure_clean_outside_notes(project: &Path, st: &revision::Store) -> Result<()> {
    let head = st.head().context("E_NOTES_NO_REVISION: the project has no revision yet; make a first commit (mosio commit) before adding notes, so a note edit does not record the whole project")?;
    let keep = |m: BTreeMap<String, String>| m.into_iter().filter(|(k, _)| !is_notes_path(k)).collect::<BTreeMap<_, _>>();
    ensure!(
        keep(st.load(&head)?.files) == keep(revision::tree_files(project)?),
        "E_NOTES_DIRTY: the project has uncommitted changes outside the notes; commit them first (mosio commit), so the note edit does not record them"
    );
    Ok(())
}
