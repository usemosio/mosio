//! Studio settings: `<stateDir>/settings.json`, validated on read and write (unknown keys and bad values are refused),
//! and the Core binary override checks (settings.ts).

use super::hosterr::HostError;
use super::hostproto as proto;
use super::ojson::J;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn bad_settings(m: impl Into<String>) -> HostError {
    HostError::new("E_BAD_SETTINGS", m, 400)
}

#[derive(Clone, Debug, PartialEq)]
pub struct StudioSettings {
    pub theme: String,
    pub render_preset: String,
    pub agent_host_url: String,
    pub core_bin: Option<String>,
}

impl Default for StudioSettings {
    fn default() -> Self {
        StudioSettings { theme: "dark".into(), render_preset: "default".into(), agent_host_url: String::new(), core_bin: None }
    }
}

impl StudioSettings {
    pub fn to_j(&self) -> J {
        crate::jobj![
            ("theme", self.theme.clone()),
            ("renderPreset", self.render_preset.clone()),
            ("agentHostUrl", self.agent_host_url.clone()),
            ("coreBin", self.core_bin.clone())
        ]
    }

    fn apply(&mut self, p: Patch) {
        if let Some(v) = p.theme {
            self.theme = v;
        }
        if let Some(v) = p.render_preset {
            self.render_preset = v;
        }
        if let Some(v) = p.agent_host_url {
            self.agent_host_url = v;
        }
        if let Some(v) = p.core_bin {
            self.core_bin = v;
        }
    }
}

/// a validated partial settings object (`Partial<StudioSettings> & { confirmCore? }`); `core_bin: Some(None)` = null
#[derive(Default, Debug)]
pub struct Patch {
    pub theme: Option<String>,
    pub render_preset: Option<String>,
    pub agent_host_url: Option<String>,
    pub confirm_core: Option<bool>,
    pub core_bin: Option<Option<String>>,
}

fn utf16_len(s: &str) -> usize {
    s.encode_utf16().count()
}

/// validate a partial settings object; returns the cleaned patch or the `E_BAD_SETTINGS` error
pub fn parse_patch(raw: &J) -> Result<Patch, HostError> {
    let J::Obj(o) = raw else { return Err(bad_settings("settings must be a JSON object")) };
    let mut out = Patch::default();
    for (k, v) in o {
        match k.as_str() {
            "theme" => match v.as_str() {
                Some(t @ ("dark" | "light")) => out.theme = Some(t.to_string()),
                _ => return Err(bad_settings("theme must be \"dark\" or \"light\"")),
            },
            "renderPreset" => match v.as_str() {
                Some(p) if proto::valid_preset(p) => out.render_preset = Some(p.to_string()),
                _ => return Err(bad_settings("renderPreset: letters, digits, dash and underscore; at most 32 characters")),
            },
            "agentHostUrl" => {
                let Some(u) = v.as_str().filter(|u| utf16_len(u) <= 300) else {
                    return Err(bad_settings("agentHostUrl must be a string of at most 300 characters"));
                };
                if let Some(bad) = proto::valid_agent_host_url(u) {
                    return Err(bad_settings(format!("agentHostUrl: {bad}")));
                }
                // the agent host carries the agent token and runs tools: it is only ever local, whatever the page sends
                if !u.is_empty()
                    && let Some(remote) = proto::agent_url_problem(u)
                {
                    return Err(bad_settings(format!("agentHostUrl: {remote}")));
                }
                out.agent_host_url = Some(u.to_string());
            }
            "confirmCore" => match v {
                J::Bool(b) => out.confirm_core = Some(*b),
                _ => return Err(bad_settings("confirmCore must be true or false")),
            },
            "coreBin" => match v {
                J::Null => out.core_bin = Some(None),
                J::Str(s) if is_absolute(s) && !s.contains('\0') && utf16_len(s) <= 1024 => out.core_bin = Some(Some(s.clone())),
                _ => return Err(bad_settings("coreBin must be null or an absolute path")),
            },
            other => return Err(bad_settings(format!("unknown setting {}", J::Str(other.to_string()).compact()))),
        }
    }
    Ok(out)
}

pub struct SettingsStore {
    dir: PathBuf,
    file: PathBuf,
}

impl SettingsStore {
    pub fn new(dir: &Path) -> Self {
        SettingsStore { dir: dir.to_path_buf(), file: dir.join("settings.json") }
    }

