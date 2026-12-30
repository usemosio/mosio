//! Minimal Chrome DevTools Protocol client over `--remote-debugging-pipe` (fd 3 = commands in,
//! fd 4 = responses out, NUL-terminated JSON). No TCP port, so nothing in the page can connect to it.
//! Network policy is enforced here: every request is paused (Fetch domain) and only declared
//! same-origin paths are continued; everything else is failed and recorded as a violation.
//!
//! Failure propagation: a call waiting on a page whose renderer crashed, or whose target was detached, fails at
//! once with a typed error (`E_RENDERER_CRASHED` / `E_TARGET_CLOSED`) instead of waiting for its timeout; a closed
//! browser pipe fails every pending call (`E_BROWSER_CRASHED`). Request ids are never reused, so a late reply to a
//! call that already timed out or failed finds no pending slot and is dropped. Calls also poll the cancel token.

use crate::lifecycle::LockRecover;
use crate::lifecycle::{self, CancelToken};
use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{BufRead, BufReader, Write};
#[cfg(unix)]
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::path::{Path, PathBuf};
#[cfg(unix)]
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

/// Per-page network policy: which same-origin paths may be read.
#[derive(Clone, Debug)]
pub struct Policy {
    pub origin: String,
    /// allowed URL paths (e.g. "/assets/img/a.png"); `None` = any path on the origin (opaque scene)
    pub allowed: Option<HashSet<String>>,
}

#[derive(Default, Debug)]
pub struct SessionLog {
    pub exceptions: Vec<String>,
    pub console_errors: Vec<String>,
    pub violations: Vec<String>,
    pub requests: Vec<String>,
    pub crashed: bool,
}

type Reply = mpsc::Sender<Result<Value, String>>;

/// A call waiting for its reply, with the session it was sent on (None = browser target).
struct Pending {
    reply: Reply,
    session: Option<String>,
}

struct Shared {
    writer: Mutex<File>,
    next_id: AtomicU64,
    pending: Mutex<HashMap<u64, Pending>>,
    /// sessions whose page crashed or detached, with the typed error later calls get (lock order: pending, gone)
    gone: Mutex<HashMap<String, &'static str>>,
    logs: Mutex<HashMap<String, SessionLog>>,
    policies: Mutex<HashMap<String, Policy>>,
    dead: AtomicBool,
}

impl Shared {
    fn send_raw(&self, id: u64, method: &str, params: Value, session: Option<&str>) -> Result<()> {
        let mut msg = json!({ "id": id, "method": method, "params": params });
        if let Some(s) = session {
            msg["sessionId"] = json!(s);
        }
        let mut bytes = serde_json::to_vec(&msg)?;
        bytes.push(0);
        let mut w = self.writer.lock_or_recover();
        w.write_all(&bytes).context("writing to browser pipe")?;
        Ok(())
    }
}

/// The browser process: a std child on Unix; on Windows one started with the DevTools pipes as its fds 3/4.
#[cfg(unix)]
type BrowserChild = std::process::Child;
#[cfg(windows)]
type BrowserChild = crate::platform::windows::PipeChild;

pub struct Browser {
    child: BrowserChild,
    shared: Arc<Shared>,
    cancel: CancelToken,
    /// private profile directory (mkdtemp, removed when the Browser is dropped)
    _profile: lifecycle::TempDir,
    pub user_data_dir: PathBuf,
    pub version: String,
    /// browser context that new pages open in (None: the default one); see [`Browser::fresh_context`]
    context: Option<String>,
}

#[cfg(unix)]
/// A close-on-exec pipe as owned descriptors (read end, write end); dropping them closes the fds.
fn make_pipe() -> Result<(OwnedFd, OwnedFd)> {
    let mut fds = [0i32; 2];
    #[cfg(target_os = "linux")]
    // SAFETY: plain libc call with a valid two-element array.
    if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
        bail!("pipe2 failed: {}", std::io::Error::last_os_error());
    }
    // macOS has no pipe2: pipe, then close-on-exec on both ends (what std does for its own pipes there)
    #[cfg(not(target_os = "linux"))]
    // SAFETY: plain libc call with a valid two-element array.
    if unsafe { libc::pipe(fds.as_mut_ptr()) } != 0 {
        bail!("pipe failed: {}", std::io::Error::last_os_error());
    }
    // SAFETY: the pipe call succeeded, so both fds are open and owned by nobody else.
    let ends = unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) };
    #[cfg(not(target_os = "linux"))]
    for fd in [&ends.0, &ends.1] {
        // SAFETY: F_SETFD on a descriptor we own.
        if unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) } != 0 {
            bail!("fcntl(FD_CLOEXEC) failed: {}", std::io::Error::last_os_error());
        }
    }
    Ok(ends)
}

