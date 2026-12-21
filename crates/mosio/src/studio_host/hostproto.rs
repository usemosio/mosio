//! The protocol rules the host layer needs. The rules themselves live in `proto::host` and `proto::focus` (ports of
//! host-api.ts, merge.ts, focus.ts and agent.ts); this file adapts them to the ordered JSON type of the host and keeps
//! the two checks proto does not have (the scene id shape and `agentUrlProblem`).

use super::ojson::J;
use super::proto::{focus, host};

pub use focus::FOCUS_MAX_BYTES;
pub use host::MAX_RESOLUTIONS;

pub const FOCUS_SCHEMA: &str = focus::FOCUS_SCHEMA;

pub fn valid_project_name(s: &str) -> bool {
    host::is_project_name(s)
}

pub fn valid_preset(s: &str) -> bool {
    host::is_preset(s)
}

pub fn valid_merge_target(s: &str) -> bool {
    host::is_merge_target(s)
}

pub fn valid_agent_host_url(v: &str) -> Option<&'static str> {
    host::valid_agent_host_url(v)
}

/// `SCENE_ID_RE` = /^[a-z][a-z0-9-]{0,31}$/
pub fn valid_scene_id(s: &str) -> bool {
    let mut it = s.chars();
    it.next().is_some_and(|c| c.is_ascii_lowercase())
        && s.chars().count() <= 32
        && it.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// the parts of a WHATWG URL these checks look at
pub struct Url {
    pub scheme: String,
    pub has_credentials: bool,
    pub hostname: String,
    pub pathname: String,
    pub has_search: bool,
    pub has_hash: bool,
}

/// `new URL(v)` for absolute URLs: None when it throws. Hosts are checked for shape, not resolved.
pub fn parse_url(v: &str) -> Option<Url> {
    let t = v.trim_matches(|c: char| c <= ' ');
    let t: String = t.chars().filter(|c| !matches!(c, '\t' | '\n' | '\r')).collect();
    let colon = t.find(':')?;
    let scheme = &t[..colon];
    let mut sc = scheme.chars();
    if !sc.next().is_some_and(|c| c.is_ascii_alphabetic()) || !sc.all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c)) {
        return None;
    }
    let scheme = scheme.to_ascii_lowercase();
    let rest = &t[colon + 1..];
    if !matches!(scheme.as_str(), "http" | "https" | "ws" | "wss" | "ftp") {
        // a scheme this host never uses: valid as a URL, rejected by the caller by its protocol
        return Some(Url {
            scheme,
            has_credentials: false,
            hostname: String::new(),
            pathname: rest.to_string(),
            has_search: false,
            has_hash: false,
        });
    }
    let rest = rest.trim_start_matches(['/', '\\']);
    let end = rest.find(['/', '\\', '?', '#']).unwrap_or(rest.len());
    let (authority, tail) = rest.split_at(end);
    let (userinfo, hostport) = match authority.rfind('@') {
        Some(i) => (&authority[..i], &authority[i + 1..]),
        None => ("", authority),
    };
    let (host, port) = if let Some(stripped) = hostport.strip_prefix('[') {
        let close = stripped.find(']')?;
        let after = &stripped[close + 1..];
        (format!("[{}]", &stripped[..close]), after.strip_prefix(':').unwrap_or(""))
    } else {
        match hostport.rsplit_once(':') {
            Some((h, p)) => (h.to_string(), p),
            None => (hostport.to_string(), ""),
        }
    };
    if host.is_empty() || host.chars().any(|c| c.is_whitespace() || "<>^|%".contains(c)) {
        return None;
    }
    if !port.is_empty() && (!port.chars().all(|c| c.is_ascii_digit()) || port.parse::<u32>().ok()? > 65535) {
        return None;
    }
    let (path_q, hash) = match tail.split_once('#') {
        Some((a, b)) => (a, b),
        None => (tail, ""),
    };
    let (path, query) = match path_q.split_once('?') {
        Some((a, b)) => (a, b),
        None => (path_q, ""),
    };
    Some(Url {
        scheme,
        has_credentials: !userinfo.is_empty() && userinfo != ":",
        hostname: host.to_ascii_lowercase(),
        pathname: if path.is_empty() { "/".into() } else { path.to_string() },
        has_search: !query.is_empty(),
        has_hash: !hash.is_empty(),
    })
}

