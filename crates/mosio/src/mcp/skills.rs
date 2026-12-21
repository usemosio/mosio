use super::*;

// ------------------------------------------------------------------------------------------- file ops

pub(super) fn read_opt(p: &Path) -> Result<Option<String>> {
    match std::fs::read_to_string(p) {
        Ok(s) => Ok(Some(s)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| format!("E_MCP_CONFIG: cannot read {}", p.display())),
    }
}

/// Follow a symlinked config (dotfile managers) so the link survives the rename below. A dangling link is refused.
pub(super) fn real_target(p: &Path) -> Result<PathBuf> {
    if !p.is_symlink() {
        return Ok(p.to_path_buf());
    }
    std::fs::canonicalize(p)
        .with_context(|| format!("E_MCP_CONFIG: {} is a symlink to a file that does not exist; fix the link first", p.display()))
}

pub(super) fn numbered(p: &Path, suffix: &str) -> PathBuf {
    let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mut b = p.with_file_name(format!("{name}.{suffix}"));
    let mut n = 1;
    while b.symlink_metadata().is_ok() {
        n += 1;
        b = p.with_file_name(format!("{name}.{suffix}.{n}"));
    }
    b
}

pub(super) fn backup(p: &Path) -> Result<PathBuf> {
    let b = numbered(p, "mosio-bak");
    std::fs::copy(p, &b).with_context(|| format!("E_MCP_BACKUP: cannot back up {}", p.display()))?;
    Ok(b)
}

/// Write `text` over `p` atomically. An existing file keeps its mode; a new one gets `new_mode`.
pub(super) fn write_atomic(p: &Path, text: &str, new_mode: u32) -> Result<()> {
    use std::io::Write;
    let dir = p.parent().context("E_MCP_CONFIG: config path has no parent")?;
    std::fs::create_dir_all(dir).with_context(|| format!("E_MCP_CONFIG: cannot create {}", dir.display()))?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir).context("E_MCP_CONFIG: cannot create a temporary file")?;
    tmp.write_all(text.as_bytes())?;
    tmp.as_file().sync_all()?;
    match std::fs::metadata(p) {
        Ok(m) => {
            let _ = std::fs::set_permissions(tmp.path(), m.permissions());
        }
        Err(_) => crate::platform::set_mode(tmp.path(), new_mode),
    }
    tmp.persist(p).map_err(|e| anyhow::anyhow!("E_MCP_CONFIG: cannot write {}: {}", p.display(), e.error))?;
    Ok(())
}

pub(super) type Compute<'a> = &'a dyn Fn(Option<&str>) -> Result<(Option<String>, Change)>;

/// Read, compute, and write one config file without losing a concurrent writer's update: the file is read again
/// right before the rename and, if it changed meanwhile (a running Claude Code or Codex saves its own state there),
/// the change is recomputed from the new content; after three tries the install stops and says so.
pub(super) fn apply_config(target: &Path, apply: bool, new_mode: u32, compute: Compute) -> Result<(Change, Option<PathBuf>)> {
    let mut bak = None;
    for attempt in 0..3 {
        let existing = read_opt(target)?;
        let (text, change) = compute(existing.as_deref())?;
        if !apply || matches!(change, Change::Unchanged | Change::Absent) {
            return Ok((change, bak));
        }
        if read_opt(target)? != existing {
            if attempt < 2 {
                continue;
            }
            bail!(
                "E_MCP_CONFLICT: {} keeps changing while it is being updated (is the client running?); close it and retry",
                target.display()
            );
        }
        if existing.is_some() && bak.is_none() {
            bak = Some(backup(target)?);
        }
        match text {
            Some(t) => write_atomic(target, &t, new_mode)?,
            None => std::fs::remove_file(target)?,
        }
        return Ok((change, bak));
    }
    bail!("E_MCP_CONFLICT: {} changed while it was being updated; retry", target.display())
}

// ------------------------------------------------------------------------------------------------ skill

pub(super) fn skill_files(root: &Path) -> Result<Vec<(String, PathBuf)>> {
    let mut out = Vec::new();
    let mut stack = vec![(String::new(), root.to_path_buf())];
    while let Some((rel, dir)) = stack.pop() {
        for e in std::fs::read_dir(&dir)? {
            let e = e?;
            let name = e.file_name().to_string_lossy().into_owned();
            let r = if rel.is_empty() { name.clone() } else { format!("{rel}/{name}") };
            let ft = e.file_type()?;
            if (rel.is_empty() && name == MARKER) || ft.is_symlink() {
                continue; // only the top-level marker is ours; links in the source are never followed or copied
            }
            if ft.is_dir() {
                stack.push((r, e.path()));
            } else if ft.is_file() {
                out.push((r, e.path()));
            }
        }
    }
    out.sort();
    Ok(out)
}

