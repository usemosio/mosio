//! Chromium's sandbox: auto, required or off.
//!
//! - **auto** (`MOSIO_SANDBOX` unset): launch with the sandbox; when that fails because of root, AppArmor or missing
//!   user namespaces, launch again with `--no-sandbox`, warn (`W_NO_SANDBOX`) and report `sandbox: "off (reason)"`.
//!   Root is detected up front, so the doomed first launch is skipped. The outcome is cached in
//!   `$MOSIO_HOME/state/sandbox.json` (keyed by user, browser binary and kernel) so later renders do not pay for a
//!   failed launch; `mosio doctor` refreshes it.
//! - **required** (`MOSIO_SANDBOX=1`, `--sandbox`): the sandbox must start, else the render stops with the fix.
//! - **off** (`MOSIO_SANDBOX=0`, `--no-sandbox`): off on purpose, no warning.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Auto,
    Required,
    Off,
}

/// Why the sandbox is off in auto mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    Root,
    Apparmor,
    Userns,
}

impl Reason {
    pub fn as_str(self) -> &'static str {
        match self {
            Reason::Root => "root",
            Reason::Apparmor => "apparmor",
            Reason::Userns => "userns",
        }
    }
    fn parse(s: &str) -> Option<Reason> {
        match s {
            "root" => Some(Reason::Root),
            "apparmor" => Some(Reason::Apparmor),
            "userns" => Some(Reason::Userns),
            _ => None,
        }
    }
    pub fn explain(self) -> &'static str {
        match self {
            Reason::Root => "running as root (Chromium cannot run its sandbox as root)",
            Reason::Apparmor => "AppArmor restricts unprivileged user namespaces (Ubuntu 23.10+)",
            Reason::Userns => "this environment has no usable user namespaces (container or sandbox without them)",
        }
    }
}

/// What a launch does first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Plan {
    /// launch with the sandbox; `fallback`: on a sandbox failure launch again without it (auto)
    Sandbox { fallback: bool },
    /// launch with `--no-sandbox`; `Some(reason)` = warn (auto fell back), `None` = off on purpose
    NoSandbox(Option<Reason>),
    /// required, but running as root: stop with the fix
    RequiredRoot,
}

/// A remembered auto outcome.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    On,
    Off(Reason),
}

impl Outcome {
    pub fn label(self) -> String {
        match self {
            Outcome::On => "on".into(),
            Outcome::Off(r) => format!("off ({})", r.as_str()),
        }
    }
}

pub fn mode_from(flag_on: bool, flag_off: bool, env: Option<&str>) -> Mode {
    if flag_on {
        return Mode::Required;
    }
    if flag_off {
        return Mode::Off;
    }
    match env.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("1" | "true" | "yes" | "on") => Mode::Required,
        Some("0" | "false" | "no" | "off") => Mode::Off,
        _ => Mode::Auto,
    }
}

pub fn mode() -> Mode {
    mode_from(crate::userns::flag_on(), crate::userns::flag_off(), std::env::var("MOSIO_SANDBOX").ok().as_deref())
}

/// The decision before any launch.
pub fn plan(mode: Mode, root: bool, cached: Option<Outcome>) -> Plan {
    match mode {
        Mode::Off => Plan::NoSandbox(None),
        Mode::Required if root => Plan::RequiredRoot,
        Mode::Required => Plan::Sandbox { fallback: false },
        Mode::Auto if root => Plan::NoSandbox(Some(Reason::Root)),
        Mode::Auto => match cached {
            Some(Outcome::Off(r)) => Plan::NoSandbox(Some(r)),
            _ => Plan::Sandbox { fallback: true },
        },
    }
}

/// Running as root on Unix (Windows: the sandbox works under an administrator account).
pub fn is_root() -> bool {
    cfg!(unix) && crate::platform::is_superuser()
}

/// The reason a failed sandbox launch gives (its Chromium stderr, or the typed AppArmor error), if it was the sandbox.
pub fn failure_reason(err: &anyhow::Error) -> Option<Reason> {
    let restricted = crate::userns::is_restricted(&crate::userns::RealHost);
    if err.chain().any(|e| e.downcast_ref::<crate::userns::UsernsBlocked>().is_some()) {
        return Some(if restricted { Reason::Apparmor } else { Reason::Userns });
    }
    reason_from_log(&format!("{err:#}"), restricted)
}

pub fn reason_from_log(text: &str, restricted: bool) -> Option<Reason> {
    let s = text.to_ascii_lowercase();
    if s.contains("as root") {
        Some(Reason::Root)
    } else if crate::userns::is_sandbox_failure(&s) || s.contains("namespace") || s.contains("zygote") || s.contains("sandbox") {
        Some(if restricted { Reason::Apparmor } else { Reason::Userns })
    } else {
        None
    }
}