/// The message of a CDP `exceptionDetails`, with the file and position that raised it appended to its first line
/// (`SyntaxError: Unexpected end of input (shared/mod.js:12:5)`): a bare "Unexpected end of input" does not say which
/// module is broken. The URL is shown project-relative (path only); `lineNumber`/`columnNumber` are 0-based in CDP.
fn exception_text(d: &Value) -> String {
    let text = d["exception"]["description"].as_str().or(d["text"].as_str()).unwrap_or("exception");
    let url = d["url"].as_str().or(d["stackTrace"]["callFrames"][0]["url"].as_str()).unwrap_or("");
    if url.is_empty() {
        return text.to_string();
    }
    let path = url.split_once("://").map_or(url, |(_, r)| r.find('/').map_or("", |i| &r[i..]));
    let path = path.trim_start_matches('/');
    let path = if path.is_empty() { url } else { path };
    let (line, col) = match (d["lineNumber"].as_u64(), d["columnNumber"].as_u64()) {
        (Some(l), c) => (l, c.unwrap_or(0)),
        _ => match &d["stackTrace"]["callFrames"][0] {
            f if f["lineNumber"].is_u64() => (f["lineNumber"].as_u64().unwrap_or(0), f["columnNumber"].as_u64().unwrap_or(0)),
            _ => return format!("{text} ({path})"),
        },
    };
    let at = format!(" ({path}:{}:{})", line + 1, col + 1);
    match text.split_once('\n') {
        Some((first, rest)) => format!("{first}{at}\n{rest}"),
        None => format!("{text}{at}"),
    }
}

/// Whether a page may read `url`: `None` = allowed, `Some(reason)` = blocked and recorded as a violation.
fn verdict(policy: Option<&Policy>, url: &str) -> Option<String> {
    let Some(pol) = policy else { return Some("no policy".into()) };
    // the origin must end at a path, query or fragment boundary: port 1234 is not port 12345
    match url.strip_prefix(pol.origin.as_str()).filter(|rest| rest.is_empty() || rest.starts_with(['/', '?', '#'])) {
        Some(rest) => {
            let path = rest.split(['?', '#']).next().unwrap_or("");
            match &pol.allowed {
                None => None,
                Some(set)
                    if set.contains(path)
                        || path == "/favicon.ico"
                        || set.iter().any(|a| a.ends_with('/') && path.starts_with(a.as_str())) =>
                {
                    None
                }
                Some(_) => Some(format!("undeclared read {path}")),
            }
        }
        None if url.starts_with("data:") || url.starts_with("blob:") => None,
        None => Some(format!("network request outside the asset origin {url}")),
    }
}

/// Whether the URL's last path segment is an encoded fragment (`%23n`): an SVG `filter='url(%23n)'` inside a CSS
/// `data:image/svg+xml;utf8,` image is resolved by Chrome against the scene as a file `/scenes/%23n`. It never names a
/// project file, so it stays blocked (same as a 404) but is not an undeclared read: a common grain/noise texture failed
/// inspect with `E_UNDECLARED_READ` (prod, 2026-12-30).
fn is_encoded_fragment(url: &str) -> bool {
    let path = url.split(['?', '#']).next().unwrap_or("");
    path.rsplit('/').next().is_some_and(|seg| seg.len() > 3 && seg.get(..3).is_some_and(|p| p.eq_ignore_ascii_case("%23")))
}

pub const BASE_FLAGS: &[&str] = &[
    "--headless",
    "--remote-debugging-pipe",
    "--no-first-run",
    "--no-default-browser-check",
    "--disable-sync",
    "--disable-component-update",
    "--disable-domain-reliability",
    "--disable-background-networking",
    "--disable-background-timer-throttling",
    "--disable-renderer-backgrounding",
    "--disable-backgrounding-occluded-windows",
    "--disable-features=Translate,OptimizationHints,MediaRouter,AutofillServerCommunication,InterestFeedContentSuggestions",
    "--disable-gpu",
    "--use-angle=swiftshader",
    // WebGL on SwiftShader. Chromium asks for this explicitly for *trusted* content only;
    // it is part of the renderer fingerprint and must not be used for untrusted compositions.
    "--enable-unsafe-swiftshader",
    // decode images synchronously during raster: asynchronous "checker-imaging" made the first frames of a
    // scene with a large CSS background depend on load timing (observed on W3 hook frames 0-66)
    "--disable-checker-imaging",
    // never draw a frame before every compositor stage (commit, raster, activation) has finished, and never fall
    // back to low-resolution tiles: under CPU load either let a frame show partially rastered content
    // (observed: 557 px of the W3 hook background differed in 1 frame of ~1300)
    "--run-all-compositor-stages-before-draw",
    "--disable-low-res-tiling",
    "--disable-threaded-animation",
    "--disable-threaded-scrolling",
    "--disable-image-animation-resync",
    "--disable-new-content-rendering-timeout",
    // frames are produced only by HeadlessExperimental.beginFrame: no wall-clock-driven compositor
    // frames, so what is drawn never depends on timing (observed: frames 64-69 of the W3 hook flipped under load)
    "--enable-begin-frame-control",
    // one raster worker: parallel raster tasks race on the shared image-decode cache (which scaled decode of a
    // large image exists first), which changed a few hundred pixels of the W3 hook around frames 63-70
    "--num-raster-threads=1",
    // re-raster whole tiles: partial raster reuses a pooled tile buffer and repaints only the invalid rect, so the
    // result depended on which old buffer was reused (seams at tile edges, W3 hook frames 63-70)
    "--disable-partial-raster",
    "--default-tile-width=4096",
    "--default-tile-height=4096",
    "--force-color-profile=srgb",
    "--font-render-hinting=none",
    "--disable-lcd-text",
    "--hide-scrollbars",
    "--mute-audio",
    "--autoplay-policy=no-user-gesture-required",
    "--host-resolver-rules=MAP * ~NOTFOUND , EXCLUDE 127.0.0.1",
];

