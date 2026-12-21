//! Getting a project into the work directory: download, unpack safely, find its root, import a HyperFrames site.

use super::ctx::{CrError, CrResult, Ctx, Issue};
use super::run::{Env, run_json};
use super::storage;
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::{Component, Path, PathBuf};

/// The directory of the project inside `base`: `base` itself, or its one child directory, with a `mosio.json`.
pub fn find_root(base: &Path, subdir: Option<&str>) -> CrResult<PathBuf> {
    let mut base = base.to_path_buf();
    if let Some(sub) = subdir.filter(|s| !s.is_empty()) {
        let real = std::fs::canonicalize(&base)?;
        let root = std::fs::canonicalize(base.join(sub)).map_err(|_| CrError::fail("MOSIO_PROJECT_SUBDIR leaves the archive"))?;
        if !root.starts_with(&real) || root == real {
            return Err(CrError::fail("MOSIO_PROJECT_SUBDIR leaves the archive"));
        }
        base = root;
    }
    if base.join("mosio.json").is_file() {
        return Ok(base);
    }
    let kids = child_dirs(&base);
    if let [only] = kids.as_slice()
        && only.join("mosio.json").is_file()
    {
        return Ok(only.clone());
    }
    Err(CrError::fail("no mosio.json at the project root (set MOSIO_PROJECT_SUBDIR for a nested project)"))
}

fn child_dirs(dir: &Path) -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    rd.filter_map(Result::ok).map(|e| e.path()).filter(|p| p.is_dir()).collect()
}

/// A link may point only inside the tree: no absolute target, no `..` that climbs out of the archive.
fn link_stays_inside(entry_path: &Path, target: &Path) -> bool {
    if target.is_absolute() {
        return false;
    }
    let mut depth: i64 = entry_path.parent().map_or(0, |p| p.components().filter(|c| matches!(c, Component::Normal(_))).count() as i64);
    for c in target.components() {
        match c {
            Component::Normal(_) => depth += 1,
            Component::ParentDir => depth -= 1,
            Component::CurDir => {}
            _ => return false,
        }
        if depth < 0 {
            return false;
        }
    }
    true
}

/// Unpack a `.tar` or `.tar.gz` into `dest`, refusing absolute paths, `..` and links that leave the tree.
pub fn unpack(archive: &Path, dest: &Path) -> CrResult<()> {
    let bad = |e: &dyn std::fmt::Display| CrError::fail(format!("cannot unpack the project archive (expected .tar, .tar.gz or .tgz): {e}"));
    let mut head = [0u8; 2];
    let n = File::open(archive)?.read(&mut head)?;
    let file = BufReader::new(File::open(archive)?);
    let reader: Box<dyn Read> = if n == 2 && head == [0x1f, 0x8b] { Box::new(flate2::read::GzDecoder::new(file)) } else { Box::new(file) };
    let mut tar = tar::Archive::new(reader);
    tar.set_preserve_permissions(false);
    tar.set_unpack_xattrs(false);
    for entry in tar.entries().map_err(|e| bad(&e))? {
        let mut entry = entry.map_err(|e| bad(&e))?;
        let kind = entry.header().entry_type();
        if kind.is_symlink() || kind.is_hard_link() {
            let path = entry.path().map_err(|e| bad(&e))?.into_owned();
            let target = entry.link_name().map_err(|e| bad(&e))?.map(|t| t.into_owned()).unwrap_or_default();
            let tree_path = if kind.is_hard_link() { PathBuf::new() } else { path.clone() };
            if !link_stays_inside(&tree_path, &target) {
                return Err(bad(&format!("{} links outside the archive", path.display())));
            }
        } else if !(kind.is_file() || kind.is_dir()) {
            continue; // devices, fifos
        }
        entry.unpack_in(dest).map_err(|e| bad(&e))?;
    }
    Ok(())
}

fn copy_tree(from: &Path, to: &Path) -> CrResult<()> {
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)? {
        let e = e?;
        let (src, dst) = (e.path(), to.join(e.file_name()));
        let ft = e.file_type()?;
        if ft.is_dir() {
            copy_tree(&src, &dst)?;
        } else if ft.is_symlink() {
            std::os::unix::fs::symlink(std::fs::read_link(&src)?, &dst)?;
        } else {
            std::fs::copy(&src, &dst)?;
        }
    }
    Ok(())
}

/// A writable project directory under `work` (mosio writes `.mosio/` next to the project). With `composition` the archive
/// is a composition site, unpacked as it is (see `import_composition`).
pub fn fetch_project(ctx: &Ctx, work: &Path, source: &Source<'_>, composition: bool) -> CrResult<PathBuf> {
    let dest = work.join("project");
    if let Some(dir) = source.dir {
        let dir = Path::new(dir);
        if !dir.is_dir() {
            return Err(CrError::fail(format!("MOSIO_PROJECT_DIR is not a directory: {}", dir.display())));
        }
        copy_tree(&find_root(dir, source.subdir)?, &dest)?;
        return Ok(dest);
    }
    let url = source.url.ok_or_else(|| CrError::fail("set MOSIO_PROJECT_DIR or MOSIO_PROJECT_URL"))?;
    let archive = work.join("project.tar");
    if source.allow_local && Path::new(url).is_file() {
        std::fs::copy(url, &archive)?;
    } else {
        storage::download(ctx, url, &archive)?;
    }
    let ex = work.join("extract");
    std::fs::create_dir_all(&ex)?;
    unpack(&archive, &ex)?;
    std::fs::remove_file(&archive)?;
    if composition {
        return Ok(ex);
    }
    std::fs::rename(find_root(&ex, source.subdir)?, &dest)?;
    Ok(dest)
}

