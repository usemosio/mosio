//! Structured logs: one JSON object per line on stderr, redacted. `MOSIO_AGENT_LOG=debug|info|warn|error`.

use serde_json::{Value, json};
use std::sync::LazyLock;

static LEVEL: LazyLock<u8> = LazyLock::new(|| match std::env::var("MOSIO_AGENT_LOG").as_deref() {
    Ok("debug") => 0,
    Ok("warn") => 2,
    Ok("error") => 3,
    _ => 1,
});

fn emit(level: u8, name: &str, msg: &str, fields: Value) {
    if level < *LEVEL {
        return;
    }
    let rec = json!({ "ts_ms": crate::store::now_ms(), "level": name, "msg": msg, "fields": crate::redact::json(&fields) });
    eprintln!("{rec}");
}

pub fn debug(msg: &str, f: Value) {
    emit(0, "debug", msg, f)
}
pub fn info(msg: &str, f: Value) {
    emit(1, "info", msg, f)
}
pub fn warn(msg: &str, f: Value) {
    emit(2, "warn", msg, f)
}
pub fn error(msg: &str, f: Value) {
    emit(3, "error", msg, f)
}