    /// the saved settings; a missing, unreadable or invalid file is the defaults
    pub fn read(&self) -> StudioSettings {
        let mut s = StudioSettings::default();
        let parsed = std::fs::read_to_string(&self.file).ok().and_then(|t| J::parse(&t).ok()).and_then(|j| parse_patch(&j).ok());
        if let Some(p) = parsed {
            s.apply(p);
        }
        s
    }

    /// merge `patch` over the saved settings and replace the file atomically (0600)
    pub fn update(&self, patch: Patch) -> Result<StudioSettings, HostError> {
        let mut next = self.read();
        next.apply(patch);
        let io = |e: std::io::Error| HostError::raw(e.to_string());
        std::fs::create_dir_all(&self.dir).map_err(io)?;
        let tmp = PathBuf::from(format!("{}.{}.tmp", self.file.display(), super::host::random_hex(6)));
        let text = format!("{}\n", next.to_j().pretty());
        write_private(&tmp, text.as_bytes()).map_err(io)?;
        std::fs::rename(&tmp, &self.file).map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            io(e)
        })?;
        Ok(next)
    }
}

/// an absolute path on this OS (`/x` or, on Windows, `C:\\x`)
pub(super) fn is_absolute(p: &str) -> bool {
    p.starts_with('/') || std::path::Path::new(p).is_absolute()
}

fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    o.open(path)?.write_all(bytes)
}

pub struct CoreCheck {
    /// safe to use (named `safe`, not `ok`: the host client treats `ok:false` bodies as errors)
    pub safe: bool,
    /// canonical path (what would be stored and executed)
    pub realpath: Option<String>,
    pub problem: Option<String>,
}

impl CoreCheck {
    pub fn to_j(&self) -> J {
        crate::jobj![("safe", self.safe), ("realpath", self.realpath.clone()), ("problem", self.problem.clone())]
    }
    fn bad(problem: &str, real: Option<String>) -> CoreCheck {
        CoreCheck { safe: false, realpath: real, problem: Some(problem.to_string()) }
    }
}

/// Static trust checks for a Core binary override, run BEFORE anything is executed: a canonical regular file, owned by
/// this user or root, not group/world-writable, in a directory that is not group/world-writable either.
pub fn inspect_core(path: &str) -> CoreCheck {
    let Ok(real) = crate::platform::canonicalize(Path::new(path)) else { return CoreCheck::bad("no such file", None) };
    let real_s = real.to_string_lossy().into_owned();
    let bad = |p: &str| CoreCheck::bad(p, Some(real_s.clone()));
    let Ok(st) = std::fs::metadata(&real) else { return bad("cannot inspect") };
    if !st.is_file() {
        return bad("not a regular file");
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        // SAFETY: getuid(2) has no arguments and cannot fail.
        let uid = unsafe { libc::getuid() };
        if st.mode() & 0o111 == 0 {
            return bad("not executable");
        }
        if st.uid() != uid && st.uid() != 0 {
            return bad("owned by another user");
        }
        if st.mode() & 0o022 != 0 {
            return bad("writable by group or others");
        }
        let Some(dir) = real.parent() else { return bad("cannot inspect") };
        let Ok(dst) = std::fs::metadata(dir) else { return bad("cannot inspect") };
        if dst.uid() != uid && dst.uid() != 0 {
            return bad("its directory is owned by another user");
        }
        if dst.mode() & 0o022 != 0 {
            return bad("its directory is writable by group or others");
        }
    }
    CoreCheck { safe: true, realpath: Some(real_s), problem: None }
}

/// Core status. A binary is executed (`--version`, 5 s, scrubbed environment, cwd = state dir) only after it passed
/// `inspect_core`; an override is executed only once the user has confirmed it (it is stored by a confirmed save).
pub fn core_status(path: &str, source: &str, cwd: &Path) -> J {
    // the keys in the order of `{ ...base, status, message }`
    let out = |version: Option<String>, message: Option<String>, status: &str| {
        crate::jobj![("path", path), ("source", source), ("version", version), ("message", message), ("status", status)]
    };
    let c = inspect_core(path);
    let Some(real) = c.realpath.clone().filter(|_| c.safe) else {
        let status = if c.problem.as_deref() == Some("no such file") { "missing" } else { "not-executable" };
        return out(None, c.problem, status);
    };
    let _ = std::fs::create_dir_all(cwd);
    match run_version(&real, cwd) {
        Some(v) => out(Some(v).filter(|v| !v.is_empty()), None, "ok"),
        None => out(None, Some("the binary did not run".into()), "error"),
    }
}

