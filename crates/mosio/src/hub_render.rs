//! Cloud render on a Hub (phase 2 of docs/design/HUB.md, first slice): a render of a revision a project already has on
//! the Hub, queued with preview before final, executed by the same split pipeline the Cloud Run deployment uses (plan,
//! the parts the shared segment cache does not hold, assemble), with one segment cache for every project on the Hub.
//!
//! ```text
//! POST /api/v1/projects/{owner}/{project}/renders {revision, priority: preview|final}   write   202 {job}
//! GET  /api/v1/renders?limit=&cursor=                                                    token   200 {items, next_cursor}
//! GET  /api/v1/renders/{id}                                                              read    200 {job}
//! GET  /api/v1/renders/{id}/video                                                        read    200 video/mp4 (302 to storage)
//! GET  /api/v1/renders/{id}/comments                                                     read    200 {job, comments}
//! GET  /v/{share}.mp4                                                                    anyone  200 video/mp4 (done jobs, Range; 302)
//! GET  /review/{share}  (+ /comments; the old /r/{share} redirects)                      anyone  review page and comments (hub_review.rs)
//! ```
//!
//! The executor here runs on the Hub's own machine, one child `mosio` process per step (as the Hub's user, which is never
//! root). A Cloud Run executor replaces `run_job` without changing the API. Jobs are files under
//! `ROOT/renders/{id}/job.json`: a queued job survives a restart; a running one is marked failed (interrupted).
//!
//! With S3-compatible storage (`MOSIO_HUB_S3_*`), a finished video is also uploaded there, and its two video routes
//! answer 302 to a one-hour presigned GET of that copy; until the upload is done (or when it failed) the Hub streams it.

use crate::remote_serve::{Body, Req, Resp, json_resp};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

/// Jobs one owner may have queued or running at once.
const MAX_OPEN_PER_OWNER: usize = 20;
/// Renders one page of `GET /api/v1/renders` holds by default, and at most.
const LIST_DEFAULT: usize = 20;
const LIST_MAX: usize = 100;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Job {
    pub id: String,
    pub owner: String,
    pub project: String,
    pub revision: String,
    /// preview | final
    pub priority: String,
    /// final | draft: a draft renders with the `draft` output preset (half size, quick encode unless the project defines it)
    #[serde(default = "final_quality")]
    pub quality: String,
    /// queued | running | done | failed
    pub state: String,
    pub requested_by: String,
    pub created_at: u64,
    #[serde(default)]
    pub started_at: Option<u64>,
    #[serde(default)]
    pub finished_at: Option<u64>,
    /// the unguessable name of the public link, `/v/{share}.mp4`
    pub share: String,
    #[serde(default)]
    pub segments_total: Option<u64>,
    #[serde(default)]
    pub segments_cached: Option<u64>,
    #[serde(default)]
    pub frames: Option<u64>,
    #[serde(default)]
    pub fps: Option<f64>,
    #[serde(default)]
    pub bytes: Option<u64>,
    #[serde(default)]
    pub sha256: Option<String>,
    #[serde(default)]
    pub error_code: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
    /// the video is in the Hub's S3-compatible storage too
    #[serde(default)]
    pub stored: bool,
}

impl Job {
    fn view(&self) -> Value {
        let mut v = serde_json::to_value(self).unwrap_or(Value::Null);
        if let Some(o) = v.as_object_mut() {
            o.remove("stored");
        }
        if self.state == "done" {
            v["video_url"] = json!(format!("/api/v1/renders/{}/video", self.id));
            v["share_url"] = json!(format!("/v/{}.mp4", self.share));
            v["review_url"] = json!(format!("/review/{}", self.share));
        }
        v
    }
}

pub struct Renders {
    root: PathBuf,
    exe: PathBuf,
    jobs: Mutex<HashMap<String, Job>>,
    wake: Condvar,
    /// the Hub's S3-compatible storage, when it has one: finished videos are copied there and served from it
    storage: OnceLock<crate::hub_presign::S3>,
}

