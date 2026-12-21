//! A project picks its Kit, or stops using one, offline. `use` copies a Kit (library name or path) into the project:
//! `kit/kit.md`, `kit/kit.base.md`, the files under `assets/kit/` and a lock that records where it came from, then
//! applies the theme. `drop` (`use --none`) takes all of that out again, so scenes fall back to the recipes' own
//! defaults. A project with neither has no Kit: nothing is applied unless the user or an agent picks one.

use super::fonts;
use super::library::{self, Found};
use super::local::{self, BASE, BASE_CSS, DOC, FILES_DIR, LOCK, Lock, LockFile, Source};
use super::remote;
use crate::safefs::Root;
use anyhow::{Context, Result, anyhow, bail};
use mosio_tools::kit;
use serde_json::{Value, json};
use std::path::Path;

/// Brings the Kit's fonts into the project while online (offline it stays as it is; `fetch_fonts` false never tries),
/// then writes the theme.
pub(crate) fn apply_with_fonts(root: &Root, fetch_fonts: bool) -> Result<(Option<Value>, fonts::Report)> {
    let fonts = if fetch_fonts { fonts::bring_for_project(root).unwrap_or_default() } else { fonts::Report::default() };
    Ok((local::apply_in(root)?, fonts))
}

/// Copies the Kit `found` into the project at `root`, then applies it. Unsaved edits to the project's `kit/kit.md`
/// (it differs from its base) are refused unless `force`; running it again refreshes the copy from the source.
pub(crate) fn use_in(root: &Root, found: &Found, force: bool, now: &str, fetch_fonts: bool) -> Result<Value> {
    let text = library::read_doc_file(&found.doc)?;
    let doc = remote::valid(&text, &found.doc.display().to_string())?;
    let core = doc.core();
    let sha = local::sha256_hex(text.as_bytes());

    let state = local::local_state(root)?;
    if state.has_doc && state.modified && !force && local::read_doc(root)?.as_deref() != Some(text.as_str()) {
        bail!(
            "E_KIT_LOCAL_CHANGES: {DOC} in this project has edits that are not saved in any Kit (it differs from {BASE}); `mosio kit use` would overwrite them. Copy them into the Kit first, or pass --force to drop them"
        );
    }
    let old = state.lock;

    // a library Kit that is linked to the cloud brings its lock along, so a push from the project is a revision of it
    let linked = match &found.root {
        Some(r) => {
            let kr = Root::open(r)?;
            let lock = local::read_lock(&kr).ok().flatten().filter(|l| l.kit_id.is_some());
            let base = lock.as_ref().and_then(|l| local::read_base(&kr, l).ok().flatten());
            lock.zip(base)
        }
        None => None,
    };
    let (base_text, base_sha) = match &linked {
        Some((l, b)) => (b.clone(), l.document_sha256.clone()),
        None => (text.clone(), sha.clone()),
    };

    // the files first: a failure leaves the document and the lock as they were
    let (mut files, mut fonts_new) = (Vec::new(), Vec::new());
    for f in found.assets().map(|d| library::asset_files(&d)).transpose()?.unwrap_or_default() {
        let bytes = std::fs::read(&f.abs).with_context(|| format!("E_KIT_FILE: cannot read {}", f.abs.display()))?;
        if bytes.len() as u64 > remote::MAX_FILE {
            bail!("E_KIT_FILE: {} is larger than {} bytes", f.abs.display(), remote::MAX_FILE);
        }
        root.write_atomic(&local::file_path(&f.rel)?, &bytes, false)?;
        let entry = LockFile { path: f.rel.clone(), sha256: local::sha256_hex(&bytes), bytes: bytes.len() as u64 };
        if f.rel.starts_with("fonts/") { fonts_new.push(entry) } else { files.push(entry) }
    }
    let old_files = old.as_ref().map(|l| l.files.clone()).unwrap_or_default();
    // files of the previous copy that this Kit does not have are removed; downloaded fonts stay (they are checked by hash)
    for gone in old_files.iter().filter(|o| !files.iter().any(|n| n.path == o.path)) {
        if let Ok(rel) = local::file_path(&gone.path)
            && root.ident(&rel)?.is_some()
        {
            root.remove_file(&rel)?;
        }
    }
    for kept in old.as_ref().map(|l| l.fonts.as_slice()).unwrap_or_default() {
        if !fonts_new.iter().any(|n| n.path == kept.path) {
            fonts_new.push(kept.clone());
        }
    }

    let abs = std::fs::canonicalize(&found.doc).unwrap_or_else(|_| found.doc.clone());
    let source_name = found.slug.clone().or_else(|| library::slug_of(&core.name).ok()).unwrap_or_else(|| "kit".into());
    let source = Source { kind: "local".into(), name: source_name, path: abs.display().to_string(), sha256: sha };
    let mut lock = match linked {
        Some((l, _)) => Lock { pulled_at: now.into(), ..l },
        None => Lock::local(&core.name, now, base_sha, None),
    };
    lock.name = core.name.clone();
    lock.source = Some(source.clone());
    lock.files = files;
    lock.fonts = fonts_new;
    root.write_atomic(Path::new(DOC), text.as_bytes(), false)?;
    root.write_atomic(Path::new(BASE), base_text.as_bytes(), false)?;
    local::write_lock(root, &lock)?;

    let (applied, font_report) = apply_with_fonts(root, fetch_fonts)?;
    Ok(json!({
        "ok": true,
        "used": core.name,
        "source": { "kind": source.kind, "name": source.name, "path": source.path },
        "linked": lock.kit_id.is_some(),
        "files": lock.files.len(),
        "fonts": font_report.to_json(),
        "apply": applied.unwrap_or_else(|| json!({ "applied": false, "reason": "the Kit has no colors.primary, so there is no theme to write" })),
    }))
}

