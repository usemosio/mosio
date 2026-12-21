//! `mosio task`: the entrypoint of the task container of Mosio Cloud's worker (`TASK` + `TASK_MANIFEST` in the
//! environment of a Cloud Run job execution), in Rust. It runs the tasks the Node `mosio-task` image ran:
//!
//! - `media`: an upload's edit copy (`MODE=prepare`) or the measurements of one (`MODE=analyze`), see [`media`];
//! - `inspect`: stills + a check report of a composition for `inspect_composition`, see [`engine`];
//! - `render`: one composition rendered to `video.mp4` (the worker's `ENGINE=mosio`), see [`engine`];
//! - `import`: the video of a social post, fetched with yt-dlp (the one task with a network), see [`import`];
//! - `matte`: a person cut out of a stretch of an edit copy, see [`matte`] (the MODNet model is in the image).
//!
//! The container holds no credentials. The manifest (`{inputs: [{path, url}], outputs: [{name, url, headers?}]}`) is
//! read from `TASK_MANIFEST` (a signed URL, or `file://` for tests), every input is downloaded under `<work>/job/`, the
//! task writes `<work>/out/`, and each output the manifest names is uploaded to its URL. `result.json` is uploaded
//! even when the task failed (it says why). Exit codes: the task's own (0 or 1); 2 when the manifest, an input or an
//! output could not be moved (the worker reads that as a failed execution).

mod analysis;
mod engine;
mod import;
mod io;
mod matte;
mod media;
#[cfg(test)]
mod tests;

use anyhow::{Context, Result};
use serde::Deserialize;
use std::path::{Component, Path, PathBuf};

#[derive(clap::Args, Debug)]
pub struct TaskArgs {
    /// which task to run (default: the TASK environment variable): media, inspect, render, matte or import
    pub task: Option<String>,
}

#[derive(Deserialize)]
struct Manifest {
    #[serde(default)]
    inputs: Vec<Input>,
    #[serde(default)]
    outputs: Vec<Output>,
}

#[derive(Deserialize)]
struct Input {
    path: String,
    url: String,
}

#[derive(Deserialize)]
pub(crate) struct Output {
    pub name: String,
    pub url: String,
    /// headers the signed URL requires (`x-goog-content-length-range`)
    #[serde(default)]
    pub headers: std::collections::BTreeMap<String, String>,
}

/// What a task asks of its runner.
#[derive(Debug, thiserror::Error)]
pub(crate) enum TaskError {
    #[error("path tidak valid: {0}")]
    BadPath(String),
}

/// Only plain relative paths inside the job folder (the worker wrote them, but still).
fn in_job(root: &Path, rel: &str) -> Result<PathBuf, TaskError> {
    let p = Path::new(rel);
    if rel.is_empty() || p.is_absolute() || p.components().any(|c| !matches!(c, Component::Normal(_))) {
        return Err(TaskError::BadPath(rel.into()));
    }
    Ok(root.join(p))
}

fn log(msg: &str) {
    eprintln!("mosio-task: {msg}");
}

/// Runs the task named by `args` or `TASK`; returns the process exit code.
pub fn run(args: &TaskArgs) -> Result<i32> {
    let env = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
    let task = args.task.clone().or_else(|| env("TASK")).unwrap_or_default();
    let Some(manifest_url) = env("TASK_MANIFEST") else {
        log("TASK atau TASK_MANIFEST tidak valid");
        return Ok(2);
    };
    if !matches!(task.as_str(), "media" | "inspect" | "render" | "matte" | "import") {
        log(&format!("TASK {task:?} tidak dijalankan image ini"));
        return Ok(2);
    }
    let work = PathBuf::from(env("TMPDIR").unwrap_or_else(|| "/tmp".into()));
    let (job, out) = (work.join("job"), work.join("out"));

    let manifest = match fetch_all(&manifest_url, &work, &job, &out) {
        Ok(m) => m,
        Err(e) => {
            log(&format!("{e:#}"));
            return Ok(2);
        }
    };
    // the task gets its own variables, never the manifest's write URLs
    let get = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
    let code = match task.as_str() {
        "inspect" => engine::inspect(&get, &job, &out, &work),
        "render" => engine::render(&get, &job, &out, &work),
        "import" => import::run(&get, &job, &out, &work),
        "matte" => matte::run_from_env(&get, &job.join("source"), &out, &work),
        _ => media::run_from_env(&|k| std::env::var(k).ok(), &job.join("source"), &out),
    };
    match upload_all(&manifest, &out) {
        Ok(sent) => log(&format!("selesai dengan kode {code}, {sent} file keluar")),
        Err(e) => {
            log(&format!("{e:#}"));
            return Ok(2);
        }
    }
    Ok(code)
}

fn fetch_all(manifest_url: &str, work: &Path, job: &Path, out: &Path) -> Result<Manifest> {
    std::fs::create_dir_all(job)?;
    std::fs::create_dir_all(out)?;
    let raw = work.join("manifest.json");
    io::fetch_to(manifest_url, &raw)?;
    let manifest: Manifest = serde_json::from_slice(&std::fs::read(&raw)?).context("manifest tidak valid")?;
    for input in &manifest.inputs {
        io::fetch_to(&input.url, &in_job(job, &input.path)?)?;
    }
    log(&format!("{} file masuk", manifest.inputs.len()));
    Ok(manifest)
}

fn upload_all(manifest: &Manifest, out: &Path) -> Result<usize> {
    let mut sent = 0;
    for o in &manifest.outputs {
        let file = out.join(&o.name);
        if o.name.contains('/') || !file.is_file() {
            continue;
        }
        io::send(&file, o)?;
        sent += 1;
    }
    Ok(sent)
}