fn final_quality() -> String {
    "final".into()
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn random_hex(bytes: usize) -> Result<String> {
    let mut raw = vec![0u8; bytes];
    crate::platform::fill_random(&mut raw).context("E_INTERNAL: no randomness")?;
    Ok(raw.iter().map(|b| format!("{b:02x}")).collect())
}

pub(crate) fn is_hex(s: &str, len: usize) -> bool {
    s.len() == len && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn refuse(status: u16, code: &str, msg: &str) -> Resp<'static> {
    json_resp(status, &json!({ "ok": false, "code": code, "error": format!("{code}: {msg}") }))
}

impl Renders {
    /// Load the jobs under `root/renders` and start `workers` executor threads.
    pub fn start(root: &Path, workers: usize) -> Result<Arc<Renders>> {
        let dir = root.join("renders");
        std::fs::create_dir_all(&dir)?;
        let mut jobs = HashMap::new();
        for e in std::fs::read_dir(&dir)?.flatten() {
            let Ok(b) = std::fs::read(e.path().join("job.json")) else { continue };
            let Ok(mut j) = serde_json::from_slice::<Job>(&b) else { continue };
            if j.state == "running" {
                j.state = "failed".into();
                j.error_code = Some("E_RENDER_FAILED".into());
                j.error = Some("the Hub restarted while this render ran; request it again".into());
                j.finished_at = Some(now());
            }
            jobs.insert(j.id.clone(), j);
        }
        let r = Arc::new(Renders {
            root: root.to_path_buf(),
            exe: std::env::current_exe().context("E_INTERNAL: cannot find the mosio executable")?,
            jobs: Mutex::new(jobs),
            wake: Condvar::new(),
            storage: OnceLock::new(),
        });
        for j in r.jobs.lock().unwrap_or_else(|e| e.into_inner()).values() {
            r.save(j);
        }
        for _ in 0..workers.max(1) {
            let r2 = r.clone();
            std::thread::spawn(move || r2.work());
        }
        Ok(r)
    }

    /// Copy finished videos to `s3` from now on, and serve them from it.
    pub(crate) fn set_storage(&self, s3: crate::hub_presign::S3) {
        let _ = self.storage.set(s3);
    }

    /// The storage's origin, for the review page's Content-Security-Policy.
    pub(crate) fn storage_origin(&self) -> Option<&str> {
        self.storage.get().map(|s| s.origin())
    }

    /// A presigned GET of the stored copy of done job `j`'s video; `None`: the Hub streams it.
    fn stored_url(&self, j: &Job) -> Option<String> {
        let s3 = self.storage.get().filter(|_| j.stored && j.state == "done")?;
        Some(s3.get_url(&s3.video_key(&j.id)))
    }

    fn save(&self, j: &Job) {
        let d = self.root.join("renders").join(&j.id);
        let _ = std::fs::create_dir_all(&d);
        let tmp = d.join(".job.json.tmp");
        if std::fs::write(&tmp, serde_json::to_vec_pretty(j).unwrap_or_default()).is_ok() {
            let _ = std::fs::rename(&tmp, d.join("job.json"));
        }
    }

    fn update(&self, id: &str, f: impl FnOnce(&mut Job)) {
        let mut g = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(j) = g.get_mut(id) {
            f(j);
            let j = j.clone();
            drop(g);
            self.save(&j);
        }
    }

    /// The directory of a job: `job.json`, the video, the comments.
    pub(crate) fn job_dir(&self, id: &str) -> PathBuf {
        self.root.join("renders").join(id)
    }

    /// Forget finished jobs older than `max_age_secs` (their directory and video go; the share link then answers 404).
    pub fn expire(&self, max_age_secs: u64) -> Vec<String> {
        let now = now();
        let mut g = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
        let old: Vec<String> = g
            .values()
            .filter(|j| {
                (j.state == "done" || j.state == "failed") && now.saturating_sub(j.finished_at.unwrap_or(j.created_at)) >= max_age_secs
            })
            .map(|j| j.id.clone())
            .collect();
        let stored: Vec<String> = old.iter().filter(|id| g.remove(*id).is_some_and(|j| j.stored)).cloned().collect();
        drop(g);
        for id in &old {
            let _ = std::fs::remove_dir_all(self.root.join("renders").join(id));
        }
        if let Some(s3) = self.storage.get() {
            for id in &stored {
                s3.delete(&s3.video_key(id));
            }
        }
        old
    }

    pub fn get(&self, id: &str) -> Option<Job> {
        self.jobs.lock().unwrap_or_else(|e| e.into_inner()).get(id).cloned()
    }

    /// The jobs `visible` keeps, newest first (created_at, then id, both descending), after the `cursor` key, at most
    /// `limit`; and the key of the last one when more follow.
    pub(crate) fn page(
        &self,
        visible: impl Fn(&Job) -> bool,
        cursor: Option<&(u64, String)>,
        limit: usize,
    ) -> (Vec<Job>, Option<(u64, String)>) {
        let g = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
        let mut all: Vec<&Job> =
            g.values().filter(|j| cursor.is_none_or(|(at, id)| (j.created_at, &j.id) < (*at, id))).filter(|j| visible(j)).collect();
        all.sort_by(|a, b| (b.created_at, &b.id).cmp(&(a.created_at, &a.id)));
        let more = all.len() > limit;
        let jobs: Vec<Job> = all.into_iter().take(limit).cloned().collect();
        let next = if more { jobs.last().map(|j| (j.created_at, j.id.clone())) } else { None };
        (jobs, next)
    }

    /// The jobs of one project (from the table in memory), in no particular order.
    pub(crate) fn for_project(&self, owner: &str, project: &str) -> Vec<Job> {
        self.jobs.lock().unwrap_or_else(|e| e.into_inner()).values().filter(|j| j.owner == owner && j.project == project).cloned().collect()
    }

    pub(crate) fn by_share(&self, share: &str) -> Option<Job> {
        self.jobs.lock().unwrap_or_else(|e| e.into_inner()).values().find(|j| j.share == share).cloned()
    }

    /// Queue a render; the caller has checked the role and that the revision is in the project.
    pub fn submit(
        &self,
        owner: &str,
        project: &str,
        revision: &str,
        priority: &str,
        quality: &str,
        by: &str,
    ) -> Result<std::result::Result<Job, Resp<'static>>> {
        let mut g = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
        let open = g.values().filter(|j| j.owner == owner && (j.state == "queued" || j.state == "running")).count();
        if open >= MAX_OPEN_PER_OWNER {
            return Ok(Err(refuse(
                429,
                "E_RENDER_LIMIT",
                &format!("{owner} has {open} renders queued or running; wait for some to finish"),
            )));
        }
        let j = Job {
            id: random_hex(8)?,
            owner: owner.into(),
            project: project.into(),
            revision: revision.into(),
            priority: priority.into(),
            quality: quality.into(),
            state: "queued".into(),
            requested_by: by.into(),
            created_at: now(),
            started_at: None,
            finished_at: None,
            share: random_hex(16)?,
            segments_total: None,
            segments_cached: None,
            frames: None,
            fps: None,
            bytes: None,
            sha256: None,
            error_code: None,
            error: None,
            stored: false,
        };
        g.insert(j.id.clone(), j.clone());
        drop(g);
        self.save(&j);
        self.wake.notify_one();
        Ok(Ok(j))
    }

    /// The next job: previews before finals, then the oldest.
    fn next(&self) -> Job {
        let mut g = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            let pick = g
                .values()
                .filter(|j| j.state == "queued")
                .min_by_key(|j| (j.priority != "preview", j.created_at, j.id.clone()))
                .map(|j| j.id.clone());
            if let Some(id) = pick {
                let j = g.get_mut(&id).expect("picked from the map");
                j.state = "running".into();
                j.started_at = Some(now());
                let j = j.clone();
                drop(g);
                self.save(&j);
                return j;
            }
            g = self.wake.wait(g).unwrap_or_else(|e| e.into_inner());
        }
    }

    fn work(&self) {
        loop {
            let j = self.next();
            let res = self.run_job(&j);
            self.update(&j.id, |x| {
                x.finished_at = Some(now());
                match res {
                    Ok(done) => {
                        x.state = "done".into();
                        x.segments_total = done.segments_total;
                        x.segments_cached = done.segments_cached;
                        x.frames = done.frames;
                        x.fps = done.fps;
                        x.bytes = done.bytes;
                        x.sha256 = done.sha256;
                    }
                    Err(e) => {
                        x.state = "failed".into();
                        x.error_code = Some(crate::render::error_code(&e).unwrap_or_else(|| "E_RENDER_FAILED".into()));
                        x.error = Some(format!("{e:#}").chars().take(1000).collect());
                    }
                }
            });
            let _ = std::fs::remove_dir_all(self.root.join("renders").join(&j.id).join("work"));
            // a failed upload only leaves the Hub streaming the video
            if let Some(s3) = self.storage.get()
                && self.get(&j.id).is_some_and(|x| x.state == "done")
                && s3.put_file(&s3.video_key(&j.id), &self.job_dir(&j.id).join("video.mp4")).is_ok()
            {
                self.update(&j.id, |x| x.stored = true);
            }
        }
    }

    /// One step: a child `mosio` with JSON on stdout. A failed step carries the child's code and message.
    fn step(&self, args: &[&str]) -> Result<Value> {
        let out = Command::new(&self.exe).args(args).output().context("E_RENDER_FAILED: cannot start mosio")?;
        let v: Value = serde_json::from_slice(&out.stdout).unwrap_or(Value::Null);
        if !out.status.success() || v["ok"] == false {
            let code = v["code"].as_str().unwrap_or("E_RENDER_FAILED");
            let msg =
                v["error"].as_str().map(String::from).unwrap_or_else(|| String::from_utf8_lossy(&out.stderr).chars().take(500).collect());
            anyhow::bail!("{code}: {} failed: {}", args.first().copied().unwrap_or("mosio"), msg.trim_start_matches(&format!("{code}: ")));
        }
        Ok(v)
    }

    fn run_job(&self, j: &Job) -> Result<Done> {
        let jd = self.root.join("renders").join(&j.id);
        let work = jd.join("work");
        let _ = std::fs::remove_dir_all(&work);
        std::fs::create_dir_all(&work)?;
        let store = self.root.join("projects").join(&j.owner).join(&j.project);
        let p = work.join("p");
        let cache = self.root.join("render-cache");
        let (s, ps, cs) = (store.to_string_lossy().to_string(), p.to_string_lossy().to_string(), cache.to_string_lossy().to_string());
        // the revision's tree: a clone of the project's store, then a take at that revision
        self.step(&["clone", &s, &ps, "--json"])?;
        self.step(&["take", "new", &ps, "hub-render", "--from", &j.revision, "--switch"])?;
        let out = jd.join("video.mp4");
        // another executor (deploy/cloudrun/hub-executor.py, a client of the split render service on Cloud Run) renders the tree
        if let Some(cmd) = std::env::var("MOSIO_HUB_RENDER_EXECUTOR").ok().filter(|c| !c.trim().is_empty()) {
            return self.external(&cmd, j, &p, &out);
        }
        let plan_path = work.join("plan.json");
        let plan_s = plan_path.to_string_lossy().to_string();
        // the plan records the preset; each part must name the same one (render-assemble takes it from the plan)
        let preset = if j.quality == "draft" { crate::encode::DRAFT } else { "default" };
        let plan = self.step(&["render", &ps, "--plan", "--preset", preset, "--cache-dir", &cs, "-o", &plan_s])?;
        let parts = plan["parts"].as_array().cloned().unwrap_or_default();
        let mut files = Vec::new();
        for (i, part) in parts.iter().enumerate() {
            if part["cached"] == true {
                continue; // every unit of this part is in the shared cache: nothing to render
            }
            let f = work.join(format!("part{i}.mp4")).to_string_lossy().to_string();
            self.step(&["render", &ps, "--part", &i.to_string(), "--plan", &plan_s, "--preset", preset, "--cache-dir", &cs, "-o", &f])?;
            files.push(f);
        }
        let out = out.to_string_lossy().to_string();
        let mut args: Vec<&str> = vec!["render-assemble", &ps, "--plan", &plan_s, "--cache-dir", &cs, "-o", &out];
        args.extend(files.iter().map(String::as_str));
        let asm = self.step(&args)?;
        let bytes = std::fs::read(&out).context("E_RENDER_FAILED: the video is missing after assembling")?;
        let units = plan["units"].as_array().map(|a| a.len() as u64);
        Ok(Done {
            segments_total: units,
            segments_cached: plan["cache"]["units_cached"].as_u64(),
            frames: asm["total_frames"].as_u64(),
            fps: plan["fps"].as_f64().or_else(|| asm["video"]["fps"].as_f64()),
            bytes: Some(bytes.len() as u64),
            sha256: Some(sha256_hex(&bytes)),
        })
    }
}

