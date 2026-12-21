//! Opt-in error reporting for the Mosio binaries (`mosio`, `mosio-agent`), through Sentry.
//!
//! * **Lean.** There is no Sentry client: nothing is initialised at start and no thread runs. Only when a reportable
//!   failure or a panic happens is one event built, scrubbed, wrapped in one envelope and POSTed synchronously (bounded by
//!   [`FLUSH_TIMEOUT`]) to the DSN's envelope endpoint.
//! * **Off by default.** Nothing is sent unless a DSN is configured: `MOSIO_SENTRY_DSN` at run time, or the optional
//!   `MOSIO_SENTRY_DSN_BUILD` given at compile time (release builds bake in the project's DSN). `MOSIO_TELEMETRY=off` or
//!   `DO_NOT_TRACK=1` always disables. See [`Config::from_env`].
//! * **Allow-listed.** Only internal or unexpected failures are reported (see [`allow`]); validation of a user's project
//!   never is.
//! * **Scrubbed.** Every event passes [`scrub::event`] before it is sent: no paths, env values, tokens, project text, hostnames
//!   or request data leave the machine (see [`scrub`] and `docs/TELEMETRY.md`).
//! * **Bounded.** The request is cut off after [`FLUSH_TIMEOUT`], so an offline machine never hangs the CLI.

pub mod allow;
pub mod net;
pub mod notice;
pub mod scrub;
pub mod secrets;

use sentry_types::Dsn;
use sentry_types::protocol::v7::Envelope;
use sentry_types::protocol::v7::{ClientSdkInfo, Context, Event, Exception, Level, Mechanism, OsContext};
use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub use allow::is_reportable;

pub const ENV_DSN: &str = "MOSIO_SENTRY_DSN";
pub const ENV_ENVIRONMENT: &str = "MOSIO_SENTRY_ENV";
pub const ENV_SAMPLE_RATE: &str = "MOSIO_SENTRY_SAMPLE_RATE";
/// `off` (also `0`, `false`, `no`) disables reporting whatever DSN is set.
pub const ENV_TELEMETRY: &str = "MOSIO_TELEMETRY";
/// The cross-tool opt-out (<https://consoledonottrack.com>): any value but empty, `0` or `false` disables reporting.
pub const ENV_DO_NOT_TRACK: &str = "DO_NOT_TRACK";
/// DSN baked in at compile time (`MOSIO_SENTRY_DSN_BUILD`), the default when `MOSIO_SENTRY_DSN` is not set.
pub const BUILD_DSN: Option<&str> = option_env!("MOSIO_SENTRY_DSN_BUILD");
/// Runtime commit of the Mosio core, shared with the Studio host and page; when set it names the release.
pub const ENV_CORE_COMMIT: &str = "MOSIO_CORE_COMMIT";

/// Upper bound on the whole request (connect, send, reply), so an offline machine never hangs the CLI.
pub const FLUSH_TIMEOUT: Duration = Duration::from_secs(2);

/// The version this binary reports everywhere (`--version`, `doctor`, results, Sentry release): the release workflow's
/// `MOSIO_RELEASE_VERSION` (e.g. `0.1.0-next.7`, the npm package version) when set at build time, else the crate's
/// `CARGO_PKG_VERSION`. A macro so `option_env!`/`env!` are read in the calling crate.
#[macro_export]
macro_rules! release_version {
    () => {
        match option_env!("MOSIO_RELEASE_VERSION") {
            Some(v) if !v.is_empty() => v,
            _ => env!("CARGO_PKG_VERSION"),
        }
    };
}

/// Short git sha of the build, when the build had one (`MOSIO_GIT_SHA` or a git checkout).
pub const GIT_SHA: Option<&str> = option_env!("MOSIO_BUILD_GIT_SHA");
/// Commit date of the build (`YYYY-MM-DD`), when the build had one (`MOSIO_BUILD_DATE` or a git checkout).
pub const BUILD_DATE: Option<&str> = option_env!("MOSIO_BUILD_DATE");

