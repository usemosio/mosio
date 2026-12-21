//! Host API for the Agent UI (HTTP + WebSocket) and the MCP endpoint for agents.
//!
//! Binds to loopback only. Every `/api` call needs the host token (`Authorization: Bearer …`, or `?token=` for the
//! WebSocket, which browsers cannot give headers). Browser requests must come from an allowed Origin. The MCP
//! Every route (API, WebSocket upgrade, MCP, UI) first passes [`guard`]: an exact `Host` allow-list (DNS rebinding),
//! no `Sec-Fetch-Site: cross-site`, and JSON-only request bodies on `/api`. The MCP endpoint `/mcp/<session>` uses a separate per-session token, so an agent can reach only its own session.
#![expect(
    clippy::disallowed_methods,
    reason = "serves the user's project files and the built UI (human-facing, confined) — never a workspace path"
)]

use crate::artifacts;
use crate::context::VisualContext;
use crate::error::*;
use crate::host::Host;
use crate::{mcp, permission, proposals, provider, store};
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path as AxPath, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Clone)]
pub struct ApiState {
    pub host: Arc<Host>,
    /// rmcp Streamable HTTP service shared by all sessions (scope set per request).
    pub mcp: mcp::McpService,
    pub token: String,
    pub allowed_origins: Vec<String>,
    /// Exact `Host` header values the server answers: loopback name or address plus the bound port.
    pub allowed_hosts: Vec<String>,
    pub ui_dir: Option<PathBuf>,
}

pub struct ApiError(AgentError);

impl From<AgentError> for ApiError {
    fn from(e: AgentError) -> Self {
        ApiError(e)
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let code = StatusCode::from_u16(self.0.status()).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
        (code, Json(json!({ "ok": false, "error": self.0 }))).into_response()
    }
}

type R<T> = Result<T, ApiError>;

fn authorize(st: &ApiState, headers: &HeaderMap, query_token: Option<&str>) -> R<()> {
    if let Some(o) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok())
        && !st.allowed_origins.iter().any(|a| a == o)
    {
        return Err(AgentError::new(E_FORBIDDEN, format!("origin {o} is not allowed")).into());
    }
    let bearer = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer "));
    let t = bearer.or(query_token).unwrap_or("");
    if t.len() == st.token.len() && t.bytes().zip(st.token.bytes()).fold(0u8, |a, (x, y)| a | (x ^ y)) == 0 {
        Ok(())
    } else {
        Err(AgentError::new(E_UNAUTHORIZED, "missing or wrong host token").into())
    }
}

pub fn router(st: ApiState) -> Router {
    let api = Router::new()
        .route("/api/health", get(health))
        .route("/api/providers", get(providers))
        .route("/api/tools", get(tool_list))
        .route("/api/sessions", get(list_sessions).post(create_session))
        .route("/api/sessions/{id}", get(get_session))
        .route("/api/sessions/{id}/events", get(events))
        .route("/api/sessions/{id}/stream", get(stream))
        .route("/api/sessions/{id}/protocol", get(protocol))
        .route("/api/sessions/{id}/prompt", post(prompt))
        .route("/api/sessions/{id}/cancel", post(cancel))
        .route("/api/sessions/{id}/close", post(close))
        .route("/api/sessions/{id}/fork", post(fork))
        .route("/api/sessions/{id}/rebase", post(rebase))
        .route("/api/sessions/{id}/context", post(set_context))
        .route("/api/sessions/{id}/permissions/{rid}", post(answer_permission))
        .route("/api/proposals", get(list_proposals))
        .route("/api/proposals/{pid}", get(get_proposal))
        .route("/api/proposals/{pid}/{action}", post(decide_proposal))
        .route("/api/artifacts", get(list_artifacts))
        .route("/api/artifacts/{aid}", get(get_artifact).put(edit_artifact))
        .route("/api/artifacts/{aid}/{action}", post(decide_artifact))
        .route("/api/files", get(file))
        .route("/mcp/{sid}", axum::routing::any(mcp_any));
    let ui = st.ui_dir.is_some();
    let r = if ui { api.fallback(get(static_ui)) } else { api };
    r.layer(axum::middleware::from_fn_with_state(st.clone(), guard)).with_state(st)
}

/// The `Host` values a loopback server on `port` answers to.
pub fn loopback_hosts(port: u16) -> Vec<String> {
    ["127.0.0.1", "localhost", "[::1]"].iter().map(|h| format!("{h}:{port}")).collect()
}

