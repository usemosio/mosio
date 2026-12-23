//! `mosio fix`: makes a project the engine can render offline, so neither a person nor an agent needs to know the plumbing.
//! It runs by itself before `check`, `render`, `preview`, `stills`, `inspect` and the other commands that read scenes, and
//! on its own as `mosio fix <dir>`. The same code runs on a user's machine and in the cloud.
//!
//! What it does (static pass): known libraries loaded from any URL become the pinned `/_lib/` ones and are declared in
//! `mosio.json`; external files (stylesheets and the fonts they name, images, scripts) are downloaded into `assets/ext/`
//! and linked from there; relative paths become root-absolute; a `mosio.json` that is missing is written from
//! `scenes/*.html`; every file under `assets/` is declared. It is idempotent: a project that is already fixed is not
//! touched, and a file downloaded once is never downloaded again. Every change is reported as a `W_NORMALIZED` warning.
//! A URL it cannot download is `E_FETCH`.

pub(crate) mod fetch;
mod rewrite;
mod scaffold;

pub(crate) use rewrite::pinned_library;

use anyhow::{Context, Result};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::lifecycle::LockRecover;

/// Largest text file read (scenes and stylesheets are small; a bigger one is not touched).
const MAX_TEXT: u64 = 8 * 1024 * 1024;
/// Where every download is pinned: its URL → `{path, sha256, bytes}` (sorted, no time: the same downloads, the same file).
pub(crate) const PINS: &str = "assets/ext/PINS.json";
/// Most files listed in one project.
const MAX_FILES: usize = 50_000;

/// One thing the run changed, as every warning of the engine is told: a stable code, what happened, and what to do.
#[derive(Debug, Clone)]
pub(super) struct Note {
    pub(super) code: &'static str,
    pub(super) message: String,
    pub(super) fix: &'static str,
}

/// What a run did: the files it wrote and the notes.
#[derive(Debug, Default)]
pub(crate) struct Report {
    pub(crate) written: Vec<String>,
    pub(super) warnings: Vec<Note>,
}

impl Report {
    /// The report as `mosio fix` prints it.
    pub(crate) fn to_json(&self) -> Value {
        let warnings: Vec<Value> = self.warnings.iter().map(|n| json!({ "code": n.code, "message": n.message, "fix": n.fix })).collect();
        json!({ "ok": true, "changed": !self.written.is_empty(), "written": self.written, "warnings": warnings })
    }
}

/// What the automatic runs of this process changed, by project, for `check` to put in its report.
static PENDING: Mutex<Vec<(PathBuf, Vec<Note>)>> = Mutex::new(Vec::new());

/// The notes an automatic run left for the project in `dir` (taken once), as `check` warnings.
pub(crate) fn take_pending(dir: &Path) -> Vec<crate::project::Issue> {
    let mut all = PENDING.lock_or_recover();
    let Some(i) = all.iter().position(|(d, _)| d == dir) else { return Vec::new() };
    let (_, notes) = all.remove(i);
    notes.into_iter().map(|n| crate::project::Issue { code: n.code, message: n.message, fix: n.fix.to_string() }).collect()
}

/// Every file of the project (relative paths, `/`-separated), without links and without the engine's own folders.
fn list_files(dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![String::new()];
    while let Some(rel) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(dir.join(&rel)) else { continue };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let path = if rel.is_empty() { name.clone() } else { format!("{rel}/{name}") };
            let Ok(t) = e.file_type() else { continue };
            if t.is_dir() {
                if !(name.starts_with('.') || (rel.is_empty() && matches!(name.as_str(), "out" | "node_modules" | "cache"))) {
                    stack.push(path);
                }
            } else if t.is_file() {
                out.push(path);
            }
            if out.len() >= MAX_FILES {
                return out;
            }
        }
    }
    out.sort();
    out
}