/// Content digest of a skill: every file's relative path and bytes, each prefixed by its length, in path order.
pub(super) fn skill_digest(files: &[(String, PathBuf)]) -> Result<String> {
    let mut h = blake3::Hasher::new();
    h.update(b"mosio-skill/2\0");
    for (rel, p) in files {
        let bytes = std::fs::read(p)?;
        h.update(&(rel.len() as u64).to_le_bytes());
        h.update(rel.as_bytes());
        h.update(&(bytes.len() as u64).to_le_bytes());
        h.update(&bytes);
    }
    Ok(h.finalize().to_hex()[..32].to_string())
}

/// The digest markers written before the length-prefixed one (`rel NUL bytes NUL`, markers at any depth left out),
/// so an unedited copy from an earlier release is still recognised as unedited.
pub(super) fn legacy_skill_digest(files: &[(String, PathBuf)]) -> Result<String> {
    let mut h = blake3::Hasher::new();
    for (rel, p) in files.iter().filter(|(r, _)| !r.ends_with(&format!("/{MARKER}"))) {
        h.update(rel.as_bytes());
        h.update(&[0]);
        h.update(&std::fs::read(p)?);
        h.update(&[0]);
    }
    Ok(h.finalize().to_hex()[..32].to_string())
}

/// The marker of `dest` when this tool wrote it: `installed_by` is ours, `digest` is a string and `name` (absent in
/// markers from before 1.0.0) equals the directory name. Anything else, including `{}`, is not ours.
pub(super) fn marker_of(dest: &Path) -> Option<Value> {
    let m: Value = std::fs::read_to_string(dest.join(MARKER)).ok().and_then(|t| serde_json::from_str(&t).ok())?;
    let folder = dest.file_name()?.to_string_lossy();
    let name_ok = match m.get("name") {
        None => true,
        Some(n) => n.as_str() == Some(folder.as_ref()),
    };
    (m["installed_by"] == INSTALLED_BY && m["digest"].is_string() && name_ok).then_some(m)
}

/// Why a directory with a marker file is not ours, for the note (None when there is no marker file at all).
pub(super) fn foreign_marker_note(dest: &Path) -> Option<String> {
    dest.join(MARKER)
        .is_file()
        .then(|| format!("warning: {} has a {MARKER} that mosio did not write for this skill; left alone", dest.display()))
}

/// Whether the files on disk still match the digest recorded when this tool copied them.
pub(super) fn locally_edited(dest: &Path, marker: &Value) -> Result<bool> {
    let files = skill_files(dest)?;
    let d = &marker["digest"];
    Ok(*d != json!(skill_digest(&files)?) && *d != json!(legacy_skill_digest(&files)?))
}