/// Network containment below the per-request policy. That policy only sees requests the CDP `Fetch` domain pauses, which
/// excludes WebSocket handshakes and WebRTC (STUN/TURN over UDP): a page could open a WebSocket to any loopback port
/// (`--host-resolver-rules` exempts 127.0.0.1) or send UDP to any address. So every proxied request goes to a dead
/// proxy and only the asset servers' own loopback ports bypass it, and WebRTC may not use non-proxied UDP. These flags
/// do not change what is drawn, so they are not part of the renderer fingerprint.
pub fn network_flags() -> Vec<String> {
    vec![
        format!("--proxy-server={DEAD_PROXY}"),
        format!("--proxy-bypass-list={}", proxy_bypass()),
        "--force-webrtc-ip-handling-policy=disable_non_proxied_udp".into(),
    ]
}

/// Where proxied requests go: nowhere (see [`network_flags`]).
const DEAD_PROXY: &str = "http://127.0.0.1:9";

/// The asset servers' loopback ports that bypass the dead proxy: those open now.
fn proxy_bypass() -> String {
    let mut bypass = String::from("<-loopback>");
    for p in crate::server::active_ports() {
        bypass.push_str(&format!(";127.0.0.1:{p}"));
    }
    bypass
}

/// The full argument list for a browser whose private profile lives in `dir`. Without `sandbox` it carries
/// `--no-sandbox` (the default; see `userns::enabled`).
pub(crate) fn browser_args(dir: &Path, extra: &[String], sandbox: bool) -> Vec<String> {
    // a hardware ANGLE profile (renderer.webgl = "gpu") replaces the software-only baseline flags
    // every hardware profile carries --ignore-gpu-blocklist; it must not keep any software-rendering flag
    let hw = extra.iter().any(|f| f == "--ignore-gpu-blocklist");
    // `--mosio-drop=<flag prefix>` in `extra` removes matching baseline flags (raster experiments)
    let mut drop: Vec<&str> = extra.iter().filter_map(|f| f.strip_prefix("--mosio-drop=")).collect();
    // MOSIO_CHROME_FLAGS_DROP / MOSIO_CHROME_FLAGS_ADD (space separated): capture flag experiments, never set in production
    let env_drop = std::env::var("MOSIO_CHROME_FLAGS_DROP").unwrap_or_default();
    drop.extend(env_drop.split_whitespace());
    let base = BASE_FLAGS
        .iter()
        .filter(|f| !(hw && ["--disable-gpu", "--use-angle=swiftshader", "--enable-unsafe-swiftshader"].contains(*f)))
        .filter(|f| !drop.iter().any(|d| f.starts_with(d)))
        .filter(|f| BEGIN_FRAME_CONTROL || **f != "--enable-begin-frame-control")
        .map(|f| f.to_string());
    let mut args: Vec<String> = base.collect();
    args.push(format!("--user-data-dir={}", dir.join("profile").display()));
    if !sandbox {
        args.push("--no-sandbox".into());
    }
    args.extend(extra.iter().filter(|f| !f.starts_with("--mosio-drop=") && !f.starts_with(crate::gpu_pick::ENV_FLAG)).cloned());
    args.extend(network_flags());
    args.extend(std::env::var("MOSIO_CHROME_FLAGS_ADD").unwrap_or_default().split_whitespace().map(String::from));
    args.push("about:blank".into());
    args
}

/// Start the browser with the DevTools pipe on its fds 3 (commands in) and 4 (replies out). Returns the child, the
/// end mosio writes commands to and the end it reads replies from.
#[cfg(unix)]
fn spawn_browser(chrome: &Path, args: &[String], env: &[(String, String)], stderr: File) -> Result<(BrowserChild, File, File)> {
    use std::os::unix::process::CommandExt;
    let (to_r, to_w) = make_pipe()?;
    let (from_r, from_w) = make_pipe()?;
    // Our fds 0-2 are open (stdin/stdout/stderr), so pipe2 never returns 3 or 4 here, and dup2 below cannot
    // overwrite the second source with the first copy.
    let (child_in, child_out) = (to_r.as_raw_fd(), from_w.as_raw_fd());
    let mut cmd = Command::new(chrome);
    cmd.args(args);
    crate::childenv::apply(&mut cmd); // the allowlisted environment only (no credentials for a page to find)
    // a GPU choice on a multi-GPU Linux host (gpu_pick::linux_env): PRIME offload / DRI_PRIME for this browser only
    cmd.envs(env.iter().map(|(k, v)| (k.as_str(), v.as_str())));
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(stderr);
    // SAFETY: only async-signal-safe calls (dup2/fcntl) between fork and exec.
    unsafe {
        cmd.pre_exec(move || {
            for (src, dst) in [(child_in, 3), (child_out, 4)] {
                if src == dst {
                    if libc::fcntl(dst, libc::F_SETFD, 0) != 0 {
                        return Err(std::io::Error::last_os_error());
                    }
                } else if libc::dup2(src, dst) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
            }
            Ok(())
        });
    }
    lifecycle::harden(&mut cmd);
    let child = cmd.spawn()?;
    // the child has its copies on fds 3/4; close ours, keep the parent ends
    drop((to_r, from_w));
    Ok((child, File::from(to_w), File::from(from_r)))
}

