//! `mosio doctor`: verify the environment against toolchain.lock.json and print a fingerprint.
//! Every check reports what it saw; nothing is assumed.

use anyhow::{Context, Result};
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[derive(Debug, Serialize)]
pub struct Check {
    pub name: String,
    /// "ok" | "fail" | "blocked" | "info"
    pub status: &'static str,
    pub detail: String,
    /// a stable finding code (for example E_BROWSER_SANDBOX_USERNS) when the check found a known problem
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<&'static str>,
    /// the exact commands that fix it
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fix: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct Report {
    pub ok: bool,
    pub lock: PathBuf,
    pub mosio_home: PathBuf,
    pub chrome_path: PathBuf,
    /// H(chrome version, chrome binary sha256): the browser part of the renderer fingerprint.
    pub renderer_fingerprint: String,
    pub ffmpeg_build_id: String,
    pub checks: Vec<Check>,
}

/// Time a `chrome --version` may take: covers a first start that macOS scans or Rosetta translates.
const CHROME_FIRST_START: Duration = Duration::from_secs(90);

pub fn sha256_file(p: &Path) -> Result<String> {
    let mut f = std::fs::File::open(p).with_context(|| format!("open {}", p.display()))?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(format!("{:x}", h.finalize()))
}

fn sha256_bytes(b: &[u8]) -> String {
    format!("{:x}", Sha256::digest(b))
}

/// Locate toolchain.lock.json from a trusted place only: an explicit path, else next to (or above) the running
/// `mosio` executable, else `$MOSIO_HOME`. The current directory and the project tree are never searched, because a
/// project must not be able to supply the toolchain (and so the binaries) that gets executed.
pub fn find_lock(explicit: Option<&Path>) -> Result<PathBuf> {
    if let Some(p) = explicit {
        return Ok(p.to_path_buf());
    }
    let exe = std::env::current_exe().context("E_LOCK_NOT_FOUND: cannot locate the running mosio executable (pass --lock)")?;
    find_lock_from(&exe, std::env::var_os("MOSIO_HOME").map(PathBuf::from).as_deref())
}

/// The lookup behind [`find_lock`], with the executable path and `$MOSIO_HOME` given explicitly.
pub(crate) fn find_lock_from(exe: &Path, home: Option<&Path>) -> Result<PathBuf> {
    let mut d = exe.parent();
    while let Some(dir) = d {
        let c = dir.join("toolchain.lock.json");
        if c.is_file() {
            return Ok(c);
        }
        d = dir.parent();
    }
    if let Some(h) = home {
        let c = h.join("toolchain.lock.json");
        if c.is_file() {
            return Ok(c);
        }
    }
    anyhow::bail!(
        "E_LOCK_NOT_FOUND: toolchain.lock.json not found next to the mosio executable or in $MOSIO_HOME (pass --lock or set MOSIO_LOCK)"
    )
}

/// A binary path named by the lock, relative to the toolchain directory. Absolute paths and `..` are refused, so a lock
/// can only name files inside the toolchain home.
pub fn lock_relpath(rel: &str) -> Result<PathBuf> {
    let p = Path::new(rel);
    if rel.is_empty() || !p.components().all(|c| matches!(c, std::path::Component::Normal(_))) {
        anyhow::bail!(
            "E_LOCK_PATH: toolchain.lock.json names {rel:?}; binary paths must be relative and stay inside the toolchain directory"
        );
    }
    Ok(p.to_path_buf())
}

/// `PATH` with `bin` in front (the pinned static FFmpeg that `mosio setup` unpacks into `$MOSIO_HOME/ffmpeg/bin`),
/// once: a later copy of it is dropped, so applying it again (a process that inherited an adopted PATH, such as the
/// render daemon) gives the same PATH.
pub(crate) fn path_with_front(bin: &Path, old: Option<&std::ffi::OsStr>) -> Option<std::ffi::OsString> {
    let mut parts = vec![bin.to_path_buf()];
    parts.extend(old.map(|o| std::env::split_paths(o).filter(|p| p != bin).collect::<Vec<_>>()).unwrap_or_default());
    std::env::join_paths(parts).ok()
}

/// Make this process use the tools `mosio setup` (the npm install) downloaded into `$MOSIO_HOME`: the pinned static
/// FFmpeg goes in front of `PATH`, and the fontconfig file that adds the downloaded Inter is used by the browser.
/// Nothing changes when `$MOSIO_HOME` has neither (apt installs and checkouts), so those keep their system tools.
/// Call it once at the start of `main`, before any thread exists.
pub fn adopt_home_toolchain() {
    // no $MOSIO_HOME: the per-user default home counts once `mosio setup` has been run in it (a native install, no npm)
    if std::env::var_os("MOSIO_HOME").is_none()
        && let Some(h) = crate::setup::default_home_if_set_up()
    {
        // SAFETY: called first thing in `main`, while the process is still single-threaded.
        unsafe { std::env::set_var("MOSIO_HOME", h) };
    }
    let Some(home) = std::env::var_os("MOSIO_HOME").map(PathBuf::from).filter(|h| h.is_absolute()) else { return };
    let bin = home.join("ffmpeg/bin");
    if bin.join(format!("ffmpeg{}", std::env::consts::EXE_SUFFIX)).is_file()
        && let Some(p) = path_with_front(&bin, std::env::var_os("PATH").as_deref())
    {
        // SAFETY: called first thing in `main`, while the process is still single-threaded.
        unsafe { std::env::set_var("PATH", p) };
    }
    let conf = home.join("fontconfig/fonts.conf");
    if conf.is_file() && std::env::var_os("FONTCONFIG_FILE").is_none() {
        // SAFETY: as above.
        unsafe { std::env::set_var("FONTCONFIG_FILE", conf) };
    }
}

/// This build's Chrome for Testing platform name (`None`: the lock's top-level values, linux64).
const CFT_PLATFORM: Option<&str> = if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
    Some("mac-arm64")
} else if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
    Some("mac-x64")
} else if cfg!(windows) {
    Some("win64")
} else {
    None
};

