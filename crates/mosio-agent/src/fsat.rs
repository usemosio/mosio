//! Symlink-proof file access under a directory the host trusts only as a root.
//!
//! Every operation starts from a directory file descriptor and walks one path component at a time with
//! `openat(O_NOFOLLOW | O_DIRECTORY)`, so a component that is (or is swapped into) a symlink fails with `ELOOP`
//! instead of being followed, and a renamed directory keeps pointing at the same inode. Nothing is ever opened by
//! a path string after a check ("check then use"). Files are opened `O_NOFOLLOW | O_NONBLOCK` and must be regular
//! (a FIFO cannot block the host). Writes go to a `.tmp*` file created `O_EXCL` in the verified parent and are
//! `renameat`'d within that same directory fd.

use crate::error::{AResult, AgentError, E_PATH_DENIED};
use std::ffi::CString;
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::path::{Component, Path};

fn cstr(s: &str) -> AResult<CString> {
    CString::new(s).map_err(|_| AgentError::new(E_PATH_DENIED, "path contains a NUL byte"))
}

fn denied(rel: &str, e: std::io::Error) -> AgentError {
    AgentError::new(E_PATH_DENIED, format!("{rel}: {e}"))
}

/// Plain relative components only.
fn components(rel: &str) -> AResult<Vec<String>> {
    let p = Path::new(rel);
    if rel.is_empty() || p.is_absolute() || rel.contains('\0') {
        return Err(AgentError::new(E_PATH_DENIED, format!("{rel:?}: not a plain relative path")));
    }
    p.components()
        .map(|c| match c {
            Component::Normal(x) => Ok(x.to_string_lossy().into_owned()),
            _ => Err(AgentError::new(E_PATH_DENIED, format!("{rel:?}: only plain relative paths are allowed"))),
        })
        .collect()
}