/// `VERSION (sha, date)` for `--version`: two builds that both say 0.1.0 still tell apart. Parts the build did not
/// have are left out (`0.1.0` alone from a source archive).
pub fn version_long(version: &str) -> String {
    let parts: Vec<&str> = [GIT_SHA.map(|s| &s[..s.len().min(7)]), BUILD_DATE].into_iter().flatten().collect();
    if parts.is_empty() { version.to_string() } else { format!("{version} ({})", parts.join(", ")) }
}

static ENABLED: AtomicBool = AtomicBool::new(false);
static COMMAND: OnceLock<String> = OnceLock::new();
static STATE: OnceLock<State> = OnceLock::new();

/// What a send needs, kept from `init`. The DSN stays a string until a send: parsing it (`url`) is left to the failure
/// path, so a run that never fails pays nothing for reporting being on.
struct State {
    dsn: String,
    environment: String,
    sample_rate: f32,
    release: String,
    component: &'static str,
    version: &'static str,
}

/// What the environment (and the build) asks for. `None` from [`Config::from_env_with`] means reporting is off.
#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub dsn: String,
    pub environment: String,
    /// Fraction of events kept, 0.0..=1.0.
    pub sample_rate: f32,
}

impl Config {
    pub fn from_env() -> Option<Config> {
        Config::from_env_with(|k| std::env::var(k).ok())
    }

    /// Read the configuration through `get` (a stand-in for the environment in tests). No DSN (runtime or build), an
    /// unparsable DSN, `MOSIO_TELEMETRY=off` or `DO_NOT_TRACK=1` means off. An invalid sample rate is ignored (1.0).
    pub fn from_env_with(get: impl Fn(&str) -> Option<String>) -> Option<Config> {
        if opted_out(&get) {
            return None;
        }
        let runtime = get(ENV_DSN).map(|d| d.trim().to_string()).filter(|d| !d.is_empty());
        let dsn = runtime.or_else(|| BUILD_DSN.map(|d| d.trim().to_string()).filter(|d| !d.is_empty()))?;
        if !looks_like_dsn(&dsn) {
            return None;
        }
        let environment = get(ENV_ENVIRONMENT)
            .map(|e| e.trim().to_string())
            .filter(|e| !e.is_empty())
            .unwrap_or_else(|| if cfg!(debug_assertions) { "development" } else { "production" }.to_string());
        let sample_rate =
            get(ENV_SAMPLE_RATE).and_then(|r| r.trim().parse::<f32>().ok()).filter(|r| (0.0..=1.0).contains(r)).unwrap_or(1.0);
        Some(Config { dsn, environment, sample_rate })
    }
}

/// The shape of a DSN (`http[s]://<key>@<host>[:port][/path]/<project id>`), checked without the `url` parser so that
/// starting with reporting on costs nothing; the full parse happens when an event is sent, and a DSN that passes this
/// but not that sends nothing.
fn looks_like_dsn(dsn: &str) -> bool {
    let Some(rest) = dsn.strip_prefix("https://").or_else(|| dsn.strip_prefix("http://")) else { return false };
    let Some((key, host_path)) = rest.split_once('@') else { return false };
    let Some((host, path)) = host_path.split_once('/') else { return false };
    let project = path.rsplit('/').next().unwrap_or("");
    !key.is_empty()
        && !key.contains(['/', ' '])
        && !host.is_empty()
        && !host.contains(' ')
        && !project.is_empty()
        && project.bytes().all(|b| b.is_ascii_digit())
}

/// The user turned reporting off: `MOSIO_TELEMETRY` is `off`/`0`/`false`/`no`, or `DO_NOT_TRACK` is set to anything but
/// empty, `0` or `false`. Either wins over every DSN, the built-in one included.
pub fn opted_out(get: impl Fn(&str) -> Option<String>) -> bool {
    let val = |k: &str| get(k).map(|v| v.trim().to_ascii_lowercase());
    val(ENV_TELEMETRY).is_some_and(|v| matches!(v.as_str(), "off" | "0" | "false" | "no"))
        || val(ENV_DO_NOT_TRACK).is_some_and(|v| !matches!(v.as_str(), "" | "0" | "false"))
}

