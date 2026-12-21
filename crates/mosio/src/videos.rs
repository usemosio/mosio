//! Several videos in one project (docs/PROJECT-FORMAT.md "Videos", docs/design/MULTI-VIDEO.md).
//!
//! The manifest keeps the primary video in its top-level fields and lists the others under `videos.more`. The Core
//! works on the normalised list ([`Project::video_list`]) and on [`Project::resolve_video`], which turns one video into
//! a plain single-video project, so plan, cache keys and render are the ones of the equivalent standalone project. A
//! video id is never a cache input. Untracked state lives in `.mosio/active-video` and, for videos other than the
//! primary one, `.mosio/videos/<id>/last-render.json`.

use crate::project::{MAIN_VIDEO, Project, Video, VideoScene, valid_video_id};
use crate::revision::{self, Base, CommitMeta};
use crate::safefs::Root;
use anyhow::{Result, anyhow, bail, ensure};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

const ACTIVE: &str = ".mosio/active-video";

/// The video a command works on and why it was chosen.
pub struct Sel {
    pub id: String,
    pub name: Option<String>,
    pub primary: bool,
    /// the manifest has a `videos` block (output goes to `out/<id>/`)
    pub has_block: bool,
    pub warnings: Vec<Value>,
}

impl Sel {
    /// Where the last render's unit inputs are kept: the primary video keeps the project-wide file.
    pub fn state_path(&self) -> String {
        if self.primary { ".mosio/last-render.json".into() } else { format!(".mosio/videos/{}/last-render.json", self.id) }
    }

    /// `out/` of a project without a `videos` block, else `out/<id>/`.
    pub fn out_dir(&self, project: &Path) -> PathBuf {
        if self.has_block { project.join("out").join(&self.id) } else { project.join("out") }
    }

    /// The default output file of a render: `<out_dir>/<name><suffix>`, the project name made a plain file name
    /// ([`file_stem`]). `out/` (and `out/<id>/`) must be real folders of the project, not links: a project can come from
    /// anyone, and its render never writes outside it.
    pub fn out_file(&self, project: &Path, name: &str, suffix: &str) -> Result<PathBuf> {
        let dir = self.out_dir(project);
        for d in [project.join("out"), dir.clone()] {
            if std::fs::symlink_metadata(&d).is_ok_and(|m| m.file_type().is_symlink()) {
                bail!(
                    "E_OUTPUT: {} is a symlink; a render writes only inside the project (fix: remove the link, or give --out)",
                    d.display()
                );
            }
        }
        Ok(dir.join(format!("{}{suffix}", file_stem(name))))
    }
}

/// The project name as one file name: path separators, the characters Windows refuses, control characters and leading
/// dots become `-` or go away, so `"name": "../../x"` stays `out/x.mp4`. An empty result is `video`.
pub fn file_stem(name: &str) -> String {
    let mapped: String = name
        .chars()
        .map(|c| if c.is_control() || matches!(c, '/' | '\\' | '<' | '>' | ':' | '"' | '|' | '?' | '*') { '-' } else { c })
        .collect();
    let stem = mapped.trim_start_matches(['.', ' ']).trim_end_matches(['.', ' ']);
    let stem: String = stem.chars().take(120).collect();
    // device names Windows opens instead of a file (`NUL.mp4` is the null device)
    let base = stem.split('.').next().unwrap_or_default().trim_end().to_ascii_uppercase();
    let device = ["CON", "PRN", "AUX", "NUL"].contains(&base.as_str())
        || (base.len() == 4 && (base.starts_with("COM") || base.starts_with("LPT")) && base.as_bytes()[3].is_ascii_digit());
    if stem.is_empty() {
        "video".into()
    } else if device {
        format!("_{stem}")
    } else {
        stem
    }
}

impl Sel {
    /// The additive `video` object of a command result.
    pub fn json(&self, p: &Project) -> Value {
        json!({ "id": self.id, "name": self.name, "width": p.width, "height": p.height, "fps": p.fps, "frames": p.total_frames() })
    }
}