fn open_dir_at(dir: RawFd, name: &str) -> std::io::Result<OwnedFd> {
    let c = CString::new(name).map_err(|_| std::io::Error::from(std::io::ErrorKind::InvalidInput))?;
    // SAFETY: openat(2) with a valid dirfd and a NUL-terminated name; the returned fd is owned below.
    let fd = unsafe { libc::openat(dir, c.as_ptr(), libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC) };
    if fd < 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: fd was just returned by openat and is owned by nobody else.
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

/// `fstatat(AT_SYMLINK_NOFOLLOW)` of `name` in `dir`.
fn stat_at(dir: RawFd, name: &CString) -> std::io::Result<libc::stat> {
    // SAFETY: an all-zero `stat` is a valid value for this plain C struct; the kernel overwrites it.
    let mut st: libc::stat = unsafe { std::mem::zeroed() };
    // SAFETY: fstatat(2) with a valid dirfd, a NUL-terminated name and a stat buffer we own.
    if unsafe { libc::fstatat(dir, name.as_ptr(), &mut st, libc::AT_SYMLINK_NOFOLLOW) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(st)
}

fn is_reg(st: &libc::stat) -> bool {
    (st.st_mode & libc::S_IFMT) == libc::S_IFREG
}

/// The type of a directory entry, as listed by [`Root::read_dir`] (symlinks are their own kind, never followed).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Kind(libc::mode_t);

impl Kind {
    pub fn is_dir(self) -> bool {
        self.0 == libc::S_IFDIR
    }
    pub fn is_file(self) -> bool {
        self.0 == libc::S_IFREG
    }
}

/// Names in the directory open at `dir` (without "." and ".."), read through a duplicate of the descriptor so the
/// caller's fd keeps its own offset and stays open.
fn list_names(dir: &OwnedFd) -> std::io::Result<Vec<CString>> {
    let dup = dir.try_clone()?;
    // SAFETY: fdopendir(3) takes ownership of a valid directory fd; on success the fd is closed by closedir below.
    let dp = unsafe { libc::fdopendir(dup.as_raw_fd()) };
    if dp.is_null() {
        return Err(std::io::Error::last_os_error());
    }
    std::mem::forget(dup);
    struct Dir(*mut libc::DIR);
    impl Drop for Dir {
        fn drop(&mut self) {
            // SAFETY: the DIR came from fdopendir and is closed exactly once.
            unsafe { libc::closedir(self.0) };
        }
    }
    let dp = Dir(dp);
    // SAFETY: the stream is ours; rewinding starts the listing at the first entry whatever the shared offset was.
    unsafe { libc::rewinddir(dp.0) };
    let mut out = Vec::new();
    loop {
        // errno is the only way readdir(3) tells end-of-directory from a failure
        errno_clear();
        // SAFETY: readdir on a stream we own; the returned entry is valid until the next readdir/closedir.
        let ent = unsafe { libc::readdir(dp.0) };
        if ent.is_null() {
            let e = std::io::Error::last_os_error();
            return if e.raw_os_error().unwrap_or(0) == 0 { Ok(out) } else { Err(e) };
        }
        // SAFETY: d_name is a NUL-terminated string inside the entry readdir just returned.
        let name = unsafe { std::ffi::CStr::from_ptr((*ent).d_name.as_ptr()) };
        if name.to_bytes() != b"." && name.to_bytes() != b".." {
            out.push(name.to_owned());
        }
    }
}

fn errno_clear() {
    // SAFETY: the thread-local errno location is always valid to write.
    #[cfg(target_os = "linux")]
    unsafe {
        *libc::__errno_location() = 0;
    }
    // SAFETY: as above.
    #[cfg(not(target_os = "linux"))]
    unsafe {
        *libc::__error() = 0;
    }
}

/// A directory the host walks beneath without ever leaving it.
pub struct Root {
    fd: OwnedFd,
    /// Refuse files with more than one hard link (agent-controlled trees). Under bubblewrap a hard
    /// link to a host file cannot exist (`EXDEV` across mounts); this covers `--sandbox none`.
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
    #[expect(clippy::disallowed_methods, reason = "opens the host-chosen root itself; everything below it goes through the fd walk")]
    pub fn open(dir: &Path) -> AResult<Root> {
        // Errors never name the root: it is a host path (state dir layout, user name).
        let f = std::fs::File::open(dir).map_err(|e| AgentError::new(E_PATH_DENIED, format!("cannot open the tree: {}", e.kind())))?;
        if !f.metadata()?.is_dir() {
            return Err(AgentError::new(E_PATH_DENIED, "the tree root is not a directory"));
        }
        Ok(Root { fd: f.into(), single_link: false })
    }

    /// [`Root::open`] for an agent-controlled tree (a workspace): files with several hard links are refused too.
    pub fn open_agent(dir: &Path) -> AResult<Root> {
        Ok(Root { single_link: true, ..Root::open(dir)? })
    }

    /// Directory fd for `parts` beneath the root; with `create`, missing directories are made (0755).
    fn walk_io(&self, parts: &[String], create: bool) -> std::io::Result<OwnedFd> {
        let mut cur = self.fd.try_clone()?;
        for part in parts {
            cur = match open_dir_at(cur.as_raw_fd(), part) {
                Ok(fd) => fd,
                Err(e) if create && e.raw_os_error() == Some(libc::ENOENT) => {
                    let c = CString::new(part.as_str()).map_err(|_| std::io::Error::from(std::io::ErrorKind::InvalidInput))?;
                    // SAFETY: mkdirat(2) with a valid dirfd and a NUL-terminated name.
                    if unsafe { libc::mkdirat(cur.as_raw_fd(), c.as_ptr(), 0o755) } != 0 {
                        let e = std::io::Error::last_os_error();
                        if e.raw_os_error() != Some(libc::EEXIST) {
                            return Err(e);
                        }
                    }
                    open_dir_at(cur.as_raw_fd(), part)?
                }
                Err(e) => return Err(e),
            };
        }
        Ok(cur)
    }

    fn walk(&self, parts: &[String], create: bool, rel: &str) -> AResult<OwnedFd> {
        self.walk_io(parts, create).map_err(|e| denied(rel, e))
    }

    /// Open a regular file beneath the root for reading. Symlinks anywhere on the path fail; FIFOs and other special
    /// files are refused without blocking.
    pub fn open_file(&self, rel: &str) -> AResult<std::fs::File> {
        let parts = components(rel)?;
        let (name, dirs) = parts.split_last().expect("components is non-empty");
        let dir = self.walk(dirs, false, rel)?;
        let c = cstr(name)?;
        // SAFETY: openat(2) with a valid dirfd and a NUL-terminated name.
        let fd =
            unsafe { libc::openat(dir.as_raw_fd(), c.as_ptr(), libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC) };
        if fd < 0 {
            return Err(denied(rel, std::io::Error::last_os_error()));
        }
        // SAFETY: fd was just returned by openat and is owned by the File.
        let f = unsafe { std::fs::File::from_raw_fd(fd) };
        let m = f.metadata()?;
        if !m.is_file() {
            return Err(AgentError::new(E_PATH_DENIED, format!("{rel}: not a regular file")));
        }
        if self.single_link && std::os::unix::fs::MetadataExt::nlink(&m) > 1 {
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

    /// BLAKE3 of a regular file beneath the root, streamed from the opened fd (no size limit).
    pub fn hash(&self, rel: &str) -> AResult<String> {
        let mut h = blake3::Hasher::new();
        h.update_reader(self.open_file(rel)?)?;
        Ok(h.finalize().to_hex().to_string())
    }

    /// Entries of the directory `rel` ("" for the root) as (name, kind, not following symlinks). The directory is
    /// reached by the fd walk and listed through a duplicate of that descriptor (`fdopendir`), i.e. the exact inode
    /// that was verified; each entry's kind comes from `fstatat(AT_SYMLINK_NOFOLLOW)` in that same directory. No
    /// `/proc` or `/dev/fd` path is involved, so this is the same on Linux and macOS.
    pub fn read_dir(&self, rel: &str) -> AResult<Vec<(String, Kind)>> {
        let parts = if rel.is_empty() { Vec::new() } else { components(rel)? };
        let d = self.walk(&parts, false, rel)?;
        let names = list_names(&d).map_err(|e| denied(rel, e))?;
        let mut v = Vec::with_capacity(names.len());
        for name in names {
            let st = match stat_at(d.as_raw_fd(), &name) {
                Ok(st) => st,
                // removed between the listing and the stat: it is simply not there any more
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e.into()),
            };
            v.push((name.to_string_lossy().into_owned(), Kind(st.st_mode & libc::S_IFMT)));
        }
        Ok(v)
    }

    /// Regular-file size beneath the root, or None (missing, symlink, special file).
    pub fn file_len(&self, rel: &str) -> Option<u64> {
        let parts = components(rel).ok()?;
        let (name, dirs) = parts.split_last()?;
        let dir = self.walk(dirs, false, rel).ok()?;
        let st = stat_at(dir.as_raw_fd(), &cstr(name).ok()?).ok()?;
        is_reg(&st).then_some(st.st_size as u64)
    }

    /// Atomically write `bytes` to `rel` beneath the root: parents created without following symlinks, a
    /// `.tmp-mosio-*` file created `O_EXCL|O_NOFOLLOW` in the verified parent, fsync, `renameat` within that same
    /// directory fd, fsync of the directory. An existing regular file keeps its mode; a symlink target is refused.
    pub fn write(&self, rel: &str, bytes: &[u8]) -> AResult<()> {
        self.write_from(rel, &mut &bytes[..], None).map(|_| ())
    }

    /// [`Root::write`] streaming from `src`; returns the BLAKE3 of the bytes written. With `expect`, the file is put
    /// in place only when the bytes hash to it (a tampered or truncated source never lands).
    pub fn write_from(&self, rel: &str, src: &mut dyn Read, expect: Option<&str>) -> AResult<String> {
        let parts = components(rel)?;
        let (name, dirs) = parts.split_last().expect("components is non-empty");
        let dir = self.walk(dirs, true, rel)?;
        let dfd = dir.as_raw_fd();
        let target = cstr(name)?;
        let existing = match stat_at(dfd, &target) {
            Ok(st) if is_reg(&st) => Some(st.st_mode & 0o7777),
            Ok(_) => return Err(AgentError::new(E_PATH_DENIED, format!("{rel}: the target is not a regular file"))),
            Err(e) if e.raw_os_error() == Some(libc::ENOENT) => None,
            Err(e) => return Err(denied(rel, e)),
        };
        let tmp_name = format!(".tmp-mosio-{}", uuid::Uuid::new_v4().simple());
        let tmp = cstr(&tmp_name)?;
        // SAFETY: openat(2) creating a new file in a verified directory fd.
        let fd = unsafe {
            libc::openat(dfd, tmp.as_ptr(), libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW | libc::O_CLOEXEC, 0o666)
        };
        if fd < 0 {
            return Err(denied(rel, std::io::Error::last_os_error()));
        }
        // SAFETY: fd was just returned by openat and is owned by the File.
        let mut f = unsafe { std::fs::File::from_raw_fd(fd) };
        let mut digest = String::new();
        let r = (|| -> std::io::Result<()> {
            let mut w = Hashing { inner: &mut f, h: blake3::Hasher::new() };
            std::io::copy(src, &mut w)?;
            digest = w.h.finalize().to_hex().to_string();
            if expect.is_some_and(|d| d != digest) {
                return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "the content does not match its digest"));
            }
            if let Some(mode) = existing {
                // SAFETY: fchmod(2) on a file we own; keeps the replaced file's permission bits.
                if unsafe { libc::fchmod(f.as_raw_fd(), mode) } != 0 {
                    return Err(std::io::Error::last_os_error());
                }
            }
            f.sync_all()?;
            // SAFETY: renameat(2) of a name to another name within the same verified directory fd.
            if unsafe { libc::renameat(dfd, tmp.as_ptr(), dfd, target.as_ptr()) } != 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        })();
        if let Err(e) = r {
            // SAFETY: unlinkat(2) of our own temp name in the same directory fd.
            unsafe { libc::unlinkat(dfd, tmp.as_ptr(), 0) };
            if e.kind() == std::io::ErrorKind::InvalidData {
                return Err(AgentError::new(
                    crate::error::E_REVISION_CONFLICT,
                    format!("{rel}: the content does not match its digest (tampered)"),
                ));
            }
            return Err(denied(rel, e));
        }
        // SAFETY: fsync(2) on the directory fd we own.
        unsafe { libc::fsync(dfd) };
        Ok(digest)
    }

    /// Remove a regular file beneath the root. A missing file (or parent) is fine; a symlink anywhere on the path or
    /// a non-regular target is refused, never silently skipped.
    pub fn remove(&self, rel: &str) -> AResult<()> {
        let parts = components(rel)?;
        let (name, dirs) = parts.split_last().expect("components is non-empty");
        let dir = match self.walk_io(dirs, false) {
            Ok(d) => d,
            Err(e) if e.raw_os_error() == Some(libc::ENOENT) => return Ok(()),
            Err(e) => return Err(denied(rel, e)),
        };
        let c = cstr(name)?;
        let st = match stat_at(dir.as_raw_fd(), &c) {
            Ok(st) => st,
            Err(e) if e.raw_os_error() == Some(libc::ENOENT) => return Ok(()),
            Err(e) => return Err(denied(rel, e)),
        };
        if !is_reg(&st) {
            return Err(AgentError::new(E_PATH_DENIED, format!("{rel} is not a regular file")));
        }
        // SAFETY: unlinkat(2) of a regular file in a verified directory fd.
        if unsafe { libc::unlinkat(dir.as_raw_fd(), c.as_ptr(), 0) } != 0 {
            return Err(denied(rel, std::io::Error::last_os_error()));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #![expect(clippy::disallowed_methods, reason = "tests build fixtures in temp dirs")]
    use super::*;

    #[cfg(unix)] // plants a symlink or FIFO
    #[test]
    fn symlinks_are_never_followed_and_fifos_never_block() {
        let t = tempfile::tempdir().unwrap();
        let (root, outside) = (t.path().join("ws"), t.path().join("outside"));
        std::fs::create_dir_all(root.join("d")).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("secret"), "S").unwrap();
        std::os::unix::fs::symlink(outside.join("secret"), root.join("leak")).unwrap();
        std::os::unix::fs::symlink(&outside, root.join("d/up")).unwrap();
        std::os::unix::fs::symlink(&outside, root.join("link")).unwrap();
        let r = Root::open(&root).unwrap();
        assert!(r.read("leak", 1024).is_err());
        assert!(r.read("d/up/secret", 1024).is_err());
        assert!(r.write("link/x", b"no").is_err(), "wrote through a symlinked directory");
        assert!(r.write("leak", b"no").is_err(), "wrote through a symlinked file");
        assert!(!outside.join("x").exists());
        assert_eq!(std::fs::read(outside.join("secret")).unwrap(), b"S");
        r.write("new/dir/f.txt", b"ok").unwrap();
        assert_eq!(r.read("new/dir/f.txt", 1024).unwrap(), b"ok");
        assert!(r.read("../ws/new/dir/f.txt", 1024).is_err());
        assert!(r.read_dir("link").is_err(), "listed a directory through a symlink");
        let mut names: Vec<String> = r.read_dir("").unwrap().into_iter().map(|(n, _)| n).collect();
        names.sort();
        assert_eq!(names, ["d", "leak", "link", "new"]);
        let fifo = root.join("fifo");
        let c = CString::new(fifo.to_str().unwrap()).unwrap();
        // SAFETY: mkfifo(3) on a path in a temp dir.
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o644) }, 0);
        assert!(r.read("fifo", 1024).is_err(), "a FIFO must be refused, not block");
        r.remove("new/dir/f.txt").unwrap();
        assert!(r.file_len("new/dir/f.txt").is_none());
        r.remove("missing/dir/f.txt").unwrap();
        assert!(r.remove("leak").is_err());
        assert!(r.remove("link/secret").is_err(), "removal through a symlinked directory must fail, not be skipped");
        assert!(outside.join("secret").exists());
    }

    #[test]
    fn streaming_hash_and_verified_write() {
        let t = tempfile::tempdir().unwrap();
        let r = Root::open(t.path()).unwrap();
        let big = vec![7u8; 3 * 1024 * 1024 + 5];
        r.write("a/big.bin", &big).unwrap();
        let d = blake3::hash(&big).to_hex().to_string();
        assert_eq!(r.hash("a/big.bin").unwrap(), d);
        assert!(r.read("a/big.bin", 1024).is_err(), "read must respect max");
        assert_eq!(r.write_from("b.bin", &mut &big[..], Some(&d)).unwrap(), d);
        assert!(r.write_from("c.bin", &mut &big[1..], Some(&d)).is_err(), "a mismatching stream must not land");
        assert!(r.file_len("c.bin").is_none());
        std::fs::hard_link(t.path().join("b.bin"), t.path().join("hl.bin")).unwrap();
        assert!(Root::open_agent(t.path()).unwrap().read("hl.bin", 1 << 30).is_err(), "hard-linked file read from an agent tree");
        assert!(r.read("hl.bin", 1 << 30).is_ok());
    }

    #[cfg(unix)] // plants a symlink or FIFO
    #[test]
    fn rewrite_keeps_mode() {
        use std::os::unix::fs::PermissionsExt;
        let t = tempfile::tempdir().unwrap();
        std::fs::write(t.path().join("x.sh"), "a").unwrap();
        std::fs::set_permissions(t.path().join("x.sh"), std::fs::Permissions::from_mode(0o750)).unwrap();
        Root::open(t.path()).unwrap().write("x.sh", b"b").unwrap();
        assert_eq!(std::fs::metadata(t.path().join("x.sh")).unwrap().permissions().mode() & 0o777, 0o750);
    }
}