impl Renders {
    /// Run the configured executor command (split on whitespace) with the job in its environment; it prints one JSON
    /// line (`{ok, segments_total, segments_cached, frames, fps}` or `{ok: false, code, error}`) and writes the video.
    fn external(&self, cmd: &str, j: &Job, project: &Path, out: &Path) -> Result<Done> {
        let mut words = cmd.split_whitespace();
        let prog = words.next().context("E_RENDER_UNSUPPORTED: MOSIO_HUB_RENDER_EXECUTOR is empty")?;
        let o = Command::new(prog)
            .args(words)
            .env("MOSIO_JOB_ID", &j.id)
            .env("MOSIO_JOB_PROJECT_DIR", project)
            .env("MOSIO_JOB_OUTPUT", out)
            .env("MOSIO_JOB_PRIORITY", &j.priority)
            .env("MOSIO_JOB_QUALITY", &j.quality)
            .output()
            .with_context(|| format!("E_RENDER_UNSUPPORTED: cannot start the render executor {prog}"))?;
        let line = String::from_utf8_lossy(&o.stdout);
        let v: Value = line.lines().rev().find_map(|l| serde_json::from_str(l).ok()).unwrap_or(Value::Null);
        if !o.status.success() || v["ok"] != true {
            let code = v["code"].as_str().unwrap_or("E_RENDER_FAILED");
            let msg =
                v["error"].as_str().map(String::from).unwrap_or_else(|| String::from_utf8_lossy(&o.stderr).chars().take(500).collect());
            anyhow::bail!("{code}: the render executor failed: {msg}");
        }
        let bytes = std::fs::read(out).context("E_RENDER_FAILED: the executor reported success but wrote no video")?;
        Ok(Done {
            segments_total: v["segments_total"].as_u64(),
            segments_cached: v["segments_cached"].as_u64(),
            frames: v["frames"].as_u64(),
            fps: v["fps"].as_f64(),
            bytes: Some(bytes.len() as u64),
            sha256: Some(sha256_hex(&bytes)),
        })
    }
}