/// Windows: Chromium reads C runtime fds 3/4 (`_get_osfhandle`), which `spawn_with_pipes` hands over the way the MSVC
/// runtime inherits fds. The browser runs in its own kill-on-close job, so dropping it ends every helper process.
#[cfg(windows)]
fn spawn_browser(chrome: &Path, args: &[String], _env: &[(String, String)], stderr: File) -> Result<(BrowserChild, File, File)> {
    // the GPU is chosen with flags on Windows (--use-adapter-luid); the environment is the allowlisted one
    let (child, pipes) = crate::platform::windows::spawn_with_pipes(chrome, args, &stderr, &crate::childenv::vars())?;
    Ok((child, pipes.to_child, pipes.from_child))
}

impl Browser {
    /// Launch with the process-wide cancel token.
    pub fn launch(chrome: &Path, extra: &[String]) -> Result<Browser> {
        Browser::launch_with(chrome, extra, lifecycle::global().clone())
    }

    /// Launch Chromium. It is killed if the launching thread or process dies (`lifecycle::harden`), so the Browser
    /// must stay on the thread that launched it.
    pub fn launch_with(chrome: &Path, extra: &[String], cancel: CancelToken) -> Result<Browser> {
        // auto / required / off, the fallback and the cached probe live in `sandbox`
        crate::sandbox::launch(chrome, |sandbox| Browser::launch_once(chrome, extra, cancel.clone(), sandbox))
    }

    fn launch_once(chrome: &Path, extra: &[String], cancel: CancelToken, sandbox: bool) -> Result<Browser> {
        let profile = lifecycle::TempDir::new("mosio-chrome-")?;
        let dir = profile.path().to_path_buf();
        let stderr = std::fs::OpenOptions::new().write(true).create_new(true).open(dir.join("stderr.log"))?;
        let args = browser_args(&dir, extra, sandbox);
        let env: Vec<(String, String)> = extra
            .iter()
            .filter_map(|f| f.strip_prefix(crate::gpu_pick::ENV_FLAG)?.split_once('=').map(|(k, v)| (k.to_string(), v.to_string())))
            .collect();
        let (child, writer, reader) =
            spawn_browser(chrome, &args, &env, stderr).with_context(|| format!("launching {}", chrome.display()))?;
        let shared = Arc::new(Shared {
            writer: Mutex::new(writer),
            next_id: AtomicU64::new(1),
            pending: Mutex::new(HashMap::new()),
            gone: Mutex::new(HashMap::new()),
            logs: Mutex::new(HashMap::new()),
            policies: Mutex::new(HashMap::new()),
            dead: AtomicBool::new(false),
        });
        let sh = shared.clone();
        std::thread::spawn(move || reader_loop(BufReader::with_capacity(1 << 20, reader), sh));
        let mut b = Browser { child, shared, cancel, _profile: profile, user_data_dir: dir, version: String::new(), context: None };
        let v = b.call("Browser.getVersion", json!({}), None, Duration::from_secs(30)).map_err(|e| {
            let log = std::fs::read_to_string(b.user_data_dir.join("stderr.log")).unwrap_or_default();
            // a missing system library (bare Debian): name it and point at `mosio doctor`, which prints the install command
            if let Some(e) = crate::chrome_libs::launch_error(&log) {
                return e;
            }
            // AppArmor refusing the user namespace is a different problem from a crash: name it, with the fix
            if sandbox && let Some(u) = crate::userns::classify_launch(&crate::userns::RealHost, chrome, &log) {
                return anyhow::Error::new(u);
            }
            anyhow!("{e:#}; chrome stderr: {}", log.lines().rev().take(3).collect::<Vec<_>>().join(" | "))
        })?;
        b.version = v["product"].as_str().unwrap_or("").to_string();
        Ok(b)
    }

    /// The cancel token of calls from now on: a pooled browser serves one job after another (`browser_pool`).
    pub fn set_cancel(&mut self, cancel: CancelToken) {
        self.cancel = cancel;
    }

