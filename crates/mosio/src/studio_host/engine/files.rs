//! Read side of `files.list` / `files.read`, review captures, the revision id-map and `media.import` sources. Every path is
//! checked lexically (`proto::host::path_problem`) and then walked component by component with lstat from the project's real
//! path, so a symlink anywhere on the way is refused and nothing outside the project is opened.

use crate::studio_host::iface::RpcError;
use crate::studio_host::proto::host::{FILE_MAX_BYTES, file_role, path_problem};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};

use super::util::Res;

fn refuse(path: &str, reason: &str) -> RpcError {
    let mut e = RpcError::new("E_BAD_REQUEST", format!("{path}: {reason}"));
    e.fix = Some("use a scene, shared CSS/JS or params file inside the project".into());
    e.details = Some(json!({"reason": reason, "path": path}));
    e
}

fn io_err(path: &str, e: &std::io::Error) -> RpcError {
    match e.kind() {
        std::io::ErrorKind::NotFound => RpcError::new("E_NOT_FOUND", format!("{path} does not exist")),
        k => RpcError::new("E_INTERNAL", format!("{path}: file system error {k:?}")),
    }
}

/// Walk `parts` below the real path of `dir` with lstat; the file at the end must be a plain file (and small enough).
fn walk_plain(dir: &Path, path: &str, max: u64) -> Res<(PathBuf, u64)> {
    let mut p = crate::platform::canonicalize(dir).map_err(|e| io_err(".", &e))?;
    let parts: Vec<&str> = path.split('/').collect();
    for (i, part) in parts.iter().enumerate() {
        p.push(part);
        let md = std::fs::symlink_metadata(&p).map_err(|e| io_err(path, &e))?;
        if md.file_type().is_symlink() {
            return Err(refuse(path, "the path is or passes through a symbolic link"));
        }
        if i + 1 < parts.len() {
            if !md.is_dir() {
                return Err(refuse(path, "a path component is not a directory"));
            }
        } else {
            if !md.is_file() {
                return Err(refuse(path, "not a regular file"));
            }
            if md.len() > max {
                return Err(refuse(path, &format!("larger than {max} bytes")));
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::MetadataExt;
                if md.nlink() > 1 {
                    return Err(refuse(path, "the file has several hard links"));
                }
            }
            return Ok((p, md.len()));
        }
    }
    Err(refuse(path, "empty path"))
}

/// open without following a final link, then read at most `max + 1` bytes
fn read_bounded(abs: &Path, path: &str, max: usize) -> Res<Vec<u8>> {
    let mut o = std::fs::OpenOptions::new();
    o.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let f = o.open(abs).map_err(|e| io_err(path, &e))?;
    if !f.metadata().map_err(|e| io_err(path, &e))?.is_file() {
        return Err(refuse(path, "not a regular file"));
    }
    let mut buf = Vec::new();
    f.take(max as u64 + 1).read_to_end(&mut buf).map_err(|e| io_err(path, &e))?;
    if buf.len() > max {
        return Err(refuse(path, &format!("larger than {max} bytes")));
    }
    Ok(buf)
}

pub fn read_editable(dir: &Path, path: &str) -> Res<(String, usize)> {
    if let Some(why) = path_problem(path) {
        return Err(refuse(path, &why));
    }
    let (abs, _) = walk_plain(dir, path, FILE_MAX_BYTES as u64)?;
    let bytes = read_bounded(&abs, path, FILE_MAX_BYTES)?;
    let n = bytes.len();
    let text = String::from_utf8(bytes).map_err(|_| refuse(path, "not valid UTF-8 text"))?;
    Ok((text, n))
}

/// editable files: html/css/js/mjs below scenes/ and shared/ plus an existing params file
pub fn list_editable(dir: &Path, scenes: &[String], shared: &[String]) -> Res<Vec<Value>> {
    let root = crate::platform::canonicalize(dir).map_err(|e| io_err(".", &e))?;
    let mut out: Vec<(u8, String, u64)> = Vec::new();
    let mut visited = 0usize;
    list_walk(&root, "", 0, &mut visited, &mut out, scenes, shared);
    out.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    Ok(out.into_iter().map(|(_, p, size)| json!({"path": p, "size": size, "role": file_role(&p, scenes, shared)})).collect())
}

