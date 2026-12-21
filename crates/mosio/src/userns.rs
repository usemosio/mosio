//! AppArmor and unprivileged user namespaces (Ubuntu 23.10+, and containers on such hosts).
//!
//! With `kernel.apparmor_restrict_unprivileged_userns=1` an unconfined program cannot create the user namespace
//! Chromium's sandbox needs, so the pinned browser dies at launch with "No usable sandbox". The sandbox stays on; the
//! fix is a small AppArmor profile that grants `userns` to that one binary. This module detects the case, classifies
//! the Chromium error, and writes the exact fix. Every read of the host goes through [`Host`] so tests inject it.

use std::fmt;
use std::path::Path;

/// The browser sandbox mode is decided in `sandbox.rs`: auto (the default: sandbox on, `--no-sandbox` fallback with a
/// warning), required (`MOSIO_SANDBOX=1` or `--sandbox`) or off (`MOSIO_SANDBOX=0` or `--no-sandbox`). With the sandbox
/// on everything below (detection, `E_BROWSER_SANDBOX_USERNS`, the fix) applies.
static FORCED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static FORCED_OFF: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// `--sandbox` / `--no-sandbox` on the command line.
pub fn set_flags(on: bool, off: bool) {
    FORCED.store(on, std::sync::atomic::Ordering::SeqCst);
    FORCED_OFF.store(off, std::sync::atomic::Ordering::SeqCst);
}

pub fn flag_on() -> bool {
    FORCED.load(std::sync::atomic::Ordering::SeqCst)
}

pub fn flag_off() -> bool {
    FORCED_OFF.load(std::sync::atomic::Ordering::SeqCst)
}

/// The stable code for `mosio doctor` and for a failed export, thumbnail or preview caused by this restriction.
pub const CODE: &str = "E_BROWSER_SANDBOX_USERNS";
pub const SYSCTL: &str = "/proc/sys/kernel/apparmor_restrict_unprivileged_userns";
pub const PROFILE_NAME: &str = "mosio-chrome";
pub const PROFILE_FILE: &str = "/etc/apparmor.d/mosio-chrome";
pub const CONTAINER_PROFILE_NAME: &str = "mosio-container";
const APPARMOR_DIR: &str = "/etc/apparmor.d";
/// First line of every profile we write; the install script only replaces a file that carries it.
pub const MARKER: &str = "# managed by mosio: allows unprivileged user namespaces for the pinned Chromium";

/// What the code needs to know about the machine.
pub trait Host {
    /// Contents of a file, if readable.
    fn read(&self, path: &str) -> Option<String>;
    /// Regular files directly inside a directory.
    fn files_in(&self, dir: &str) -> Vec<String>;
    fn exists(&self, path: &str) -> bool;
}

pub struct RealHost;

impl Host for RealHost {
    fn read(&self, path: &str) -> Option<String> {
        std::fs::read_to_string(path).ok()
    }
    fn files_in(&self, dir: &str) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.file_type().map(|t| t.is_file()).unwrap_or(false))
            .map(|e| e.path().to_string_lossy().into_owned())
            .collect();
        v.sort();
        v
    }
    fn exists(&self, path: &str) -> bool {
        Path::new(path).exists()
    }
}

/// Outcome of a trial launch of the browser with its sandbox on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Probe {
    NotRun,
    Launched,
    /// failed with the sandbox / namespace message
    SandboxFailed,
    /// failed some other way (for example, run as root)
    OtherFailure,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    /// the restriction is not in force here (not Linux, no such sysctl, or it is 0)
    NotApplicable,
    /// restricted, and the browser launches or a profile on disk covers it
    Ok,
    /// restricted and not confirmed working, but the launch was not (or could not be) probed
    Unverified,
    /// restricted and the sandbox launch failed
    Blocked,
}

#[derive(Debug, Clone)]
pub struct Assessment {
    pub state: State,
    pub detail: String,
    /// the exact commands, when there is something to fix
    pub fix: Option<String>,
}

/// True when Chromium's stderr says the sandbox could not start because namespaces were refused.
pub fn is_sandbox_failure(stderr: &str) -> bool {
    let s = stderr.to_ascii_lowercase();
    s.contains("no usable sandbox") || s.contains("failed to move to new namespace") || s.contains("setuid sandbox is not")
}

pub fn is_restricted(host: &dyn Host) -> bool {
    host.read(SYSCTL).map(|s| s.trim() == "1").unwrap_or(false)
}

