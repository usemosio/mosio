//! The few operating-system primitives the rest of the crate needs, one implementation per OS family. Everything
//! here is small on purpose: callers keep their logic, this module only answers "how does this OS do X".
//!
//! - `init` runs once in `main` before any child is spawned (Windows: the process-wide kill-on-close job).
//! - `harden_command` is the OS half of `lifecycle::harden` (own process group, die with mosio).
//! - `try_lock_exclusive` is a non-blocking exclusive lock held for the life of the file handle.
//! - `is_superuser`, `owned_by_current_user`, `pid_alive` answer the questions temp-dir hygiene asks.
//! - `fill_random` reads the OS random source.
//! - `macos_power` keeps a Mac awake during a render (`caffeinate`) and reports Low Power Mode / battery.
//! - `lock_exclusive` (blocking), `read_exact_at` (positional read) and `stamp` (a file's identity and times, as the
//!   revision index and the blob store compare them) cover what `flock`, `FileExt` and `MetadataExt` gave on Unix.
//!
//! Unix behaviour is unchanged by this module; see docs/design/windows.md for the Windows mapping of each item.

#[cfg(any(windows, test))]
pub mod cmdline;
pub mod macos_power;
#[cfg(unix)]
mod unix;
#[cfg(unix)]
pub use unix::*;
#[cfg(windows)]
pub mod windows;
#[cfg(windows)]
pub use self::windows::{
    canonicalize, detach_command, exec_replace, file_id, fill_random, harden_command, init, is_executable_in, is_superuser, kill_pid,
    lock_exclusive, owned_by_current_user, path_link_count, pid_alive, read_exact_at, readable_by_others, set_mode, set_mtime, stamp,
    symlink_dir, sync_dir, try_lock_exclusive,
};

/// Windows: only the process itself; what it started ends with mosio's kill-on-close job.
#[cfg(windows)]
pub use self::windows::kill_pid as kill_group;

/// What the revision index and the blob store compare to tell whether a file changed or was replaced.
/// Windows has no inode or change time: `dev`/`ino` are 0, `ctime_ns` repeats `mtime_ns`, `nlink` is 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileStamp {
    pub dev: u64,
    pub ino: u64,
    pub size: u64,
    pub mtime_ns: i128,
    pub ctime_ns: i128,
    pub nlink: u64,
}

/// The user's home directory: `$HOME` when it is set (Unix, Git Bash, tests), else the OS's own answer
/// (`%USERPROFILE%` / the profile folder on Windows, where a PowerShell or cmd session has no `HOME`).
pub(crate) fn user_home() -> Option<std::path::PathBuf> {
    std::env::var_os("HOME").filter(|h| !h.is_empty()).map(std::path::PathBuf::from).or_else(std::env::home_dir)
}

/// `canonicalize` on Windows answers a verbatim path (`\\?\C:\...`). Written into an agent's config or shown to a
/// person, the plain drive path is what tools (cmd.exe, launchers) understand: drop the prefix when what follows is
/// an ordinary drive path. UNC (`\\?\UNC\...`) and anything else is kept as it is.
pub(crate) fn plain_path(p: std::path::PathBuf) -> std::path::PathBuf {
    let Some(s) = p.to_str() else { return p };
    match s.strip_prefix(r"\\?\") {
        Some(rest)
            if rest.len() >= 3 && rest.as_bytes()[0].is_ascii_alphabetic() && rest.as_bytes()[1..3] == *b":\\" && rest.len() < 260 =>
        {
            std::path::PathBuf::from(rest)
        }
        _ => p,
    }
}

#[cfg(test)]
mod plain_path_tests {
    use super::plain_path;
    use std::path::PathBuf;
    #[test]
    fn verbatim_drive_paths_lose_the_prefix() {
        assert_eq!(plain_path(PathBuf::from(r"\\?\C:\npm\mosio.exe")), PathBuf::from(r"C:\npm\mosio.exe"));
        assert_eq!(plain_path(PathBuf::from(r"\\?\UNC\srv\share\m.exe")), PathBuf::from(r"\\?\UNC\srv\share\m.exe"));
        assert_eq!(plain_path(PathBuf::from("/usr/bin/mosio")), PathBuf::from("/usr/bin/mosio"));
    }
}
