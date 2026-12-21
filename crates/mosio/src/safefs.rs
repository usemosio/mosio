//! Symlink-proof file access below a project directory.
//!
//! The project tree and its `.mosio/` state are untrusted: a project can ship a symlink where Mosio expects a file or a
//! directory. Every operation here starts from a directory file descriptor and walks one path component at a time with
//! `openat(O_NOFOLLOW)`, so a component that is (or is swapped into) a symlink fails instead of being followed.
//! Writes go to a temp file created `O_EXCL` with a random name in the verified parent, then `renameat` over the
//! target (which replaces the directory entry itself, never the file a link points to).
//!
//! Only the root directory itself is opened by path: it is the project directory the operator named.

#[cfg(unix)]
use anyhow::{Context, ensure};
use anyhow::{Result, anyhow, bail};
#[cfg(unix)]
use std::ffi::CString;
#[cfg(unix)]
use std::io::{Read, Write};
#[cfg(unix)]
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
#[cfg(unix)]
use std::os::unix::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf};

// Windows: the same API over directory handles (NtCreateFile relative to the parent, links refused).
#[cfg(windows)]
#[path = "safefs_win.rs"]
mod win;
#[cfg(windows)]
pub use win::{Root, file_ident, link_count, open_nofollow, open_source, same_file, shareable_path};

/// A path that is safe to join below a root: relative, only normal components (no `..`, no `.`, no root, no prefix).
pub fn plain_relative(rel: &Path) -> bool {
    // `components()` silently drops `.` and empty segments, so the raw text is checked as well
    !rel.as_os_str().is_empty()
        && rel.components().all(|c| matches!(c, Component::Normal(_)))
        && rel.as_os_str().as_encoded_bytes().split(|b| *b == b'/' || (cfg!(windows) && *b == b'\\')).all(|s| !s.is_empty() && s != b".")
}

/// The components of a path [`plain_relative`] accepted.
#[cfg(windows)]
fn components_of(rel: &Path) -> Vec<&std::ffi::OsStr> {
    rel.components().map(|c| c.as_os_str()).collect()
}

/// A file name folded the way Windows (NTFS), macOS (HFS+/APFS) and Git's own protections fold it before comparing it
/// to a control name: NTFS alternate-data-stream suffix (`.git:x`) cut, trailing dots and spaces dropped, Unicode
/// characters HFS+ ignores removed, ASCII lowercased.
fn fold_name(name: &str) -> String {
    let base = name.split(':').next().unwrap_or("");
    let kept: String = base
        .chars()
        .filter(|c| !matches!(*c, '\u{200c}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{206a}'..='\u{206f}' | '\u{feff}'))
        .collect();
    kept.trim_end_matches(['.', ' ']).to_ascii_lowercase()
}

/// Whether `name` is a version-control directory (`.git`, `.hg`, `.svn`) under any spelling a case-insensitive or
/// NTFS/HFS+ filesystem treats as the same entry: `.GIT`, `.Git`, `.git.`, `.git `, `.git::$INDEX_ALLOCATION`,
/// `git~1`. Such a name is never a project file.
pub fn vcs_name(name: &str) -> bool {
    matches!(fold_name(name).as_str(), ".git" | ".hg" | ".svn" | "git~1")
}

/// [`vcs_name`] plus Mosio's own state directory `.mosio` (any case).
pub fn control_name(name: &str) -> bool {
    vcs_name(name) || fold_name(name) == ".mosio"
}

#[cfg(unix)]
fn cstr(s: &std::ffi::OsStr) -> Result<CString> {
    CString::new(s.as_bytes()).map_err(|_| anyhow!("E_PATH: NUL in a file name"))
}

#[cfg(unix)]
fn components(rel: &Path) -> Result<Vec<CString>> {
    ensure!(plain_relative(rel), "E_PATH: {} must be a plain project-relative path", rel.display());
    rel.components().map(|c| cstr(c.as_os_str())).collect()
}