/// Docker, Podman, Kubernetes, LXC and friends.
pub fn in_container(host: &dyn Host) -> bool {
    if host.exists("/.dockerenv") || host.exists("/run/.containerenv") {
        return true;
    }
    host.read("/proc/1/cgroup")
        .map(|c| c.lines().any(|l| ["docker", "kubepods", "containerd", "libpod", "lxc"].iter().any(|k| l.contains(k))))
        .unwrap_or(false)
}

/// Quote a path for an AppArmor profile header: glob characters are escaped, spaces force quotes.
pub fn profile_path(p: &str) -> String {
    let mut out = String::new();
    for c in p.chars() {
        if "*?[]{}^,\"\\".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    if p.contains(char::is_whitespace) { format!("\"{out}\"") } else { out }
}

/// The profile for the pinned browser: it runs unconfined except that it may create user namespaces.
pub fn profile_text(chrome: &str) -> String {
    format!(
        "{MARKER}\nabi <abi/4.0>,\ninclude <tunables/global>\n\nprofile {PROFILE_NAME} {} flags=(unconfined) {{\n  userns,\n  include if exists <local/{PROFILE_NAME}>\n}}\n",
        profile_path(chrome)
    )
}

/// Profile for a whole container, loaded on the host and chosen with `--security-opt apparmor=NAME`.
pub fn container_profile_text() -> String {
    format!(
        "{MARKER}\nabi <abi/4.0>,\ninclude <tunables/global>\n\nprofile {CONTAINER_PROFILE_NAME} flags=(unconfined) {{\n  userns,\n}}\n"
    )
}

/// Does a profile on disk already name this binary and grant `userns`?
pub fn covered_by_profile(host: &dyn Host, chrome: &str) -> bool {
    let needle = profile_path(chrome);
    host.files_in(APPARMOR_DIR).iter().any(|f| {
        host.read(f).is_some_and(|t| {
            t.lines().map(str::trim).filter(|l| !l.starts_with('#')).any(|l| l.contains(&needle) && !l.starts_with("deny"))
                && t.lines().map(str::trim).any(|l| l.starts_with("userns"))
        })
    })
}

/// The shell commands that fix the host (not a container).
pub fn host_fix(chrome: &str) -> String {
    format!("sudo tee {PROFILE_FILE} >/dev/null <<'EOF'\n{}EOF\nsudo apparmor_parser -r {PROFILE_FILE}", profile_text(chrome))
}

/// The fix when running inside a container: the profile has to be loaded by the host kernel.
pub fn container_fix(chrome: &str) -> String {
    format!(
        "AppArmor is applied by the host kernel, so it cannot be fixed from inside this container. Either, on the host, load a profile for the container and start it with it:\n\
         sudo tee /etc/apparmor.d/{CONTAINER_PROFILE_NAME} >/dev/null <<'EOF'\n{}EOF\n\
         sudo apparmor_parser -r /etc/apparmor.d/{CONTAINER_PROFILE_NAME}\n\
         docker run --security-opt apparmor={CONTAINER_PROFILE_NAME} ...   (this container is then not confined by docker-default)\n\
         or, on the host, apply the per-binary profile below (the path must be the host path of this browser):\n{}",
        container_profile_text(),
        host_fix(chrome)
    )
}

pub fn fix_for(host: &dyn Host, chrome: &str) -> String {
    if in_container(host) { container_fix(chrome) } else { host_fix(chrome) }
}

pub fn assess(host: &dyn Host, chrome: &Path, probe: Probe) -> Assessment {
    let path = std::fs::canonicalize(chrome).unwrap_or_else(|_| chrome.to_path_buf());
    let path = path.to_string_lossy().into_owned();
    let restricted = is_restricted(host);
    let container = in_container(host);
    let covered = restricted && covered_by_profile(host, &path);
    let mk = |state, detail: String, fix: Option<String>| Assessment { state, detail, fix };
    if !restricted {
        return mk(State::NotApplicable, "not applicable: kernel.apparmor_restrict_unprivileged_userns is not 1 on this host".into(), None);
    }
    match probe {
        Probe::Launched => {
            mk(State::Ok, "kernel.apparmor_restrict_unprivileged_userns=1, and the browser launches with its sandbox on".into(), None)
        }
        Probe::SandboxFailed => {
            let place = if container { "inside a container" } else { "on this host" };
            let hint = if covered {
                format!(" A profile for it exists in {APPARMOR_DIR} but is not loaded: run `sudo apparmor_parser -r <file>`.")
            } else {
                String::new()
            };
            mk(
                State::Blocked,
                format!(
                    "{CODE}: kernel.apparmor_restrict_unprivileged_userns=1 {place} and AppArmor refuses the user namespace Chromium's sandbox needs for {path}. The sandbox stays on (mosio never uses --no-sandbox).{hint} Fix:\n{}",
                    fix_for(host, &path)
                ),
                Some(fix_for(host, &path)),
            )
        }
        Probe::NotRun | Probe::OtherFailure if covered => mk(
            State::Ok,
            format!("kernel.apparmor_restrict_unprivileged_userns=1; a profile in {APPARMOR_DIR} grants userns to {path}"),
            None,
        ),
        Probe::NotRun | Probe::OtherFailure => mk(
            State::Unverified,
            format!(
                "kernel.apparmor_restrict_unprivileged_userns=1 and no profile grants userns to {path}. If rendering fails with {CODE}, apply:\n{}",
                fix_for(host, &path)
            ),
            Some(fix_for(host, &path)),
        ),
    }
}

/// A launch that failed because of the restriction; `fix` carries the commands.
#[derive(Debug)]
pub struct UsernsBlocked {
    pub detail: String,
    pub fix: String,
}

impl fmt::Display for UsernsBlocked {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{CODE}: {}", self.detail)
    }
}