/// Whether `dir` looks like a Mosio project (a manifest, or scenes to give one).
pub(crate) fn is_project(dir: &Path) -> bool {
    dir.join("mosio.json").is_file() || dir.join("scenes").is_dir()
}

/// Fixes the project in `dir`. Returns what it changed; nothing is written when the project is already fixed.
pub(crate) fn run(dir: &Path) -> Result<Report> {
    let mut report = Report::default();
    if !is_project(dir) {
        return Ok(report);
    }
    let root = crate::safefs::Root::open(dir)?;
    let read = |rel: &str| -> Option<Vec<u8>> { root.read(Path::new(rel), MAX_TEXT).ok().flatten() };
    let names = list_files(dir);

    // the manifest, or one made from the scene files
    let mut created_manifest = false;
    let manifest_bytes = match read("mosio.json") {
        Some(b) => b,
        None => {
            let scenes: Vec<(String, String)> = names
                .iter()
                .filter(|p| p.starts_with("scenes/") && p.ends_with(".html"))
                .filter_map(|p| Some((p.clone(), String::from_utf8(read(p)?).ok()?)))
                .collect();
            let Some(text) = scaffold::manifest_for(&scenes) else { return Ok(report) };
            created_manifest = true;
            report.warnings.push(Note {
                code: "W_NORMALIZED_MANIFEST",
                message: format!("mosio.json was missing: written from {} scene file(s) (data-duration, data-width, data-height)", scenes.len()),
                fix: "open mosio.json and set the name, the size and each scene's frames if the defaults (1080x1920, 3 s a scene) are not what you want",
            });
            text.into_bytes()
        }
    };
    let Ok(manifest) = serde_json::from_slice::<Value>(&manifest_bytes) else { return Ok(report) };
    let scene_paths: BTreeSet<String> =
        manifest["scenes"].as_array().into_iter().flatten().filter_map(|s| s["src"].as_str().map(str::to_string)).collect();

    // the files the pass may rewrite: scenes and shared stylesheets/fragments (everything else only by name)
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    for p in &names {
        let text_file = p == PINS
            || scene_paths.contains(p)
            || (p.starts_with("shared/") && (p.ends_with(".css") || p.ends_with(".html") || rewrite::is_module_file(p)));
        files.push((p.clone(), if text_file { read(p).unwrap_or_default() } else { Vec::new() }));
    }
    files.retain(|(p, _)| p != "mosio.json");
    files.push(("mosio.json".to_string(), manifest_bytes.clone()));
    let before = files.clone();

    let texts: Vec<(String, String)> = files
        .iter()
        .filter(|(p, d)| !d.is_empty() && (scene_paths.contains(p) || p.starts_with("shared/")))
        .filter_map(|(p, d)| String::from_utf8(d.clone()).ok().map(|t| (p.clone(), t)))
        .collect();
    let text_refs: Vec<(&str, &str)> = texts.iter().map(|(p, t)| (p.as_str(), t.as_str())).collect();
    let have = |basename: &str| names.iter().any(|n| n.rsplit('/').next() == Some(basename));
    let stored: Vec<String> = names.iter().filter(|n| n.starts_with("assets/ext/")).cloned().collect();
    let fetched = fetch::prefetch(&text_refs, &have, &stored)?;

    let (mut after, done) = rewrite::normalize(files, &fetched);
    report.warnings.extend(done.notes());
    pin(&mut after, &fetched.pins);

    let before_map: std::collections::HashMap<&str, &Vec<u8>> = before.iter().map(|(p, d)| (p.as_str(), d)).collect();
    let changed: Vec<&(String, Vec<u8>)> = after.iter().filter(|(p, d)| before_map.get(p.as_str()).is_none_or(|b| *b != d)).collect();
    if changed.is_empty() && !created_manifest {
        report.warnings.clear();
        return Ok(report);
    }
    // a manifest that did not exist is created first: the project lock needs one
    if created_manifest {
        let bytes = after.iter().find(|(p, _)| p == "mosio.json").map_or(manifest_bytes, |(_, d)| d.clone());
        root.write_atomic(Path::new("mosio.json"), &bytes, true).context("writing mosio.json")?;
        report.written.push("mosio.json".to_string());
    }
    let rest: Vec<&&(String, Vec<u8>)> = changed.iter().filter(|(p, _)| !(created_manifest && p == "mosio.json")).collect();
    if !rest.is_empty() {
        crate::revision::guarded(dir, &crate::revision::Base::default(), |_| {
            for (p, data) in rest.iter().map(|c| (&c.0, &c.1)) {
                if let Some((parent, _)) = p.rsplit_once('/') {
                    root.mkdir_all(Path::new(parent))?;
                }
                crate::revision::atomic_write(dir, &dir.join(p), data)?;
                report.written.push(p.clone());
            }
            Ok(())
        })?;
    }
    Ok(report)
}

