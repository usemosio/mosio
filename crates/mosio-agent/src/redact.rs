//! Secret redaction for everything that is persisted or logged (journal, protocol log, provider stderr, audit).
//! Two layers: exact values of secret environment variables known to the host, and token-shaped patterns.

use regex::Regex;
use serde_json::Value;
use std::sync::{LazyLock, RwLock};

static PATTERNS: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    [
        r"sk-(?:ant-|proj-)?[A-Za-z0-9_\-]{16,}",
        r"gh[pousr]_[A-Za-z0-9]{20,}",
        r"github_pat_[A-Za-z0-9_]{20,}",
        r"xox[abpr]-[A-Za-z0-9\-]{10,}",
        r"AKIA[0-9A-Z]{16}",
        r"AIza[0-9A-Za-z_\-]{30,}",
        r"(?i)bearer\s+[A-Za-z0-9._\-]{16,}",
        r"eyJ[A-Za-z0-9_\-]{10,}\.[A-Za-z0-9_\-]{10,}\.[A-Za-z0-9_\-]{10,}",
    ]
    .iter()
    .map(|p| Regex::new(p).expect("static regex"))
    .collect()
});

static VALUES: LazyLock<RwLock<Vec<String>>> = LazyLock::new(|| RwLock::new(Vec::new()));

pub const MASK: &str = "[REDACTED]";

/// Register a secret value (e.g. an API key passed to a provider, a session token) for exact-match redaction.
pub fn register(secret: &str) {
    if secret.len() >= 8 {
        let mut v = VALUES.write().unwrap_or_else(|e| e.into_inner());
        if !v.iter().any(|s| s == secret) {
            v.push(secret.to_string());
        }
    }
}

/// Environment variable names whose values are treated as secrets.
pub fn is_secret_env(name: &str) -> bool {
    let n = name.to_ascii_uppercase();
    ["KEY", "TOKEN", "SECRET", "PASSWORD", "CREDENTIAL", "AUTH"].iter().any(|k| n.contains(k))
}

/// JSON field names whose string values are credentials (narrower than env names: a field called `key` is not).
pub fn is_secret_field(name: &str) -> bool {
    let n = name.to_ascii_uppercase().replace('-', "_");
    if n.ends_with("TOKENS") || n.ends_with("_COUNT") {
        return false;
    }
    n == "AUTHORIZATION"
        || n == "TOKEN"
        || n == "PASSWORD"
        || n == "SECRET"
        || ["API_KEY", "APIKEY", "_TOKEN", "ACCESS_TOKEN", "REFRESH_TOKEN", "SECRET", "PASSWORD", "CREDENTIAL", "PRIVATE_KEY", "ACCESS_KEY"]
            .iter()
            .any(|k| n.contains(k))
}

pub fn text(s: &str) -> String {
    let mut out = s.to_string();
    for v in VALUES.read().unwrap_or_else(|e| e.into_inner()).iter() {
        if out.contains(v.as_str()) {
            out = out.replace(v.as_str(), MASK);
        }
    }
    for re in PATTERNS.iter() {
        if re.is_match(&out) {
            out = re.replace_all(&out, MASK).into_owned();
        }
    }
    out
}

/// Redact every string in a JSON value; values under secret-looking keys are masked entirely.
pub fn json(v: &Value) -> Value {
    match v {
        Value::String(s) => Value::String(text(s)),
        Value::Array(a) => Value::Array(a.iter().map(json).collect()),
        Value::Object(o) => Value::Object(
            o.iter()
                .map(|(k, x)| {
                    let secret_key = matches!(x, Value::String(_)) && is_secret_field(k);
                    (k.clone(), if secret_key { Value::String(MASK.into()) } else { json(x) })
                })
                .collect(),
        ),
        _ => v.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masks_patterns_and_registered_values() {
        register("hunter2-very-secret");
        let s = text("key sk-ant-abcdefghijklmnopqrstu and hunter2-very-secret and Bearer abcdefghijklmnopqrstuvwxyz");
        assert!(!s.contains("sk-ant-abc"));
        assert!(!s.contains("hunter2"));
        assert!(!s.contains("abcdefghijklmnopqrstuvwxyz"));
        assert_eq!(text("plain text stays"), "plain text stays");
    }

    #[test]
    fn masks_secret_keys_in_json() {
        let v = json(
            &serde_json::json!({"OPENAI_API_KEY":"x","name":"Authorization","value":"y","inputTokens":5,"authorization":"z","key":"tool:apply","apiKey":"k","max_tokens":"9"}),
        );
        assert_eq!(v["key"], "tool:apply");
        assert_eq!(v["apiKey"], MASK);
        assert_eq!(v["max_tokens"], "9");
        assert_eq!(v["OPENAI_API_KEY"], MASK);
        assert_eq!(v["authorization"], MASK);
        assert_eq!(v["inputTokens"], 5);
        assert_eq!(v["value"], "y");
    }
}