/// The recorded active video (untrusted file: bounded, never followed through a link, must be a valid id).
fn read_active(dir: &Path) -> Option<String> {
    let bytes = Root::open(dir).ok()?.read(Path::new(ACTIVE), 64).ok()??;
    let t = String::from_utf8(bytes).ok()?.trim().to_string();
    valid_video_id(&t).then_some(t)
}

fn unknown(p: &Project, id: &str) -> anyhow::Error {
    let ids: Vec<String> = p.video_list().into_iter().map(|v| v.id).collect();
    anyhow!("E_VIDEO_UNKNOWN: no video '{id}' (fix: use one of: {})", ids.join(", "))
}

/// Resolution order: `--video`, the active video, `videos.default`, the primary video. A project without a `videos`
/// block has the one video `main` and never reads the active file.
pub fn select(dir: &Path, p: &Project, explicit: Option<&str>) -> Result<Sel> {
    let list = p.video_list();
    let mut warnings = Vec::new();
    let fallback = p.videos.as_ref().and_then(|b| b.default.clone()).unwrap_or_else(|| p.primary_video_id());
    let id = match explicit {
        Some(e) => e.to_string(),
        None if p.videos.is_some() => match read_active(dir) {
            Some(a) if list.iter().any(|v| v.id == a) => a,
            Some(a) => {
                warnings.push(json!({ "code": "W_VIDEO_ACTIVE_STALE",
                    "message": format!("the active video '{a}' no longer exists; using '{fallback}'"),
                    "fix": "run `mosio videos P set-active ID`" }));
                fallback
            }
            None => fallback,
        },
        None => MAIN_VIDEO.to_string(),
    };
    let v = list.iter().find(|v| v.id == id).ok_or_else(|| unknown(p, &id))?;
    Ok(Sel { id: v.id.clone(), name: v.name.clone(), primary: v.primary, has_block: p.videos.is_some(), warnings })
}

/// Load the manifest, select a video and resolve it to a plain project. The command works on the result.
pub fn load(dir: &Path, explicit: Option<&str>) -> Result<(Project, Sel)> {
    let full = Project::load_video_checked(dir)?;
    resolve(dir, &full, explicit)
}

pub fn resolve(dir: &Path, full: &Project, explicit: Option<&str>) -> Result<(Project, Sel)> {
    let sel = select(dir, full, explicit)?;
    let p = full.resolve_video(&sel.id)?;
    Ok((p, sel))
}

/// `mosio videos P list`
pub fn list(dir: &Path) -> Result<Value> {
    let p = Project::load_video_checked(dir)?;
    let sel = select(dir, &p, None)?;
    let recorded = read_active(dir).filter(|a| p.video_list().iter().any(|v| &v.id == a));
    let default = p.videos.as_ref().and_then(|b| b.default.clone()).unwrap_or_else(|| p.primary_video_id());
    let mut videos = Vec::new();
    for v in p.video_list() {
        let d = p.resolve_video(&v.id)?;
        videos.push(json!({ "id": v.id, "name": v.name, "primary": v.primary, "active": recorded.as_deref() == Some(v.id.as_str()),
            "default": v.id == default, "width": d.width, "height": d.height, "fps": d.fps, "frames": d.total_frames(),
            "scenes": d.scenes.len() }));
    }
    Ok(json!({ "ok": true, "videos": videos, "active": recorded, "default": default, "selected": sel.id,
        "tree": revision::tree_token(dir)?, "warnings": sel.warnings }))
}

/// `mosio videos P resolve [--video ID]`: what `list` reports plus the selected video as a plain single-video manifest
/// (`manifest`) and its identity (`video`). Studio's snapshot, timeline and live preview read the video from this, so the
/// Core stays the only owner of how a video is resolved. `explicit` wins over the active video.
pub fn resolve_cmd(dir: &Path, explicit: Option<&str>) -> Result<Value> {
    let mut out = list(dir)?;
    let full = Project::load_video_checked(dir)?;
    let (p, sel) = resolve(dir, &full, explicit)?;
    out["video"] = json!({ "id": sel.id, "name": sel.name, "primary": sel.primary });
    out["manifest"] = serde_json::to_value(&p)?;
    Ok(out)
}