/// This build's platform as Node names it (`process.platform-process.arch`), the key of `ffmpeg.static.platforms`.
const NODE_PLATFORM: Option<&str> = if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
    Some("darwin-arm64")
} else if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
    Some("darwin-x64")
} else if cfg!(windows) {
    Some("win32-x64")
} else {
    None
};

/// A component of toolchain.lock.json (`chrome_headless_shell`, `ffmpeg.static`) as it applies to this build: the
/// top-level values (Linux x86-64) with this platform's `platforms` entry, if any, laid over them. Version and licence
/// fields are shared; urls, hashes and paths come from the platform entry.
pub fn lock_for_host(lock: &Value, component: &str) -> Value {
    let mut v = component.split('.').fold(lock, |v, k| &v[k]).clone();
    let key = if component == "chrome_headless_shell" { CFT_PLATFORM } else { NODE_PLATFORM };
    let over = key.and_then(|k| v["platforms"].get(k)).and_then(Value::as_object).cloned();
    if let (Some(over), Some(obj)) = (over, v.as_object_mut()) {
        // Top-level mirrors are for the top-level (linux64) zip; a platform entry brings its own or none.
        obj.remove("mirrors");
        obj.extend(over);
    }
    v
}

pub fn chrome_path(lock: &Value, mosio_home: &Path) -> Result<PathBuf> {
    let c = &lock_for_host(lock, "chrome_headless_shell");
    Ok(mosio_home
        .join("browsers")
        .join(format!("chrome-headless-shell-{}", c["version"].as_str().unwrap_or("?")))
        .join(lock_relpath(c["binary_relpath"].as_str().unwrap_or("chrome-headless-shell"))?))
}