/// Request gate in front of every route. Browsers cannot forge these headers, so each check closes a web-origin
/// attack on the loopback server: a rebinding hostname (Host), a hostile page (Sec-Fetch-Site) and a "simple"
/// cross-site POST that needs no preflight (Content-Type). The tokens and the Origin allow-list stay as they were.
async fn guard(State(st): State<ApiState>, req: axum::extract::Request, next: axum::middleware::Next) -> Response {
    let deny =
        |c: StatusCode, code: &'static str, m: &str| (c, Json(json!({ "ok": false, "error": AgentError::new(code, m) }))).into_response();
    let h = req.headers();
    let host = h.get(header::HOST).and_then(|v| v.to_str().ok()).map(str::to_ascii_lowercase);
    if !host.as_deref().is_some_and(|x| st.allowed_hosts.iter().any(|a| a == x)) {
        return deny(StatusCode::FORBIDDEN, E_FORBIDDEN, "host header is not allowed");
    }
    if h.get("sec-fetch-site").and_then(|v| v.to_str().ok()).is_some_and(|v| v.eq_ignore_ascii_case("cross-site")) {
        return deny(StatusCode::FORBIDDEN, E_FORBIDDEN, "cross-site requests are not allowed");
    }
    // The MCP transport checks its own content type; here: bodies the API parses.
    let writes = matches!(*req.method(), axum::http::Method::POST | axum::http::Method::PUT | axum::http::Method::PATCH);
    if writes && req.uri().path().starts_with("/api/") {
        let has_body = h.contains_key(header::TRANSFER_ENCODING)
            || h.get(header::CONTENT_LENGTH).and_then(|v| v.to_str().ok()).and_then(|v| v.parse::<u64>().ok()).is_none_or(|n| n > 0);
        let ct = h.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok());
        let json = ct.is_some_and(|c| c.split(';').next().is_some_and(|m| m.trim().eq_ignore_ascii_case("application/json")));
        if (has_body || ct.is_some()) && !json {
            return deny(StatusCode::UNSUPPORTED_MEDIA_TYPE, E_BAD_REQUEST, "request body must be application/json");
        }
    }
    next.run(req).await
}

#[derive(Deserialize)]
struct TokenQ {
    token: Option<String>,
    since: Option<u64>,
    session: Option<String>,
    offset: Option<usize>,
    limit: Option<usize>,
    path: Option<String>,
}

async fn health(State(st): State<ApiState>, h: HeaderMap, Query(q): Query<TokenQ>) -> R<Json<Value>> {
    authorize(&st, &h, q.token.as_deref())?;
    Ok(Json(
        json!({ "ok": true, "project": st.host.project(), "version": mosio_telemetry::release_version!(), "acp_protocol_version": crate::acp::PROTOCOL_VERSION, "event_schema": store::EVENT_SCHEMA, "policy": st.host.cfg.policy }),
    ))
}

async fn providers(State(st): State<ApiState>, h: HeaderMap) -> R<Json<Value>> {
    authorize(&st, &h, None)?;
    Ok(Json(json!({ "providers": st.host.cfg.providers.iter().map(provider::discover).collect::<Vec<_>>() })))
}

async fn tool_list(State(st): State<ApiState>, h: HeaderMap) -> R<Json<Value>> {
    authorize(&st, &h, None)?;
    Ok(Json(json!({ "tools": crate::tools::registry(), "integrations": crate::tools::integrations() })))
}

async fn list_sessions(State(st): State<ApiState>, h: HeaderMap) -> R<Json<Value>> {
    authorize(&st, &h, None)?;
    Ok(Json(json!({ "sessions": st.host.list() })))
}

#[derive(Deserialize)]
struct CreateReq {
    provider: String,
    title: Option<String>,
}

async fn create_session(State(st): State<ApiState>, h: HeaderMap, Json(b): Json<CreateReq>) -> R<Json<Value>> {
    authorize(&st, &h, None)?;
    let s = st.host.create_session(&b.provider, b.title.as_deref()).await?;
    Ok(Json(json!({ "session": s.meta() })))
}

async fn get_session(State(st): State<ApiState>, h: HeaderMap, AxPath(id): AxPath<String>) -> R<Json<Value>> {
    authorize(&st, &h, None)?;
    let s = st.host.session(&id)?;
    Ok(Json(json!({ "session": s.meta(), "context": s.context() })))
}

async fn events(State(st): State<ApiState>, h: HeaderMap, AxPath(id): AxPath<String>, Query(q): Query<TokenQ>) -> R<Json<Value>> {
    authorize(&st, &h, q.token.as_deref())?;
    let s = st.host.session(&id)?;
    Ok(Json(json!({ "events": s.events_since(q.since.unwrap_or(0)), "last_seq": s.meta().last_seq })))
}

