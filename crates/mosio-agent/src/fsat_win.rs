//! Windows half of [`crate::fsat`]: the same walk with directory handles (`mosio-winfs`): every component is opened
//! relative to its parent's handle with `FILE_OPEN_REPARSE_POINT`, a symlink or junction is refused, writes go to a
//! `.tmp-mosio-*` file created exclusively in the verified parent and are renamed by handle within that directory.

use crate::error::{AResult, AgentError, E_PATH_DENIED};
use mosio_winfs::{
    CREATE, DELETE, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_READ_ATTRIBUTES, OPEN, READ, WRITE, attr_tag,
    delete_handle, link_count, list_handle, nt_open, open_at, open_dir_path, rename_handle,
};
use std::ffi::OsStr;
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Component, Path};

fn denied(rel: &str, e: std::io::Error) -> AgentError {
    AgentError::new(E_PATH_DENIED, format!("{rel}: {e}"))
}

/// Plain relative components only, as UTF-16 names.
fn components(rel: &str) -> AResult<Vec<Vec<u16>>> {
    let p = Path::new(rel);
    if rel.is_empty() || p.is_absolute() || rel.contains('\0') {
        return Err(AgentError::new(E_PATH_DENIED, format!("{rel:?}: not a plain relative path")));
    }
    p.components()
        .map(|c| match c {
            Component::Normal(x) => mosio_winfs::wide(x).map_err(|e| denied(rel, e)),
            _ => Err(AgentError::new(E_PATH_DENIED, format!("{rel:?}: only plain relative paths are allowed"))),
        })
        .collect()
}

/// The type of a directory entry, as listed by [`Root::read_dir`] (links are their own kind, never followed).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Kind(u32);

impl Kind {
    fn of(attrs: u32) -> Kind {
        Kind(attrs & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT))
    }
    pub fn is_dir(self) -> bool {
        self.0 == FILE_ATTRIBUTE_DIRECTORY
    }
    pub fn is_file(self) -> bool {
        self.0 == 0
    }
}

/// A directory the host walks beneath without ever leaving it.
pub struct Root {
    dir: File,
    /// Refuse files with more than one hard link (agent-controlled trees).
    single_link: bool,
}

/// Writer that hashes everything written through it.
struct Hashing<'a, W: Write> {
    inner: &'a mut W,
    h: blake3::Hasher,
}

impl<W: Write> Write for Hashing<'_, W> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let n = self.inner.write(buf)?;
        self.h.update(&buf[..n]);
        Ok(n)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

impl Root {
    /// Open the root itself. The root path is host-chosen (state dir), so following it is fine; nothing below is.
    pub fn open(dir: &Path) -> AResult<Root> {
        // Errors never name the root: it is a host path (state dir layout, user name).
        let f = open_dir_path(dir).map_err(|e| AgentError::new(E_PATH_DENIED, format!("cannot open the tree: {}", e.kind())))?;
        Ok(Root { dir: f, single_link: false })
    }

    /// [`Root::open`] for an agent-controlled tree (a workspace): files with several hard links are refused too.
    pub fn open_agent(dir: &Path) -> AResult<Root> {
        Ok(Root { single_link: true, ..Root::open(dir)? })
    }

    fn walk_io(&self, parts: &[Vec<u16>], create: bool) -> std::io::Result<File> {
        mosio_winfs::walk(&self.dir, parts, create)
    }

    fn walk(&self, parts: &[Vec<u16>], create: bool, rel: &str) -> AResult<File> {
        self.walk_io(parts, create).map_err(|e| denied(rel, e))
    }

    /// Open a regular file beneath the root for reading. Links anywhere on the path fail.
    pub fn open_file(&self, rel: &str) -> AResult<File> {
        let parts = components(rel)?;
        let (name, dirs) = parts.split_last().expect("components is non-empty");
        let dir = self.walk(dirs, false, rel)?;
        let (f, kind) = open_at(&dir, name, READ, OPEN, None).map_err(|e| denied(rel, e))?;
        if kind != mosio_winfs::Kind::File {
            return Err(AgentError::new(E_PATH_DENIED, format!("{rel}: not a regular file")));
        }
        if self.single_link && link_count(&f)? > 1 {
            return Err(AgentError::new(E_PATH_DENIED, format!("{rel}: a file with several hard links is not read")));
        }
        Ok(f)
    }