struct Done {
    segments_total: Option<u64>,
    segments_cached: Option<u64>,
    frames: Option<u64>,
    fps: Option<f64>,
    bytes: Option<u64>,
    sha256: Option<String>,
}

fn sha256_hex(b: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect()
}

/// The MP4, whole or (for a player seeking, `Range: bytes=a-b`) a part of it.
fn video_resp(path: &Path, range: Option<&str>) -> Resp<'static> {
    use std::io::{Seek, SeekFrom};
    let Ok((mut f, size)) = std::fs::File::open(path).and_then(|f| f.metadata().map(|m| (f, m.len()))) else {
        return refuse(404, "E_HUB_NOT_FOUND", "the video is not there");
    };
    let Some(range) = range else {
        return Resp { status: 200, ctype: "video/mp4", body: Body::Stream(Box::new(f), size), content_range: None };
    };
    match crate::remote_serve::parse_range(range) {
        Some((start, end)) if start < size => {
            let last = end.map_or(size, |e| e.saturating_add(1).min(size));
            if last <= start || f.seek(SeekFrom::Start(start)).is_err() {
                return refuse(416, "E_SYNC_OFFSET", &format!("the video has {size} bytes"));
            }
            Resp {
                status: 206,
                ctype: "video/mp4",
                body: Body::Stream(Box::new(f.take(last - start)), last - start),
                content_range: Some(format!("bytes {start}-{}/{size}", last - 1)),
            }
        }
        Some(_) => refuse(416, "E_SYNC_OFFSET", &format!("the video has {size} bytes")),
        // a Range this server does not understand (a suffix range, several ranges) is answered with the whole file
        None => Resp { status: 200, ctype: "video/mp4", body: Body::Stream(Box::new(f), size), content_range: None },
    }
}

