//! The local Kit library: Kits on this machine that any project can pick, with no account. The default place is
//! `~/.mosio/kits` (`$MOSIO_KITS_DIR` overrides it); a Kit can also live in any folder and be picked by path. A Kit is a
//! folder laid out like the Kit part of a project (`kit/kit.md`, optional `kit/kit.base.md` and `kit/kit.lock.json`,
//! files under `assets/kit/`), so the project commands work on it with that folder as the root.
//!
//! Functions take the library directory as a parameter; only [`dir`] reads the environment.

use super::fonts;
use super::local::{self, DOC, FILES_DIR};
use crate::safefs::Root;
use anyhow::{Result, bail};
use mosio_tools::kit;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// Overrides the library directory.
pub(crate) const DIR_ENV: &str = "MOSIO_KITS_DIR";
/// Most files copied from one Kit's `assets/kit/`.
const MAX_FILES: usize = 400;
/// Most bytes copied from one Kit's `assets/kit/`.
const MAX_TOTAL: u64 = 256 << 20;
/// Deepest folder below `assets/kit/` that is read.
const MAX_DEPTH: usize = 6;

/// The library directory: `$MOSIO_KITS_DIR`, else `~/.mosio/kits` (`$HOME`, or `%USERPROFILE%` on Windows).
pub(crate) fn dir() -> Result<PathBuf> {
    let var = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    if let Some(d) = var(DIR_ENV) {
        return Ok(d);
    }
    match var("HOME").or_else(|| var("USERPROFILE")) {
        Some(h) => Ok(h.join(".mosio").join("kits")),
        None => bail!("E_KIT_LIBRARY: no HOME to keep the Kit library in; set {DIR_ENV} to a folder, or pass --dir DIR"),
    }
}

/// A Kit's name as a folder name: lower case letters and digits, one `-` between words.
pub(crate) fn slug_of(name: &str) -> Result<String> {
    let s = fonts::slug(name);
    if s.is_empty() {
        bail!("E_KIT_NAME: {name:?} has no letters or digits to make a folder name from");
    }
    Ok(s)
}

/// The folder of the library Kit `name`.
pub(crate) fn kit_dir(lib: &Path, name: &str) -> Result<PathBuf> {
    Ok(lib.join(slug_of(name)?))
}

/// A Kit found by name or path.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Found {
    /// the `kit.md`
    pub doc: PathBuf,
    /// the folder holding `kit/kit.md` and `assets/kit/`, when the Kit has that layout
    pub root: Option<PathBuf>,
    /// the library name, when it was found in the library
    pub slug: Option<String>,
}

impl Found {
    /// Where the Kit's files are (`<root>/assets/kit`), when it has any.
    pub(crate) fn assets(&self) -> Option<PathBuf> {
        self.root.as_ref().map(|r| r.join(FILES_DIR)).filter(|p| p.is_dir())
    }
}

fn has_doc(dir: &Path) -> bool {
    dir.join(DOC).is_file()
}

/// A library name (`demo`, `Kopi Senja`) or a path: a `kit.md`, a folder with `kit/kit.md`, or a folder with `kit.md`.
pub(crate) fn resolve(lib: &Path, what: &str) -> Result<Found> {
    let what = what.trim();
    if !what.contains(['/', '\\']) && !what.starts_with('.') && !what.starts_with('~') {
        let s = fonts::slug(what);
        let d = lib.join(&s);
        if !s.is_empty() && has_doc(&d) {
            return Ok(Found { doc: d.join(DOC), root: Some(d), slug: Some(s) });
        }
    }
    let p = Path::new(what);
    if p.is_dir() {
        if has_doc(p) {
            return Ok(Found { doc: p.join(DOC), root: Some(p.to_path_buf()), slug: None });
        }
        if p.join("kit.md").is_file() {
            return Ok(Found { doc: p.join("kit.md"), root: Some(p.to_path_buf()), slug: None });
        }
    } else if p.is_file() {
        let parent = p.parent().filter(|d| d.file_name().is_some_and(|n| n == "kit"));
        let root = parent.and_then(Path::parent).map(|d| if d.as_os_str().is_empty() { PathBuf::from(".") } else { d.to_path_buf() });
        let root = root.filter(|_| p.file_name().is_some_and(|n| n == "kit.md"));
        return Ok(Found { doc: p.to_path_buf(), root, slug: None });
    }
    bail!(
        "E_KIT_NOT_FOUND: no Kit {what:?} in {} and no such file or folder; `mosio kit list` shows the library, `mosio kit init {what}` makes one",
        lib.display()
    )
}

