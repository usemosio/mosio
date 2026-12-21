//! Windows half of [`crate::safefs`]: the same guarantees with directory handles instead of directory descriptors.
//!
//! Every component is opened relative to its parent's handle (`NtCreateFile` with `RootDirectory`), with
//! `FILE_OPEN_REPARSE_POINT`, so a symlink or junction is opened as itself and then refused. Only reparse points that
//! stand for another name (the "name surrogate" ones: symlinks, junctions, mount points) are links. Other reparse
//! points (OneDrive placeholders, deduplicated files) are ordinary files to the user, so they are opened again without
//! the flag and accepted only when the second handle is the same file as the first.
//!
//! Replacing a file is a rename by handle (`FileRenameInfoEx` with the target directory's handle as `RootDirectory`),
//! and removing one is a delete-on-close by handle (`FileDispositionInfoEx`), both with POSIX semantics so an open
//! reader does not block them.

use anyhow::{Context, Result, anyhow, bail, ensure};
use mosio_winfs::{
    CREATE, DELETE, DIR_ACCESS, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_LIST_DIRECTORY, FILE_READ_ATTRIBUTES, Kind,
    OPEN, OPEN_IF, READ, WRITE, attr_tag, delete_handle, file_id, link_refused, list_handle, nt_open, open_at, open_dir_path,
    rename_handle,
};
use std::ffi::OsStr;
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};

pub use mosio_winfs::link_count;

use super::{components_of, plain_relative};

fn wide(s: &OsStr) -> Result<Vec<u16>> {
    mosio_winfs::wide(s).map_err(|_| anyhow!("E_PATH: {s:?} is not a usable file name (NUL, or too long)"))
}

fn components(rel: &Path) -> Result<Vec<Vec<u16>>> {
    ensure!(plain_relative(rel), "E_PATH: {} must be a plain project-relative path", rel.display());
    components_of(rel).iter().map(|c| wide(c)).collect()
}

/// `(volume serial, file index)` of an open file: what `(st_dev, st_ino)` is on Unix, and what [`Root::ident`] returns.
pub fn file_ident(f: &File) -> io::Result<(u64, u64)> {
    file_id(f)
}

/// A path another program (FFmpeg) can open to read the file open on `f`: its final path, without the `\\?\` prefix
/// when the plain form is short enough to work everywhere. The caller checks with [`same_file`] afterwards.
pub fn shareable_path(f: &File) -> io::Result<PathBuf> {
    Ok(crate::platform::windows::plain_path(crate::platform::windows::path_of(f)?))
}

/// Whether `path` (a final link is not followed) is the file open on `f`.
pub fn same_file(f: &File, path: &Path) -> bool {
    match (file_id(f), mosio_winfs::open_nofollow(path)) {
        (Ok(a), Ok(g)) => file_id(&g).is_ok_and(|b| a == b),
        _ => false,
    }
}

pub struct Root {
    dir: File,
    shown: PathBuf,
}

impl Root {
    /// Open the project directory itself (the operator's choice; a link to it is fine).
    pub fn open(dir: &Path) -> Result<Root> {
        let f = open_dir_path(dir).map_err(|e| anyhow!("E_PATH: cannot open {}: {e}", dir.display()))?;
        Ok(Root { dir: f, shown: dir.to_path_buf() })
    }

    /// Open a directory that must not itself be a link (an artifact directory a renderer could have swapped).
    pub fn open_nofollow(dir: &Path) -> Result<Root> {
        let f = mosio_winfs::open_nofollow(dir)
            .map_err(|e| anyhow!("E_ARTIFACT_PATH: {} is not a directory (symlinks are refused): {e}", dir.display()))?;
        ensure!(f.metadata()?.is_dir(), "E_ARTIFACT_PATH: {} is not a directory", dir.display());
        Ok(Root { dir: f, shown: dir.to_path_buf() })
    }