    /// Open the pages of later [`Page::open`] calls in a new browser context (its own cookies, storage and caches),
    /// closing the previous one with any page left in it: a pooled browser starts every job like a fresh one. The
    /// context gets the launch's network containment (`network_flags`) with the asset-server ports open now, so
    /// the new job's server is reachable and an earlier job's port no longer is.
    pub fn fresh_context(&mut self) -> Result<()> {
        if let Some(old) = self.context.take() {
            let _ = self.call("Target.disposeBrowserContext", json!({ "browserContextId": old }), None, Duration::from_secs(10));
        }
        let req = json!({ "proxyServer": DEAD_PROXY, "proxyBypassList": proxy_bypass() });
        let r = self.call("Target.createBrowserContext", req, None, CALL_TIMEOUT)?;
        self.context = Some(r["browserContextId"].as_str().context("E_CDP: no browserContextId")?.to_string());
        Ok(())
    }

    pub fn call(&self, method: &str, params: Value, session: Option<&str>, timeout: Duration) -> Result<Value> {
        self.cancel.check(method)?;
        let id = self.shared.next_id.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = mpsc::channel();
        {
            // checked under the pending lock, which the reader also holds while it marks a page or the browser gone:
            // a call can never be registered after the failure fan-out and then wait for its timeout
            let mut pending = self.shared.pending.lock_or_recover();
            if self.shared.dead.load(Ordering::SeqCst) {
                bail!("E_BROWSER_CRASHED: browser connection closed (before {method})");
            }
            if let Some(code) = session.and_then(|s| self.shared.gone.lock_or_recover().get(s).copied()) {
                bail!("{code} (before {method})");
            }
            pending.insert(id, Pending { reply: tx, session: session.map(str::to_string) });
        }
        if let Err(e) = self.shared.send_raw(id, method, params, session) {
            self.shared.pending.lock_or_recover().remove(&id);
            return Err(e);
        }
        let deadline = std::time::Instant::now() + timeout;
        loop {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            match rx.recv_timeout(left.min(lifecycle::POLL)) {
                Ok(Ok(v)) => return Ok(v),
                // typed failures from the reader (crash, detach, closed pipe) keep their code
                Ok(Err(e)) if e.starts_with("E_") => return Err(anyhow!("{e} (during {method})")),
                Ok(Err(e)) => return Err(anyhow!("CDP {method}: {e}")),
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    if self.cancel.is_cancelled() || left.is_zero() {
                        // removing the slot makes a late reply to this id a no-op
                        self.shared.pending.lock_or_recover().remove(&id);
                        self.cancel.check(method)?;
                        bail!("E_CDP_TIMEOUT: {method} took longer than {timeout:?}");
                    }
                }
                Err(_) => bail!("E_BROWSER_CRASHED: connection closed during {method}"),
            }
        }
    }

    /// Test hook: kill every renderer process of this browser (failure injection). Windows: not implemented (the
    /// fault-injection suites run on Linux), so nothing is killed.
    #[cfg(windows)]
    pub fn kill_renderers(&self) -> usize {
        0
    }

    /// Test hook: SIGKILL every renderer process of this browser (failure injection).
    #[cfg(unix)]
    pub fn kill_renderers(&self) -> usize {
        let root = self.child.id();
        let mut parent: HashMap<u32, u32> = HashMap::new();
        if let Ok(rd) = std::fs::read_dir("/proc") {
            for e in rd.flatten() {
                let Ok(pid) = e.file_name().to_string_lossy().parse::<u32>() else { continue };
                if let Ok(st) = std::fs::read_to_string(format!("/proc/{pid}/stat"))
                    && let Some(after) = st.rfind(')').map(|i| &st[i + 2..])
                    && let Some(pp) = after.split(' ').nth(1).and_then(|x| x.parse().ok())
                {
                    parent.insert(pid, pp);
                }
            }
        }
        let mut n = 0;
        for &pid in parent.keys() {
            let (mut p, mut ours) = (pid, false);
            for _ in 0..16 {
                match parent.get(&p) {
                    Some(&q) if q == root => {
                        ours = true;
                        break;
                    }
                    Some(&q) if q > 1 => p = q,
                    _ => break,
                }
            }
            let renderer =
                std::fs::read(format!("/proc/{pid}/cmdline")).is_ok_and(|c| String::from_utf8_lossy(&c).contains("--type=renderer"));
            if ours && renderer {
                // SAFETY: kill(2) on a pid read from /proc that descends from our own child.
                unsafe { libc::kill(pid as i32, libc::SIGKILL) };
                n += 1;
            }
        }
        n
    }

    pub fn set_policy(&self, session: &str, p: Policy) {
        self.shared.policies.lock_or_recover().insert(session.to_string(), p);
    }

    /// Take (and clear) what happened on a session since the last call.
    pub fn take_log(&self, session: &str) -> SessionLog {
        self.shared.logs.lock_or_recover().remove(session).unwrap_or_default()
    }

    pub fn is_dead(&self) -> bool {
        self.shared.dead.load(Ordering::SeqCst)
    }

    /// The token this browser's waits observe (also used for checkpoints of pages on it).
    pub fn token(&self) -> &CancelToken {
        &self.cancel
    }
}

