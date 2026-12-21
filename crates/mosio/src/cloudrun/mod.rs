//! `mosio cloudrun MODE`: the entrypoint of the Cloud Run render image, in Rust (no Python or Node in the image).
//!
//! ```text
//! mosio cloudrun job       fetch a project, render it, deliver the MP4 (Cloud Run job or `docker run`)
//! mosio cloudrun serve     HTTP service on $PORT: POST /render, /plan, /part, /assemble, /task, GET /healthz, /info
//! mosio cloudrun plan      split render, step 1: plan the parts, upload plan.json under MOSIO_SPLIT_PREFIX
//! mosio cloudrun part      step 2: render part CLOUD_RUN_TASK_INDEX (or MOSIO_PART) of the plan, upload it
//! mosio cloudrun assemble  step 3: download every part, join them, mix the audio once, deliver MOSIO_OUTPUT
//! mosio cloudrun doctor    `mosio doctor` (checks the pinned toolchain and the Chromium sandbox)
//! mosio cloudrun info      what the container sees: CPUs, cgroup limits, /tmp, user namespaces (one JSON line)
//! ```
//!
//! Each step spawns `mosio render` (or `check`, `import-hyperframes`, `render-assemble`) as a child process. Storage is
//! local paths, `gs://` (the GCS JSON API, token from the metadata server: no gcloud) and https URLs. The settings are
//! environment variables (`MOSIO_URL_ALLOWLIST`, `MOSIO_MAX_ARCHIVE_MB`, `MOSIO_WORK_DIR`, ...); docs/deploy/CLOUD-RUN.md.

mod cache;
mod ctx;
mod probe;
mod project;
mod render;
mod request;
mod run;
mod server;
mod storage;
mod task;
#[cfg(test)]
mod tests;

use ctx::{CrError, CrResult, Ctx, log, now_epoch};
use project::Source;
use render::{Common, assemble_job, part_job, plan_job, render_job, stamp};
use serde_json::{Value, json};
use std::sync::Arc;

#[derive(clap::Args)]
pub struct CloudrunArgs {
    /// job (default), serve, plan, part, assemble, doctor or info
    #[arg(default_value = "job")]
    pub mode: String,
}

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

fn int_env(name: &str) -> CrResult<Option<u64>> {
    env(name).map(|v| v.parse().map_err(|_| CrError::fail(format!("{name} must be a number")))).transpose()
}

/// Print a probe result and, when MOSIO_OUTPUT is gs:// or https://, store it there (a job's logs are slow to read).
fn emit_probe(ctx: &Ctx, text: &str) {
    println!("{text}");
    if let Some(dest) = env("MOSIO_OUTPUT").filter(|d| d.starts_with("gs://") || d.starts_with("https://")) {
        let dest = dest.replace("{task}", &std::env::var("CLOUD_RUN_TASK_INDEX").unwrap_or_else(|_| "0".into()));
        if let Err(e) = storage::upload_bytes(ctx, text.as_bytes(), &dest, "application/json") {
            log(&format!("probe result not stored: {e}"));
        }
    }
}

fn failed(e: &CrError) -> i32 {
    println!("{}", json!({"ok": false, "error": e.to_string()}));
    log(&format!("failed: {e}"));
    1
}

fn job_step(ctx: &Ctx, mode: &str) -> CrResult<Value> {
    let (dir, url, subdir) = (env("MOSIO_PROJECT_DIR"), env("MOSIO_PROJECT_URL"), env("MOSIO_PROJECT_SUBDIR"));
    let video = env("MOSIO_VIDEO");
    let extra = run::split_args(&env("MOSIO_RENDER_ARGS").unwrap_or_default()).map_err(CrError::Fail)?;
    let cache_url = env("MOSIO_CACHE_URL");
    let c = Common {
        src: Source { dir: dir.as_deref(), url: url.as_deref(), subdir: subdir.as_deref(), allow_local: true },
        video: video.as_deref(),
        extra: &extra,
        progress: env("MOSIO_PROGRESS").as_deref() == Some("1"),
        fps: None,
        cache_url: cache_url.as_deref(),
    };
    let no_env = Vec::new();
    if mode == "job" {
        return render_job(ctx, &no_env, &c, env("MOSIO_OUTPUT").as_deref());
    }
    let prefix = env("MOSIO_SPLIT_PREFIX")
        .ok_or_else(|| CrError::fail("set MOSIO_SPLIT_PREFIX (gs://bucket/runs/ID/ : where plan.json and the parts go)"))?;
    let begin = now_epoch();
    let mut out = match mode {
        "plan" => plan_job(ctx, &no_env, &c, &prefix, int_env("MOSIO_PARTS")?, int_env("MOSIO_MAX_FRAMES")?)?,
        "part" => {
            let idx = match int_env("MOSIO_PART")? {
                Some(i) => i,
                None => int_env("CLOUD_RUN_TASK_INDEX")?
                    .ok_or_else(|| CrError::fail("set MOSIO_PART, or run as a Cloud Run job task (CLOUD_RUN_TASK_INDEX)"))?,
            };
            part_job(ctx, &no_env, &c, &prefix, idx as usize)?
        }
        _ => assemble_job(ctx, &no_env, &c, &prefix, env("MOSIO_OUTPUT").as_deref())?,
    };
    stamp(ctx, &mut out, begin, mode);
    if prefix.starts_with("gs://") && ctx.sidecar {
        // PREFIX/result-KIND[-N].json, for a harness
        let name = if mode == "part" { format!("result-part-{}.json", out["index"]) } else { format!("result-{mode}.json") };
        if let Err(e) = storage::upload_bytes(ctx, out.to_string().as_bytes(), &render::join_url(&prefix, &name), "application/json") {
            log(&format!("sidecar not written: {e}"));
        }
    }
    Ok(out)
}

fn serve_main(ctx: Arc<Ctx>) -> anyhow::Result<i32> {
    let port: u16 = env("PORT").map(|p| p.parse()).transpose()?.unwrap_or(8080);
    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build()?;
    rt.block_on(async {
        let listener = tokio::net::TcpListener::bind(("0.0.0.0", port)).await?;
        server::serve(ctx, listener).await?;
        Ok(0)
    })
}

/// Run one mode; the return value is the process exit code.
pub fn run(a: &CloudrunArgs) -> anyhow::Result<i32> {
    let ctx = Arc::new(Ctx::from_env());
    match a.mode.as_str() {
        "serve" => serve_main(ctx),
        "job" | "plan" | "part" | "assemble" => match job_step(&ctx, &a.mode) {
            Ok(out) => {
                println!("{out}");
                Ok(0)
            }
            Err(e) => Ok(failed(&e)),
        },
        "info" => {
            emit_probe(&ctx, &probe::info_data().to_string());
            Ok(0)
        }
        "doctor" => {
            let out = std::process::Command::new(&ctx.mosio)
                .arg("doctor")
                .stdin(std::process::Stdio::null())
                .stderr(std::process::Stdio::inherit())
                .output()?;
            emit_probe(&ctx, &String::from_utf8_lossy(&out.stdout));
            Ok(out.status.code().unwrap_or(1))
        }
        other => anyhow::bail!("E_BAD_ARGS: unknown cloudrun mode {other:?} (job, serve, plan, part, assemble, doctor, info)"),
    }
}
