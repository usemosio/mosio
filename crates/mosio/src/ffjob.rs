//! FFmpeg/ffprobe children for native media, on top of the Core's process lifecycle (`lifecycle.rs`).
//!
//! Every child is hardened (`PR_SET_PDEATHSIG`, killed if mosio dies), has a deadline, has its stderr drained into a
//! bounded ring buffer (a chatty or damaged stream can never block on a full pipe), is killed on cancel, and runs with
//! an address-space limit. Untrusted media inputs are opened only through the local-file protocol and an allowlist of
//! demuxers, so a playlist renamed `.mp4` cannot make FFmpeg open other files or URLs.
//!
//! Network isolation of the children (namespaces, seccomp) is not done here: that belongs to the service sandbox.

use crate::lifecycle;
use crate::lifecycle::LockRecover;
use anyhow::{Context, Result, anyhow, bail, ensure};
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read};
use std::process::{Child, ChildStderr, ChildStdout, Command, ExitStatus, Output, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Demuxers allowed for user media (probe, decode, proxy, verify). Anything else is `E_MEDIA_UNSUPPORTED`.
pub const FORMATS: &str = "mov,mp4,m4a,3gp,3g2,mj2,matroska,webm,image2,png_pipe,jpeg_pipe,webp_pipe,wav,mp3,aac,flac,ogg";

/// Text playlists and manifests: FFmpeg demuxers that open other files or URLs (HLS, PLS, DASH, ffconcat, SMIL).
const PLAYLISTS: [&str; 6] = ["#EXTM3U", "[playlist]", "<?xml", "<MPD", "ffconcat", "<smil"];

/// True when the first bytes of `input` are a text playlist or manifest.
pub fn is_playlist(input: &std::path::Path) -> bool {
    let mut head = [0u8; 64];
    let n = std::fs::File::open(input).and_then(|mut f| f.read(&mut head)).unwrap_or(0);
    let text = String::from_utf8_lossy(&head[..n]);
    let t = text.trim_start_matches('\u{feff}').trim_start();
    PLAYLISTS.iter().any(|p| t.get(..p.len()).is_some_and(|h| h.eq_ignore_ascii_case(p)))
}

/// Input options for untrusted media, after a gate: the file must not be a text playlist or manifest
/// (checked on its first bytes before any FFmpeg process opens it), then FFmpeg may use only the local-file protocol
/// and the allowlisted demuxers.
pub fn untrusted_input(input: &std::path::Path) -> Result<[&'static str; 4]> {
    ensure!(
        !is_playlist(input),
        "E_MEDIA_UNSUPPORTED: {} is a playlist or manifest, not a media file (it would make FFmpeg open other files or URLs)",
        input.display()
    );
    Ok(["-protocol_whitelist", "file", "-format_whitelist", FORMATS])
}

/// Address-space limit per media child (decoders of 4K content stay far below this).
#[cfg(target_os = "linux")]
pub const MEM_LIMIT: u64 = 4 << 30;

/// Deadline for a job over `media_s` seconds of media: `base` plus `per_s` per second of media.
pub fn deadline(base_s: u64, per_s: f64, media_s: f64) -> Duration {
    Duration::from_secs(base_s) + Duration::from_secs_f64((per_s * media_s.max(0.0)).min(6.0 * 3600.0))
}

/// Harden + resource limits. Must be called on the thread that will own (and drop) the child. The address-space
/// limit is Linux-only: macOS does not enforce `RLIMIT_AS` (deadlines and cancellation still apply there).
pub fn prepare(cmd: &mut Command) -> &mut Command {
    lifecycle::harden(cmd);
    #[cfg(target_os = "linux")]
    // SAFETY: setrlimit is async-signal-safe.
    unsafe {
        use std::os::unix::process::CommandExt;
        cmd.pre_exec(|| {
            let lim = libc::rlimit { rlim_cur: MEM_LIMIT, rlim_max: MEM_LIMIT };
            if libc::setrlimit(libc::RLIMIT_AS, &lim) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    cmd
}

/// Keeps the last `cap` stderr lines.
#[derive(Clone, Default)]
pub struct StderrRing(Arc<Mutex<VecDeque<String>>>);

impl StderrRing {
    pub fn drain(stderr: ChildStderr, cap: usize, on_line: impl Fn(&str) + Send + 'static) -> StderrRing {
        let ring = StderrRing::default();
        let r = ring.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                on_line(&line);
                let mut q = r.0.lock_or_recover();
                if q.len() == cap {
                    q.pop_front();
                }
                q.push_back(line);
            }
        });
        ring
    }
    pub fn text(&self) -> String {
        self.0.lock_or_recover().iter().cloned().collect::<Vec<_>>().join(" | ")
    }
}

/// Error code for an FFmpeg failure message (allowlist rejections are "unsupported", not "corrupt").
pub fn classify(stderr: &str) -> &'static str {
    if stderr.contains("not on whitelist") || stderr.contains("Protocol not found") { "E_MEDIA_UNSUPPORTED" } else { "E_MEDIA_CORRUPT" }
}