/// `<bin> --version` with a 5 s limit; its first 80 characters of stdout, trimmed. None when it did not run cleanly.
fn run_version(bin: &str, cwd: &Path) -> Option<String> {
    let mut child = Command::new(bin)
        .arg("--version")
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", cwd)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut out = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = out.by_ref().take(1024 * 1024).read_to_end(&mut buf);
        buf
    });
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break Some(s),
            Ok(None) if started.elapsed() > Duration::from_secs(5) => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(10)),
            Err(_) => break None,
        }
    };
    let buf = reader.join().ok()?;
    if !status?.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&buf).trim().chars().take(80).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> J {
        J::parse(s).unwrap()
    }

    #[test]
    fn patch_validation() {
        let ok = parse_patch(&p(r#"{"theme":"light","renderPreset":"hq","coreBin":null,"confirmCore":true}"#)).unwrap();
        assert_eq!(ok.theme.as_deref(), Some("light"));
        assert_eq!(ok.core_bin, Some(None));
        for (body, msg) in [
            (r#"[]"#, "settings must be a JSON object"),
            (r#"{"theme":"blue"}"#, "theme must be \"dark\" or \"light\""),
            (r#"{"renderPreset":"a b"}"#, "renderPreset: letters, digits, dash and underscore; at most 32 characters"),
            (
                r#"{"agentHostUrl":"http://example.com"}"#,
                "agentHostUrl: agent host URL must be http on loopback (127.0.0.1, localhost or [::1])",
            ),
            (r#"{"agentHostUrl":5}"#, "agentHostUrl must be a string of at most 300 characters"),
            (r#"{"confirmCore":"yes"}"#, "confirmCore must be true or false"),
            (r#"{"coreBin":"rel/mosio"}"#, "coreBin must be null or an absolute path"),
            (r#"{"x":1}"#, "unknown setting \"x\""),
        ] {
            let e = parse_patch(&p(body)).unwrap_err();
            assert_eq!((e.code(), e.status(), e.message()), ("E_BAD_SETTINGS", 400, msg), "{body}");
        }
    }

    #[test]
    fn store_round_trip_and_mode() {
        let d = tempfile::tempdir().unwrap();
        let s = SettingsStore::new(&d.path().join("state"));
        assert_eq!(s.read(), StudioSettings::default());
        let next = s.update(Patch { theme: Some("light".into()), ..Patch::default() }).unwrap();
        assert_eq!(next.theme, "light");
        let text = std::fs::read_to_string(d.path().join("state/settings.json")).unwrap();
        assert_eq!(
            text,
            "{\n  \"theme\": \"light\",\n  \"renderPreset\": \"default\",\n  \"agentHostUrl\": \"\",\n  \"coreBin\": null\n}\n"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(d.path().join("state/settings.json")).unwrap().permissions().mode() & 0o777, 0o600);
        }
        assert_eq!(s.read().theme, "light");
        std::fs::write(d.path().join("state/settings.json"), "{\"bogus\":1}").unwrap();
        assert_eq!(s.read(), StudioSettings::default());
    }

    #[cfg(unix)]
    #[test]
    fn core_checks() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        std::fs::set_permissions(d.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
        let bin = d.path().join("core.sh");
        std::fs::write(&bin, "#!/bin/sh\necho 'mosio 9.9.9'\n").unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        let c = inspect_core(bin.to_str().unwrap());
        assert!(c.safe, "{:?}", c.problem);
        let st = core_status(bin.to_str().unwrap(), "settings", d.path());
        assert_eq!(st.get("status").and_then(J::as_str), Some("ok"));
        assert_eq!(st.get("version").and_then(J::as_str), Some("mosio 9.9.9"));
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o775)).unwrap();
        assert_eq!(inspect_core(bin.to_str().unwrap()).problem.as_deref(), Some("writable by group or others"));
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(inspect_core(bin.to_str().unwrap()).problem.as_deref(), Some("not executable"));
        let missing = d.path().join("nope");
        assert_eq!(inspect_core(missing.to_str().unwrap()).problem.as_deref(), Some("no such file"));
        let st = core_status(missing.to_str().unwrap(), "host", d.path());
        assert_eq!(st.get("status").and_then(J::as_str), Some("missing"));
        assert_eq!(
            st.compact(),
            format!(
                "{{\"path\":\"{}\",\"source\":\"host\",\"version\":null,\"message\":\"no such file\",\"status\":\"missing\"}}",
                missing.display()
            )
        );
    }
}