impl std::error::Error for UsernsBlocked {}

/// Turn a failed browser launch into the typed error, when Chromium's stderr names the sandbox failure.
pub fn classify_launch(host: &dyn Host, chrome: &Path, stderr: &str) -> Option<UsernsBlocked> {
    if !is_sandbox_failure(stderr) {
        return None;
    }
    let path = std::fs::canonicalize(chrome).unwrap_or_else(|_| chrome.to_path_buf());
    let path = path.to_string_lossy().into_owned();
    let why = if is_restricted(host) {
        "AppArmor restricts unprivileged user namespaces (kernel.apparmor_restrict_unprivileged_userns=1) and no profile allows them for this browser"
    } else {
        "unprivileged user namespaces are not available (a container seccomp/AppArmor profile, or kernel.unprivileged_userns_clone / user.max_user_namespaces)"
    };
    let mut tail: Vec<&str> = stderr.lines().rev().take(3).collect();
    tail.reverse();
    Some(UsernsBlocked {
        detail: format!(
            "Chromium could not start its sandbox: {why}. The sandbox stays on. Run `mosio doctor` for the fix, or see docs/TROUBLESHOOTING.md; chrome stderr: {}",
            tail.join(" | ")
        ),
        fix: fix_for(host, &path),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[derive(Default)]
    struct Fake {
        files: HashMap<String, String>,
    }
    impl Fake {
        fn with(mut self, p: &str, c: &str) -> Self {
            self.files.insert(p.into(), c.into());
            self
        }
    }
    impl Host for Fake {
        fn read(&self, path: &str) -> Option<String> {
            self.files.get(path).cloned()
        }
        fn files_in(&self, dir: &str) -> Vec<String> {
            let mut v: Vec<String> = self.files.keys().filter(|k| k.rsplit_once('/').map(|x| x.0) == Some(dir)).cloned().collect();
            v.sort();
            v
        }
        fn exists(&self, path: &str) -> bool {
            self.files.contains_key(path)
        }
    }

    const CHROME: &str = "/nonexistent/home/browsers/chrome-headless-shell-1/chrome-headless-shell";
    const REAL_STDERR: &str = "[1:1:0101/000000.000000:FATAL:zygote_host_impl_linux.cc(132)] No usable sandbox! If you are running on Ubuntu 23.10+ or another Linux distribution where unprivileged user namespaces are restricted, see https://chromium.googlesource.com/chromium/src/+/main/docs/security/apparmor-userns-restrictions.md.";

    #[test]
    fn stderr_classification() {
        assert!(is_sandbox_failure(REAL_STDERR));
        assert!(is_sandbox_failure(
            "Failed to move to new namespace: PID namespaces supported, Network namespace supported, but failed: errno = Operation not permitted"
        ));
        assert!(!is_sandbox_failure("Running as root without --no-sandbox is not supported."));
        assert!(!is_sandbox_failure(""));
    }

    #[test]
    fn restricted_only_when_sysctl_is_one() {
        assert!(is_restricted(&Fake::default().with(SYSCTL, "1\n")));
        assert!(!is_restricted(&Fake::default().with(SYSCTL, "0\n")));
        assert!(!is_restricted(&Fake::default()));
    }

    #[test]
    fn container_detection() {
        assert!(!in_container(&Fake::default()));
        assert!(in_container(&Fake::default().with("/.dockerenv", "")));
        assert!(in_container(&Fake::default().with("/run/.containerenv", "")));
        assert!(in_container(&Fake::default().with("/proc/1/cgroup", "0::/kubepods/besteffort/pod1\n")));
        assert!(!in_container(&Fake::default().with("/proc/1/cgroup", "0::/init.scope\n")));
    }

    #[test]
    fn profile_uses_the_real_path_and_grants_userns() {
        let t = profile_text(CHROME);
        assert!(t.contains(&format!("profile mosio-chrome {CHROME} flags=(unconfined) {{")), "{t}");
        assert!(t.contains("  userns,\n"));
        assert!(t.contains("abi <abi/4.0>,") && t.contains("include if exists <local/mosio-chrome>"));
        assert!(t.starts_with(MARKER));
        assert!(profile_text("/home/a b/c").contains("profile mosio-chrome \"/home/a b/c\" flags"));
        assert!(profile_text("/h/{x}*/c").contains("\\{x\\}\\*"));
    }

    #[test]
    fn not_applicable_without_the_restriction() {
        for h in [Fake::default(), Fake::default().with(SYSCTL, "0")] {
            let a = assess(&h, Path::new(CHROME), Probe::SandboxFailed);
            assert_eq!(a.state, State::NotApplicable);
            assert!(a.fix.is_none());
        }
    }

    #[test]
    fn blocked_when_restricted_and_the_probe_fails() {
        let h = Fake::default().with(SYSCTL, "1\n");
        let a = assess(&h, Path::new(CHROME), Probe::SandboxFailed);
        assert_eq!(a.state, State::Blocked);
        assert!(a.detail.starts_with(CODE));
        let fix = a.fix.unwrap();
        assert!(fix.contains(CHROME) && fix.contains("sudo apparmor_parser -r /etc/apparmor.d/mosio-chrome"), "{fix}");
        assert!(!fix.contains("--no-sandbox"));
        assert!(!a.detail.contains("inside a container"));
    }

    #[test]
    fn container_gets_the_host_side_fix() {
        let h = Fake::default().with(SYSCTL, "1").with("/.dockerenv", "");
        let a = assess(&h, Path::new(CHROME), Probe::SandboxFailed);
        let fix = a.fix.unwrap();
        assert!(fix.contains("--security-opt apparmor=mosio-container") && fix.contains("host kernel"), "{fix}");
        assert!(a.detail.contains("inside a container"));
    }

    #[test]
    fn a_launching_browser_is_ok_and_a_covering_profile_is_recognised() {
        let h = Fake::default().with(SYSCTL, "1");
        assert_eq!(assess(&h, Path::new(CHROME), Probe::Launched).state, State::Ok);
        assert_eq!(assess(&h, Path::new(CHROME), Probe::NotRun).state, State::Unverified);
        let h = h.with("/etc/apparmor.d/mosio-chrome", &profile_text(CHROME));
        let a = assess(&h, Path::new(CHROME), Probe::NotRun);
        assert_eq!(a.state, State::Ok);
        // a profile for another path does not cover it
        let h2 = Fake::default().with(SYSCTL, "1").with("/etc/apparmor.d/x", &profile_text("/other/chrome"));
        assert_eq!(assess(&h2, Path::new(CHROME), Probe::NotRun).state, State::Unverified);
        // covered on disk but the launch still fails: not loaded
        let a = assess(&h, Path::new(CHROME), Probe::SandboxFailed);
        assert!(a.detail.contains("not loaded"), "{}", a.detail);
    }

    #[test]
    fn other_probe_failures_do_not_raise_the_code() {
        let h = Fake::default().with(SYSCTL, "1");
        assert_eq!(assess(&h, Path::new(CHROME), Probe::OtherFailure).state, State::Unverified);
    }

    #[test]
    fn launch_error_is_typed_with_the_fix() {
        let h = Fake::default().with(SYSCTL, "1");
        let e = classify_launch(&h, Path::new(CHROME), REAL_STDERR).unwrap();
        let msg = e.to_string();
        assert!(msg.starts_with("E_BROWSER_SANDBOX_USERNS: "), "{msg}");
        assert!(msg.contains("No usable sandbox") && e.fix.contains(CHROME));
        let err = anyhow::Error::new(e);
        assert_eq!(crate::render::error_code(&err).as_deref(), Some(CODE));
        assert!(classify_launch(&h, Path::new(CHROME), "Running as root without --no-sandbox").is_none());
        // without the sysctl the message names the other causes
        let e = classify_launch(&Fake::default(), Path::new(CHROME), REAL_STDERR).unwrap();
        assert!(e.detail.contains("not available"));
    }
}