fn rank(role: &str) -> u8 {
    ["scene", "shared", "style", "script", "params"].iter().position(|r| *r == role).and_then(|p| u8::try_from(p).ok()).unwrap_or(9)
}

fn list_walk(
    root: &Path,
    rel: &str,
    depth: u32,
    visited: &mut usize,
    out: &mut Vec<(u8, String, u64)>,
    scenes: &[String],
    shared: &[String],
) {
    let Ok(rd) = std::fs::read_dir(root.join(rel)) else { return };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let r = if rel.is_empty() { name.clone() } else { format!("{rel}/{name}") };
        *visited += 1;
        if *visited > 5000 {
            return;
        }
        if name.starts_with('.') || (rel.is_empty() && ["out", "node_modules", "assets"].contains(&name.as_str())) {
            continue;
        }
        let Ok(t) = e.file_type() else { continue };
        if t.is_dir() {
            if depth < 4 {
                list_walk(root, &r, depth + 1, visited, out, scenes, shared);
            }
        } else if t.is_file()
            && path_problem(&r).is_none()
            && out.len() < 500
            && let Ok(md) = e.metadata()
        {
            out.push((rank(file_role(&r, scenes, shared)), r, md.len()));
        }
    }
}

/// `review/captures/n<digits>.png`, and nothing else
fn is_capture_path(p: &str) -> bool {
    p.strip_prefix("review/captures/n")
        .and_then(|r| r.strip_suffix(".png"))
        .is_some_and(|d| (1..=9).contains(&d.len()) && d.bytes().all(|b| b.is_ascii_digit()))
}

/// The bytes of a review note's capture PNG (the path in notes.json is untrusted).
pub fn read_capture(dir: &Path, path: &str) -> Res<Vec<u8>> {
    const MAX: u64 = 8 << 20;
    if !is_capture_path(path) {
        return Err(refuse(path, "not a review capture path"));
    }
    let (abs, _) = walk_plain(dir, path, MAX)?;
    let png = read_bounded(&abs, path, usize::try_from(MAX).unwrap_or(usize::MAX))?;
    if !png.starts_with(&[0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]) {
        return Err(refuse(path, "not a PNG image"));
    }
    Ok(png)
}

/// `.mosio/revs/id-map.json`: old revision id -> new id. A missing file is an empty map; anything else wrong is an error.
pub fn read_id_map(dir: &Path) -> Res<HashMap<String, String>> {
    const MAX: usize = 4 << 20;
    let bad = |why: &str| {
        let mut e = RpcError::new("E_INTERNAL", format!(".mosio/revs/id-map.json: {why}"));
        e.fix = Some("run any mosio command on the project, or restore the file from a backup".into());
        e
    };
    let (abs, _) = match walk_plain(dir, ".mosio/revs/id-map.json", MAX as u64) {
        Ok(x) => x,
        Err(e) if e.code == "E_NOT_FOUND" => return Ok(HashMap::new()),
        Err(_) => return Err(bad("not a plain file below plain directories")),
    };
    let bytes = read_bounded(&abs, "id-map.json", MAX).map_err(|_| bad("cannot be read"))?;
    let v: Value = serde_json::from_slice(&bytes).map_err(|_| bad("not valid JSON"))?;
    let is_id = |s: &str| s.len() == 16 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    let m = v.as_object().ok_or_else(|| bad("not a JSON object of revision ids"))?;
    m.iter()
        .map(|(k, v)| match v.as_str() {
            Some(s) if is_id(k) && is_id(s) => Ok((k.clone(), s.to_string())),
            _ => Err(bad("holds something that is not a revision id")),
        })
        .collect()
}