    /// Read a regular file beneath the root (≤ `max` bytes); see [`Root::open_file`].
    pub fn read(&self, rel: &str, max: u64) -> AResult<Vec<u8>> {
        let f = self.open_file(rel)?;
        let len = f.metadata()?.len();
        if len > max {
            return Err(AgentError::new(E_PATH_DENIED, format!("{rel}: larger than {max} bytes")));
        }
        let mut buf = Vec::with_capacity(len as usize);
        f.take(max + 1).read_to_end(&mut buf)?;
        if buf.len() as u64 > max {
            return Err(AgentError::new(E_PATH_DENIED, format!("{rel}: larger than {max} bytes")));
        }
        Ok(buf)
    }

    /// BLAKE3 of a regular file beneath the root, streamed from the opened handle (no size limit).
    pub fn hash(&self, rel: &str) -> AResult<String> {
        let mut h = blake3::Hasher::new();
        h.update_reader(self.open_file(rel)?)?;
        Ok(h.finalize().to_hex().to_string())
    }

    /// Entries of the directory `rel` ("" for the root) as (name, kind), listed through the handle the walk verified.
    pub fn read_dir(&self, rel: &str) -> AResult<Vec<(String, Kind)>> {
        let parts = if rel.is_empty() { Vec::new() } else { components(rel)? };
        let d = self.walk(&parts, false, rel)?;
        let entries = list_handle(&d).map_err(|e| denied(rel, e))?;
        Ok(entries.into_iter().map(|(n, attrs)| (n, Kind::of(attrs))).collect())
    }

    /// Regular-file size beneath the root, or None (missing, link, directory).
    pub fn file_len(&self, rel: &str) -> Option<u64> {
        let parts = components(rel).ok()?;
        let (name, dirs) = parts.split_last()?;
        let dir = self.walk_io(dirs, false).ok()?;
        let f = nt_open(&dir, name, FILE_READ_ATTRIBUTES, OPEN, None, true).ok()?;
        let (attrs, _) = attr_tag(&f).ok()?;
        Kind::of(attrs).is_file().then(|| f.metadata().ok().map(|m| m.len()))?
    }

    /// Atomically write `bytes` to `rel` beneath the root (see [`Root::write_from`]).
    pub fn write(&self, rel: &str, bytes: &[u8]) -> AResult<()> {
        self.write_from(rel, &mut &bytes[..], None).map(|_| ())
    }

    /// Stream `src` into `rel` atomically and return the BLAKE3 of the bytes. With `expect`, the file is put in place
    /// only when the bytes hash to it. An existing target that is not a regular file (a link, a directory) is refused.
    pub fn write_from(&self, rel: &str, src: &mut dyn Read, expect: Option<&str>) -> AResult<String> {
        let parts = components(rel)?;
        let (name, dirs) = parts.split_last().expect("components is non-empty");
        let dir = self.walk(dirs, true, rel)?;
        match nt_open(&dir, name, FILE_READ_ATTRIBUTES, OPEN, None, true) {
            Ok(f) => {
                let (attrs, _) = attr_tag(&f).map_err(|e| denied(rel, e))?;
                if !Kind::of(attrs).is_file() {
                    return Err(AgentError::new(E_PATH_DENIED, format!("{rel}: the target is not a regular file")));
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(denied(rel, e)),
        }
        let tmp_name = format!(".tmp-mosio-{}", uuid::Uuid::new_v4().simple());
        let tmp = mosio_winfs::wide(OsStr::new(&tmp_name)).map_err(|e| denied(rel, e))?;
        let mut f = nt_open(&dir, &tmp, READ | WRITE | DELETE, CREATE, Some(mosio_winfs::Kind::File), true).map_err(|e| denied(rel, e))?;
        let mut digest = String::new();
        let r = (|| -> std::io::Result<()> {
            let mut w = Hashing { inner: &mut f, h: blake3::Hasher::new() };
            std::io::copy(src, &mut w)?;
            digest = w.h.finalize().to_hex().to_string();
            if expect.is_some_and(|d| d != digest) {
                return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "the content does not match its digest"));
            }
            f.sync_all()?;
            rename_handle(&f, &dir, name)
        })();
        if let Err(e) = r {
            let _ = delete_handle(&f);
            if e.kind() == std::io::ErrorKind::InvalidData {
                return Err(AgentError::new(
                    crate::error::E_REVISION_CONFLICT,
                    format!("{rel}: the content does not match its digest (tampered)"),
                ));
            }
            return Err(denied(rel, e));
        }
        Ok(digest)
    }

