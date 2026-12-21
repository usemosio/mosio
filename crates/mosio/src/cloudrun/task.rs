//! `POST /task`: one task of Mosio Cloud's worker (`mosio task`: an inspection, or a media copy) on this warm instance,
//! instead of a fresh Cloud Run job execution, which spends about 25 s starting before the task runs. The body carries
//! what the job execution's environment would: the task, the signed URL of its manifest, and the task's own variables.
//! The task runs as a child `mosio task` in a folder of its own, under the request's deadline; its files go up to the
//! manifest's signed URLs exactly as in the job, and the reply says only how it exited.
//!
//! Off unless `MOSIO_TASK_URL_PREFIX` lists where manifests may come from (comma-separated URL prefixes, such as
//! `https://storage.googleapis.com/mosio-tasks-PROJECT/tasks/`): without it the route answers 404 `tasks_off`.

use super::ctx::{CrResult, Ctx, now_epoch, round};
use super::run::{Env, run_code};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::time::Duration;

/// The tasks this service runs: no `import` (it needs a network this service does not have), no `render` (that is
/// `/render`), no `matte` (long, and the job sizes it).
const TASKS: &[&str] = &["inspect", "media"];
const MAX_VARS: usize = 64;
const MAX_VALUE: usize = 4096;

#[derive(Debug)]
pub struct TaskReq {
    pub task: String,
    pub manifest_url: String,
    pub env: Env,
    /// The worker's timeout for the task; the service's own deadline still caps it.
    pub timeout: Option<Duration>,
}

#[derive(Deserialize)]
struct Body {
    task: Option<String>,
    manifest_url: Option<String>,
    #[serde(default)]
    env: BTreeMap<String, String>,
    timeout_s: Option<u64>,
}

/// `MOSIO_TASK_URL_PREFIX`: where a manifest may come from. Empty: the route is off.
pub fn prefixes() -> Vec<String> {
    prefixes_in(&std::env::var("MOSIO_TASK_URL_PREFIX").unwrap_or_default())
}

fn prefixes_in(raw: &str) -> Vec<String> {
    raw.split(',').map(str::trim).filter(|p| p.starts_with("https://") && p[8..].contains('/')).map(String::from).collect()
}

/// A variable the task reads (`AT`, `MODE`, `KIND`, ...): upper case, and none of the names that set up the process or
/// this instance.
fn allowed_var(k: &str) -> bool {
    let shape = k.len() <= 64
        && k.chars().next().is_some_and(|c| c.is_ascii_uppercase())
        && k.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_');
    let reserved = matches!(k, "TASK" | "TASK_MANIFEST" | "TMPDIR" | "HOME" | "PATH" | "PORT" | "USER" | "SHELL")
        || ["MOSIO_", "LD_", "GOOGLE_", "K_", "CLOUD_RUN_", "GCE_", "RUST_"].iter().any(|p| k.starts_with(p));
    shape && !reserved
}

pub fn parse_task(bytes: &[u8], prefixes: &[String]) -> Result<TaskReq, String> {
    let b: Body = serde_json::from_slice(bytes).map_err(|_| "invalid JSON".to_string())?;
    let task = b.task.unwrap_or_default();
    if !TASKS.contains(&task.as_str()) {
        return Err(format!("task must be one of: {}", TASKS.join(", ")));
    }
    let url = b.manifest_url.unwrap_or_default();
    if url.contains("..") || url.contains('\\') || !prefixes.iter().any(|p| url.starts_with(p.as_str())) {
        return Err("manifest_url is not under MOSIO_TASK_URL_PREFIX".into());
    }
    if b.env.len() > MAX_VARS {
        return Err(format!("at most {MAX_VARS} variables"));
    }
    if let Some(k) = b.env.keys().find(|k| !allowed_var(k)) {
        return Err(format!("variable not allowed: {k}"));
    }
    if b.env.values().any(|v| v.len() > MAX_VALUE || v.contains('\0')) {
        return Err("a variable's value is too long or holds a NUL".into());
    }
    Ok(TaskReq {
        task,
        manifest_url: url,
        env: b.env.into_iter().collect(),
        timeout: b.timeout_s.filter(|s| *s > 0).map(Duration::from_secs),
    })
}

/// Runs the task in a fresh folder (its `job/` and `out/` never meet another request's) and reports its exit code.
pub fn run_task(ctx: &Ctx, req: &TaskReq) -> CrResult<Value> {
    let begin = now_epoch();
    let dir = tempfile::Builder::new().prefix("mosio-task-").tempdir()?;
    let mut env = req.env.clone();
    env.push(("TASK".into(), req.task.clone()));
    env.push(("TASK_MANIFEST".into(), req.manifest_url.clone()));
    env.push(("TMPDIR".into(), dir.path().to_string_lossy().into_owned()));
    let code = run_code(ctx, &["task".into(), req.task.clone()], &env)?;
    let n = ctx.next_render();
    Ok(json!({
        "ok": true,
        "task": req.task,
        "exit_code": code,
        "seconds": round(now_epoch() - begin, 2),
        "instance": ctx.instance_block(n, begin, json!({})),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pre() -> Vec<String> {
        vec!["https://storage.googleapis.com/tasks-b/tasks/".into()]
    }

    #[test]
    fn a_task_request_is_read_and_checked() {
        let ok = br#"{"task":"inspect","manifest_url":"https://storage.googleapis.com/tasks-b/tasks/u/manifest.json?X-Goog-Signature=a","env":{"AT":"1,2","ENTRY":"index.html"},"timeout_s":180}"#;
        let r = parse_task(ok, &pre()).unwrap();
        assert_eq!(r.task, "inspect");
        assert_eq!(r.env, vec![("AT".to_string(), "1,2".to_string()), ("ENTRY".to_string(), "index.html".to_string())]);
        assert_eq!(r.timeout, Some(Duration::from_secs(180)));

        let refused = |body: &str| parse_task(body.as_bytes(), &pre()).unwrap_err();
        assert!(refused(r#"{"task":"import","manifest_url":"https://storage.googleapis.com/tasks-b/tasks/m"}"#).contains("task must be"));
        assert!(refused(r#"{"task":"media","manifest_url":"https://storage.googleapis.com/other/tasks/m"}"#).contains("PREFIX"));
        assert!(refused(r#"{"task":"media","manifest_url":"https://storage.googleapis.com/tasks-b/tasks/../x"}"#).contains("PREFIX"));
        assert!(refused(r#"{"task":"media","manifest_url":"https://storage.googleapis.com.evil/tasks-b/tasks/m"}"#).contains("PREFIX"));
        for k in ["TASK_MANIFEST", "LD_PRELOAD", "MOSIO_URL_ALLOWLIST", "PATH", "lower", "A-B", "GOOGLE_CREDENTIALS"] {
            let body = format!(r#"{{"task":"media","manifest_url":"https://storage.googleapis.com/tasks-b/tasks/m","env":{{"{k}":"x"}}}}"#);
            assert!(refused(&body).contains("not allowed"), "{k}");
        }
        assert_eq!(refused("nope"), "invalid JSON");
    }

    #[test]
    fn only_https_prefixes_with_a_path_turn_the_route_on() {
        let got = prefixes_in("https://storage.googleapis.com/b/, http://x/y/, https://host,");
        assert_eq!(got, vec!["https://storage.googleapis.com/b/".to_string()]);
        assert!(prefixes_in("").is_empty());
    }
}