    /// Open the regular file `rel` below this root for reading, no link followed anywhere.
    pub fn open_file(&self, rel: &Path) -> Result<File> {
        let (dirs, name) = Self::split(rel)?;
        let d = self.walk(&dirs, false)?;
        match open_at(&d, &name, READ, OPEN, None) {
            Ok((f, Kind::File)) => Ok(f),
            Ok((_, Kind::Dir)) => bail!("E_PATH: {} is not a regular file", self.shown.join(rel).display()),
            Err(e) => bail!("E_PATH: {}: {e} (symlinks are refused)", self.shown.join(rel).display()),
        }
    }

    fn refused(&self, name: &[u16], e: io::Error) -> anyhow::Error {
        anyhow!(
            "E_PATH: {:?} below {} is not a plain directory (symlinks are refused): {e}",
            String::from_utf16_lossy(name),
            self.shown.display()
        )
    }

    /// The directory handle of `comps` below this root, no link followed; `create` makes missing directories.
    fn walk(&self, comps: &[Vec<u16>], create: bool) -> Result<File> {
        let mut cur = self.dir.try_clone().context("duplicate the root handle")?;
        for name in comps {
            let disp = if create { OPEN_IF } else { OPEN };
            cur = match open_at(&cur, name, DIR_ACCESS, disp, Some(Kind::Dir)) {
                Ok((f, _)) => f,
                Err(e) => return Err(self.refused(name, e)),
            };
        }
        Ok(cur)
    }

    fn split(rel: &Path) -> Result<(Vec<Vec<u16>>, Vec<u16>)> {
        let mut c = components(rel)?;
        let name = c.pop().context("E_PATH: empty path")?;
        Ok((c, name))
    }

    pub fn sub(&self, rel: &Path, create: bool) -> Result<Root> {
        Ok(Root { dir: self.walk(&components(rel)?, create)?, shown: self.shown.join(rel) })
    }

    pub fn list(&self, rel: &Path) -> Result<Vec<String>> {
        let dir = match self.walk(&components(rel)?, false) {
            Ok(d) => d,
            Err(_) if !self.shown.join(rel).exists() => return Ok(vec![]),
            Err(e) => return Err(e),
        };
        let mut v: Vec<String> = list_handle(&dir)?.into_iter().map(|(n, _)| n).collect();
        v.sort();
        Ok(v)
    }

    pub fn mkdir_all(&self, rel: &Path) -> Result<()> {
        self.walk(&components(rel)?, true).map(drop)
    }

    /// Create `rel` as a new regular file (fails if anything exists there), making its parent directories. `mode` is
    /// a Unix notion and is ignored.
    pub fn create_excl(&self, rel: &Path, _mode: u32) -> Result<File> {
        let (dirs, name) = Self::split(rel)?;
        let d = self.walk(&dirs, true)?;
        Self::create_in(&d, &name).with_context(|| format!("creating {}", self.shown.join(rel).display()))
    }

    fn create_in(d: &File, name: &[u16]) -> Result<File> {
        Ok(nt_open(d, name, READ | WRITE | DELETE, CREATE, Some(Kind::File), true)?)
    }

    /// Open (creating it if needed) a file used as a lock: never a link, never truncated.
    pub fn open_lock(&self, rel: &Path) -> Result<File> {
        let (dirs, name) = Self::split(rel)?;
        let d = self.walk(&dirs, true)?;
        let (f, _) = open_at(&d, &name, READ | WRITE, OPEN_IF, Some(Kind::File))
            .map_err(|e| anyhow!("E_PATH: cannot open {} (symlinks are refused): {e}", self.shown.join(rel).display()))?;
        Ok(f)
    }

    /// Move `from` to `to` within this root (replacing `to`); both parents are walked without following links. A
    /// link at `from` is moved as the link itself, like `renameat`.
    pub fn rename(&self, from: &Path, to: &Path) -> Result<()> {
        let (fd_dirs, fname) = Self::split(from)?;
        let (td_dirs, tname) = Self::split(to)?;
        let (fd, td) = (self.walk(&fd_dirs, false)?, self.walk(&td_dirs, true)?);
        let place = || -> io::Result<()> {
            let src = nt_open(&fd, &fname, DELETE | FILE_READ_ATTRIBUTES, OPEN, None, true)?;
            rename_handle(&src, &td, &tname)
        };
        place().map_err(|e| anyhow!("E_PATH: placing {}: {e}", self.shown.join(to).display()))
    }

