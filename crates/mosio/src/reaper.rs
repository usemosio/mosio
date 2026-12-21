//! Children die with mosio where there is no `PR_SET_PDEATHSIG` (macOS).
//!
//! One small `/bin/sh` process per mosio process (started on first use, in its own process group so a terminal Ctrl-C
//! does not reach it) reads the read end of a pipe whose write end only mosio holds (close-on-exec, so no child keeps
//! it). Every hardened child writes its pid into that pipe between fork and exec (`register`, async-signal-safe); the
//! child is the leader of its own process group, so the pid is also the group id. The reaper notes each pid with its
//! start time. When mosio exits for any reason, SIGKILL included, the kernel closes the write end, the reaper reads
//! EOF and SIGKILLs every recorded group whose leader still has the start time it had when it registered (a pid that
//! was reused by an unrelated process is left alone). Groups that already ended are skipped.

use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::process::{Command, Stdio};
use std::sync::OnceLock;

/// Collect `pid start-time` pairs until EOF, then kill each group whose leader is still the same process.
const SCRIPT: &str = r#"trap '' INT HUP TERM
list=
while read -r p; do
  case $p in *[!0-9]*|'') continue;; esac
  s=$(ps -o lstart= -p "$p" 2>/dev/null) || continue
  list="$list$p|$s
"
done
printf '%s' "$list" | while IFS='|' read -r p s; do
  [ -n "$p" ] || continue
  [ "$(ps -o lstart= -p "$p" 2>/dev/null)" = "$s" ] && kill -9 -"$p" 2>/dev/null
done
exit 0
"#;

static PIPE: OnceLock<Option<OwnedFd>> = OnceLock::new();

/// The write end of the reaper's pipe, starting the reaper on first use. `None` if it could not be started (the
/// children then still end with their pipes, as before; nothing else depends on it).
pub fn fd() -> Option<RawFd> {
    PIPE.get_or_init(|| start().ok()).as_ref().map(|f| f.as_raw_fd())
}

fn start() -> std::io::Result<OwnedFd> {
    use std::os::unix::process::CommandExt;
    let (r, w) = std::io::pipe()?;
    // std's pipe ends are close-on-exec: the reaper gets `r` as its stdin (dup2 clears the flag on the copy) and
    // never inherits `w`; no other child inherits either
    let mut child = Command::new("/bin/sh")
        .args(["-c", SCRIPT])
        .stdin(Stdio::from(r))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()?;
    // it outlives everything mosio starts; reap it on a thread so it never lingers as a zombie of a long-lived mosio
    std::thread::spawn(move || child.wait());
    Ok(high(OwnedFd::from(w)))
}

/// Children map their own descriptors onto low numbers before `register` runs (Chromium gets its DevTools pipe on
/// fds 3 and 4): the write end must never be one of those, or the pid would be written into the child's pipe. Move it
/// above [`MIN_FD`] (close-on-exec kept); if that fails, keep it where it is.
fn high(fd: OwnedFd) -> OwnedFd {
    // SAFETY: F_DUPFD_CLOEXEC on a descriptor we own; the new one is owned below.
    let n = unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_DUPFD_CLOEXEC, MIN_FD) };
    if n < 0 {
        return fd;
    }
    // SAFETY: n was just returned by fcntl and nothing else owns it.
    unsafe { OwnedFd::from_raw_fd(n) }
}

const MIN_FD: RawFd = 256;

/// Called between fork and exec in a hardened child: write this process's pid, as one decimal line, to `fd`.
/// Only async-signal-safe calls (getpid, write); no allocation. A short pipe write (< PIPE_BUF) is atomic.
pub fn register(fd: RawFd) {
    // SAFETY: getpid has no preconditions.
    let mut pid = unsafe { libc::getpid() } as u32;
    let mut buf = [0u8; 12];
    let mut i = buf.len() - 1;
    buf[i] = b'\n';
    loop {
        i -= 1;
        buf[i] = b'0' + (pid % 10) as u8;
        pid /= 10;
        if pid == 0 {
            break;
        }
    }
    // SAFETY: writes initialised bytes of a stack buffer to a descriptor the parent keeps open; a failure is ignored
    // (the child still runs, it is only not covered by the reaper).
    unsafe { libc::write(fd, buf[i..].as_ptr().cast(), buf.len() - i) };
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn kills_registered_groups_when_the_pipe_closes() {
        let (r, mut w) = std::io::pipe().unwrap();
        let mut reaper = Command::new("/bin/sh").args(["-c", SCRIPT]).stdin(Stdio::from(r)).spawn().unwrap();
        use std::os::unix::process::CommandExt;
        let mut victim = Command::new("sleep").arg("60").process_group(0).spawn().unwrap();
        writeln!(w, "{}", victim.id()).unwrap();
        writeln!(w, "not-a-pid").unwrap();
        // let the reaper note the start time before the pipe closes
        std::thread::sleep(std::time::Duration::from_millis(500));
        drop(w);
        assert!(reaper.wait().unwrap().success());
        use std::os::unix::process::ExitStatusExt;
        assert_eq!(victim.wait().unwrap().signal(), Some(libc::SIGKILL));
    }

    #[test]
    fn the_write_end_is_never_a_low_descriptor() {
        // a child's own fds 3/4 (Chromium's DevTools pipe) must not be the descriptor register writes to
        assert!(fd().is_some_and(|f| f >= MIN_FD), "{:?}", fd());
    }

    #[test]
    fn register_writes_a_decimal_pid_line() {
        let (mut r, w) = std::io::pipe().unwrap();
        register(w.as_raw_fd());
        drop(w);
        let mut s = String::new();
        std::io::Read::read_to_string(&mut r, &mut s).unwrap();
        assert_eq!(s, format!("{}\n", std::process::id()));
    }
}
