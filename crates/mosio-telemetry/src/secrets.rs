//! Credential-shaped strings, shared by the two places that must never carry one: the telemetry scrubber (which masks
//! them, see [`crate::scrub`]) and the revision store (which refuses a message or note that holds one, see [`find`]).
//!
//! [`VENDOR_SHAPES`] is the list both use: strings that are credentials by their form alone. [`find`] adds the
//! rules that need care to avoid refusing ordinary prose: `Bearer` values, `token=value` pairs and long mixed-case
//! letter-digit strings. Commit ids (hex) and kebab-case or path-like names do not match.

use regex::Regex;
use std::sync::LazyLock;

/// (kind, pattern): a match is a credential by its shape alone.
pub const VENDOR_SHAPES: &[(&str, &str)] = &[
    ("API key", r"\bsk-(?:ant-|proj-)?[A-Za-z0-9_\-]{16,}"),
    ("GitHub token", r"\bgh[pousr]_[A-Za-z0-9]{20,}"),
    ("GitHub token", r"\bgithub_pat_[A-Za-z0-9_]{20,}"),
    ("Slack token", r"\bxox[abpr]-[A-Za-z0-9\-]{10,}"),
    ("AWS access key", r"\bAKIA[0-9A-Z]{16}\b"),
    ("Google API key", r"\bAIza[0-9A-Za-z_\-]{30,}"),
    ("JWT", r"\beyJ[A-Za-z0-9_\-]{10,}\.[A-Za-z0-9_\-]{10,}\.[A-Za-z0-9_\-]{10,}"),
];

static SHAPES: LazyLock<Vec<(&'static str, Regex)>> =
    LazyLock::new(|| VENDOR_SHAPES.iter().map(|(k, p)| (*k, Regex::new(p).expect("static regex"))).collect());
static BEARER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bbearer\s+([A-Za-z0-9+/=._\-]{12,})").expect("static regex"));
/// `token=abc12345`, `"api_key": "abc12345"`: only the names that are credentials, not `session` or `cookie`
static PAIR: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?i)\b(?:[a-z0-9]+[_-])*(?:token|secret|passw(?:or)?d|api[_-]?key|access[_-]?key|private[_-]?key)["']?\s*[=:]\s*["']?([^\s,;&'"}]{8,})"#,
    )
    .expect("static regex")
});
static LONG_MIXED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[A-Za-z0-9]{24,}").expect("static regex"));

fn has_digit(s: &str) -> bool {
    s.bytes().any(|b| b.is_ascii_digit())
}

/// What kind of credential `text` appears to contain, or `None`. The kind is a short label; the match itself is never
/// returned, so it cannot leak through an error message.
pub fn find(text: &str) -> Option<&'static str> {
    if let Some((k, _)) = SHAPES.iter().find(|(_, r)| r.is_match(text)) {
        return Some(k);
    }
    if BEARER.captures_iter(text).any(|c| has_digit(&c[1]) && c[1].bytes().any(|b| b.is_ascii_alphabetic())) {
        return Some("Bearer token");
    }
    if PAIR.captures_iter(text).any(|c| has_digit(&c[1])) {
        return Some("token or password assignment");
    }
    for m in LONG_MIXED.find_iter(text) {
        let s = m.as_str().as_bytes();
        if s.iter().any(u8::is_ascii_uppercase) && s.iter().any(u8::is_ascii_lowercase) && s.iter().any(u8::is_ascii_digit) {
            return Some("long mixed-case letter-digit string");
        }
    }
    None
}

/// The refusal text for `what` (e.g. "the revision message") when it holds a credential; the caller prefixes the code.
/// `None` when the text is clean.
pub fn refusal(what: &str, text: &str) -> Option<String> {
    find(text).map(|kind| {
        format!(
            "{what} looks like it contains a credential ({kind}); write [REDACTED] in its place, or describe the change without the value"
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn credential_shapes_are_found() {
        for (text, kind) in [
            ("use sk-ant-api03-AbCdEfGhIjKlMnOpQrSt for it", "API key"),
            ("ghp_abcdefghijklmnopqrstuvwxyz0123456789", "GitHub token"),
            ("key AKIAIOSFODNN7EXAMPLE leaked", "AWS access key"),
            ("xoxb-123456789012-abcdefghij", "Slack token"),
            ("eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dBjftJeZ4CVPmB92K27uhbUJU1p1r", "JWT"),
            ("curl -H 'Authorization: Bearer abc123def456ghi789'", "Bearer token"),
            ("set token=abc12345xyz then retry", "token or password assignment"),
            ("{\"api_key\": \"k9f8d7s6a5\"}", "token or password assignment"),
            ("OPENAI_API_KEY=Zx81kq92LmN3", "token or password assignment"),
            ("pasted Qm9xV2pLc1R5dUk4bE1hNHJ6Y3A3 by mistake", "long mixed-case letter-digit string"),
        ] {
            assert_eq!(find(text), Some(kind), "{text}");
        }
    }

    #[test]
    fn ordinary_text_is_not_refused() {
        for text in [
            "tighten the intro title and move the logo to the corner",
            "agent: registry add lower-third-v2 (prop_0123456789ab)",
            "restore revision 9f2c1b7a4d3e5f60 and render again",
            "fixes b7e1c3a9d4f2086517a3c9e0b2d4f6a8c1e3b5d7 on the timeline",
            "scenes/intro-title-sequence-final-v2/main.html",
            "risk-assessment-framework-overview-slides",
            "Bearer tokens are described in the security notes",
            "basic authentication is not used here",
            "token: refresh the cache before each render",
            "the session: new flow starts at 2024-review",
            "the password is asked for on the sign-in card",
            "RenderCompositionBundleManifestHandler",
            "ABCDEF0123456789ABCDEF0123456789",
            "",
        ] {
            assert_eq!(find(text), None, "{text}");
        }
    }

    #[test]
    fn refusal_names_the_kind_and_never_the_value() {
        let r = refusal("the revision message", "token=abc12345xyz").unwrap();
        assert!(r.contains("the revision message") && r.contains("[REDACTED]") && !r.contains("abc12345xyz"));
        assert!(refusal("x", "fine").is_none());
    }
}
