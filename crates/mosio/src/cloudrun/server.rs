//! The HTTP service on `$PORT`: `POST /render`, `/plan`, `/part`, `/assemble`, `/task`, `GET /healthz`, `/info`. One render at a
//! time per instance (Cloud Run concurrency 1): a request that arrives while one runs gets 429.

use super::ctx::{CrError, CrResult, Ctx, log, now_epoch};
use super::probe::info_data;
use super::project::Source;
use super::render::{Common, assemble_job, part_job, plan_job, render_job, stamp};
use super::request::{Kind, RenderReq, SplitReq, parse_render, parse_split};
use super::run::{Env, Limit, with_limit};
use super::task::{TaskReq, parse_task, run_task};
use axum::Router;
use axum::body::{Body, to_bytes};
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

const MAX_BODY: usize = 1 << 16;

#[derive(Clone)]
pub struct AppState {
    pub ctx: Arc<Ctx>,
    busy: Arc<AtomicBool>,
    /// How long one request's work may run before its `mosio` children are killed and the instance is free again.
    deadline: Duration,
    /// `MOSIO_TASK_URL_PREFIX`: where a `/task` manifest may come from; empty turns `/task` off.
    tasks: Arc<Vec<String>>,
    /// How long past the deadline the work may still take to wind down before the process exits, so Cloud Run
    /// replaces an instance whose work cannot be stopped rather than routing new renders to it.
    grace: Duration,
}

/// `MOSIO_STEP_DEADLINE_S` (default 540): below the worker's 600 s render timeout and Cloud Run's request timeout, so
/// the caller hears why the render stopped before either of them gives up on it.
pub const DEFAULT_DEADLINE_S: u64 = 540;
const GRACE: Duration = Duration::from_secs(60);

fn deadline_from_env() -> Duration {
    let s = std::env::var("MOSIO_STEP_DEADLINE_S").ok().and_then(|v| v.trim().parse::<u64>().ok()).filter(|n| *n > 0);
    Duration::from_secs(s.unwrap_or(DEFAULT_DEADLINE_S))
}

/// Raises the work's cancel flag when the request is dropped before the work ended (the client hung up, or Cloud Run
/// ended the request); disarmed once the answer is ready.
struct CancelOnDrop(Option<Arc<AtomicBool>>);

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        if let Some(flag) = self.0.take() {
            log("request closed before its work ended; stopping it");
            flag.store(true, Ordering::SeqCst);
        }
    }
}

/// Held while a render runs; releases the instance when dropped.
struct Busy(Arc<AtomicBool>);

impl Drop for Busy {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

fn reply(code: u16, body: Value) -> Response {
    (StatusCode::from_u16(code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR), [("content-type", "application/json")], body.to_string())
        .into_response()
}

fn bad(msg: &str) -> Response {
    reply(400, json!({"ok": false, "error": msg}))
}

/// A refused project is the caller's (422, with the issues); a transfer that broke is 502; anything else is this instance's.
fn fail_reply(err: &CrError) -> Response {
    match err {
        CrError::CheckFailed { message, issues } => {
            let issues: Vec<Value> = issues.iter().map(super::ctx::Issue::to_json).collect();
            reply(422, json!({"ok": false, "code": "check_failed", "error": message, "issues": issues}))
        }
        CrError::Status(..) | CrError::Transfer(_) => reply(502, json!({"ok": false, "error": format!("transfer failed: {err}")})),
        CrError::Fail(m) => reply(500, json!({"ok": false, "error": m})),
        CrError::Stopped { code, message } => reply(504, json!({"ok": false, "code": code, "error": message})),
    }
}

async fn read_body(body: Body) -> Option<Vec<u8>> {
    to_bytes(body, MAX_BODY).await.ok().filter(|b| !b.is_empty()).map(|b| b.to_vec())
}

const NEED_BODY: &str = "JSON body required (max 64 KiB)";

async fn run_exclusive(st: &AppState, work: impl FnOnce(&Ctx) -> CrResult<Value> + Send + 'static) -> Response {
    run_within(st, st.deadline, work).await
}

/// [`run_exclusive`] with a budget of its own (a task the worker allows less time than a render).
async fn run_within(st: &AppState, budget: Duration, work: impl FnOnce(&Ctx) -> CrResult<Value> + Send + 'static) -> Response {
    if st.busy.swap(true, Ordering::SeqCst) {
        return reply(429, json!({"ok": false, "code": "instance_busy", "error": "instance is rendering; retry (use concurrency 1)"}));
    }
    let guard = Busy(st.busy.clone());
    let ctx = st.ctx.clone();
    let limit = Limit::new(budget.min(st.deadline));
    let mut cancel = CancelOnDrop(Some(limit.cancel.clone()));
    let hard_stop = limit.deadline + st.grace;
    // The guard moves into the blocking task: the instance stays busy until the work ends. The work ends by itself, at
    // its deadline, or when the client goes away (`cancel`): its `mosio` children are killed either way.
    let task = tokio::task::spawn_blocking(move || {
        let _guard = guard;
        with_limit(limit, || work(&ctx))
    });
    // The watchdog outlives this request: if the work is still running `grace` after its deadline, something the kill
    // could not reach holds it, and only a new instance is a free one.
    let watch = tokio::spawn(async move {
        match tokio::time::timeout_at(hard_stop.into(), task).await {
            Ok(done) => done,
            Err(_) => {
                log("work outlived its deadline and could not be stopped; exiting so the instance is replaced");
                std::process::exit(70);
            }
        }
    });
    let done = watch.await.unwrap_or_else(Err);
    cancel.0 = None;
    match done {
        Ok(Ok(out)) => reply(200, out),
        Ok(Err(e)) => {
            log(&format!("failed: {e}"));
            fail_reply(&e)
        }
        Err(e) => reply(500, json!({"ok": false, "error": format!("render task failed: {e}")})),
    }
}

fn render_common(r: &RenderReq) -> Common<'_> {
    Common {
        src: Source { dir: None, url: Some(&r.project_url), subdir: r.subdir.as_deref(), allow_local: false },
        video: r.video.as_deref(),
        extra: &r.extra,
        progress: false,
        fps: r.fps,
        cache_url: r.cache_url.as_deref(),
    }
}