async fn protocol(State(st): State<ApiState>, h: HeaderMap, AxPath(id): AxPath<String>, Query(q): Query<TokenQ>) -> R<Json<Value>> {
    authorize(&st, &h, q.token.as_deref())?;
    let s = st.host.session(&id)?;
    Ok(Json(json!({ "messages": s.protocol(q.offset.unwrap_or(0), q.limit.unwrap_or(500).min(2000)) })))
}

async fn stream(
    State(st): State<ApiState>,
    h: HeaderMap,
    AxPath(id): AxPath<String>,
    Query(q): Query<TokenQ>,
    ws: WebSocketUpgrade,
) -> R<Response> {
    authorize(&st, &h, q.token.as_deref())?;
    let s = st.host.session(&id)?;
    let since = q.since.unwrap_or(0);
    Ok(ws.on_upgrade(move |sock| pump_ws(sock, s, since)))
}

/// Ordered replay + live tail. Subscribe first, then replay from the journal, then forward live events with a
/// higher seq: no gap and no duplicate. If the client lags behind the broadcast buffer, replay from the journal.
async fn pump_ws(mut sock: WebSocket, s: Arc<crate::host::Session>, since: u64) {
    let mut rx = s.subscribe();
    let mut last = since;
    let send_backlog = |from: u64| s.events_since(from);
    for e in send_backlog(last) {
        last = e.seq;
        if sock.send(Message::Text(serde_json::to_string(&e).unwrap_or_default().into())).await.is_err() {
            return;
        }
    }
    let _ = sock.send(Message::Text(json!({ "type": "replay_complete", "last_seq": last }).to_string().into())).await;
    loop {
        tokio::select! {
            ev = rx.recv() => match ev {
                Ok(e) if e.seq > last => {
                    last = e.seq;
                    if sock.send(Message::Text(serde_json::to_string(&e).unwrap_or_default().into())).await.is_err() { return; }
                }
                Ok(_) => {}
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                    for e in send_backlog(last) {
                        last = e.seq;
                        if sock.send(Message::Text(serde_json::to_string(&e).unwrap_or_default().into())).await.is_err() { return; }
                    }
                }
                Err(_) => return,
            },
            m = sock.recv() => match m {
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => return,
                _ => {}
            }
        }
    }
}

#[derive(Deserialize)]
struct PromptReq {
    text: String,
    context: Option<VisualContext>,
    client_msg_id: Option<String>,
}

async fn prompt(State(st): State<ApiState>, h: HeaderMap, AxPath(id): AxPath<String>, Json(b): Json<PromptReq>) -> R<Json<Value>> {
    authorize(&st, &h, None)?;
    let t = st.host.prompt(&id, &b.text, b.context, b.client_msg_id.as_deref())?;
    Ok(Json(json!({ "ok": true, "turn_id": t })))
}

async fn cancel(State(st): State<ApiState>, h: HeaderMap, AxPath(id): AxPath<String>) -> R<Json<Value>> {
    authorize(&st, &h, None)?;
    Ok(Json(json!({ "ok": true, "cancelled": st.host.cancel(&id).await? })))
}

async fn close(State(st): State<ApiState>, h: HeaderMap, AxPath(id): AxPath<String>) -> R<Json<Value>> {
    authorize(&st, &h, None)?;
    st.host.close(&id).await?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize, Default)]
struct ForkReq {
    at_seq: Option<u64>,
}

async fn fork(State(st): State<ApiState>, h: HeaderMap, AxPath(id): AxPath<String>, b: Option<Json<ForkReq>>) -> R<Json<Value>> {
    authorize(&st, &h, None)?;
    let s = st.host.fork_session(&id, b.unwrap_or_default().at_seq).await?;
    Ok(Json(json!({ "session": s.meta() })))
}

async fn rebase(State(st): State<ApiState>, h: HeaderMap, AxPath(id): AxPath<String>) -> R<Json<Value>> {
    authorize(&st, &h, None)?;
    Ok(Json(json!({ "ok": true, "base_revision": st.host.rebase(&id).await? })))
}