#[cfg(unix)]
fn open_dir_at(dir: RawFd, name: &CString) -> std::io::Result<OwnedFd> {
    // SAFETY: openat(2) with a valid directory descriptor and a NUL-terminated name; the result is checked.
    let fd = unsafe { libc::openat(dir, name.as_ptr(), libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC) };
    if fd < 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: `fd` was just returned by openat and nothing else owns it.
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

#[cfg(unix)]
fn stat_at(dir: RawFd, name: &CString) -> std::io::Result<libc::stat> {
    // SAFETY: an all-zero `stat` is a valid value for this plain C struct; the kernel overwrites it.
    let mut st: libc::stat = unsafe { std::mem::zeroed() };
    // SAFETY: fstatat(2) with a valid directory descriptor, a NUL-terminated name and a stat buffer we own.
    if unsafe { libc::fstatat(dir, name.as_ptr(), &mut st, libc::AT_SYMLINK_NOFOLLOW) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(st)
}

#[cfg(unix)]
/// The mode of a file that does not exist yet: 0666 minus the process umask (what `File::create` gives).
pub fn default_file_mode() -> u32 {
    0o666 & !crate::unixfd::umask()
}

#[cfg(unix)]
pub struct Root {
    fd: OwnedFd,
    shown: PathBuf,
}

#[cfg(unix)]
impl Root {
    /// Open the project directory itself (the operator's choice; a link to it is fine).
    pub fn open(dir: &Path) -> Result<Root> {
        let c = CString::new(dir.as_os_str().as_bytes()).map_err(|_| anyhow!("E_PATH: NUL in {}", dir.display()))?;
        // SAFETY: NUL-terminated path; the result is checked.
        let fd = unsafe { libc::open(c.as_ptr(), libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC) };
        ensure!(fd >= 0, "E_PATH: cannot open {}: {}", dir.display(), std::io::Error::last_os_error());
        // SAFETY: `fd` is a fresh descriptor that nothing else owns.
        Ok(Root { fd: unsafe { OwnedFd::from_raw_fd(fd) }, shown: dir.to_path_buf() })
    }

    /// The directory descriptor of `comps` below this root, no link followed; `create` makes missing directories.
    fn walk(&self, comps: &[CString], create: bool) -> Result<OwnedFd> {
        let mut cur = self.fd.try_clone().context("dup root descriptor")?;
        for name in comps {
            let next = match open_dir_at(cur.as_raw_fd(), name) {
                Ok(f) => f,
                Err(e) if create && e.kind() == std::io::ErrorKind::NotFound => {
                    // SAFETY: mkdirat(2) with a valid directory descriptor and a NUL-terminated name.
                    let rc = unsafe { libc::mkdirat(cur.as_raw_fd(), name.as_ptr(), 0o777) };
                    if rc != 0 && std::io::Error::last_os_error().kind() != std::io::ErrorKind::AlreadyExists {
                        bail!("E_PATH: cannot create {:?} in {}: {}", name, self.shown.display(), std::io::Error::last_os_error());
                    }
                    open_dir_at(cur.as_raw_fd(), name).map_err(|e| self.refused(name, e))?
                }
                Err(e) => return Err(self.refused(name, e)),
            };
            cur = next;
        }
        Ok(cur)
    }

    fn refused(&self, name: &CString, e: std::io::Error) -> anyhow::Error {
        anyhow!("E_PATH: {:?} below {} is not a plain directory (symlinks are refused): {e}", name, self.shown.display())
    }

    /// Split `rel` into its parent components and its final name.
    fn split(rel: &Path) -> Result<(Vec<CString>, CString)> {
        let mut c = components(rel)?;
        let name = c.pop().context("E_PATH: empty path")?;
        Ok((c, name))
    }

    /// A [`Root`] for the directory `rel` below this one (created when `create`), no link followed.
    pub fn sub(&self, rel: &Path, create: bool) -> Result<Root> {
        Ok(Root { fd: self.walk(&components(rel)?, create)?, shown: self.shown.join(rel) })
    }

    /// Names of the entries of the directory `rel` below this root (none when it is missing). The directory is reached
    /// without following links and listed through its own descriptor, so it is the inode that was verified.
    pub fn list(&self, rel: &Path) -> Result<Vec<String>> {
        let dir = match self.walk(&components(rel)?, false) {
            Ok(d) => d,
            Err(_) if !self.shown.join(rel).exists() => return Ok(vec![]),
            Err(e) => return Err(e),
        };
        use std::os::fd::AsFd;
        let mut v: Vec<String> = crate::unixfd::list_dir(dir.as_fd())?.into_iter().map(|n| n.to_string_lossy().into_owned()).collect();
        v.sort();
        Ok(v)
    }

    pub fn mkdir_all(&self, rel: &Path) -> Result<()> {
        self.walk(&components(rel)?, true).map(drop)
    }

    /// Create `rel` as a new regular file (`O_EXCL|O_NOFOLLOW`), making its parent directories.
    pub fn create_excl(&self, rel: &Path, mode: u32) -> Result<std::fs::File> {
        let (dirs, name) = Self::split(rel)?;
        let dfd = self.walk(&dirs, true)?;
        Self::create_in(&dfd, &name, mode).with_context(|| format!("creating {}", self.shown.join(rel).display()))
    }

    fn create_in(dfd: &OwnedFd, name: &CString, mode: u32) -> Result<std::fs::File> {
        // SAFETY: valid directory descriptor and NUL-terminated name; the result is checked.
        let fd = unsafe {
            libc::openat(
                dfd.as_raw_fd(),
                name.as_ptr(),
                libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW | libc::O_CLOEXEC,
                mode,
            )
        };
        ensure!(fd >= 0, "{}", std::io::Error::last_os_error());
        // SAFETY: `fd` is a fresh descriptor that nothing else owns.
        Ok(unsafe { std::fs::File::from_raw_fd(fd) })
    }

    /// Open (creating it if needed) a file used as a lock: `O_NOFOLLOW`, never truncated.
    pub fn open_lock(&self, rel: &Path) -> Result<std::fs::File> {
        let (dirs, name) = Self::split(rel)?;
        let dfd = self.walk(&dirs, true)?;
        // SAFETY: valid directory descriptor and NUL-terminated name; the result is checked.
        let fd = unsafe {
            libc::openat(dfd.as_raw_fd(), name.as_ptr(), libc::O_WRONLY | libc::O_CREAT | libc::O_NOFOLLOW | libc::O_CLOEXEC, 0o666)
        };
        ensure!(
            fd >= 0,
            "E_PATH: cannot open {} (symlinks are refused): {}",
            self.shown.join(rel).display(),
            std::io::Error::last_os_error()
        );
        // SAFETY: `fd` is a fresh descriptor that nothing else owns.
        Ok(unsafe { std::fs::File::from_raw_fd(fd) })
    }

    /// `renameat` within this root; both parents are walked without following links.
    pub fn rename(&self, from: &Path, to: &Path) -> Result<()> {
        let (fd_dirs, fname) = Self::split(from)?;
        let (td_dirs, tname) = Self::split(to)?;
        let (fd, td) = (self.walk(&fd_dirs, false)?, self.walk(&td_dirs, true)?);
        // SAFETY: valid directory descriptors and NUL-terminated names.
        let rc = unsafe { libc::renameat(fd.as_raw_fd(), fname.as_ptr(), td.as_raw_fd(), tname.as_ptr()) };
        ensure!(rc == 0, "E_PATH: placing {}: {}", self.shown.join(to).display(), std::io::Error::last_os_error());
        Ok(())
    }

    /// `(dev, ino)` of the entry `rel` itself (a link is not followed); `None` when it does not exist.
    pub fn ident(&self, rel: &Path) -> Result<Option<(u64, u64)>> {
        let (dirs, name) = Self::split(rel)?;
        let dfd = match self.walk(&dirs, false) {
            Ok(d) => d,
            Err(_) => return Ok(None),
        };
        match stat_at(dfd.as_raw_fd(), &name) {
            Ok(st) => Ok(Some(crate::unixfd::dev_ino(&st))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    pub fn remove_file(&self, rel: &Path) -> Result<()> {
        let (dirs, name) = Self::split(rel)?;
        let dfd = self.walk(&dirs, false)?;
        // SAFETY: valid directory descriptor and NUL-terminated name.
        let rc = unsafe { libc::unlinkat(dfd.as_raw_fd(), name.as_ptr(), 0) };
        ensure!(rc == 0, "E_PATH: removing {}: {}", self.shown.join(rel).display(), std::io::Error::last_os_error());
        Ok(())
    }

    /// Remove the empty directory `rel` below this root (never follows a link; a directory that is not empty is an error).
    pub fn remove_dir(&self, rel: &Path) -> Result<()> {
        let (dirs, name) = Self::split(rel)?;
        let dfd = self.walk(&dirs, false)?;
        // SAFETY: valid directory descriptor and NUL-terminated name.
        let rc = unsafe { libc::unlinkat(dfd.as_raw_fd(), name.as_ptr(), libc::AT_REMOVEDIR) };
        ensure!(rc == 0, "E_PATH: removing {}: {}", self.shown.join(rel).display(), std::io::Error::last_os_error());
        Ok(())
    }

    /// Read a regular file below this root (`O_NOFOLLOW`, size-capped). `None` when it does not exist.
    pub fn read(&self, rel: &Path, max: u64) -> Result<Option<Vec<u8>>> {
        let (dirs, name) = Self::split(rel)?;
        let dfd = match self.walk(&dirs, false) {
            Ok(d) => d,
            Err(_) if !self.shown.join(rel).exists() => return Ok(None),
            Err(e) => return Err(e),
        };
        // SAFETY: valid directory descriptor and NUL-terminated name; the result is checked.
        let fd =
            unsafe { libc::openat(dfd.as_raw_fd(), name.as_ptr(), libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC) };
        if fd < 0 {
            let e = std::io::Error::last_os_error();
            if e.kind() == std::io::ErrorKind::NotFound {
                return Ok(None);
            }
            bail!("E_PATH: cannot read {} (symlinks are refused): {e}", self.shown.join(rel).display());
        }
        // SAFETY: `fd` is a fresh descriptor that nothing else owns.
        let f = unsafe { std::fs::File::from_raw_fd(fd) };
        ensure!(f.metadata()?.is_file(), "E_PATH: {} is not a regular file", self.shown.join(rel).display());
        let mut buf = Vec::new();
        f.take(max + 1).read_to_end(&mut buf)?;
        ensure!(buf.len() as u64 <= max, "E_PATH: {} is larger than {max} bytes", self.shown.join(rel).display());
        Ok(Some(buf))
    }

    fn fsync_dir(dfd: &OwnedFd) {
        // SAFETY: fsync on a valid descriptor; failure is not fatal here.
        unsafe { libc::fsync(dfd.as_raw_fd()) };
    }

    /// Write `bytes` to `rel` atomically (see [`Root::write_atomic_from`]).
    pub fn write_atomic(&self, rel: &Path, bytes: &[u8], fault_point: bool) -> Result<()> {
        self.write_atomic_from(rel, &mut &bytes[..], fault_point)
    }

    /// Stream `src` into `rel` atomically: random `O_EXCL` temp file in the same directory with the target's current
    /// mode (or 0666 minus umask for a new file), fsync, `renameat`, directory fsync. An existing target that is not
    /// a regular file (a link, FIFO, directory) is refused. `fault_point` keeps the crash-test hook between the temp
    /// write and the rename.
    pub fn write_atomic_from(&self, rel: &Path, src: &mut dyn Read, fault_point: bool) -> Result<()> {
        self.write_atomic_with(rel, fault_point, Sync::Durable, &mut |f| {
            std::io::copy(&mut *src, f)?;
            Ok(())
        })
    }

    /// Like [`Root::write_atomic_from`] with a regular file as the source: on a filesystem that can share extents
    /// (reflink) the new file shares the source's data blocks instead of copying them; anywhere else it is a copy.
    /// Returns whether the data was cloned.
    pub fn write_atomic_clone(&self, rel: &Path, src: &mut std::fs::File) -> Result<bool> {
        let mut cloned = false;
        self.write_atomic_with(rel, false, Sync::Durable, &mut |f| {
            if try_reflink(f, src) {
                cloned = true;
            } else {
                std::io::copy(src, f)?;
            }
            Ok(())
        })?;
        Ok(cloned)
    }

    /// [`Root::write_atomic`] for a file that can be rebuilt (the stat index): renamed into place, never fsynced.
    pub fn write_atomic_volatile(&self, rel: &Path, bytes: &[u8]) -> Result<()> {
        self.write_atomic_with(rel, false, Sync::Never, &mut |f| {
            f.write_all(bytes)?;
            Ok(())
        })
    }

    fn write_atomic_with(
        &self,
        rel: &Path,
        fault_point: bool,
        sync: Sync,
        fill: &mut dyn FnMut(&mut std::fs::File) -> Result<()>,
    ) -> Result<()> {
        let (dirs, name) = Self::split(rel)?;
        let dfd = self.walk(&dirs, true)?;
        let shown = self.shown.join(rel);
        let mode = match stat_at(dfd.as_raw_fd(), &name) {
            Ok(st) => {
                ensure!(
                    st.st_mode & libc::S_IFMT == libc::S_IFREG,
                    "E_PATH: {} exists and is not a regular file (symlinks are refused)",
                    shown.display()
                );
                st.st_mode & 0o7777
            }
            Err(_) => default_file_mode() as libc::mode_t,
        };
        let mut rnd = [0u8; 8];
        crate::platform::fill_random(&mut rnd).context("E_INTERNAL: no random bytes")?;
        let tmp = cstr(std::ffi::OsStr::new(&format!(".tmp-{}", rnd.iter().map(|b| format!("{b:02x}")).collect::<String>())))?;
        let mut f = Self::create_in(&dfd, &tmp, 0o600).with_context(|| format!("staging {}", shown.display()))?;
        let defer = sync == Sync::Durable && crate::durable::active();
        let res = (|| -> Result<()> {
            fill(&mut f)?;
            f.flush()?;
            // SAFETY: fchmod on a descriptor we own.
            ensure!(unsafe { libc::fchmod(f.as_raw_fd(), mode) } == 0, "chmod {}: {}", shown.display(), std::io::Error::last_os_error());
            if sync == Sync::Durable && !defer {
                f.sync_all()?;
            }
            if fault_point && crate::lifecycle::fault("kill", "write") {
                // test hook: die between the temp write and the rename (MOSIO_FAULT=kill@write:n)
                // SAFETY: raise(2) on our own process.
                unsafe { libc::raise(libc::SIGKILL) };
            }
            // SAFETY: valid directory descriptor and NUL-terminated names.
            let rc = unsafe { libc::renameat(dfd.as_raw_fd(), tmp.as_ptr(), dfd.as_raw_fd(), name.as_ptr()) };
            ensure!(rc == 0, "writing {}: {}", shown.display(), std::io::Error::last_os_error());
            Ok(())
        })();
        if res.is_err() {
            // SAFETY: valid directory descriptor and NUL-terminated name; best-effort cleanup.
            unsafe { libc::unlinkat(dfd.as_raw_fd(), tmp.as_ptr(), 0) };
        } else if defer {
            #[cfg(all(test, unix))]
            crate::durable::event(format!("deferred {}", shown.display()));
            crate::durable::defer(crate::durable::Deferred { file: f, dir: dfd })?;
        } else if sync == Sync::Durable {
            #[cfg(all(test, unix))]
            crate::durable::event(format!("synced {}", shown.display()));
            Self::fsync_dir(&dfd);
        }
        res
    }
}

/// How hard an atomic write is pushed to the disk.
#[cfg(unix)]
#[derive(Clone, Copy, PartialEq, Eq)]
enum Sync {
    /// fsync the file and its directory: at once, or at the end of a [`crate::durable::batch`]
    Durable,
    /// not at all (a file that can be rebuilt)
    Never,
}

#[cfg(unix)]
/// `ioctl(FICLONE)`: make `dst` (empty) share `src`'s extents. False where the filesystem or the pair of files cannot.
fn try_reflink(dst: &std::fs::File, src: &std::fs::File) -> bool {
    #[cfg(target_os = "linux")]
    {
        const FICLONE: libc::c_ulong = 0x4004_9409;
        // SAFETY: both descriptors are open and owned by the caller; FICLONE takes the source descriptor as its argument.
        unsafe { libc::ioctl(dst.as_raw_fd(), FICLONE as _, src.as_raw_fd()) == 0 }
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (dst, src);
        false
    }
}

/// The operator's source path with its directory resolved once (`realpath`): system links such as `/home ->
/// /var/home` or macOS `/tmp -> /private/tmp` are fine. The final component is kept as named, so a source that is
/// itself a symlink is still refused by [`open_source`].
pub fn canonical_parent(path: &Path) -> Result<PathBuf> {
    let name = match path.components().next_back() {
        Some(Component::Normal(n)) => n.to_os_string(),
        _ => bail!("E_PATH: {} names no file", path.display()),
    };
    let parent = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let real = std::fs::canonicalize(parent).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            anyhow!("E_MEDIA_MISSING: {} not found", path.display())
        } else {
            anyhow!("E_PATH: cannot resolve the directory of {}: {e}", path.display())
        }
    })?;
    Ok(real.join(name))
}

#[cfg(unix)]
/// Open a file outside any project (an import source) for reading, following no symlink in ANY component: the path
/// is walked from `/` (or the working directory) one component at a time with `openat(O_NOFOLLOW)`, and the result
/// must be a regular file. Callers resolve the operator's directory once with [`canonical_parent`] first. The caller
/// reads the bytes from this descriptor only, so nothing can be swapped in between a check and the copy.
pub fn open_source(path: &Path) -> Result<std::fs::File> {
    let missing = || anyhow!("E_MEDIA_MISSING: {} not found", path.display());
    let refused = |what: &str, e: std::io::Error| {
        anyhow!("E_PATH: cannot open {} ({what}; symlinks are refused, resolve the path with realpath and retry): {e}", path.display())
    };
    let start = if path.is_absolute() { "/" } else { "." };
    let c = CString::new(start).expect("no NUL");
    // SAFETY: NUL-terminated path; the result is checked.
    let fd = unsafe { libc::open(c.as_ptr(), libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC) };
    ensure!(fd >= 0, "E_PATH: cannot open {start}: {}", std::io::Error::last_os_error());
    // SAFETY: `fd` is a fresh descriptor that nothing else owns.
    let mut cur = unsafe { OwnedFd::from_raw_fd(fd) };
    let comps: Vec<&std::ffi::OsStr> = path
        .components()
        .filter_map(|c| match c {
            Component::Normal(n) => Some(n),
            Component::ParentDir => Some(std::ffi::OsStr::new("..")),
            _ => None,
        })
        .collect();
    let (name, dirs) = comps.split_last().with_context(|| format!("E_PATH: {} names no file", path.display()))?;
    for d in dirs {
        cur = match open_dir_at(cur.as_raw_fd(), &cstr(d)?) {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(missing()),
            Err(e) => return Err(refused(&format!("{d:?} is not a plain directory"), e)),
        };
    }
    let n = cstr(name)?;
    // look before opening: a device or FIFO is refused without an open (which can have side effects)
    let st = match stat_at(cur.as_raw_fd(), &n) {
        Ok(st) => st,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(missing()),
        Err(e) => return Err(refused("cannot stat", e)),
    };
    ensure!(st.st_mode & libc::S_IFMT == libc::S_IFREG, "E_PATH: {} is not a regular file (symlinks are refused)", path.display());
    // O_NONBLOCK in case the entry was swapped for a FIFO since the stat: the open must not hang
    // SAFETY: valid directory descriptor and NUL-terminated name; the result is checked.
    let fd = unsafe { libc::openat(cur.as_raw_fd(), n.as_ptr(), libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC) };
    if fd < 0 {
        let e = std::io::Error::last_os_error();
        if e.kind() == std::io::ErrorKind::NotFound {
            return Err(missing());
        }
        return Err(refused("not a plain file", e));
    }
    // SAFETY: `fd` is a fresh descriptor that nothing else owns.
    let f = unsafe { std::fs::File::from_raw_fd(fd) };
    ensure!(f.metadata()?.is_file(), "E_PATH: {} is not a regular file", path.display());
    // reads from a regular file never block; clear the flag anyway so the descriptor behaves normally
    // SAFETY: fcntl on a descriptor we own.
    unsafe { libc::fcntl(f.as_raw_fd(), libc::F_SETFL, 0) };
    Ok(f)
}

#[cfg(unix)]
/// Open an existing file for reading without following a link in its last component.
pub fn open_nofollow(path: &Path) -> Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(path)
        .with_context(|| format!("E_PATH: cannot open {} (symlinks are refused)", path.display()))
}

#[cfg(test)]
#[cfg(unix)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("mosio-safefs-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        // the real path: on macOS the temp dir is under the /var -> /private/var link, which open_source refuses
        // like any other link (its callers canonicalise the operator's directory first)
        std::fs::canonicalize(&d).unwrap()
    }

    #[test]
    fn import_sources_follow_no_symlink_in_any_component() {
        let d = tmp("source");
        std::fs::create_dir_all(d.join("real")).unwrap();
        std::fs::write(d.join("real/a.mp4"), b"bytes").unwrap();
        std::os::unix::fs::symlink(d.join("real/a.mp4"), d.join("link.mp4")).unwrap();
        std::os::unix::fs::symlink(d.join("real"), d.join("dirlink")).unwrap();
        let mut s = String::new();
        open_source(&d.join("real/a.mp4")).unwrap().read_to_string(&mut s).unwrap();
        assert_eq!(s, "bytes");
        for bad in [d.join("link.mp4"), d.join("dirlink/a.mp4")] {
            let e = open_source(&bad).unwrap_err().to_string();
            assert!(e.starts_with("E_PATH") && e.contains("symlinks are refused"), "{e}");
        }
        assert!(open_source(&d.join("real/none.mp4")).unwrap_err().to_string().starts_with("E_MEDIA_MISSING"));
        assert!(open_source(&d.join("real")).unwrap_err().to_string().starts_with("E_PATH"));
        let fifo = CString::new(d.join("fifo").as_os_str().as_bytes()).unwrap();
        // SAFETY: mkfifo(3) with a NUL-terminated path.
        assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
        assert!(open_source(&d.join("fifo")).unwrap_err().to_string().contains("not a regular file"));
        // a missing directory on the way is a missing file, not a refused link
        assert!(open_source(&d.join("nodir/a.mp4")).unwrap_err().to_string().starts_with("E_MEDIA_MISSING"));
        // the operator's directory is resolved once (system links such as /home -> /var/home), the leaf never is
        let via = canonical_parent(&d.join("dirlink/a.mp4")).unwrap();
        assert_eq!(via, d.canonicalize().unwrap().join("real/a.mp4"));
        open_source(&via).unwrap();
        let leaf = canonical_parent(&d.join("link.mp4")).unwrap();
        assert!(open_source(&leaf).unwrap_err().to_string().starts_with("E_PATH"));
        assert!(canonical_parent(&d.join("gone/a.mp4")).unwrap_err().to_string().starts_with("E_MEDIA_MISSING"));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn plain_relative_rejects_escapes() {
        for bad in ["", "/etc/passwd", "../x", "a/../b", "./a", "a/./b"] {
            assert!(!plain_relative(Path::new(bad)), "{bad}");
        }
        assert!(plain_relative(Path::new("a/b/c.txt")));
    }

    #[test]
    fn write_replaces_a_planted_file_link_and_never_writes_through_it() {
        let d = tmp("filelink");
        let victim = d.join("victim.txt");
        std::fs::write(&victim, "precious").unwrap();
        std::fs::create_dir_all(d.join("p")).unwrap();
        std::os::unix::fs::symlink(&victim, d.join("p/last.json")).unwrap();
        let r = Root::open(&d.join("p")).unwrap();
        // the planted entry is not a regular file: refused, victim untouched
        assert!(r.write_atomic(Path::new("last.json"), b"x", false).is_err());
        assert_eq!(std::fs::read_to_string(&victim).unwrap(), "precious");
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn write_refuses_a_symlinked_directory_component() {
        let d = tmp("dirlink");
        std::fs::create_dir_all(d.join("p")).unwrap();
        std::fs::create_dir_all(d.join("outside")).unwrap();
        std::os::unix::fs::symlink(d.join("outside"), d.join("p/.mosio")).unwrap();
        let r = Root::open(&d.join("p")).unwrap();
        assert!(r.write_atomic(Path::new(".mosio/HEAD"), b"x", false).is_err());
        assert!(r.open_lock(Path::new(".mosio/lock")).is_err());
        assert!(r.mkdir_all(Path::new(".mosio/revs")).is_err());
        assert_eq!(std::fs::read_dir(d.join("outside")).unwrap().count(), 0);
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn write_creates_parents_keeps_mode_and_reads_back() {
        use std::os::unix::fs::PermissionsExt;
        let d = tmp("ok");
        let r = Root::open(&d).unwrap();
        r.write_atomic(Path::new("a/b/c.txt"), b"one", false).unwrap();
        std::fs::set_permissions(d.join("a/b/c.txt"), std::fs::Permissions::from_mode(0o640)).unwrap();
        r.write_atomic(Path::new("a/b/c.txt"), b"two", false).unwrap();
        assert_eq!(std::fs::read_to_string(d.join("a/b/c.txt")).unwrap(), "two");
        assert_eq!(std::fs::metadata(d.join("a/b/c.txt")).unwrap().permissions().mode() & 0o777, 0o640);
        assert_eq!(r.read(Path::new("a/b/c.txt"), 100).unwrap().as_deref(), Some(&b"two"[..]));
        assert!(r.read(Path::new("a/b/missing"), 100).unwrap().is_none());
        assert!(r.read(Path::new("a/b/c.txt"), 2).is_err());
        let leftovers = std::fs::read_dir(d.join("a/b")).unwrap().count();
        assert_eq!(leftovers, 1, "temp file left behind");
        std::fs::remove_dir_all(&d).ok();
    }
}