/// The document at `path`, size-checked, as text.
pub(crate) fn read_doc_file(path: &Path) -> Result<String> {
    let meta = std::fs::metadata(path).map_err(|e| anyhow::anyhow!("E_KIT_NOT_FOUND: cannot read {}: {e}", path.display()))?;
    if meta.len() > kit::MAX_BYTES as u64 * 4 {
        bail!("E_KIT_INVALID: {} is {} bytes; a Kit document is at most {} bytes", path.display(), meta.len(), kit::MAX_BYTES);
    }
    std::fs::read_to_string(path).map_err(|e| anyhow::anyhow!("E_KIT_INVALID: {} is not UTF-8 text: {e}", path.display()))
}

/// One Kit of the library.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Entry {
    pub slug: String,
    pub name: String,
    pub path: PathBuf,
    /// the document parses and validates
    pub valid: bool,
    pub kit_id: Option<String>,
    pub revision: Option<u64>,
}

/// The Kits in the library (folders holding `kit/kit.md`), by folder name. A library that does not exist is empty.
pub(crate) fn list(lib: &Path) -> Result<Vec<Entry>> {
    let Ok(rd) = std::fs::read_dir(lib) else { return Ok(Vec::new()) };
    let mut out = Vec::new();
    for e in rd.flatten() {
        let slug = e.file_name().to_string_lossy().into_owned();
        if slug.starts_with('.') || !e.file_type().is_ok_and(|t| t.is_dir()) || !has_doc(&e.path()) {
            continue;
        }
        let path = e.path();
        let (name, valid) = match read_doc_file(&path.join(DOC)).map(|t| local::check_text(&t)) {
            Ok((Some(d), issues)) => (Some(d.core().name).filter(|n| !n.is_empty()), issues.is_empty()),
            _ => (None, false),
        };
        let lock = Root::open(&path).ok().and_then(|r| local::read_lock(&r).ok().flatten());
        out.push(Entry {
            name: name.unwrap_or_else(|| slug.clone()),
            slug,
            path: path.join(DOC),
            valid,
            kit_id: lock.as_ref().and_then(|l| l.kit_id.clone()),
            revision: lock.as_ref().and_then(|l| l.revision),
        });
    }
    out.sort_by(|a, b| a.slug.cmp(&b.slug));
    Ok(out)
}

pub(crate) fn list_json(lib: &Path, entries: &[Entry]) -> Value {
    json!({
        "ok": true,
        "library": lib.display().to_string(),
        "kits": entries.iter().map(|e| json!({
            "name": e.name, "slug": e.slug, "path": e.path.display().to_string(), "valid": e.valid,
            "linked": e.kit_id.is_some(), "kit_id": e.kit_id, "revision": e.revision,
        })).collect::<Vec<_>>(),
    })
}

/// A file under a Kit's `assets/kit/`.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct AssetFile {
    /// the path below `assets/kit`, with `/`
    pub rel: String,
    pub abs: PathBuf,
}

/// The files below `dir` (a Kit's `assets/kit`), sorted. Links and hidden names are skipped; a name Mosio cannot copy
/// (see `local::file_path`) or too many or too large files are an error.
pub(crate) fn asset_files(dir: &Path) -> Result<Vec<AssetFile>> {
    let mut out = Vec::new();
    let mut total = 0u64;
    walk(dir, "", 0, &mut out, &mut total)?;
    out.sort_by(|a, b| a.rel.cmp(&b.rel));
    Ok(out)
}

fn walk(dir: &Path, prefix: &str, depth: usize, out: &mut Vec<AssetFile>, total: &mut u64) -> Result<()> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Ok(()) };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let Ok(meta) = std::fs::symlink_metadata(e.path()) else { continue };
        if name.starts_with('.') || meta.file_type().is_symlink() {
            continue;
        }
        let rel = if prefix.is_empty() { name } else { format!("{prefix}/{name}") };
        if meta.is_dir() {
            if depth < MAX_DEPTH {
                walk(&e.path(), &rel, depth + 1, out, total)?;
            }
        } else if meta.is_file() {
            if local::file_path(&rel).is_err() {
                bail!(
                    "E_KIT_FILE: {} has a name Mosio cannot copy into a project (letters, digits, - _ . and spaces only); rename it",
                    e.path().display()
                );
            }
            *total += meta.len();
            if meta.len() > super::remote::MAX_FILE || *total > MAX_TOTAL || out.len() >= MAX_FILES {
                bail!(
                    "E_KIT_FILE: the files of this Kit are too many or too large to copy (at most {MAX_FILES} files, {} MiB)",
                    MAX_TOTAL >> 20
                );
            }
            out.push(AssetFile { rel, abs: e.path() });
        }
    }
    Ok(())
}