fn remove_tree(root: &Root, rel: &Path) -> Result<usize> {
    let mut n = 0;
    for name in root.list(rel)? {
        let child = rel.join(&name);
        if root.sub(&child, false).is_ok() {
            n += remove_tree(root, &child)?;
            root.remove_dir(&child)?;
        } else {
            root.remove_file(&child)?;
            n += 1;
        }
    }
    Ok(n)
}

/// The project stops using its Kit: the theme block leaves `shared/base.css` (the rest of it is untouched), `kit/` and
/// `assets/kit/` are removed and the Kit's files are no longer declared in `mosio.json`. Unsaved edits to
/// `kit/kit.md` are refused unless `force`.
pub(crate) fn drop_in(root: &Root, force: bool) -> Result<Value> {
    let state = local::local_state(root)?;
    if state.has_doc && state.modified && !force {
        bail!(
            "E_KIT_LOCAL_CHANGES: {DOC} has edits that are not saved in any Kit; copy it somewhere first, or pass --force to drop the Kit anyway"
        );
    }
    let name = state.lock.as_ref().map(|l| l.name.clone());
    let mut removed_css = false;
    if let Some(css) = local::read_text(root, BASE_CSS, 4 << 20)? {
        let after = kit::remove_css(&css);
        if after != css {
            root.write_atomic(Path::new(BASE_CSS), after.as_bytes(), false)?;
            removed_css = true;
        }
    }
    let mut files = 0;
    for rel in [DOC, BASE, LOCK] {
        if root.ident(Path::new(rel))?.is_some() {
            root.remove_file(Path::new(rel))?;
            files += 1;
        }
    }
    let _ = root.remove_dir(Path::new("kit"));
    if root.sub(Path::new(FILES_DIR), false).is_ok() {
        files += remove_tree(root, Path::new(FILES_DIR))?;
        let _ = root.remove_dir(Path::new(FILES_DIR));
    }
    let manifest_text =
        local::read_text(root, "mosio.json", 4 << 20)?.ok_or_else(|| anyhow!("E_KIT_NOT_A_PROJECT: mosio.json is missing"))?;
    let mut manifest: Value =
        serde_json::from_str(&manifest_text).map_err(|e| anyhow!("E_KIT_NOT_A_PROJECT: mosio.json is not JSON: {e}"))?;
    let prefix = format!("{FILES_DIR}/");
    let mut undeclared = 0;
    if let Some(a) = manifest.get_mut("assets").and_then(Value::as_array_mut) {
        let before = a.len();
        a.retain(|x| !x.as_str().is_some_and(|p| p.starts_with(&prefix)));
        undeclared = before - a.len();
        let emptied = a.is_empty() && before > 0;
        if emptied && let Some(m) = manifest.as_object_mut() {
            m.remove("assets");
        }
    }
    if undeclared > 0 {
        let mut out = serde_json::to_string_pretty(&manifest)?;
        out.push('\n');
        root.write_atomic(Path::new("mosio.json"), out.as_bytes(), false)?;
    }
    Ok(json!({
        "ok": true,
        "dropped": removed_css || files > 0 || undeclared > 0,
        "name": name,
        "theme_removed": removed_css,
        "files_removed": files,
        "undeclared": undeclared,
    }))
}