/// Run with a wall-clock limit; returns (success, stdout+stderr) or "timeout".
fn run_limited(cmd: &mut Command, limit: Duration) -> Result<(bool, String)> {
    let mut child = cmd.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    let start = Instant::now();
    loop {
        if let Some(st) = child.try_wait()? {
            let mut s = String::new();
            child.stdout.take().unwrap().read_to_string(&mut s).ok();
            child.stderr.take().unwrap().read_to_string(&mut s).ok();
            return Ok((st.success(), s));
        }
        if start.elapsed() > limit {
            let _ = child.kill();
            let _ = child.wait();
            return Ok((false, "timeout".into()));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The hosts `mosio setup` and the registry fetch from (name, URL probed).
const SOURCES: [(&str, &str); 3] = [
    ("chromium_google", "https://storage.googleapis.com/"),
    ("toolchain_github", "https://github.com/"),
    ("npm", "https://registry.npmjs.org/"),
];

/// Is `url` reachable? Any HTTP answer counts; a refused, filtered or timed-out connection does not (5 s limit).
fn source_reachable(url: &str) -> (bool, String) {
    let agent: ureq::Agent =
        mosio_telemetry::net::agent_config().http_status_as_error(false).timeout_global(Some(Duration::from_secs(5))).build().into();
    match agent.head(url).call() {
        Ok(r) => (true, format!("HTTP {}", r.status().as_u16())),
        Err(e) => (false, with_tls_hint(e.to_string())),
    }
}

/// A TLS error that names an unknown issuer means something between us and the host re-signs TLS (a proxy).
fn with_tls_hint(msg: String) -> String {
    if msg.contains("UnknownIssuer") {
        format!(
            "{msg} (a proxy is re-signing TLS; mosio uses the system certificate store, so install the proxy CA there or set SSL_CERT_FILE)"
        )
    } else {
        msg
    }
}

pub fn run(lock_path: &Path, mosio_home: Option<PathBuf>) -> Result<Report> {
    let lock: Value = serde_json::from_str(&std::fs::read_to_string(lock_path)?).context("parsing toolchain.lock.json")?;
    let repo = lock_path.parent().unwrap_or(Path::new("."));
    let home = mosio_home.or_else(|| std::env::var_os("MOSIO_HOME").map(PathBuf::from)).unwrap_or_else(|| repo.join(".mosio-home"));
    let mut checks = Vec::new();
    let mut add =
        |name: &str, status: &'static str, detail: String| checks.push(Check { name: name.into(), status, detail, code: None, fix: None });

    // --- Chromium (pinned, unmodified) ---
    let ch = &lock_for_host(&lock, "chrome_headless_shell");
    let chrome = chrome_path(&lock, &home)?;
    let mut chrome_sha = String::new();
    let sandbox_mode = crate::sandbox::mode();
    let sandbox_on = sandbox_mode == crate::sandbox::Mode::Required;
    let mut userns_probe = None;
    let mut userns_check = None;
    let mut libs_check = None;
    let chrome_ver = ch["version"].as_str().unwrap_or("").to_string();
    match sha256_file(&chrome) {
        Ok(s) => {
            let want = ch["binary_sha256"].as_str().unwrap_or("");
            add("chrome.binary_sha256", if s == want { "ok" } else { "fail" }, format!("{s} (lock {want})"));
            chrome_sha = s;
            // Linux: the system libraries the browser links against (a bare Debian lacks libnspr4, libnss3, ...)
            if cfg!(target_os = "linux")
                && let Some(missing) = crate::chrome_libs::missing(&chrome)
            {
                if missing.is_empty() {
                    libs_check = Some(Check {
                        name: "chrome.system_libs".into(),
                        status: "ok",
                        detail: "every shared library the browser needs is installed".into(),
                        code: None,
                        fix: None,
                    });
                } else {
                    libs_check = Some(Check {
                        name: "chrome.system_libs".into(),
                        status: "fail",
                        detail: format!("missing system libraries: {}", missing.join(", ")),
                        code: Some(crate::chrome_libs::CODE),
                        fix: Some(crate::chrome_libs::fix(&missing, crate::chrome_libs::Host::detect())),
                    });
                }
            }
            // The first start of a freshly installed browser can take far longer than any later one: macOS checks the
            // new binary (Gatekeeper/XProtect) and an Intel Mac under Rosetta translates it first (44 s on a CI Mac).
            // So it gets a long limit, and a timeout is tried once more (the second start is warm).
            let version = || run_limited(Command::new(&chrome).arg("--version"), CHROME_FIRST_START);
            let first = version();
            let timed_out = matches!(&first, Ok((false, out)) if out == "timeout");
            let r = if timed_out { version() } else { first };
            match r {
                Ok((true, out)) => add("chrome.version", if out.contains(&chrome_ver) { "ok" } else { "fail" }, out.trim().into()),
                Ok((false, out)) => add("chrome.version", "fail", out.trim().into()),
                Err(e) => add("chrome.version", "fail", e.to_string()),
            }
            // Probe the launch the way renders launch it. Auto: with the sandbox first (root skips that), then
            // without; the outcome is stored for later renders (`state/sandbox.json`).
            use crate::sandbox::{Mode, Outcome, Reason};
            let probe_launch = |sandbox: bool| {
                let mut pc = Command::new(&chrome);
                pc.args(["--headless", "--disable-gpu", "--dump-dom", "data:text/html,<p id=ok>sandbox-probe-ok</p>"]);
                if !sandbox {
                    pc.arg("--no-sandbox");
                }
                let r = run_limited(&mut pc, Duration::from_secs(30));
                let state = match &r {
                    Ok((true, out)) if out.contains("sandbox-probe-ok") => crate::userns::Probe::Launched,
                    Ok((_, out)) if crate::userns::is_sandbox_failure(out) => crate::userns::Probe::SandboxFailed,
                    _ => crate::userns::Probe::OtherFailure,
                };
                (r, state)
            };
            let fail_line = |r: &Result<(bool, String)>| match r {
                Ok((_, out)) => out
                    .lines()
                    .find(|l| l.contains("sandbox") || l.contains("root"))
                    .unwrap_or(out.lines().last().unwrap_or(""))
                    .trim()
                    .to_string(),
                Err(e) => e.to_string(),
            };
            let key = crate::sandbox::cache_key(&chrome);
            let restricted = crate::userns::is_restricted(&crate::userns::RealHost);
            let root = crate::sandbox::is_root();
            match crate::sandbox::mode() {
                Mode::Off => {
                    let (r, st) = probe_launch(false);
                    userns_probe = Some(st);
                    if st == crate::userns::Probe::Launched {
                        add("chrome.sandbox", "ok", "launched with --no-sandbox (MOSIO_SANDBOX=0: off on purpose, no warning)".into())
                    } else {
                        add("chrome.sandbox", "blocked", format!("launch with --no-sandbox failed: {}", fail_line(&r)))
                    }
                }
                Mode::Required if root => add("chrome.sandbox", "blocked", crate::sandbox::root_error()),
                Mode::Required => {
                    let (r, st) = probe_launch(true);
                    userns_probe = Some(st);
                    if st == crate::userns::Probe::Launched {
                        add("chrome.sandbox", "ok", "launched with the Chromium sandbox enabled (MOSIO_SANDBOX=1: required)".into())
                    } else {
                        add("chrome.sandbox", "blocked", format!("launch without --no-sandbox failed: {}", fail_line(&r)))
                    }
                }
                Mode::Auto => {
                    let sb = if root { None } else { Some(probe_launch(true)) };
                    let on = sb.as_ref().is_some_and(|(_, st)| *st == crate::userns::Probe::Launched);
                    userns_probe = Some(sb.as_ref().map_or(crate::userns::Probe::NotRun, |(_, st)| *st));
                    if on {
                        crate::sandbox::write_cache(&home, &key, Outcome::On);
                        add("chrome.sandbox", "ok", "sandbox: on (auto: launched with the Chromium sandbox enabled)".into());
                    } else {
                        let reason = match &sb {
                            None => Reason::Root,
                            Some((Ok((_, out)), _)) => crate::sandbox::reason_from_log(out, restricted).unwrap_or(Reason::Userns),
                            Some((Err(_), _)) => Reason::Userns,
                        };
                        let (r, st) = probe_launch(false);
                        if st == crate::userns::Probe::Launched {
                            crate::sandbox::write_cache(&home, &key, Outcome::Off(reason));
                            add(
                                "chrome.sandbox",
                                "info",
                                format!(
                                    "sandbox: off ({}) (auto: {}; renders launch with --no-sandbox and report W_NO_SANDBOX)",
                                    reason.as_str(),
                                    reason.explain()
                                ),
                            )
                        } else {
                            add("chrome.sandbox", "blocked", format!("launch with and without the sandbox failed: {}", fail_line(&r)))
                        }
                    }
                }
            }
        }
        Err(e) => {
            add("chrome.binary_sha256", "fail", format!("{e:#}"));
            // no browser to run `ldd` on: still say, in this first report, which system libraries to install after setup
            if cfg!(target_os = "linux") {
                let (detail, fix) = crate::chrome_libs::before_setup(crate::chrome_libs::Host::detect());
                libs_check = Some(Check { name: "chrome.system_libs".into(), status: "info", detail, code: None, fix: Some(fix) });
            }
        }
    }

    // --- the GPU a WebGL GPU profile would use: a Windows machine with a hardware adapter, a Linux one with several ---
    let hw = crate::gpu_pick::adapters().iter().filter(|a| !a.software).count();
    if !cfg!(target_os = "macos")
        && hw > usize::from(!cfg!(windows))
        && let Ok(env) = crate::render::Env::from_lock(lock_path)
        && let Some(s) = crate::gpu_pick::select(&env, "")
    {
        let renderer = s.renderer.as_deref().unwrap_or("unknown");
        let detail = match (&s.adapter, &s.warning) {
            (Some(a), None) => format!("{} ({} flags; WebGL renderer {renderer})", a.name, s.flag_set),
            (_, Some(w)) => format!("{w} (WebGL renderer {renderer})"),
            (None, None) => "no adapter chosen".into(),
        };
        add("gpu.adapter", if s.warning.is_none() && s.adapter.is_some() { "ok" } else { "info" }, detail);
    }

    // --- AppArmor and unprivileged user namespaces (only with the sandbox on; see userns.rs); a Linux kernel matter ---
    if cfg!(target_os = "linux") && sandbox_mode == crate::sandbox::Mode::Off {
        userns_check = Some(Check {
            name: "chrome.sandbox_userns".into(),
            status: "info",
            detail: "the Chromium sandbox is off on purpose (MOSIO_SANDBOX=0 or --no-sandbox), so AppArmor and user namespaces do not matter. A malicious page that exploits a Chromium bug runs as your user; unset MOSIO_SANDBOX (auto) or set MOSIO_SANDBOX=1 for HTML you did not write".into(),
            code: None,
            fix: None,
        });
    } else if cfg!(target_os = "linux") && sandbox_mode == crate::sandbox::Mode::Auto && crate::sandbox::is_root() {
        userns_check = Some(Check {
            name: "chrome.sandbox_root".into(),
            status: "info",
            detail: "running as root: Chromium cannot run its sandbox as root, so auto mode launches it with --no-sandbox and renders report W_NO_SANDBOX. For the sandbox run as a normal user: useradd -m mosio && su mosio -c 'MOSIO_HOME=/home/mosio/.mosio mosio render <project>'".into(),
            code: None,
            fix: None,
        });
    } else if cfg!(target_os = "linux") {
        let probe = userns_probe.unwrap_or(crate::userns::Probe::NotRun);
        let a = crate::userns::assess(&crate::userns::RealHost, &chrome, probe);
        use crate::userns::State;
        let (status, code) = match a.state {
            State::NotApplicable | State::Ok => (if a.state == State::Ok { "ok" } else { "info" }, None),
            State::Unverified => ("info", None),
            // auto mode falls back to --no-sandbox, so a blocked sandbox is information there, a failure when required
            State::Blocked if sandbox_on => ("fail", Some(crate::userns::CODE)),
            State::Blocked => ("info", None),
        };
        userns_check = Some(Check { name: "chrome.sandbox_userns".into(), status, detail: a.detail, code, fix: a.fix });
    }

    // --- FFmpeg (separate process) ---
    let ff = &lock["ffmpeg"];
    let ff_static = lock_for_host(&lock, "ffmpeg.static");
    let mut ffmpeg_build_id = String::new();
    match crate::ffjob::run(
        crate::childenv::command("ffmpeg").args(["-hide_banner", "-version"]),
        "ffmpeg -version",
        Duration::from_secs(20),
    ) {
        Ok(o) => {
            let first = String::from_utf8_lossy(&o.stdout).lines().next().unwrap_or("").to_string();
            // the pinned Debian package (Linux only), or the pinned static build for this platform that `mosio setup`
            // downloads (`ffmpeg.static`)
            let debian = if cfg!(target_os = "linux") { ff } else { &Value::Null };
            let wants: Vec<&str> = [&debian["version_line"], &ff_static["version_line"]].iter().filter_map(|v| v.as_str()).collect();
            let want = wants.join(" | ");
            add("ffmpeg.version", if wants.iter().any(|w| first.starts_with(w)) { "ok" } else { "fail" }, format!("{first} (lock {want})"));
            let bc = crate::ffjob::run(
                crate::childenv::command("ffmpeg").args(["-hide_banner", "-buildconf"]),
                "ffmpeg -buildconf",
                Duration::from_secs(20),
            )?;
            let bc_sha = sha256_bytes(&bc.stdout);
            let want_bcs: Vec<&str> =
                [&debian["buildconf_sha256"], &ff_static["buildconf_sha256"]].iter().filter_map(|v| v.as_str()).collect();
            // a platform build whose -buildconf hash is not in the lock yet: the binary itself is pinned by SHA-256
            let unmeasured =
                ff_static["buildconf_sha256"].is_null() && ff_static["version_line"].as_str().is_some_and(|w| first.starts_with(w));
            add(
                "ffmpeg.buildconf_sha256",
                if want_bcs.contains(&bc_sha.as_str()) {
                    "ok"
                } else if unmeasured {
                    "info"
                } else {
                    "fail"
                },
                format!("{bc_sha} (lock {})", if unmeasured { "not measured for this platform yet".into() } else { want_bcs.join(" | ") }),
            );
            let gpl = String::from_utf8_lossy(&bc.stdout).contains("--enable-gpl");
            add(
                "ffmpeg.license",
                "info",
                if gpl { "GPL build (--enable-gpl): review licence obligations before distribution".into() } else { "LGPL build".into() },
            );
            ffmpeg_build_id = sha256_bytes(format!("{first}\n{bc_sha}").as_bytes());
            let enc = String::from_utf8_lossy(
                &crate::ffjob::run(
                    crate::childenv::command("ffmpeg").args(["-hide_banner", "-encoders"]),
                    "ffmpeg -encoders",
                    Duration::from_secs(20),
                )?
                .stdout,
            )
            .to_string();
            let have = |name: &str| enc.lines().any(|l| l.split_whitespace().nth(1) == Some(name));
            let req: Vec<&str> =
                ff["required_encoders"].as_array().map(|a| a.iter().filter_map(|v| v.as_str()).collect()).unwrap_or_default();
            let missing: Vec<&str> = req.iter().copied().filter(|e| !have(e)).collect();
            add(
                "ffmpeg.encoders",
                if missing.is_empty() { "ok" } else { "fail" },
                if missing.is_empty() { req.join(",") } else { format!("missing: {}", missing.join(",")) },
            );
            // Encode capability: trial open, never trust the encoder list alone.
            // the hardware encoders this OS can have
            let hw: &[(&str, &str)] = if cfg!(windows) {
                &[("encode.h264_nvenc", "h264_nvenc"), ("encode.h264_qsv", "h264_qsv")]
            } else if cfg!(target_os = "macos") {
                &[("encode.h264_videotoolbox", "h264_videotoolbox")]
            } else {
                &[("encode.h264_nvenc", "h264_nvenc"), ("encode.h264_vaapi", "h264_vaapi")]
            };
            for &(name, codec) in std::iter::once(&("encode.libx264", "libx264")).chain(hw) {
                if !have(codec) {
                    add(name, "info", "not built in".into());
                    continue;
                }
                let r = run_limited(
                    crate::childenv::command("ffmpeg").args([
                        "-hide_banner",
                        "-loglevel",
                        "error",
                        "-nostdin",
                        "-f",
                        "lavfi",
                        "-i",
                        "testsrc2=s=256x144:d=0.1",
                        "-c:v",
                        codec,
                        "-f",
                        "null",
                        "-",
                    ]),
                    Duration::from_secs(30),
                )?;
                let status = match (codec, r.0) {
                    ("libx264", true) => "ok",
                    ("libx264", false) => "fail",
                    (_, true) => "info",
                    (_, false) => "info",
                };
                add(
                    name,
                    status,
                    if r.0 { "trial open OK".into() } else { format!("trial open failed: {}", r.1.lines().last().unwrap_or("").trim()) },
                );
            }
        }
        Err(e) => add("ffmpeg.version", "fail", format!("ffmpeg not runnable: {e:#}")),
    }

    // --- optional libraries ---
    if let Some(libs) = lock["libraries"].as_object() {
        for (name, l) in libs {
            let ver = l["version"].as_str().unwrap_or("?");
            // `file_at` = path below the library root for whole-tree libraries (three: build/three.module.js)
            let file = match l["file_at"].as_str() {
                Some(f) => PathBuf::from(f),
                None => Path::new(l["file_in_tarball"].as_str().unwrap_or("")).file_name().map(PathBuf::from).unwrap_or_default(),
            };
            let p = home.join("lib").join(format!("{name}@{ver}")).join(file);
            match sha256_file(&p) {
                Ok(s) if Some(s.as_str()) == l["file_sha256"].as_str() => {
                    add(&format!("lib.{name}"), "ok", format!("{name}@{ver} (optional)"))
                }
                Ok(s) => add(&format!("lib.{name}"), "fail", format!("sha256 {s} does not match lock")),
                Err(_) => add(&format!("lib.{name}"), "info", format!("{name}@{ver} not installed (optional)")),
            }
        }
    }

    // --- optional cutout toolchain (ONNX Runtime + models) ---
    if lock.get("cutout").is_some() {
        for (name, status, detail) in crate::cutout::doctor_checks(&lock, &home) {
            add(&name, status, detail);
        }
    }

    // --- optional sound-effects pack ---
    if lock.get("sfx").is_some() {
        for (name, status, detail) in crate::sfx::doctor_checks(&lock, &home) {
            add(&name, status, detail);
        }
    }

    // --- fonts used by asset generation: a system package, or the pinned Inter that `mosio setup` downloads ---
    match Command::new("fc-list").arg(":family=Inter").output() {
        Ok(o) if !o.stdout.is_empty() => add("fonts.inter", "ok", format!("{} faces", String::from_utf8_lossy(&o.stdout).lines().count())),
        _ => {
            let f = &lock["fonts"]["download"];
            let want = f["file_sha256"].as_str().unwrap_or("");
            let file = home.join("fonts").join(f["file"].as_str().unwrap_or("InterVariable.ttf"));
            match sha256_file(&file) {
                Ok(s) if !want.is_empty() && s == want => add("fonts.inter", "ok", format!("{} (pinned download)", file.display())),
                _ => add("fonts.inter", "fail", "Inter is neither installed (fonts-inter) nor downloaded".into()),
            }
        }
    }
    // --- emoji (Linux): fonts-noto-color-emoji, or the pinned file `mosio setup` downloads; without either every emoji
    // in a scene renders as an empty box. Windows and macOS have a system emoji font. Info only: renders still work.
    if cfg!(target_os = "linux")
        && let Some(e) = lock["fonts"].get("emoji")
    {
        let family = e["family"].as_str().unwrap_or("Noto Color Emoji");
        let file = home.join("fonts").join(e["file"].as_str().unwrap_or("NotoColorEmoji.ttf"));
        match Command::new("fc-list").arg(format!(":family={family}")).output() {
            Ok(o) if !o.stdout.is_empty() => add("fonts.emoji", "ok", format!("{family} (system)")),
            _ if sha256_file(&file).is_ok_and(|s| Some(s.as_str()) == e["file_sha256"].as_str()) => {
                add("fonts.emoji", "ok", format!("{} (pinned download)", file.display()))
            }
            _ => add(
                "fonts.emoji",
                "info",
                "no emoji font: emoji render as empty boxes (install fonts-noto-color-emoji or run `mosio setup`)".into(),
            ),
        }
    }
    add("gpu.raster", "info", "default SwiftShader (CPU)".into());

    // --- where the toolchain comes from: a blocked source only slows `mosio setup`, so this reports and never fails ---
    let probes: Vec<(bool, String)> = std::thread::scope(|sc| {
        let mut hs = Vec::new();
        for (_, url) in SOURCES.iter() {
            hs.push(sc.spawn(|| source_reachable(url)));
        }
        hs.into_iter().map(|h| h.join().unwrap_or((false, "probe panicked".into()))).collect()
    });
    for ((name, url), (ok, detail)) in SOURCES.iter().zip(probes) {
        checks.push(Check {
            name: format!("sources.{name}"),
            status: "info",
            detail: format!("{url}: {}{detail}", if ok { "reachable" } else { "NOT reachable: " }),
            code: None,
            fix: None,
        });
    }

    // the library finding sits right after the browser binary check, before the launches it explains
    if let Some(c) = libs_check {
        let at = checks.iter().position(|c| c.name == "chrome.binary_sha256").map_or(0, |i| i + 1);
        checks.insert(at, c);
    }
    // the finding sits right after the browser checks it explains
    if let Some(c) = userns_check {
        let at = checks.iter().rposition(|c| c.name.starts_with("chrome.")).map_or(0, |i| i + 1);
        checks.insert(at, c);
    }
    // what each missing piece needs: `mosio setup` (npm install) or the bootstrap script (checkout)
    for c in &mut checks {
        if c.status == "fail" && c.fix.is_none() {
            let setup =
                "run `mosio setup` (npm install; downloads the pinned toolchain into $MOSIO_HOME), or scripts/bootstrap.sh in a checkout";
            c.fix = match c.name.as_str() {
                "chrome.binary_sha256" | "ffmpeg.version" | "ffmpeg.buildconf_sha256" | "ffmpeg.encoders" | "fonts.inter" => {
                    Some(setup.into())
                }
                _ => None,
            };
        }
    }
    let ok = !checks.iter().any(|c| c.status == "fail");
    // the same value a render reports (and keys its cache with): it also covers the flags, runtime and libraries
    let renderer_fingerprint = crate::render::renderer_fingerprint(&chrome_ver, &chrome_sha);
    Ok(Report { ok, lock: lock_path.to_path_buf(), mosio_home: home, chrome_path: chrome, renderer_fingerprint, ffmpeg_build_id, checks })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    #[test]
    fn the_lock_resolves_for_this_platform() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../toolchain.lock.json");
        let lock: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        let top = &lock["chrome_headless_shell"];
        let c = lock_for_host(&lock, "chrome_headless_shell");
        assert_eq!(c["version"], top["version"], "one Chromium build for every platform");
        let s = lock_for_host(&lock, "ffmpeg.static");
        assert_eq!(s["version"], lock["ffmpeg"]["static"]["version"], "one FFmpeg release for every platform");
        match CFT_PLATFORM {
            None => assert_eq!(c, *top),
            Some(k) if top["platforms"].get(k).is_some() => {
                assert!(c["url"].as_str().unwrap().contains(&format!("/{k}/")));
                assert_ne!(c["binary_sha256"], top["binary_sha256"]);
                assert_ne!(s["ffmpeg"]["binary_sha256"], lock["ffmpeg"]["static"]["ffmpeg"]["binary_sha256"]);
            }
            Some(_) => {}
        }
    }

    #[test]
    fn home_ffmpeg_goes_first_on_path() {
        let rest = std::env::join_paths(["/usr/bin", "/bin"]).unwrap();
        let p = path_with_front(Path::new("/h/ffmpeg/bin"), Some(&rest)).unwrap();
        let parts: Vec<PathBuf> = std::env::split_paths(&p).collect();
        assert_eq!(parts, [PathBuf::from("/h/ffmpeg/bin"), PathBuf::from("/usr/bin"), PathBuf::from("/bin")]);
        let again = path_with_front(Path::new("/h/ffmpeg/bin"), Some(&p)).unwrap();
        assert_eq!(again, p, "adopting twice changes nothing");
        let only = path_with_front(Path::new("/h/ffmpeg/bin"), None).unwrap();
        assert_eq!(only, OsStr::new("/h/ffmpeg/bin"));
    }
}