    /// Remove a regular file beneath the root. A missing file (or parent) is fine; a link anywhere on the path or a
    /// non-regular target is refused, never silently skipped.
    pub fn remove(&self, rel: &str) -> AResult<()> {
        let parts = components(rel)?;
        let (name, dirs) = parts.split_last().expect("components is non-empty");
        let dir = match self.walk_io(dirs, false) {
            Ok(d) => d,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(denied(rel, e)),
        };
        let f = match nt_open(&dir, name, DELETE | FILE_READ_ATTRIBUTES, OPEN, None, true) {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(denied(rel, e)),
        };
        let (attrs, _) = attr_tag(&f).map_err(|e| denied(rel, e))?;
        if !Kind::of(attrs).is_file() {
            return Err(AgentError::new(E_PATH_DENIED, format!("{rel} is not a regular file")));
        }
        delete_handle(&f).map_err(|e| denied(rel, e))
    }
}

#[cfg(test)]
mod tests {
    #![expect(clippy::disallowed_methods, reason = "tests build fixtures in temp dirs")]
    use super::*;

    #[test]
    fn write_read_list_and_remove_beneath_the_root() {
        let d = tempfile::tempdir().unwrap();
        let r = Root::open_agent(d.path()).unwrap();
        r.write("a/b/c.txt", b"one").unwrap();
        assert_eq!(r.read("a/b/c.txt", 10).unwrap(), b"one");
        assert_eq!(r.file_len("a/b/c.txt"), Some(3));
        let digest = r.hash("a/b/c.txt").unwrap();
        assert!(r.write_from("a/b/c.txt", &mut &b"two"[..], Some(&digest)).is_err(), "a mismatching digest never lands");
        assert_eq!(r.read("a/b/c.txt", 10).unwrap(), b"one");
        let listed = r.read_dir("a/b").unwrap();
        assert_eq!(listed.len(), 1, "temp file left behind: {listed:?}");
        assert!(listed[0].1.is_file());
        assert!(r.read_dir("a").unwrap()[0].1.is_dir());
        r.remove("a/b/c.txt").unwrap();
        r.remove("a/b/c.txt").unwrap();
        assert!(r.read("a/b/c.txt", 10).is_err());
        assert!(r.read("../x", 10).is_err());
    }

    #[test]
    fn a_junction_is_never_followed() {
        let d = tempfile::tempdir().unwrap();
        let outside = d.path().join("outside");
        std::fs::create_dir_all(outside.join("in")).unwrap();
        std::fs::write(outside.join("secret"), b"s").unwrap();
        std::fs::create_dir(d.path().join("ws")).unwrap();
        let ok = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(d.path().join("ws/link"))
            .arg(&outside)
            .output()
            .is_ok_and(|o| o.status.success());
        if !ok {
            eprintln!("mklink /J unavailable; skipped");
            return;
        }
        let r = Root::open_agent(&d.path().join("ws")).unwrap();
        assert!(r.read("link/secret", 10).is_err());
        assert!(r.write("link/new", b"x").is_err());
        assert!(r.read_dir("link").is_err());
        assert!(r.remove("link").is_err(), "a junction is not a regular file");
        assert!(!r.read_dir("").unwrap()[0].1.is_dir(), "a junction is listed as a link, not a directory");
        assert!(!outside.join("new").exists());
    }
}