/// Resolve a `media.import` source inside the import roots to the canonical path of a regular file (no symlink on the way).
pub fn resolve_import(roots: &[PathBuf], source: &str, max_bytes: u64) -> Res<PathBuf> {
    let refuse_imp = |reason: &str, msg: String| {
        let mut e = RpcError::new("E_BAD_REQUEST", msg);
        e.details = Some(json!({"reason": reason}));
        e.fix = Some("place a regular file (not a link) in an import root of this runtime".into());
        e
    };
    let parts: Vec<&str> = source.split('/').collect();
    if source.is_empty() || parts.iter().any(|c| matches!(*c, "" | "." | "..")) || source.contains(['\\', '\0']) {
        return Err(refuse_imp("path", format!("{source} must be relative to an import root")));
    }
    for root in roots {
        let Ok(root_real) = crate::platform::canonicalize(root) else { continue };
        let mut p = root_real.clone();
        let mut missing = false;
        for (i, part) in parts.iter().enumerate() {
            p.push(part);
            let Ok(md) = std::fs::symlink_metadata(&p) else {
                missing = true;
                break;
            };
            if md.file_type().is_symlink() {
                return Err(refuse_imp("symlink", format!("{source} is or passes through a symbolic link")));
            }
            let leaf = i + 1 == parts.len();
            if !leaf && !md.is_dir() {
                missing = true;
                break;
            }
            if leaf && !md.is_file() {
                return Err(refuse_imp("not_regular", format!("{source} is not a regular file")));
            }
            if leaf && md.len() > max_bytes {
                return Err(refuse_imp("too_large", format!("{source} is {} bytes; the import limit is {max_bytes}", md.len())));
            }
        }
        if missing {
            continue;
        }
        let real = crate::platform::canonicalize(&p).map_err(|e| io_err(source, &e))?;
        if !real.starts_with(&root_real) {
            return Err(refuse_imp("outside", format!("{source} resolves outside its import root")));
        }
        return Ok(real);
    }
    Err(RpcError::new("E_NOT_FOUND", format!("{source} is not a file under an import root")))
}

/// First four bytes (little-endian) of BLAKE3("<project seed>/<scene id>"): the seed the Core derives per scene.
pub fn scene_seed(project_seed: u64, scene_id: &str) -> u32 {
    let h = blake3::hash(format!("{project_seed}/{scene_id}").as_bytes());
    let b = h.as_bytes();
    u32::from_le_bytes([b[0], b[1], b[2], b[3]])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project() -> tempfile::TempDir {
        let t = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(t.path().join("scenes")).unwrap();
        std::fs::write(t.path().join("scenes/a.html"), "<p>hi</p>").unwrap();
        t
    }

    #[test]
    fn reads_a_scene_file() {
        let t = project();
        assert_eq!(read_editable(t.path(), "scenes/a.html").unwrap().0, "<p>hi</p>");
    }

    #[test]
    fn rejects_path_outside_project() {
        let t = project();
        assert_eq!(read_editable(t.path(), "../x.html").unwrap_err().code, "E_BAD_REQUEST");
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlink_escape() {
        let t = project();
        let out = tempfile::tempdir().unwrap();
        std::fs::write(out.path().join("s.html"), "secret").unwrap();
        std::os::unix::fs::symlink(out.path().join("s.html"), t.path().join("scenes/l.html")).unwrap();
        assert_eq!(read_editable(t.path(), "scenes/l.html").unwrap_err().code, "E_BAD_REQUEST");
    }

    #[test]
    fn scene_seed_is_stable() {
        assert_eq!(scene_seed(1, "intro"), scene_seed(1, "intro"));
        assert_ne!(scene_seed(1, "intro"), scene_seed(2, "intro"));
    }

    #[test]
    fn capture_paths_are_exact() {
        assert!(is_capture_path("review/captures/n12.png"));
        assert!(!is_capture_path("review/captures/n12.png/../x"));
        assert!(!is_capture_path("review/captures/x.png"));
    }

    #[test]
    fn import_refuses_dotdot() {
        let t = project();
        assert_eq!(resolve_import(&[t.path().to_path_buf()], "../a", 10).unwrap_err().code, "E_BAD_REQUEST");
    }
}