/// `mosio@0.1.0+abcdef1234` (version plus git sha when known).
pub fn release_name(component: &str, version: &str, sha: Option<&str>) -> String {
    match sha {
        Some(s) => format!("{component}@{version}+{s}"),
        None => format!("{component}@{version}"),
    }
}

/// The release name. A non-empty hex `core_commit` (the runtime `MOSIO_CORE_COMMIT`) gives `mosio@<commit>` for every binary,
/// so events line up with the Studio host and page; the binary stays visible in the `component` tag. Otherwise
/// [`release_name`] (`<component>@<version>[+<sha>]`).
pub fn resolve_release(component: &str, version: &str, sha: Option<&str>, core_commit: Option<&str>) -> String {
    match core_commit.map(str::trim).filter(|c| !c.is_empty() && c.bytes().all(|b| b.is_ascii_hexdigit())) {
        Some(c) => format!("mosio@{c}"),
        None => release_name(component, version, sha),
    }
}

/// Returned by [`init`]. Holds nothing and does nothing on drop; kept so `main` can hold it for the whole run.
#[must_use]
pub struct Guard {
    active: bool,
}

impl Guard {
    pub fn is_active(&self) -> bool {
        self.active
    }
}

/// Enable reporting if (and only if) the environment or the build asks for it. No client, no thread: this only records
/// the configuration and chains a panic hook that sends one event. Call after the program's own panic hook is installed:
/// the new hook runs the previous one first.
pub fn init(component: &'static str, version: &'static str) -> Guard {
    match Config::from_env() {
        Some(cfg) => {
            let core = std::env::var(ENV_CORE_COMMIT).ok();
            init_with(&cfg, component, version, &resolve_release(component, version, GIT_SHA, core.as_deref()))
        }
        None => {
            if std::env::var_os(ENV_DSN).is_some_and(|v| !v.is_empty()) && !opted_out(|k| std::env::var(k).ok()) {
                eprintln!("{component}: {ENV_DSN} is not a valid DSN; error reporting stays off");
            }
            Guard { active: false }
        }
    }
}

/// Enable reporting with an explicit configuration (tests, embedding). `install_panic_hook` is off in tests.
pub fn init_with(cfg: &Config, component: &'static str, version: &'static str, release: &str) -> Guard {
    if !looks_like_dsn(&cfg.dsn) {
        return Guard { active: false };
    }
    let state = State {
        dsn: cfg.dsn.clone(),
        environment: cfg.environment.clone(),
        sample_rate: cfg.sample_rate,
        release: release.to_string(),
        component,
        version,
    };
    if STATE.set(state).is_err() {
        return Guard { active: is_enabled() };
    }
    ENABLED.store(true, Ordering::SeqCst);
    Guard { active: true }
}

/// Chain a panic hook that reports the panic (after the previous hook ran). Done by [`init`]'s callers once; reporting
/// must be enabled.
pub fn install_panic_hook() {
    if !is_enabled() {
        return;
    }
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        prev(info);
        static ONCE: AtomicBool = AtomicBool::new(false);
        if ONCE.swap(true, Ordering::SeqCst) {
            return;
        }
        let msg = info
            .payload()
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| info.payload().downcast_ref::<&str>().copied())
            .unwrap_or("panic");
        send_panic(msg);
    }));
}

pub fn is_enabled() -> bool {
    ENABLED.load(Ordering::SeqCst)
}

/// Name the command being run (`render`, `media cutout`, `serve`, ...); it becomes the `command` tag. No-op when off.
pub fn set_command(name: &str) {
    if is_enabled() {
        let _ = COMMAND.set(name.to_string());
    }
}