/// `GET /api/v1/renders`: the renders of every project the token can read (a Cloud bearer: its workspace's), newest
/// first. `limit` 1..=100 (default 20); `cursor` is the `next_cursor` of the previous page. Each item is the job view of
/// `GET /api/v1/renders/{id}` plus `comment_count`.
fn list(renders: &Renders, caller: &crate::hub_serve::Caller, query: &str) -> Resp<'static> {
    let (mut limit, mut cursor) = (LIST_DEFAULT, None);
    for (k, v) in query.split('&').filter_map(|kv| kv.split_once('=')) {
        match k {
            "limit" => match v.parse::<usize>() {
                Ok(n) if (1..=LIST_MAX).contains(&n) => limit = n,
                _ => return refuse(400, "E_SYNC_PROTOCOL", &format!("limit is 1 to {LIST_MAX}")),
            },
            "cursor" if !v.is_empty() => match parse_cursor(v) {
                Some(c) => cursor = Some(c),
                None => return refuse(400, "E_SYNC_PROTOCOL", "cursor is the next_cursor of a previous page"),
            },
            _ => {}
        }
    }
    let (jobs, next) = renders.page(|j| caller.role(&j.owner, &j.project).is_some(), cursor.as_ref(), limit);
    let items: Vec<Value> = jobs
        .iter()
        .map(|j| {
            let mut v = j.view();
            v["comment_count"] = json!(crate::hub_review::list(&renders.job_dir(&j.id)).len());
            v
        })
        .collect();
    json_resp(200, &json!({ "ok": true, "items": items, "next_cursor": next.map(|(at, id)| format!("{at}-{id}")) }))
}