async fn set_context(State(st): State<ApiState>, h: HeaderMap, AxPath(id): AxPath<String>, Json(c): Json<VisualContext>) -> R<Json<Value>> {
    authorize(&st, &h, None)?;
    st.host.set_context(&id, c)?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct PermReq {
    option_id: Option<String>,
}

async fn answer_permission(
    State(st): State<ApiState>,
    h: HeaderMap,
    AxPath((id, rid)): AxPath<(String, String)>,
    Json(b): Json<PermReq>,
) -> R<Json<Value>> {
    authorize(&st, &h, None)?;
    st.host.resolve_permission(&id, &rid, b.option_id.as_deref())?;
    Ok(Json(json!({ "ok": true })))
}

async fn list_proposals(State(st): State<ApiState>, h: HeaderMap, Query(q): Query<TokenQ>) -> R<Json<Value>> {
    authorize(&st, &h, None)?;
    Ok(Json(json!({ "proposals": proposals::list(st.host.project(), q.session.as_deref()) })))
}

async fn get_proposal(State(st): State<ApiState>, h: HeaderMap, AxPath(pid): AxPath<String>) -> R<Json<Value>> {
    authorize(&st, &h, None)?;
    let p = proposals::load(st.host.project(), &pid)?;
    let conflicts = if p.status == proposals::Status::Pending { proposals::conflicts(st.host.project(), &p)? } else { p.conflicts.clone() };
    Ok(Json(json!({ "proposal": p, "current_conflicts": conflicts })))
}

#[derive(Deserialize, Default)]
struct DecideProposal {
    /// The content digest the reviewer saw (required to approve).
    proposal_digest: Option<String>,
}

async fn decide_proposal(
    State(st): State<ApiState>,
    h: HeaderMap,
    AxPath((pid, action)): AxPath<(String, String)>,
    b: Option<Json<DecideProposal>>,
) -> R<Json<Value>> {
    authorize(&st, &h, None)?;
    let digest = b.and_then(|b| b.0.proposal_digest);
    let p = match action.as_str() {
        "approve" => {
            let d = digest.ok_or_else(|| {
                AgentError::new(E_INVALID_ARGUMENT, "proposal_digest is required to approve").fix("send the digest shown with the proposal")
            })?;
            st.host.approve_proposal(&pid, &d).await?
        }
        "reject" => st.host.reject_proposal(&pid)?,
        "revert" => st.host.revert_proposal(&pid).await?,
        _ => return Err(AgentError::new(E_NOT_FOUND, "action must be approve, reject or revert").into()),
    };
    Ok(Json(json!({ "proposal": p })))
}

async fn list_artifacts(State(st): State<ApiState>, h: HeaderMap, Query(q): Query<TokenQ>) -> R<Json<Value>> {
    authorize(&st, &h, None)?;
    Ok(Json(
        json!({ "artifacts": artifacts::list(st.host.project(), q.session.as_deref()).iter().map(artifacts::Artifact::summary).collect::<Vec<_>>() }),
    ))
}

async fn get_artifact(State(st): State<ApiState>, h: HeaderMap, AxPath(aid): AxPath<String>) -> R<Json<Value>> {
    authorize(&st, &h, None)?;
    Ok(Json(json!({ "artifact": artifacts::load(st.host.project(), &aid)? })))
}

#[derive(Deserialize)]
struct EditReq {
    base_version: u32,
    data: Value,
    note: Option<String>,
}

async fn edit_artifact(State(st): State<ApiState>, h: HeaderMap, AxPath(aid): AxPath<String>, Json(b): Json<EditReq>) -> R<Json<Value>> {
    authorize(&st, &h, None)?;
    let a = artifacts::update(st.host.project(), &aid, b.base_version, b.data, "user", b.note)?;
    st.host.artifact_event(&a, "artifact.updated");
    Ok(Json(json!({ "artifact": a.summary() })))
}

#[derive(Deserialize, Default)]
struct DecideArt {
    version: Option<u32>,
    option: Option<String>,
}

async fn decide_artifact(
    State(st): State<ApiState>,
    h: HeaderMap,
    AxPath((aid, action)): AxPath<(String, String)>,
    b: Option<Json<DecideArt>>,
) -> R<Json<Value>> {
    authorize(&st, &h, None)?;
    let b = b.map(|x| x.0).unwrap_or_default();
    let p = st.host.project();
    let a = match action.as_str() {
        "approve" => artifacts::decide(p, &aid, true, b.version)?,
        "reject" => artifacts::decide(p, &aid, false, b.version)?,
        "select" => artifacts::select(p, &aid, b.option.as_deref().unwrap_or(""))?,
        _ => return Err(AgentError::new(E_NOT_FOUND, "action must be approve, reject or select").into()),
    };
    st.host.artifact_event(&a, "artifact.updated");
    store::audit(p, &format!("artifact.{action}"), json!({ "artifact": aid, "version": a.approved_version, "selected": a.selected }));
    Ok(Json(json!({ "artifact": a.summary() })))
}

/// Media files inside the project (previews, contact sheets, assets). Images and video only, never HTML/SVG.
async fn file(State(st): State<ApiState>, h: HeaderMap, Query(q): Query<TokenQ>) -> R<Response> {
    authorize(&st, &h, q.token.as_deref())?;
    let rel = q.path.unwrap_or_default();
    let p = permission::confine(st.host.project(), &rel)?;
    let mime = match p.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref() {
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("webp") => "image/webp",
        Some("gif") => "image/gif",
        Some("mp4") => "video/mp4",
        Some("webm") => "video/webm",
        _ => return Err(AgentError::new(E_FORBIDDEN, "only image and video files are served").into()),
    };
    let bytes = tokio::fs::read(&p).await.map_err(|_| AgentError::new(E_NOT_FOUND, "no such file"))?;
    let mut r = bytes.into_response();
    let hd = r.headers_mut();
    hd.insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
    hd.insert("x-content-type-options", HeaderValue::from_static("nosniff"));
    hd.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static("default-src 'none'"));
    hd.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, max-age=60"));
    Ok(r)
}