/// Report a top-level command failure that ended in `code`. Sends only when reporting is on and the code is on the
/// allow-list ([`allow::is_reportable`]); the error text is never sent, only the code, command, version and OS.
/// Synchronous (at most [`FLUSH_TIMEOUT`]). Returns whether an event was sent (or attempted).
pub fn report_failure(code: &str) -> bool {
    if !is_enabled() || !is_reportable(code) {
        return false;
    }
    let Some(st) = STATE.get() else { return false };
    let command = COMMAND.get().map(String::as_str).unwrap_or("unknown");
    let mut event = base_event(st, Some(code), Some(command));
    event.message = Some(format!("{code}: {} {command} failed", st.component));
    event.fingerprint = Cow::Owned(vec![Cow::Owned(code.to_string()), Cow::Owned(format!("{} {command}", st.component))]);
    send(st, event)
}

/// A no-op, kept for callers: nothing is queued, every event is sent as it happens.
pub fn flush() {}

/// Report a panic message directly (what the panic hook does); public for tests.
pub fn report_panic_message(msg: &str) {
    send_panic(msg);
}

fn send_panic(msg: &str) {
    let Some(st) = STATE.get() else { return };
    let command = COMMAND.get().map(String::as_str);
    let mut event = base_event(st, None, command);
    event.exception.values.push(Exception {
        ty: "panic".into(),
        value: Some(msg.to_string()),
        mechanism: Some(Mechanism { ty: "panic".into(), handled: Some(false), ..Default::default() }),
        ..Default::default()
    });
    send(st, event);
}

fn base_event(st: &State, code: Option<&str>, command: Option<&str>) -> Event<'static> {
    let mut e = Event {
        level: Level::Error,
        release: Some(st.release.clone().into()),
        environment: Some(st.environment.clone().into()),
        platform: "native".into(),
        sdk: Some(Cow::Owned(ClientSdkInfo {
            name: "mosio-telemetry".into(),
            version: env!("CARGO_PKG_VERSION").into(),
            integrations: Vec::new(),
            packages: Vec::new(),
        })),
        ..Default::default()
    };
    let tags = [
        ("component", Some(st.component)),
        ("mosio_version", Some(st.version)),
        ("os", Some(std::env::consts::OS)),
        ("arch", Some(std::env::consts::ARCH)),
        ("error_code", code),
        ("command", command),
    ];
    for (k, v) in tags {
        if let Some(v) = v {
            e.tags.insert(k.to_string(), v.to_string());
        }
    }
    e.contexts.insert("os".into(), Context::Os(Box::new(OsContext { name: Some(std::env::consts::OS.into()), ..Default::default() })));
    e
}

/// Scrub, apply the sample rate, wrap in one envelope and POST it once. Never panics, never retries.
fn send(st: &State, event: Event<'static>) -> bool {
    if st.sample_rate < 1.0 && sample() >= st.sample_rate {
        return false;
    }
    let Some(event) = scrub::event(&scrub::Scrubber::from_env(), event) else { return false };
    let mut env = Envelope::new();
    env.add_item(event);
    let mut body = Vec::new();
    if env.to_writer(&mut body).is_err() {
        return false;
    }
    let path = backoff_path();
    let now = unix_now();
    if path.as_deref().is_some_and(|p| backing_off(p, now)) {
        return false;
    }
    if let Some(secs) = post(st, &body)
        && let Some(p) = path
    {
        write_backoff(&p, now.saturating_add(secs));
    }
    true
}

/// POST once. Returns how many seconds to stay quiet when Sentry asked us to (429, `Retry-After`,
/// `X-Sentry-Rate-Limits`). A 413 is just dropped: never retried.
fn post(st: &State, body: &[u8]) -> Option<u64> {
    let dsn = Dsn::from_str(&st.dsn).ok()?;
    let agent: ureq::Agent = crate::net::agent_config().timeout_global(Some(FLUSH_TIMEOUT)).http_status_as_error(false).build().into();
    let resp = agent
        .post(dsn.envelope_api_url().as_str())
        .header("X-Sentry-Auth", dsn.to_auth(Some(concat!("mosio-telemetry/", env!("CARGO_PKG_VERSION")))).to_string())
        .header("Content-Type", "application/x-sentry-envelope")
        .send(body)
        .ok()?;
    let header = |n: &str| resp.headers().get(n).and_then(|v| v.to_str().ok());
    backoff_secs(resp.status().as_u16(), header("retry-after"), header("x-sentry-rate-limits"))
}

