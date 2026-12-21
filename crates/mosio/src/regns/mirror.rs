//! The GitHub mirror of mosio.me/r/: agent sandboxes often block mosio.me but allow GitHub. When the built-in
//! namespaces cannot be read from mosio.me, the same paths are read from `MIRROR_BASE`. The mirror is untrusted bytes:
//! item sha256 checks are unchanged, and the hashes come from the index (itself from the mirror in that mode).

use super::*;
use std::sync::atomic::{AtomicBool, Ordering};

/// A host that will not serve us (DNS failure, refused connection, 4xx other than 408 and 429): not retried, and the
/// mirror is used for the rest of the process.
#[derive(Debug)]
pub(crate) struct Unreachable(pub String);

impl std::fmt::Display for Unreachable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Unreachable {}

/// Is the primary (mosio.me) known to be unreachable, and was that said on stderr yet?
pub(crate) struct MirrorState {
    on: AtomicBool,
    said: AtomicBool,
}

pub(crate) static STATE: MirrorState = MirrorState::new();

impl MirrorState {
    pub(crate) const fn new() -> Self {
        Self { on: AtomicBool::new(false), said: AtomicBool::new(false) }
    }

    pub(crate) fn on(&self) -> bool {
        self.on.load(Ordering::Relaxed)
    }

    /// Remember that the primary is unreachable (use the mirror from now on) and say so once.
    pub(crate) fn mark(&self, reason: &str) {
        self.on.store(true, Ordering::Relaxed);
        self.say(reason);
    }

    /// Say once that the mirror is in use.
    pub(crate) fn say(&self, reason: &str) {
        if !self.said.swap(true, Ordering::Relaxed) {
            let first = reason.lines().next().unwrap_or("").trim();
            eprintln!("W_REGISTRY_MIRROR: mosio.me unreachable ({first}), using GitHub mirror");
        }
    }
}

/// Classify a failed curl run: `Some(reason)` when the host is unreachable (exit 6 DNS, 7 connect, or an HTTP status
/// 4xx other than 408 and 429, from the server with `-f` (22) or from a proxy's CONNECT answer (56)).
pub(crate) fn curl_unreachable(code: Option<i32>, stderr: &str) -> Option<String> {
    let line = stderr.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("").trim();
    let reason = |what: &str| Some(if line.is_empty() { what.to_string() } else { line.to_string() });
    match code {
        Some(6) => reason("cannot resolve the host"),
        Some(7) => reason("connection failed"),
        Some(22 | 56) => {
            // "returned error: 403", "CONNECT tunnel failed, response 403", "Received HTTP code 403 from proxy"
            let status = ["error: ", "response ", "code "].iter().find_map(|k| {
                let tail = &stderr[stderr.find(k)? + k.len()..];
                let n: String = tail.chars().take_while(char::is_ascii_digit).collect();
                (n.len() == 3).then(|| n.parse::<u16>().ok()).flatten()
            })?;
            crate::setup::status_unreachable(status).then(|| line.to_string())
        }
        _ => None,
    }
}

/// An error for a failed curl run, typed `Unreachable` underneath when it is that class.
pub(crate) fn curl_failure(code: Option<i32>, stderr: &str, msg: String) -> anyhow::Error {
    match curl_unreachable(code, stderr) {
        Some(r) => anyhow::Error::new(Unreachable(r)).context(msg),
        None => anyhow::anyhow!(msg),
    }
}

/// Read from `primary`, or from `mirror` when there is one and the primary fails. A failure that is not `Unreachable`
/// is tried once more first (a 5xx or a timeout); `Unreachable` is never retried, and it switches `state` to the
/// mirror, so later reads skip the primary.
pub(crate) fn with_mirror<T>(
    state: &MirrorState,
    primary: &str,
    mirror: Option<&str>,
    mut get: impl FnMut(&str) -> Result<T>,
) -> Result<T> {
    let Some(m) = mirror else { return get_retry(primary, &mut get) };
    if state.on() {
        return get(m);
    }
    match get_retry(primary, &mut get) {
        Ok(v) => Ok(v),
        Err(e) => {
            match e.downcast_ref::<Unreachable>() {
                Some(u) => state.mark(&u.0),
                None => state.say(&e.to_string()),
            }
            get(m)
        }
    }
}

fn get_retry<T>(url: &str, get: &mut impl FnMut(&str) -> Result<T>) -> Result<T> {
    match get(url) {
        Err(e) if e.downcast_ref::<Unreachable>().is_none() => {
            std::thread::sleep(std::time::Duration::from_secs(1));
            get(url)
        }
        r => r,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unreachable_primary_switches_to_the_mirror_without_a_retry_and_stays_there() {
        assert_eq!(
            curl_unreachable(Some(6), "curl: (6) Could not resolve host: mosio.me").as_deref(),
            Some("curl: (6) Could not resolve host: mosio.me")
        );
        assert!(curl_unreachable(Some(56), "curl: (56) CONNECT tunnel failed, response 403").is_some());
        assert!(curl_unreachable(Some(22), "curl: (22) The requested URL returned error: 404").is_some());
        assert!(curl_unreachable(Some(22), "curl: (22) The requested URL returned error: 503").is_none());
        assert!(curl_unreachable(Some(22), "curl: (22) The requested URL returned error: 429").is_none());
        assert!(curl_unreachable(Some(28), "curl: (28) Operation timed out").is_none());

        let state = MirrorState::new();
        let mut calls = vec![];
        let mut get = |u: &str| {
            calls.push(u.to_string());
            if u.contains("mosio.me") {
                Err(curl_failure(Some(7), "curl: (7) Failed to connect", "E_REGISTRY_OFFLINE: down".into()))
            } else {
                Ok(u.len())
            }
        };
        with_mirror(&state, "https://mosio.me/r/a.json", Some("https://mirror/r/a.json"), &mut get).expect("mirror");
        with_mirror(&state, "https://mosio.me/r/b.json", Some("https://mirror/r/b.json"), &mut get).expect("mirror again");
        assert_eq!(calls, ["https://mosio.me/r/a.json", "https://mirror/r/a.json", "https://mirror/r/b.json"]);
        assert!(state.on());
    }
}