/// `mosio videos P set-active ID`: record the active video. Not content: outside the tree, in no revision, in no key.
/// `expect` makes it a compare-and-set against the video a command would use now.
pub fn set_active(dir: &Path, id: &str, expect: Option<&str>) -> Result<Value> {
    let p = Project::load_video_checked(dir)?;
    ensure!(p.video_list().iter().any(|v| v.id == id), "{}", unknown(&p, id));
    revision::guarded(dir, &Base::default(), |_| {
        let previous = select(dir, &p, None)?.id;
        if let Some(e) = expect {
            ensure!(
                e == previous,
                "E_REVISION_CONFLICT: the active video is '{previous}', not '{e}' (fix: re-read `mosio videos P list` and retry)"
            );
        }
        Root::open(dir)?.write_atomic(Path::new(ACTIVE), format!("{id}\n").as_bytes(), false)?;
        Ok(json!({ "ok": true, "active": id, "previous": previous }))
    })
}

#[derive(Debug, Clone, Default)]
pub struct Dup {
    pub from: String,
    pub new_id: String,
    pub name: Option<String>,
    /// explicit output size
    pub size: Option<(u32, u32)>,
    /// aspect ratio; the new size keeps the source's pixel count
    pub ratio: Option<(u32, u32)>,
}

/// Longest side of a video (the same bound `--size` and `--ratio` are held to).
pub const MAX_SIDE: u32 = 16384;

pub fn parse_size(t: &str) -> Result<(u32, u32)> {
    let bad = || anyhow!("E_VIDEO_SIZE: '{t}' is not WxH (for example 1080x1920)");
    let (w, h) = t.split_once('x').ok_or_else(bad)?;
    let (w, h): (u32, u32) = (w.parse().map_err(|_| bad())?, h.parse().map_err(|_| bad())?);
    ensure!((1..=MAX_SIDE).contains(&w) && (1..=MAX_SIDE).contains(&h), "E_VIDEO_SIZE: '{t}' is outside 1..={MAX_SIDE} per side");
    Ok((w, h))
}

pub fn parse_ratio(t: &str) -> Result<(u32, u32)> {
    let bad = || anyhow!("E_VIDEO_SIZE: '{t}' is not an aspect ratio A:B (for example 9:16)");
    let (a, b) = t.split_once(':').ok_or_else(bad)?;
    let (a, b): (u32, u32) = (a.parse().map_err(|_| bad())?, b.parse().map_err(|_| bad())?);
    ensure!((1..=9999).contains(&a) && (1..=9999).contains(&b), "{}", bad());
    Ok((a, b))
}

/// The size of aspect ratio `a:b` with (about) the pixel count of `w`x`h`, both sides even: 1920x1080 as 9:16 is 1080x1920.
pub fn ratio_size(w: u32, h: u32, a: u32, b: u32) -> (u32, u32) {
    let area = w as f64 * h as f64;
    let nw = (area * a as f64 / b as f64).sqrt();
    // saturating: an absurd ratio yields a size the caller then refuses (E_VIDEO_SIZE) instead of overflowing
    let even = |x: f64| ((x / 2.0).round().min(u32::MAX as f64 / 4.0) as u32).max(1) * 2;
    (even(nw), even(nw * b as f64 / a as f64))
}