/// The copy-paste fix for a required sandbox that cannot run as root.
pub fn root_fix() -> String {
    "useradd -m mosio && su mosio -c 'MOSIO_HOME=/home/mosio/.mosio mosio render <project>'".into()
}

pub fn root_error() -> String {
    format!(
        "E_ROOT_SANDBOX: MOSIO_SANDBOX=1 needs Chromium's sandbox, and Chromium cannot run it as root. Run as a normal user, for example: {} (run `MOSIO_HOME=/home/mosio/.mosio mosio setup` as that user first), or unset MOSIO_SANDBOX to let mosio fall back to --no-sandbox",
        root_fix()
    )
}

// ---- the cache ----

/// The identity an outcome is valid for: user, browser binary (path, size, mtime), kernel/OS.
pub fn cache_key(chrome: &Path) -> String {
    let (len, mtime) = std::fs::metadata(chrome)
        .map(|m| {
            let t = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
            (m.len(), t)
        })
        .unwrap_or((0, 0));
    #[cfg(unix)]
    // SAFETY: geteuid has no preconditions.
    let uid = unsafe { libc::geteuid() };
    #[cfg(not(unix))]
    let uid = 0u32;
    let os = std::fs::read_to_string("/proc/sys/kernel/osrelease").map(|s| s.trim().to_string()).unwrap_or_default();
    // the AppArmor switch is part of the identity: flipping it must re-probe
    let aa = std::fs::read_to_string(crate::userns::SYSCTL).map(|s| s.trim().to_string()).unwrap_or_default();
    format!("uid={uid};chrome={}:{len}:{mtime};os={}-{os};aa={aa}", chrome.display(), std::env::consts::OS)
}

fn cache_file(home: &Path) -> PathBuf {
    home.join("state").join("sandbox.json")
}

pub fn read_cache(home: &Path, key: &str) -> Option<Outcome> {
    let v: serde_json::Value = serde_json::from_slice(&std::fs::read(cache_file(home)).ok()?).ok()?;
    if v["key"].as_str()? != key {
        return None;
    }
    match v["sandbox"].as_str()? {
        "on" => Some(Outcome::On),
        "off" => Reason::parse(v["reason"].as_str()?).map(Outcome::Off),
        _ => None,
    }
}

pub fn write_cache(home: &Path, key: &str, o: Outcome) {
    let f = cache_file(home);
    let (state, reason) = match o {
        Outcome::On => ("on", serde_json::Value::Null),
        Outcome::Off(r) => ("off", serde_json::json!(r.as_str())),
    };
    let body = serde_json::json!({ "key": key, "sandbox": state, "reason": reason });
    if let Some(d) = f.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let tmp = f.with_extension(format!("json.{}.tmp", std::process::id()));
    if std::fs::write(&tmp, serde_json::to_vec_pretty(&body).unwrap_or_default()).is_ok() && std::fs::rename(&tmp, &f).is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
}

fn home() -> Option<PathBuf> {
    std::env::var_os("MOSIO_HOME").filter(|h| !h.is_empty()).map(PathBuf::from)
}

// ---- what this process did ----

static STATUS: Mutex<Option<Outcome>> = Mutex::new(None);
static WARNED: std::sync::Once = std::sync::Once::new();

/// The plan for a launch of `chrome` now (reads the mode, the user and the cache).
pub fn plan_for(chrome: &Path) -> Plan {
    let m = mode();
    let cached = if m == Mode::Auto && !is_root() {
        let seen = *STATUS.lock().unwrap_or_else(|e| e.into_inner());
        seen.or_else(|| home().and_then(|h| read_cache(&h, &cache_key(chrome))))
    } else {
        None
    };
    plan(m, is_root(), cached)
}

/// Run `start(sandbox)` the way the mode says: with the sandbox, without it, or with it first and then without
/// (auto). `start` is one browser launch.
pub fn launch<T>(chrome: &Path, start: impl Fn(bool) -> anyhow::Result<T>) -> anyhow::Result<T> {
    match plan_for(chrome) {
        Plan::RequiredRoot => anyhow::bail!("{}", root_error()),
        Plan::NoSandbox(why) => {
            if let Some(r) = why {
                note(chrome, true, Outcome::Off(r));
            }
            start(false)
        }
        Plan::Sandbox { fallback } => match start(true) {
            Ok(b) => {
                note(chrome, fallback, Outcome::On);
                Ok(b)
            }
            Err(e) if fallback => match failure_reason(&e) {
                Some(r) => {
                    note(chrome, true, Outcome::Off(r));
                    start(false)
                }
                None => Err(e),
            },
            Err(e) => Err(e),
        },
    }
}

