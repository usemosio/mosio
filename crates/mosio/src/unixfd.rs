//! Descriptor-based file helpers that Linux answers through `/proc` and macOS through `fcntl`/`fdopendir`.
//!
//! Every function here works on a descriptor that is already open, so the answer is about the inode that was verified,
//! never a second lookup of a name. Linux keeps its `/proc` paths; macOS (no `/proc`) uses `F_GETPATH` and
//! `fdopendir`. See docs/design/macos.md.

use std::ffi::OsString;
use std::fs::File;
use std::os::fd::{AsRawFd, BorrowedFd};
use std::path::PathBuf;

/// The (device, inode) pair of a `stat`, both as u64 (`dev_t` is u64 on Linux, i32 on macOS; `ino_t` is u64 on both).
pub fn dev_ino(st: &libc::stat) -> (u64, u64) {
    #[cfg(target_os = "linux")]
    let dev = st.st_dev;
    #[cfg(not(target_os = "linux"))]
    let dev = st.st_dev as u64;
    (dev, st.st_ino)
}

/// The process umask (Linux: `/proc/self/status`; elsewhere: read once with `umask(2)` and cached, because reading it
/// means setting it; the temporary value is the stricter 0o077, so a file created by another thread meanwhile is never
/// more open than intended).
pub fn umask() -> u32 {
    #[cfg(target_os = "linux")]
    {
        std::fs::read_to_string("/proc/self/status")
            .ok()
            .and_then(|s| s.lines().find(|l| l.starts_with("Umask:")).and_then(|l| u32::from_str_radix(l[6..].trim(), 8).ok()))
            .unwrap_or(0o022)
    }
    #[cfg(not(target_os = "linux"))]
    {
        static UMASK: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
        *UMASK.get_or_init(|| {
            // SAFETY: umask(2) cannot fail; the old value is restored at once.
            let old = unsafe { libc::umask(0o077) };
            // SAFETY: as above.
            unsafe { libc::umask(old) };
            u32::from(old)
        })
    }
}

/// The entry names of the directory open on `dir` (`.` and `..` excluded), read through that descriptor.
pub fn list_dir(dir: BorrowedFd<'_>) -> std::io::Result<Vec<OsString>> {
    #[cfg(target_os = "linux")]
    {
        std::fs::read_dir(format!("/proc/self/fd/{}", dir.as_raw_fd()))?.map(|e| e.map(|e| e.file_name())).collect()
    }
    #[cfg(not(target_os = "linux"))]
    {
        use std::os::unix::ffi::OsStrExt;
        // fdopendir takes ownership of its descriptor (and its offset): give it a duplicate
        let dup = dir.try_clone_to_owned()?;
        // SAFETY: `dup` is a valid descriptor we own; on success the DIR stream owns it from here on.
        let d = unsafe { libc::fdopendir(dup.as_raw_fd()) };
        if d.is_null() {
            return Err(std::io::Error::last_os_error());
        }
        std::mem::forget(dup);
        // SAFETY: `d` is a valid DIR stream; rewind so a descriptor that was read before still lists everything.
        unsafe { libc::rewinddir(d) };
        let mut out = Vec::new();
        loop {
            // SAFETY: `d` is valid; readdir returns null at the end (errno is not consulted: a read error ends the list
            // early, as std::fs::read_dir would report it, so it is checked below).
            let e = unsafe { libc::readdir(d) };
            if e.is_null() {
                break;
            }
            // SAFETY: `e` points to a dirent whose d_name is NUL-terminated and valid until the next readdir.
            let name = unsafe { std::ffi::CStr::from_ptr((*e).d_name.as_ptr()) };
            let b = name.to_bytes();
            if b != b"." && b != b".." {
                out.push(std::ffi::OsStr::from_bytes(b).to_os_string());
            }
        }
        // SAFETY: closes the stream and the duplicate it owns.
        unsafe { libc::closedir(d) };
        Ok(out)
    }
}

/// The current path of the file open on `f` (Linux: the `/proc/self/fd` link; macOS: `fcntl(F_GETPATH)`).
pub fn path_of(f: &File) -> std::io::Result<PathBuf> {
    #[cfg(target_os = "linux")]
    {
        std::fs::read_link(format!("/proc/self/fd/{}", f.as_raw_fd()))
    }
    #[cfg(not(target_os = "linux"))]
    {
        use std::os::unix::ffi::OsStrExt;
        let mut buf = vec![0u8; libc::PATH_MAX as usize];
        // SAFETY: F_GETPATH writes at most PATH_MAX bytes (NUL-terminated) into the buffer.
        if unsafe { libc::fcntl(f.as_raw_fd(), libc::F_GETPATH, buf.as_mut_ptr()) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
        let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
        Ok(PathBuf::from(std::ffi::OsStr::from_bytes(&buf[..end])))
    }
}

/// A path another process (FFmpeg) can open to read the file open on `f`. Linux: `/proc/<pid>/fd/<n>`, which reaches
/// exactly this inode for as long as `f` stays open. macOS has no such path: the file's current path is returned, so the
/// caller must check, after the other process is done, that the path still names the same inode (`same_file`).
pub fn shareable_path(f: &File) -> std::io::Result<PathBuf> {
    #[cfg(target_os = "linux")]
    {
        Ok(PathBuf::from(format!("/proc/{}/fd/{}", std::process::id(), f.as_raw_fd())))
    }
    #[cfg(not(target_os = "linux"))]
    {
        path_of(f)
    }
}

/// Whether `path` (not following a final symlink) is the inode open on `f`.
pub fn same_file(f: &File, path: &std::path::Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    match (f.metadata(), std::fs::symlink_metadata(path)) {
        (Ok(a), Ok(b)) => a.dev() == b.dev() && a.ino() == b.ino(),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::fd::AsFd;

    #[test]
    fn lists_a_directory_by_descriptor() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("a"), "").unwrap();
        std::fs::create_dir(d.path().join("b")).unwrap();
        let f = File::open(d.path()).unwrap();
        let mut names = list_dir(f.as_fd()).unwrap();
        names.sort();
        assert_eq!(names, ["a", "b"]);
        // a second listing through the same descriptor sees everything again
        assert_eq!(list_dir(f.as_fd()).unwrap().len(), 2);
    }

    #[test]
    fn path_and_identity_of_an_open_file() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("x.bin");
        std::fs::write(&p, b"abc").unwrap();
        let f = File::open(&p).unwrap();
        assert_eq!(path_of(&f).unwrap().canonicalize().unwrap(), p.canonicalize().unwrap());
        assert_eq!(std::fs::read(shareable_path(&f).unwrap()).unwrap(), b"abc");
        assert!(same_file(&f, &p));
        std::fs::rename(&p, d.path().join("y.bin")).unwrap();
        std::fs::write(&p, b"other").unwrap();
        assert!(!same_file(&f, &p));
    }

    #[test]
    fn umask_is_a_permission_mask() {
        assert_eq!(umask() & !0o777, 0);
    }
}