/// Add the copy to the manifest (not written, not committed).
fn apply_duplicate(p: &mut Project, d: &Dup) -> Result<Value> {
    let src = p.resolve_video(&d.from)?;
    ensure!(
        valid_video_id(&d.new_id),
        "E_VIDEO_ID: video id '{}' must match [a-z0-9][a-z0-9-]{{0,31}} (fix: use lowercase letters, digits and '-')",
        d.new_id
    );
    ensure!(
        !p.video_list().iter().any(|v| v.id == d.new_id),
        "E_VIDEO_EXISTS: a video '{}' already exists (fix: choose another id with --as)",
        d.new_id
    );
    let mut v = match p.videos.as_ref().and_then(|b| b.more.iter().find(|v| v.id == d.from)) {
        Some(v) => v.clone(),
        None => Video {
            id: String::new(),
            name: None,
            width: None,
            height: None,
            fps: None,
            background: None,
            scenes: src.scenes.iter().map(|s| VideoScene { scene: s.id.clone(), frames: None }).collect(),
            transitions: src.transitions.clone(),
            audio: src.audio.clone(),
            params: None,
            output: None,
            extensions: Default::default(),
        },
    };
    let (w, h) = match (d.size, d.ratio) {
        (Some(s), _) => s,
        (None, Some((a, b))) => ratio_size(src.width, src.height, a, b),
        (None, None) => (src.width, src.height),
    };
    ensure!(
        w <= MAX_SIDE && h <= MAX_SIDE,
        "E_VIDEO_SIZE: size {w}x{h} is over {MAX_SIDE} per side (fix: use a smaller --size, or a milder --ratio)"
    );
    ensure!(w > 0 && h > 0 && w % 2 == 0 && h % 2 == 0, "E_SIZE: size {w}x{h} must be non-zero and even (fix: use even dimensions)");
    v.id = d.new_id.clone();
    v.name = d.name.clone();
    v.width = (w != p.width).then_some(w);
    v.height = (h != p.height).then_some(h);
    let block = p.videos.get_or_insert_with(Default::default);
    block.more.push(v);
    if !p.requires.iter().any(|r| r.split_once(">=").is_some_and(|(n, _)| n.trim() == "videos")) {
        p.requires.push("videos>=1".into());
    }
    Ok(json!({ "op": "video-duplicate", "video": d.new_id, "from": d.from, "width": w, "height": h, "changed": true }))
}