    /// `(volume, file index)` of the entry `rel` itself (a link is not followed); `None` when it does not exist.
    pub fn ident(&self, rel: &Path) -> Result<Option<(u64, u64)>> {
        let (dirs, name) = Self::split(rel)?;
        let Ok(d) = self.walk(&dirs, false) else { return Ok(None) };
        match nt_open(&d, &name, FILE_READ_ATTRIBUTES, OPEN, None, true) {
            Ok(f) => Ok(Some(file_id(&f)?)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    /// Remove the entry `rel` (a link is removed as itself; a directory is refused, as `unlinkat` refuses it).
    pub fn remove_file(&self, rel: &Path) -> Result<()> {
        let (dirs, name) = Self::split(rel)?;
        let d = self.walk(&dirs, false)?;
        let gone = || -> io::Result<()> {
            let f = nt_open(&d, &name, DELETE | FILE_READ_ATTRIBUTES, OPEN, None, true)?;
            let (attrs, _) = attr_tag(&f)?;
            if attrs & FILE_ATTRIBUTE_DIRECTORY != 0 && attrs & FILE_ATTRIBUTE_REPARSE_POINT == 0 {
                return Err(io::Error::new(io::ErrorKind::IsADirectory, "is a directory"));
            }
            delete_handle(&f)
        };
        gone().map_err(|e| anyhow!("E_PATH: removing {}: {e}", self.shown.join(rel).display()))
    }

    /// Remove the empty directory `rel` below this root (never a link; a directory that is not empty is an error).
    pub fn remove_dir(&self, rel: &Path) -> Result<()> {
        let (dirs, name) = Self::split(rel)?;
        let d = self.walk(&dirs, false)?;
        let gone = || -> io::Result<()> {
            let f = nt_open(&d, &name, DELETE | FILE_READ_ATTRIBUTES | FILE_LIST_DIRECTORY, OPEN, Some(Kind::Dir), true)?;
            if attr_tag(&f)?.0 & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                return Err(link_refused());
            }
            if !list_handle(&f)?.is_empty() {
                return Err(io::Error::new(io::ErrorKind::DirectoryNotEmpty, "directory not empty"));
            }
            delete_handle(&f)
        };
        gone().map_err(|e| anyhow!("E_PATH: removing {}: {e}", self.shown.join(rel).display()))
    }

    /// Read a regular file below this root (never a link, size-capped). `None` when it does not exist.
    pub fn read(&self, rel: &Path, max: u64) -> Result<Option<Vec<u8>>> {
        let (dirs, name) = Self::split(rel)?;
        let d = match self.walk(&dirs, false) {
            Ok(d) => d,
            Err(_) if !self.shown.join(rel).exists() => return Ok(None),
            Err(e) => return Err(e),
        };
        let f = match open_at(&d, &name, READ, OPEN, None) {
            Ok((f, Kind::File)) => f,
            Ok((_, Kind::Dir)) => bail!("E_PATH: {} is not a regular file", self.shown.join(rel).display()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => bail!("E_PATH: cannot read {} (symlinks are refused): {e}", self.shown.join(rel).display()),
        };
        let mut buf = Vec::new();
        f.take(max + 1).read_to_end(&mut buf)?;
        ensure!(buf.len() as u64 <= max, "E_PATH: {} is larger than {max} bytes", self.shown.join(rel).display());
        Ok(Some(buf))
    }

    pub fn write_atomic(&self, rel: &Path, bytes: &[u8], fault_point: bool) -> Result<()> {
        self.write_atomic_from(rel, &mut &bytes[..], fault_point)
    }

    /// a file that can be rebuilt: no durability difference on this platform
    pub fn write_atomic_volatile(&self, rel: &Path, bytes: &[u8]) -> Result<()> {
        self.write_atomic(rel, bytes, false)
    }

    pub fn write_atomic_from(&self, rel: &Path, src: &mut dyn Read, fault_point: bool) -> Result<()> {
        self.write_atomic_with(rel, fault_point, &mut |f| {
            io::copy(&mut *src, f)?;
            Ok(())
        })
    }

    /// No block cloning on Windows yet (ReFS could): always a copy, so always `false`.
    pub fn write_atomic_clone(&self, rel: &Path, src: &mut File) -> Result<bool> {
        self.write_atomic_with(rel, false, &mut |f| {
            io::copy(src, f)?;
            Ok(())
        })?;
        Ok(false)
    }

    /// Random temp file in the same directory, flushed to disk, then renamed over the target by its own handle. An
    /// existing target that is not a regular file (a link, a directory) is refused.
    fn write_atomic_with(&self, rel: &Path, fault_point: bool, fill: &mut dyn FnMut(&mut File) -> Result<()>) -> Result<()> {
        let (dirs, name) = Self::split(rel)?;
        let d = self.walk(&dirs, true)?;
        let shown = self.shown.join(rel);
        match nt_open(&d, &name, FILE_READ_ATTRIBUTES, OPEN, None, true) {
            Ok(f) => {
                let (attrs, _) = attr_tag(&f)?;
                ensure!(
                    attrs & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT) == 0,
                    "E_PATH: {} exists and is not a regular file (symlinks are refused)",
                    shown.display()
                );
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => bail!("E_PATH: {}: {e}", shown.display()),
        }
        let mut rnd = [0u8; 8];
        crate::platform::fill_random(&mut rnd).context("E_INTERNAL: no random bytes")?;
        let tmp = wide(OsStr::new(&format!(".tmp-{}", rnd.iter().map(|b| format!("{b:02x}")).collect::<String>())))?;
        let mut f = Self::create_in(&d, &tmp).with_context(|| format!("staging {}", shown.display()))?;
        let res = (|| -> Result<()> {
            fill(&mut f)?;
            f.flush()?;
            f.sync_all()?;
            if fault_point && crate::lifecycle::fault("kill", "write") {
                // test hook: die between the temp write and the rename (MOSIO_FAULT=kill@write:n)
                std::process::abort();
            }
            rename_handle(&f, &d, &name).with_context(|| format!("writing {}", shown.display()))
        })();
        if res.is_err() {
            let _ = delete_handle(&f);
        }
        res
    }
}

/// Open a file outside any project (an import source) for reading, following no link in ANY component below the
/// drive or share root: each directory is opened relative to the previous one's handle, and the result must be a
/// regular file. Callers resolve the operator's directory once with [`canonical_parent`] first.
pub fn open_source(path: &Path) -> Result<File> {
    let missing = || anyhow!("E_MEDIA_MISSING: {} not found", path.display());
    let refused = |what: &str, e: io::Error| {
        anyhow!("E_PATH: cannot open {} ({what}; symlinks are refused, resolve the path and retry): {e}", path.display())
    };
    // the drive or share root (`C:\`, `\\?\C:\`, `\\server\share\`) is opened by path, everything below it by handle
    let mut start = PathBuf::new();
    let mut comps: Vec<&OsStr> = Vec::new();
    for c in path.components() {
        match c {
            Component::Prefix(_) | Component::RootDir => start.push(c.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => bail!("E_PATH: {} has `..` in it; resolve the path first", path.display()),
            Component::Normal(n) => comps.push(n),
        }
    }
    if start.as_os_str().is_empty() {
        start.push(".");
    }
    let (name, dirs) = comps.split_last().with_context(|| format!("E_PATH: {} names no file", path.display()))?;
    let mut cur = open_dir_path(&start).map_err(|e| anyhow!("E_PATH: cannot open {}: {e}", start.display()))?;
    for d in dirs {
        cur = match open_at(&cur, &wide(d)?, DIR_ACCESS, OPEN, Some(Kind::Dir)) {
            Ok((f, _)) => f,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Err(missing()),
            Err(e) => return Err(refused(&format!("{d:?} is not a plain directory"), e)),
        };
    }
    match open_at(&cur, &wide(name)?, READ, OPEN, None) {
        Ok((f, Kind::File)) => Ok(f),
        Ok((_, Kind::Dir)) => bail!("E_PATH: {} is not a regular file (symlinks are refused)", path.display()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Err(missing()),
        Err(e) => Err(refused("not a plain file", e)),
    }
}

/// Open an existing file for reading without following a link in its last component.
pub fn open_nofollow(path: &Path) -> Result<File> {
    mosio_winfs::open_nofollow(path).with_context(|| format!("E_PATH: cannot open {} (symlinks are refused)", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("mosio-safefs-win-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn write_creates_parents_replaces_and_reads_back() {
        let d = tmp("ok");
        let r = Root::open(&d).unwrap();
        r.write_atomic(Path::new("a/b/c.txt"), b"one", false).unwrap();
        // a reader holding the file open does not block the replace
        let held = std::fs::File::open(d.join("a/b/c.txt")).unwrap();
        r.write_atomic(Path::new("a/b/c.txt"), b"two", false).unwrap();
        drop(held);
        assert_eq!(std::fs::read_to_string(d.join("a/b/c.txt")).unwrap(), "two");
        assert_eq!(r.read(Path::new("a/b/c.txt"), 100).unwrap().as_deref(), Some(&b"two"[..]));
        assert!(r.read(Path::new("a/b/missing"), 100).unwrap().is_none());
        assert!(r.read(Path::new("a/b/c.txt"), 2).is_err());
        assert_eq!(r.list(Path::new("a/b")).unwrap(), vec!["c.txt".to_string()], "temp file left behind");
        assert!(r.ident(Path::new("a/b/c.txt")).unwrap().is_some());
        r.rename(Path::new("a/b/c.txt"), Path::new("a/d.txt")).unwrap();
        assert!(r.ident(Path::new("a/b/c.txt")).unwrap().is_none());
        assert!(r.create_excl(Path::new("a/d.txt"), 0o644).is_err(), "create_excl must not replace");
        r.remove_file(Path::new("a/d.txt")).unwrap();
        r.remove_dir(Path::new("a/b")).unwrap();
        assert!(r.remove_dir(Path::new("a")).is_ok());
        std::fs::remove_dir_all(&d).ok();
    }

    /// Junctions need no privilege, unlike symlinks, so they are what a test can plant on any Windows machine.
    fn junction(link: &Path, target: &Path) -> bool {
        std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(link)
            .arg(target)
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    }

    #[test]
    fn a_junction_in_the_path_is_refused_and_nothing_is_written_through_it() {
        let d = tmp("junction");
        std::fs::create_dir_all(d.join("p")).unwrap();
        std::fs::create_dir_all(d.join("outside")).unwrap();
        if !junction(&d.join("p/.mosio"), &d.join("outside")) {
            eprintln!("mklink /J unavailable; skipped");
            return;
        }
        let r = Root::open(&d.join("p")).unwrap();
        assert!(r.write_atomic(Path::new(".mosio/HEAD"), b"x", false).is_err());
        assert!(r.open_lock(Path::new(".mosio/lock")).is_err());
        assert!(r.mkdir_all(Path::new(".mosio/revs")).is_err());
        assert!(r.read(Path::new(".mosio/HEAD"), 10).is_err());
        assert_eq!(std::fs::read_dir(d.join("outside")).unwrap().count(), 0);
        std::fs::write(d.join("outside/a.mp4"), b"bytes").unwrap();
        let e = open_source(&d.join("p/.mosio/a.mp4")).unwrap_err().to_string();
        assert!(e.starts_with("E_PATH") && e.contains("symlinks are refused"), "{e}");
        let mut s = String::new();
        open_source(&d.join("outside/a.mp4")).unwrap().read_to_string(&mut s).unwrap();
        assert_eq!(s, "bytes");
        assert!(open_source(&d.join("outside/none.mp4")).unwrap_err().to_string().starts_with("E_MEDIA_MISSING"));
        assert!(open_source(&d.join("outside")).unwrap_err().to_string().starts_with("E_PATH"));
        // removing the junction removes the link, never what it points to
        r.remove_file(Path::new(".mosio")).unwrap();
        assert!(d.join("outside/a.mp4").exists());
        std::fs::remove_dir_all(&d).ok();
    }
}