async fn render(State(st): State<AppState>, body: Body) -> Response {
    let Some(bytes) = read_body(body).await else { return bad(NEED_BODY) };
    let req = match parse_render(&bytes) {
        Ok(r) => r,
        Err(m) => return bad(&m),
    };
    run_exclusive(&st, move |ctx| render_job(ctx, &Vec::new(), &render_common(&req), Some(&req.output_url))).await
}

fn default_quality() -> String {
    std::env::var("MOSIO_QUALITY").ok().filter(|q| !q.is_empty()).unwrap_or_else(|| "high".into())
}

fn split_env(req: &SplitReq) -> Env {
    // cloud default: balanced chunks ("auto"); the request's value wins, then the environment's
    match (&req.chunk_frames, std::env::var_os("MOSIO_CHUNK_FRAMES")) {
        (Some(cf), _) => vec![("MOSIO_CHUNK_FRAMES".into(), cf.clone())],
        (None, None) => vec![("MOSIO_CHUNK_FRAMES".into(), "auto".into())],
        _ => Vec::new(),
    }
}

fn split_step(ctx: &Ctx, kind: Kind, req: &SplitReq) -> CrResult<Value> {
    let begin = now_epoch();
    let env = split_env(req);
    let c = Common {
        src: Source { dir: None, url: Some(&req.project_url), subdir: req.subdir.as_deref(), allow_local: false },
        video: req.video.as_deref(),
        extra: &req.extra,
        progress: false,
        fps: req.fps,
        cache_url: req.cache_url.as_deref(),
    };
    let mut out = match kind {
        Kind::Plan => plan_job(ctx, &env, &c, &req.prefix, req.parts, req.max_frames)?,
        Kind::Part => part_job(ctx, &env, &c, &req.prefix, req.index.unwrap_or(0))?,
        Kind::Assemble => assemble_job(ctx, &env, &c, &req.prefix, req.output_url.as_deref())?,
    };
    stamp(ctx, &mut out, begin, kind.name());
    Ok(out)
}

async fn split(st: AppState, kind: Kind, body: Body) -> Response {
    let Some(bytes) = read_body(body).await else { return bad(NEED_BODY) };
    let req = match parse_split(kind, &bytes, &default_quality()) {
        Ok(r) => r,
        Err(m) => return bad(&m),
    };
    run_exclusive(&st, move |ctx| split_step(ctx, kind, &req)).await
}

async fn task(State(st): State<AppState>, body: Body) -> Response {
    if st.tasks.is_empty() {
        return reply(404, json!({"ok": false, "code": "tasks_off", "error": "tasks are off on this service (MOSIO_TASK_URL_PREFIX)"}));
    }
    let Some(bytes) = read_body(body).await else { return bad(NEED_BODY) };
    let req: TaskReq = match parse_task(&bytes, &st.tasks) {
        Ok(r) => r,
        Err(m) => return bad(&m),
    };
    let budget = req.timeout.unwrap_or(st.deadline);
    run_within(&st, budget, move |ctx| run_task(ctx, &req)).await
}

pub fn router(ctx: Arc<Ctx>) -> Router {
    router_with(ctx, deadline_from_env(), GRACE)
}

pub fn router_with(ctx: Arc<Ctx>, deadline: Duration, grace: Duration) -> Router {
    router_tasks(ctx, deadline, grace, super::task::prefixes())
}

/// [`router_with`] with the `/task` manifest prefixes given (`MOSIO_TASK_URL_PREFIX` otherwise).
pub fn router_tasks(ctx: Arc<Ctx>, deadline: Duration, grace: Duration, tasks: Vec<String>) -> Router {
    let state = AppState { ctx, busy: Arc::new(AtomicBool::new(false)), tasks: Arc::new(tasks), deadline, grace };
    let ok = || async { reply(200, json!({"ok": true})) };
    Router::new()
        .route("/", get(ok))
        .route("/healthz", get(ok))
        .route("/info", get(|| async { reply(200, info_data()) }))
        .route("/render", post(render))
        .route("/plan", post(|State(st): State<AppState>, b: Body| split(st, Kind::Plan, b)))
        .route("/part", post(|State(st): State<AppState>, b: Body| split(st, Kind::Part, b)))
        .route("/assemble", post(|State(st): State<AppState>, b: Body| split(st, Kind::Assemble, b)))
        .route("/task", post(task))
        .fallback(|| async { reply(404, json!({"ok": false, "error": "not found"})) })
        .with_state(state)
}

pub async fn serve(ctx: Arc<Ctx>, listener: tokio::net::TcpListener) -> std::io::Result<()> {
    log(&format!("listening on :{}", listener.local_addr().map(|a| a.port()).unwrap_or(0)));
    axum::serve(listener, router(ctx)).await
}