/// `{created_at}-{id}`, as `list` writes it.
fn parse_cursor(s: &str) -> Option<(u64, String)> {
    let (at, id) = s.split_once('-')?;
    Some((at.parse().ok()?, id.to_string())).filter(|(_, id)| is_hex(id, 16))
}

/// Serve `/api/v1/...` render paths and `/v/...` links, with the extra header lines to send; `None`: not a render path.
pub(crate) fn api(
    renders: &Renders,
    root: &Path,
    caller: Option<&crate::hub_serve::Caller>,
    req: &Req,
) -> Result<Option<(Resp<'static>, String)>> {
    if let Some(url) = video_redirect(renders, caller, req) {
        return Ok(Some(crate::remote_serve::redirect_resp(&url)));
    }
    Ok(serve(renders, root, caller, req)?.map(|r| (r, String::new())))
}

/// The presigned URL a video route answers with when the video is in storage: `GET /v/{share}.mp4` of a done job, or
/// `GET /api/v1/renders/{id}/video` for a caller who can read its project.
fn video_redirect(renders: &Renders, caller: Option<&crate::hub_serve::Caller>, req: &Req) -> Option<String> {
    if req.method != "GET" || renders.storage.get().is_none() {
        return None;
    }
    let path = req.path.split('?').next().unwrap_or("");
    let job = if let Some(rest) = path.strip_prefix("/v/") {
        let share = rest.strip_suffix(".mp4").unwrap_or(rest);
        renders.by_share(share).filter(|_| is_hex(share, 32))?
    } else {
        let id = path.strip_prefix("/api/v1/renders/")?.strip_suffix("/video")?;
        renders.get(id).filter(|j| caller.is_some_and(|c| c.role(&j.owner, &j.project).is_some()))?
    };
    renders.stored_url(&job)
}

