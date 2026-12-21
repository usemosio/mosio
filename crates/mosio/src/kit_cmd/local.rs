//! The frozen copy of a Kit inside a project, offline: `kit/kit.md` (the working document), `kit/kit.base.md` (the
//! document as last copied, pulled or pushed, the base of `status`, `diff` and `pull --merge`), `kit/kit.lock.json`
//! (where the copy came from: a local Kit, Mosio Cloud, or both, and its files) and the files under `assets/kit/`.
//! `apply` writes the theme block into `shared/base.css`. A library Kit (`~/.mosio/kits/<slug>/`) has the same layout.

use super::fonts;
use crate::safefs::Root;
use anyhow::{Context, Result, anyhow, bail};
use mosio_tools::{kit, tokens};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

/// The working document.
pub(crate) const DOC: &str = "kit/kit.md";
/// The document as last pulled or pushed (what the lock's `document_sha256` hashes).
pub(crate) const BASE: &str = "kit/kit.base.md";
/// Which Kit and revision the copy is.
pub(crate) const LOCK: &str = "kit/kit.lock.json";
/// Where the Kit's files (logo, fonts) are copied.
pub(crate) const FILES_DIR: &str = "assets/kit";
/// The stylesheet the theme block goes into.
pub(crate) const BASE_CSS: &str = "shared/base.css";
/// Largest lock or stylesheet read.
const MAX_TEXT: u64 = 4 << 20;

/// `kit/kit.lock.json`. The cloud fields (`kit_id`, `revision`, `issuer`) are set once the Kit is linked to Mosio Cloud
/// (pulled from it, or pushed to it); a Kit used from the local library or a path has a `source` instead (or as well).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Lock {
    pub format: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kit_id: Option<String>,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issuer: Option<String>,
    pub pulled_at: String,
    pub document_sha256: String,
    /// SHA-256 of the document last sent as a suggestion that a person has not approved yet (a push that answered 202);
    /// cleared by the next pull or revision
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proposed_sha256: Option<String>,
    /// the local Kit this copy was made from
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<Source>,
    #[serde(default)]
    pub files: Vec<LockFile>,
    /// the fonts Mosio does not bundle, downloaded into `assets/kit/fonts/` (paths relative to `assets/kit`)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fonts: Vec<LockFile>,
}

/// Where a copy came from on this machine.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Source {
    /// always `local`
    pub kind: String,
    /// the library name (slug), or the Kit's slug for one used by path
    pub name: String,
    /// the absolute path of the Kit's `kit.md`
    pub path: String,
    /// SHA-256 of that document when it was copied
    pub sha256: String,
}

impl Lock {
    /// A lock for a copy that is not linked to the cloud (yet).
    pub(crate) fn local(name: &str, now: &str, document_sha256: String, source: Option<Source>) -> Lock {
        Lock {
            format: kit::FORMAT.into(),
            kit_id: None,
            name: name.into(),
            revision: None,
            issuer: None,
            pulled_at: now.into(),
            document_sha256,
            proposed_sha256: None,
            source,
            files: Vec::new(),
            fonts: Vec::new(),
        }
    }
}

/// One file of the Kit, copied to `assets/kit/<path>`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct LockFile {
    pub path: String,
    pub sha256: String,
    pub bytes: u64,
}

pub(crate) fn sha256_hex(b: &[u8]) -> String {
    Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect()
}

/// Whether the folder is a project (has a `mosio.json`), as opposed to a library Kit folder.
pub(crate) fn has_manifest(root: &Root) -> bool {
    read_text(root, "mosio.json", MAX_TEXT).is_ok_and(|t| t.is_some())
}

/// The project directory: the one given, else the current directory. It must hold a `mosio.json`.
pub(crate) fn project_dir(given: Option<&Path>) -> Result<PathBuf> {
    let dir = given.map_or_else(|| PathBuf::from("."), Path::to_path_buf);
    if !dir.join("mosio.json").is_file() {
        bail!("E_KIT_NOT_A_PROJECT: {} has no mosio.json; run this inside a project folder or pass --project DIR", dir.display());
    }
    Ok(dir)
}