/// Where the project comes from.
pub struct Source<'a> {
    pub dir: Option<&'a str>,
    pub url: Option<&'a str>,
    pub subdir: Option<&'a str>,
    pub allow_local: bool,
}

fn replace_gsap(root: &Path) -> CrResult<()> {
    let re = regex::bytes::Regex::new(r"https://cdn\.jsdelivr\.net/npm/gsap@[0-9.]+/dist/gsap(\.min)?\.js")
        .map_err(|e| CrError::fail(e.to_string()))?;
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for e in std::fs::read_dir(&dir)? {
            let e = e?;
            let p = e.path();
            let ft = e.file_type()?;
            if ft.is_dir() {
                stack.push(p);
            } else if ft.is_file() && p.extension().is_some_and(|x| x == "html") {
                let text = std::fs::read(&p)?;
                let new = re.replace_all(&text, &b"vendor/gsap.min.js"[..]);
                if new.as_ref() != text.as_slice() {
                    std::fs::write(&p, new.as_ref())?;
                }
            }
        }
    }
    Ok(())
}

/// A HyperFrames composition site (`index.html`, `vendor/`, media) as a Mosio project, as the cloud's render image does it:
/// GSAP from the CDN becomes `vendor/gsap.min.js` (the site must carry it: renders are offline), then
/// `mosio import-hyperframes` and `mosio check`. Returns the project directory.
pub fn import_composition(ctx: &Ctx, env: &Env, work: &Path, src: &Path, fps: u32) -> CrResult<PathBuf> {
    let root = if src.join("index.html").is_file() {
        src.to_path_buf()
    } else {
        match child_dirs(src).as_slice() {
            [only] if only.join("index.html").is_file() => only.clone(),
            _ => {
                let message = "the composition archive has no index.html at its root";
                let issue =
                    Issue { code: "E_NO_INDEX".into(), message: message.into(), fix: "put index.html at the top of the archive".into() };
                return Err(CrError::CheckFailed { message: message.into(), issues: vec![issue] });
            }
        }
    };
    replace_gsap(&root)?;
    let project = work.join("imported");
    let s = |p: &Path| p.to_string_lossy().into_owned();
    run_json(ctx, &["import-hyperframes".into(), s(&root), s(&project), "--fps".into(), fps.to_string()], env, false)?;
    run_json(ctx, &["check".into(), s(&project)], env, false)?;
    Ok(project)
}

/// `fetch_project`, then (with `fps`) the composition import: every split step imports the same site the same way, so the
/// plan hash agrees between plan, parts and assemble.
pub fn open_project(ctx: &Ctx, env: &Env, work: &Path, source: &Source<'_>, fps: Option<u32>) -> CrResult<PathBuf> {
    let project = fetch_project(ctx, work, source, fps.is_some())?;
    match fps {
        Some(f) => import_composition(ctx, env, work, &project, f),
        None => Ok(project),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx() -> Ctx {
        Ctx::from_env()
    }

    fn tar_with(entries: &[(&str, &[u8])], link: Option<(&str, &str)>) -> Vec<u8> {
        let mut b = tar::Builder::new(Vec::new());
        for (name, data) in entries {
            let mut h = tar::Header::new_gnu();
            h.set_size(data.len() as u64);
            h.set_mode(0o644);
            b.append_data(&mut h, name, *data).unwrap();
        }
        if let Some((name, target)) = link {
            let mut h = tar::Header::new_gnu();
            h.set_entry_type(tar::EntryType::Symlink);
            h.set_size(0);
            b.append_link(&mut h, name, target).unwrap();
        }
        b.into_inner().unwrap()
    }

    #[test]
    fn a_nested_project_is_found_and_a_link_out_is_refused() {
        let work = tempfile::tempdir().unwrap();
        let good = work.path().join("good.tar");
        std::fs::write(&good, tar_with(&[("p/mosio.json", b"{}")], None)).unwrap();
        let ex = work.path().join("ex");
        std::fs::create_dir(&ex).unwrap();
        unpack(&good, &ex).unwrap();
        assert!(find_root(&ex, None).unwrap().ends_with("p"));
        let evil = work.path().join("evil.tar");
        std::fs::write(&evil, tar_with(&[("p/mosio.json", b"{}")], Some(("p/x", "../../../etc/passwd")))).unwrap();
        let ex2 = work.path().join("ex2");
        std::fs::create_dir(&ex2).unwrap();
        assert!(unpack(&evil, &ex2).is_err());
    }

    #[test]
    fn an_archive_without_index_is_a_422_issue() {
        let d = tempfile::tempdir().unwrap();
        match import_composition(&ctx(), &Vec::new(), d.path(), d.path(), 30) {
            Err(CrError::CheckFailed { issues, .. }) => assert_eq!(issues[0].code, "E_NO_INDEX"),
            other => panic!("expected a check failure, got {other:?}"),
        }
    }

    #[test]
    fn links_inside_the_tree_are_fine() {
        assert!(link_stays_inside(Path::new("a/b/l"), Path::new("../c")));
        assert!(!link_stays_inside(Path::new("a/l"), Path::new("../../c")));
        assert!(!link_stays_inside(Path::new("a/l"), Path::new("/etc")));
    }
}
