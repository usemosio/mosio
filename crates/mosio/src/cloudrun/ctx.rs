//! Shared state and the error type of the Cloud Run entrypoint.

use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// One `mosio check` / `import-hyperframes` finding: `{code, message, fix}`.
#[derive(Debug, Clone, PartialEq)]
pub struct Issue {
    pub code: String,
    pub message: String,
    pub fix: String,
}

impl Issue {
    pub fn to_json(&self) -> Value {
        json!({"code": self.code, "message": self.message, "fix": self.fix})
    }
}

#[derive(Debug, thiserror::Error)]
pub enum CrError {
    /// This instance could not do the work (HTTP 500).
    #[error("{0}")]
    Fail(String),
    /// The project itself was refused: the caller's input is wrong, a retry gets the same answer (HTTP 422).
    #[error("{message}")]
    CheckFailed { message: String, issues: Vec<Issue> },
    /// A remote object answered with an HTTP status (HTTP 502 on the service).
    #[error("HTTP Error {0}: {1}")]
    Status(u16, String),
    /// A transfer broke (HTTP 502 on the service).
    #[error("{0}")]
    Transfer(String),
    /// The step was stopped from outside: it ran past its deadline (`render_deadline`), or its client went away
    /// (`client_gone`). Its child processes are killed; HTTP 504 on the service.
    #[error("{message}")]
    Stopped { code: &'static str, message: String },
}

impl CrError {
    pub fn fail(msg: impl Into<String>) -> CrError {
        CrError::Fail(msg.into())
    }
}

impl From<std::io::Error> for CrError {
    fn from(e: std::io::Error) -> CrError {
        CrError::Transfer(e.to_string())
    }
}

impl From<serde_json::Error> for CrError {
    fn from(e: serde_json::Error) -> CrError {
        CrError::Fail(e.to_string())
    }
}

pub type CrResult<T> = Result<T, CrError>;

/// Settings read once from the environment, and what an instance remembers about itself.
pub struct Ctx {
    /// The `mosio` binary child steps run (default: this executable).
    pub mosio: PathBuf,
    /// `MOSIO_URL_ALLOWLIST`: hosts and `gs://bucket` prefixes; empty means any.
    pub allowlist: Vec<String>,
    pub gcs_endpoint: String,
    /// `MOSIO_GCS_TOKEN`: an access token to use instead of the metadata server's.
    pub gcs_token: Option<String>,
    pub max_archive: u64,
    pub work_dir: PathBuf,
    pub verify: bool,
    pub sidecar: bool,
    pub instance: String,
    pub started: f64,
    pub renders: AtomicU64,
}

pub fn now_epoch() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

pub fn round(v: f64, places: i32) -> f64 {
    let k = 10f64.powi(places);
    (v * k).round() / k
}

pub fn log(msg: &str) {
    eprintln!("[mosio-cloudrun] {msg}");
}

fn env_text(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

impl Ctx {
    pub fn from_env() -> Ctx {
        let list = env_text("MOSIO_URL_ALLOWLIST").unwrap_or_default();
        let mb: u64 = env_text("MOSIO_MAX_ARCHIVE_MB").and_then(|v| v.parse().ok()).unwrap_or(512);
        let id = blake3::hash(format!("{}-{}", std::process::id(), now_epoch()).as_bytes()).to_hex().to_string();
        Ctx {
            mosio: env_text("MOSIO_BIN")
                .map(PathBuf::from)
                .or_else(|| std::env::current_exe().ok())
                .unwrap_or_else(|| PathBuf::from("mosio")),
            allowlist: list.split(',').map(str::trim).filter(|s| !s.is_empty()).map(String::from).collect(),
            gcs_endpoint: env_text("MOSIO_GCS_ENDPOINT")
                .unwrap_or_else(|| "https://storage.googleapis.com".into())
                .trim_end_matches('/')
                .to_string(),
            gcs_token: env_text("MOSIO_GCS_TOKEN"),
            max_archive: mb << 20,
            work_dir: PathBuf::from(env_text("MOSIO_WORK_DIR").unwrap_or_else(|| "/tmp/mosio-work".into())),
            verify: std::env::var("MOSIO_VERIFY").as_deref() == Ok("1"),
            sidecar: std::env::var("MOSIO_RESULT_SIDECAR").as_deref().unwrap_or("1") == "1",
            instance: id[..12].to_string(),
            started: now_epoch(),
            renders: AtomicU64::new(0),
        }
    }

    /// The instance block every step reports (cold-start evidence, timestamps); a harness reads it.
    pub fn instance_block(&self, render_n: u64, begin: f64, extra: Value) -> Value {
        let mut v = json!({
            "id": self.instance, "render_n": render_n, "started_epoch": round(self.started, 3), "begin_epoch": round(begin, 3),
            "end_epoch": round(now_epoch(), 3), "cpus": super::probe::cpu_limit(), "task": std::env::var("CLOUD_RUN_TASK_INDEX").ok(),
            "revision": std::env::var("K_REVISION").ok(),
        });
        if let (Some(o), Some(e)) = (v.as_object_mut(), extra.as_object()) {
            for (k, x) in e {
                o.insert(k.clone(), x.clone());
            }
        }
        v
    }

    /// Count one more finished step and return its number (1 on a cold instance).
    pub fn next_render(&self) -> u64 {
        self.renders.fetch_add(1, Ordering::SeqCst) + 1
    }
}
