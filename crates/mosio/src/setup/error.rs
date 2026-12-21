//! Errors of `mosio setup`.

use std::path::Path;

#[derive(Debug, thiserror::Error)]
pub(crate) enum SetupError {
    #[error("toolchain.lock.json: {0}")]
    Lock(#[from] serde_json::Error),
    #[error("SHA-256 mismatch for {what}: got {got}, the lock pins {want}")]
    Checksum { what: String, got: String, want: String },
    #[error("refusing non-https URL {0}")]
    NotHttps(String),
    #[error("download of {url} failed: {msg}")]
    Http { url: String, msg: String },
    /// The host does not resolve or answers with a client error (403, 404): trying again will not help, so the next
    /// source is tried at once (a sandbox that blocks a host must not wait out retries).
    #[error("download of {url} failed: {msg}")]
    Unreachable { url: String, msg: String },
    #[error("{what}: {source}")]
    Io { what: String, source: std::io::Error },
    #[error("{0}")]
    Archive(String),
}

impl SetupError {
    pub(crate) fn io(what: impl AsRef<Path>, source: std::io::Error) -> Self {
        Self::Io { what: what.as_ref().display().to_string(), source }
    }
}

pub(crate) type Result<T> = std::result::Result<T, SetupError>;