fn serve(renders: &Renders, root: &Path, caller: Option<&crate::hub_serve::Caller>, req: &Req) -> Result<Option<Resp<'static>>> {
    let path = req.path.split('?').next().unwrap_or("");
    if let Some(rest) = path.strip_prefix("/v/") {
        if req.method != "GET" {
            return Ok(Some(refuse(405, "E_SYNC_PROTOCOL", "GET only")));
        }
        let share = rest.strip_suffix(".mp4").unwrap_or(rest);
        return Ok(Some(match renders.by_share(share).filter(|j| is_hex(share, 32) && j.state == "done") {
            Some(j) => video_resp(&renders.job_dir(&j.id).join("video.mp4"), req.range.as_deref()),
            None => refuse(404, "E_HUB_NOT_FOUND", "no such video"),
        }));
    }
    let Some(rest) = path.strip_prefix("/api/v1/") else { return Ok(None) };
    let parts: Vec<&str> = rest.split('/').collect();
    let Some(caller) = caller else {
        return Ok(Some(refuse(401, "E_REMOTE_AUTH", "this Hub needs a valid token")));
    };
    match (req.method.as_str(), parts.as_slice()) {
        ("GET", ["me"]) => Ok(Some(json_resp(200, &json!({ "ok": true, "user": caller.user(), "owner": caller.cloud_owner() })))),
        ("POST", ["projects", owner, project, "renders"]) => {
            let not_found = || refuse(404, "E_HUB_NOT_FOUND", &format!("there is no project {owner}/{project} you can read"));
            if !crate::hub_serve::valid_name(owner) || !crate::hub_serve::valid_name(project) {
                return Ok(Some(not_found()));
            }
            let Some(role) = caller.role(owner, project) else { return Ok(Some(not_found())) };
            if role < crate::hub_serve::Role::Write {
                return Ok(Some(refuse(403, "E_HUB_FORBIDDEN", "a render needs write on the project")));
            }
            let v: Value = serde_json::from_slice(&req.body).unwrap_or(Value::Null);
            let rev = v["revision"].as_str().unwrap_or("");
            let priority = v["priority"].as_str().unwrap_or("preview");
            if !["preview", "final"].contains(&priority) {
                return Ok(Some(refuse(400, "E_SYNC_PROTOCOL", "priority is preview or final")));
            }
            let quality = v["quality"].as_str().unwrap_or("final");
            if !["final", "draft"].contains(&quality) {
                return Ok(Some(refuse(400, "E_SYNC_PROTOCOL", "quality is final or draft")));
            }
            let dir = root.join("projects").join(owner).join(project);
            if !dir.is_dir() {
                return Ok(Some(not_found()));
            }
            if !is_hex(rev, 16) || !dir.join("revs").join(format!("{rev}.json")).is_file() {
                return Ok(Some(refuse(404, "E_RENDER_REVISION", &format!("{owner}/{project} has no revision {rev:?}; push it first"))));
            }
            Ok(Some(match renders.submit(owner, project, rev, priority, quality, caller.user())? {
                Ok(j) => json_resp(202, &json!({ "ok": true, "job": j.view() })),
                Err(r) => r,
            }))
        }
        ("GET", ["projects"]) => Ok(Some(crate::hub_projects::projects(renders, root, caller))),
        ("GET", ["projects", owner, project, "revisions"]) => {
            let query = req.path.split_once('?').map_or("", |(_, q)| q);
            Ok(Some(crate::hub_projects::revisions(renders, root, caller, owner, project, query)))
        }
        ("GET", ["projects", owner, project, "revisions", id]) => {
            Ok(Some(crate::hub_projects::revision(renders, root, caller, owner, project, id)))
        }
        ("GET", ["renders"]) => Ok(Some(list(renders, caller, req.path.split_once('?').map_or("", |(_, q)| q)))),
        ("GET", ["renders", id]) | ("GET", ["renders", id, "video"]) | ("GET", ["renders", id, "comments"]) => {
            let not_found = || refuse(404, "E_HUB_NOT_FOUND", "no such render");
            let Some(j) = renders.get(id) else { return Ok(Some(not_found())) };
            if caller.role(&j.owner, &j.project).is_none() {
                return Ok(Some(not_found()));
            }
            if parts.len() == 2 {
                return Ok(Some(json_resp(200, &json!({ "ok": true, "job": j.view() }))));
            }
            if parts[2] == "comments" {
                return Ok(Some(json_resp(200, &crate::hub_review::owner_view(&j, &renders.job_dir(&j.id)))));
            }
            if j.state != "done" {
                return Ok(Some(refuse(409, "E_RENDER_STATE", &format!("the render is {}", j.state))));
            }
            Ok(Some(video_resp(&renders.job_dir(&j.id).join("video.mp4"), req.range.as_deref())))
        }
        _ => Ok(Some(refuse(404, "E_HUB_NOT_FOUND", "no such API path"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_expired_render_leaves_the_list() {
        let root = tempfile::tempdir().unwrap();
        let now = now();
        for (id, at) in [("00000000000000a1", now - 20 * 86_400), ("00000000000000a2", now)] {
            let d = root.path().join("renders").join(id);
            std::fs::create_dir_all(&d).unwrap();
            let job = json!({ "id": id, "owner": "acme", "project": "promo", "revision": "0123456789abcdef", "priority": "preview",
                "state": "done", "requested_by": "ana", "created_at": at, "finished_at": at, "share": format!("{:032}", 0) });
            std::fs::write(d.join("job.json"), job.to_string()).unwrap();
        }
        let r = Renders::start(root.path(), 1).unwrap();
        let ids = |r: &Renders| r.page(|_| true, None, 10).0.into_iter().map(|j| j.id).collect::<Vec<_>>();
        assert_eq!(ids(&r), ["00000000000000a2", "00000000000000a1"]);
        assert_eq!(r.expire(14 * 86_400), ["00000000000000a1"]);
        assert_eq!(ids(&r), ["00000000000000a2"]);
        assert!(!root.path().join("renders/00000000000000a1").exists());
    }
}
