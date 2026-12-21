//! The one-time first-run notice: reporting is on, and the user is told once, on stderr, how to turn it off.
//!
//! Shown at most once per user (a `telemetry-notice` marker file in the cache directory, see [`crate::state_dir`]) and only
//! when it can matter: reporting is active (a DSN and no opt-out), stderr is a terminal, no CI variable is set, and the
//! command is not `--help`, `--version`, `mcp` or a JSON mode. The cost of every other run is one `stat` of the marker.
//! Nothing here ever fails a command: any I/O error means silence.

use std::ffi::OsString;
use std::io::{IsTerminal, Write};
use std::path::Path;

pub const MARKER_FILE: &str = "telemetry-notice";

/// The text printed to stderr (a docs path rather than a URL; the page also ships inside the npm package).
pub const NOTICE: &str = "Mosio sends crash/error reports only when something fails; no personal data. Turn off with DO_NOT_TRACK=1 or MOSIO_TELEMETRY=off. See docs/TELEMETRY.md";

/// Environment variables that mean "a machine, not a person, is running this".
const CI_VARS: &[&str] = &["CI", "GITHUB_ACTIONS", "GITLAB_CI", "BUILDKITE", "CIRCLECI", "TF_BUILD", "JENKINS_URL", "TEAMCITY_VERSION"];

/// Everything the decision depends on.
#[derive(Debug, Clone, Copy, Default)]
pub struct Inputs {
    /// Reporting is on (a valid DSN, no opt-out).
    pub reporting_active: bool,
    pub stderr_is_tty: bool,
    pub ci: bool,
    /// The command line asks for help/version, an MCP stdio server or JSON output.
    pub quiet_command: bool,
    pub marker_exists: bool,
}

/// Show the notice now? Pure.
pub fn should_show(i: &Inputs) -> bool {
    i.reporting_active && i.stderr_is_tty && !i.ci && !i.quiet_command && !i.marker_exists
}

/// A CI variable is set (non-empty and not `0`/`false`).
pub fn is_ci(get: impl Fn(&str) -> Option<String>) -> bool {
    CI_VARS.iter().any(|k| get(k).is_some_and(|v| !matches!(v.trim().to_ascii_lowercase().as_str(), "" | "0" | "false")))
}

/// `--help`, `--version`, `help`, the `mcp` server or a JSON output flag among the arguments (program name excluded).
pub fn is_quiet_command(args: &[OsString]) -> bool {
    args.iter().filter_map(|a| a.to_str()).any(|a| {
        matches!(a, "-h" | "--help" | "help" | "-V" | "--version" | "mcp" | "--json" | "--format=json") || a.starts_with("--json=")
    })
}

/// Record the notice as shown: false when the marker cannot be written (then the notice is not printed either, so it can
/// never repeat).
fn write_marker(path: &Path) -> bool {
    let Some(dir) = path.parent() else { return false };
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    std::fs::create_dir_all(dir).is_ok() && std::fs::write(path, now.to_string()).is_ok()
}

/// Show the notice once if the rules allow it, writing the marker first. `args` are the command-line arguments without the
/// program name. Returns whether the notice was printed.
pub fn maybe_show(reporting_active: bool, args: &[OsString]) -> bool {
    if !reporting_active {
        return false;
    }
    let stderr = std::io::stderr();
    let mut inputs = Inputs {
        reporting_active,
        stderr_is_tty: stderr.is_terminal(),
        ci: is_ci(|k| std::env::var(k).ok()),
        quiet_command: is_quiet_command(args),
        marker_exists: false,
    };
    // the marker is checked last: the one filesystem access, only when everything else says show
    if !should_show(&inputs) {
        return false;
    }
    let Some(path) = crate::state_dir().map(|d| d.join(MARKER_FILE)) else { return false };
    inputs.marker_exists = path.exists();
    if !should_show(&inputs) || !write_marker(&path) {
        return false;
    }
    let _ = writeln!(stderr.lock(), "{NOTICE}");
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> Inputs {
        Inputs { reporting_active: true, stderr_is_tty: true, ci: false, quiet_command: false, marker_exists: false }
    }

    #[test]
    fn shows_only_when_every_condition_holds() {
        assert!(should_show(&base()));
        assert!(!should_show(&Inputs { reporting_active: false, ..base() }));
        assert!(!should_show(&Inputs { stderr_is_tty: false, ..base() }));
        assert!(!should_show(&Inputs { ci: true, ..base() }));
        assert!(!should_show(&Inputs { quiet_command: true, ..base() }));
        assert!(!should_show(&Inputs { marker_exists: true, ..base() }));
    }

    #[test]
    fn ci_detection() {
        let env =
            |pairs: &'static [(&'static str, &'static str)]| move |k: &str| pairs.iter().find(|(n, _)| *n == k).map(|(_, v)| v.to_string());
        assert!(is_ci(env(&[("CI", "true")])));
        assert!(is_ci(env(&[("GITHUB_ACTIONS", "1")])));
        assert!(!is_ci(env(&[("CI", "")])));
        assert!(!is_ci(env(&[("CI", "false")])));
        assert!(!is_ci(env(&[])));
    }

    #[test]
    fn quiet_commands() {
        let a = |v: &[&str]| v.iter().map(OsString::from).collect::<Vec<_>>();
        assert!(is_quiet_command(&a(&["--version"])));
        assert!(is_quiet_command(&a(&["render", "--help"])));
        assert!(is_quiet_command(&a(&["mcp", "serve"])));
        assert!(is_quiet_command(&a(&["check", "--json"])));
        assert!(!is_quiet_command(&a(&["render", "./video"])));
    }

    #[test]
    fn marker_makes_it_show_once() {
        let dir = std::env::temp_dir().join(format!("mosio-notice-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("sub").join(MARKER_FILE);
        let run = || should_show(&Inputs { marker_exists: path.exists(), ..base() }) && write_marker(&path);
        assert!(run(), "first run shows");
        assert!(path.exists());
        assert!(std::fs::read_to_string(&path).unwrap().trim().parse::<u64>().is_ok(), "timestamp in the marker");
        assert!(!run(), "second run is silent");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unwritable_marker_means_silence() {
        // the parent is a file, so the marker can never be written: no notice
        let file = std::env::temp_dir().join(format!("mosio-notice-file-{}", std::process::id()));
        std::fs::write(&file, "x").unwrap();
        assert!(!write_marker(&file.join(MARKER_FILE)));
        let _ = std::fs::remove_file(&file);
    }
}
