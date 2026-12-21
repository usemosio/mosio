//! The contracts between the parts of the Rust Studio host, so they can be written and tested apart.
//!
//! ```text
//! mod.rs      start-up, flags, JSON line, shutdown            (host)
//! api.rs      /__studio/api/*, static Studio, guards          (host)  uses settings.rs, scaffold.rs, bridge.rs
//! bridge.rs   one bridge per opened project: /rpc websocket, /files /stills /media, preview origin  (rpc.rs + preview.rs)
//! rpc.rs      RuntimeServer: sessions, event replay, idempotency, cancel, deadlines, method table
//! engine.rs   LocalCoreEngine: the RPC handlers (mosio CLI calls + proto.rs)
//! proto.rs    packages/protocol derive logic on serde_json::Value (snapshot, timeline, revisions, diff, findings)
//! preview.rs  PreviewOrigin (the isolated origin that serves a project's scenes) + the inline media proxy
//! ```

use serde_json::Value;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

/// A failed method: the `error` object of a response envelope (`MosioError.toJSON()` in packages/protocol).
#[derive(Debug, Clone)]
pub struct RpcError {
    pub code: String,
    pub message: String,
    pub retryable: bool,
    pub fix: Option<String>,
    pub details: Option<Value>,
}

impl RpcError {
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        RpcError { code: code.into(), message: message.into(), retryable: false, fix: None, details: None }
    }
}

impl From<super::core::CoreError> for RpcError {
    fn from(e: super::core::CoreError) -> Self {
        RpcError {
            retryable: matches!(e.code.as_str(), "E_TIMEOUT" | "E_BUSY"),
            code: e.code,
            message: e.message,
            fix: None,
            details: e.details,
        }
    }
}

/// What the RPC server tells a handler about the request it serves (`HandlerContext` in server.ts).
pub struct HandlerCtx {
    /// set when the client cancelled, the deadline passed or the connection closed: a handler stops when it can
    pub cancel: Arc<AtomicBool>,
    pub base_revision: Option<String>,
    pub base_tree: Option<String>,
    pub session_id: String,
    /// current event sequence: snapshots carry it as their resync anchor
    pub last_seq: u64,
    pub idempotency_key: Option<String>,
}

/// Pushes an event (`EngineEventData`, e.g. {"type":"revision.created",...}) to every connected session.
pub type Emit = Arc<dyn Fn(Value) + Send + Sync>;

/// The engine behind the RPC server (`Engine` in server.ts).
pub trait Engine: Send + Sync {
    /// the `CapabilitiesData` document
    fn capabilities(&self) -> Value;
    /// None = this engine has no handler for `method` (the server answers `E_UNSUPPORTED`); params are already
    /// checked to be an object, and have NOT had zod defaults applied: handlers apply them (preset "default", ...)
    fn handle(&self, method: &str, params: Value, ctx: &HandlerCtx) -> Option<Result<Value, RpcError>>;
    /// start watching a project directory for changes (emits events)
    fn watch(&self, _dir: &Path) {}
    /// stop watchers, kill running Core children
    fn close(&self) {}
}

/// What the bridge offers the engine (the closures `fileUrl`, `stableFileUrl`, `mediaUrl`, `previewOrigin`, `documentOrigin`
/// that startBridge passes to `LocalCoreEngine`).
pub trait BridgeUrls: Send + Sync {
    /// `<base>/files/<uuid>.<ext>` for a file the Core produced; expires after `ttl`
    fn file_url(&self, abs: &Path, ttl: Option<Duration>) -> String;
    /// `<base>/stills/<hash>.<ext>`, content addressed
    fn stable_file_url(&self, abs: &Path, hash: &str, ext: &str, ttl: Option<Duration>) -> String;
    /// `<base>/media/<token>/<rel>` for a declared audio/video asset of the project
    fn media_url(&self, dir: &Path, rel: &str) -> String;
    /// the isolated origin serving the project's scenes, started on first use
    fn preview_origin(&self, dir: &Path) -> Result<String, RpcError>;
    /// the origin scene documents run on (see PreviewOrigin.documentOrigin)
    fn document_origin(&self, dir: &Path) -> Result<String, RpcError>;
}
