//! Unix (Linux, macOS) side of `platform`.

use std::os::fd::AsRawFd;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::Command;

/// Nothing to set up: children are tied to mosio per spawn (`harden_command`).
pub fn init() {}

/// A process that outlives mosio (the render daemon): its own session, so a terminal's Ctrl-C or hangup does not reach
/// it, and no tie to mosio's life.
pub fn detach_command(cmd: &mut Command) -> &mut Command {
    // SAFETY: setsid is async-signal-safe; nothing is allocated between fork and exec.
    unsafe {
        cmd.pre_exec(|| {
            if libc::setsid() < 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    cmd
}

/// Own process group (a terminal Ctrl-C or a group kill reaches only mosio, which then cancels cleanly), and the child
/// dies with mosio even after mosio is SIGKILLed: Linux sets `PR_SET_PDEATHSIG = SIGKILL`; macOS, which has no such
/// signal, registers the child with the reaper (`reaper.rs`). Refuses to start if mosio is already gone.
pub fn harden_command(cmd: &mut Command) -> &mut Command {
    cmd.process_group(0);
    // SAFETY: getpid has no preconditions.
    let parent = unsafe { libc::getpid() };
    #[cfg(target_os = "macos")]
    let reaper = crate::reaper::fd();
    // SAFETY: only async-signal-safe calls (prctl or getpid+write, getppid) and no allocation between fork and exec.
    unsafe {
        cmd.pre_exec(move || {
            #[cfg(target_os = "linux")]
            if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL as libc::c_ulong) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            #[cfg(target_os = "macos")]
            if let Some(fd) = reaper {
                crate::reaper::register(fd);
            }
            if libc::getppid() != parent {
                return Err(std::io::Error::from_raw_os_error(libc::ESRCH));
            }
            Ok(())
        });
    }
    cmd
}

/// Take an exclusive non-blocking `flock` on `f` (released when the last descriptor of the open file closes).
pub fn try_lock_exclusive(f: &std::fs::File) -> bool {
    // SAFETY: flock on a descriptor we own.
    unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) == 0 }
}

/// Take an exclusive `flock` on `f`, waiting for it.
pub fn lock_exclusive(f: &std::fs::File) -> std::io::Result<()> {
    // SAFETY: flock on a descriptor we own.
    if unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

/// Read exactly `buf.len()` bytes at `offset` without moving the file position.
pub fn read_exact_at(f: &std::fs::File, buf: &mut [u8], offset: u64) -> std::io::Result<()> {
    std::os::unix::fs::FileExt::read_exact_at(f, buf, offset)
}

/// Device, inode, size, mtime, ctime and link count of `m`.
/// (device, inode) of an open file: the identity `safefs::Root::ident` reports for a path.
pub fn file_id(f: &std::fs::File) -> std::io::Result<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    let m = f.metadata()?;
    Ok((m.dev(), m.ino()))
}

/// Hard links of the file at `path` itself (a final symlink is not followed).
pub fn path_link_count(path: &std::path::Path) -> std::io::Result<u64> {
    use std::os::unix::fs::MetadataExt;
    Ok(std::fs::symlink_metadata(path)?.nlink())
}

/// Set the modification time of the file at `path` (the file's own permission bits do not matter).
pub fn set_mtime(path: &std::path::Path, t: std::time::SystemTime) -> std::io::Result<()> {
    std::fs::File::open(path)?.set_modified(t)
}

/// `std::fs::canonicalize`.
pub fn canonicalize(p: &Path) -> std::io::Result<std::path::PathBuf> {
    std::fs::canonicalize(p)
}

/// Make a rename or a new entry in `dir` durable (fsync of the directory).
pub fn sync_dir(dir: &Path) -> std::io::Result<()> {
    std::fs::File::open(dir)?.sync_all()
}

pub fn stamp(m: &std::fs::Metadata) -> super::FileStamp {
    use std::os::unix::fs::MetadataExt;
    let ns = |s: i64, n: i64| s as i128 * 1_000_000_000 + n as i128;
    super::FileStamp {
        dev: m.dev(),
        ino: m.ino(),
        size: m.size(),
        mtime_ns: ns(m.mtime(), m.mtime_nsec()),
        ctime_ns: ns(m.ctime(), m.ctime_nsec()),
        nlink: m.nlink(),
    }
}

/// Whether group or other users may read or write the file (`mode & 0o077`).
pub fn readable_by_others(m: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    m.permissions().mode() & 0o077 != 0
}

/// Whether `dir/name` is a file with an execute bit (a command `PATH` would find).
pub fn is_executable_in(dir: &Path, name: &str) -> bool {
    use std::os::unix::fs::PermissionsExt;
    dir.join(name).metadata().is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// Set the permission bits of `path` (best effort).
pub fn set_mode(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode));
}

/// Replace this process with `cmd` (`execvp`). Returns only on failure.
pub fn exec_replace(cmd: &mut Command) -> std::io::Error {
    cmd.exec()
}

/// A symbolic link at `link` pointing to the directory `target`.
pub fn symlink_dir(target: &Path, link: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}

/// Running as root (Chromium refuses its sandbox there).
pub fn is_superuser() -> bool {
    // SAFETY: geteuid has no preconditions.
    unsafe { libc::geteuid() == 0 }
}

/// Whether `m` belongs to the user running mosio.
pub fn owned_by_current_user(m: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    // SAFETY: getuid has no preconditions.
    m.uid() == unsafe { libc::getuid() }
}

/// Whether a process with this pid exists (in our PID namespace).
pub fn pid_alive(pid: u32) -> bool {
    if cfg!(target_os = "linux") {
        return Path::new(&format!("/proc/{pid}")).exists();
    }
    // SAFETY: kill with signal 0 only checks for existence and permission.
    let r = unsafe { libc::kill(pid as libc::pid_t, 0) };
    r == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

/// Kill the process `pid` outright (SIGKILL). The caller makes sure the pid is still its own child.
pub fn kill_pid(pid: u32) {
    // SAFETY: kill(2) with a plain pid and signal number.
    unsafe { libc::kill(pid as libc::pid_t, libc::SIGKILL) };
}

/// Kill the process group of `pid`, a child started with [`harden_command`] (so the group is its own). The caller makes
/// sure the pid is still its own child.
pub fn kill_group(pid: u32) {
    // SAFETY: kill(2) with a negated pid signals that process group.
    unsafe { libc::kill(-(pid as libc::pid_t), libc::SIGKILL) };
}

/// Fill `buf` from the kernel's random source.
pub fn fill_random(buf: &mut [u8]) -> std::io::Result<()> {
    use std::io::Read;
    std::fs::File::open("/dev/urandom")?.read_exact(buf)
}