impl Drop for Browser {
    fn drop(&mut self) {
        let _ = self.shared.send_raw(0, "Browser.close", json!({}), None);
        let c = &mut self.child;
        for _ in 0..40 {
            if let Ok(Some(_)) = c.try_wait() {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        let _ = c.kill();
        let _ = c.wait();
        // the profile directory is removed when `_profile` drops, after the browser is gone
    }
}

/// Mark `session` gone and fail every call pending on it with `why` (`"E_CODE: detail"`); later calls on it fail
/// at once with the same error.
fn fail_session(sh: &Shared, session: &str, why: &'static str) {
    let mut p = sh.pending.lock_or_recover();
    sh.gone.lock_or_recover().entry(session.to_string()).or_insert(why);
    let ids: Vec<u64> = p.iter().filter(|(_, v)| v.session.as_deref() == Some(session)).map(|(k, _)| *k).collect();
    for id in ids {
        if let Some(x) = p.remove(&id) {
            let _ = x.reply.send(Err(why.to_string()));
        }
    }
}

/// Handle one message from the browser.
fn dispatch(sh: &Shared, buf: &[u8]) {
    let Ok(msg) = serde_json::from_slice::<Value>(buf) else { return };
    if let Some(id) = msg.get("id").and_then(Value::as_u64) {
        // no slot = the call already timed out, failed or was cancelled: the reply is stale and dropped
        if let Some(p) = sh.pending.lock_or_recover().remove(&id) {
            let r = match msg.get("error") {
                Some(e) => Err(e.to_string()),
                None => Ok(msg.get("result").cloned().unwrap_or(Value::Null)),
            };
            let _ = p.reply.send(r);
        }
        return;
    }
    let method = msg["method"].as_str().unwrap_or("");
    let session = msg["sessionId"].as_str().unwrap_or("").to_string();
    let p = &msg["params"];
    match method {
        "Fetch.requestPaused" => {
            let url = p["request"]["url"].as_str().unwrap_or("").to_string();
            let rid = p["requestId"].clone();
            // decide while holding the lock: no copy of the allow-list per request
            let verdict = verdict(sh.policies.lock_or_recover().get(&session), &url);
            let id = sh.next_id.fetch_add(1, Ordering::SeqCst);
            let silent_404 = url.ends_with("/favicon.ico") || is_encoded_fragment(&url);
            let _ = match &verdict {
                None => sh.send_raw(id, "Fetch.continueRequest", json!({ "requestId": rid }), Some(&session)),
                Some(_) => {
                    sh.send_raw(id, "Fetch.failRequest", json!({ "requestId": rid, "errorReason": "BlockedByClient" }), Some(&session))
                }
            };
            let mut logs = sh.logs.lock_or_recover();
            let log = logs.entry(session).or_default();
            log.requests.push(url);
            if let Some(v) = verdict
                && !silent_404
            {
                log.violations.push(v);
            }
        }
        "Runtime.exceptionThrown" => {
            let text = exception_text(&p["exceptionDetails"]);
            sh.logs.lock_or_recover().entry(session).or_default().exceptions.push(text);
        }
        "Runtime.consoleAPICalled" if p["type"] == "error" => {
            let text = p["args"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .map(|x| {
                            x["value"].as_str().map(str::to_string).unwrap_or_else(|| x["description"].as_str().unwrap_or("").to_string())
                        })
                        .collect::<Vec<_>>()
                        .join(" ")
                })
                .unwrap_or_default();
            sh.logs.lock_or_recover().entry(session).or_default().console_errors.push(text);
        }
        "Inspector.targetCrashed" => {
            sh.logs.lock_or_recover().entry(session.clone()).or_default().crashed = true;
            fail_session(sh, &session, "E_RENDERER_CRASHED: renderer process crashed");
        }
        // sent on the browser connection for a flat session that went away (crash, close, renderer swap)
        "Target.detachedFromTarget" => {
            if let Some(s) = p["sessionId"].as_str() {
                fail_session(sh, s, "E_TARGET_CLOSED: page target detached");
            }
        }
        _ => {}
    }
}

fn reader_loop(mut r: BufReader<File>, sh: Arc<Shared>) {
    let mut buf = Vec::with_capacity(1 << 20);
    loop {
        buf.clear();
        match r.read_until(0, &mut buf) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        if buf.last() == Some(&0) {
            buf.pop();
        }
        dispatch(&sh, &buf);
    }
    let mut pending = sh.pending.lock_or_recover();
    sh.dead.store(true, Ordering::SeqCst);
    for (_, p) in pending.drain() {
        let _ = p.reply.send(Err("E_BROWSER_CRASHED: browser connection closed".into()));
    }
}

/// One page (CDP target) attached with a flat session.
pub struct Page<'b> {
    pub b: &'b Browser,
    pub session: String,
    pub target: String,
}

pub const CALL_TIMEOUT: Duration = Duration::from_secs(60);

