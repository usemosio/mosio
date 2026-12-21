//! Project file rules (files.ts), merge helpers (state/merge.ts) and Studio host constants (state/host-api.ts).

use super::{js_string, re, utf16_len};
use regex::Regex;
use serde_json::{Value, json};
use std::sync::OnceLock;

// ---------------------------------------------------------------- project files (files.ts)

pub const PARAMS_FILE: &str = "recipe.lock.json";
/// Largest file the editor reads or writes (bytes of UTF-8).
pub const FILE_MAX_BYTES: usize = 1024 * 1024;
pub const EDITABLE_EXTENSIONS: &[&str] = &["html", "css", "js", "mjs"];
pub const EDITABLE_DIRS: &[&str] = &["scenes", "shared", "assets"];

/// Names the Core's revision store ignores (`revision::ignored`).
pub fn ignored_by_core(name: &str) -> bool {
    name.starts_with(".tmp")
        || [".git", ".hg", ".svn", "node_modules", ".DS_Store", "Thumbs.db", "4913"].contains(&name)
        || name.starts_with("._")
        || name.ends_with('~')
        || (name.starts_with('.') && [".swp", ".swx", ".swo"].iter().any(|e| name.ends_with(e) && name.len() > e.len()))
}

/// Why a path is not an editable project file, or None when it is (lexical check; the caller adds the physical ones).
pub fn path_problem(path: &str) -> Option<String> {
    let s = |x: &str| Some(x.to_string());
    if path.is_empty() || utf16_len(path) > 256 {
        return s("the path is empty or longer than 256 characters");
    }
    if path.contains('\\') || path.contains('\0') {
        return s("the path has a backslash or a NUL");
    }
    if path.starts_with('/') {
        return s("the path must be relative to the project");
    }
    let parts: Vec<&str> = path.split('/').collect();
    if parts.iter().any(|c| matches!(*c, "" | "." | "..")) {
        return s("the path has an empty, '.' or '..' component");
    }
    if parts.iter().any(|c| c.starts_with('.')) {
        return s("hidden files and directories (.mosio, .git, ...) are not editable");
    }
    if let Some(ign) = parts.iter().find(|c| ignored_by_core(c)) {
        return Some(format!("the revision store ignores {ign}, so a change there would not be recorded"));
    }
    if path == PARAMS_FILE {
        return None;
    }
    if parts.len() < 2 || !EDITABLE_DIRS.contains(&parts[0]) {
        let dirs: Vec<String> = EDITABLE_DIRS.iter().map(|d| format!("{d}/")).collect();
        return Some(format!("only files below {} (and {PARAMS_FILE}) are editable", dirs.join(", ")));
    }
    let ext = parts[parts.len() - 1].rsplit('.').next().unwrap_or("").to_lowercase();
    if !EDITABLE_EXTENSIONS.contains(&ext.as_str()) {
        let exts: Vec<String> = EDITABLE_EXTENSIONS.iter().map(|e| format!(".{e}")).collect();
        return Some(format!("only {} files are editable", exts.join(", ")));
    }
    None
}

/// A file's role (scene, shared, script, style, params) from its path and the manifest's scene and shared lists.
pub fn file_role(path: &str, scenes: &[String], shared: &[String]) -> &'static str {
    let low = path.to_lowercase();
    if path == PARAMS_FILE {
        "params"
    } else if scenes.iter().any(|s| s == path) {
        "scene"
    } else if shared.iter().any(|s| s == path) {
        "shared"
    } else if low.ends_with(".css") {
        "style"
    } else if low.ends_with(".html") {
        "scene"
    } else {
        "script"
    }
}

// ---------------------------------------------------------------- merge.ts

pub const MAX_RESOLUTIONS: usize = 500;
pub const MAX_RESOLUTION_JSON: usize = 64 * 1024;

/// `MERGE_TARGET_RE`: the name of a take to merge.
pub fn is_merge_target(s: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    re(&RE, r"^[A-Za-z0-9][A-Za-z0-9._/@{}-]{0,127}$").is_match(s)
}

/// The `KEY=ours|theirs|<json>` argument of one conflict; `choice` is "ours", "theirs" or {json: "<text>"}.
pub fn resolve_arg(key: &str, choice: &Value) -> String {
    let v = match choice {
        Value::String(s) if s == "ours" || s == "theirs" => s.clone(),
        c => js_string(c.get("json")),
    };
    format!("{key}={v}")
}

/// Why a resolution cannot be sent (None: fine). The Core still has the last word.
pub fn check_resolution(r: &Value) -> Option<String> {
    if !(r.is_object() || r.is_array()) {
        return Some("a resolution must be an object".into());
    }
    let key = r.get("key").and_then(Value::as_str);
    let key = match key {
        Some(k) if k.contains('#') && utf16_len(k) <= 1024 && !k.contains(['\0', '\r', '\n']) => k,
        _ => return Some("a resolution needs the conflict's key".into()),
    };
    let choice = r.get("choice");
    if matches!(choice, Some(Value::String(s)) if s == "ours" || s == "theirs") {
        return None;
    }
    let j = choice.and_then(|c| c.get("json")).and_then(Value::as_str);
    match j {
        Some(j) if utf16_len(j) <= MAX_RESOLUTION_JSON => {
            if serde_json::from_str::<Value>(j).is_err() {
                Some(format!("{key}: the value is not valid JSON"))
            } else {
                None
            }
        }
        _ => Some(format!("{key}: the value must be JSON text of at most {MAX_RESOLUTION_JSON} characters")),
    }
}

