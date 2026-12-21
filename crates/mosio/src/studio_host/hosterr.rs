//! `HostError` of host.ts: a typed error (code + status) is answered as it is; anything else is a 500 whose message
//! is scrubbed of host paths.

use axum::response::{IntoResponse, Response};
use regex::Regex;
use std::sync::OnceLock;

/// The one error type of the host. Every failing handler returns it; [`IntoResponse`] answers it as the Node host does.
#[derive(Debug, Clone, thiserror::Error)]
pub enum HostError {
    /// a typed failure: answered with its own status and code
    #[error("{code}: {message}")]
    Typed { code: String, status: u16, message: String },
    /// an unexpected failure (a Node `Error` without `code`/`status`): logged, answered 500, message scrubbed
    #[error("{code}: {message}")]
    Unexpected { code: String, message: String },
}

impl HostError {
    pub fn new(code: &str, message: impl Into<String>, status: u16) -> Self {
        HostError::Typed { code: code.into(), status, message: message.into() }
    }

    /// 400 unless said otherwise (`HostError(code, message, status = 400)`)
    pub fn bad(code: &str, message: impl Into<String>) -> Self {
        Self::new(code, message, 400)
    }

    /// an error with only a message: the code is the message's `E_X:` prefix, else `E_HOST`
    pub fn raw(message: impl Into<String>) -> Self {
        let message = message.into();
        HostError::Unexpected { code: code_of(&message).unwrap_or("E_HOST").to_string(), message }
    }

    pub fn not_open() -> Self {
        Self::new("E_NOT_OPEN", "the project is not open in this Studio", 409)
    }

    pub fn code(&self) -> &str {
        match self {
            HostError::Typed { code, .. } | HostError::Unexpected { code, .. } => code,
        }
    }

    pub fn status(&self) -> u16 {
        match self {
            HostError::Typed { status, .. } => *status,
            HostError::Unexpected { .. } => 500,
        }
    }

    pub fn message(&self) -> &str {
        match self {
            HostError::Typed { message, .. } | HostError::Unexpected { message, .. } => message,
        }
    }

    pub fn is_typed(&self) -> bool {
        matches!(self, HostError::Typed { .. })
    }
}

impl IntoResponse for HostError {
    /// `{"ok":false,"code":...,"message":...}` with the error's status; an unexpected error is logged and shown without host paths
    fn into_response(self) -> Response {
        let status = self.status();
        let code = self.code().to_string();
        let message = match &self {
            HostError::Typed { message, .. } => message.clone(),
            HostError::Unexpected { message, .. } => {
                eprintln!("[studio host] {message}");
                slice_chars(&scrub_paths(message), 400)
            }
        };
        let body = crate::jobj![("ok", false), ("code", code), ("message", message)];
        let headers = [
            ("Content-Type", "application/json".to_string()),
            ("Cache-Control", "no-store".into()),
            ("X-Content-Type-Options", "nosniff".into()),
        ];
        super::web::bytes(status, &headers, body.compact().into_bytes())
    }
}

/// `/^([EW]_[A-Z0-9_]+):/` on a message
pub fn code_of(m: &str) -> Option<&str> {
    let b = m.as_bytes();
    if b.len() < 3 || !(b[0] == b'E' || b[0] == b'W') || b[1] != b'_' {
        return None;
    }
    let mut i = 2;
    while i < b.len() && (b[i].is_ascii_uppercase() || b[i].is_ascii_digit() || b[i] == b'_') {
        i += 1;
    }
    (i > 2 && b.get(i) == Some(&b':')).then(|| &m[..i])
}

/// `m.replace(/^[EW]_[A-Z0-9_]+:\s*/, "")`
pub fn strip_code(m: &str) -> &str {
    match code_of(m) {
        Some(c) => m[c.len() + 1..].trim_start(),
        None => m,
    }
}

/// host paths (two or more path segments) are not shown to the page
pub fn scrub_paths(m: &str) -> String {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    // the pattern is a constant, so a failure to build it cannot happen; the message would just stay as it is
    match RE.get_or_init(|| Regex::new(r#"(?:/[^\s:'"`]+){2,}"#).ok()) {
        Some(re) => re.replace_all(m, "<path>").into_owned(),
        None => m.to_string(),
    }
}

/// `s.slice(0, n)` (counted in characters here; the text is ASCII in practice)
pub fn slice_chars(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}