/// MCP endpoint: authenticate the per-session token, tag the request with its session, then let rmcp handle the
/// protocol (initialize-based and stateless 2026-07-28 revisions).
async fn mcp_any(State(st): State<ApiState>, AxPath(sid): AxPath<String>, req: axum::extract::Request) -> Response {
    use tower::ServiceExt;
    let bad = |c: StatusCode, m: &str| {
        (c, Json(json!({ "jsonrpc": "2.0", "id": null, "error": { "code": -32001, "message": m } }))).into_response()
    };
    let h = req.headers();
    if h.get(header::ORIGIN).is_some() {
        // MCP is for local agent processes, not browsers (DNS-rebinding defence).
        return bad(StatusCode::FORBIDDEN, "browser origins are not allowed");
    }
    let Ok(s) = st.host.session(&sid) else { return bad(StatusCode::NOT_FOUND, "unknown session") };
    let tok = h.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer ")).unwrap_or("");
    if !s.check_token(tok) {
        return bad(StatusCode::UNAUTHORIZED, "wrong session token");
    }
    let len = h.get(header::CONTENT_LENGTH).and_then(|v| v.to_str().ok()).and_then(|v| v.parse::<u64>().ok());
    if len.is_some_and(|n| n > 1024 * 1024) {
        return bad(StatusCode::PAYLOAD_TOO_LARGE, "request larger than 1 MiB");
    }
    let (mut parts, body) = req.into_parts();
    parts.extensions.insert(mcp::McpScope(sid));
    let body = axum::body::Body::new(http_body_util::Limited::new(body, 1024 * 1024));
    match st.mcp.clone().oneshot(axum::http::Request::from_parts(parts, body)).await {
        Ok(r) => r.map(axum::body::Body::new).into_response(),
        Err(e) => bad(StatusCode::INTERNAL_SERVER_ERROR, &format!("mcp: {e}")),
    }
}

async fn static_ui(State(st): State<ApiState>, uri: axum::http::Uri) -> R<Response> {
    let dir = st.ui_dir.clone().ok_or_else(|| AgentError::new(E_NOT_FOUND, "no UI"))?;
    let rel = uri.path().trim_start_matches('/');
    let rel = if rel.is_empty() { "index.html" } else { rel };
    let p = permission::confine(&dir, rel).ok().filter(|p| p.is_file()).unwrap_or_else(|| dir.join("index.html"));
    let mime = match p.extension().and_then(|e| e.to_str()) {
        Some("html") => "text/html; charset=utf-8",
        Some("js") => "text/javascript",
        Some("css") => "text/css",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("woff2") => "font/woff2",
        Some("json") => "application/json",
        _ => "application/octet-stream",
    };
    let bytes = tokio::fs::read(&p).await.map_err(|_| AgentError::new(E_NOT_FOUND, "not found"))?;
    let mut r = bytes.into_response();
    r.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
    r.headers_mut().insert("x-content-type-options", HeaderValue::from_static("nosniff"));
    // The built UI needs no inline script and loads media only from this origin.
    r.headers_mut().insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("default-src 'self'; img-src 'self' data: blob:; style-src 'self' 'unsafe-inline'; connect-src 'self'; script-src 'self'; object-src 'none'; base-uri 'none'; frame-ancestors 'self'"),
    );
    Ok(r)
}