pub(crate) fn read_text(root: &Root, rel: &str, max: u64) -> Result<Option<String>> {
    match root.read(Path::new(rel), max)? {
        Some(b) => Ok(Some(String::from_utf8(b).map_err(|_| anyhow!("E_KIT_INVALID: {rel} is not UTF-8 text"))?)),
        None => Ok(None),
    }
}

/// The working document, if there is one.
pub(crate) fn read_doc(root: &Root) -> Result<Option<String>> {
    read_text(root, DOC, kit::MAX_BYTES as u64 + 1)
}

pub(crate) fn read_lock(root: &Root) -> Result<Option<Lock>> {
    let Some(text) = read_text(root, LOCK, MAX_TEXT)? else { return Ok(None) };
    let lock: Lock = serde_json::from_str(&text).map_err(|e| {
        anyhow!("E_KIT_LOCK: {LOCK} cannot be read: {e}; run `mosio kit use NAME --force` or `mosio kit pull --force` to write it again")
    })?;
    if lock.format != kit::FORMAT {
        bail!("E_KIT_LOCK: {LOCK} is format {:?}, this mosio reads {}", lock.format, kit::FORMAT);
    }
    Ok(Some(lock))
}

pub(crate) fn write_lock(root: &Root, lock: &Lock) -> Result<()> {
    let mut text = serde_json::to_string_pretty(lock)?;
    text.push('\n');
    root.write_atomic(Path::new(LOCK), text.as_bytes(), false)
}

/// The base document, when it is the one the lock names (an edited or missing base is no base).
pub(crate) fn read_base(root: &Root, lock: &Lock) -> Result<Option<String>> {
    Ok(read_text(root, BASE, kit::MAX_BYTES as u64 + 1)?.filter(|b| sha256_hex(b.as_bytes()) == lock.document_sha256))
}

/// A parse failure as a typed error.
pub(crate) fn parse(text: &str, what: &str) -> Result<kit::KitDoc> {
    kit::parse(text).map_err(|i| anyhow!("E_KIT_INVALID: {what}: {} ({}: {})", i.message, i.path, i.code))
}

/// A path the cloud gave for a Kit file: plain, relative, nothing hidden, nothing that leaves `assets/kit/`.
pub(crate) fn file_path(p: &str) -> Result<PathBuf> {
    let ok = !p.is_empty()
        && p.len() <= 200
        && p.split('/').all(|c| !c.is_empty() && !c.starts_with('.'))
        && p.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_./ ".contains(&b))
        && crate::safefs::plain_relative(Path::new(p));
    if !ok {
        bail!("E_KIT_FILE: the cloud named a Kit file {p:?}, which is not a plain relative path; nothing was written");
    }
    Ok(Path::new(FILES_DIR).join(p))
}

/// What the local copy is, offline.
#[derive(Debug, PartialEq)]
pub(crate) struct LocalState {
    pub lock: Option<Lock>,
    pub has_doc: bool,
    /// the working document differs from the one the lock names
    pub modified: bool,
    /// what changed from the base (when there is a base to compare with)
    pub diff: Option<kit::Diff>,
    /// the working document is the one pushed as a suggestion that is still waiting for approval
    pub proposed: bool,
}

pub(crate) fn local_state(root: &Root) -> Result<LocalState> {
    let lock = read_lock(root)?;
    let doc = read_doc(root)?;
    let Some(l) = &lock else {
        return Ok(LocalState { has_doc: doc.is_some(), lock, modified: doc.is_some(), diff: None, proposed: false });
    };
    let Some(doc) = doc else { return Ok(LocalState { lock, has_doc: false, modified: true, diff: None, proposed: false }) };
    let hash = sha256_hex(doc.as_bytes());
    let modified = hash != l.document_sha256;
    let proposed = modified && l.proposed_sha256.as_deref() == Some(hash.as_str());
    let diff = match read_base(root, l)? {
        Some(base) if modified => match (kit::parse(&base), kit::parse(&doc)) {
            (Ok(a), Ok(b)) => Some(kit::diff(&a, &b)),
            _ => None,
        },
        Some(_) => Some(kit::Diff::default()),
        None => None,
    };
    Ok(LocalState { lock, has_doc: true, modified, diff, proposed })
}