/// Record what a launch did: the report says it, auto mode remembers it and warns once.
pub fn note(chrome: &Path, mode_auto: bool, o: Outcome) {
    if STATUS.lock().unwrap_or_else(|e| e.into_inner()).replace(o) == Some(o) {
        return;
    }
    if let Outcome::Off(r) = o {
        WARNED.call_once(|| eprintln!("{}", warning_text(r)));
    }
    if mode_auto && let Some(h) = home() {
        let key = cache_key(chrome);
        if read_cache(&h, &key) != Some(o) {
            write_cache(&h, &key, o);
        }
    }
}

pub fn warning_text(r: Reason) -> String {
    format!(
        "W_NO_SANDBOX: Chromium runs without its sandbox ({}): {}. Rendering untrusted HTML this way is unsafe; run as a normal user (or set MOSIO_SANDBOX=0 to silence this).",
        r.as_str(),
        r.explain()
    )
}

/// `execution.browser.sandbox`: `"on"`, `"off"` (on purpose) or `"off (reason)"`.
pub fn status() -> String {
    if let Some(o) = *STATUS.lock().unwrap_or_else(|e| e.into_inner()) {
        return o.label();
    }
    match mode() {
        Mode::Off => "off".into(),
        Mode::Required => "on".into(),
        Mode::Auto if is_root() => Outcome::Off(Reason::Root).label(),
        Mode::Auto => "on".into(),
    }
}

/// The render warning when auto mode fell back.
pub fn warning() -> Option<serde_json::Value> {
    let o = *STATUS.lock().unwrap_or_else(|e| e.into_inner());
    match o {
        Some(Outcome::Off(r)) => Some(serde_json::json!({
            "code": "W_NO_SANDBOX",
            "message": format!("Chromium ran without its sandbox ({}): {}", r.as_str(), r.explain()),
            "fix": "run as a normal user (useradd -m mosio, then su mosio) to get the sandbox; MOSIO_SANDBOX=0 silences this",
        })),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_decision() {
        // root: skip the doomed first launch, off with the reason
        assert_eq!(plan(Mode::Auto, true, None), Plan::NoSandbox(Some(Reason::Root)));
        assert_eq!(plan(Mode::Auto, false, None), Plan::Sandbox { fallback: true });
        assert_eq!(plan(Mode::Auto, false, Some(Outcome::Off(Reason::Apparmor))), Plan::NoSandbox(Some(Reason::Apparmor)));
        // MOSIO_SANDBOX=1 is required: no fallback, root stops with the fix
        assert_eq!(mode_from(false, false, Some("1")), Mode::Required);
        assert_eq!(plan(Mode::Required, false, None), Plan::Sandbox { fallback: false });
        assert_eq!(plan(Mode::Required, true, None), Plan::RequiredRoot);
        assert!(root_error().contains("useradd -m mosio && su mosio -c"));
        // MOSIO_SANDBOX=0 is off on purpose, silently
        assert_eq!(mode_from(false, false, Some("0")), Mode::Off);
        assert_eq!(plan(Mode::Off, true, None), Plan::NoSandbox(None));
        assert_eq!(mode_from(false, false, None), Mode::Auto);
        assert_eq!(mode_from(true, true, Some("0")), Mode::Required);
        assert_eq!(mode_from(false, true, Some("1")), Mode::Off);
    }

    #[test]
    fn failure_reasons() {
        assert_eq!(reason_from_log("Running as root without --no-sandbox is not supported", false), Some(Reason::Root));
        assert_eq!(reason_from_log("FATAL:zygote_host_impl_linux.cc: No usable sandbox!", true), Some(Reason::Apparmor));
        assert_eq!(reason_from_log("No usable sandbox!", false), Some(Reason::Userns));
        assert_eq!(reason_from_log("GPU process crashed", false), None);
    }

    #[test]
    fn cache_is_reused_until_the_key_changes() {
        let d = tempfile::tempdir().unwrap();
        let chrome = d.path().join("chrome");
        std::fs::write(&chrome, b"one").unwrap();
        let key = cache_key(&chrome);
        assert_eq!(read_cache(d.path(), &key), None);
        write_cache(d.path(), &key, Outcome::Off(Reason::Userns));
        assert_eq!(read_cache(d.path(), &key), Some(Outcome::Off(Reason::Userns)));
        // a different browser binary (size changes) means a new key: probe again
        std::fs::write(&chrome, b"another build").unwrap();
        assert_ne!(cache_key(&chrome), key);
        assert_eq!(read_cache(d.path(), &cache_key(&chrome)), None);
        write_cache(d.path(), &key, Outcome::On);
        assert_eq!(read_cache(d.path(), &key), Some(Outcome::On));
    }
}