/// Hold an exclusive lock on `<dir>/.mosio-install.lock` (created with `dir`), waiting up to `wait` for another
/// install. The lock is released when the returned file is dropped.
pub fn lock_skills_dir(dir: &Path, wait: std::time::Duration) -> Result<std::fs::File> {
    std::fs::create_dir_all(dir)?;
    let path = dir.join(SKILLS_LOCK);
    let f = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(&path)?;
    let start = std::time::Instant::now();
    loop {
        match f.try_lock() {
            Ok(()) => return Ok(f),
            Err(std::fs::TryLockError::WouldBlock) if start.elapsed() < wait => {
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            Err(std::fs::TryLockError::WouldBlock) => bail!(
                "E_MCP_SKILL_LOCKED: another mosio mcp install or uninstall is changing {} (waited {} s); retry when it ends",
                dir.display(),
                wait.as_secs()
            ),
            Err(std::fs::TryLockError::Error(e)) => return Err(e).with_context(|| format!("cannot lock {}", path.display())),
        }
    }
}

/// Move a directory aside (never delete a user's edits): `<dir>.mosio-bak`, `.mosio-bak.2`, ...
pub(super) fn move_aside(dest: &Path) -> Result<PathBuf> {
    let b = numbered(dest, "mosio-bak");
    std::fs::rename(dest, &b)?;
    Ok(b)
}

/// What `install` does to the skill directory `dest` (never written when `apply` is false). A copy that was edited
/// since it was installed is left alone unless `force`, which keeps it as `<dest>.mosio-bak`.
pub fn skill_install(src: &Path, dest: &Path, link: bool, apply: bool, force: bool) -> Result<(Change, Option<String>)> {
    if !src.join("SKILL.md").is_file() {
        bail!("E_MCP_SKILL: {} has no SKILL.md (pass --kit DIR or set MOSIO_KIT)", src.display());
    }
    let files = skill_files(src)?;
    let digest = skill_digest(&files)?;
    let version = mosio_telemetry::release_version!();
    let existing = std::fs::symlink_metadata(dest).ok();
    let mut note = None;
    let mut replace = false;
    if let Some(md) = &existing {
        if md.file_type().is_symlink() {
            let ours = std::fs::canonicalize(dest).ok() == std::fs::canonicalize(src).ok();
            if !ours {
                return Ok((Change::Unchanged, Some(format!("{} is a link to something else; left alone", dest.display()))));
            }
            if link {
                return Ok((Change::Unchanged, None));
            }
            if apply {
                std::fs::remove_file(dest)?;
            }
        } else {
            let Some(marker) = marker_of(dest) else {
                let note = foreign_marker_note(dest)
                    .unwrap_or_else(|| format!("{} exists and was not installed by mosio; left alone", dest.display()));
                return Ok((Change::Unchanged, Some(note)));
            };
            if !link && marker["digest"] == json!(digest) && marker["version"] == json!(version) {
                return Ok((Change::Unchanged, None));
            }
            if locally_edited(dest, &marker)? {
                if !force {
                    return Ok((
                        Change::Unchanged,
                        Some(format!(
                            "{} has local edits; left alone (--force replaces it and keeps the old one as {}.mosio-bak)",
                            dest.display(),
                            dest.display()
                        )),
                    ));
                }
                if apply {
                    note = Some(format!("local edits kept in {}", move_aside(dest)?.display()));
                }
            } else {
                replace = true; // swapped out only once the new copy is ready
            }
        }
    }
    let change = if existing.is_some() { Change::Updated } else { Change::Created };
    if !apply {
        return Ok((change, None));
    }
    std::fs::create_dir_all(dest.parent().context("skill destination has no parent")?)?;
    let name = dest.file_name().context("skill destination has no name")?.to_string_lossy();
    let old = dest.with_file_name(format!(".{name}.old-{}", std::process::id()));
    if replace {
        let _ = std::fs::remove_dir_all(&old); // left by an earlier run of this process id
        std::fs::rename(dest, &old)?;
    }
    if link {
        crate::platform::symlink_dir(&std::fs::canonicalize(src)?, dest)?;
        if replace {
            std::fs::remove_dir_all(&old)?;
        }
        return Ok((change, note));
    }
    // copy beside the destination, mark it, then rename: a failure never leaves a half-installed skill behind
    let tmp = dest.with_file_name(format!(".{name}.tmp-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let built = (|| -> Result<()> {
        for (rel, p) in &files {
            let to = tmp.join(rel);
            std::fs::create_dir_all(to.parent().context("no parent")?)?;
            std::fs::copy(p, &to)?;
        }
        let marker = json!({ "installed_by": INSTALLED_BY, "name": name, "version": version, "source": src.display().to_string(), "digest": digest, "mode": "copy" });
        std::fs::write(tmp.join(MARKER), format!("{}\n", serde_json::to_string_pretty(&marker)?))?;
        std::fs::rename(&tmp, dest)?;
        Ok(())
    })();
    if let Err(e) = built {
        let _ = std::fs::remove_dir_all(&tmp);
        if replace {
            let _ = std::fs::rename(&old, dest); // put the previous copy back
        }
        return Err(e);
    }
    if replace {
        std::fs::remove_dir_all(&old)?;
    }
    Ok((change, note))
}

/// Remove a skill this tool installed (a marked, unedited copy, or a link to `src`); anything else is left alone.
pub fn skill_uninstall(src: Option<&Path>, dest: &Path, apply: bool, force: bool) -> Result<(Change, Option<String>)> {
    let Ok(md) = std::fs::symlink_metadata(dest) else { return Ok((Change::Absent, None)) };
    if md.file_type().is_symlink() {
        let ours = src.is_some_and(|s| std::fs::canonicalize(dest).ok() == std::fs::canonicalize(s).ok());
        if !ours {
            return Ok((Change::Unchanged, Some(format!("{} is a link mosio did not make; left alone", dest.display()))));
        }
        if apply {
            std::fs::remove_file(dest)?;
        }
        return Ok((Change::Removed, None));
    }
    let Some(marker) = marker_of(dest) else {
        let note = foreign_marker_note(dest).unwrap_or_else(|| format!("{} was not installed by mosio; left alone", dest.display()));
        return Ok((Change::Unchanged, Some(note)));
    };
    if locally_edited(dest, &marker)? {
        if !force {
            return Ok((
                Change::Unchanged,
                Some(format!("{} has local edits; left alone (--force moves it to {}.mosio-bak)", dest.display(), dest.display())),
            ));
        }
        let note = if apply { Some(format!("local edits kept in {}", move_aside(dest)?.display())) } else { None };
        return Ok((Change::Removed, note));
    }
    if apply {
        std::fs::remove_dir_all(dest)?;
    }
    Ok((Change::Removed, None))
}

/// The Mosio kit (checkout or `<prefix>/share/mosio`) holding `skills/mosio-engine`.
pub fn find_kit(explicit: Option<&Path>) -> Option<PathBuf> {
    let ok = |p: &Path| p.join("skills").join(SKILL).join("SKILL.md").is_file();
    let mut cands: Vec<PathBuf> = Vec::new();
    cands.extend(explicit.map(Path::to_path_buf));
    cands.extend(std::env::var_os("MOSIO_KIT").map(PathBuf::from));
    if let Ok(exe) = std::env::current_exe().and_then(std::fs::canonicalize) {
        cands.extend(exe.ancestors().skip(1).map(Path::to_path_buf));
        if let Some(prefix) = exe.parent().and_then(Path::parent) {
            cands.push(prefix.join("share/mosio"));
        }
    }
    cands.into_iter().find(|c| ok(c))
}