/// The status document (`mosio kit status`), without the cloud part.
pub(crate) fn status_value(s: &LocalState) -> Value {
    let state = match (&s.lock, s.has_doc, s.modified) {
        (None, false, _) => "none",
        (None, true, _) => "unlinked",
        (Some(_), false, _) => "missing",
        (Some(_), true, true) => "modified",
        (Some(l), true, false) if l.kit_id.is_none() => "local",
        (Some(_), true, false) => "clean",
    };
    json!({
        "ok": true,
        "state": state,
        "kit_id": s.lock.as_ref().and_then(|l| l.kit_id.clone()),
        "name": s.lock.as_ref().map(|l| l.name.clone()),
        "revision": s.lock.as_ref().and_then(|l| l.revision),
        "pending_approval": s.proposed,
        "linked": s.lock.as_ref().is_some_and(|l| l.kit_id.is_some()),
        "source": s.lock.as_ref().and_then(|l| l.source.as_ref()).map(|x| json!({ "kind": x.kind, "name": x.name, "path": x.path })),
        "changes": s.diff.as_ref().map(kit::Diff::summary),
    })
}

/// The scenes of the manifest that link the theme stylesheet.
fn scenes_linking(root: &Root, manifest: &Value) -> (usize, usize) {
    let srcs: Vec<&str> = manifest["scenes"].as_array().into_iter().flatten().filter_map(|s| s["src"].as_str()).collect();
    let linked = srcs
        .iter()
        .filter(|src| read_text(root, src, MAX_TEXT).ok().flatten().is_some_and(|t| t.contains(&format!("/{BASE_CSS}"))))
        .count();
    (linked, srcs.len())
}

/// A Kit made with only a primary colour (the dashboard's quick start) has no `colors.background`. The cloud gives it its
/// default background and derives the rest of the theme from the two, so the theme block does the same here.
/// The Kit's own document is not changed. A Kit that names a background, or has no primary colour, is returned as it is.
/// The background Mosio Cloud gives a Kit that has none (its `warna_latar` default), so a Kit with only a primary
/// colour looks the same here as in the cloud.
const CLOUD_BACKGROUND: &str = "#15212e";

pub(crate) fn with_derived_background(core: &kit::Core) -> kit::Core {
    let mut out = core.clone();
    if let (None, Some(_)) = (core.colors.get("background"), core.colors.get("primary")) {
        out.colors.insert("background".into(), CLOUD_BACKGROUND.into());
    }
    out
}