/// `mosio videos P duplicate ID --as NEW`: one transaction under the project lock. Verify the base, add the video to
/// `mosio.json`, validate, write and commit one revision. The scene documents are shared, not copied.
pub fn duplicate(dir: &Path, d: &Dup, base: &Base, mut meta: CommitMeta) -> Result<Value> {
    ensure!(
        base.tree.is_some() || base.rev.is_some(),
        "E_BASE_REQUIRED: videos duplicate needs --base-tree or --base-rev (read the project, then retry with its token)"
    );
    // the fingerprint covers the whole request, so a retry with the same key but another copy is refused, not replayed
    let request = format!("videos duplicate {} as {} name={:?} size={:?} ratio={:?}", d.from, d.new_id, d.name, d.size, d.ratio);
    let fingerprint = revision::request_fingerprint(&request, meta.author.as_ref(), base);
    meta.request_fingerprint = meta.idempotency_key.as_ref().map(|_| fingerprint.clone());
    let key = meta.idempotency_key.clone();
    let meta = &meta;
    let guarded = revision::guarded_with(dir, base, key.as_deref().map(|k| (k, fingerprint.as_str())), |st| {
        let manifest = dir.join("mosio.json");
        let old = std::fs::read(&manifest)?;
        let mut p = Project::load(dir)?;
        let known: HashSet<(&str, String)> = p.check(dir, false).errors.into_iter().map(|e| (e.code, e.message)).collect();
        let mut note = apply_duplicate(&mut p, d)?;
        if let Some(e) = p.check(dir, false).errors.into_iter().find(|e| !known.contains(&(e.code, e.message.clone()))) {
            bail!("{}: videos duplicate rejected, the project would be invalid: {} (fix: {})", e.code, e.message, e.fix);
        }
        revision::atomic_write(dir, &manifest, p.to_manifest()?.as_bytes())?;
        let (w, h) = (note["width"].clone(), note["height"].clone());
        if let Some(a) = &meta.author {
            note["author"] = json!(a);
        }
        let pending = std::fs::read(dir.join(revision::PENDING_OPS)).ok();
        let message = format!("videos duplicate {} as {}", d.from, d.new_id);
        match revision::note_op(dir, note).and_then(|()| st.commit_with(&message, meta)) {
            Ok((rev, created)) => Ok(json!({ "ok": true,
                "video": { "id": d.new_id, "name": d.name, "width": w, "height": h },
                "files": ["mosio.json"], "revision": { "id": rev.id, "created": created }, "tree": revision::tree_token(dir)?,
                "next": "mosio videos P set-active, then mosio render P --video ID" })),
            Err(e) => {
                // best effort, under the lock: the commit error is the one the caller needs
                let restored = revision::atomic_write(dir, &manifest, &old);
                let ops = dir.join(revision::PENDING_OPS);
                match pending {
                    Some(b) => revision::atomic_write(dir, &ops, &b).ok(),
                    None => std::fs::remove_file(&ops).ok(),
                };
                match restored {
                    Ok(()) => Err(e),
                    Err(r) => Err(e.context(format!("and restoring mosio.json failed: {r:#}"))),
                }
            }
        }
    })?;
    Ok(match guarded {
        revision::Guarded::Ran(v) => v,
        revision::Guarded::Replayed(rev) => {
            let copy = Project::load(dir)?.resolve_video(&d.new_id)?;
            json!({ "ok": true, "replayed": true, "video": { "id": d.new_id, "name": d.name, "width": copy.width, "height": copy.height },
            "files": ["mosio.json"], "revision": { "id": rev.id, "created": false }, "tree": revision::tree_token(dir)? })
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ratio_keeps_the_pixel_count() {
        assert_eq!(ratio_size(1920, 1080, 9, 16), (1080, 1920));
        assert_eq!(ratio_size(1920, 1080, 1, 1), (1440, 1440));
        assert_eq!(ratio_size(64, 36, 16, 9), (64, 36));
        assert!(parse_ratio("9:0").is_err() && parse_size("10x").is_err());
    }

    #[test]
    fn a_project_name_is_one_file_name_inside_out() {
        assert_eq!(file_stem("promo"), "promo");
        assert_eq!(file_stem("Spring sale 2026"), "Spring sale 2026");
        assert_eq!(file_stem("nul"), "_nul");
        assert_eq!(file_stem("COM1.x"), "_COM1.x");
        assert_eq!(file_stem("console"), "console");
        for bad in ["../../x", "..\\..\\x", "/etc/x", "C:\\x", "a/../../b", "..", ".", "", "  ", "a\0b", "x\n"] {
            let s = file_stem(bad);
            assert!(!s.is_empty() && !s.starts_with('.') && !s.contains(['/', '\\', ':', '\0', '\n']), "{bad:?} -> {s:?}");
            assert_eq!(Path::new("out").join(&s).components().count(), 2, "{bad:?} -> {s:?}");
        }
        let sel = Sel { id: "main".into(), name: None, primary: true, has_block: false, warnings: vec![] };
        let d = tempfile::tempdir().unwrap();
        let f = sel.out_file(d.path(), "../../escaped", ".mp4").unwrap();
        assert!(f.starts_with(d.path().join("out")) && f.parent() == Some(d.path().join("out").as_path()), "{}", f.display());
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_out_folder_is_refused() {
        let d = tempfile::tempdir().unwrap();
        let (proj, elsewhere) = (d.path().join("p"), d.path().join("elsewhere"));
        std::fs::create_dir_all(&proj).unwrap();
        std::fs::create_dir_all(&elsewhere).unwrap();
        std::os::unix::fs::symlink(&elsewhere, proj.join("out")).unwrap();
        let sel = Sel { id: "main".into(), name: None, primary: true, has_block: false, warnings: vec![] };
        let e = sel.out_file(&proj, "x", ".mp4").unwrap_err().to_string();
        assert!(e.starts_with("E_OUTPUT"), "{e}");
        // out/<id>/ of a videos block too
        std::fs::remove_file(proj.join("out")).unwrap();
        std::fs::create_dir_all(proj.join("out")).unwrap();
        std::os::unix::fs::symlink(&elsewhere, proj.join("out/b")).unwrap();
        let sel = Sel { id: "b".into(), name: None, primary: false, has_block: true, warnings: vec![] };
        assert!(sel.out_file(&proj, "x", ".mp4").is_err());
    }
}