/// `classify`, plus the playlist sniff (a file that changed into a playlist after the gate is still unsupported).
pub fn classify_input(stderr: &str, input: &std::path::Path) -> &'static str {
    let code = classify(stderr);
    if code == "E_MEDIA_CORRUPT" && is_playlist(input) { "E_MEDIA_UNSUPPORTED" } else { code }
}

/// Run to completion with drained pipes, cancel and deadline. `Ok(output)` even on a non-zero exit (callers map it).
pub fn run(cmd: &mut Command, what: &str, limit: Duration) -> Result<Output> {
    let (status, stdout, stderr) = run_with(cmd, what, limit, |mut so| {
        let mut b = Vec::new();
        let _ = so.read_to_end(&mut b);
        b
    })?;
    Ok(Output { status, stdout, stderr })
}

/// [`run`] with the child's stdout handed to `consume` on its own thread, so a caller can stream a large output
/// (for example decoded PCM) instead of holding all of it. `consume` must read until EOF or the child may block.
pub fn run_with<T: Send + 'static>(
    cmd: &mut Command,
    what: &str,
    limit: Duration,
    consume: impl FnOnce(ChildStdout) -> T + Send + 'static,
) -> Result<(ExitStatus, T, Vec<u8>)> {
    let mut child = prepare(cmd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("E_FFMPEG_MISSING: spawning {what}"))?;
    let so = child.stdout.take().context("stdout")?;
    let mut se = child.stderr.take().context("stderr")?;
    let ho = std::thread::spawn(move || consume(so));
    let he = std::thread::spawn(move || {
        // bounded: keep the first 64 KiB of stderr, discard the rest (still drained)
        let mut b = Vec::new();
        let mut buf = [0u8; 8192];
        loop {
            match se.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if b.len() < 65536 {
                        b.extend_from_slice(&buf[..n.min(65536 - b.len())]);
                    }
                }
            }
        }
        b
    });
    let t0 = Instant::now();
    let status = loop {
        if let Some(st) = child.try_wait()? {
            break st;
        }
        if lifecycle::global().is_cancelled() {
            kill(&mut child);
            let _ = (ho.join(), he.join());
            bail!("E_CANCELLED: cancelled while running {what}");
        }
        if t0.elapsed() > limit {
            kill(&mut child);
            let _ = (ho.join(), he.join());
            bail!("E_MEDIA_TIMEOUT: {what} exceeded its {} s deadline", limit.as_secs());
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    let stdout = ho.join().map_err(|_| anyhow!("E_PANIC: {what} stdout reader"))?;
    let stderr = he.join().map_err(|_| anyhow!("E_PANIC: {what} stderr reader"))?;
    Ok((status, stdout, stderr))
}

fn kill(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

/// For streaming children (decoders, caption renderers): kills the child when the global cancel token is set or
/// when it makes no progress for `stall`. `tick()` marks progress. A consumer that reads the child's output in
/// frames brackets each read with `resume()` / `pause()`: time spent elsewhere (waiting for another producer, a full
/// queue) is not the child's stall, and a child that is blocked writing to a pipe nobody reads is not stuck. The owner calls `disarm()` before it reaps the
/// child: the kill and the disarm take the same lock, so the watchdog can never signal a pid that has been
/// reaped (and possibly reused). Dropping the watchdog also disarms it.
pub struct Watchdog {
    stop: Arc<AtomicBool>,
    last: Arc<AtomicU64>,
    paused: Arc<AtomicBool>,
    t0: Instant,
    pub fired: Arc<Mutex<Option<&'static str>>>,
}

impl Watchdog {
    pub fn start(pid: u32, stall: Duration) -> Watchdog {
        let stop = Arc::new(AtomicBool::new(false));
        let last = Arc::new(AtomicU64::new(0));
        let fired = Arc::new(Mutex::new(None));
        let t0 = Instant::now();
        let paused = Arc::new(AtomicBool::new(false));
        let (s, l, f, pz) = (stop.clone(), last.clone(), fired.clone(), paused.clone());
        std::thread::spawn(move || {
            while !s.load(Ordering::SeqCst) {
                // `tick` can land between the two reads: saturate instead of wrapping into a false timeout
                let idle = (t0.elapsed().as_millis() as u64).saturating_sub(l.load(Ordering::SeqCst));
                let why = if lifecycle::global().is_cancelled() {
                    Some("E_CANCELLED")
                } else if idle > stall.as_millis() as u64 && !pz.load(Ordering::SeqCst) {
                    Some("E_MEDIA_TIMEOUT")
                } else {
                    None
                };
                if let Some(w) = why {
                    let mut g = f.lock_or_recover();
                    if s.load(Ordering::SeqCst) {
                        return; // disarmed: the owner may already have reaped the child
                    }
                    *g = Some(w);
                    // our own child, killed by pid while holding the disarm lock: the owner reaps it only after
                    // `disarm`, which waits for this lock, so the pid is still ours.
                    crate::platform::kill_pid(pid);
                    return;
                }
                std::thread::sleep(lifecycle::POLL);
            }
        });
        Watchdog { stop, last, paused, t0, fired }
    }
    pub fn tick(&self) {
        self.last.store(self.t0.elapsed().as_millis() as u64, Ordering::SeqCst);
    }
    /// The consumer stops waiting on the child: its idle time does not count until `resume()`.
    pub fn pause(&self) {
        self.paused.store(true, Ordering::SeqCst);
    }
    /// The consumer starts waiting on the child: the idle clock restarts now.
    pub fn resume(&self) {
        self.tick();
        self.paused.store(false, Ordering::SeqCst);
    }
    /// The reason the watchdog killed the child, if it did.
    pub fn fired(&self) -> Option<&'static str> {
        *self.fired.lock_or_recover()
    }
    /// Stop the watchdog; after this returns it will not signal the child. Call before reaping it.
    pub fn disarm(&self) {
        let _g = self.fired.lock_or_recover();
        self.stop.store(true, Ordering::SeqCst);
    }
}

impl Drop for Watchdog {
    fn drop(&mut self) {
        self.disarm();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deadline_scales_with_media_and_is_capped() {
        assert_eq!(deadline(60, 2.0, 0.0), Duration::from_secs(60));
        assert_eq!(deadline(60, 2.0, 30.0), Duration::from_secs(120));
        assert!(deadline(60, 2.0, 1e9) <= Duration::from_secs(60 + 6 * 3600));
    }

    #[test]
    fn whitelist_rejections_are_unsupported() {
        assert_eq!(classify("Format hls not on whitelist 'mov,mp4'"), "E_MEDIA_UNSUPPORTED");
        assert_eq!(classify("Invalid data found when processing input"), "E_MEDIA_CORRUPT");
        let d = std::env::temp_dir().join(format!("mosio-ffjob-test-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let (pl, junk) = (d.join("evil.mp4"), d.join("junk.mp4"));
        std::fs::write(&pl, "#EXTM3U\n#EXTINF:1,\n/etc/passwd\n").unwrap();
        std::fs::write(&junk, [0u8, 1, 2, 3]).unwrap();
        assert_eq!(classify_input("Invalid data found when processing input", &pl), "E_MEDIA_UNSUPPORTED");
        assert_eq!(classify_input("Invalid data found when processing input", &junk), "E_MEDIA_CORRUPT");
        // the gate refuses before any FFmpeg process starts
        assert!(format!("{:#}", untrusted_input(&pl).unwrap_err()).starts_with("E_MEDIA_UNSUPPORTED"));
        std::fs::write(&pl, "ffconcat version 1.0\nfile cam-a.mp4\n").unwrap();
        assert!(untrusted_input(&pl).is_err());
        assert!(untrusted_input(&junk).is_ok());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_paused_watchdog_does_not_blame_an_idle_consumer() {
        // the consumer is busy elsewhere for longer than the stall time: the child is not killed; once it waits on
        // the child again and the child is silent, it is
        let mut c = Command::new("sleep").arg("30").spawn().unwrap();
        let w = Watchdog::start(c.id(), Duration::from_millis(100));
        w.pause();
        std::thread::sleep(Duration::from_millis(600));
        assert_eq!(w.fired(), None);
        w.resume();
        std::thread::sleep(Duration::from_millis(600));
        assert_eq!(w.fired(), Some("E_MEDIA_TIMEOUT"));
        w.disarm();
        let _ = c.wait();
    }

    #[test]
    fn a_disarmed_watchdog_never_signals() {
        // a stalled child is killed; after disarm the watchdog stays silent even past the stall time
        let mut c = Command::new("sleep").arg("30").spawn().unwrap();
        let w = Watchdog::start(c.id(), Duration::from_millis(100));
        std::thread::sleep(Duration::from_millis(600));
        assert_eq!(w.fired(), Some("E_MEDIA_TIMEOUT"));
        w.disarm();
        let _ = c.wait();
        let mut c2 = Command::new("sleep").arg("1").spawn().unwrap();
        let w2 = Watchdog::start(c2.id(), Duration::from_millis(100));
        w2.disarm();
        std::thread::sleep(Duration::from_millis(400));
        assert_eq!(w2.fired(), None);
        assert!(c2.wait().unwrap().success(), "the disarmed watchdog did not kill the child");
    }

    #[test]
    fn run_drains_a_chatty_child_and_enforces_the_deadline() {
        // 200 KiB on stderr would block a child whose stderr is not drained
        let o = run(Command::new("sh").args(["-c", "head -c 204800 /dev/zero >&2; echo ok"]), "chatty", Duration::from_secs(20)).unwrap();
        assert_eq!(String::from_utf8_lossy(&o.stdout).trim(), "ok");
        assert!(o.stderr.len() <= 65536);
        let e = run(Command::new("sleep").arg("5"), "sleeper", Duration::from_millis(200)).unwrap_err();
        assert!(format!("{e}").starts_with("E_MEDIA_TIMEOUT"));
    }

    #[test]
    fn a_poisoned_stderr_ring_still_reads() {
        let ring = StderrRing::default();
        ring.0.lock().unwrap().push_back("kept".into());
        let r = ring.clone();
        let _ = std::thread::spawn(move || {
            let _held = r.0.lock().unwrap();
            panic!("a drain thread died holding the ring");
        })
        .join();
        assert!(ring.0.lock().is_err(), "the ring is poisoned");
        assert_eq!(ring.text(), "kept");
    }
}
