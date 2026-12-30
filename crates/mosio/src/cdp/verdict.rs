//! Which reads a scene page may make.

use super::Policy;

/// Whether a page may read `url`: `None` = allowed, `Some(reason)` = blocked and recorded as a violation.
pub(super) fn verdict(policy: Option<&Policy>, url: &str) -> Option<String> {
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
pub(super) fn is_encoded_fragment(url: &str) -> bool {
    let path = url.split(['?', '#']).next().unwrap_or("");
    path.rsplit('/').next().is_some_and(|seg| seg.len() > 3 && seg.get(..3).is_some_and(|p| p.eq_ignore_ascii_case("%23")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_svg_fragment_resolved_as_a_path_is_not_a_read() {
        assert!(is_encoded_fragment("http://127.0.0.1:9/scenes/%23n"));
        assert!(is_encoded_fragment("http://127.0.0.1:9/scenes/%23noise?x=1"));
        assert!(!is_encoded_fragment("http://127.0.0.1:9/scenes/a.html"));
        assert!(!is_encoded_fragment("http://127.0.0.1:9/scenes/%23"));
        assert!(!is_encoded_fragment("http://127.0.0.1:9/%23x/a.png"));
    }
}
