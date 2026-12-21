//! Typed errors. Every error that crosses the HTTP, MCP or event boundary is an [`AgentError`] with a stable
//! `code` (same `E_*` convention as the Core CLI), a message, a `retryable` flag and an optional `fix` hint.

use serde::Serialize;
use serde_json::Value;

#[derive(Debug, Clone, Serialize, thiserror::Error)]
#[error("{code}: {message}")]
pub struct AgentError {
    pub code: &'static str,
    pub message: String,
    pub retryable: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fix: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub details: Option<Value>,
}

impl AgentError {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        AgentError { code, message: message.into(), retryable: false, fix: None, details: None }
    }
    pub fn retryable(mut self) -> Self {
        self.retryable = true;
        self
    }
    pub fn fix(mut self, fix: impl Into<String>) -> Self {
        self.fix = Some(fix.into());
        self
    }
    pub fn details(mut self, d: Value) -> Self {
        self.details = Some(d);
        self
    }
    /// HTTP status for the host API.
    pub fn status(&self) -> u16 {
        match self.code {
            E_BAD_REQUEST | E_INVALID_ARGUMENT | E_PATH_DENIED => 400,
            E_UNAUTHORIZED => 401,
            E_FORBIDDEN | E_PERMISSION_DENIED => 403,
            E_NOT_FOUND | E_UNKNOWN_SESSION | E_UNKNOWN_PROVIDER => 404,
            E_TURN_ACTIVE | E_REVISION_CONFLICT | E_STALE_VERSION | E_ALREADY_RESOLVED => 409,
            E_UNSUPPORTED => 501,
            E_TIMEOUT => 504,
            _ => 500,
        }
    }
}

pub type AResult<T> = Result<T, AgentError>;

impl From<std::io::Error> for AgentError {
    fn from(e: std::io::Error) -> Self {
        AgentError::new(E_IO, e.to_string())
    }
}

impl From<serde_json::Error> for AgentError {
    fn from(e: serde_json::Error) -> Self {
        AgentError::new(E_BAD_REQUEST, format!("invalid JSON: {e}"))
    }
}

macro_rules! codes {
    ($($name:ident),* $(,)?) => { $(pub const $name: &str = stringify!($name);)* };
}
codes!(
    E_BAD_REQUEST,
    E_INVALID_ARGUMENT,
    E_UNAUTHORIZED,
    E_FORBIDDEN,
    E_NOT_FOUND,
    E_UNKNOWN_SESSION,
    E_UNKNOWN_PROVIDER,
    E_PROVIDER_UNAVAILABLE,
    E_PROVIDER_SPAWN,
    E_PROVIDER_EXITED,
    E_PROVIDER_PROTOCOL,
    E_PROVIDER_ERROR,
    E_PROTOCOL_VERSION,
    E_AUTH_REQUIRED,
    E_UNSUPPORTED,
    E_TIMEOUT,
    E_CANCELLED,
    E_TURN_ACTIVE,
    E_PERMISSION_DENIED,
    E_PATH_DENIED,
    E_REVISION_CONFLICT,
    E_STALE_VERSION,
    E_ALREADY_RESOLVED,
    E_CORE,
    E_NOT_LOGGED_IN,
    E_NOT_A_PROJECT,
    E_CLOUD,
    E_IO,
    E_INTERNAL,
);