/// agentUrlProblem (agent-proxy.ts): the agent host is only ever local
pub fn agent_url_problem(url: &str) -> Option<&'static str> {
    let Some(u) = parse_url(url) else { return Some("agent host URL is not a valid URL") };
    if u.scheme != "http" || !matches!(u.hostname.as_str(), "127.0.0.1" | "localhost" | "[::1]") {
        return Some("agent host URL must be http on loopback (127.0.0.1, localhost or [::1])");
    }
    if (u.pathname != "/" && !u.pathname.is_empty()) || u.has_credentials || u.has_search || u.has_hash {
        return Some("agent host URL must be a bare origin");
    }
    None
}

/// `key=ours|theirs|<json>`
pub fn resolve_arg(key: &str, choice: &J) -> String {
    host::resolve_arg(key, &choice.to_value())
}

/// why a resolution cannot be sent (None: fine)
pub fn check_resolution(r: &J) -> Option<String> {
    host::check_resolution(&r.to_value())
}

/// the presence answer over parsed heartbeat files (30 s staleness rule)
pub fn evaluate_agents(docs: &[J], now_s: i64) -> J {
    let values: Vec<serde_json::Value> = docs.iter().map(J::to_value).collect();
    J::from_value(&focus::evaluate_agents(&values, now_s, focus::AGENT_STALE_AFTER_S))
}

/// the validated body of POST focus (`FocusUpdate`): `Err("<path>: <message>")` of the first issue
pub struct FocusUpdate {
    pub project_id: String,
    pub selection: J,
    pub playhead: J,
    pub scene_id: J,
    pub note_id: J,
}

pub fn parse_focus_update(raw: &J) -> Result<FocusUpdate, String> {
    let v = J::from_value(&focus::validate_focus_update(&raw.to_value())?);
    let field = |k: &str| v.get(k).cloned().unwrap_or(J::Null);
    Ok(FocusUpdate {
        project_id: field("projectId").as_str().unwrap_or_default().to_string(),
        selection: field("selection"),
        playhead: field("playhead"),
        scene_id: field("scene_id"),
        note_id: field("note_id"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scene_ids_are_lowercase_words() {
        assert!(valid_scene_id("intro-2") && !valid_scene_id("2intro") && !valid_scene_id("Intro"));
        assert!(!valid_scene_id(&"a".repeat(33)));
    }

    #[test]
    fn agent_url_must_be_a_bare_loopback_origin() {
        assert_eq!(agent_url_problem("http://127.0.0.1:7421"), None);
        assert_eq!(agent_url_problem("http://localhost"), None);
        assert_eq!(agent_url_problem("http://[::1]:1/"), None);
        for bad in ["https://127.0.0.1", "http://example.com", "http://127.0.0.1/x", "http://127.0.0.1/?q=1", "http://u:p@127.0.0.1"] {
            assert!(agent_url_problem(bad).is_some(), "{bad}");
        }
    }

    #[test]
    fn focus_update_keeps_its_fields() {
        let ok =
            J::parse(r#"{"projectId":"/p","selection":null,"playhead":{"frame":1,"time_s":0.5},"scene_id":"s","note_id":"n3"}"#).unwrap();
        let u = parse_focus_update(&ok).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!((u.project_id.as_str(), u.scene_id.as_str(), u.note_id.as_str()), ("/p", Some("s"), Some("n3")));
        assert!(parse_focus_update(&J::parse(r#"{"projectId":"/p","extra":1}"#).unwrap()).is_err());
    }

    #[test]
    fn agent_presence_counts_only_fresh_heartbeats() {
        let docs = vec![
            J::parse(r#"{"schema":"mosio.agent/1","client":"claude","pid":5,"started":1,"last_seen":100,"last_tool":"x"}"#).unwrap(),
            J::parse(r#"{"schema":"mosio.agent/1","client":"old","pid":4,"started":1,"last_seen":10}"#).unwrap(),
            J::parse(r#"{"schema":"other","client":"x","pid":1,"started":1,"last_seen":1}"#).unwrap(),
        ];
        let r = evaluate_agents(&docs, 120);
        assert_eq!(r.get("count").and_then(J::as_f64), Some(1.0));
        assert_eq!(r.get("agents").and_then(J::as_arr).map(Vec::len), Some(2));
    }
}