/// Longest we ever stay quiet, whatever the server or the marker file says.
pub const MAX_BACKOFF: Duration = Duration::from_secs(24 * 60 * 60);
/// Used for a 429 that names no delay.
const DEFAULT_BACKOFF_SECS: u64 = 60;
const BACKOFF_FILE: &str = "telemetry-backoff";

/// `Retry-After` as seconds (whole or fractional, rounded up). HTTP dates are not used by Sentry and are ignored.
fn parse_retry_after(v: &str) -> Option<u64> {
    let f = v.trim().parse::<f64>().ok().filter(|f| f.is_finite() && *f >= 0.0)?;
    Some(f.ceil() as u64)
}

/// `X-Sentry-Rate-Limits`: `quota:categories:scope:reason[:namespaces]`, comma separated. A limit applies to error events
/// when its category list is empty (everything) or names `error`. Returns the longest such limit in seconds.
fn parse_rate_limits(v: &str) -> Option<u64> {
    v.split(',')
        .filter_map(|part| {
            let mut f = part.trim().split(':');
            let secs = parse_retry_after(f.next()?)?;
            let cats = f.next().unwrap_or("");
            (cats.trim().is_empty() || cats.split(';').any(|c| c.trim() == "error")).then_some(secs)
        })
        .max()
}

/// Seconds to stay quiet after a response, capped at [`MAX_BACKOFF`]; `None` when no backoff is asked for.
fn backoff_secs(status: u16, retry_after: Option<&str>, rate_limits: Option<&str>) -> Option<u64> {
    let from_limits = rate_limits.and_then(parse_rate_limits);
    let secs = match (from_limits, retry_after.and_then(parse_retry_after)) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (a, b) => a.or(b),
    };
    // rate-limit headers that apply only to other categories, on a non-429, ask nothing of us
    let secs = secs.or((status == 429).then_some(DEFAULT_BACKOFF_SECS))?;
    (secs > 0).then_some(secs.min(MAX_BACKOFF.as_secs()))
}

fn unix_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// The CLI's per-user cache directory: `$MOSIO_HOME`, else `$XDG_CACHE_HOME/mosio`, else `~/.cache/mosio`.
pub(crate) fn state_dir() -> Option<PathBuf> {
    let var = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    var("MOSIO_HOME")
        .or_else(|| var("XDG_CACHE_HOME").filter(|p| p.is_absolute()).map(|p| p.join("mosio")))
        .or_else(|| var("HOME").or_else(|| var("USERPROFILE")).map(|h| h.join(".cache/mosio")))
}

/// The backoff marker file in [`state_dir`].
fn backoff_path() -> Option<PathBuf> {
    Some(state_dir()?.join(BACKOFF_FILE))
}

/// True while the marker holds a time in the future. A missing, corrupt or absurd (more than [`MAX_BACKOFF`] ahead) marker
/// is ignored.
fn backing_off(path: &Path, now: u64) -> bool {
    let Some(until) = std::fs::read_to_string(path).ok().and_then(|t| t.trim().parse::<u64>().ok()) else { return false };
    until > now && until - now <= MAX_BACKOFF.as_secs()
}

/// Write the marker atomically (temp file, then rename). Errors are ignored.
fn write_backoff(path: &Path, until: u64) {
    let Some(dir) = path.parent() else { return };
    let _ = std::fs::create_dir_all(dir);
    let tmp = dir.join(format!("{BACKOFF_FILE}.{}.tmp", std::process::id()));
    if std::fs::write(&tmp, until.to_string()).is_err() || std::fs::rename(&tmp, path).is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
}