/// Whether Chromium can be driven frame by frame with `HeadlessExperimental.beginFrame`. Headless Chromium on macOS
/// refuses it ("BeginFrameControl is not supported on MacOS yet"): there the compositor runs on its own and each
/// frame is read with `Page.captureScreenshot` after the runtime has seeked (render.rs; docs/design/macos.md).
pub const BEGIN_FRAME_CONTROL: bool = !cfg!(target_os = "macos");

impl<'b> Page<'b> {
    pub fn open(b: &'b Browser, width: u32, height: u32, dsf: f64, transparent: bool) -> Result<Page<'b>> {
        Page::open_with(b, width, height, dsf, transparent, true)
    }

    /// `begin_frame`: frames are produced only by `HeadlessExperimental.beginFrame` (every screenshot render, where the
    /// platform allows it). Without it the page renders on its own (the sticker path, which reads clipped
    /// screenshots).
    pub fn open_with(b: &'b Browser, width: u32, height: u32, dsf: f64, transparent: bool, begin_frame: bool) -> Result<Page<'b>> {
        let mut req = json!({ "url": "about:blank", "width": width, "height": height,
            "enableBeginFrameControl": begin_frame && BEGIN_FRAME_CONTROL });
        if let Some(c) = &b.context {
            req["browserContextId"] = json!(c);
        }
        let t = b.call("Target.createTarget", req, None, CALL_TIMEOUT)?;
        let target = t["targetId"].as_str().context("no targetId")?.to_string();
        let a = b.call("Target.attachToTarget", json!({ "targetId": target, "flatten": true }), None, CALL_TIMEOUT)?;
        let session = a["sessionId"].as_str().context("no sessionId")?.to_string();
        let p = Page { b, session, target };
        p.call("Page.enable", json!({}))?;
        p.call("Runtime.enable", json!({}))?;
        p.call("Inspector.enable", json!({})).ok();
        p.call("Fetch.enable", json!({ "patterns": [{ "urlPattern": "*", "requestStage": "Request" }] }))?;
        p.call(
            "Emulation.setDeviceMetricsOverride",
            json!({ "width": width, "height": height, "deviceScaleFactor": dsf, "mobile": false }),
        )?;
        p.call("Emulation.setFocusEmulationEnabled", json!({ "enabled": true })).ok();
        if transparent {
            p.call("Emulation.setDefaultBackgroundColorOverride", json!({ "color": { "r": 0, "g": 0, "b": 0, "a": 0 } }))?;
        }
        Ok(p)
    }

    pub fn call(&self, method: &str, params: Value) -> Result<Value> {
        self.b.call(method, params, Some(&self.session), CALL_TIMEOUT)
    }

    /// Evaluate an expression, awaiting a promise, returning the JSON value.
    pub fn eval(&self, expr: &str, timeout: Duration) -> Result<Value> {
        let r = self.b.call(
            "Runtime.evaluate",
            json!({ "expression": expr, "awaitPromise": true, "returnByValue": true }),
            Some(&self.session),
            timeout,
        )?;
        if let Some(d) = r.get("exceptionDetails") {
            bail!("E_SCENE_SCRIPT_ERROR: {}", exception_text(d));
        }
        Ok(r["result"]["value"].clone())
    }

    pub fn close(self) {
        let _ = self.b.call("Target.closeTarget", json!({ "targetId": self.target }), None, Duration::from_secs(10));
        self.b.take_log(&self.session);
        self.b.shared.policies.lock_or_recover().remove(&self.session);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policy(allowed: Option<&[&str]>) -> Policy {
        Policy { origin: "http://127.0.0.1:9".into(), allowed: allowed.map(|a| a.iter().map(|s| s.to_string()).collect()) }
    }

    #[test]
    fn no_sandbox_flag_only_when_the_sandbox_is_off() {
        let d = Path::new("/tmp/x");
        assert!(browser_args(d, &[], false).iter().any(|a| a == "--no-sandbox"), "default launches carry --no-sandbox");
        assert!(!browser_args(d, &[], true).iter().any(|a| a == "--no-sandbox"), "MOSIO_SANDBOX=1 launches do not");
        assert!(!BASE_FLAGS.contains(&"--no-sandbox"));
    }

    #[test]
    fn declared_paths_and_library_prefixes_are_allowed() {
        let p = policy(Some(&["/scenes/a.html", "/_lib/gsap@3.15.1/"]));
        assert_eq!(verdict(Some(&p), "http://127.0.0.1:9/scenes/a.html?f=1"), None);
        assert_eq!(verdict(Some(&p), "http://127.0.0.1:9/_lib/gsap@3.15.1/gsap.min.js"), None);
        assert_eq!(verdict(Some(&p), "data:image/png;base64,AA"), None);
    }

    #[test]
    fn an_svg_fragment_resolved_as_a_path_is_not_a_read() {
        assert!(is_encoded_fragment("http://127.0.0.1:9/scenes/%23n"));
        assert!(is_encoded_fragment("http://127.0.0.1:9/scenes/%23noise?x=1"));
        assert!(!is_encoded_fragment("http://127.0.0.1:9/scenes/a.html"));
        assert!(!is_encoded_fragment("http://127.0.0.1:9/scenes/%23"));
        assert!(!is_encoded_fragment("http://127.0.0.1:9/%23x/a.png"));
    }

    #[test]
    fn a_longer_port_is_not_the_asset_origin() {
        let open = Policy { origin: "http://127.0.0.1:1234".into(), allowed: None };
        assert_eq!(verdict(Some(&open), "http://127.0.0.1:1234/x"), None);
        assert!(verdict(Some(&open), "http://127.0.0.1:12345/x").is_some());
    }

    #[test]
    fn exception_text_names_the_file_and_position() {
        let d = json!({ "text": "Uncaught", "lineNumber": 11, "columnNumber": 4, "url": "http://127.0.0.1:41233/shared/mod.js",
            "exception": { "description": "SyntaxError: Unexpected end of input" } });
        assert_eq!(exception_text(&d), "SyntaxError: Unexpected end of input (shared/mod.js:12:5)");
        // an error thrown by running code: first line gains the location, the stack stays below it
        let d = json!({ "text": "Uncaught", "lineNumber": 2, "columnNumber": 6, "url": "http://h:1/scenes/s.html",
            "exception": { "description": "Error: boom\n    at http://h:1/scenes/s.html:3:7" } });
        assert_eq!(exception_text(&d), "Error: boom (scenes/s.html:3:7)\n    at http://h:1/scenes/s.html:3:7");
        // no location: unchanged
        assert_eq!(exception_text(&json!({ "text": "Uncaught" })), "Uncaught");
        assert_eq!(exception_text(&json!({ "url": "http://h:1/a.js", "exception": { "description": "X" } })), "X (a.js)");
    }

    #[test]
    fn undeclared_and_remote_reads_are_blocked() {
        let p = policy(Some(&["/scenes/a.html"]));
        assert_eq!(verdict(Some(&p), "http://127.0.0.1:9/data/secret.json").as_deref(), Some("undeclared read /data/secret.json"));
        assert!(verdict(Some(&p), "https://example.com/x.json").is_some_and(|v| v.contains("outside the asset origin")));
        assert!(verdict(None, "http://127.0.0.1:9/scenes/a.html").is_some());
    }

    fn shared() -> Shared {
        Shared {
            writer: Mutex::new(File::create(if cfg!(windows) { "NUL" } else { "/dev/null" }).unwrap()),
            next_id: AtomicU64::new(100),
            pending: Mutex::new(HashMap::new()),
            gone: Mutex::new(HashMap::new()),
            logs: Mutex::new(HashMap::new()),
            policies: Mutex::new(HashMap::new()),
            dead: AtomicBool::new(false),
        }
    }

    fn wait(sh: &Shared, id: u64, session: Option<&str>) -> mpsc::Receiver<Result<Value, String>> {
        let (tx, rx) = mpsc::channel();
        sh.pending.lock_or_recover().insert(id, Pending { reply: tx, session: session.map(str::to_string) });
        rx
    }

    #[test]
    fn renderer_crash_fails_only_that_sessions_calls_with_a_typed_error() {
        let sh = shared();
        let a = wait(&sh, 1, Some("S1"));
        let b = wait(&sh, 2, Some("S2"));
        let c = wait(&sh, 3, None);
        dispatch(&sh, br#"{"method":"Inspector.targetCrashed","sessionId":"S1","params":{}}"#);
        assert_eq!(a.try_recv().unwrap().unwrap_err(), "E_RENDERER_CRASHED: renderer process crashed");
        assert!(b.try_recv().is_err() && c.try_recv().is_err(), "other calls keep waiting");
        assert!(sh.logs.lock_or_recover()["S1"].crashed);
        dispatch(&sh, br#"{"method":"Target.detachedFromTarget","params":{"sessionId":"S2"}}"#);
        assert!(b.try_recv().unwrap().unwrap_err().starts_with("E_TARGET_CLOSED"));
        assert_eq!(sh.pending.lock_or_recover().len(), 1);
        // sticky: the crash is remembered for calls made after the event
        assert_eq!(sh.gone.lock_or_recover().get("S1").copied(), Some("E_RENDERER_CRASHED: renderer process crashed"));
    }

    #[test]
    fn stale_replies_never_satisfy_a_later_call() {
        let sh = shared();
        // call 7 timed out: its slot was removed; a new call got a fresh id
        let fresh = wait(&sh, 8, Some("S"));
        dispatch(&sh, br#"{"id":7,"result":{"late":true}}"#);
        assert!(fresh.try_recv().is_err(), "the late reply for id 7 must not reach id 8");
        dispatch(&sh, br#"{"id":8,"result":{"ok":1}}"#);
        assert_eq!(fresh.try_recv().unwrap().unwrap()["ok"], 1);
        dispatch(&sh, br#"{"id":8,"result":{"dup":1}}"#);
        assert!(sh.pending.lock_or_recover().is_empty());
    }

    #[test]
    fn opaque_scenes_may_read_any_project_path() {
        assert_eq!(verdict(Some(&policy(None)), "http://127.0.0.1:9/anything"), None);
    }
}
