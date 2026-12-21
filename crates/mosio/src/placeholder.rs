//! Placeholders: files that stand for media a git import could not get. `mosio git import` writes one where a
//! `media.manifest.json` entry names a blob this project does not have, and keeps a git-lfs pointer file as it is when
//! the object it names is not at hand. `mosio check` flags both (`E_MEDIA_PLACEHOLDER`), so a project is never rendered
//! from a text stub that looks like a video.

use crate::project::Issue;
use std::io::Read;
use std::path::Path;

/// First line of a placeholder this engine writes.
pub const MARKER: &str = "mosio-placeholder/1";
/// First line of a git-lfs pointer file.
pub const LFS_HEADER: &str = "version https://git-lfs.github.com/spec/v1";
/// No placeholder or pointer is longer than this.
const MAX_BYTES: u64 = 1024;
/// Most files `check` names.
const MAX_REPORTED: usize = 50;

/// The body of a placeholder for a file with the given BLAKE3 digest and size.
pub fn text(digest: &str, size: u64) -> String {
    format!("{MARKER}\ndigest blake3:{digest}\nsize {size}\n")
}

/// Whether `bytes` is a placeholder or a git-lfs pointer.
pub fn is_placeholder(bytes: &[u8]) -> bool {
    bytes.len() as u64 <= MAX_BYTES
        && (bytes.starts_with(format!("{MARKER}\n").as_bytes()) || bytes.starts_with(format!("{LFS_HEADER}\n").as_bytes()))
}

/// Every placeholder file below `dir` (relative paths, sorted). `.mosio`, VCS directories, `node_modules` and `out` are
/// not looked at.
pub fn find(dir: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let mut stack = vec![std::path::PathBuf::new()];
    while let Some(rel) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(dir.join(&rel)) else { continue };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if crate::revision::ignored(&name) || (rel.as_os_str().is_empty() && (name == "out" || crate::safefs::control_name(&name))) {
                continue;
            }
            let Ok(ft) = e.file_type() else { continue };
            let r = rel.join(&name);
            if ft.is_dir() {
                stack.push(r);
            } else if ft.is_file() && e.metadata().is_ok_and(|m| m.len() <= MAX_BYTES) {
                let mut buf = Vec::new();
                if std::fs::File::open(e.path()).and_then(|f| f.take(MAX_BYTES).read_to_end(&mut buf)).is_ok() && is_placeholder(&buf) {
                    found.push(r.to_string_lossy().replace('\\', "/"));
                }
            }
        }
    }
    found.sort();
    found
}

/// The `mosio check` findings for placeholders in a project.
pub fn issues(dir: &Path) -> Vec<Issue> {
    find(dir)
        .into_iter()
        .take(MAX_REPORTED)
        .map(|p| Issue {
            code: "E_MEDIA_PLACEHOLDER",
            message: format!("{p} is a placeholder (a git-lfs pointer or an excluded media file), not the media itself"),
            fix: "fetch the git-lfs objects (git lfs fetch) or restore the file, then run mosio git import again or copy the file over the placeholder".into(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholders_and_pointers_are_found_and_real_files_are_not() {
        let d = std::env::temp_dir().join(format!("mosio-ph-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("assets")).unwrap();
        std::fs::create_dir_all(d.join(".mosio")).unwrap();
        std::fs::write(d.join("assets/a.mp4"), text(&"a".repeat(64), 10)).unwrap();
        std::fs::write(d.join("assets/b.png"), format!("{LFS_HEADER}\noid sha256:{}\nsize 3\n", "b".repeat(64))).unwrap();
        std::fs::write(d.join("assets/c.png"), b"\x89PNG real bytes").unwrap();
        std::fs::write(d.join(".mosio/x"), text(&"a".repeat(64), 10)).unwrap();
        assert_eq!(find(&d), ["assets/a.mp4", "assets/b.png"]);
        let i = issues(&d);
        assert_eq!(i.len(), 2);
        assert!(i.iter().all(|x| x.code == "E_MEDIA_PLACEHOLDER"));
        std::fs::remove_dir_all(d).ok();
    }
}