// ---------------------------------------------------------------- host-api.ts

/// `PROJECT_NAME_RE`: a project (folder) name.
pub fn is_project_name(s: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    re(&RE, r"^[A-Za-z0-9][A-Za-z0-9 _.-]{0,63}$").is_match(s)
}

/// `PRESET_RE`: an output preset name.
pub fn is_preset(s: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    re(&RE, r"^[A-Za-z0-9][A-Za-z0-9_-]{0,31}$").is_match(s)
}

/// `DEFAULT_SETTINGS`.
pub fn default_settings() -> Value {
    json!({"theme": "dark", "renderPreset": "default", "agentHostUrl": "", "coreBin": null})
}

pub const RATIOS: &[&str] = &["16:9", "9:16", "1:1"];
pub const BLANK_FPS: &[u32] = &[24, 25, 30, 60];
pub const BLANK_DURATION_MIN: u32 = 2;
pub const BLANK_DURATION_DEFAULT: u32 = 10;
pub const BLANK_DURATION_MAX: u32 = 120;

/// `BLANK_SIZES[ratio]` as (width, height).
pub fn blank_size(ratio: &str) -> Option<(u32, u32)> {
    match ratio {
        "16:9" => Some((1920, 1080)),
        "9:16" => Some((1080, 1920)),
        "1:1" => Some((1080, 1080)),
        _ => None,
    }
}

/// `validAgentHostUrl`: None when `v` is empty or an absolute http(s)/ws(s) URL without credentials, else why not.
/// A hand-written subset of the WHATWG URL parser (no `url` crate): scheme, authority (userinfo, host, port).
pub fn valid_agent_host_url(v: &str) -> Option<&'static str> {
    if v.is_empty() {
        return None;
    }
    const INVALID: &str = "not a valid URL";
    let t: String = v.trim_matches(|c: char| c <= ' ').chars().filter(|c| !matches!(c, '\t' | '\n' | '\r')).collect();
    let Some(colon) = t.find(':') else { return Some(INVALID) };
    let scheme = &t[..colon];
    let mut sc = scheme.chars();
    if !sc.next().is_some_and(|c| c.is_ascii_alphabetic()) || !sc.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.')) {
        return Some(INVALID);
    }
    let scheme = scheme.to_ascii_lowercase();
    if !matches!(scheme.as_str(), "http" | "https" | "ws" | "wss") {
        return Some("use an http(s) or ws(s) URL");
    }
    let rest = t[colon + 1..].trim_start_matches(['/', '\\']);
    let end = rest.find(['/', '?', '#', '\\']).unwrap_or(rest.len());
    let auth = &rest[..end];
    let (userinfo, hostport) = match auth.rfind('@') {
        Some(i) => (&auth[..i], &auth[i + 1..]),
        None => ("", auth),
    };
    let (host, port) = if hostport.starts_with('[') {
        match hostport.find(']') {
            Some(i) => (&hostport[..=i], hostport[i + 1..].strip_prefix(':').or(if hostport.len() == i + 1 { Some("") } else { None })),
            None => return Some(INVALID),
        }
    } else {
        match hostport.rfind(':') {
            Some(i) => (&hostport[..i], Some(&hostport[i + 1..])),
            None => (hostport, Some("")),
        }
    };
    let Some(port) = port else { return Some(INVALID) };
    if host.is_empty()
        || host
            .chars()
            .any(|c| c <= ' ' || matches!(c, '<' | '>' | '^' | '|' | '\\' | '/' | '?' | '#' | '@' | '[' | ']') && !host.starts_with('['))
    {
        return Some(INVALID);
    }
    if !host.starts_with('[') && ipv4_invalid(host) {
        return Some(INVALID);
    }
    if !port.is_empty() && (!port.chars().all(|c| c.is_ascii_digit()) || port.parse::<u64>().map_or(true, |p| p > 65535)) {
        return Some(INVALID);
    }
    if !userinfo.is_empty() && userinfo != ":" {
        return Some("no credentials in the URL");
    }
    None
}

/// WHATWG: a host whose last label is a number must be a valid IPv4 address (decimal parts only here).
fn ipv4_invalid(host: &str) -> bool {
    let h = host.strip_suffix('.').unwrap_or(host);
    let parts: Vec<&str> = h.split('.').collect();
    let last = parts[parts.len() - 1];
    if last.is_empty() || !last.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    if parts.len() > 4 || parts.iter().any(|p| p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit())) {
        return true;
    }
    let vals: Vec<u64> = parts.iter().map(|p| p.parse().unwrap_or(u64::MAX)).collect();
    let n = vals.len();
    vals[..n - 1].iter().any(|v| *v > 255) || vals[n - 1] >= 256u64.pow(u32::try_from(5 - n).unwrap_or(0))
}