/// A number in 0.0..1.0 from the event-id generator, so no extra dependency.
fn sample() -> f32 {
    let id = Event::default().event_id;
    let b = id.as_bytes();
    u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f32 / u32::MAX as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |k| pairs.iter().find(|(n, _)| *n == k).map(|(_, v)| v.to_string())
    }
    const DSN: &str = "https://abc123@o1.ingest.example.io/42";

    #[test]
    fn off_without_a_dsn() {
        assert_eq!(Config::from_env_with(env(&[])), None);
        assert_eq!(Config::from_env_with(env(&[(ENV_DSN, "")])), None);
        assert_eq!(Config::from_env_with(env(&[(ENV_DSN, "  ")])), None);
        // the other variables alone never turn it on
        assert_eq!(Config::from_env_with(env(&[(ENV_ENVIRONMENT, "prod"), (ENV_SAMPLE_RATE, "1")])), None);
    }

    #[test]
    fn opt_out_wins_over_any_dsn() {
        for v in ["off", " OFF ", "0", "false", "no"] {
            assert_eq!(Config::from_env_with(env(&[(ENV_DSN, DSN), (ENV_TELEMETRY, v)])), None, "MOSIO_TELEMETRY={v}");
        }
        for v in ["1", "true", "yes", " TRUE "] {
            assert_eq!(Config::from_env_with(env(&[(ENV_DSN, DSN), (ENV_DO_NOT_TRACK, v)])), None, "DO_NOT_TRACK={v}");
        }
        // an empty, `0` or `false` DO_NOT_TRACK and a non-off MOSIO_TELEMETRY leave it on
        for v in ["", "0", "false"] {
            assert!(Config::from_env_with(env(&[(ENV_DSN, DSN), (ENV_DO_NOT_TRACK, v)])).is_some(), "DO_NOT_TRACK={v:?}");
        }
        assert!(Config::from_env_with(env(&[(ENV_DSN, DSN), (ENV_TELEMETRY, "on")])).is_some());
    }

    #[test]
    fn off_with_an_invalid_dsn() {
        assert_eq!(Config::from_env_with(env(&[(ENV_DSN, "not a dsn")])), None);
        for bad in [
            "https://o1.ingest.example.io/42",
            "https://key@o1.ingest.example.io",
            "https://key@host/abc",
            "ftp://key@host/1",
            "https://@host/1",
        ] {
            assert_eq!(Config::from_env_with(env(&[(ENV_DSN, bad)])), None, "{bad}");
        }
        // every shape the cheap check accepts is one the real parser accepts too
        for good in [DSN, "http://k@127.0.0.1:9000/7", "https://k@sentry.example.com/sub/path/12"] {
            assert!(Config::from_env_with(env(&[(ENV_DSN, good)])).is_some(), "{good}");
            assert!(Dsn::from_str(good).is_ok(), "{good}");
        }
    }

    #[test]
    fn reads_environment_and_sample_rate() {
        let c = Config::from_env_with(env(&[(ENV_DSN, DSN), (ENV_ENVIRONMENT, " staging "), (ENV_SAMPLE_RATE, "0.25")])).unwrap();
        assert_eq!((c.environment.as_str(), c.sample_rate), ("staging", 0.25));
        let d = Config::from_env_with(env(&[(ENV_DSN, DSN)])).unwrap();
        assert_eq!(d.sample_rate, 1.0);
        assert!(!d.environment.is_empty());
        for bad in ["2", "-1", "nan", "abc", ""] {
            assert_eq!(Config::from_env_with(env(&[(ENV_DSN, DSN), (ENV_SAMPLE_RATE, bad)])).unwrap().sample_rate, 1.0, "{bad}");
        }
    }

    #[test]
    fn core_commit_names_the_release_for_both_binaries() {
        for c in ["mosio", "mosio-agent"] {
            assert_eq!(resolve_release(c, "1.0.0", Some("abc123"), Some("0123abcdef")), "mosio@0123abcdef");
            assert_eq!(resolve_release(c, "1.0.0", None, Some(" 0123ABCDEF \n")), "mosio@0123ABCDEF");
        }
    }

    #[test]
    fn without_a_usable_core_commit_the_release_is_version_and_sha() {
        for bad in [None, Some(""), Some("  "), Some("not-hex"), Some("abc123 ; x")] {
            assert_eq!(resolve_release("mosio-agent", "1.0.0", Some("abc123"), bad), "mosio-agent@1.0.0+abc123");
            assert_eq!(resolve_release("mosio", "1.0.0", None, bad), "mosio@1.0.0");
        }
    }

    #[test]
    fn release_has_version_and_optional_sha() {
        assert_eq!(release_name("mosio", "1.0.0", Some("abc123")), "mosio@1.0.0+abc123");
        assert_eq!(release_name("mosio-agent", "1.0.0", None), "mosio-agent@1.0.0");
    }

    #[test]
    fn nothing_is_active_or_sent_when_off() {
        // no init in this test binary: reporting is a no-op even for an allow-listed code
        assert!(!is_enabled());
        assert!(!report_failure("E_INTERNAL"));
        set_command("render");
        assert!(COMMAND.get().is_none());
        flush();
    }

    #[test]
    fn retry_after_is_seconds() {
        assert_eq!(parse_retry_after("120"), Some(120));
        assert_eq!(parse_retry_after(" 1.2 "), Some(2));
        for bad in ["", "soon", "-5", "nan", "inf", "Wed, 21 Oct 2026 07:28:00 GMT"] {
            assert_eq!(parse_retry_after(bad), None, "{bad}");
        }
    }

    #[test]
    fn rate_limits_pick_the_categories_that_cover_errors() {
        assert_eq!(parse_rate_limits("60:error:organization"), Some(60));
        assert_eq!(parse_rate_limits("30::organization"), Some(30));
        assert_eq!(parse_rate_limits("2700:transaction;span:key, 90:attachment;error;session:key:quota_exceeded"), Some(90));
        assert_eq!(parse_rate_limits("10:error:key, 50::org"), Some(50));
        assert_eq!(parse_rate_limits("2700:transaction:organization"), None);
        assert_eq!(parse_rate_limits("junk"), None);
    }

    #[test]
    fn backoff_from_a_response() {
        assert_eq!(backoff_secs(200, None, None), None);
        assert_eq!(backoff_secs(500, None, None), None);
        assert_eq!(backoff_secs(413, None, None), None);
        assert_eq!(backoff_secs(429, None, None), Some(60));
        assert_eq!(backoff_secs(429, Some("5"), None), Some(5));
        assert_eq!(backoff_secs(200, None, Some("45:error:key")), Some(45));
        assert_eq!(backoff_secs(200, Some("7"), None), Some(7));
        assert_eq!(backoff_secs(429, Some("5"), Some("45:error:key")), Some(45));
        // limits for other categories only: nothing for us, unless it is a bare 429
        assert_eq!(backoff_secs(200, None, Some("60:transaction:key")), None);
        assert_eq!(backoff_secs(429, None, Some("60:transaction:key")), Some(60));
        // capped at 24 h
        assert_eq!(backoff_secs(429, Some("9999999"), None), Some(86_400));
    }

    #[test]
    fn marker_skips_until_it_expires_and_ignores_garbage() {
        let dir = std::env::temp_dir().join(format!("mosio-telemetry-backoff-{}", std::process::id()));
        let path = dir.join(BACKOFF_FILE);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(!backing_off(&path, 1000), "no marker");
        write_backoff(&path, 1060);
        assert!(backing_off(&path, 1000));
        assert!(!backing_off(&path, 1060), "expired");
        assert!(!backing_off(&path, 2000), "long past");
        write_backoff(&path, 1000 + 86_400);
        assert!(backing_off(&path, 1000), "exactly the cap");
        write_backoff(&path, 1000 + 86_401);
        assert!(!backing_off(&path, 1000), "absurd marker ignored");
        for junk in ["", "soon", "-4", "1e9", "99999999999999999999999"] {
            std::fs::write(&path, junk).unwrap();
            assert!(!backing_off(&path, 1000), "{junk}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