/// Writes the Kit's theme block into `shared/base.css` and declares the file in `mosio.json`. Writes nothing when both
/// are already as they should be. `Ok(None)` when the Kit has no primary colour (nothing to write); without a
/// background colour one is derived from the primary.
pub(crate) fn apply_in(root: &Root) -> Result<Option<Value>> {
    let text = read_doc(root)?.ok_or_else(|| {
        anyhow!("E_KIT_NOT_FOUND: {DOC} is missing; run `mosio kit use NAME`, `mosio kit init --here` or `mosio kit pull ID`")
    })?;
    let doc = parse(&text, DOC)?;
    let lock = read_lock(root)?;
    let core = doc.core();
    let local_fonts = fonts::local(root, &core)?;
    let themed = with_derived_background(&core);
    let Some(block) = kit::theme_css_with(&themed, lock.as_ref().and_then(|l| l.revision), &local_fonts.imports) else { return Ok(None) };
    let before = read_text(root, BASE_CSS, MAX_TEXT)?.unwrap_or_default();
    let after = kit::apply_css(&before, &block);
    let css_changed = after != before;
    if css_changed {
        root.write_atomic(Path::new(BASE_CSS), after.as_bytes(), false)?;
    }
    let manifest_text = read_text(root, "mosio.json", MAX_TEXT)?.context("E_KIT_NOT_A_PROJECT: mosio.json is missing")?;
    let mut manifest: Value = serde_json::from_str(&manifest_text)
        .map_err(|e| anyhow!("E_KIT_NOT_A_PROJECT: mosio.json is not JSON: {e}; fix it, then apply again"))?;
    let declared = manifest.get("shared").and_then(Value::as_array).is_some_and(|a| a.iter().any(|x| x == BASE_CSS));
    // the project's copies of the Kit's fonts are read by the theme, so they are declared too
    let undeclared_fonts: Vec<&String> = local_fonts
        .assets
        .iter()
        .filter(|p| !manifest.get("assets").and_then(Value::as_array).is_some_and(|a| a.iter().any(|x| x == p.as_str())))
        .collect();
    if !declared || !undeclared_fonts.is_empty() {
        let Some(m) = manifest.as_object_mut() else { bail!("E_KIT_NOT_A_PROJECT: mosio.json is not an object") };
        let mut declare = |key: &str, paths: Vec<&str>| {
            let list = m.entry(key).or_insert_with(|| json!([]));
            if !list.is_array() {
                *list = json!([]);
            }
            if let Some(a) = list.as_array_mut() {
                a.extend(paths.into_iter().map(|p| json!(p)));
            }
        };
        if !declared {
            declare("shared", vec![BASE_CSS]);
        }
        if !undeclared_fonts.is_empty() {
            declare("assets", undeclared_fonts.iter().map(|p| p.as_str()).collect());
        }
        let mut out = serde_json::to_string_pretty(&manifest)?;
        out.push('\n');
        root.write_atomic(Path::new("mosio.json"), out.as_bytes(), false)?;
    }
    let mut warnings = Vec::new();
    let (linked, scenes) = scenes_linking(root, &manifest);
    if linked < scenes {
        warnings.push(json!({
            "code": "W_KIT_NOT_LINKED",
            "message": format!("{} of {scenes} scene(s) do not link /{BASE_CSS}, so they do not get the Kit's colours and fonts", scenes - linked),
            "fix": format!("add <link rel=\"stylesheet\" href=\"/{BASE_CSS}\"> to the <head> of each scene"),
        }));
    }
    if block.contains("@import url(\"https:") {
        warnings.push(json!({
            "code": "W_KIT_FONT_IMPORT",
            "message": "a Kit font is not bundled with Mosio and is not in the project, so the theme imports it from Google Fonts and an offline render falls back to a system font",
            "fix": "run `mosio kit pull` or `mosio kit apply` while online: it downloads the font into assets/kit/fonts, and renders stay offline after that",
        }));
    }
    let missing: Vec<String> =
        kit::theme_fonts(&core).into_iter().filter(|f| tokens::is_vendor_font(f) && !local_fonts.imports.contains_key(f)).collect();
    if !missing.is_empty() {
        warnings.push(json!({
            "code": "W_KIT_FONT_MISSING",
            "message": format!("{} is bundled with Mosio Cloud but not in this project, so a local render falls back to a system font", missing.join(", ")),
            "fix": "run `mosio kit pull` or `mosio kit apply` while online: it copies the font into assets/kit/fonts, and renders stay offline after that",
        }));
    }
    Ok(Some(json!({
        "ok": true,
        "applied": true,
        "changed": css_changed || !declared || !undeclared_fonts.is_empty(),
        "file": BASE_CSS,
        "declared": !declared,
        "name": core.name,
        "revision": lock.and_then(|l| l.revision),
        "scenes_linked": linked,
        "scenes": scenes,
        "warnings": warnings,
    })))
}

/// The outcome of `kit check` on one document.
pub(crate) fn check_text(text: &str) -> (Option<kit::KitDoc>, Vec<kit::Issue>) {
    match kit::parse(text) {
        Ok(d) => {
            let issues = kit::validate(&d);
            (Some(d), issues)
        }
        Err(i) => (None, vec![i]),
    }
}