/// Records this run's downloads in [`PINS`] beside the ones already pinned (an entry whose file is gone is dropped).
fn pin(files: &mut Vec<(String, Vec<u8>)>, new: &std::collections::BTreeMap<String, (String, String, usize)>) {
    let held: BTreeSet<&str> = files.iter().map(|(p, _)| p.as_str()).collect();
    let old = files.iter().find(|(p, _)| p == PINS).and_then(|(_, d)| serde_json::from_slice::<Value>(d).ok());
    let mut pins: std::collections::BTreeMap<String, Value> =
        old.as_ref().and_then(Value::as_object).map(|m| m.iter().map(|(k, v)| (k.clone(), v.clone())).collect()).unwrap_or_default();
    for (url, (path, sha, len)) in new {
        pins.insert(url.clone(), json!({ "path": path, "sha256": sha, "bytes": len }));
    }
    pins.retain(|_, v| v["path"].as_str().is_some_and(|p| held.contains(p)));
    if pins.is_empty() {
        return;
    }
    let Ok(mut text) = serde_json::to_string_pretty(&pins) else { return };
    text.push('\n');
    match files.iter_mut().find(|(p, _)| p == PINS) {
        Some(slot) => slot.1 = text.into_bytes(),
        None => files.push((PINS.to_string(), text.into_bytes())),
    }
}

/// The automatic run before a command: the warnings go to stderr (stdout stays one JSON document).
pub(crate) fn auto(dir: &Path) -> Result<()> {
    let report = run(dir)?;
    if report.warnings.is_empty() {
        return Ok(());
    }
    for n in &report.warnings {
        eprintln!("{}: {} Fix: {}", n.code, n.message, n.fix);
    }
    PENDING.lock_or_recover().push((dir.to_path_buf(), report.warnings));
    Ok(())
}

/// `mosio fix <dir>`.
pub(crate) fn fix_cmd(dir: &Path) -> Result<Value> {
    if !is_project(dir) {
        anyhow::bail!("E_NO_PROJECT: {} has no mosio.json and no scenes/ folder", dir.display());
    }
    // a scene at the project root (how imports used to lay out a single-HTML video) moves into scenes/, where the
    // Studio can write it; only here, never in the automatic pass before a render (#39)
    let (moved, _) = crate::scene_layout::relayout(dir)?;
    let mut out = run(dir)?.to_json();
    if !moved.is_empty() {
        let note = json!({
            "code": "W_NORMALIZED_LAYOUT",
            "message": format!("moved {} scene(s) from the project root into scenes/ and gave their texts ids: {}", moved.len(),
                moved.iter().filter_map(|m| Some(format!("{} -> {}", m["from"].as_str()?, m["to"].as_str()?))).collect::<Vec<_>>().join(", ")),
            "fix": "nothing to do: the Studio can now edit the scene",
        });
        if let Some(w) = out.get_mut("warnings").and_then(Value::as_array_mut) {
            w.insert(0, note);
        }
        out["moved"] = Value::Array(moved);
        out["changed"] = Value::Bool(true);
    }
    Ok(out)
}
